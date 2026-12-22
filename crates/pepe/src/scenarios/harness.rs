//! Помощники сценариев: настоящий исполнитель, поддельная система, сырой ввод.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs, io,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use lsp_types::{
    DocumentSymbolResponse, Position,
    request::{DocumentSymbolRequest, HoverRequest, InlayHintRequest, Request as _},
};
use pepe_core::{Buffer, FileEncoding, Snapshot};
use pepe_lib::{
    config::settings::Settings,
    diag::Problem,
    files::{Trash, file_ops},
    keymap::key_press::{KeyPress, press},
    lsp::{
        self,
        registry::{self, ServerEntry},
    },
    platform::environment,
    search::files::project_files,
    viewers::{
        self,
        archive::{self, ArchiveContents, Format},
        kind::ContentKind,
        pdf::Document,
        preview::{self, PreviewContent},
        preview_images::Images,
    },
};
use pepe_ui::{
    draw::{
        DrawList, Raster,
        parts::{Focus, Tone, row_height},
    },
    keys::{KeyAction, KeyName, Mods, Shortcut},
    picture::Picture,
    text::{Phrase, UiText, t},
};
use serde_json::{Value, json};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::probes::ObserverProbeMsg;
use crate::{
    completion::view::CompletionList,
    config::{
        msg::ConfigMsg,
        view::{Language, ToolCommands, WrapSetting},
    },
    disk::view::PendingWrite,
    exec::{
        ComponentCall, ComponentId, Exec, StoredView,
        input::{self, Action, Button},
        panic_injection::{self, InjectedPanic},
        place_of,
        view::{
            Area, AreaId, AreaKey, EDITOR, FileQuestion, OpenCause, Place, PlaceId, Point, Project,
            Rect, Stack, Window, WindowView,
        },
        work::{FinishedWork, PendingReply, RequestId, SubscriptionId, SubscriptionSender},
    },
    file_ops::view::NameField,
    files::view::{ExpandedFolders, FileTree, TREE, TreeRowView},
    hints::view::{Hover, SignatureHint},
    layout::view::Split,
    panes::view::{ShownFiles, Tabs, tab_bar_area, text_area},
    popup::{
        msg::{Anchor, PopupMsg},
        view::{Dialog, OpenMenu},
    },
    preview::view::PreviewPane,
    search::view::INPUT_LINE,
    search::view::{Prompt, PromptView, SearchKind},
    servers::view::{Outline, Problems, ProblemsView},
    status::view::Notice,
    system::{
        self, ChatEvent, ChatStart, ChatUpdate, CheckJob, CheckResults, ClipboardReadFn,
        ClipboardText, DocumentNotice, FileChange, FileStamp, GrammarPool, HighlightRequest,
        InstallResult, Installable, ParseResult, ProjectMatches, ProjectQuery, Replacement,
        Requirement, RescuedFile, ServerEvent, ServerStart, System, SystemClipboard, WatchEvent,
        store,
    },
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Text, Viewport, search_preview_text},
    },
};

pub const ROW_HEIGHT: f64 = 20.0;
/// Кругов работы до тишины больше этого не бывает.
const MAX_WORK_ROUNDS: usize = 5000;
/// Высота середины заголовка: в ней его кнопки.
pub const TITLE_BUTTON_Y: f64 = 19.0;
pub const WIDTH: f64 = 800.0;
pub const HEIGHT: f64 = 400.0;

/// Имя сервера из записей прогонов.
const RECORDED_SERVER_PREFIX: &str = "подложной сервер ";

/// Начальное состояние записи: отвечает только оно.
#[derive(Default)]
pub struct RecordedMachine {
    /// Программы, которые есть на машине.
    pub programs: Vec<String>,
    /// Ответы серверов по модулям языков.
    pub servers: BTreeMap<usize, BTreeMap<String, Value>>,
}

struct Server {
    start: ServerStart,
    since: Instant,
    docs: BTreeMap<PathBuf, Snapshot>,
    feed: SubscriptionSender<ServerEvent>,
}

impl Server {
    fn language(&self) -> Language {
        server_of(&self.start)
    }
}

/// Первый язык сервера с командой поддельной системы.
fn server_of(start: &ServerStart) -> Language {
    let name = lsp::server_name(&start.command).unwrap();
    let module = match name.strip_prefix(RECORDED_SERVER_PREFIX) {
        Some(module) => module.parse().ok(),
        None => Language::TABLE.iter().position(|(_, it)| *it == name),
    };

    Language::TABLE[module.expect("команду дал поддельная система")].0
}

/// Ответ сервера по параметрам вопроса.
type Computed = Box<dyn Fn(&Value) -> Value + Send>;

/// Ответ сервера, посчитанный и ещё не посланный.
struct DelayedReply {
    id: RequestId,
    send: Box<dyn FnOnce() + Send>,
}

/// Процесс чата: запуск, сказанное ему, ответы на запросы разрешений.
struct Chat {
    start: ChatStart,
    feed: SubscriptionSender<ChatEvent>,
    said: Vec<String>,
    permits: Vec<(String, bool)>,
}

struct FakeState {
    now: Instant,
    watches: BTreeMap<SubscriptionId, (PathBuf, SubscriptionSender<WatchEvent>)>,
    chats: BTreeMap<SubscriptionId, Chat>,
    /// Номер последней сессии чата.
    sessions: u64,
    /// Запуски чатов по порядку.
    started_chats: Vec<ChatStart>,
    services: BTreeMap<SubscriptionId, Server>,
    delayed_replies: Vec<DelayedReply>,
    /// Отменённые вопросы, ответ на которые ещё держался.
    cancelled_requests: usize,
    /// Уведомления серверам: "open a.rs", "change a.rs", "close a.rs".
    notices: Vec<String>,
    started: usize,
    /// Языки, чей сервер упал при запуске: его не поднимает ничто.
    failed_servers: BTreeSet<Language>,
    /// Сколько слежек открыто за всё время.
    watches_opened_total: usize,
    hover_requests: usize,
    reads: usize,
    /// Записи отказывают.
    no_writes: bool,
    /// Чтения отказывают.
    no_reads: bool,
    /// Файл исчезнет перед следующим чтением.
    delete_before_read: bool,
    /// Язык, чьей грамматики нет, и установка, с которой её не нашли.
    missing: Option<(Language, Option<u64>)>,
    /// Разобранные тексты по порядку.
    parsed: Vec<String>,
    /// Программ с этими именами на машине нет.
    missing_programs: Vec<String>,
    /// Проверок окружения было.
    surveys: usize,
    /// Чем кончится установка программы.
    install: InstallResult,
    installs: Vec<Installable>,
    /// Отказ поиска команды сервера.
    no_server: Option<String>,
    /// Запуски серверов по порядку.
    starts: Vec<ServerStart>,
    /// Правки серверам: диапазоном ли каждая.
    ranges: Vec<bool>,
    /// Команды, которые искались.
    provided: Vec<String>,
    /// Что сервер говорит о себе; `None` - на приветствие молчит.
    capabilities: Option<Value>,
    /// Ответы сервера из сценария: метод и ответ или слова отказа.
    replies: Vec<(String, Result<Value, String>)>,
    /// Ответы сервера из сценария, посчитанные по параметрам вопроса.
    computed: Vec<(String, Computed)>,
    /// Вопросы серверам: метод и параметры.
    requests: Vec<(String, Value)>,
    browsed: Vec<String>,
    /// Файлы, отданные программе системы.
    played: Vec<PathBuf>,
    /// Сколько заданий своих проверок прогнано; задание с файлом `упадёт.rs` паникует.
    inspected: usize,
    /// Нарисованные страницы PDF: номер и ширина.
    pages: Vec<(usize, usize)>,
    recorded: Option<RecordedMachine>,
    /// Метка ответов сервера: сменилась - свежий ответ другой при том же вопросе.
    mark: &'static str,
    clipboard: SystemClipboard,
    /// Отказ буфера обмена.
    clipboard_error: Option<String>,
    /// Файл, который сменят снаружи между чтением и записью замены, и его текст.
    changed_during_replace: Option<(PathBuf, String)>,
    /// Обходов проекта и поисков по нему было.
    walks: usize,
    greps: usize,
    /// Поисков, которые начались уже ненужными.
    stale_searches: usize,
    /// Обход говорит, что его обрезали.
    scan_is_truncated: bool,
    /// Прочитанные каталоги по порядку.
    listed: Vec<PathBuf>,
    /// Сколько убрано в корзину; `no_bin` - она отказывает.
    trashed_count: usize,
    no_bin: bool,
    bin_panics: bool,
    git: super::vcs::Git,
    /// Прочитанные файлы по порядку.
    read: Vec<PathBuf>,
    /// Каталог, который выберут в окошке системы.
    chosen: Option<PathBuf>,
    /// Чтение и запись каталога состояния паникуют.
    read_state_panics: bool,
    write_state_panics: bool,
}

pub struct FakeSystem {
    dir: PathBuf,
    /// Каталог состояния: аварийные копии.
    state_dir: PathBuf,
    state: Mutex<FakeState>,
}

impl FakeSystem {
    fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
    }

    /// Байт во всём, что знает сервер: открытые им тексты и остальное с диска.
    fn known_bytes(&self, server: SubscriptionId) -> u64 {
        let state = self.state();
        let docs = state.services.get(&server).map(|service| &service.docs);
        let size = |path: &PathBuf| match docs.and_then(|docs| docs.get(path)) {
            Some(doc) => doc.len_bytes() as u64,
            None => fs::metadata(path).map_or(0, |file| file.len()),
        };

        files(&self.dir).iter().map(size).sum()
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|file| file.path())
        .collect()
}

fn stamp(file: &fs::Metadata) -> FileStamp {
    (file.modified().ok(), file.len())
}

impl FakeSystem {
    /// Каталог корзины: в нём по каталогу на метку.
    fn bin(&self) -> PathBuf {
        self.state_dir.join("корзина")
    }
}

/// Корзина рядом с проектом: в каталоге метки лежат прежний путь и само убранное.
impl Trash for FakeSystem {
    fn trash(&self, path: &Path) -> Result<Option<OsString>, String> {
        let mut state = self.state();
        if state.no_bin {
            return Err("корзина отказала".into());
        }
        state.trashed_count += 1;
        let id = state.trashed_count.to_string();
        let place = self.bin().join(&id);
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join("откуда"), path.to_str().unwrap()).unwrap();
        fs::rename(path, place.join("что")).map_err(|error| error.to_string())?;

