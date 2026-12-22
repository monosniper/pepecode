//! Поиск по проекту: искомое после паузы набора, список найденного по файлам, предпросмотр
//! выбранной строки.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{FileEncoding, SearchFlags, TextPosition};
use winit::event::{MouseScrollDelta, TouchPhase};

use pepe_lib::{
    infra::util::{path_after_move, relative},
    search::project_search::{
        FoundLine,
        rows::{ResultRow, entries, entry_of},
    },
};

use super::{
    Search,
    line::{SearchLine, SearchMode},
    msg::SearchMsg,
    paint,
};
use crate::{
    exec::{
        ComputeView, Cx, Reply, TrackingReader,
        input::KeyAction,
        view::{
            Area, AreaKey, AreaKind, AreaView, OpenCause, Place, PlaceView, Project, Rect, Window,
        },
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    highlighting::{
        Highlighting,
        msg::{FileColorsRequest, FileLineColors},
    },
    search::view::Prompt,
    system::{self, ProjectMatches},
    texts::{
        msg::{JumpCause, JumpTarget, OpenParams, TextsMsg},
        view::Text,
    },
    widget::list::{List, Rows},
};

const GREP: RequestSlot = RequestSlot::new("grep");

/// Место запроса цветов файла.
const TINT: &str = "tint";

/// Пауза после набранной буквы: поиск начинается, когда набор затих.
const TYPING_DELAY: Duration = Duration::from_millis(120);

/// Поиск по проекту; закрытое окошко оставляет его следующему.
#[derive(Default)]
pub(super) struct ProjectSearch {
    /// Найденные строки, строки одного файла подряд.
    pub(super) lines: Vec<FoundLine>,
    /// Строки списка: файлы и найденное под ними.
    pub(super) rows: Vec<ResultRow>,
    pub(super) list: List,
    /// Найдено больше, чем показано.
    pub(super) more: bool,
    /// Ничего не нашлось, а в проекте есть близкое имя.
    pub(super) guess: Option<String>,
    /// Файлы, снятые с замены.
    pub(super) excluded_files: HashSet<PathBuf>,
    /// Искомое и переключатели, к которым относится список.
    of: Option<(String, SearchFlags)>,
    /// Последнее найденное искомое: с ним окошко открывается снова.
    last: String,
    /// Поиск ждёт паузы или идёт.
    pub(super) busy: bool,
    /// Когда набор затихнет.
    pub(super) due: Option<Instant>,
    /// Диск менялся после поиска.
    pub(super) is_outdated: bool,
    /// Чьи цвета спрошены.
    color_requests: Vec<PathBuf>,
    /// Область текста предпросмотра, если клавиши у неё.
    pub(super) focused_preview: Option<AreaKey>,
    pub(super) version: u64,
}

/// Затемнение окна вокруг окошка.
pub(super) struct Backdrop;

impl ComputeView<Area> for Backdrop {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Backdrop)
    }
}

impl ComputeView<Place> for Backdrop {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let window = views.read::<Window>(&());

        window.map_or(PlaceView::default(), |it| {
            Rect::new(0.0, 0.0, it.width, it.height).into()
        })
    }
}

/// Файл в предпросмотре.
pub(super) struct PreviewedFile;

impl ComputeView<Place> for PreviewedFile {
    /// В своей части окошка; список пуст - места нет, а предпросмотр остаётся.
    fn compute_view(&self, _: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        views.read::<crate::panes::view::PaneRects>(&());
        views.read::<crate::panes::view::ShownFiles>(&());
        let prompt = views.read::<Prompt>(&());
        let full = prompt.filter(|it| it.rows.is_some_and(|rows| rows.count > 0));
        let style = views.style();
        let rect =
            full.map(|it| paint::preview_rect(it.replacement.is_some(), style, &views.views()));

        PlaceView {
            on_top: true,
            ..rect.unwrap_or_default().into()
        }
    }
}

impl ProjectSearch {
    /// Список пуст; выбор и прокрутка - заново.
    fn clear(&mut self) {
        (self.lines, self.rows, self.more) = (Vec::new(), Vec::new(), false);
        (self.list, self.of, self.focused_preview) = (List::default(), None, None);
        self.version += 1;
    }

    /// Окошко закрыто: список и выбор остаются.
    pub(super) fn into_saved(mut self) -> Self {
        (self.busy, self.due, self.focused_preview) = (false, None, None);

        self
    }
}

impl Search {
    pub(super) fn grep(&self) -> Option<(&SearchLine, &ProjectSearch)> {
        let line = self.line.get(&())?;
        match &line.mode {
            SearchMode::Grep(grep) => Some((line, grep)),
            _ => None,
        }
    }

