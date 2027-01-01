//! Запрос на слияние: git скачивает его в служебную ссылку, а файлы раскладывает `review_copies`.
//! Здесь же название запроса и ветка, в которую он идёт, от GitLab и список недавних.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::session::{path_bytes, path_of};

use crate::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    text::{Phrase, UiText},
    vcs::{
        args::GitArgs,
        git::{self, MergeRequest},
        queries,
        remotes::Remotes,
        review_copies::{self, ReviewCopy},
        review_dependencies::{dependency_links, forget_source},
    },
};

/// Срок команды git, которая обращается к сети.
pub const GIT_NETWORK_TIMEOUT: Duration = Duration::from_secs(120);

/// Сколько ждать ответа GitLab о названии и ветках.
const INFO_TIMEOUT: Duration = Duration::from_secs(8);
/// Сколько недавних запросов помнится.
const MAX_RECENT: usize = 20;
/// Файл недавних запросов в каталоге состояния.
pub const RECENT_FILE: &str = "merge-requests";

/// Название и ветки запроса; пустые - GitLab их не назвал.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RequestInfo {
    pub title: String,
    pub source: String,
    pub target: String,
}

/// Что сервер знает о запросе сейчас, без скачивания.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestHead {
    /// Последний коммит запроса.
    pub commit: String,
    /// Название и ветки; `None` - GitLab о них не спрошен.
    pub info: Option<RequestInfo>,
}

/// Почему название и ветки запроса неизвестны.
#[derive(Clone, Debug, PartialEq)]
pub enum InfoRefusal {
    /// Токен запроса не видит; о чужом проекте GitLab говорит, что его нет.
    NoAccess,
    /// До GitLab не дозвониться.
    NoConnection,
    Other(Failure),
}

impl InfoRefusal {
    fn of_status(code: u16) -> Self {
        match code {
            401 | 403 | 404 => InfoRefusal::NoAccess,
            code => InfoRefusal::Other(Phrase::HttpStatus(code).into()),
        }
    }

    /// Причина по сообщению программы `curl` в подробностях: код её отказа стоит в скобках.
    fn of_error(error: Failure) -> Self {
        // Узел не найден, связь не установлена или оборвалась, вышел срок.
        const NETWORK_CODES: [&str; 8] = ["5", "6", "7", "28", "35", "52", "55", "56"];
        let code = (error
            .detail
            .as_deref()
            .unwrap_or_default()
            .split_once("curl: ("))
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(code, _)| code);

        match code.is_some_and(|code| NETWORK_CODES.contains(&code)) {
            true => InfoRefusal::NoConnection,
            false => InfoRefusal::Other(error),
        }
    }
}

/// Скачанный запрос на слияние: его коммиты лежат в репозитории `repository`.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedRequest {
    pub link: String,
    pub number: u64,
    pub info: RequestInfo,
    /// Проект, из которого запрос скачан, или клон в каталоге кэша.
    pub repository: PathBuf,
    /// Последний коммит запроса.
    pub head: String,
    /// Ревизия, от которой считать изменения: общий предок с веткой, в которую идёт запрос.
    pub base: String,
}

impl PreparedRequest {
    /// Имя запроса в ссылках и копиях просмотра.
    pub(super) fn review_name(&self) -> String {
        request_name(self.number, &self.link)
    }
}

/// Недавние запросы из содержимого файла `content`, последние первыми. Запрос, коммитов которого
/// больше нет, тоже помнится: его скачают снова.
pub fn recent(content: &[u8]) -> Vec<PreparedRequest> {
    let request = |line: &[u8]| {
        let mut fields = line.splitn(8, |&byte| byte == b'\t');
        let mut next = || Some(String::from_utf8_lossy(fields.next()?).into_owned());
        let link = next()?;
        let number = next()?.parse().ok()?;
        let info = RequestInfo {
            title: next()?,
            source: next()?,
            target: next()?,
        };
        let base = next()?;
        // Здесь версии, которые раскладывали каждый запрос отдельно, держат его каталог.
        let (repository, head) = match next()?.as_str() {
            "" => {
                let rest = fields.next()?;
                // Табуляция бывает и в пути, а в хеше за ним - нет.
                let head_tab = rest.iter().rposition(|&byte| byte == b'\t');
                let (path, head) = rest.split_at(head_tab.unwrap_or(rest.len()));

                (
                    path_of(path)?,
                    String::from_utf8_lossy(head).trim().to_owned(),
                )
            }
            _ => (PathBuf::new(), String::new()),
        };

        Some(PreparedRequest {
            link,
            number,
            info,
            repository,
            head,
            base,
        })
    };

    (content.split(|&byte| byte == b'\n'))
        .filter_map(request)
        .collect()
}

/// Содержимое файла недавних запросов, где `opened_request` стоит первым.
pub fn with_recent(
    recent_requests: &[PreparedRequest],
    opened_request: &PreparedRequest,
) -> Vec<PreparedRequest> {
    let others = recent_requests
        .iter()
        .filter(|it| it.link != opened_request.link);

    ([opened_request].into_iter().chain(others))
        .take(MAX_RECENT)
        .cloned()
        .collect()
}

/// Содержимое файла недавних запросов.
pub fn recent_content(requests: &[PreparedRequest]) -> Vec<u8> {
    let single_line = |text: &str| text.replace(['\t', '\n', '\r'], " ");
    let lines = requests.iter().map(|request| {
        let RequestInfo {
            title,
            source,
            target,
        } = &request.info;
        let fields = [
            single_line(&request.link),
            request.number.to_string(),
            single_line(title),
            single_line(source),
            single_line(target),
            request.base.clone(),
            String::new(),
        ];
        let (fields, repository) = (fields.join("\t"), path_bytes(&request.repository));

        [
            fields.as_bytes(),
            b"\t",
            &repository,
            b"\t",
            request.head.as_bytes(),
            b"\n",
        ]
        .concat()
    });

    lines.collect::<Vec<_>>().concat()
}

/// Ссылка на запрос без вкладки и параметров.
pub fn plain_link(request: &MergeRequest) -> String {
    let path = match request.reference.starts_with("refs/pull/") {
        true => "pull",
        false => "-/merge_requests",
    };

    let path = format!("{}/{path}/{}", request.repository, request.number);

    request.web_address(&path)
}

