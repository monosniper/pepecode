//! Поиск и замена в тексте активной вкладки.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{CaretRange, Command, TextPosition};
use pepe_lib::search::find::{next, selected_line, swaps_in_line};
use pepe_ui::{draw::TextDecorations, text::Phrase};

use super::{
    Search,
    line::{SearchLine, SearchMode},
    msg::{AfterSearch, SearchMatch, SearchMsg},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        view::{AreaKey, OpenCause, Stack, WorkIndicator},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    search::view::INPUT_LINE,
    status::msg::StatusMsg,
    texts::{
        msg::{JumpCause, JumpTarget, TextsMsg},
        view::{Caret, Decorations, Text, TextView, search_preview_text},
    },
};

/// Место поиска в тексте.
pub(super) const FIND: RequestSlot = RequestSlot::new("find");

/// Строка поиска в тексте.
pub(super) struct TextSearch {
    /// Где ищут.
    pub(super) path: PathBuf,
    /// Ревизия, о которой спрошено последней.
    searched_revision: u64,
    /// По найденному уже шагали: уход с места, где начали искать, - в истории.
    has_stepped: bool,
}

/// Вхождения в тексте файла: их подсвечивает текст.
pub(super) struct TextMatches {
    places: Arc<Vec<SearchMatch>>,
    revision: u64,
}

impl ComputeView<Decorations> for TextMatches {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        TextDecorations {
            search_matches: self.places.clone(),
            ..TextDecorations::default()
        }
    }
}

/// Клавиши - у области `area`.
pub(super) fn is_focused(area: &AreaKey, views: &ViewReader) -> bool {
    views
        .read::<Stack>(&())
        .is_some_and(|stack| stack.focused_area == *area)
}

/// Выделенное в одну строку в тексте `path`.
fn selected(path: &PathBuf, views: &ViewReader) -> Option<String> {
    let (text, caret) = (views.read::<Text>(path)?, views.read::<Caret>(path)?);

    selected_line(caret.selection, &text.snapshot)
}

impl TextMatches {
    /// Номер вхождения, которое выделено, и сколько их.
    pub(super) fn counter(&self, path: &PathBuf, views: &ViewReader) -> (Option<usize>, usize) {
        let start = views
            .read::<Caret>(path)
            .and_then(|caret| caret.selection)
            .map(|(start, _)| (start.line, start.column));
        let key = |&(line, column, _): &SearchMatch| (line, column);
        let at = start.and_then(|start| self.places.binary_search_by_key(&start, key).ok());

        (at, self.places.len())
    }
}

impl Search {
    /// Искомое, с которым открывают строку: выделенное в тексте перед пользователем. Клавиши у
    /// поля окошка поиска по проекту, а в предпросмотре найденное - его выделение не
    /// пользователя.
    pub(super) fn query_from_selection(&self, cx: &Cx<Self>) -> Option<String> {
        let views = cx.views();
        let grepping = self
            .line
            .get(&())
            .is_some_and(|line| matches!(line.mode, SearchMode::Grep(_)));
        let path = match search_preview_text(&views) {
            Some(_) if grepping && is_focused(&INPUT_LINE, &views) => return None,
            Some(path) => path,
            None => views.read::<ShownFiles>(&())?.active()?,
        };

        selected(path, &views)
    }

    /// Строка поиска в тексте: с выделенным, без него - с прежним искомым открытой; поле замены -
    /// по просьбе или если было открыто. Не у текста её нет.
    pub(super) fn open_find(&mut self, cause: OpenCause, replace: bool, cx: &mut Cx<Self>) {
        let selected = self.query_from_selection(cx);
        let path = cx.read::<ShownFiles>(&()).and_then(|shown| shown.active());
        let shown = path.filter(|path| cx.read::<Text>(path).is_some_and(|text| text.supported));
        let open = match self.line.get(&()) {
            Some(SearchLine {
                mode: SearchMode::Find(find),
                query_field: query,
                replacement_field: with,
                ..
            }) => Some((
                query.text().to_owned(),
                with.as_ref().map(|with| with.text().to_owned()),
                find.has_stepped,
            )),
            // Окошко поиска по проекту закрыто, даже если искать не в чем.
            Some(SearchLine {
                mode: SearchMode::Grep(_),
                ..
            }) => {
                self.close(cx);

                None
            }
            _ => None,
        };
        let Some(path) = shown.cloned() else {
            return;
        };
        let (text, with, stepped) = open.unwrap_or_default();
        let find = TextSearch {
            path,
            searched_revision: 0,
            has_stepped: stepped,
        };
        let with = with.or(replace.then(String::new));
        self.open(
            cause,
            (selected.unwrap_or(text), with),
            SearchMode::Find(find),
            cx,
        );
        self.run_search(AfterSearch::Select, cx);
    }