    pub(super) fn grep_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut ProjectSearch> {
        self.grep()?;
        match &mut self.line.get_mut(&(), cx)?.mode {
            SearchMode::Grep(grep) => Some(grep),
            _ => None,
        }
    }

    /// Окошко поиска по проекту: с выделенным, без него - с прежним искомым и его списком.
    pub(super) fn open_grep(&mut self, cause: OpenCause, replace: bool, cx: &mut Cx<Self>) {
        if cx.read::<Project>(&()).is_none() {
            return;
        }
        let selected = self.query_from_selection(cx);
        let grep = match self.line.remove(&(), cx) {
            // Предпросмотр остаётся: то же окошко открыто заново.
            Some(SearchLine {
                mode: SearchMode::Grep(grep),
                flags,
                ..
            }) => {
                self.saved.flags = flags;

                *grep
            }
            Some(line) => {
                self.close_and_keep(line, cx);

                std::mem::take(&mut self.saved.grep)
            }
            None => std::mem::take(&mut self.saved.grep),
        };
        let text = selected.unwrap_or_else(|| grep.last.clone());
        let grep = ProjectSearch {
            focused_preview: None,
            ..grep
        };
        let with = replace.then(String::new);
        self.open(cause, (text, with), SearchMode::Grep(Box::new(grep)), cx);
        self.schedule_project_search(cx);
    }

    /// Набрано искомое: то же, что у списка, - предпросмотр выбранной строки, другое - поиск
    /// после паузы набора. Список прежнего искомого к другому не относится.
    pub(super) fn schedule_project_search(&mut self, cx: &mut Cx<Self>) {
        let due = cx.now + TYPING_DELAY;
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        line.update_query();
        let (of, found) = (
            (line.query_field.text().to_owned(), line.flags),
            line.query.is_some(),
        );
        let SearchMode::Grep(grep) = &mut line.mode else {
            return;
        };
        grep.due = None;
        if grep.of.as_ref() == Some(&of) && !grep.busy && !grep.is_outdated {
            return self.show_preview(cx);
        }
        grep.guess = None;
        grep.excluded_files.clear();
        grep.clear();
        grep.busy = found;
        match found {
            true => grep.due = Some(due),
            false => grep.last.clear(),
        }
        cx.cancel(GREP);
    }

    /// Набор затих: поиск по файлам на диске, тексты не в UTF-8 - в кодировках своих вкладок.
    pub(super) fn run_project_search(&mut self, cx: &mut Cx<Self>) {
        let due = self.grep().and_then(|(_, grep)| grep.due);
        if due.is_none_or(|due| due > cx.now) {
            return;
        }
        if let Some(grep) = self.grep_mut(cx) {
            grep.due = None;
        }
        let Some((root, (line, _))) = cx.read::<Project>(&()).zip(self.grep()) else {
            return;
        };
        let Some(query) = line.query.clone() else {
            return;
        };
        let text = line.query_field.text().to_owned();
        let open = cx.ids::<Text>().filter_map(|path| {
            let encoding = cx.read::<Text>(path)?.snapshot.encoding();

            (encoding != FileEncoding::UTF8).then(|| (path.clone(), encoding))
        });
        let question = format!("{} {:?} {text}", root.display(), line.flags);
        let grep = system::ProjectQuery {
            root: root.clone(),
            query,
            text,
            encodings: open.collect(),
        };
        let query = Query::cancellable(WorkQueue::Search, move |system, wanted| {
            system.search_project(&grep, &|| wanted.is_needed())
        });
        cx.query(
            query.cached_for(DependsOn::Project, question).in_slot(GREP),
            SearchMsg::ProjectMatches,
        );
    }

    /// Найдено: сохранённое, затем свежее, если оно другое. Выбор в списке того же искомого стоит.
    pub(super) fn results_received(&mut self, answer: Answer<ProjectMatches>, cx: &mut Cx<Self>) {
        let Some((line, _)) = self.grep() else {
            return;
        };
        let nothing = || ProjectMatches {
            query: (line.query_field.text().to_owned(), line.flags),
            lines: Arc::default(),
            is_truncated: false,
            suggestion: None,
        };
        let found = match answer {
            Answer::Fresh(found) | Answer::Cached(found) => found,
            Answer::Failed => nothing(),
        };
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        let again = !grep.busy && grep.of.as_ref() == Some(&found.query);
        grep.lines = found.lines.to_vec();
        grep.rows = entries(grep.lines.iter().map(|line| line.path.as_path()));
        (grep.more, grep.guess, grep.busy) = (found.is_truncated, found.suggestion, false);
        grep.last.clone_from(&found.query.0);
        (grep.of, grep.is_outdated) = (Some(found.query), false);
        match again {
            true => {
                let last = grep.lines.len().saturating_sub(1);
                grep.list
                    .select_without_scroll(grep.list.selected().min(last));
            }
            false => grep.list = List::default(),
        }
        grep.version += 1;
        self.request_colors(cx);
        self.show_preview(cx);
    }