        Ok(Some(id.into()))
    }

    fn restore(&self, id: &OsStr) -> Result<(), String> {
        let falls = self.state().bin_panics;
        assert!(!falls, "корзина упала");
        let place = self.bin().join(id);
        let from = fs::read_to_string(place.join("откуда")).map_err(|it| it.to_string())?;
        fs::rename(place.join("что"), from).map_err(|it| it.to_string())?;

        fs::remove_dir_all(place).map_err(|it| it.to_string())
    }
}

impl System for FakeSystem {
    fn now(&self) -> Instant {
        self.state().now
    }

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<pepe_core::DiskEntry>> {
        assert!(!dir.ends_with("упадёт"), "чтение каталога упало");
        self.state().listed.push(dir.to_owned());

        file_ops::read(dir)
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<FileStamp>> {
        match fs::metadata(path) {
            Ok(file) => Ok(Some(stamp(&file))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read(&self, path: &Path, wanted: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)> {
        assert!(!path.ends_with("упадёт.txt"), "чтение упало");
        let mut state = self.state();
        state.reads += 1;
        state.read.push(path.to_owned());
        if std::mem::take(&mut state.delete_before_read) {
            fs::remove_file(path)?;
        }
        if state.no_reads {
            return Err(io::Error::other("нет прав"));
        }
        drop(state);
        let stamp = stamp(&fs::metadata(path)?);

        Ok((ContentKind::read(path, wanted)?, stamp))
    }

    fn write_settings(
        &self,
        file: &Path,
        values: &[(String, Option<String>)],
    ) -> Result<String, String> {
        assert!(!file.ends_with("упадёт.conf"), "запись настроек упала");
        if self.state().no_writes {
            return Err("нет прав".into());
        }

        pepe_lib::files::disk::save::write_settings(file, values)
    }

    fn rescue(&self, root: &Path, text: &Snapshot) {
        store::rescue(Some(&self.state_dir), root, text);
    }

    fn rescued(&self, root: &Path) -> Vec<RescuedFile> {
        store::rescued(Some(&self.state_dir), root)
    }

    fn forget_rescued(&self, root: &Path, files: &[RescuedFile]) {
        store::forget_rescued(Some(&self.state_dir), root, files);
    }

    fn read_state(&self, name: &Path) -> Option<Vec<u8>> {
        assert!(!self.state().read_state_panics, "чтение состояния упало");
        store::read_state(Some(&self.state_dir), name)
    }

    fn write_state(&self, files: &[(PathBuf, Vec<u8>)]) {
        assert!(!self.state().write_state_panics, "запись состояния упала");
        store::write_state(Some(&self.state_dir), files);
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn home(&self) -> Option<PathBuf> {
        None
    }

    fn choose_folder(&self) -> Option<PathBuf> {
        self.state().chosen.clone()
    }

    fn create(&self, path: &Path, text: &str) -> io::Result<()> {
        if self.state().no_writes {
            return Err(io::Error::other("нет прав"));
        }
        pepe_lib::editor::tabs::create(path, text)
    }

    fn write(&self, snapshot: &Snapshot) -> io::Result<FileStamp> {
        assert!(!snapshot.text().contains('§'), "запись упала");
        // Файл с "нельзя" в имени не пишется и у root, которому права не помеха.
        let barred = snapshot.path().to_string_lossy().contains("нельзя");
        if self.state().no_writes || barred {
            return Err(io::Error::other("нет прав"));
        }
        let file = fs::File::create(snapshot.path())?;
        snapshot.write_to(&file)?;

        Ok(stamp(&file.metadata()?))
    }

    /// Грамматики общие у всех сценариев: готовить их долго.
    fn highlight(&self, request: &HighlightRequest, installed: u64) -> Result<ParseResult, String> {
        static HIGHLIGHTING: LazyLock<GrammarPool> = LazyLock::new(GrammarPool::default);
        let name = request.text.path().file_name().unwrap().to_string_lossy();
        assert!(!request.text.text().contains('¶'), "разбор упал");
        let mut state = self.state();
        state.parsed.push(name.into_owned());
        if let Some((language, tried)) = &mut state.missing
            && *language == request.language
            && *tried.get_or_insert(installed) == installed
        {
            return Err("грамматики нет".into());
        }
        drop(state);

        // Разборов разом - не больше потоков сценариев; лишний набор готовится долго, и разбор
        // падает до него.
        let made = HIGHLIGHTING.created_count();
        assert!(
            made <= 64,
            "наборов грамматик приготовлено {made}: разобравший свой не вернул"
        );

        HIGHLIGHTING.parse(request, 0)
    }

    fn copy(&self, clip: ClipboardText) {
        self.state().clipboard.copy(clip);
    }

    fn paste(&self) -> ClipboardReadFn {
        let state = self.state();
        match state.clipboard_error.clone() {
            Some(error) if error.is_empty() => Box::new(|| panic!("чтение буфера упало")),
            Some(error) => Box::new(|| Err(error)),
            None => state.clipboard.paste(),
        }
    }

    fn list_project_files(&self, root: &Path, still: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool) {
        assert!(!root.join("упадёт.txt").exists(), "обход упал");
        let mut state = self.state();
        state.walks += 1;
        let cut = state.scan_is_truncated;
        drop(state);
        let (files, _) = project_files(root, &|| !still());

        (files, cut)
    }

    fn search_project(
        &self,
        grep: &ProjectQuery,
        still: &(dyn Fn() -> bool + Sync),
    ) -> ProjectMatches {
        assert!(!grep.text.contains('¶'), "поиск упал");
        let mut state = self.state();
        state.greps += 1;
        state.stale_searches += usize::from(!still());
        drop(state);
        system::search_project(grep, still)
    }

    fn has_matches(&self, path: &Path, swap: &Replacement) -> bool {
        system::has_matches(path, swap)
    }

    fn replace_in_file(&self, path: &Path, swap: &Replacement) -> Result<usize, String> {
        let text = fs::read_to_string(path).unwrap_or_default();
        assert!(!text.contains('§'), "запись упала");
        let mut state = self.state();
        if state.no_writes {
            return Err(swap.failure_message(path, "нет прав"));
        }
        let meddled = state.changed_during_replace.take_if(|(it, _)| it == path);
        drop(state);

        system::replace_in_file(path, swap, || {
            if let Some((path, text)) = meddled {
                fs::write(path, text).unwrap();
            }
        })
    }

    fn watch(&self, root: PathBuf, feed: SubscriptionSender<WatchEvent>) {
        let mut state = self.state();
        state.watches_opened_total += 1;
        state.watches.insert(feed.id(), (root, feed));
    }

    fn start_server(&self, start: ServerStart, feed: SubscriptionSender<ServerEvent>) {
        let mut state = self.state();
        state.started += 1;
        state.starts.push(start.clone());
        let able = match &state.recorded {
            Some(recorded) => {
                let module = server_of(&start).module();

                Some(json!({"result": recorded.servers[&module]["initialize"]}))
            }
            None => state.capabilities.clone(),
        };
        if let Some(able) = able {
            feed.send(ServerEvent::from_initialize(&mut able.clone()));
        }
        let server = Server {
            start,
            since: state.now,
            docs: BTreeMap::new(),
            feed: feed.clone(),
        };
        state.services.insert(feed.id(), server);
    }

    /// Правка диапазоном обязана давать тот же текст, что и целиком.
    fn notify_server(&self, server: SubscriptionId, note: DocumentNotice) {
        let mut state = self.state();
        let what = match &note {
            DocumentNotice::Open { .. } => "open",
            DocumentNotice::Change { .. } => "change",
            DocumentNotice::Close(_) => "close",
        };
        let path = note.path().to_owned();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        state.notices.push(format!("{what} {name}"));
        if let DocumentNotice::Change { part, .. } = &note {
            state.ranges.push(part.is_some());
        }
        let Some(service) = state.services.get_mut(&server) else {
            return;
        };
        match note {
            DocumentNotice::Open { text, .. } => {
                assert!(service.docs.insert(path, text).is_none(), "второй didOpen");
            }
            DocumentNotice::Change { text, part } => {
                let known = service.docs.insert(path, text.clone());
                let known = known.expect("didChange закрытого").text();
                if let Some((part, range)) = part.and_then(|it| Some((it.clone(), it.range?))) {
                    let (from, to) = (offset(&known, range.start), offset(&known, range.end));
                    let now = [&known[..from], &part.text, &known[to..]].concat();
                    assert_eq!(now, text.text(), "правка диапазоном");
                }
            }
            DocumentNotice::Close(_) => {
                assert!(service.docs.remove(&path).is_some(), "didClose закрытого");
            }
        }
    }

    fn ask_server(
        &self,
        server: SubscriptionId,
        method: &'static str,
        params: Value,
        answer: PendingReply<Result<Value, String>>,
    ) {
        let known = self.known_bytes(server);
        let mut state = self.state();
        state.hover_requests += usize::from(method == HoverRequest::METHOD);
        state.requests.push((method.into(), params.clone()));
        let computed = state.computed.iter().find(|(on, _)| on == method);
        let scripted = state.replies.iter().find(|(on, _)| on == method);
        let said = match scripted {
            _ if computed.is_some() => Ok(computed.map(|(_, reply)| reply(&params)).unwrap()),
            Some((_, said)) => said.clone(),
            None if state.recorded.is_some() => match state.recorded(server, method) {
                Some(said) => Ok(said),
                // Без ответа в записи вопрос ждёт.
                None => return,
            },
            None => Ok(state.said(server, (method, &params), known)),
        };
        state.delayed_replies.push(DelayedReply {
            id: answer.id(),
            send: Box::new(move || answer.send(said)),
        });
    }

    fn find_or_install_server(&self, entry: &ServerEntry) -> Result<Vec<OsString>, String> {
        let mut state = self.state();
        state.provided.push(entry.name.clone());
        if let Some(recorded) = &state.recorded {
            let module = entry.modules[0];
            assert!(
                recorded.servers.contains_key(&module),
                "сервера в записи нет"
            );

            return Ok(vec![format!("{RECORDED_SERVER_PREFIX}{module}").into()]);
        }
        match &state.no_server {
            Some(error) => Err(error.clone()),
            // Модули одной записи делят одну команду.
            None => Ok(vec![Language::MODULES[entry.modules[0]].into()]),
        }
    }

    fn check_environment(&self, claude: &str, servers: &[ServerEntry]) -> Vec<Requirement> {
        let mut state = self.state();
        state.surveys += 1;
        if let Some(recorded) = &state.recorded {
            let here = |name: &str| recorded.programs.iter().any(|it| it == name);
            let ui_style = |name: &str| here(name).then(|| Path::new("/usr/bin").join(name));
            let has = |path: &Path| path.extension().is_some_and(|it| it == "so");
            let grammar = |name: &str| Some(Path::new("/d/grammars").join(format!("{name}.so")));

            return environment::check_environment(
                claude,
                servers,
                ui_style,
                has,
                grammar,
                Path::new("/d"),
            );
        }
        let absent = state.missing_programs.clone();
        let here = |name: &str| !absent.iter().any(|it| it == name);
        let style = |name: &str| here(name).then(|| Path::new("/bin").join(name));
        // Файлы каталога данных - поставленные серверы.
        let has = |path: &Path| here(&path.file_stem().unwrap().to_string_lossy());
        let grammar =
            |name: &str| here(name).then(|| Path::new("/data/grammars").join(format!("{name}.so")));

        environment::check_environment(claude, servers, style, has, grammar, Path::new("/data"))
    }

    fn install(&self, missing: Installable) -> InstallResult {
        let mut state = self.state();
        state.installs.push(missing);

        std::mem::replace(&mut state.install, InstallResult::Done)
    }

    fn open_url(&self, address: &str) -> Result<(), String> {
        self.state().browsed.push(address.to_owned());

        Ok(())
    }

    fn picture(&self, path: &Path) -> Result<Picture, String> {
        assert!(!path.ends_with("упадёт.png"), "чтение картинки упало");

        viewers::picture::open(path)
    }

    /// Поддельные ffprobe и ffmpeg: кадр 2 на 1 и сведения; файл "битое" кадра не даёт.
    fn video_preview(&self, path: &Path) -> Result<(Picture, String), String> {
        let absent = self.state().missing_programs.clone();
        if let Some(name) = ["ffprobe", "ffmpeg"]
            .iter()
            .find(|it| absent.iter().any(|a| a == *it))
        {
            let error = format!("{name}: не найден");
            return Err(Phrase::NeedPackage {
                error: &error,
                package: "ffmpeg",
            }
            .to_string());
        }
        if fs::read_to_string(path).map_err(|error| error.to_string())? == "битое" {
            return Err(t(UiText::FfmpegNoFrame).into());
        }
        let frame = Picture {
            width: 2,
            height: 1,
            pixels: vec![0xff00_0000, 0xffff_ffff],
            frames: Vec::new(),
        };

        Ok((frame, "0:01 · h264".into()))
    }

    fn archive(&self, path: &Path, format: Format) -> (Result<ArchiveContents, String>, String) {
        (archive::list(path, format), archive::target_name(path))
    }

    fn unpack(&self, path: &Path, format: Format) -> (Result<PathBuf, String>, String) {
        let target = archive::target(path);
        let done = archive::extract(path, format, &target).map(|()| target);

        (done, archive::target_name(path))
    }

    fn open_externally(&self, path: &Path) -> Result<(), String> {
        self.state().played.push(path.to_owned());

        Ok(())
    }

    fn git(&self, dir: &Path, arguments: &[&str], limit: Duration) -> Result<String, String> {
        let state = &mut self.state();
        let absent = state.missing_programs.iter().any(|name| name == "git");

        state.git.run(absent, dir, arguments, limit)
    }

    fn checkout(&self, root: &Path, name: &str, remote: bool) -> Result<(), String> {
        self.state().git.checkout(root, name, remote)
    }

    fn prepare_review(
        &self,
        _: Option<&Path>,
        target: &crate::system::ReviewTarget,
        step: &dyn Fn(usize),
    ) -> crate::system::PreparedReview {
        let prepared = self.state().git.prepare(target);
        step(1);

        prepared
    }

    fn open_window(
        &self,
        root: &Path,
        base: Option<&str>,
        label: Option<&str>,
    ) -> Result<(), String> {
        self.state().git.launch(root, base, label)
    }

    fn run_checks(&self, mut job: CheckJob) -> CheckResults {
        let fall = |target: &system::CheckTarget| target.path.ends_with("упадёт.rs");
        assert!(!job.targets.iter().any(fall), "проверка упала");
        let mut state = self.state();
        state.inspected += 1;
        // В записях процессы проверок не запускаются: проверки молчат.
        if state.recorded.is_some() {
            job.checks
                .iter_mut()
                .for_each(|check| check.command = "true".into());
        }
        drop(state);

        pepe_lib::diag::checks::inspect_job(job)
    }

    fn preview(&self, path: &Path, text: &str, mut images: Images) -> (PreviewContent, Images) {
        assert!(!text.contains("упадёт"), "разбор предпросмотра упал");
        let preview = preview::parse(path, text, &mut images);

        (preview, images)
    }

    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), String> {
        Document::open(path)
    }

    /// Поддельная страница: квадрат цвета по номеру.
    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture> {
        let _ = document;
        self.state().pages.push((page, width));

        Some(Picture {
            width,
            height: width,
            pixels: vec![0x0010_2030 + page as u32; width * width],
            frames: Vec::new(),
        })
    }

    fn connections_report(&self, _: Option<&Path>, gitlab: &str) -> String {
        assert!(gitlab != "упадёт", "отчёт о подключениях упал");

        format!("git: есть\nGitLab {gitlab}: нет ключа")
    }

    fn cancel_request(&self, _: SubscriptionId, request: RequestId) {
        let mut state = self.state();
        let before = state.delayed_replies.len();
        state.delayed_replies.retain(|held| held.id != request);
        state.cancelled_requests += before - state.delayed_replies.len();
    }

    fn create_transcript(&self, home: &Path, title: &str) -> Result<PathBuf, String> {
        let mut state = self.state();
        state.sessions += 1;
        let transcript = home.join(format!("{}.md", state.sessions));
        fs::create_dir_all(home).unwrap();
        if !transcript.exists() {
            fs::write(&transcript, title).unwrap();
        }

        Ok(transcript)
    }

    fn start_chat(&self, start: ChatStart, feed: SubscriptionSender<ChatEvent>) {
        let mut state = self.state();
        state.started_chats.push(start.clone());
        let chat = Chat {
            start,
            feed,
            said: Vec::new(),
            permits: Vec::new(),
        };
        state.chats.insert(chat.feed.id(), chat);
    }

    fn send_to_chat(&self, chat: SubscriptionId, text: &str) {
        if let Some(chat) = self.state().chats.get_mut(&chat) {
            chat.said.push(text.to_owned());
        }
    }

    fn answer_permission(&self, chat: SubscriptionId, id: &str, input: Option<Value>) {
        if let Some(chat) = self.state().chats.get_mut(&chat) {
            chat.permits.push((id.to_owned(), input.is_some()));
        }
    }

    fn saved_chats(&self, home: &Path) -> Vec<(PathBuf, String)> {
        system::saved_chats(home)
    }

    fn stop_subscription(&self, id: SubscriptionId) {
        let mut state = self.state();
        assert!(
            state.services.remove(&id).is_some()
                | state.watches.remove(&id).is_some()
                | state.chats.remove(&id).is_some(),
            "погашено неоткрытое"
        );
    }
}

/// Настройки сценариев: включены Rust и Python, у Python сервер `command`.
fn scenario_settings(command: &str) -> Box<Settings> {
    let mut settings = Box::new(Settings::default());
    settings.servers[Language::Python.module()].command = command.into();
    let on = [Language::Rust, Language::Python].map(Language::module);
    settings.languages = std::array::from_fn(|module| on.contains(&module));
    // Поддельной сервер ставит подсказку в начало каждого текста: она сдвигала бы точки сценариев.
    settings.inlays = false;

    settings
}

/// Что поддельный сервер умеет по умолчанию.
pub fn default_capabilities() -> Value {
    json!({"result": {"capabilities": {
        "textDocumentSync": 2,
        "documentSymbolProvider": true,
        "inlayHintProvider": true,
    }}})
}

/// Байт места протокола в тексте.
fn offset(text: &str, at: Position) -> usize {
    let before = text.split_inclusive('\n').take(at.line as usize);
    let start: usize = before.map(str::len).sum();
    let line = text[start..].split('\n').next().unwrap();
    let chars = line.chars().take(lsp::column(line, at.character as usize));

    start + chars.map(char::len_utf8).sum::<usize>()
}

impl FakeState {
    /// Ответ записи на вопрос `method`.
    fn recorded(&self, server: SubscriptionId, method: &str) -> Option<Value> {
        let module = self.services.get(&server)?.language().module();

        self.recorded.as_ref()?.servers[&module]
            .get(method)
            .cloned()
    }

    /// Подсказка - слово и сколько байт во всём проекте видит сервер, структура файла и подсказки в
    /// коде - сколько байт в тексте.
    fn said(&self, server: SubscriptionId, (method, params): (&str, &Value), known: u64) -> Value {
        let mark = self.mark;
        let uri = params["textDocument"]["uri"].as_str().and_then(lsp::path);
        let doc = uri.and_then(|path| self.services.get(&server)?.docs.get(&path));
        let Some(doc) = doc else {
            return Value::Null;
        };
        let zero = json!({"line": 0, "character": 0});
        let size = format!("{} байт{mark}", doc.len_bytes());
        match method {
            HoverRequest::METHOD => {
                let at: Position = serde_json::from_value(params["position"].clone()).unwrap();
                let line = doc.line(at.line as usize);
                let column = lsp::column(&line, at.character as usize);
                let Some((start, end)) = doc.word_at(at.line as usize, column) else {
                    return Value::Null;
                };
                let word: String = line.chars().skip(start).take(end - start).collect();

                json!({"contents": format!("{word}{mark} {known}")})
            }
            DocumentSymbolRequest::METHOD => {
                let range = json!({"start": zero, "end": zero});

                json!([{"name": size, "kind": 5, "range": range, "selectionRange": range}])
            }
            InlayHintRequest::METHOD => json!([{"position": zero, "label": size}]),
            _ => Value::Null,
        }
    }
}

/// Имя первой части структуры файла.
pub fn outline(shape: &DocumentSymbolResponse) -> &str {
    match shape {
        DocumentSymbolResponse::Nested(parts) => &parts[0].name,
        DocumentSymbolResponse::Flat(parts) => &parts[0].name,
    }
}

impl Drop for FakeSystem {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
        let _ = fs::remove_dir_all(&self.state_dir);
    }
}

pub struct Harness {
    pub exec: Exec,
    pub system: Arc<FakeSystem>,
    reversed: bool,
    /// Точка прошлого нажатия.
    pressed: Option<Point>,
}

/// Окно без фокуса при масштабе 1.
pub fn window(width: f64, height: f64) -> WindowView {
    WindowView {
        width,
        height,
        scale: 1.0,
        maximized: false,
        focused: false,
    }
}

/// Строки списка: прямоугольник и текст.
pub fn lines(list: &DrawList) -> Vec<(Rect, String)> {
    let texts = list.texts().into_iter();
    // Номер строки рисуется тем же начертанием, что и код, но приглушённым или цветом курсора.
    let numbers = [
        pepe_ui::draw::DEFAULT_STYLE.theme.dim,
        pepe_ui::draw::DEFAULT_STYLE.theme.accent,
    ];

    texts
        .filter(|it| !numbers.contains(&it.color) || !it.text.chars().all(|it| it.is_ascii_digit()))
        .map(|it| {
            let rect = Rect::new(it.left.into(), it.top.into(), it.width.into(), ROW_HEIGHT);

            (rect, it.text.to_owned())
        })
        .collect()
}

/// Компоненты редактора, без тестовых.
pub fn owners() -> impl Iterator<Item = ComponentId> {
    let probe = |component: &ComponentId| {
        [ComponentId::EchoProbe, ComponentId::ObserverProbe].contains(component)
    };

    ComponentId::ALL
        .iter()
        .copied()
        .filter(move |part| !probe(part))
}

/// Сценарий в двух порядках получателей и итогов работы; после него - общая проверка.
pub fn in_both_orders(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::new(files, reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Кнопка закрытия окна в списке действий.
pub const CLOSE: &str = "закрыть";

/// Нажатие по имени: символ набирается, остальное - сочетание на раскладке US.
pub fn pressed(name: &str) -> KeyPress {
    match name.chars().count() {
        1 => press::text(name),
        _ => press::pressed(name),
    }
}

/// Модификаторы по именам через плюс.
pub fn mods(names: &str) -> Mods {
    let held = Mods::NAMES
        .iter()
        .filter(|(_, name)| names.split('+').any(|it| it == *name));

    held.fold(Mods::NONE, |all, (one, _)| all.with(*one))
}

/// Точка области: ряд и ячейка.
pub fn spot(exec: &Exec, area: &AreaKey, row: usize, cell: usize) -> Point {
    let place = place_of(exec, area).unwrap();
    assert!(!place.is_empty(), "область {area:?} скрыта");

    let views = exec.views();
    let width = f64::from(views.fonts().cell(views.style().scale));
    let left = match &area.area {
        AreaId::Text(path) => views
            .read::<Viewport>(path)
            .map_or(0.0, |it| it.grid.gutter.into()),
        _ => 0.0,
    };

    Point {
        x: place.x + left + (cell as f64 + 0.25) * width,
        y: place.y + (row as f64 + 0.5) * views.style().line() as f64,
    }
}

impl Harness {
    pub fn new(files: &[(&str, &str)], reversed: bool) -> Self {
        Harness::with_dirs(files, &[], reversed)
    }

    /// В проекте ещё пустые каталоги `dirs`.
    pub fn with_dirs(files: &[(&str, &str)], dirs: &[&str], reversed: bool) -> Self {
        let mut h = Harness::not_started(files, reversed);
        for dir in dirs {
            fs::create_dir(h.path(dir)).unwrap();
        }
        h.begin();

        h
    }

    /// Окно открыто, настройки и их файл пришли.
    pub fn begin(&mut self) {
        self.exec.start();
        self.configured();
    }

    /// Окно просмотра ветки, как запуск с ревизией: `Session` знает о нём с начала.
    pub fn begin_review(&mut self) {
        self.exec.start();
        self.exec.send(crate::session::msg::SessionMsg::Review);
        self.configured();
    }

    fn configured(&mut self) {
        self.exec
            .send(ConfigMsg::Settings(scenario_settings("pylsp")));
        let file = self.settings_file();
        self.exec.send(ConfigMsg::SettingsPath {
            shown: file.display().to_string(),
            file: Some(file),
            home: None,
        });
        self.settle();
    }

    /// Файл настроек сценария: рядом с проектом, не в нём.
    pub fn settings_file(&self) -> PathBuf {
        self.system
            .dir
            .with_extension("config")
            .join("settings.conf")
    }

    /// Окно ещё не открыто.
    pub fn not_started(files: &[(&str, &str)], reversed: bool) -> Self {
        Harness::with_project(Harness::folder(files), window(WIDTH, HEIGHT), reversed)
    }

    /// Свой каталог сценария с файлами `files`; каталог состояния - рядом, `.state`.
    pub fn folder(files: &[(&str, &str)]) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("pepe-{}-{number}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        dir
    }

    /// Окно `window` проекта `dir`, ещё не открытое.
    pub fn with_project(dir: PathBuf, window: WindowView, reversed: bool) -> Self {
        Harness::with_root(dir.clone(), dir, window, reversed)
    }

    /// Окно `window` с корнем проекта `root`, каталог сценария - `dir`.
    pub fn with_root(dir: PathBuf, root: PathBuf, window: WindowView, reversed: bool) -> Self {
        panic_injection::inject(None);
        // Стенограммы чатов потока теста - заново.
        pepe_lib::chat::fresh();
        let state = FakeState {
            now: Instant::now(),
            watches: BTreeMap::new(),
            chats: BTreeMap::new(),
            sessions: 0,
            started_chats: Vec::new(),
            services: BTreeMap::new(),
            delayed_replies: Vec::new(),
            cancelled_requests: 0,
            notices: Vec::new(),
            started: 0,
            failed_servers: BTreeSet::new(),
            watches_opened_total: 0,
            hover_requests: 0,
            reads: 0,
            no_writes: false,
            no_reads: false,
            delete_before_read: false,
            missing: None,
            parsed: Vec::new(),
            missing_programs: Vec::new(),
            surveys: 0,
            install: InstallResult::Done,
            installs: Vec::new(),
            no_server: None,
            starts: Vec::new(),
            ranges: Vec::new(),
            provided: Vec::new(),
            capabilities: Some(default_capabilities()),
            replies: Vec::new(),
            computed: Vec::new(),
            requests: Vec::new(),
            browsed: Vec::new(),
            played: Vec::new(),
            inspected: 0,
            pages: Vec::new(),
            recorded: None,
            mark: "",
            clipboard: SystemClipboard::default(),
            clipboard_error: None,
            changed_during_replace: None,
            walks: 0,
            greps: 0,
            stale_searches: 0,
            scan_is_truncated: false,
            listed: Vec::new(),
            trashed_count: 0,
            no_bin: false,
            bin_panics: false,
            git: super::vcs::Git::default(),
            read: Vec::new(),
            chosen: None,
            read_state_panics: false,
            write_state_panics: false,
        };
        let system = Arc::new(FakeSystem {
            dir: dir.clone(),
            state_dir: dir.with_extension("state"),
            state: Mutex::new(state),
        });
        let exec = Exec::new(system.clone(), root, window, reversed);

        Harness {
            exec,
            system,
            reversed,
            pressed: None,
        }
    }

    /// Правда одна у всех: вкладки и тексты, вопросы и тексты, подписки у исполнителя и у системы;
    /// `changed` повторяем.
    pub fn check(&mut self) {
        self.settle();
        if self.exec.should_close() {
            return;
        }
        let parts: Vec<ComponentId> = owners().collect();
        assert!(
            self.exec.resend_changes_nothing(&parts),
            "повтор changed сменил опубликованное"
        );
        self.settle();

        let views = self.exec.views();
        let texts: BTreeSet<&PathBuf> = views.ids::<Text>().collect();
        let tab = |id: &PlaceId| match &id.area.area {
            AreaId::Text(path) if id.parent == EDITOR => Some(path.clone()),
            _ => None,
        };
        let tabs: BTreeSet<PathBuf> = views.ids::<Place>().filter_map(tab).collect();
        assert!(tabs.iter().eq(texts.iter().copied()), "{tabs:?} {texts:?}");
        for (path, opened) in self.exec.tabs() {
            assert_eq!(
                views.read::<Text>(&path).unwrap().opened,
                opened,
                "{path:?}"
            );
        }
        let peeked = |path: &PathBuf| {
            let mut places = views.ids::<Place>();
            let over = |id: &&PlaceId| views.read::<Place>(id).is_some_and(|it| it.on_top);

            places.any(|id| id.area == text_area(path.clone()) && over(&id))
        };
        for path in &texts {
            let temporary = views.read::<Text>(path).unwrap().temporary;
            assert!(
                !temporary || peeked(path),
                "временный без предпросмотра {path:?}"
            );
        }
        let shown = views
            .read::<ShownFiles>(&())
            .unwrap()
            .shown
            .iter()
            .flatten();
        for path in shown {
            assert!(texts.contains(path), "показан закрытый {path:?}");
        }
        for (_, path) in views.ids::<FileQuestion>() {
            assert!(texts.contains(path), "вопрос о закрытом {path:?}");
        }
        assert!(
            views.ids::<PendingWrite>().next().is_none(),
            "запись не кончилась"
        );

        let state = self.system.state();
        let opened: BTreeSet<SubscriptionId> = state
            .watches
            .keys()
            .chain(state.services.keys())
            .chain(state.chats.keys())
            .copied()
            .collect();
        assert!(
            opened.iter().eq(self.exec.subscriptions().iter()),
            "подписки"
        );
        // Каталог `.git` репозитория слушает `Vcs`, когда узнал о нём.
        let git = views.read::<Project>(&()).map(|root| root.join(".git"));
        let mut heard: Vec<&Path> = state.watches.values().map(|(dir, _)| &**dir).collect();
        heard.retain(|dir| Some(*dir) != git.as_deref());
        heard.sort();
        // Без проекта слушать нечего.
        let root = views.read::<Project>(&()).into_iter();
        let root = root.filter(|root| !root.as_os_str().is_empty());
        let shown = root.chain(views.read::<ExpandedFolders>(&()).unwrap());
        let shown = shown.map(PathBuf::as_path);
        let shown: BTreeSet<&Path> = shown
            .chain(texts.iter().filter_map(|it| it.parent()))
            .collect();
        assert!(
            heard.iter().eq(shown.iter()),
            "слежка {heard:?}, показано {shown:?}"
        );
        let mut languages: Vec<Language> = state.services.values().map(Server::language).collect();
        languages.sort();
        let count = languages.len();
        languages.dedup();
        assert_eq!(languages.len(), count, "серверов языка больше одного");
        for path in texts {
            let language = views.read::<Text>(path).and_then(|text| text.language);
            let Some(language) = language.filter(|_| state.no_server.is_none()) else {
                continue;
            };
            let custom = &views.read::<ToolCommands>(&()).unwrap().servers;
            let Some(entry) = registry::entry(language.module(), custom) else {
                continue;
            };
            let first = Language::TABLE[entry.modules[0]].0;
            if !state.missing_programs.contains(&entry.name) {
                let up = languages.contains(&first) != state.failed_servers.contains(&first);
                assert!(up, "нет сервера {path:?}");
            }
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.system.dir.join(name)
    }

    /// Настройки по умолчанию с правкой `change`.
    pub fn configure(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = Box::new(Settings::default());
        // Подсказки в коде в сценариях выключены, как в `scenario_settings`.
        settings.inlays = false;
        change(&mut settings);
        self.exec.send(ConfigMsg::Settings(settings));
        self.settle();
    }

    /// Сочетание Ctrl+Alt+K - действию `act`.
    pub fn bind(&mut self, act: KeyAction) {
        let shortcut = Shortcut::new(Mods::CTRL.with(Mods::ALT), KeyName::Letter(b'K'));
        self.configure(|settings| settings.keymap.set(act, vec![shortcut]).unwrap());
    }

    /// Размер окна.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.exec.window(window(width, height));
    }

    /// Точка внутри вкладки файла `name`: на её имени.
    pub fn tab(&self, name: &str) -> Point {
        let names = [false, true].map(|right| self.rows(&tab_bar_area(right)));
        let found = names.iter().flatten().find(|(_, text)| text == name);
        let (rect, _) = found.unwrap_or_else(|| panic!("вкладки {name} не видно: {names:?}"));

        Point {
            x: rect.x + 2.0,
            y: rect.y + 5.0,
        }
    }

    /// Вкладки панелей: "a *b|c" - показанные со звёздочкой, активная панель с "!".
    pub fn tabs(&self) -> String {
        let (tabs, shown) = self
            .see::<Tabs>(&())
            .zip(self.see::<ShownFiles>(&()))
            .unwrap();
        let row = |side: usize| {
            let names = tabs.tabs[side].iter().map(|path| {
                let star = if shown.shown[side].as_ref() == Some(path) {
                    "*"
                } else {
                    ""
                };

                format!("{star}{}", path.file_name().unwrap().to_string_lossy())
            });
            let own = if usize::from(shown.right_active) == side {
                "!"
            } else {
                ""
            };

            format!("{own}{}", names.collect::<Vec<_>>().join(" "))
        };

        [row(0), row(1)].join("|")
    }

    /// Строки, нарисованные в первом месте области: прямоугольник ряда и текст.
    pub fn rows(&self, area: &AreaKey) -> Vec<(Rect, String)> {
        self.exec.drawn(area).next().map(lines).unwrap_or_default()
    }

    pub fn text_area(&self, name: &str) -> AreaKey {
        text_area(self.path(name))
    }

    /// Работа очередей работ и пришедшее до тишины; ответы сервера держатся до `reply`. Тишины нет
    /// за `MAX_WORK_ROUNDS` кругов - работа порождает сама себя.
    pub fn work(&mut self) {
        let mut last = Vec::new();
        for _ in 0..MAX_WORK_ROUNDS {
            let works = self.exec.take_works();
            let names: Vec<_> = works.iter().map(|it| (it.queue(), it.name())).collect();
            let finished: Vec<_> = works
                .into_iter()
                .map(|work| work.run(&*self.system))
                .collect();
            let idle = finished.is_empty();
            self.finish(finished);
            if !self.exec.receive_background() && idle {
                return;
            }
            last = names;
        }
        panic!("работа не стихает за {MAX_WORK_ROUNDS} кругов, последние: {last:?}");
    }

    /// Сервер отдаёт все ответы, что держал, и они доставлены; `false` - держать было нечего.
    pub fn reply(&mut self) -> bool {
        let any = self.release();
        self.work();

        any
    }

    /// Ответы сервера доставлены, очереди работ стоят.
    pub fn release(&mut self) -> bool {
        let mut held = std::mem::take(&mut self.system.state().delayed_replies);
        if self.reversed {
            held.reverse();
        }
        let any = !held.is_empty();
        held.into_iter().for_each(|held| (held.send)());
        while self.exec.receive_background() {}

        any
    }

    /// Всё начатое до тишины.
    pub fn settle(&mut self) {
        self.work();
        while self.reply() {}
    }

    /// Работы очередей исполнены, итоги ещё не доставлены.
    pub fn run_works(&mut self) -> Vec<FinishedWork> {
        self.exec
            .take_works()
            .into_iter()
            .map(|work| work.run(&*self.system))
            .collect()
    }

    pub fn finish(&mut self, mut finished: Vec<FinishedWork>) {
        if self.reversed {
            finished.reverse();
        }
        for done in finished {
            self.exec.work_finished(done);
        }
    }

    /// Просьба открыть файл в панели с фокусом, в соседней - с `aside`.
    pub fn ask_open(&mut self, name: &str, aside: bool) {
        let (path, at) = (self.path(name), None);
        let how = OpenParams {
            in_other_pane: aside,
            show: true,
            ..OpenParams::default()
        };
        self.exec.send(TextsMsg::Open { path, at, how });
    }

    /// Файл или папка переехали: на диске, затем событием.
    pub fn rename(&mut self, old: &str, new: &str) {
        let (old, new) = (self.path(old), self.path(new));
        fs::rename(&old, &new).unwrap();
        self.exec.send(ObserverProbeMsg::Moved { old, new });
    }

    /// Файл открыт, всё начатое кончено.
    pub fn open(&mut self, name: &str, aside: bool) {
        self.ask_open(name, aside);
        self.settle();
    }

    /// Файл открыт строкой "открыть файл"; его чтение ждёт `work`.
    pub fn open_typed(&mut self, name: &str) {
        self.key("Ctrl+Shift+N");
        self.type_in(name);
        self.work();
        self.key("Enter");
    }

    /// Набирает `text` по символу.
    pub fn type_in(&mut self, text: &str) {
        for sign in text.chars() {
            self.key(&sign.to_string());
        }
    }

    /// Открытая строка поиска.
    pub fn prompt(&self) -> Option<&PromptView> {
        self.see::<Prompt>(&())
    }

    /// Окошко поиска по проекту ищет `text`; найденное пришло, прочее начатое ждёт `work`.
    pub fn grep(&mut self, text: &str) {
        let open = self.prompt().is_some_and(|it| it.kind == SearchKind::Grep);
        if !open || self.focus() != INPUT_LINE {
            self.key("Ctrl+Shift+F");
        }
        self.key("Ctrl+A");
        self.type_in(text);
        self.wait(120);
        let found = self.run_works();
        self.finish(found);
    }

    /// Файл `name` - в предпросмотре окошка поиска по проекту: ищется его первое слово.
    pub fn peek(&mut self, name: &str) {
        let (path, text) = (self.path(name), self.on_disk(name));
        let word = |sign: char| !sign.is_alphanumeric();
        let word = text.split(word).find(|it| !it.is_empty()).unwrap();
        self.grep(word);
        for _ in 0..self.prompt().unwrap().rows.unwrap().count {
            if search_preview_text(&self.exec.views()) == Some(&path) {
                return;
            }
            self.key("Down");
        }
        assert_eq!(
            search_preview_text(&self.exec.views()),
            Some(&path),
            "не найден"
        );
    }

    /// Слова строки ввода и её списка для итогов записей; `was` - прежние слова списка: он
    /// помнится и после закрытия строки.
    pub fn prompted(&self, was: &str) -> [(&'static str, String); 2] {
        if let Some(words) = self.branches() {
            return [("строка", words), ("список", String::new())];
        }
        if let Some(asking) = crate::status::view::open_input_line(&self.exec.views()) {
            let (label, text) = (&asking.label, &asking.text);
            let words = format!("{label} {text:?} [false, false, false] замена в фокусе false");

            return [("строка", words), ("список", was.into())];
        }
        let Some(line) = self.prompt() else {
            // Поле имени в дереве - такая же строка.
            let naming = self.see::<NameField>(&()).map(|naming| {
                let (label, text) = (t(UiText::Name), &naming.text);

                format!("{label} {text:?} [false, false, false] замена в фокусе false")
            });
            // Поле узла GitLab - тоже строка.
            let screen = self.see::<crate::settings_screen::view::SettingsState>(&());
            let gitlab = screen.and_then(|it| it.gitlab.as_ref()).map(|text| {
                let label = t(UiText::AskGitlab);

                format!("{label} {text:?} [false, false, false] замена в фокусе false")
            });
            let naming = naming.or(gitlab);

            return [
                ("строка", naming.unwrap_or_default()),
                ("список", was.into()),
            ];
        };
        let label = t(match line.kind {
            SearchKind::Find => UiText::AskFind,
            SearchKind::Grep => UiText::AskGrep,
            SearchKind::File => UiText::AskFile,
        });
        let with = line
            .replacement
            .as_ref()
            .map(|with| format!(" -> {with:?}"));
        let (text, switches, on) = (&line.text, line.switches, line.replace_focused);
        let with = with.unwrap_or_default();
        let words = format!("{label} {text:?}{with} {switches:?} замена в фокусе {on}");
        let rows = line.rows.filter(|_| line.kind == SearchKind::File);
        let listed = rows.map(|rows| match rows.count {
            0 => String::new(),
            count => format!("{count} строк, выбрана {}, в панели false", rows.selected),
        });

        [("строка", words), ("список", listed.unwrap_or(was.into()))]
    }

    /// Окошко веток словами строки ввода: вид и набранное; без git веток в нём нет.
    fn branches(&self) -> Option<String> {
        let line = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::InputLine,
        };
        let cause = self.see::<Area>(&line)?.cause.as_ref()?;
        let label = match cause.action {
            Action::Key(KeyAction::GitBranches) => UiText::AskBranch,
            _ => UiText::AskCheckout,
        };
        // Поле - первая надпись окошка; пустое показывает подсказку.
        let typed = self.rows(&line).into_iter().next().map(|(_, text)| text);
        let typed = typed
            .filter(|it| it != t(UiText::Branch))
            .unwrap_or_default();

        Some(format!(
            "{} {typed:?} [false, false, false] замена в фокусе false",
            t(label)
        ))
    }

    /// Обходов проекта и поисков по нему с прошлого вызова.
    pub fn walks(&self) -> (usize, usize) {
        let mut state = self.system.state();

        (
            std::mem::take(&mut state.walks),
            std::mem::take(&mut state.greps),
        )
    }

    /// Поисков по проекту с прошлого вызова, которые взялись уже отменёнными.
    pub fn stale_searches(&self) -> usize {
        std::mem::take(&mut self.system.state().stale_searches)
    }

    /// Обход проекта говорит, что его обрезали.
    pub fn truncate_scans(&self) {
        self.system.state().scan_is_truncated = true;
    }

    /// Файл `name` сменят снаружи на `text` посреди его замены.
    pub fn change_during_replace(&self, name: &str, text: &str) {
        self.system.state().changed_during_replace = Some((self.path(name), text.into()));
    }

    pub fn close(&mut self, name: &str) {
        let paths = vec![self.path(name)];
        self.exec.send(TextsMsg::Close { paths });
    }

    pub fn see<K: StoredView>(&self, id: &K::Id) -> Option<&K::Value> {
        self.exec.read::<K>(id)
    }

    pub fn text(&self, name: &str) -> String {
        self.see::<Text>(&self.path(name))
            .map_or("<закрыт>".into(), |it| it.snapshot.text())
    }

    pub fn dirty(&self, name: &str) -> bool {
        self.see::<Text>(&self.path(name))
            .is_some_and(|text| text.dirty)
    }

    /// Видимые строки дерева: "src>" - свёрнут, "src<" - раскрыт, "*" - выделена; отступ - уровень.
    pub fn tree(&self) -> Vec<String> {
        let lines = self.see::<FileTree>(&()).expect("дерево").lines.iter();
        let line = |line: &TreeRowView| {
            let name = line.path.file_name().unwrap().to_string_lossy();
            let sign = match (line.dir, line.open) {
                (false, _) => "",
                (true, false) => ">",
                (true, true) => "<",
            };
            let mark = if line.marked { "*" } else { "" };

            format!("{}{name}{sign}{mark}", " ".repeat(line.depth))
        };

        lines.map(line).collect()
    }

    /// Дерево и панель файлов словами итогов записей.
    pub fn tree_words(&self) -> String {
        let tree = self.see::<FileTree>(&()).expect("дерево");

        format!(
            "клавиши {}, строк {}, выбрана {:?}, отмечено {}",
            tree.has_focus, tree.count, tree.selected, tree.marked
        )
    }

    /// Панель файлов и есть ли предпросмотр справа.
    pub fn panel_words(&self) -> String {
        let previewed = self.see::<PreviewPane>(&()).is_some_and(Option::is_some);

        format!(
            "{} {previewed}",
            self.see::<Split>(&()).expect("раскладка").panel
        )
    }

    /// Точка строки дерева с путём `name` от корня.
    pub fn row(&self, name: &str) -> Point {
        let (tree, path) = (self.see::<FileTree>(&()).expect("дерево"), self.path(name));
        let place = place_of(&self.exec, &TREE).expect("место дерева");
        let line = tree.lines.iter().position(|line| line.path == path);
        let line = line.unwrap_or_else(|| panic!("{name}: {:?}", self.tree()));
        let row = row_height(self.exec.views().style().scale.ui) as f64;

        Point {
            x: place.x + 100.0,
            y: place.y + (line as f64 - tree.top.fract() + 0.5) * row,
        }
    }

    /// Щелчок по строке дерева; начатое им кончено.
    pub fn click_row(&mut self, name: &str) {
        self.click_at(self.row(name), Button::Left);
        self.settle();
    }

    /// Строка дерева выбрана одна, фокус у дерева; каталог не раскрывается, файл не открывается.
    pub fn choose(&mut self, name: &str) {
        let at = self.row(name);
        self.exec.press(at, Button::Right);
        self.exec.release(at, Button::Right);
        self.key("Esc");
        assert_eq!(self.focus(), TREE);
    }

    /// Строку `from` перетаскивают к `to` и отпускают.
    pub fn drag_row(&mut self, from: &str, to: Point) {
        self.exec.press(self.row(from), Button::Left);
        self.exec.move_pointer(to);
        self.exec.release(to, Button::Left);
    }

    /// Нажатие: "Ctrl+Z", "Alt+Enter", "F3", "x". Начатая им работа ждёт `work`.
    pub fn key(&mut self, name: &str) {
        self.exec.key(&pressed(name));
    }

    /// Нажатие, которое повторяет удержание клавиши.
    pub fn repeat(&mut self, name: &str) {
        let mut press = pressed(name);
        press.repeat = true;
        self.exec.key(&press);
    }

    /// Зажатые модификаторы: "Ctrl+Shift"; пусто - отпущены.
    pub fn hold(&mut self, names: &str) {
        self.exec.modifiers(mods(names));
    }

    /// Верх области текста `name`.
    pub fn top(&self, name: &str) -> f64 {
        crate::exec::place_of(&self.exec, &self.text_area(name)).map_or(0.0, |place| place.y)
    }

    /// Точка области: ряд и ячейка.
    pub fn at(&self, area: &AreaKey, row: usize, cell: usize) -> Point {
        spot(&self.exec, area, row, cell)
    }

    /// Середина подписи `text`, нарисованной в области.
    pub fn label(&self, area: &AreaKey, text: &str) -> Point {
        let rows = self.rows(area);
        let found = rows.iter().find(|(_, label)| label == text);
        let (
            Rect {
                x,
                y,
                width,
                height,
            },
            _,
        ) = found.unwrap_or_else(|| panic!("{text}: {rows:?}"));

        Point {
            x: x + width / 2.0,
            y: y + height / 2.0,
        }
    }

    /// Щелчок по подписи `text` области.
    pub fn click_label(&mut self, area: &AreaKey, text: &str) {
        let at = self.label(area, text);
        self.click_at(at, Button::Left);
    }

    pub fn click(&mut self, area: &AreaKey, row: usize, cell: usize) {
        let at = self.at(area, row, cell);
        self.click_at(at, Button::Left);
    }

    /// Фокус у текста `name` под строкой поиска, курсор - в его начале.
    pub fn focus_text_below(&mut self, name: &str) {
        let area = self.text_area(name);
        self.click(&area, 12, 0);
        assert_eq!(self.focus(), area);
        self.key("Ctrl+Home");
    }

    /// Щелчок; повторный в той же точке - не двойной: между ними проходит время.
    pub fn click_at(&mut self, at: Point, button: Button) {
        if self.pressed == Some(at) {
            self.advance_and_wake(Duration::from_secs(1));
        }
        self.pressed = Some(at);
        self.click_times(at, button, 1);
    }

    /// `times` щелчков подряд.
    pub fn click_times(&mut self, at: Point, button: Button, times: usize) {
        for _ in 0..times {
            self.exec.press(at, button);
            self.exec.release(at, button);
        }
    }

    /// Клавиша или кнопка окна `CLOSE`.
    pub fn act(&mut self, name: &str) {
        match name {
            CLOSE => self.quit(),
            key => self.key(key),
        }
    }

    /// Просьба закрыть окно.
    pub fn quit(&mut self) {
        self.exec.close_requested();
    }

    /// Щелчки колеса в точке `at`, по три ряда вниз каждый.
    pub fn wheel(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(0.0, -clicks);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Щелчки колеса вбок, по три ячейки вправо каждый.
    pub fn sideways(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(-clicks, 0.0);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Пальцы на тачпаде прошли `by` точек; `None` - оторваны.
    pub fn touch(&mut self, at: Point, by: Option<(f64, f64)>) {
        let phase = match by {
            Some(_) => TouchPhase::Moved,
            None => TouchPhase::Ended,
        };
        let delta = MouseScrollDelta::PixelDelta(by.unwrap_or_default().into());
        self.exec.wheel(at, delta, phase);
    }

    /// Указатель над местом текста и постоял там, сколько ждёт подсказка о слове.
    pub fn point(&mut self, name: &str, row: usize, cell: usize) {
        let at = self.at(&self.text_area(name), row, cell);
        self.exec.move_pointer(at);
        self.advance_and_wake(pepe_lib::hints::hover::HOVER_DELAY);
    }

    pub fn close_button(&mut self) {
        self.click_at(
            Point {
                x: WIDTH - 16.0,
                y: TITLE_BUTTON_Y,
            },
            Button::Left,
        );
    }

    /// Сколько заданий своих проверок прогнано.
    pub fn inspected(&self) -> usize {
        self.system.state().inspected
    }

    /// Середина отметки замечаний строки `line` текста `name` без свёрток и переноса.
    pub fn problem_mark(&self, name: &str, line: usize) -> Point {
        let place = place_of(&self.exec, &self.text_area(name)).unwrap();
        let rows = self
            .see::<Text>(&self.path(name))
            .unwrap()
            .snapshot
            .line_count();
        let views = self.exec.views();
        let style = views.style();
        let height = place.area().height;
        let top =
            pepe_ui::draw::scrollbar::mark_at((line, rows), (height, style.line()), style.scale.ui);
        let thick = style.scale.size(pepe_ui::draw::scrollbar::MARK_THICK) as f64;

        Point {
            x: place.x + place.width - 1.0,
            y: place.y + f64::from(top) + thick / 2.0,
        }
    }

    /// Меню из двух действий у курсора текста `name`: открыто не кнопкой меню.
    pub fn menu_at_caret(&mut self, name: &str) {
        let path = self.path(name);
        let caret = self.see::<Caret>(&path).unwrap().position;
        let cause = OpenCause {
            action: input::Action::Key(KeyAction::CodeFixes),
            spot: input::HitSpot::Keyboard,
        };
        self.exec.send(PopupMsg::Menu {
            cause,
            area: text_area(path.clone()),
            anchor: Anchor::Text(path, (caret.line, caret.column)),
            acts: vec![KeyAction::EditUndo, KeyAction::FindInFile],
            enabled: Vec::new(),
        });
        self.settle();
    }

    pub fn menu_button(&mut self) {
        self.click_at(
            Point {
                x: 5.0,
                y: TITLE_BUTTON_Y,
            },
            Button::Left,
        );
    }

    /// Часы системы ушли вперёд, исполнителя не будят.
    pub fn advance_clock(&self, time: Duration) {
        self.system.state().now += time;
    }

    pub fn advance_and_wake(&mut self, time: Duration) {
        self.advance_clock(time);
        self.exec.wake();
    }

    /// Прошло `ms` миллисекунд.
    pub fn wait(&mut self, ms: u64) {
        self.advance_and_wake(Duration::from_millis(ms));
    }

    /// Файл сменили снаружи, слежка ещё молчит.
    pub fn rewrite(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    /// Слежка сказала об изменениях.
    pub fn watched(&mut self, names: &[&str]) {
        let names: Vec<(&str, bool)> = names.iter().map(|name| (*name, true)).collect();
        self.watched_as(&names);
    }

    /// То же; с каждым - появился ли он, пропал или только переписан. Слышат о пути только те, кто
    /// следит за его каталогом.
    pub fn watched_as(&mut self, names: &[(&str, bool)]) {
        for (dir, feed) in self.feeds() {
            let changes = names.iter().map(|&(name, presence)| FileChange {
                path: self.path(name),
                existence_changed: presence,
            });
            let inside: Vec<FileChange> = changes
                .filter(|change| change.path.parent() == Some(&dir))
                .collect();
            if !inside.is_empty() {
                feed.send(WatchEvent::Paths(inside));
            }
        }
    }

    /// Слежка потеряла часть событий.
    pub fn watch_lost(&mut self) {
        let feeds = self.feeds();
        feeds[0].1.send(WatchEvent::EventsLost);
    }

    /// Слежки по каталогам.
    fn feeds(&self) -> Vec<(PathBuf, SubscriptionSender<WatchEvent>)> {
        self.system.state().watches.values().cloned().collect()
    }

    /// Следующее чтение файла не застанет: он исчез после взятия отметки.
    pub fn delete_on_next_read(&mut self) {
        self.system.state().delete_before_read = true;
    }

    /// Запись файлов отказывает (`off`) или удаётся.
    pub fn no_writes(&self, off: bool) {
        self.system.state().no_writes = off;
    }

    /// За сколькими каталогами следят сейчас.
    pub fn heard_dirs(&self) -> usize {
        self.system.state().watches.len()
    }

    /// Корзина отказывает (`off`) или берёт.
    pub fn no_bin(&self, off: bool) {
        self.system.state().no_bin = off;
    }

    /// Возврат из корзины паникует (`falls`) или удаётся.
    pub fn make_bin_panic(&self, falls: bool) {
        self.system.state().bin_panics = falls;
    }

    /// Каталоги, прочитанные с прошлого вопроса.
    pub fn listed(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().listed)
    }

    /// Окно получило фокус или потеряло его.
    pub fn focus_window(&mut self, focused: bool) {
        let window = *self.see::<Window>(&()).expect("окно");
        self.exec.window(WindowView { focused, ..window });
    }

    /// Чтение файлов отказывает (`off`) или удаётся; отметки видны.
    pub fn no_reads(&self, off: bool) {
        self.system.state().no_reads = off;
    }

    pub fn change_on_disk(&mut self, name: &str, text: &str) {
        self.rewrite(name, text);
        self.watched(&[name]);
        self.settle();
    }

    /// Аварийная копия текста файла `name` в каталоге восстановления любого проекта.
    pub fn rescued(&self, name: &str) -> Option<String> {
        let path = self.path(name);
        let projects = fs::read_dir(self.system.state_dir.join("recovery")).ok()?;
        let mut found = projects
            .flatten()
            .flat_map(|dir| pepe_lib::session::rescue_files::read(&dir.path()));

        found.find(|file| file.path == path).map(|file| file.text)
    }

    /// Файл каталога состояния, путь от него.
    pub fn state_file(&self, name: &str) -> PathBuf {
        self.system.state_dir.join(name)
    }

    /// Каталог, который выберут в окошке системы.
    pub fn choose_folder(&self, chosen: Option<PathBuf>) {
        self.system.state().chosen = chosen;
    }

    /// Проекты открытых вторых окон с прошлого вызова.
    pub fn launched(&self) -> Vec<PathBuf> {
        let launches = std::mem::take(&mut self.system.state().git.launches);
        let root = |(root, base, label): (PathBuf, Option<String>, Option<String>)| {
            assert_eq!((base, label), (None, None), "окно без просмотра ветки");
            root
        };
        launches.into_iter().map(root).collect()
    }

    /// Чтение (`recall`) или запись каталога состояния паникуют.
    pub fn make_state_panic(&self, recall: bool, keep: bool) {
        let mut state = self.system.state();
        (state.read_state_panics, state.write_state_panics) = (recall, keep);
    }

    pub fn on_disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Уведомления серверам с прошлого вызова.
    pub fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().notices)
    }

    /// Сколько вопросов отменено, пока сервер держал ответ.
    pub fn cancelled_requests(&self) -> usize {
        self.system.state().cancelled_requests
    }

    /// Текст в буфере обмена.
    pub fn copied(&self) -> Option<String> {
        self.system.state().clipboard.text().map(str::to_owned)
    }

    /// Переносятся ли строки показанного текста.
    pub fn wrapped(&self) -> bool {
        let path = self.see::<ShownFiles>(&()).and_then(|shown| shown.active());
        let text = path.and_then(|path| self.see::<Text>(path));
        let usual = self.see::<WrapSetting>(&()).is_some_and(|wraps| *wraps);

        text.is_some_and(|text| text.wraps.unwrap_or(usual))
    }

    /// Другая программа положила в буфер обмена `text`.
    pub fn copy_from_outside(&self, text: &str) {
        self.system.state().clipboard.set_from_outside(text);
    }

    /// Буфер обмена отказывает словами `error`; пусто - чтение паникует.
    pub fn break_clipboard(&self, error: &str) {
        self.system.state().clipboard_error = Some(error.into());
    }

    /// Сколько раз прочитаны файлы.
    pub fn reads(&self) -> usize {
        self.system.state().reads
    }

    /// Прочитанные файлы по порядку с прошлого вызова.
    pub fn read_files(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().read)
    }

    /// Грамматики языка нет, пока её не поставят.
    pub fn no_grammar(&self, language: Language) {
        self.system.state().missing = Some((language, None));
    }

    /// Тексты, разобранные с прошлого вызова, по порядку.
    pub fn parsed(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().parsed)
    }

    pub fn mark(&self, mark: &'static str) {
        self.system.state().mark = mark;
    }

    /// Сколько раз серверы спрошены о слове.
    pub fn hover_requests(&self) -> usize {
        self.system.state().hover_requests
    }

    pub fn servers(&self) -> Vec<Language> {
        self.system
            .state()
            .services
            .values()
            .map(Server::language)
            .collect()
    }

    /// Сколько слежек открыто за всё время.
    pub fn watches_opened_total(&self) -> usize {
        self.system.state().watches_opened_total
    }

    pub fn started(&self) -> usize {
        self.system.state().started
    }

    /// Замечания к строкам нынешнего текста.
    pub fn problems(&self, name: &str, lines: &[usize]) {
        let path = self.path(name);
        let revision = Some(self.see::<Text>(&path).unwrap().revision());
        let problems = lines.iter().map(|&line| {
            let start = pepe_core::TextPosition { line, column: 0 };

            Problem {
                start,
                end: start,
                is_error: true,
                message: format!("замечание {line}"),
                code: None,
            }
        });
        let problems = problems.collect();
        self.signal(|| ServerEvent::Problems {
            path: path.clone(),
            revision,
            problems: Vec::clone(&problems),
        });
    }

    /// Строки и слова опубликованных замечаний к файлу.
    pub fn problem_messages(&self, name: &str) -> Vec<(usize, String)> {
        let problems = self.see::<Problems>(&self.path(name));
        let all = problems.into_iter().flat_map(ProblemsView::iter);

        all.map(|(start, _, it)| (start.line, it.message.clone()))
            .collect()
    }

    /// Структура открытого файла: ревизия и слова.
    pub fn outline(&self, name: &str) -> Option<(u64, String)> {
        let shape = self.see::<Outline>(&self.path(name))?;

        Some((shape.revision, outline(&shape.symbols).to_owned()))
    }

    /// Этих программ, грамматик и серверов на машине нет.
    pub fn set_missing_programs(&self, names: &[&str]) {
        self.system.state().missing_programs = names.iter().map(|&name| name.into()).collect();
    }

    /// Система отвечает по записи.
    pub fn answer_from_recording(&self, recorded: RecordedMachine) {
        self.system.state().recorded = Some(recorded);
    }

    /// Чем кончится следующая установка.
    pub fn install_ends(&self, how: InstallResult) {
        self.system.state().install = how;
    }

    /// Поставленное с прошлого вызова.
    pub fn installs(&self) -> Vec<Installable> {
        std::mem::take(&mut self.system.state().installs)
    }

    /// Сколько раз проверено окружение.
    pub fn surveys(&self) -> usize {
        self.system.state().surveys
    }

    /// Файлы, отданные программе системы, с прошлого вызова.
    pub fn played(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().played)
    }

    /// Нарисованные страницы PDF (номер и ширина) с прошлого вызова.
    pub fn pages(&self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.system.state().pages)
    }

    /// Страницы, открытые браузером с прошлого вызова.
    pub fn browsed(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().browsed)
    }

