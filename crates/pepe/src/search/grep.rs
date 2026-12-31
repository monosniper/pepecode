//! Поиск по проекту: ищет после паузы в наборе, показывает список найденного по файлам и
//! предпросмотр выбранной строки.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{SearchFlags, TextPosition, visible_path};
use winit::event::{MouseScrollDelta, TouchPhase};

use pepe_lib::{
    infra::util::{path_after_move, relative},
    search::project_search::{
        FoundLine,
        rows::{ResultRow, entries, entry_of},
    },
    search::scope::SearchScope,
};
use pepe_ui::text::UiText;

use super::{
    Search, edited_revision,
    line::{SearchLine, SearchMode, StartQuery},
    msg::{GrepStart, SearchMsg},
    open_texts, paint,
    scope::{CHECK_DIRECTORY, ScopeFields},
    view::{SearchKind, TYPING_DELAY},
};
use crate::{
    exec::{
        ComputeView, Cx, Reply, TrackingReader,
        input::KeyAction,
        view::{
            Area, AreaKey, AreaKind, AreaView, OpenCause, Place, PlaceView, Project, Rect, Window,
        },
        work::{Answer, DependsOn, Invalidation, Query, RequestSlot, WorkQueue},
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
    widget::{
        field::Field,
        list::{List, Rows, step},
    },
};

const GREP: RequestSlot = RequestSlot::new("grep");

/// Имя запроса цветов файла.
const COLOR_REQUEST: &str = "tint";

/// Поиск по проекту. Закрытое окошко отдаёт его следующему.
#[derive(Default)]
pub(super) struct ProjectSearch {
    /// Найденные строки; строки одного файла стоят подряд.
    pub(super) lines: Vec<FoundLine>,
    /// Строки списка: файлы и под каждым найденное в нём.
    pub(super) rows: Vec<ResultRow>,
    pub(super) list: List,
    /// Найдено больше, чем показано.
    pub(super) is_truncated: bool,
    /// Просмотрены не все файлы.
    pub(super) is_incomplete: bool,
    /// Близкое имя из проекта, если ничего не нашлось.
    pub(super) suggestion: Option<String>,
    pub(super) scope: ScopeFields,
    /// Файлы, в которых заменять не нужно.
    pub(super) excluded_files: HashSet<PathBuf>,
    /// Искомое, переключатели и область поиска, по которым составлен список.
    listed_query: Option<(String, SearchFlags, SearchScope)>,
    /// Последнее искомое, для которого пришёл ответ: с ним окошко открывается снова.
    last_query: String,
    /// Поиск идёт или ждёт паузы в наборе.
    pub(super) is_searching: bool,
    /// Когда начать поиск, если набор не продолжится.
    pub(super) search_deadline: Option<Instant>,
    /// Диск менялся после поиска.
    pub(super) is_outdated: bool,
    /// Файлы, цвета которых уже запрошены.
    color_requests: Vec<PathBuf>,
    /// Область текста предпросмотра, если фокус в ней.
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

pub(super) struct PreviewedFile;

impl ComputeView<Place> for PreviewedFile {
    /// Занимает свою часть окошка. Если список пуст, места нет, но предпросмотр остаётся открытым.
    fn compute_view(&self, _: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        views.read::<crate::panes::view::PaneRects>(&());
        views.read::<crate::panes::view::ShownFiles>(&());
        let prompt = views.read::<Prompt>(&());
        let prompt_with_results = prompt.filter(|it| it.rows.is_some_and(|rows| rows.count > 0));
        let style = views.style();
        let rect = prompt_with_results
            .map(|it| paint::preview_rect(it.replacement.is_some(), style, &views.views()));

        PlaceView {
            on_top: true,
            ..rect.unwrap_or_default().into()
        }
    }
}

impl ProjectSearch {
    /// Очищает список; выбор и прокрутка начинаются заново.
    fn clear(&mut self) {
        (self.lines, self.rows, self.is_truncated) = (Vec::new(), Vec::new(), false);
        (self.list, self.listed_query, self.focused_preview) = (List::default(), None, None);
        self.version += 1;
    }

    /// Что остаётся от закрытого окошка: список и выбор, но не идущий поиск.
    pub(super) fn into_saved(mut self) -> Self {
        (
            self.is_searching,
            self.search_deadline,
            self.focused_preview,
        ) = (false, None, None);
        self.scope.settle();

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

    /// Открывает окошко поиска по проекту с выделенным искомым, а без выделения - с прежним и его
    /// списком. Где искать, говорит `start`.
    pub(super) fn open_grep(
        &mut self,
        cause: OpenCause,
        (replace, start): (bool, GrepStart),
        cx: &mut Cx<Self>,
    ) {
        if cx.views().project().is_none() {
            return cx.refuse(UiText::NoProject);
        }
        let selected_query = self.query_from_selection(SearchKind::Grep, cx);
        self.close_scope_list(cx);
        if let GrepStart::Directory(directory) = &start {
            self.remember_directory(directory, cx);
        }
        let grep = match self.line.remove(&(), cx) {
            // То же окошко открывается заново, и предпросмотр остаётся.
            Some(SearchLine {
                mode: SearchMode::Grep(grep),
                flags,
                ..
            }) => {
                self.saved_search.flags = flags;

                *grep
            }
            Some(line) => {
                self.close_and_keep(line, cx);

                std::mem::take(&mut self.saved_search.grep)
            }
            None => std::mem::take(&mut self.saved_search.grep),
        };
        let query = selected_query.unwrap_or_else(|| StartQuery::Former(grep.last_query.clone()));
        let mut grep = ProjectSearch {
            focused_preview: None,
            ..grep
        };
        grep.scope.start(start);
        let replacement = replace.then(String::new);
        self.open(
            cause,
            (query, replacement),
            SearchMode::Grep(Box::new(grep)),
            cx,
        );
        self.schedule_project_search(cx);
    }

    /// Искомое набрано. Если список составлен по нему же, показывает предпросмотр выбранной строки,
    /// иначе очищает список и назначает поиск после паузы в наборе.
    pub(super) fn schedule_project_search(&mut self, cx: &mut Cx<Self>) {
        let search_deadline = cx.now + TYPING_DELAY;
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        line.update_query();
        let (query, has_query) = (line.query_field.text().to_owned(), line.query.is_some());
        let SearchMode::Grep(grep) = &mut line.mode else {
            return;
        };
        grep.search_deadline = None;
        // Пока в маске ошибка, найденное остаётся от прошлого поиска.
        let Ok(scope) = grep.scope.scope() else {
            grep.is_searching = false;
            return cx.cancel(GREP);
        };
        let query_key = (query, line.flags, scope);
        if grep.listed_query.as_ref() == Some(&query_key) && !grep.is_searching && !grep.is_outdated
        {
            return self.show_preview(cx);
        }
        grep.suggestion = None;
        grep.excluded_files.clear();
        grep.clear();
        grep.is_searching = has_query;
        match has_query {
            true => grep.search_deadline = Some(search_deadline),
            false => grep.last_query.clear(),
        }
        cx.cancel(GREP);
    }

    /// Составляет устаревший список заново. До ответа остаётся прежний, а снятые с замены файлы - и
    /// после него.
    pub(super) fn search_project_again(&mut self, cx: &mut Cx<Self>) {
        cx.invalidate_answers(WorkQueue::Search, Invalidation::All);
        let now = cx.now;
        if let Some(grep) = self.grep_mut(cx) {
            grep.search_deadline = Some(now);
        }
        self.run_project_search(cx);
    }

    /// Набор затих: ищет в открытых текстах, а остальные файлы читает с диска.
    pub(super) fn run_project_search(&mut self, cx: &mut Cx<Self>) {
        let search_deadline = self.grep().and_then(|(_, grep)| grep.search_deadline);
        if search_deadline.is_none_or(|search_deadline| search_deadline > cx.now) {
            return;
        }
        if let Some(grep) = self.grep_mut(cx) {
            grep.search_deadline = None;
        }
        let Some((root, (line, _))) = cx.read::<Project>(&()).zip(self.grep()) else {
            return;
        };
        let scope = self.scope_fields().and_then(|scope| scope.scope().ok());
        let Some((query, scope)) = line.query.clone().zip(scope) else {
            return;
        };
        let text = line.query_field.text().to_owned();
        let mask = scope.mask.as_ref().map_or("", |mask| mask.text());
        let flags = line.flags;
        let cache_key = format!(
            "{root:?} {flags:?} {:?} {} {mask:?} {text}",
            scope.directory, scope.has_vendor
        );
        let project_query = system::ProjectQuery {
            root: root.clone(),
            query,
            text,
            scope,
            open_texts: open_texts(cx),
        };
        let edited_texts = cx.ids::<Text>().filter_map(|path| {
            let revision = edited_revision(path, cx)?;

            Some((path.clone(), revision))
        });
        self.searched_edits = edited_texts.collect();
        let query = Query::cancellable(WorkQueue::Search, move |system, token| {
            system.search_project(&project_query, &|| token.is_needed())
        });
        cx.query(
            query
                .cached_for(DependsOn::Project, cache_key)
                .in_slot(GREP),
            SearchMsg::ProjectMatches,
        );
    }

    /// Пришёл список найденного: сначала сохранённый, затем свежий, если он другой. Если искомое то
    /// же, выбор в списке остаётся на месте.
    pub(super) fn results_received(&mut self, answer: Answer<ProjectMatches>, cx: &mut Cx<Self>) {
        let Some((line, grep)) = self.grep() else {
            return;
        };
        let no_matches = || ProjectMatches {
            query: (line.query_field.text().to_owned(), line.flags),
            scope: grep.scope.scope().unwrap_or_default(),
            lines: Arc::default(),
            is_truncated: false,
            is_incomplete: false,
            suggestion: None,
        };
        let matches = match answer {
            Answer::Fresh(matches) | Answer::Cached(matches) => matches,
            Answer::Failed => no_matches(),
        };
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        let (text, flags) = matches.query;
        let query_key = (text, flags, matches.scope);
        let keeps_selection = !grep.is_searching && grep.listed_query.as_ref() == Some(&query_key);
        grep.lines = matches.lines.to_vec();
        grep.rows = entries(grep.lines.iter().map(|line| line.path.as_path()));
        (grep.is_truncated, grep.is_incomplete) = (matches.is_truncated, matches.is_incomplete);
        (grep.suggestion, grep.is_searching) = (matches.suggestion, false);
        grep.last_query.clone_from(&query_key.0);
        (grep.listed_query, grep.is_outdated) = (Some(query_key), false);
        match keeps_selection {
            true => {
                let last_index = grep.lines.len().saturating_sub(1);
                grep.list
                    .select_without_scroll(grep.list.selected().min(last_index));
            }
            false => grep.list = List::default(),
        }
        grep.version += 1;
        self.request_colors(cx);
        self.show_preview(cx);
    }

    /// Запрашивает цвета найденных строк. Последним запрошен первый файл списка: он и разбирается
    /// первым.
    fn request_colors(&mut self, cx: &mut Cx<Self>) {
        self.cancel_color_requests(cx);
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        let mut seen_paths = BTreeSet::new();
        let files = grep.lines.iter().map(|line| &line.path);
        let files = files.filter(|path| seen_paths.insert(*path)).cloned();
        grep.color_requests = files.collect();
        for path in grep.color_requests.iter().rev() {
            let (request, slot) = (
                FileColorsRequest {
                    path: path.clone(),
                    from_tabs: true,
                    text: None,
                },
                RequestSlot::for_file(COLOR_REQUEST, path),
            );
            let path = path.clone();
            cx.ask::<Highlighting>(request, slot, move |reply| SearchMsg::ColorsReceived {
                path: path.clone(),
                reply,
            });
        }
    }

    /// Отменяет запросы цветов для прежнего списка.
    fn cancel_color_requests(&mut self, cx: &mut Cx<Self>) {
        let requested = self
            .grep_mut(cx)
            .map(|grep| std::mem::take(&mut grep.color_requests));
        for path in requested.unwrap_or_default() {
            cx.cancel(RequestSlot::for_file(COLOR_REQUEST, &path));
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

    /// Открывает файл выбранной строки в предпросмотре и выделяет в нём найденное.
    fn show_preview(&mut self, cx: &mut Cx<Self>) {
        let selected = self.grep().and_then(|(_, grep)| {
            let line = grep.lines.get(grep.list.selected())?;
            let end = line.column + line.length;

            Some((line.path.clone(), (line.line, line.column), end))
        });
        let Some((path, (line, column), end)) = selected else {
            return;
        };
        if self.previewed_file.get(&path).is_none() {
            self.hide_preview(cx);
            if let Some(grep) = self.grep_mut(cx) {
                grep.focused_preview = None;
            }
            self.previewed_file.insert(path.clone(), PreviewedFile, cx);
        }
        let target = Some(JumpTarget {
            end: Some(TextPosition { line, column: end }),
            center: false,
            ..(line, column).into()
        });
        let params = OpenParams {
            for_preview: true,
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: target,
            params,
        });
    }

    /// Убирает предпросмотр. Текст, открытый ради него, закроет владелец текстов.
    pub(super) fn hide_preview(&mut self, cx: &mut Cx<Self>) {
        for path in self.previewed_file.ids() {
            self.previewed_file.remove(&path, cx);
        }
    }

    /// Окошко закрыто: отменяет поиск и запросы цветов, сохраняет список.
    pub(super) fn close_project_search(&mut self, grep: ProjectSearch, cx: &mut Cx<Self>) {
        cx.cancel(GREP);
        cx.cancel(CHECK_DIRECTORY);
        for path in &grep.color_requests {
            cx.cancel(RequestSlot::for_file(COLOR_REQUEST, path));
        }
        self.hide_preview(cx);
        self.saved_search.grep = grep.into_saved();
    }

    /// Прокручивает список под колесом мыши.
    pub(super) fn wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (name_rows, grep_page) = (self.name_rows(cx), self.visible_grep_rows(cx));
        let (line_height, now) = (cx.style().line() as f64, cx.now);
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        match &mut line.mode {
            SearchMode::Grep(grep) => {
                let count = grep.rows.len();
                grep.list.wheel(
                    wheel,
                    line_height,
                    Rows::Even {
                        count,
                        page: grep_page,
                    },
                    now,
                );
            }
            mode => {
                if let Some(list) = mode.name_list_mut() {
                    list.wheel(wheel, line_height, name_rows, now);
                }
            }
        }
    }

    fn visible_grep_rows(&self, cx: &Cx<Self>) -> usize {
        paint::visible_grep_rows(cx.style(), &cx.views())
    }

    /// Исполняет действие списка: шаг или страницу по строкам, где строки файлов пропускаются.
    /// Возвращает, относится ли действие к списку.
    pub(super) fn handle_grep_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) -> bool {
        // Страница на строку короче видимого: место строки файла занимает найденное за ней.
        let page = self.visible_grep_rows(cx).saturating_sub(1);
        let target = self.grep().and_then(|(_, grep)| {
            let count = grep.rows.len();
            let selected_row = entry_of(&grep.rows, grep.list.selected());
            let is_file = |row: usize| matches!(grep.rows[row], ResultRow::File(..));
            let row = step(
                action,
                selected_row,
                Rows::Even { count, page },
                false,
                is_file,
            )?;

            match grep.rows[row] {
                ResultRow::Hit(index) | ResultRow::File(index, _) => Some(index),
            }
        });
        if let Some(index) = target {
            self.select_match(index, cx);
        }

        target.is_some()
    }

    /// Выбирает найденную строку `index` и прокручивает список к ней.
    fn select_match(&mut self, index: usize, cx: &mut Cx<Self>) {
        let (now, page) = (cx.now, self.visible_grep_rows(cx));
        if let Some(grep) = self.grep_mut(cx) {
            let count = grep.rows.len();
            grep.list.select_without_scroll(index);
            let (row, rows) = (entry_of(&grep.rows, index), Rows::Even { count, page });
            // Вместе с первой строкой файла видно и его имя.
            if let Some(above) = row.checked_sub(1)
                && matches!(grep.rows.get(above), Some(ResultRow::File(..)))
            {
                grep.list.show(above, rows, now);
            }
            grep.list.show(row, rows, now);
        }
        self.show_preview(cx);
    }

    /// Нажатие на строку `row`, `clicks` раз подряд. Одно выбирает найденное (у файла - первое в
    /// нём), второе открывает. В пустом списке на этом месте стоит близкое имя: нажатие ищет его.
    pub(super) fn press_grep_row(
        &mut self,
        row: usize,
        (clicks, is_aside): (usize, bool),
        cx: &mut Cx<Self>,
    ) {
        let Some((_, grep)) = self.grep() else {
            return;
        };
        if grep.lines.is_empty() {
            return self.search_suggestion(cx);
        }
        let index = match grep.rows.get(row) {
            Some(ResultRow::File(first, _) | ResultRow::Hit(first)) => *first,
            None => return,
        };
        match clicks > 1 {
            true => self.open_match(index, is_aside, cx),
            false => self.select_match(index, cx),
        }
    }

    /// Открывает выбранную строку, а в пустом списке ищет близкое имя.
    pub(super) fn accept_selected(&mut self, is_aside: bool, cx: &mut Cx<Self>) {
        let Some((_, grep)) = self.grep() else {
            return;
        };
        match grep.lines.is_empty() {
            true => self.search_suggestion(cx),
            false => self.open_selected(is_aside, cx),
        }
    }

    /// Открывает выбранную строку; в пустом списке ничего не делает.
    pub(super) fn open_selected(&mut self, is_aside: bool, cx: &mut Cx<Self>) {
        if let Some(index) = self.grep().map(|(_, grep)| grep.list.selected()) {
            self.open_match(index, is_aside, cx);
        }
    }

    /// Выбирает первое найденное в следующем или предыдущем (`step`) файле списка. У крайнего файла
    /// выбор остаётся на месте.
    pub(super) fn step_file(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some((_, grep)) = self.grep() else {
            return;
        };
        let first_matches = grep.rows.iter().filter_map(|row| match row {
            ResultRow::File(first, _) => Some(*first),
            ResultRow::Hit(_) => None,
        });
        let first_matches: Vec<usize> = first_matches.collect();
        let next_file = first_matches.partition_point(|first| *first <= grep.list.selected());
        // `next_file` - номер файла за выбранным.
        let target = next_file.checked_add_signed(step - 1);
        if let Some(index) = target.and_then(|file| first_matches.get(file)) {
            self.select_match(*index, cx);
        }
    }

    /// Подставляет близкое имя вместо набранного и ищет его.
    fn search_suggestion(&mut self, cx: &mut Cx<Self>) {
        let suggestion = self.grep_mut(cx).and_then(|grep| grep.suggestion.take());
        if let Some((suggestion, line)) = suggestion.zip(self.line.get_mut(&(), cx)) {
            line.query_field = Field::new(suggestion);
            line.replace_focused = line
                .replacement_field
                .as_ref()
                .is_some_and(|field| field.text().is_empty());
            self.schedule_project_search(cx);
        }
    }

    /// Открывает найденную строку `index` во вкладке и закрывает окошко.
    fn open_match(&mut self, index: usize, is_aside: bool, cx: &mut Cx<Self>) {
        let Some((path, position)) = self.grep().and_then(|(_, grep)| {
            let line = grep.lines.get(index)?;

            Some((line.path.clone(), (line.line, line.column)))
        }) else {
            return;
        };
        let params = OpenParams {
            in_other_pane: is_aside,
            show: true,
            cause: JumpCause::SearchResult,
            ..OpenParams::default()
        };
        let target = Some(position.into());
        cx.send(TextsMsg::Open {
            path,
            at: target,
            params,
        });
        cx.send(SearchMsg::Cancel);
    }

    /// Переключает флажок замены у строки файла `row`.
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

    /// Путь `old` стал `new`: найденное под ним переходит на новый путь.
    pub(super) fn move_grep_paths(&mut self, (old, new): (&Path, &Path), cx: &mut Cx<Self>) {
        let root = self.root.clone().unwrap_or_default();
        let move_paths = |grep: &mut ProjectSearch| {
            let mut is_listed = false;
            for line in &mut grep.lines {
                if let Some(path) = path_after_move(&line.path, old, new) {
                    line.name = visible_path(relative(&path, &root)).into_text();
                    line.path = path;
                    is_listed = true;
                }
            }
            let excluded_files = std::mem::take(&mut grep.excluded_files).into_iter();
            grep.excluded_files = excluded_files
                .map(|path| path_after_move(&path, old, new).unwrap_or(path))
                .collect();
            // Показаны только найденные строки: без них вид прежний.
            grep.version += u64::from(is_listed);
        };
        let searched_edits = std::mem::take(&mut self.searched_edits).into_iter();
        self.searched_edits = searched_edits
            .map(|(path, edit)| (path_after_move(&path, old, new).unwrap_or(path), edit))
            .collect();
        move_paths(&mut self.saved_search.grep);
        if let Some(grep) = self.grep_mut(cx) {
            move_paths(grep);
        }
    }

    /// Диск сменился, и найденное могло устареть. Показанный список остаётся, но при следующем
    /// поиске того же искомого он составляется заново.
    pub(super) fn mark_outdated(&mut self, cx: &mut Cx<Self>) {
        cx.invalidate_answers(WorkQueue::Search, Invalidation::All);
        self.mark_lines_outdated(cx);
    }

    /// Текст `path` сменился: если искали не в таких его правках, найденное устарело.
    pub(super) fn searched_text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let is_known = self.searched_edits.get(path).copied() == edited_revision(path, cx);
        let is_outdated = (self.grep()).map_or(self.saved_search.grep.is_outdated, |(_, grep)| {
            grep.is_outdated
        });
        if !is_known && !is_outdated {
            self.mark_lines_outdated(cx);
        }
    }

    fn mark_lines_outdated(&mut self, cx: &mut Cx<Self>) {
        self.saved_search.grep.is_outdated = true;
        if let Some(grep) = self.grep_mut(cx) {
            grep.is_outdated = true;
        }
    }
}
