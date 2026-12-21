//! Поиск и замена в тексте активной вкладки.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Command, Cursor};
use pepe_lib::search::find::{next, selected_line, swaps_in_line};
use pepe_ui::{draw::TextDecorations, text::Phrase};

use super::{
    Search,
    line::{Line, Of},
    msg::{Place, SearchMsg, Then},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        view::{AreaRef, Origin, Stack, WorkIndicator},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    layout::view::PROMPT,
    panes::view::ShownFiles,
    status::msg::StatusMsg,
    texts::{
        msg::{Aim, Cause, TextsMsg},
        view::{Caret, Decorations, Text, TextView, peeked},
    },
};

/// Место поиска в тексте.
pub(super) const FIND: RequestSlot = RequestSlot::new("find");

/// Строка поиска в тексте.
pub(super) struct Find {
    /// Где ищут.
    pub(super) path: PathBuf,
    /// Ревизия, о которой спрошено последней.
    asked: u64,
    /// По найденному уже шагали: уход с места, где начали искать, - в истории.
    stepped: bool,
}

/// Вхождения в тексте файла: их подсвечивает текст.
pub(super) struct Found {
    places: Arc<Vec<Place>>,
    revision: u64,
}

impl ComputeView<Decorations> for Found {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        TextDecorations {
            marks: self.places.clone(),
            ..TextDecorations::default()
        }
    }
}

/// Клавиши - у области `area`.
pub(super) fn focused(area: &AreaRef, seen: &ViewReader) -> bool {
    seen.read::<Stack>(&())
        .is_some_and(|stack| stack.focused_area == *area)
}

/// Выделенное в одну строку в тексте `path`.
fn selected(path: &PathBuf, seen: &ViewReader) -> Option<String> {
    let (text, caret) = (seen.read::<Text>(path)?, seen.read::<Caret>(path)?);

    selected_line(caret.selection, &text.snapshot)
}

impl Found {
    /// Номер вхождения, которое выделено, и сколько их.
    pub(super) fn counter(&self, path: &PathBuf, seen: &ViewReader) -> (Option<usize>, usize) {
        let start = seen
            .read::<Caret>(path)
            .and_then(|caret| caret.selection)
            .map(|(start, _)| (start.line, start.column));
        let key = |&(line, column, _): &Place| (line, column);
        let at = start.and_then(|start| self.places.binary_search_by_key(&start, key).ok());

        (at, self.places.len())
    }
}

impl Search {
    /// Искомое, с которым открывают строку: выделенное в тексте перед пользователем. Клавиши у
    /// поля окошка поиска по проекту, а в предпросмотре найденное - его выделение не
    /// пользователя.
    pub(super) fn picked_up(&self, cx: &Cx<Self>) -> Option<String> {
        let seen = cx.views();
        let grepping = self
            .line
            .get(&())
            .is_some_and(|line| matches!(line.of, Of::Grep(_)));
        let path = match peeked(&seen) {
            Some(_) if grepping && focused(&PROMPT, &seen) => return None,
            Some(path) => path,
            None => seen.read::<ShownFiles>(&())?.active()?,
        };

        selected(path, &seen)
    }

