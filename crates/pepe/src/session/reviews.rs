//! Сеанс запроса на слияние: хранится по ссылке на запрос, а не по каталогу копии просмотра. Кроме
//! того, что есть в сеансе проекта, помнит панель запроса и развёрнутые строки. Если запрос с тех
//! пор изменился, места переносятся вслед за строками, а вкладки файлов, которых в нём больше нет,
//! не открываются.

use std::sync::Arc;

use pepe_lib::vcs::path::RepoPath;

use pepe_lib::vcs::objects::ObjectRef;

use pepe_core::{Buffer, diff::line_changes};
use pepe_lib::{
    infra::failure::Failure,
    session::reviews::{
        OPEN_REVIEWS_FILE, REVIEWS_FILE, moved, open_review, parse_ranges, ranges_text, review,
        with_open_review, with_review,
    },
    vcs::{merge_requests::GIT_NETWORK_TIMEOUT, objects::Object, queries},
};

use super::{
    storage::{AfterSave, parse_session},
    *,
};
use crate::{
    changes::view::{UnfoldedLines, UnfoldedLinesView},
    files::view::PanelList,
    system::System,
    vcs::{
        msg::{PanelView, VcsMsg},
        view::OpenedRequest,
    },
};

/// Виды строк, которых нет в сеансе проекта: каталог копии, последний коммит запроса, показанная
/// вкладка панели, признак показанного списка файлов и свёрнутые в нём директории, вкладки файлов
/// запроса и развёрнутые строки.
const ROOT_LINE: &str = "root";
const HEAD_LINE: &str = "head";
const PANEL_LINE: &str = "panel";
const LISTED_LINE: &str = "listed";
const COLLAPSED_LINE: &str = "collapsed";
const CHANGED_LINE: &str = "changed";
const UNFOLDED_LINE: &str = "unfolded";

const PANELS: [(PanelView, &str); 2] =
    [(PanelView::Files, "files"), (PanelView::Commits, "commits")];

/// Записывает сеанс запроса `link`; остальные запросы мог дополнить другой процесс.
pub(super) fn write(system: &dyn System, link: &str, text: &[u8]) -> bool {
    system.update_state(Path::new(REVIEWS_FILE), &|content| {
        with_review(content, link, text)
    })
}

/// Что открыто в окне проекта `root`: запрос на слияние `link` или сам проект.
#[derive(Clone)]
pub(super) struct OpenReview {
    root: PathBuf,
    link: Option<String>,
}

impl OpenReview {
    /// То же для сравнения с записанным: файл состояния и содержимое.
    pub(super) fn as_file(&self) -> (PathBuf, Vec<u8>) {
        let text = with_open_review(b"", &self.root, self.link.as_deref());

        (OPEN_REVIEWS_FILE.into(), text)
    }

    /// Записывает открытое; о других проектах помнят другие окна.
    pub(super) fn write(&self, system: &dyn System) -> bool {
        let (file, link) = (Path::new(OPEN_REVIEWS_FILE), self.link.as_deref());
        let content = system.read_state(file).ok().flatten().unwrap_or_default();

        open_review(&content, &self.root) == link
            || system.update_state(file, &|content| with_open_review(content, &self.root, link))
    }
}

/// Читает сеанс запроса; у запроса, который не смотрели, он пуст.
pub(super) fn read(
    system: &dyn System,
    opened_review: &OpenedReview,
) -> Result<SavedSession, Failure> {
    let content = system.read_state(Path::new(REVIEWS_FILE))?;
    let content = content.unwrap_or_default();

    Ok(match review(&content, &opened_review.link) {
        Some(text) => parse_review(text, opened_review, system),
        None => SavedSession::default(),
    })
}

/// Значения строк вида `kind`.
fn values<'a>(text: &'a [u8], kind: &str) -> impl Iterator<Item = &'a [u8]> {
    text.split(|&byte| byte == b'\n')
        .filter_map(move |line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "))
}

fn unfolded_line(line: &[u8]) -> Option<(PathBuf, UnfoldedLinesView)> {
    let mut fields = line.splitn(3, |&byte| byte == b' ');
    let mut word = || std::str::from_utf8(fields.next()?).ok();
    let (base, ranges) = (word()?.to_owned(), parse_ranges(word()?));
    let lines = ranges.into();

    Some((
        os_str(fields.next()?)?.into(),
        UnfoldedLinesView { base, lines },
    ))
}