    /// Команда сервера не находится и почему.
    pub fn no_server(&self, why: Option<&str>) {
        self.system.state().no_server = why.map(Into::into);
    }

    /// Чьи команды искались.
    pub fn provided(&self) -> Vec<String> {
        self.system.state().provided.clone()
    }

    pub fn starts(&self) -> Vec<ServerStart> {
        self.system.state().starts.clone()
    }

    /// Правки серверам с прошлого вызова: диапазоном ли каждая.
    pub fn ranges(&self) -> Vec<bool> {
        std::mem::take(&mut self.system.state().ranges)
    }

    /// Сервер языка упал при запуске: общая проверка его не ждёт.
    pub fn fail_server_start(&self, language: Language) {
        self.system.state().failed_servers.insert(language);
    }

    /// Другая команда сервера Python, языки прежние.
    pub fn other_command(&mut self, command: &str) {
        self.system.state().failed_servers.remove(&Language::Python);
        self.exec
            .send(ConfigMsg::Settings(scenario_settings(command)));
    }

    /// Запуски чатов по порядку.
    pub fn started_chats(&self) -> Vec<ChatStart> {
        self.system.state().started_chats.clone()
    }

    /// Стенограммы идущих чатов.
    pub fn chats(&self) -> Vec<PathBuf> {
        let state = self.system.state();

        state
            .chats
            .values()
            .map(|it| it.start.transcript.clone())
            .collect()
    }