    /// Строка поиска в тексте: с выделенным, без него - с прежним искомым открытой; поле замены -
    /// по просьбе или если было открыто. Не у текста её нет.
    pub(super) fn open_find(&mut self, origin: Origin, replace: bool, cx: &mut Cx<Self>) {
        let picked = self.picked_up(cx);
        let path = cx.read::<ShownFiles>(&()).and_then(|shown| shown.active());
        let shown = path.filter(|path| cx.read::<Text>(path).is_some_and(|text| text.supported));
        let open = match self.line.get(&()) {
            Some(Line {
                of: Of::Find(find),
                query,
                with,
                ..
            }) => Some((
                query.text().to_owned(),
                with.as_ref().map(|with| with.text().to_owned()),
                find.stepped,
            )),
            // Окошко поиска по проекту закрыто, даже если искать не в чем.
            Some(Line {
                of: Of::Grep(_), ..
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
        let find = Find {
            path,
            asked: 0,
            stepped,
        };
        let with = with.or(replace.then(String::new));
        self.open(origin, (picked.unwrap_or(text), with), Of::Find(find), cx);
        self.seek(Then::Select, cx);
    }

    pub(super) fn find(&self) -> Option<(&Line, &Find)> {
        let line = self.line.get(&())?;
        match &line.of {
            Of::Find(find) => Some((line, find)),
            _ => None,
        }
    }

    /// Ищет набранное в нынешнем тексте; искать нечего - найденное гаснет.
    pub(super) fn seek(&mut self, then: Then, cx: &mut Cx<Self>) {
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        line.aim();
        let wanted = line.wanted.clone();
        let Of::Find(find) = &mut line.of else {
            return;
        };
        let text = cx.read::<Text>(&find.path);
        find.asked = text.map_or(0, TextView::revision);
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
    pub(super) fn sought(
        &mut self,
        revision: u64,
        then: Then,
        answer: Answer<Vec<Place>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(path) = self.find().map(|(_, find)| find.path.clone()) else {
            return;
        };
        let places = match answer {
            Answer::Fresh(places) | Answer::Cached(places) => Arc::new(places),
            Answer::Failed => Arc::default(),
        };
        self.found.insert(path, Found { places, revision }, cx);
        if then != Then::Stay {
            self.jump(0, cx);
        }
        // Выделение гасит сообщение: сказано после него.
        if let Then::Say(count) = then {
            let said = Phrase::Replaced { count, files: 1 }.to_string();
            cx.send(StatusMsg::Done(said));
        }
    }

    /// Место, от которого шагают: начало выделения или курсор.
    fn from(path: &PathBuf, cx: &Cx<Self>) -> (usize, usize) {
        let caret = cx.read::<Caret>(path);
        let at = caret.map(|it| it.selection.map_or(it.cursor, |(start, _)| start));

        at.map_or((0, 0), |at| (at.line, at.column))
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или прошлое (-1), по
    /// кругу.
    pub(super) fn jump(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some((_, find)) = self.find() else {
            return;
        };
        let (path, first) = (find.path.clone(), !find.stepped);
        let found = self.found.get(&path).filter(|it| !it.places.is_empty());
        let Some(found) = found else {
            return;
        };
        let (line, start, end) = found.places[next(&found.places, Self::from(&path, cx), step)];
        if first
            && let Some(line) = self.line.get_mut(&(), cx)
            && let Of::Find(find) = &mut line.of
        {
            find.stepped = true;
        }
        let at = Aim {
            end: Some(Cursor { line, column: end }),
            center: false,
            ..(line, start).into()
        };
        let cause = Cause::Found { first };
        cx.send(TextsMsg::Go { path, at, cause });
    }

    /// Найденное можно менять: поле замены открыто, найдено в нынешнем тексте.
    fn swaps(
        &self,
        lines: impl Iterator<Item = usize>,
        cx: &Cx<Self>,
    ) -> Option<Vec<(Cursor, Cursor, String)>> {
        let (line, find) = self.find()?;
        let (query, with) = (line.wanted.as_ref()?, line.with.as_ref()?);
        let text = cx.read::<Text>(&find.path)?;
        if self.found.get(&find.path)?.revision != text.revision() {
            return None;
        }
        let swaps =
            lines.flat_map(|line| swaps_in_line(&text.snapshot, (query, with.text()), line));

        Some(swaps.collect())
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
        if let Some(mut swaps) = self.swaps([line].into_iter(), cx) {
            swaps.retain(|(from, to, _)| (from.column, to.column) == (start, end));
            self.replace(swaps, None, cx);
        }
    }

    /// Все вхождения - на замену одной правкой.
    pub(super) fn replace_all(&mut self, cx: &mut Cx<Self>) {
        let Some(found) = self.find().and_then(|(_, find)| self.found.get(&find.path)) else {
            return;
        };
        let mut lines: Vec<usize> = found.places.iter().map(|&(line, ..)| line).collect();
        lines.dedup();
        if let Some(mut swaps) = self.swaps(lines.into_iter(), cx) {
            swaps.reverse();
            let count = swaps.len();
            self.replace(swaps, Some(count), cx);
        }
    }

    fn replace(
        &mut self,
        swaps: Vec<(Cursor, Cursor, String)>,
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
            command: Command::Replace(swaps),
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
            self.seek(all.map_or(Then::Select, Then::Say), cx);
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
        let spots = found.places.iter().map(|&(line, start, end)| {
            let at = |column| Cursor { line, column };

            (at(start), at(end))
        });
        let mut spots: Vec<_> = spots.collect();
        // Главный курсор - последний.
        let main = spots.remove(next(&found.places, Self::from(&path, cx), 0));
        spots.push(main);
        self.close(cx);
        cx.send(TextsMsg::Edit {
            path,
            revision: text.revision(),
            command: Command::Carets(spots),
            reveal: true,
        });
    }

    /// Текст, в котором ищут, сменился: ищется заново, выделение стоит.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let asked = self.find().filter(|(_, find)| find.path == *path);
        let now = cx.read::<Text>(path).map(TextView::revision);
        if let Some((_, find)) = asked
            && now.is_some_and(|now| now != find.asked)
        {
            self.seek(Then::Stay, cx);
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