fn parse_review(text: &[u8], opened_review: &OpenedReview, system: &dyn System) -> SavedSession {
    let root = values(text, ROOT_LINE).next().and_then(os_str);
    let root = root.map_or(&*opened_review.root, Path::new);
    let text = &moved(text, root, &opened_review.root);
    let word = |kind: &str| std::str::from_utf8(values(text, kind).next()?).ok();
    let mut session = parse_session(text, system);
    let mut changed_tabs: BTreeSet<PathBuf> = (values(text, CHANGED_LINE))
        .filter_map(os_str)
        .map(PathBuf::from)
        .collect();
    if let Some(old_head) = word(HEAD_LINE).filter(|head| *head != opened_review.head) {
        follow_head(&mut session, (opened_review, old_head), system);
        drop_left_files(&mut session, (opened_review, &mut changed_tabs), system);
    }
    choose_shown(&mut session);
    let has_list = text
        .split(|&byte| byte == b'\n')
        .any(|line| line == LISTED_LINE.as_bytes());
    let collapsed_folders = (values(text, COLLAPSED_LINE).filter_map(os_str))
        .filter_map(|folder| RepoPath::of(Path::new(""), Path::new(folder)));
    let panel = word(PANEL_LINE);
    session.review = SavedReviewView {
        link: opened_review.link.clone(),
        has_tabs: session.tabs.paths().next().is_some(),
        shown_path: session.tabs.shown_path.clone(),
        panel: (PANELS.into_iter()).find_map(|(view, name)| {
            (panel == Some(name) && !session.panel_collapsed).then_some(view)
        }),
        collapsed_folders: has_list.then(|| collapsed_folders.collect()),
        changed_tabs,
        unfolded: Arc::new(
            values(text, UNFOLDED_LINE)
                .filter_map(unfolded_line)
                .collect(),
        ),
    };

    session
}

/// Файлы, которые различаются в ревизиях `old` и `new`; `None` - git не ответил.
fn changed_files(
    system: &dyn System,
    root: &Path,
    (old, new): (&str, &str),
) -> Option<BTreeSet<PathBuf>> {
    let query = queries::changes_between(old, new);
    let changes = system.ask_git(root, &query, GIT_NETWORK_TIMEOUT).ok()?;
    let files = changes.into_iter();

    Some(
        files
            .filter_map(|change| change.path.on_disk(root))
            .collect(),
    )
}

/// Переносит места файлов, записанные при голове запроса `old_head`, вслед за их строками. Прежней
/// головы может уже не быть в репозитории: тогда номера строк остаются.
fn follow_head(
    session: &mut SavedSession,
    (opened_review, old_head): (&OpenedReview, &str),
    system: &dyn System,
) {
    let OpenedReview { root, head, .. } = opened_review;
    let changed_files = changed_files(system, root, (old_head, head)).unwrap_or_default();
    for (path, view_state) in &mut session.file_view_states {
        if !changed_files.contains(path) {
            continue;
        }
        let text = |revision: &str| {
            let object = ObjectRef::in_commit(revision, &RepoPath::of(root, path)?);
            match system.git_object_ref(root, &object) {
                Ok(Object::Bytes(bytes)) => Some(Buffer::decoded(
                    path,
                    &bytes,
                    session.encodings.get(path).copied(),
                )),
                _ => None,
            }
        };
        if let Some((old, new)) = text(old_head).zip(text(head)) {
            *view_state = view_state.moved(&line_changes(&old, &new));
        }
    }
}

/// Убирает вкладки файлов, которые запрос больше не меняет. Удалённых среди вкладок уже нет.
fn drop_left_files(
    session: &mut SavedSession,
    (opened_review, changed_tabs): (&OpenedReview, &mut BTreeSet<PathBuf>),
    system: &dyn System,
) {
    let OpenedReview {
        root, head, base, ..
    } = opened_review;
    let Some(files) = changed_files(system, root, (base, head)) else {
        return;
    };
    let is_left = |path: &PathBuf| changed_tabs.contains(path) && !files.contains(path);
    for pane in &mut session.tabs.panes {
        pane.tabs.retain(|path| !is_left(path));
    }
    session.unavailable_tabs.retain(|(_, path)| !is_left(path));
    changed_tabs.retain(|path| files.contains(path));
}

/// Показанной вкладки могло не стать: показывает вместо неё первую в той же панели.
fn choose_shown(session: &mut SavedSession) {
    let tabs = &mut session.tabs;
    for pane in &mut tabs.panes {
        let shown_path = pane
            .shown_path
            .take()
            .filter(|path| pane.tabs.contains(path));
        pane.shown_path = shown_path.or_else(|| pane.tabs.first().cloned());
    }
    let shown_path = tabs.shown_path.take().filter(|path| tabs.contains(path));
    let first_shown = || tabs.panes.iter().find_map(|pane| pane.shown_path.clone());
    tabs.shown_path = shown_path.or_else(first_shown);
}