    /// Что сказано чату стенограммы `transcript` и ответы на его запросы разрешений.
    pub fn chat_messages(&self, transcript: &Path) -> (Vec<String>, Vec<(String, bool)>) {
        let state = self.system.state();
        let chat = state
            .chats
            .values()
            .find(|it| it.start.transcript == transcript);

        chat.map_or_else(Default::default, |it| (it.said.clone(), it.permits.clone()))
    }

    /// Процесс чата стенограммы `transcript` говорит; дописанное он, как настоящая
    /// система, сначала пишет в файл.
    pub fn claude(&mut self, transcript: &Path, signal: ChatEvent) {
        if let ChatEvent::Update(ChatUpdate::Appended(text)) = &signal {
            self.claude_wrote(transcript, text);
        }
        self.claude_said(transcript, signal);
    }

    /// Чат в системе дописал `text` в файл стенограммы; сказать об этом ещё не успел.
    pub fn claude_wrote(&self, transcript: &Path, text: &str) {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(transcript)
            .unwrap();
        std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
    }

    /// Процесс чата стенограммы `transcript` говорит, сказанное доставлено.
    pub fn claude_said(&mut self, transcript: &Path, signal: ChatEvent) {
        let feed = {
            let state = self.system.state();
            let chat = state
                .chats
                .values()
                .find(|it| it.start.transcript == transcript);
            chat.expect("чат идёт").feed.clone()
        };
        feed.send(signal);
        self.settle();
    }

