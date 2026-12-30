//! Поиск и замена в тексте активной вкладки.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{CaretRange, Command, TextPosition};
use pepe_lib::search::{
    files::selected_file_query,
    find::{next, selected_line, swaps_in_line},
};
use pepe_ui::{
    draw::TextDecorations,
    text::{Phrase, UiText},
};

use super::{
    Search,
    line::{SearchLine, SearchMode, StartQuery},
    msg::{AfterSearch, SearchMatch, SearchMsg},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        view::{AreaKey, OpenCause, Stack, WorkRank},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::{ShownFiles, search_preview_text},
    search::view::{INPUT_LINE, SearchKind},
    status::msg::StatusMsg,
    texts::{
        msg::{JumpCause, JumpTarget, TextsMsg},
        view::{Caret, Decorations, Text, TextView},
    },
};

pub(super) const FIND: RequestSlot = RequestSlot::new("find");

/// Строка поиска в тексте.
pub(super) struct TextSearch {
    pub(super) path: PathBuf,
    /// Ревизия текста, для которой искали последний раз.
    searched_revision: u64,
    /// По вхождениям уже переходили. Первый переход запоминает в истории место, откуда начали.
    has_stepped: bool,
}

/// Вхождения в тексте файла; текст их подсвечивает.
pub(super) struct TextMatches {
    matches: Arc<Vec<SearchMatch>>,
    revision: u64,
}

impl ComputeView<Decorations> for TextMatches {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        TextDecorations {
            search_matches: self.matches.clone(),
            ..TextDecorations::default()
        }
    }
}

/// Фокус клавиатуры в области `area`.
pub(super) fn is_focused(area: &AreaKey, views: &ViewReader) -> bool {
    views
        .read::<Stack>(&())
        .is_some_and(|stack| stack.focused_area == *area)
}

/// Выделенное в тексте `path`, если оно годится в искомое.
fn selected_text(path: &PathBuf, views: &ViewReader) -> Option<String> {
    let (text, caret) = (views.read::<Text>(path)?, views.read::<Caret>(path)?);

    selected_line(caret.selection, &text.snapshot)
}

impl TextMatches {
    /// Номер выделенного вхождения и сколько их всего.
    pub(super) fn counter(&self, path: &PathBuf, views: &ViewReader) -> (Option<usize>, usize) {
        let selection_start = views
            .read::<Caret>(path)
            .and_then(|caret| caret.selection)
            .map(|(start, _)| (start.line, start.column));
        let match_start = |&(line, column, _): &SearchMatch| (line, column);
        let index = selection_start
            .and_then(|start| self.matches.binary_search_by_key(&start, match_start).ok());

        (index, self.matches.len())
    }
}

impl Search {
    /// Искомое, с которым открывают строку поиска `kind`: выделенное в показанном тексте. Из
    /// предпросмотра оно не берётся, пока фокус в поле окошка поиска по проекту: там выделено
    /// найденное, а не выбор пользователя. Спрашивают о нём до того, как закрыта прежняя строка.
    pub(super) fn query_from_selection(
        &self,
        kind: SearchKind,
        cx: &Cx<Self>,
    ) -> Option<StartQuery> {
        let views = cx.views();
        let is_grep_open = self
            .line
            .get(&())
            .is_some_and(|line| matches!(line.mode, SearchMode::Grep(_)));
        let path = match search_preview_text(&views) {
            Some(_) if is_grep_open && is_focused(&INPUT_LINE, &views) => return None,
            Some(path) => path,
            None => views.read::<ShownFiles>(&())?.active()?,
        };

        let selected_text = selected_text(path, &views)?;
        let query = match kind {
            SearchKind::Find | SearchKind::Grep => selected_text,
            SearchKind::File => selected_file_query(&selected_text)?,
            SearchKind::Symbol | SearchKind::FileSymbol if selected_text.trim().is_empty() => {
                return None;
            }
            SearchKind::Symbol | SearchKind::FileSymbol => selected_text,
        };

        Some(StartQuery::Selected(query))
    }