    /// Цвета найденных строк: последний спрошенный файл разбирается первым.
    fn request_colors(&mut self, cx: &mut Cx<Self>) {
        self.cancel_color_requests(cx);
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        let mut known = BTreeSet::new();
        let files = grep.lines.iter().map(|line| &line.path);
        let files = files.filter(|path| known.insert(*path)).cloned();
        grep.color_requests = files.collect();
        for path in grep.color_requests.iter().rev() {
            let (question, slot) = (
                FileColorsRequest {
                    path: path.clone(),
                    from_tabs: false,
                },
                RequestSlot::for_file(TINT, path),
            );
            let path = path.clone();
            cx.ask::<Highlighting>(question, slot, move |reply| SearchMsg::ColorsReceived {
                path: path.clone(),
                reply,
            });
        }
    }

    /// Цвета прежнего списка не нужны.
    fn cancel_color_requests(&mut self, cx: &mut Cx<Self>) {
        let tinted = self
            .grep_mut(cx)
            .map(|grep| std::mem::take(&mut grep.color_requests));
        for path in tinted.unwrap_or_default() {
            cx.cancel(RequestSlot::for_file(TINT, &path));
        }
    }

    pub(super) fn colors_received(
        &mut self,
        path: &PathBuf,
        reply: Reply<FileLineColors>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(Some(colors)) = reply else {
            return;
        };
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        for line in grep.lines.iter_mut().filter(|line| line.path == *path) {
            let spans = colors.get(line.line);
            line.colors = spans.map_or_else(Vec::new, |spans| line.spot.cut(spans));
        }
        grep.version += 1;
    }

    /// Предпросмотр - на выбранной строке: её файл открыт ради неё, найденное в нём выделено.
    fn show_preview(&mut self, cx: &mut Cx<Self>) {
        let selected = self.grep().and_then(|(_, grep)| {
            let line = grep.lines.get(grep.list.selected())?;
            let end = line.column + line.found.1 - line.found.0;

            Some((line.path.clone(), (line.line, line.column), end))
        });
        let Some((path, (line, column), end)) = selected else {
            return;
        };
        if self.previewed.get(&path).is_none() {
            self.hide_preview(cx);
            if let Some(grep) = self.grep_mut(cx) {
                grep.focused_preview = None;
            }
            self.previewed.insert(path.clone(), PreviewedFile, cx);
        }
        let at = Some(JumpTarget {
            end: Some(TextPosition { line, column: end }),
            center: false,
            ..(line, column).into()
        });
        let how = OpenParams {
            for_preview: true,
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open { path, at, how });
    }

    /// Предпросмотра нет: текст, открытый ради него, закроет его владелец.
    pub(super) fn hide_preview(&mut self, cx: &mut Cx<Self>) {
        for path in self.previewed.ids() {
            self.previewed.remove(&path, cx);
        }
    }

    /// Окошко закрыто: поиск и цвета не нужны.
    pub(super) fn close_project_search(&mut self, grep: ProjectSearch, cx: &mut Cx<Self>) {
        cx.cancel(GREP);
        for path in &grep.color_requests {
            cx.cancel(RequestSlot::for_file(TINT, path));
        }
        self.hide_preview(cx);
        self.saved.grep = grep.into_saved();
    }