    /// Все серверы говорят сами.
    pub fn signal(&self, said: impl Fn() -> ServerEvent) {
        for server in self.system.state().services.values() {
            server.feed.send(said());
        }
    }

    /// Значок работы в строке статуса.
    pub fn indicator(&self) -> String {
        let current = crate::status::view::current_indicator(&self.exec.views());

        current.map_or(String::new(), |shown| format!("{:?}", shown.indicator))
    }

    /// Значок работы словом принятых итогов.
    pub fn indicator_word(&self) -> String {
        let indicator = self.indicator();
        let word = match indicator.as_str() {
            "ChoosingFolder" => "Choosing",
            "LoadingBranches" => "Branching",
            "PreparingReview" => "Viewing",
            "SwitchingBranch" => "Switching",
            "QueryingServer" => "Defining",
            "InstallingServer" => "Providing",
            "ScanningProject" => "Indexing",
            "IndexingUsages" => "Referencing",
            "ReadingChats" => "Searching",
            same => same,
        };

        word.to_owned()
    }

    /// Все серверы прислали уведомление `said`.
    pub fn send_server_notification(&self, said: &Value) {
        let state = self.system.state();
        for server in state.services.values() {
            let known = |path: &Path, _| {
                ControlFlow::Continue(server.docs.get(path).map(Snapshot::revision))
            };
            let signal = ServerEvent::from_notification(&mut said.clone(), known);
            server
                .feed
                .send(signal.expect("уведомление нужно редактору"));
        }
    }