impl Session {
    /// Строки сеанса запроса `opened_review`; `None` - писать нечего: копия переключается, или
    /// открыт уже другой запрос.
    pub(super) fn review_text(
        &self,
        opened_review: &OpenedReview,
        views: &ViewReader,
        is_last: bool,
    ) -> Option<Vec<u8>> {
        let request = views.read::<OpenedRequest>(&())?;
        if self.is_review_left || request.link != opened_review.link {
            return None;
        }
        let mut text = entry(ROOT_LINE, &opened_review.root);
        text.extend(format!("{HEAD_LINE} {}\n", request.head).into_bytes());
        let panel = views.read::<PanelList>(&ComponentId::Vcs);
        let panel = panel.map(|panel| match panel.label {
            UiText::RequestCommits => PanelView::Commits,
            _ => PanelView::Files,
        });
        for (view, name) in PANELS {
            if panel == Some(view) {
                text.extend(format!("{PANEL_LINE} {name}\n").into_bytes());
            }
        }
        if let Some(folders) = &request.collapsed_folders {
            text.extend(format!("{LISTED_LINE}\n").into_bytes());
            let folders = folders.iter().filter_map(|it| it.on_disk(Path::new("")));
            text.extend(folders.flat_map(|folder| entry(COLLAPSED_LINE, &folder)));
        }
        let changed_files: BTreeSet<PathBuf> = (request.files.iter())
            .filter_map(|file| file.file.path.on_disk(&opened_review.root))
            .collect();
        let open_texts: BTreeSet<&PathBuf> = views.ids::<Text>().collect();
        for path in open_texts {
            if changed_files.contains(path) {
                text.extend(entry(CHANGED_LINE, path));
            }
            // Вкладка, которую в этот раз не показывали, остаётся такой, какой была.
            let saved_lines = (self.saved_review.get(&()))
                .and_then(|saved_review| saved_review.unfolded.get(path));
            let shown_lines = views.read::<UnfoldedLines>(path).and_then(Option::as_ref);
            if let Some(UnfoldedLinesView { base, lines }) = shown_lines.or(saved_lines) {
                let kind = format!("{UNFOLDED_LINE} {base} {}", ranges_text(lines.ranges()));
                text.extend(entry(&kind, path));
            }
        }
        text.extend(self.session_text(views, is_last));

        Some(text)
    }

    /// Что запомнить открытым перед `after_save`; `None` - проекта нет, или запрос прошлого запуска
    /// ещё открывается.
    pub(super) fn open_review(
        &self,
        after_save: &AfterSave,
        views: &ViewReader,
    ) -> Option<OpenReview> {
        let project = self.project().filter(|_| !self.is_review_awaited)?;
        let request = views.read::<OpenedRequest>(&());
        let link = match after_save {
            AfterSave::OpenProject(root) => (self.pending_review.as_ref())
                .filter(|review| review.root == *root)
                .map(|review| &review.link),
            _ => request.map(|request| &request.link),
        };

        Some(OpenReview {
            root: request.map_or(project, |request| &request.home).clone(),
            link: link.cloned(),
        })
    }

    /// Редактор запущен: возвращает запрос `link`, а без ссылки - записанный для проекта.
    pub(super) fn restore_review(&mut self, link: Option<String>, cx: &mut Cx<Self>) {
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        self.is_review_awaited = true;
        if let Some(link) = link {
            return cx.send(VcsMsg::RestoreRequest(link));
        }
        let project = root.clone();
        let query = Query::new(WorkQueue::Reads, move |system| {
            let content = system.read_state(Path::new(OPEN_REVIEWS_FILE)).ok()??;

            open_review(&content, &project).map(str::to_owned)
        });
        cx.query(query.in_slot(LEFT_REVIEW), move |answer| {
            SessionMsg::LeftReviewRead {
                root: root.clone(),
                answer,
            }
        });
    }

    pub(super) fn left_review_read(
        &mut self,
        root: &PathBuf,
        answer: Answer<Option<String>>,
        cx: &mut Cx<Self>,
    ) {
        if cx.read::<Project>(&()) != Some(root) {
            return;
        }
        match answer {
            Answer::Cached(Some(link)) | Answer::Fresh(Some(link)) => {
                cx.send(VcsMsg::RestoreRequest(link));
            }
            _ => self.is_review_awaited = false,
        }
    }

    /// Показывает компонентам прочитанный просмотр запроса.
    pub(super) fn publish_review(&mut self, saved_review: SavedReviewView, cx: &mut Cx<Self>) {
        if let Some(opened_review) = &self.review {
            let saved_review = SavedReviewView {
                link: opened_review.link.clone(),
                ..saved_review
            };
            self.saved_review.insert((), saved_review, cx);
        }
    }

    /// Забывает просмотр прежнего запроса.
    pub(super) fn forget_review(&mut self, cx: &mut Cx<Self>) {
        self.is_review_left = false;
        self.saved_review.remove(&(), cx);
    }

    /// В открытой копии просмотра теперь запрос `review`: его сеанс читается вместо прежнего.
    pub(super) fn replace_review(&mut self, review: OpenedReview, cx: &mut Cx<Self>) {
        if self.project() != Some(&review.root) {
            return;
        }
        let root = review.root.clone();
        self.review = Some(review);
        (self.is_read, self.is_restoring) = (false, false);
        self.forget_review(cx);
        self.unavailable_tabs.clear();
        self.forget_file_states(cx);
        self.read_session(root, cx);
    }
}