/// Название и ветки запроса по ответу GitLab `answer`.
fn info(answer: &str) -> Option<RequestInfo> {
    let answer: serde_json::Value = serde_json::from_str(answer).ok()?;
    let field = |name: &str| Some(answer.get(name)?.as_str()?.to_owned());

    Some(RequestInfo {
        title: field("title")?,
        source: field("source_branch")?,
        target: field("target_branch")?,
    })
}

/// Последний коммит запроса вместе с названием и ветками по ответу GitLab `answer`.
fn head(answer: &str) -> Option<RequestHead> {
    let info = info(answer)?;
    let answer: serde_json::Value = serde_json::from_str(answer).ok()?;

    Some(RequestHead {
        commit: answer.get("sha")?.as_str()?.to_owned(),
        info: Some(info),
    })
}

/// Закрыт ли запрос или уже слит, по ответу GitLab `answer`.
fn is_closed(answer: &str) -> Option<bool> {
    let answer: serde_json::Value = serde_json::from_str(answer).ok()?;

    Some(matches!(
        answer.get("state")?.as_str()?,
        "closed" | "merged"
    ))
}

/// Спрашивает GitLab, закрыт ли запрос или слит. Без токена ответа нет.
pub fn ask_closed(
    request: &MergeRequest,
    token: Option<&str>,
) -> Result<Option<bool>, InfoRefusal> {
    ask(request, token, is_closed)
}

/// Спрашивает GitLab о запросе. Без токена ответа нет; отказ сети или сервера - ошибка.
pub fn ask_info(
    request: &MergeRequest,
    token: Option<&str>,
) -> Result<Option<RequestInfo>, InfoRefusal> {
    ask(request, token, info)
}

/// Спрашивает у сервера последний коммит запроса: у GitLab, а без токена или без его ответа - у git.
/// Ничего не скачивается.
pub fn ask_head(
    root: Option<&Path>,
    request: &MergeRequest,
    token: Option<&str>,
) -> Result<RequestHead, InfoRefusal> {
    match ask(request, token, head) {
        Ok(Some(head)) => return Ok(head),
        // GitLab спрашивают только по https, а запрос по http бывает на сервере без него.
        Err(InfoRefusal::NoConnection) if request.is_https => {
            return Err(InfoRefusal::NoConnection);
        }
        Ok(None) | Err(_) => {}
    }
    let from_git = || {
        let cache = crate::platform::cache().ok_or(UiText::NoCacheDir)?;
        let (repository, remote) = repository(root, request, &cache)?;

        remote_head(&repository, &remote, &request.reference)
    };
    let commit = from_git().map_err(InfoRefusal::Other)?;

    Ok(RequestHead { commit, info: None })
}

/// Коммит, на который ссылка `reference` указывает на сервере `remote`.
fn remote_head(repository: &Path, remote: &str, reference: &str) -> Result<String, Failure> {
    let query = queries::remote_commit(remote, reference);
    let commit = git::answer(repository, &query, GIT_NETWORK_TIMEOUT)?;

    commit.ok_or(UiText::RequestNotFound.into())
}