    /// Серверы на приветствие отвечают сообщением `said`; `None` - молчат.
    pub fn set_initialize_result(&self, said: Option<Value>) {
        self.system.state().capabilities = said;
    }

    /// Все серверы ответили на приветствие.
    pub fn servers_ready(&self) {
        self.signal(|| ServerEvent::from_initialize(&mut default_capabilities()));
    }

    /// На вопрос `method` сервер отвечает `said`.
    pub fn answers(&self, method: &str, said: Result<Value, &str>) {
        let replies = &mut self.system.state().replies;
        replies.retain(|(on, _)| on != method);
        replies.push((method.into(), said.map_err(Into::into)));
    }

    /// На вопрос `method` сервер отвечает тем, что `reply` считает по параметрам.
    pub fn answers_with(&self, method: &str, reply: impl Fn(&Value) -> Value + Send + 'static) {
        let computed = &mut self.system.state().computed;
        computed.retain(|(on, _)| on != method);
        computed.push((method.into(), Box::new(reply)));
    }

    /// Вопросы серверам методом `method` с прошлого вызова.
    pub fn take_requests(&self, method: &str) -> Vec<Value> {
        let heard = &mut self.system.state().requests;
        let asked = heard.extract_if(.., |(on, _)| on == method);

        asked.map(|(_, params)| params).collect()
    }