    /// Открывает строку поиска в тексте. Искомое - выделенное, а без выделения - прежнее. Поле
    /// замены есть, если его просят (`replace`) или оно уже было открыто. Если показан не текст,
    /// строка не открывается.
    pub(super) fn open_find(&mut self, cause: OpenCause, replace: bool, cx: &mut Cx<Self>) {
        let selected_query = self.query_from_selection(SearchKind::Find, cx);
        let active_path = cx.read::<ShownFiles>(&()).and_then(|panes| panes.active());
        let text_path =
            active_path.filter(|path| cx.read::<Text>(path).is_some_and(|text| text.is_supported));
        let previous = match self.line.get(&()) {
            Some(SearchLine {
                mode: SearchMode::Find(find),
                query_field,
                replacement_field,
                ..
            }) => Some((
                query_field.text().to_owned(),
                replacement_field
                    .as_ref()
                    .map(|field| field.text().to_owned()),
                find.has_stepped,
            )),
            // Окошко поиска по проекту закрывается, даже если искать не в чем.
            Some(SearchLine {
                mode: SearchMode::Grep(_),
                ..
            }) => {
                self.close(cx);

                None
            }
            _ => None,
        };
        let Some(path) = text_path.cloned() else {
            return;
        };
        let (query_text, replacement, has_stepped) = previous.unwrap_or_default();
        let find = TextSearch {
            path,
            searched_revision: 0,
            has_stepped,
        };
        let replacement = replacement.or(replace.then(String::new));
        self.open(
            cause,
            (
                selected_query.unwrap_or(StartQuery::Former(query_text)),
                replacement,
            ),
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

    /// Ищет набранное в нынешнем тексте; если искать нечего, убирает найденное.
    pub(super) fn run_search(&mut self, after_search: AfterSearch, cx: &mut Cx<Self>) {
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        line.update_query();
        let line_query = line.query.clone();
        let SearchMode::Find(find) = &mut line.mode else {
            return;
        };
        let text = cx.read::<Text>(&find.path);
        find.searched_revision = text.map_or(0, TextView::revision);
        let Some((query, text)) = line_query.zip(text) else {
            let path = find.path.clone();
            self.text_matches.remove(&path, cx);
            return cx.cancel(FIND);
        };
        let (snapshot, revision) = (text.snapshot.clone(), text.revision());
        let search = Query::cancellable(WorkQueue::Search, move |_, token| {
            let matches = snapshot.find(&query, || token.is_needed());

            matches.unwrap_or_default()
        });
        cx.query(
            search
                .in_slot(FIND)
                .shown(UiText::WorkSearching, WorkRank::Requested),
            move |answer| SearchMsg::Found {
                revision,
                after_search,
                answer,
            },
        );
    }

    /// Вхождения найдены: текст их подсвечивает, а ближайшее выделяется, если этого ждали.
    pub(super) fn matches_found(
        &mut self,
        revision: u64,
        after_search: AfterSearch,
        answer: Answer<Vec<SearchMatch>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(path) = self.find().map(|(_, find)| find.path.clone()) else {
            return;
        };
        let matches = match answer {
            Answer::Fresh(matches) | Answer::Cached(matches) => Arc::new(matches),
            Answer::Failed => Arc::default(),
        };
        self.text_matches
            .insert(path, TextMatches { matches, revision }, cx);
        if after_search != AfterSearch::KeepSelection {
            self.jump(0, cx);
        }
        // Выделение стирает строку статуса, поэтому сообщение посылается после него.
        if let AfterSearch::ReportReplaced(count) = after_search {
            let report = Phrase::Replaced { count, files: 1 }.to_string();
            cx.send(StatusMsg::Done(report));
        }
    }

    /// Откуда переходят к вхождению: начало выделения или курсор.
    fn jump_start(path: &PathBuf, cx: &Cx<Self>) -> (usize, usize) {
        let caret = cx.read::<Caret>(path);
        let position = caret.map(|it| it.selection.map_or(it.position, |(start, _)| start));

        position.map_or((0, 0), |position| (position.line, position.column))
    }

    /// Выделяет вхождение: ближайшее к курсору (`step` 0), следующее (1) или прошлое (-1), по
    /// кругу.
    pub(super) fn jump(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some((_, find)) = self.find() else {
            return;
        };
        let (path, is_first) = (find.path.clone(), !find.has_stepped);
        let text_matches = self
            .text_matches
            .get(&path)
            .filter(|it| !it.matches.is_empty());
        let Some(text_matches) = text_matches else {
            return;
        };
        let (line, start, end) =
            text_matches.matches[next(&text_matches.matches, Self::jump_start(&path, cx), step)];
        if is_first
            && let Some(line) = self.line.get_mut(&(), cx)
            && let SearchMode::Find(find) = &mut line.mode
        {
            find.has_stepped = true;
        }
        let target = JumpTarget {
            end: Some(TextPosition { line, column: end }),
            center: false,
            ..(line, start).into()
        };
        let cause = JumpCause::SearchStep { is_first };
        cx.send(TextsMsg::MoveCaret {
            path,
            at: target,
            cause,
        });
    }

    /// Правки, заменяющие вхождения в строках `lines`; `None`, если поля замены нет или найденное
    /// относится к прежней ревизии текста.
    fn replacements_in_lines(
        &self,
        lines: impl Iterator<Item = usize>,
        cx: &Cx<Self>,
    ) -> Option<Vec<(TextPosition, TextPosition, String)>> {
        let (line, find) = self.find()?;
        let (query, replacement_field) = (line.query.as_ref()?, line.replacement_field.as_ref()?);
        let text = cx.read::<Text>(&find.path)?;
        if self.text_matches.get(&find.path)?.revision != text.revision() {
            return None;
        }
        let replacements = lines.flat_map(|line| {
            swaps_in_line(&text.snapshot, (query, replacement_field.text()), line)
        });

        Some(replacements.collect())
    }

    /// Заменяет выделенное вхождение и выделяет следующее. Если ни одно не выделено, выделяет
    /// ближайшее.
    pub(super) fn replace_one(&mut self, cx: &mut Cx<Self>) {
        let Some(text_matches) = self
            .find()
            .and_then(|(_, find)| self.text_matches.get(&find.path))
        else {
            return;
        };
        let path = self.find().map(|(_, find)| &find.path);
        let index = path.and_then(|path| text_matches.counter(path, &cx.views()).0);
        let Some((line, start, end)) = index.map(|index| text_matches.matches[index]) else {
            return self.jump(0, cx);
        };
        if let Some(mut replacements) = self.replacements_in_lines([line].into_iter(), cx) {
            replacements.retain(|(from, to, _)| (from.column, to.column) == (start, end));
            self.replace(replacements, None, cx);
        }
    }

    /// Заменяет все вхождения одной правкой.
    pub(super) fn replace_all(&mut self, cx: &mut Cx<Self>) {
        let Some(text_matches) = self
            .find()
            .and_then(|(_, find)| self.text_matches.get(&find.path))
        else {
            return;
        };
        let mut lines: Vec<usize> = text_matches
            .matches
            .iter()
            .map(|&(line, ..)| line)
            .collect();
        lines.dedup();
        if let Some(mut replacements) = self.replacements_in_lines(lines.into_iter(), cx) {
            replacements.reverse();
            let count = replacements.len();
            self.replace(replacements, Some(count), cx);
        }
    }

    fn replace(
        &mut self,
        replacements: Vec<(TextPosition, TextPosition, String)>,
        replaced_count: Option<usize>,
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
        cx.send(SearchMsg::Replaced {
            revision,
            all: replaced_count,
        });
    }

    /// Замена отдана тексту ревизии `revision`. Если он её принял, ищет дальше; отказать он может,
    /// когда о файле задан вопрос.
    pub(super) fn replacement_sent(
        &mut self,
        revision: u64,
        replaced_count: Option<usize>,
        cx: &mut Cx<Self>,
    ) {
        let path = self.find().map(|(_, find)| &find.path);
        let text = path.and_then(|path| cx.read::<Text>(path));
        if text.is_some_and(|text| text.revision() != revision) {
            self.run_search(
                replaced_count.map_or(AfterSearch::Select, AfterSearch::ReportReplaced),
                cx,
            );
        }
    }

    /// Ставит курсоры с выделением на все вхождения, главный - на ближайшее, и закрывает строку.
    pub(super) fn select_found(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = self.find().map(|(_, find)| find.path.clone()) else {
            return;
        };
        let text_matches = self
            .text_matches
            .get(&path)
            .filter(|it| !it.matches.is_empty());
        let Some((text_matches, text)) = text_matches.zip(cx.read::<Text>(&path)) else {
            return;
        };
        let ranges = text_matches.matches.iter().map(|&(line, start, end)| {
            let position_at = |column| TextPosition { line, column };

            CaretRange {
                anchor: position_at(start),
                position: position_at(end),
            }
        });
        let mut ranges: Vec<_> = ranges.collect();
        // Главный курсор в списке последний.
        let main_caret = ranges.remove(next(&text_matches.matches, Self::jump_start(&path, cx), 0));
        ranges.push(main_caret);
        self.close(cx);
        cx.send(TextsMsg::Edit {
            path,
            revision: text.revision(),
            command: Command::SetCarets(ranges),
            reveal: true,
        });
    }

    /// Текст, в котором ищут, сменился: ищет заново, не трогая выделения.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let search = self.find().filter(|(_, find)| find.path == *path);
        let revision = cx.read::<Text>(path).map(TextView::revision);
        if let Some((_, find)) = search
            && revision.is_some_and(|revision| revision != find.searched_revision)
        {
            self.run_search(AfterSearch::KeepSelection, cx);
        }
    }

    /// Если показан уже другой файл, закрывает строку: искали не в нём.
    pub(super) fn shown_files_changed(&mut self, cx: &mut Cx<Self>) {
        let active = cx
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active());
        if self
            .find()
            .is_some_and(|(_, find)| Some(&find.path) != active)
        {
            self.close(cx);
        }
    }
}