    pub(super) fn find(&self) -> Option<(&SearchLine, &TextSearch)> {
        let line = self.line.get(&())?;
        match &line.mode {
            SearchMode::Find(find) => Some((line, find)),
            _ => None,
        }
    }

    /// Ищет набранное в нынешнем тексте; искать нечего - найденное исчезает.
    pub(super) fn run_search(&mut self, then: AfterSearch, cx: &mut Cx<Self>) {
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        line.update_query();
        let wanted = line.query.clone();
        let SearchMode::Find(find) = &mut line.mode else {
            return;
        };
        let text = cx.read::<Text>(&find.path);
        find.searched_revision = text.map_or(0, TextView::revision);
        let Some((query, text)) = wanted.zip(text) else {
            let path = find.path.clone();
            self.found.remove(&path, cx);
            return cx.cancel(FIND);
        };
        let (snapshot, revision) = (text.snapshot.clone(), text.revision());
        let seek = Query::cancellable(WorkQueue::Search, move |_, wanted| {
            let found = snapshot.find(&query, || wanted.is_needed());

            found.unwrap_or_default()
        });
        cx.query(
            seek.in_slot(FIND).indicator(WorkIndicator::Searching),
            move |answer| SearchMsg::Found {
                revision,
                then,
                answer,
            },
        );
    }

    /// Найденное в тексте: подсвечено, ближайшее выделено.
    pub(super) fn matches_found(
        &mut self,
        revision: u64,
        then: AfterSearch,
        answer: Answer<Vec<SearchMatch>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(path) = self.find().map(|(_, find)| find.path.clone()) else {
            return;
        };
        let places = match answer {
            Answer::Fresh(places) | Answer::Cached(places) => Arc::new(places),
            Answer::Failed => Arc::default(),
        };
        self.found
            .insert(path, TextMatches { places, revision }, cx);
        if then != AfterSearch::KeepSelection {
            self.jump(0, cx);
        }
        // Выделение убирает сообщение: сказано после него.
        if let AfterSearch::ReportReplaced(count) = then {
            let said = Phrase::Replaced { count, files: 1 }.to_string();
            cx.send(StatusMsg::Done(said));
        }
    }