    /// Процессы всех серверов кончились сами.
    pub fn servers_die(&self) {
        let state = &mut *self.system.state();
        for server in state.services.values() {
            if state.now - server.since < Duration::from_secs(60) {
                state.failed_servers.insert(server.language());
            }
            server.feed.send(ServerEvent::Exited);
        }
    }

    /// Сообщение строки статуса.
    /// Поддельный git: команды по порядку и запущенные окна.
    pub fn git<R>(&self, read: impl FnOnce(&mut super::vcs::Git) -> R) -> R {
        read(&mut self.system.state().git)
    }

    pub fn notice(&self) -> Option<(&str, Tone)> {
        let notice = self.see::<Notice>(&()).unwrap().as_ref()?;

        Some((&notice.text, notice.tone))
    }

    /// Подсказка параметров у текста с фокусом: подпись и номер перегрузки.
    pub fn signed(&self) -> String {
        let shown = self.see::<ShownFiles>(&()).and_then(|shown| shown.active());
        let signed = self
            .see::<SignatureHint>(&())
            .filter(|it| Some(&it.path) == shown);

        signed.map_or(String::new(), |it| format!("{} {}", it.label, it.hint))
    }

    pub fn hint(&self) -> Option<String> {
        self.see::<Hover>(&()).map(|hover| hover.text.clone())
    }