    /// Колесо над окошком: список прокручивается.
    pub(super) fn wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (files, page) = (self.file_rows(cx), self.grep_page(cx));
        let (height, now) = (cx.style().line() as f64, cx.now);
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        match &mut line.mode {
            SearchMode::Find(_) => {}
            SearchMode::File(it) => it.list.wheel(wheel, height, files, now),
            SearchMode::Grep(it) => {
                let count = it.rows.len();
                it.list
                    .wheel(wheel, height, Rows::Even { count, page }, now);
            }
        }
    }

    fn grep_page(&self, cx: &Cx<Self>) -> usize {
        paint::grep_page(cx.style(), &cx.views())
    }

    /// Действие списка: шаг и страница по найденному; `false` - оно не списка.
    pub(super) fn grep_step(&mut self, act: KeyAction, cx: &mut Cx<Self>) -> bool {
        let page = self.grep_page(cx);
        let to = self.grep().and_then(|(_, grep)| {
            let count = grep.lines.len();

            grep.list
                .step(act, Rows::Even { count, page }, false, |_| false)
        });
        if let Some(index) = to {
            self.pick(index, cx);
        }

        to.is_some()
    }

    /// Выбрана найденная строка `index`, она видна.
    fn pick(&mut self, index: usize, cx: &mut Cx<Self>) {
        let (now, page) = (cx.now, self.grep_page(cx));
        if let Some(grep) = self.grep_mut(cx) {
            let count = grep.rows.len();
            grep.list.select_without_scroll(index);
            let row = entry_of(&grep.rows, index);
            grep.list.show(row, Rows::Even { count, page }, now);
        }
        self.show_preview(cx);
    }

    /// Нажатие на строку `row`, `clicks`-е подряд: выбрана найденная, у файла - первая; второе -
    /// открыта. На месте пустого списка - подсказка о близком имени: ищется оно.
    pub(super) fn press_row(
        &mut self,
        row: usize,
        (clicks, aside): (usize, bool),
        cx: &mut Cx<Self>,
    ) {
        let Some((_, grep)) = self.grep() else {
            return;
        };
        if grep.lines.is_empty() {
            return self.take_guess(cx);
        }
        let index = match grep.rows.get(row) {
            Some(ResultRow::File(first, _) | ResultRow::Hit(first)) => *first,
            None => return,
        };
        match clicks > 1 {
            true => self.open_hit(index, aside, cx),
            false => self.pick(index, cx),
        }
    }

    /// Выбранная строка открыта; в пустом списке ищется близкое имя.
    pub(super) fn accept(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let Some((_, grep)) = self.grep() else {
            return;
        };
        match grep.lines.is_empty() {
            true => self.take_guess(cx),
            false => self.open_hit(grep.list.selected(), aside, cx),
        }
    }

    /// Близкое имя - в строку вместо набранного.
    fn take_guess(&mut self, cx: &mut Cx<Self>) {
        let guess = self.grep_mut(cx).and_then(|grep| grep.guess.take());
        if let Some((guess, line)) = guess.zip(self.line.get_mut(&(), cx)) {
            line.query_field = crate::widget::field::Field::new(guess);
            line.replace_focused = line
                .replacement_field
                .as_ref()
                .is_some_and(|with| with.text().is_empty());
            self.schedule_project_search(cx);
        }
    }

    /// Найденная строка `index` - во вкладке; окошко закрыто, когда её файл уже не временный.
    fn open_hit(&mut self, index: usize, aside: bool, cx: &mut Cx<Self>) {
        let Some((path, at)) = self.grep().and_then(|(_, grep)| {
            let line = grep.lines.get(index)?;

            Some((line.path.clone(), (line.line, line.column)))
        }) else {
            return;
        };
        let how = OpenParams {
            in_other_pane: aside,
            show: true,
            cause: JumpCause::SearchResult,
            ..OpenParams::default()
        };
        let at = Some(at.into());
        cx.send(TextsMsg::Open { path, at, how });
        cx.send(SearchMsg::Cancel);
    }

    /// Флажок замены у строки файла `row`.
    pub(super) fn toggle_excluded(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        if let Some(ResultRow::File(first, _)) = grep.rows.get(row) {
            let path = grep.lines[*first].path.clone();
            if !grep.excluded_files.remove(&path) {
                grep.excluded_files.insert(path);
            }
            grep.version += 1;
        }
    }

    /// Путь `old` переехал в `new`: найденное под ним - по новому пути.
    pub(super) fn grep_moved(&mut self, (old, new): (&Path, &Path), cx: &mut Cx<Self>) {
        let root = self.root.clone().unwrap_or_default();
        let shift = |grep: &mut ProjectSearch| {
            for line in &mut grep.lines {
                if let Some(path) = path_after_move(&line.path, old, new) {
                    line.name = relative(&path, &root).to_string_lossy().into_owned();
                    line.path = path;
                }
            }
            let skipped = std::mem::take(&mut grep.excluded_files).into_iter();
            grep.excluded_files = skipped
                .map(|path| path_after_move(&path, old, new).unwrap_or(path))
                .collect();
            grep.version += 1;
        };
        shift(&mut self.saved.grep);
        if let Some(grep) = self.grep_mut(cx) {
            shift(grep);
        }
    }

    /// Диск сменился: найденное могло устареть. Показанный список остаётся, но то же искомое в
    /// другой раз ищется заново.
    pub(super) fn mark_outdated(&mut self, cx: &mut Cx<Self>) {
        cx.invalidate_answers(WorkQueue::Search, crate::exec::work::Invalidation::All);
        self.saved.grep.is_outdated = true;
        if let Some(grep) = self.grep_mut(cx) {
            grep.is_outdated = true;
        }
    }
}