    /// Место, от которого шагают: начало выделения или курсор.
    fn jump_start(path: &PathBuf, cx: &Cx<Self>) -> (usize, usize) {
        let caret = cx.read::<Caret>(path);
        let at = caret.map(|it| it.selection.map_or(it.position, |(start, _)| start));

        at.map_or((0, 0), |at| (at.line, at.column))
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или прошлое (-1), по
    /// кругу.
    pub(super) fn jump(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some((_, find)) = self.find() else {
            return;
        };
        let (path, first) = (find.path.clone(), !find.has_stepped);
        let found = self.found.get(&path).filter(|it| !it.places.is_empty());
        let Some(found) = found else {
            return;
        };
        let (line, start, end) =
            found.places[next(&found.places, Self::jump_start(&path, cx), step)];
        if first
            && let Some(line) = self.line.get_mut(&(), cx)
            && let SearchMode::Find(find) = &mut line.mode
        {
            find.has_stepped = true;
        }
        let at = JumpTarget {
            end: Some(TextPosition { line, column: end }),
            center: false,
            ..(line, start).into()
        };
        let cause = JumpCause::SearchStep { first };
        cx.send(TextsMsg::MoveCaret { path, at, cause });
    }

    /// Найденное можно менять: поле замены открыто, найдено в нынешнем тексте.
    fn replacements(
        &self,
        lines: impl Iterator<Item = usize>,
        cx: &Cx<Self>,
    ) -> Option<Vec<(TextPosition, TextPosition, String)>> {
        let (line, find) = self.find()?;
        let (query, with) = (line.query.as_ref()?, line.replacement_field.as_ref()?);
        let text = cx.read::<Text>(&find.path)?;
        if self.found.get(&find.path)?.revision != text.revision() {
            return None;
        }
        let replacements =
            lines.flat_map(|line| swaps_in_line(&text.snapshot, (query, with.text()), line));

        Some(replacements.collect())
    }

    /// Выделенное вхождение - на замену, затем выделено следующее; не выделено ни одно - выделено
    /// ближайшее.
    pub(super) fn replace_one(&mut self, cx: &mut Cx<Self>) {
        let Some(found) = self.find().and_then(|(_, find)| self.found.get(&find.path)) else {
            return;
        };
        let path = self.find().map(|(_, find)| &find.path);
        let at = path.and_then(|path| found.counter(path, &cx.views()).0);
        let Some((line, start, end)) = at.map(|at| found.places[at]) else {
            return self.jump(0, cx);
        };
        if let Some(mut replacements) = self.replacements([line].into_iter(), cx) {
            replacements.retain(|(from, to, _)| (from.column, to.column) == (start, end));
            self.replace(replacements, None, cx);
        }
    }

    /// Все вхождения - на замену одной правкой.
    pub(super) fn replace_all(&mut self, cx: &mut Cx<Self>) {
        let Some(found) = self.find().and_then(|(_, find)| self.found.get(&find.path)) else {
            return;
        };
        let mut lines: Vec<usize> = found.places.iter().map(|&(line, ..)| line).collect();
        lines.dedup();
        if let Some(mut replacements) = self.replacements(lines.into_iter(), cx) {
            replacements.reverse();
            let count = replacements.len();
            self.replace(replacements, Some(count), cx);
        }
    }

    fn replace(
        &mut self,
        replacements: Vec<(TextPosition, TextPosition, String)>,
        all: Option<usize>,
        cx: &mut Cx<Self>,
    ) {
        let Some(path) = self.find().map(|(_, find)| find.path.clone()) else {
            return;
        };
        let Some(revision) = cx.read::<Text>(&path).map(TextView::revision) else {
            return;
        };
        cx.send(TextsMsg::Edit {
            path,
            revision,
            command: Command::Replace(replacements),
            reveal: true,
        });
        cx.send(SearchMsg::Replaced { revision, all });
    }

    /// Замена в тексте `revision` отдана ему: принял - поиск дальше, отказал (вопрос о диске) -
    /// ничего.
    pub(super) fn replaced(&mut self, revision: u64, all: Option<usize>, cx: &mut Cx<Self>) {
        let path = self.find().map(|(_, find)| &find.path);
        let now = path.and_then(|path| cx.read::<Text>(path));
        if now.is_some_and(|text| text.revision() != revision) {
            self.run_search(
                all.map_or(AfterSearch::Select, AfterSearch::ReportReplaced),
                cx,
            );
        }
    }

    /// Курсоры с выделением - на все вхождения, главный - на ближайшем; строка закрыта.
    pub(super) fn select_found(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = self.find().map(|(_, find)| find.path.clone()) else {
            return;
        };
        let found = self.found.get(&path).filter(|it| !it.places.is_empty());
        let Some((found, text)) = found.zip(cx.read::<Text>(&path)) else {
            return;
        };
        let ranges = found.places.iter().map(|&(line, start, end)| {
            let at = |column| TextPosition { line, column };

            CaretRange {
                anchor: at(start),
                position: at(end),
            }
        });
        let mut ranges: Vec<_> = ranges.collect();
        // Главный курсор - последний.
        let main = ranges.remove(next(&found.places, Self::jump_start(&path, cx), 0));
        ranges.push(main);
        self.close(cx);
        cx.send(TextsMsg::Edit {
            path,
            revision: text.revision(),
            command: Command::SetCarets(ranges),
            reveal: true,
        });
    }

    /// Текст, в котором ищут, сменился: ищется заново, выделение стоит.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let asked = self.find().filter(|(_, find)| find.path == *path);
        let now = cx.read::<Text>(path).map(TextView::revision);
        if let Some((_, find)) = asked
            && now.is_some_and(|now| now != find.searched_revision)
        {
            self.run_search(AfterSearch::KeepSelection, cx);
        }
    }

    /// Показан другой файл: искали не в нём.
    pub(super) fn shown_changed(&mut self, cx: &mut Cx<Self>) {
        let active = cx.read::<ShownFiles>(&()).and_then(|shown| shown.active());
        if self
            .find()
            .is_some_and(|(_, find)| Some(&find.path) != active)
        {
            self.close(cx);
        }
    }
}