    pub fn focus(&self) -> AreaKey {
        self.see::<Stack>(&()).unwrap().focused_area.clone()
    }

    pub fn visible(&self, area: &AreaKey) -> bool {
        self.see::<Stack>(&()).unwrap().order.contains(area)
    }

    pub fn popup(&self, area: AreaId) -> bool {
        self.visible(&AreaKey::new(ComponentId::Popup, area))
    }

    /// Окошко вопроса о диске у файла `name`.
    pub fn question(&self, name: &str) -> AreaKey {
        AreaKey::new(
            ComponentId::Popup,
            AreaId::FileQuestion((ComponentId::Disk, self.path(name))),
        )
    }

    pub fn questions(&self) -> usize {
        self.exec.views().ids::<FileQuestion>().count()
    }

    /// Заголовок открытого окошка вопроса.
    pub fn title(&self) -> Option<String> {
        self.see::<Dialog>(&AreaId::Modal)
            .map(|dialog| dialog.title.clone())
    }

    /// Меню, окошко и видимый вопрос о диске словами принятых итогов; чего нет - пусто.
    pub fn popups(&self) -> [(&'static str, String); 3] {
        let menu = self.see::<OpenMenu>(&()).map(|menu| {
            let first = menu.items.first().map_or("", |item| &item.text);
            let (count, at, typed) = (menu.visible_items.len(), menu.selected, &menu.typed);

            format!("{first:?} из {count} строк, выбрана {at}, фильтр {typed:?}")
        });
        // Список дополнения - тоже меню: набранное идёт в текст, а не в его фильтр.
        let completion = self.see::<CompletionList>(&()).map(|offer| {
            let first = offer.rows.first().map_or("", |row| &row.label);
            let (count, at) = (offer.rows.len(), offer.selected);

            format!("{first:?} из {count} строк, выбрана {at}, фильтр \"\"")
        });
        let menu = menu.or(completion);
        let modal = self.see::<Dialog>(&AreaId::Modal).map(|dialog| {
            let checks: Vec<bool> = dialog.checks.iter().map(|(.., on)| *on).collect();

            format!("{:?} {:?} {checks:?}", dialog.title, dialog.focus)
        });
        let order = &self.see::<Stack>(&()).expect("области").order;
        let question = order.iter().find_map(|area| match &area.area {
            AreaId::FileQuestion(key) => {
                self.see::<FileQuestion>(key)?;
                self.see::<Dialog>(&area.area)
            }
            _ => None,
        });
        let question = question.map(|it| match it.focus {
            Focus::Button(at) => format!("{:?} кнопка {at}", it.title),
            Focus::Row(_) => panic!("строк у вопроса о файле нет"),
        });

        [("меню", menu), ("окошко", modal), ("вопрос", question)]
            .map(|(name, words)| (name, words.unwrap_or_default()))
    }

    /// Кадр в точках.
    pub fn pixels(&self) -> Vec<u32> {
        let size = (WIDTH as usize, HEIGHT as usize);
        let (mut pixels, mut raster) = (vec![0; size.0 * size.1], Raster::default());
        for list in self.exec.frame() {
            let by = (&pepe_ui::draw::DEFAULT_STYLE, self.exec.views().fonts());
            raster.draw(list, by, &mut pixels, size);
        }

        pixels
    }

    /// Паника в первом же вызове `at` компонента перед `step`-м обращением; 0 - до его кода.
    pub fn panic_at(&mut self, component: ComponentId, at: ComponentCall, step: usize) {
        panic_injection::inject(Some(InjectedPanic {
            component,
            method: at,
            call_number: 0,
            checkpoint: step,
            times: 1,
        }));
    }

    pub fn assert_panicked(&self) {
        assert_eq!(panic_injection::pending(), None, "паника не случилась");
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.assert_panicked();
        }
    }
}