/// Ответ GitLab о запросе, разобранный `parse`; без токена его нет.
fn ask<T>(
    request: &MergeRequest,
    token: Option<&str>,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<Option<T>, InfoRefusal> {
    let Some(token) = token else {
        return Ok(None);
    };
    let project = request.repository.replace('/', "%2F");
    // Токен идёт только по https, даже если ссылка на запрос - http: открытым текстом его увидел бы
    // каждый по дороге.
    let address = format!(
        "https://{}/api/v4/projects/{project}/merge_requests/{}",
        request.host, request.number
    );
    // Заголовок с токеном передаётся через stdin, чтобы его не было видно в списке процессов.
    let header = format!("PRIVATE-TOKEN: {token}");
    let (code, answer) = gitlab_answer(&address, &header, Duration::from_secs(6), INFO_TIMEOUT)
        .map_err(InfoRefusal::of_error)?;

    parse(&answer)
        .filter(|_| code == 200)
        .map(Some)
        .ok_or_else(|| InfoRefusal::of_status(code))
}

/// Ответ GitLab с адреса `address`: код HTTP и содержимое. Заголовок `header` с токеном передаётся
/// через stdin, чтобы его не было видно в списке процессов. `network_limit` - срок самого запроса,
/// `limit` - программы.
pub(super) fn gitlab_answer(
    address: &str,
    header: &str,
    network_limit: Duration,
    limit: Duration,
) -> Result<(u16, String), Failure> {
    let network_limit = network_limit.as_secs().to_string();
    let arguments = [
        "-sS",
        // Токен идёт только на названный узел: `location` из `.curlrc` увёл бы его за
        // перенаправлением.
        "--no-location",
        "--max-time",
        &network_limit,
        "--header",
        "@-",
        "--write-out",
        "\n%{http_code}",
        address,
    ];
    let output = crate::infra::process::call("curl", &arguments, None, Some(header), limit)?;

    with_code(&output).ok_or_else(|| Failure::new(UiText::GitlabNoAnswer, output))
}

/// Содержимое ответа и код в последней строке, который дописал curl.
fn with_code(output: &str) -> Option<(u16, String)> {
    let (body, code) = output.rsplit_once('\n')?;

    Some((code.parse().ok()?, body.to_owned()))
}

/// Скачивает запрос. Сведения GitLab `info` необязательны: с ними известны название и ветка, в
/// которую запрос идёт, а без них изменения считаются от основной ветки.
///
/// В репозиторий добавляются только служебные записи: ссылки `refs/pepe/*` на показанные запросы,
/// ссылки `refs/pepe-base/*` на ветку, в которую они идут, и записи о копиях просмотра. Ветки,
/// метки, индекс и рабочий каталог проекта не меняются.
pub fn prepare(
    root: Option<&Path>,
    request: &MergeRequest,
    info: Option<RequestInfo>,
) -> Result<PreparedRequest, Failure> {
    let cache = crate::platform::cache().ok_or(UiText::NoCacheDir)?;

    let (repository, remote) = repository(root, request, &cache)?;

    fetch(&cache, (&repository, &remote), request, info)
}

/// Скачивает свежее состояние запроса, кладёт его в копию просмотра `copy`, если в ней всё ещё этот
/// запрос. `project` - проект, из которого запрос открыт, а `opened_repository` - репозиторий
/// открытого запроса: копия принадлежит ему, и новых коммитов из другого она не увидела бы.
pub fn refresh(
    (project, opened_repository): (&Path, &Path),
    request: &MergeRequest,
    info: Option<RequestInfo>,
    copy: &ReviewCopy,
) -> Result<PreparedRequest, Failure> {
    let cache = crate::platform::cache().ok_or(UiText::NoCacheDir)?;
    let (repository, remote) = repository(Some(opened_repository), request, &cache)?;
    let fresh = fetch(&cache, (&repository, &remote), request, info)?;
    copy.show(&cache, (&fresh, project), true)?;

    Ok(fresh)
}

/// Имя, под которым запрос `number` с адресом `link` лежит в ссылках просмотра. Одного номера мало:
/// у проекта бывает несколько удалённых, и запросы у каждого свои.
pub(super) fn request_name(number: u64, link: &str) -> String {
    safe_name(format!("review-{number}-{link}"))
}

/// Скачивает запрос в `repository` с его удалённого `remote`.
pub(super) fn fetch(
    cache: &Path,
    (repository, remote): (&Path, &str),
    request: &MergeRequest,
    info: Option<RequestInfo>,
) -> Result<PreparedRequest, Failure> {
    let name = request_name(request.number, &plain_link(request));
    // До `fetch`: он двигает ссылку просмотра, и голова прежнего каталога стала бы ничьей.
    review_copies::remove_own_directory(cache, repository, &name);
    // Ветка, в которую идёт запрос, забирается вместе с ним, иначе общий предок считался бы от
    // устаревшей локальной копии.
    let known_target = (info.as_ref().map(|info| info.target.clone()))
        .filter(|target| git::is_branch(target))
        .map(|target| format!("refs/heads/{target}"));
    let target = match known_target {
        Some(target) => Some(target),
        None => main_branch(repository, remote)?,
    };
    // Головы кладутся в ссылки просмотра: общий FETCH_HEAD перезаписывался бы соседним просмотром.
    let (head_reference, base_reference) = (
        format!("refs/pepe/{name}"),
        format!("refs/pepe-base/{name}"),
    );
    let source = format!("+{}:{head_reference}", request.reference);
    let fetch = GitArgs::new("fetch").option("--no-tags");
    let mut fetch = fetch.word(remote).word(source);
    if let Some(target) = &target {
        fetch = fetch.word(format!("+{target}:{base_reference}"));
    }
    git::ask(repository, &fetch, GIT_NETWORK_TIMEOUT)?;
    let head = git::answer(repository, &queries::commit(&head_reference), LOCAL_TIMEOUT)?;
    review_copies::mark_used(&review_copies::copies_directory(cache, repository), &name);
    let ancestor = queries::merge_base(&head, &base_reference);
    let base = git::answer(repository, &ancestor, LOCAL_TIMEOUT).map_err(|error| {
        match git::is_silent_refusal("merge-base", &error) {
            true => UiText::NoCommonAncestor.into(),
            false => error,
        }
    })?;
    let target_name = target.map(|it| it.trim_start_matches("refs/heads/").to_owned());

    Ok(PreparedRequest {
        link: plain_link(request),
        number: request.number,
        info: info.unwrap_or(RequestInfo {
            target: target_name.unwrap_or_default(),
            ..RequestInfo::default()
        }),
        repository: repository.to_owned(),
        base,
        head,
    })
}

/// Основная ветка на сервере `remote`: `refs/heads/...`.
fn main_branch(repository: &Path, remote: &str) -> Result<Option<String>, Failure> {
    let head = git::answer(
        repository,
        &queries::remote_head(remote),
        GIT_NETWORK_TIMEOUT,
    )?;

    Ok(head.filter(|branch| (branch.strip_prefix("refs/heads/")).is_some_and(git::is_branch)))
}

/// Удаляет рабочий каталог просмотра `worktree`; `false` - в нём есть незакоммиченные правки или
/// коммиты, которых нет ни в одной ветке, и он остаётся.
pub(super) fn remove_clean_worktree(repository: &Path, worktree: &Path) -> Result<bool, Failure> {
    let Some(dependency_links) = dependency_links(repository, worktree)? else {
        return Ok(false);
    };
    if lost_commit(worktree)?.is_some() {
        return Ok(false);
    }
    for link in dependency_links {
        fs::remove_file(link)?;
    }
    // Без `--force` git сам откажет, если правки появились после проверки.
    let remove = GitArgs::new("worktree")
        .option("remove")
        .directory(worktree);
    git::ask(repository, &remove, LOCAL_TIMEOUT)?;
    forget_source(worktree);

    Ok(true)
}

/// Коммит рабочего каталога `worktree`, до которого не дойти ни от одной ссылки репозитория: его
/// сделали в просмотре, и после перехода на другую голову он потерялся бы.
pub(super) fn lost_commit(worktree: &Path) -> Result<Option<String>, Failure> {
    let commit = git::answer(worktree, &queries::unreachable_head(), LOCAL_TIMEOUT)?;

    Ok(Some(commit).filter(|commit| !commit.is_empty()))
}

/// Готов ли рабочий каталог `worktree`. Пока git его раскладывает, он держит на нём замок; если
/// раскладку оборвали, замок остаётся, а каталог удаляется. Если git не ответил, каталог не
/// трогается: в нём могут быть правки.
pub(super) fn is_worktree_ready(repository: &Path, worktree: &Path) -> bool {
    if !worktree.join(".git").exists() {
        return false;
    }
    let git_dir = git::answer(worktree, &queries::git_dir(), LOCAL_TIMEOUT);
    let is_unfinished = git_dir.is_ok_and(|git_dir| {
        // Причину замка git пишет на языке системы, а индекс появляется, когда файлы разложены.
        fs::read(git_dir.join("locked")).is_ok_and(|reason| {
            reason.trim_ascii_end() == INITIALIZING || !git_dir.join("index").exists()
        })
    });
    if is_unfinished {
        let _ = fs::remove_dir_all(worktree);
        // Дважды `--force`: иначе git не удалит запись запертого каталога.
        let remove = GitArgs::new("worktree").options(&["remove", "--force", "--force"]);
        let _ = git::ask(repository, &remove.directory(worktree), LOCAL_TIMEOUT);
    }

    !is_unfinished
}

/// Исчез ли каталог git, на который указывает рабочий каталог `worktree`: репозиторий удалили и
/// клонировали заново. Ни один вопрос к git в таком каталоге ответа не получит.
pub(super) fn is_orphaned(worktree: &Path) -> bool {
    let Ok(link) = fs::read(worktree.join(".git")) else {
        return false;
    };
    let git_dir = (link.strip_prefix(b"gitdir: "))
        .and_then(|path| crate::platform::os_str(path.strip_suffix(b"\n").unwrap_or(path)));

    git_dir.is_some_and(|git_dir| {
        let metadata = worktree.join(git_dir).symlink_metadata();

        metadata.is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    })
}

/// Содержимое замка, который git держит на рабочем каталоге, пока его раскладывает.
const INITIALIZING: &[u8] = b"initializing";

/// Локальный репозиторий запроса на слияние и имя удалённого в нём, откуда запрос забирать:
/// открытый проект, если один из его удалённых - тот же репозиторий, иначе клон в каталоге кэша.
/// Клон делается без содержимого файлов: git загрузит его, когда оно понадобится.
fn repository(
    root: Option<&Path>,
    review: &MergeRequest,
    cache: &Path,
) -> Result<(PathBuf, String), Failure> {
    let (host, review_port) = (review.host.split_once(':')).unwrap_or((&review.host, ""));
    let same_remote = |root: &Path| {
        let is_same = |remote: &&String| {
            let address = git::answer(root, &queries::remote_url(remote), LOCAL_TIMEOUT)
                .inspect_err(|error| log!("адрес {remote} неизвестен: {error}"))
                .unwrap_or_default();

            git::host_and_path(&address) == Some((host, review.repository.as_str()))
                && web_port(&address).is_none_or(|port| port == review_port)
        };

        Remotes::read(root).names().iter().find(is_same).cloned()
    };
    if let Some((root, remote)) = root.and_then(|root| Some((root, same_remote(root)?))) {
        return Ok((root.to_owned(), remote));
    }
    // На разных портах одного узла бывают разные серверы.
    let clone_directory = (cache.join("repos"))
        .join(review.host.replace(':', "_"))
        .join(&review.repository);
    if !is_clone_finished(&clone_directory) {
        let ssh = format!("git@{host}:{}.git", review.repository);
        let web = review.web_address(&format!("{}.git", review.repository));
        // По ssh порт сервера не узнать, поэтому узел с портом сначала спрашивается по адресу из
        // ссылки.
        let addresses = match review_port {
            "" => [&*ssh, &web],
            _ => [&*web, &ssh],
        };
        clone(&clone_directory, &addresses, GIT_NETWORK_TIMEOUT)?;
    }
    // Имя удалённому в клоне дают настройки git пользователя (`clone.defaultRemoteName`).
    let remote = Remotes::read(&clone_directory).of("").to_owned();

    Ok((clone_directory, remote))
}

/// Порт адреса `address`, если это http или https: пустой, когда он не назван или принят у схемы.
/// Порт ssh к серверу запросов не относится.
fn web_port(address: &str) -> Option<&str> {
    let (scheme, rest) = address.trim().split_once("://")?;
    let host = rest.split('/').next()?.rsplit('@').next()?;
    let host = git::without_usual_port(scheme, host);

    (scheme.starts_with("http")).then(|| host.split_once(':').map_or("", |(_, port)| port))
}

/// Кончился ли клон `directory`: ссылки git пишет последними, когда всё загружено. Если git не
/// ответил, клон считается готовым, иначе вместе с ним удалился бы и целый.
fn is_clone_finished(directory: &Path) -> bool {
    let any_reference = GitArgs::new("for-each-ref").option("--count=1");

    // Без своего `HEAD` ответил бы репозиторий, внутри которого лежит каталог.
    directory.join(".git/HEAD").exists()
        && git::ask(directory, &any_reference, LOCAL_TIMEOUT)
            .map_or(true, |references| !references.is_empty())
}

/// Клонирует репозиторий в `directory` с первого ответившего из адресов `addresses`; ошибка - отказы
/// всех. Срок `limit` у каждого адреса свой: молчание первого не отнимает его у второго. Клон делается
/// в соседнем каталоге и переименовывается готовым: прерванный по сроку за готовый не сойдёт.
fn clone(directory: &Path, addresses: &[&str], limit: Duration) -> Result<(), Failure> {
    let parent = directory.parent().ok_or(UiText::CacheNoParent)?;
    fs::create_dir_all(parent)?;
    let unfinished = crate::infra::util::unfinished_dir(directory, ".pepe-clone")?;
    let (mut result, mut errors) = (Ok(()), Vec::new());
    for address in addresses {
        let _ = fs::remove_dir_all(&unfinished);
        let clone = GitArgs::new("clone").options(&["--filter=blob:none", "--no-checkout", "--"]);
        let clone = clone.word(*address).directory(&unfinished);
        match git::ask(parent, &clone, limit) {
            Ok(_) => {
                result = Ok(());
                break;
            }
            Err(error) => {
                log!("клонирование {address}: {error}");
                errors.push(error);
                result = Err(Failure::several(&errors));
            }
        }
    }
    let result = result.and_then(|()| {
        // Такой же клон мог тем временем сделать другой процесс и уже в нём работать, поэтому
        // занятое место сначала сверяется, а не освобождается.
        fs::rename(&unfinished, directory).or_else(|error| {
            if !directory.exists() {
                return Err(error.into());
            }
            if is_clone_finished(directory) {
                return Ok(());
            }
            // Готовый клон мог встать на это место и после сверки: убранное сверяется ещё раз.
            let removed = crate::infra::util::unfinished_dir(directory, ".pepe-removed")?;
            fs::rename(directory, &removed)?;
            let result = match is_clone_finished(&removed) {
                true => fs::rename(&removed, directory),
                false => fs::rename(&unfinished, directory),
            };
            let _ = fs::remove_dir_all(&removed);

            Ok(result?)
        })
    });
    let _ = fs::remove_dir_all(&unfinished);

    result
}

/// Сколько знаков исходной строки остаётся в имени: имя файла длиннее 255 байт система не создаёт.
const MAX_READABLE_NAME_LENGTH: usize = 100;

/// Делает из имени или пути имя каталога или ссылки git: всё, кроме латинских букв, цифр и
/// дефиса, заменяется на `_`. Хеш в конце различает имена, из которых иначе вышло бы одно имя.
pub(super) fn safe_name(name: impl AsRef<[u8]>) -> String {
    let name = name.as_ref();
    let is_allowed = |sign: char| sign.is_ascii_alphanumeric() || sign == '-';
    let readable_name: String = String::from_utf8_lossy(name)
        .chars()
        .map(|sign| if is_allowed(sign) { sign } else { '_' })
        .take(MAX_READABLE_NAME_LENGTH)
        .collect();
    let hash = crate::infra::dirs::stable_hash(name) as u32;

    format!("{}-{hash:08x}", readable_name.trim_matches('_'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::test_repository;

    #[test]
    fn code_is_taken_from_the_end_of_the_answer() {
        assert_eq!(with_code("{\n}\n404"), Some((404, "{\n}".into())));
        assert_eq!(with_code("\n000"), Some((0, String::new())));
        assert_eq!(with_code("<html>"), None);
    }

    #[test]
    fn refusals_of_gitlab_are_told_apart() {
        for code in [401, 403, 404] {
            assert_eq!(InfoRefusal::of_status(code), InfoRefusal::NoAccess);
        }
        assert!(matches!(InfoRefusal::of_status(500), InfoRefusal::Other(_)));
        let refused = |message| Failure::new(Phrase::ProgramFailed("curl".into()), message);
        for error in [
            "curl: (6) Could not resolve host: git.x",
            "curl: (28) Operation timed out after 6000 milliseconds",
        ] {
            assert_eq!(
                InfoRefusal::of_error(refused(error)),
                InfoRefusal::NoConnection
            );
        }
        for error in ["curl: (60) SSL certificate problem", "curl: нет программы"] {
            let refusal = InfoRefusal::of_error(refused(error));
            assert_eq!(refusal, InfoRefusal::Other(refused(error)));
        }
    }

    fn request(number: u64, title: &str) -> PreparedRequest {
        PreparedRequest {
            link: format!("https://git.x/a/b/-/merge_requests/{number}"),
            number,
            info: RequestInfo {
                title: title.to_owned(),
                source: "ветка".into(),
                target: "main".into(),
            },
            repository: "/проект".into(),
            head: "def".into(),
            base: "abc".into(),
        }
    }

    #[test]
    fn recent_requests_are_kept_with_the_last_one_first() {
        let recent_requests = [request(1, "раз"), request(2, "два")];
        let updated = with_recent(&recent_requests, &request(2, "два\tновое"));
        let read = recent(&recent_content(&updated));
        let titles: Vec<&str> = read.iter().map(|it| &*it.info.title).collect();
        assert_eq!(titles, ["два новое", "раз"]);
        assert_eq!(read[1], recent_requests[0]);
        assert_eq!(recent("мусор\n".as_bytes()), []);
        // Строка с каталогом запроса вместо репозитория: коммиты искать негде.
        let old = recent("l\t3\tтри\tи\tmain\tabc\t/кэш/review-3\n".as_bytes());
        assert_eq!((old[0].number, &*old[0].repository), (3, Path::new("")));
        // Прежний файл с путём, в котором есть `\`, читается как есть, а новый вмещает любой путь.
        let old = recent(b"l\t3\tt\ts\tm\tabc\t\t/back\\slash\\n\tdef\n");
        assert_eq!(old[0].repository, Path::new(r"/back\slash\n"));
        let odd_request = PreparedRequest {
            repository: crate::platform::os_str(b"/tab\there\n\xff").unwrap().into(),
            ..request(4, "четыре")
        };
        let odd_requests = [odd_request];
        assert_eq!(recent(&recent_content(&odd_requests)), odd_requests);
        let many: Vec<_> = (0..30).map(|number| request(number, "")).collect();
        assert_eq!(with_recent(&many, &request(99, "")).len(), MAX_RECENT);
    }

    #[test]
    fn merged_request_is_closed_too() {
        let answer = |state: &str| is_closed(&format!(r#"{{"state":"{state}"}}"#));
        for (state, expected) in [
            ("opened", false),
            ("locked", false),
            ("closed", true),
            ("merged", true),
        ] {
            assert_eq!(answer(state), Some(expected), "{state}");
        }
        assert_eq!(is_closed("{}"), None);
        assert_eq!(is_closed("<html>"), None);
    }

    #[test]
    fn answer_of_gitlab_names_the_request() {
        let answer = r#"{"title": "Отзыв", "source_branch": "f/x", "target_branch": "main"}"#;
        assert_eq!(info(answer).unwrap().title, "Отзыв");
        assert_eq!(info(r#"{"message": "401 Unauthorized"}"#), None);
        assert_eq!(info("<html>"), None);
        assert_eq!(head(answer), None, "коммит не назван");
        let answer = answer.replace('}', r#", "sha": "abc"}"#);
        let head = head(&answer).unwrap();
        assert_eq!(head.commit, "abc");
        assert_eq!(head.info, info(&answer));
    }

    /// Запрос скачивается с сервера, а рабочая копия проекта остаётся прежней.
    #[test]
    fn request_is_fetched_beside_the_working_copy() {
        let root = crate::infra::util::TempDir::new("request");
        let root = fs::canonicalize(&root).unwrap();
        let (server, project, cache) = (
            root.join("server"),
            root.join("project"),
            root.join("cache"),
        );
        let run = |directory: &Path, arguments: &[&str]| {
            String::from_utf8(test_repository::git(directory, arguments)).unwrap()
        };
        for directory in [&server, &project] {
            fs::create_dir_all(directory).unwrap();
        }
        run(&server, &["init", "-q", "-b", "main"]);
        fs::write(server.join("a"), "1\n").unwrap();
        run(&server, &["add", "-A"]);
        run(&server, &["commit", "-q", "-m", "начало"]);
        let base = run(&server, &["rev-parse", "HEAD"]).trim().to_owned();
        run(&server, &["checkout", "-q", "-b", "x"]);
        fs::write(server.join("a"), "2\n").unwrap();
        run(&server, &["commit", "-q", "-am", "правка"]);
        run(
            &server,
            &["update-ref", "refs/merge-requests/7/head", "HEAD"],
        );
        run(&server, &["checkout", "-q", "main"]);
        run(&project, &["init", "-q", "-b", "work"]);
        let address = server.to_string_lossy();
        run(&project, &["remote", "add", "upstream", &address]);
        let link = "https://git.x/a/b/-/merge_requests/7/diffs";
        let request = git::parse_merge_request(link).unwrap();
        let prepared = fetch(&cache, (&project, "upstream"), &request, None).unwrap();
        assert_eq!(prepared.link, "https://git.x/a/b/-/merge_requests/7");
        assert_eq!((&*prepared.base, &*prepared.info.target), (&*base, "main"));
        assert_eq!(
            run(&project, &["show", &format!("{}:a", prepared.head)]),
            "2\n"
        );
        assert!(!project.join("a").exists());
        let head = remote_head(&project, "upstream", &request.reference);
        assert_eq!(head.as_ref(), Ok(&prepared.head));
        let missing_request =
            git::parse_merge_request("https://git.x/a/b/-/merge_requests/8").unwrap();
        let error = remote_head(&project, "upstream", &missing_request.reference).unwrap_err();
        assert_eq!(error, UiText::RequestNotFound.into());
        let error = fetch(&cache, (&project, "upstream"), &missing_request, None).unwrap_err();
        assert!(
            error.full_text().contains("couldn't find remote ref"),
            "{error}"
        );
        run(&server, &["checkout", "-q", "--orphan", "own"]);
        run(&server, &["commit", "-q", "-m", "своя история"]);
        run(
            &server,
            &["update-ref", "refs/merge-requests/8/head", "HEAD"],
        );
        run(&server, &["checkout", "-q", "main"]);
        let error = fetch(&cache, (&project, "upstream"), &missing_request, None).unwrap_err();
        assert_eq!(error, UiText::NoCommonAncestor.into());
    }

    /// Запрос берётся из открытого проекта, как бы ни звался удалённый с этим адресом и сколько бы их
    /// ни было, а чужой - из клона.
    #[test]
    fn project_with_any_remote_of_the_request_is_used() {
        let root = crate::infra::util::TempDir::new("request-remote");
        let (project, cache) = (root.join("project"), root.join("cache"));
        fs::create_dir(&project).unwrap();
        let run = |directory: &Path, arguments: &[&str]| {
            test_repository::git(directory, arguments);
        };
        run(&project, &["init", "-q"]);
        run(&project, &["remote", "add", "fork", "git@git.x:me/b.git"]);
        run(
            &project,
            &["remote", "add", "upstream", "https://git.x/a/b"],
        );
        let find = |link| {
            let request = git::parse_merge_request(link).unwrap();

            repository(Some(&project), &request, &cache)
        };
        assert_eq!(
            find("https://git.x/a/b/-/merge_requests/7"),
            Ok((project.clone(), "upstream".into()))
        );
        assert_eq!(
            find("https://git.x/me/b/-/merge_requests/1"),
            Ok((project.clone(), "fork".into()))
        );
        let clone = cache.join("repos/git.x/other/b");
        fs::create_dir_all(&clone).unwrap();
        run(&clone, &["init", "-q"]);
        run(
            &clone,
            &["remote", "add", "server", "git@git.x:other/b.git"],
        );
        let author = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let commit = ["commit", "-q", "--allow-empty", "-m", "начало"];
        run(&clone, &[&author[..], &commit].concat());
        assert_eq!(
            find("https://git.x/other/b/-/merge_requests/1"),
            Ok((clone, "server".into()))
        );
    }

    #[test]
    fn slug_is_a_single_name_and_differs_for_different_sources() {
        assert!(safe_name("/home/u/code/pepe").starts_with("home_u_code_pepe-"));
        assert!(
            safe_name("../../etc").starts_with("etc-") && !safe_name("../../etc").contains('/')
        );
        // Строки, дающие одно имя, различает хвост.
        assert_ne!(safe_name("feature/x"), safe_name("feature_x"));
        assert_eq!(safe_name("feature/x"), safe_name("feature/x"));
        assert!(!safe_name("ветка").contains('в'));
    }

    #[test]
    fn long_branch_gets_a_name_the_file_system_takes() {
        let branch = "a/".repeat(200);
        let root = crate::infra::util::TempDir::new("review-long");
        fs::create_dir(root.join(safe_name(&branch))).unwrap();
        assert_ne!(safe_name(&branch), safe_name(format!("{branch}b")));
    }

    /// Репозиторий `origin` с одним коммитом и функция, которая запускает в каталоге git.
    fn repository_with_a_commit(path: &Path) -> impl Fn(&Path, &[&str]) -> String {
        let run = |directory: &Path, arguments: &[&str]| {
            String::from_utf8(test_repository::git(directory, arguments)).unwrap()
        };
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("a"), "a").unwrap();
        run(path, &["init", "-q"]);
        run(path, &["add", "-A"]);
        run(path, &["commit", "-q", "-m", "a"]);

        run
    }

    #[test]
    fn worktree_outside_utf8_is_made_and_removed_in_its_place() {
        let root = crate::infra::util::TempDir::new("review-bytes");
        let (origin, name) = (
            root.join("origin"),
            crate::platform::os_string(b"\xffview".into()),
        );
        let view = root.join(name);
        let _ = repository_with_a_commit(&origin);
        let add = ["worktree", "add", "-q", "--detach"].map(std::ffi::OsStr::new);
        let arguments = [&add[..], &[view.as_os_str()]].concat();
        test_repository::git(&origin, &arguments);
        assert!(view.join("a").is_file());
        assert_eq!(remove_clean_worktree(&origin, &view), Ok(true));
        assert!(!view.exists());
    }

    /// Первый адрес не отвечает в срок, а от прежней попытки остался недоделанный клон.
    #[test]
    fn interrupted_clone_is_not_taken_for_a_finished_one() {
        let root = crate::infra::util::TempDir::new("review-clone");
        let origin = root.join("origin");
        let run = repository_with_a_commit(&origin);
        let clone_directory = root.join("repos/клон");
        fs::create_dir_all(&clone_directory).unwrap();
        run(&clone_directory, &["init", "-q"]);
        assert!(!is_clone_finished(&clone_directory));
        // Соединение установится, а ответа не будет.
        let silent_server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let hanging = format!("git://{}/x", silent_server.local_addr().unwrap());
        let origin = format!("file://{}", origin.display());
        let limit = Duration::from_secs(2);
        let error = clone(&clone_directory, &[&hanging], limit).unwrap_err();
        assert!(error.full_text().contains("нет ответа за 2 с"), "{error}");
        assert!(!is_clone_finished(&clone_directory));
        // Отказали все адреса: названы причины каждого.
        let missing = format!("file://{}", root.join("нет").display());
        let error = clone(&clone_directory, &[&hanging, &missing], limit).unwrap_err();
        assert!(error.full_text().contains("нет ответа за 2 с"), "{error}");
        assert!(
            error
                .full_text()
                .contains("does not appear to be a git repository"),
            "{error}"
        );
        // По этому адресу отказывают сразу, поэтому срок здесь может быть большим.
        drop(silent_server);
        clone(&clone_directory, &[&hanging, &origin], LOCAL_TIMEOUT).unwrap();
        assert!(is_clone_finished(&clone_directory));
        let entries = fs::read_dir(root.join("repos")).unwrap().count();
        assert_eq!(entries, 1, "остатков нет");
    }

    /// На разных портах узла стоят разные серверы: проект одного не годится для запроса другого.
    #[test]
    fn server_on_another_port_is_another_server() {
        let root = crate::infra::util::TempDir::new("review-port");
        let run = repository_with_a_commit(&root);
        let origin = "https://git.invalid:8443/a/b.git";
        run(&root, &["remote", "add", "origin", origin]);
        let review = |host: &str| MergeRequest {
            host: host.into(),
            repository: "a/b".into(),
            ..git::parse_merge_request("https://git.invalid/a/b/-/merge_requests/1").unwrap()
        };
        let cache = root.join("cache");
        let own = repository(Some(&root), &review("git.invalid:8443"), &cache);
        assert_eq!(own, Ok((root.to_path_buf(), "origin".to_owned())));
        assert!(repository(Some(&root), &review("git.invalid:9443"), &cache).is_err());
        assert!(repository(Some(&root), &review("git.invalid"), &cache).is_err());
        run(
            &root,
            &["remote", "set-url", "origin", "git@git.invalid:a/b.git"],
        );
        let by_ssh = repository(Some(&root), &review("git.invalid:8443"), &cache);
        assert_eq!(by_ssh, Ok((root.to_path_buf(), "origin".to_owned())));
    }

    /// Сервер без https: запрос клонируется, помнится и открывается снова по схеме своей ссылки.
    #[test]
    fn request_by_http_is_fetched_by_http() {
        for (link, address) in [
            (
                "http://git.local/a/b/-/merge_requests/7",
                "http://git.local/a/b.git",
            ),
            (
                "https://git.local:8443/a/b/-/merge_requests/7",
                "https://git.local:8443/a/b.git",
            ),
        ] {
            let review = git::parse_merge_request(&format!("{link}/diffs?tab=1")).unwrap();
            assert_eq!(review.web_address("a/b.git"), address);
            assert_eq!(plain_link(&review), link);
            assert_eq!(git::parse_merge_request(link), Some(review));
        }
    }

    /// Токен открытым текстом не уходит, а без ответа GitLab о запросе спрашивают git.
    #[test]
    fn token_is_not_sent_by_http() {
        use std::{io::Read, net::TcpListener};
        let name = "vcs::merge_requests::tests::token_is_not_sent_by_http";
        if !crate::infra::util::is_rerun("NO_PROXY='*'", name) {
            return;
        }
        let root = crate::infra::util::TempDir::new("review-http");
        let run = repository_with_a_commit(&root);
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = server.local_addr().unwrap();
        let remote = format!("http://{host}/a/b.git");
        run(&root, &["remote", "add", "origin", &remote]);
        let sent_bytes = std::thread::spawn(move || {
            let read = || {
                let (mut stream, _) = server.accept().unwrap();
                let mut bytes = [0; 4096];
                let count = stream.read(&mut bytes).unwrap_or(0);

                bytes[..count].to_vec()
            };

            [read(), read()]
        });
        let link = format!("http://{host}/a/b/-/merge_requests/1");
        let review = git::parse_merge_request(&link).unwrap();
        // Сервер рвёт оба соединения, поэтому отказал и git: причина - его, а не "нет связи".
        let answer = ask_head(Some(&root), &review, Some("Zx81secret"));
        assert!(
            matches!(answer, Err(InfoRefusal::Other(_))),
            "{:?}",
            answer.err()
        );
        let [from_gitlab, from_git] = sent_bytes.join().unwrap();
        for bytes in [&from_gitlab, &from_git] {
            assert!(!String::from_utf8_lossy(bytes).contains("Zx81secret"));
        }
        // Первым идёт рукопожатие TLS, а git спрашивает по http.
        assert_eq!(from_gitlab.first(), Some(&0x16));
        assert!(from_git.starts_with(b"GET /a/b.git/"), "{from_git:?}");
    }

    /// Два скачивания одного репозитория сразу: ни одно не стирает каталога другого.
    #[test]
    fn two_clones_of_one_repository_do_not_meet() {
        let root = crate::infra::util::TempDir::new("review-two-clones");
        let origin = root.join("origin");
        let _ = repository_with_a_commit(&origin);
        let directory = root.join("repos/a");
        let address = format!("file://{}", origin.display());
        // Первый адрес молчит до срока: второй клон начинается и кончается, пока первый ещё идёт.
        let silent_server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let hanging = format!("git://{}/x", silent_server.local_addr().unwrap());
        let parent = directory.parent().unwrap();
        let unfinished = || {
            let entries = fs::read_dir(parent).into_iter().flatten().flatten();

            entries.filter(|it| it.file_name() != "a").count()
        };
        std::thread::scope(|scope| {
            let clones = [(); 2].map(|()| {
                scope.spawn(|| clone(&directory, &[&hanging, &address], Duration::from_secs(4)))
            });
            let started_at = std::time::Instant::now();
            while unfinished() < 2 {
                assert!(
                    started_at.elapsed() < Duration::from_secs(3),
                    "каталог один"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            for clone in clones {
                assert_eq!(clone.join().unwrap(), Ok(()));
            }
        });
        assert!(is_clone_finished(&directory));
        assert_eq!(unfinished(), 0, "остатков нет");
    }

    /// Названный порт https - тот же сервер, что и без порта: ни в ссылке, ни в адресе удалённого
    /// он другого не значит.
    #[test]
    fn usual_port_is_the_same_as_none() {
        let root = crate::infra::util::TempDir::new("review-usual-port");
        let run = repository_with_a_commit(&root);
        run(&root, &["remote", "add", "origin", "https://git.invalid"]);
        for (remote, link) in [
            ("git.invalid:443", "git.invalid"),
            ("git.invalid", "git.invalid:443"),
        ] {
            let address = format!("https://{remote}/a/b.git");
            run(&root, &["remote", "set-url", "origin", &address]);
            let link = format!("https://{link}/a/b/-/merge_requests/1");
            let review = git::parse_merge_request(&link).unwrap();
            assert_eq!(review.host, "git.invalid");
            let own = repository(Some(&root), &review, &root.join("cache"));
            assert_eq!(
                own,
                Ok((root.to_path_buf(), "origin".to_owned())),
                "{address}"
            );
        }
    }

    /// `.curlrc` просит идти за перенаправлением, а оно ведёт на чужой сервер.
    #[test]
    fn token_does_not_follow_a_redirect() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let name = "vcs::merge_requests::tests::token_does_not_follow_a_redirect";
        let home = crate::infra::util::TempDir::new("review-redirect");
        fs::write(home.join(".curlrc"), "location\n").unwrap();
        let prefix = format!("NO_PROXY='*' CURL_HOME={}", home.display());
        if !crate::infra::util::is_rerun(&prefix, name) {
            return;
        }
        let [server, foreign_server] = [(); 2].map(|()| TcpListener::bind("127.0.0.1:0").unwrap());
        let foreign_address = foreign_server.local_addr().unwrap();
        let address = format!("http://{}/", server.local_addr().unwrap());
        let redirecting = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let count = stream.read(&mut [0; 4096]).unwrap();
            assert!(count > 0);
            let answer = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{foreign_address}/\r\nContent-Length: 0\r\n\r\n"
            );
            stream.write_all(answer.as_bytes()).unwrap();
        });
        let limit = Duration::from_secs(3);
        let answer = gitlab_answer(&address, "PRIVATE-TOKEN: x", limit, limit * 2);
        redirecting.join().unwrap();
        assert_eq!(answer, Ok((302, String::new())));
        foreign_server.set_nonblocking(true).unwrap();
        assert!(foreign_server.accept().is_err(), "токен ушёл на чужой узел");
    }

    /// Проект клонировали заново: каталог git, на который указывает копия, исчез вместе с прежним.
    #[test]
    fn only_a_worktree_without_its_git_directory_is_orphaned() {
        let root = crate::infra::util::TempDir::new("review-orphan");
        let (origin, view) = (root.join("origin"), root.join("view"));
        assert!(!is_orphaned(&view), "копии ещё нет");
        let run = repository_with_a_commit(&origin);
        let path = view.to_string_lossy().into_owned();
        run(&origin, &["worktree", "add", "-q", "--detach", &path]);
        assert!(!is_orphaned(&view));
        let git_dir = origin.join(".git/worktrees/view");
        fs::write(view.join(".git"), "gitdir: ../origin/.git/worktrees/view\n").unwrap();
        assert!(!is_orphaned(&view), "путь от копии");
        fs::remove_dir_all(git_dir).unwrap();
        assert!(is_orphaned(&view));
        fs::write(view.join(".git"), "битый").unwrap();
        assert!(!is_orphaned(&view));
    }

    #[test]
    fn worktree_whose_checkout_was_interrupted_is_made_again() {
        let root = crate::infra::util::TempDir::new("review-worktree");
        let (origin, view) = (root.join("origin"), root.join("view"));
        let run = repository_with_a_commit(&origin);
        let path = view.to_string_lossy().into_owned();
        let add = ["worktree", "add", "-q", "--detach", &path];
        run(&origin, &add);
        assert!(is_worktree_ready(&origin, &view));
        let lock = origin.join(".git/worktrees/view/locked");
        fs::write(&lock, "нужен").unwrap();
        assert!(is_worktree_ready(&origin, &view), "запер человек");
        fs::write(&lock, "initializing\n").unwrap();
        assert!(!is_worktree_ready(&origin, &view));
        assert!(!view.exists());
        run(&origin, &add);
        assert!(view.join("a").exists());
        fs::write(&lock, "подготовка\n").unwrap();
        fs::remove_file(lock.with_file_name("index")).unwrap();
        assert!(!is_worktree_ready(&origin, &view));
        run(&origin, &add);
        fs::write(view.join(".git"), "битый").unwrap();
        assert!(is_worktree_ready(&origin, &view), "git не ответил");
        assert!(view.join("a").exists());
    }

    #[test]
    fn commit_made_in_the_review_is_noticed() {
        let root = crate::infra::util::TempDir::new("review-commit");
        let (origin, view) = (root.join("origin"), root.join("view"));
        let run = repository_with_a_commit(&origin);
        run(
            &origin,
            &["worktree", "add", "-q", "--detach", &view.to_string_lossy()],
        );
        assert_eq!(lost_commit(&view), Ok(None));
        fs::write(view.join("a"), "b").unwrap();
        run(&view, &["commit", "-q", "-a", "-m", "b"]);
        let commit = run(&view, &["rev-parse", "HEAD"]).trim().to_owned();
        assert_eq!(lost_commit(&view), Ok(Some(commit)));
        run(&view, &["branch", "сохранено"]);
        assert_eq!(lost_commit(&view), Ok(None));
    }
}
