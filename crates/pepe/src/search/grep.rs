//! Поиск по проекту: искомое после паузы набора, список найденного по файлам, предпросмотр
//! выбранной строки.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Cursor, Encoding, Flags};
use winit::event::{MouseScrollDelta, TouchPhase};

use pepe_lib::{
    infra::util::{moved, relative},
    search::project_search::{
        Line as Hit,
        rows::{Entry, entries, entry_of},
    },
};

use super::{
    Search,
    line::{Line, Of},
    msg::SearchMsg,
    paint,
};
use crate::{
    exec::{
        ComputeView, Cx, Reply, TrackingReader,
        input::K,
        view::{
            Area, AreaKind, AreaRef, AreaView, Origin, Place, PlaceView, Project, Rect, Window,
        },
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    parse::{
        Parse,
        msg::{FileTint, Question},
    },
    search::view::Prompt,
    system::{self, ProjectMatches},
    texts::{
        msg::{Aim, Cause, How, TextsMsg},
        view::Text,
    },
    widget::list::{List, Rows},
};

const GREP: RequestSlot = RequestSlot::new("grep");

/// Место вопроса о цветах файла.
const TINT: &str = "tint";

/// Пауза после набранной буквы: поиск начинается, когда набор затих.
const PAUSE: Duration = Duration::from_millis(120);

/// Поиск по проекту; закрытое окошко оставляет его следующему.
#[derive(Default)]
pub(super) struct Grep {
    /// Найденные строки, строки одного файла подряд.
    pub(super) lines: Vec<Hit>,
    /// Строки списка: файлы и найденное под ними.
    pub(super) rows: Vec<Entry>,
    pub(super) list: List,
    /// Найдено больше, чем показано.
    pub(super) more: bool,
    /// Ничего не нашлось, а в проекте есть близкое имя.
    pub(super) guess: Option<String>,
    /// Файлы, снятые с замены.
    pub(super) skipped: HashSet<PathBuf>,
    /// Искомое и переключатели, к которым относится список.
    of: Option<(String, Flags)>,
    /// Последнее найденное искомое: с ним окошко открывается снова.
    last: String,
    /// Поиск ждёт паузы или идёт.
    pub(super) busy: bool,
    /// Когда набор затихнет.
    pub(super) due: Option<Instant>,
    /// Диск менялся после поиска.
    pub(super) stale: bool,
    /// Чьи цвета спрошены.
    tinted: Vec<PathBuf>,
    /// Область текста предпросмотра, если клавиши у неё.
    pub(super) inside: Option<AreaRef>,
    pub(super) version: u64,
}

/// Затемнение окна вокруг окошка.
pub(super) struct Veil;

impl ComputeView<Area> for Veil {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Backdrop)
    }
}

impl ComputeView<Place> for Veil {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let window = seen.read::<Window>(&());

        window.map_or(PlaceView::default(), |it| {
            Rect::new(0.0, 0.0, it.width, it.height).into()
        })
    }
}

/// Файл в предпросмотре.
pub(super) struct Peeked;

impl ComputeView<Place> for Peeked {
    /// В своей части окошка; список пуст - места нет, а предпросмотр остаётся.
    fn compute_view(&self, _: &PathBuf, seen: &mut TrackingReader) -> PlaceView {
        seen.read::<crate::panes::view::PaneRects>(&());
        seen.read::<crate::panes::view::ShownFiles>(&());
        let prompt = seen.read::<Prompt>(&());
        let full = prompt.filter(|it| it.rows.is_some_and(|rows| rows.count > 0));
        let look = seen.look();
        let rect = full.map(|it| paint::peek(it.with.is_some(), look, &seen.views()));

        PlaceView {
            on_top: true,
            ..rect.unwrap_or_default().into()
        }
    }
}

impl Grep {
    /// Список пуст; выбор и прокрутка - заново.
    fn clear(&mut self) {
        (self.lines, self.rows, self.more) = (Vec::new(), Vec::new(), false);
        (self.list, self.of, self.inside) = (List::default(), None, None);
        self.version += 1;
    }

    /// Окошко закрыто: список и выбор остаются.
    pub(super) fn rest(mut self) -> Self {
        (self.busy, self.due, self.inside) = (false, None, None);

        self
    }
}

impl Search {
    pub(super) fn grep(&self) -> Option<(&Line, &Grep)> {
        let line = self.line.get(&())?;
        match &line.of {
            Of::Grep(grep) => Some((line, grep)),
            _ => None,
        }
    }

    pub(super) fn grep_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut Grep> {
        self.grep()?;
        match &mut self.line.get_mut(&(), cx)?.of {
            Of::Grep(grep) => Some(grep),
            _ => None,
        }
    }

    /// Окошко поиска по проекту: с выделенным, без него - с прежним искомым и его списком.
    pub(super) fn open_grep(&mut self, origin: Origin, replace: bool, cx: &mut Cx<Self>) {
        if cx.read::<Project>(&()).is_none() {
            return;
        }
        let picked = self.picked_up(cx);
        let grep = match self.line.remove(&(), cx) {
            // Предпросмотр остаётся: то же окошко открыто заново.
            Some(Line {
                of: Of::Grep(grep),
                flags,
                ..
            }) => {
                self.kept.flags = flags;

                *grep
            }
            Some(line) => {
                self.shut(line, cx);

                std::mem::take(&mut self.kept.grep)
            }
            None => std::mem::take(&mut self.kept.grep),
        };
        let text = picked.unwrap_or_else(|| grep.last.clone());
        let grep = Grep {
            inside: None,
            ..grep
        };
        let with = replace.then(String::new);
        self.open(origin, (text, with), Of::Grep(Box::new(grep)), cx);
        self.retype(cx);
    }

    /// Набрано искомое: то же, что у списка, - предпросмотр выбранной строки, другое - поиск
    /// после паузы набора. Список прежнего искомого к другому не относится.
    pub(super) fn retype(&mut self, cx: &mut Cx<Self>) {
        let due = cx.now + PAUSE;
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        line.aim();
        let (of, found) = (
            (line.query.text().to_owned(), line.flags),
            line.wanted.is_some(),
        );
        let Of::Grep(grep) = &mut line.of else {
            return;
        };
        grep.due = None;
        if grep.of.as_ref() == Some(&of) && !grep.busy && !grep.stale {
            return self.peek(cx);
        }
        grep.guess = None;
        grep.skipped.clear();
        grep.clear();
        grep.busy = found;
        match found {
            true => grep.due = Some(due),
            false => grep.last.clear(),
        }
        cx.cancel(GREP);
    }

    /// Набор затих: поиск по файлам на диске, тексты не в UTF-8 - в кодировках своих вкладок.
    pub(super) fn grep_due(&mut self, cx: &mut Cx<Self>) {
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
        let Some(query) = line.wanted.clone() else {
            return;
        };
        let text = line.query.text().to_owned();
        let open = cx.ids::<Text>().filter_map(|path| {
            let encoding = cx.read::<Text>(path)?.snapshot.encoding();

            (encoding != Encoding::UTF8).then(|| (path.clone(), encoding))
        });
        let question = format!("{} {:?} {text}", root.display(), line.flags);
        let grep = system::ProjectQuery {
            root: root.clone(),
            query,
            text,
            encodings: open.collect(),
        };
        let query = Query::cancellable(WorkQueue::Search, move |world, wanted| {
            world.search_project(&grep, &|| wanted.is_needed())
        });
        cx.query(
            query.cached_for(DependsOn::Project, question).in_slot(GREP),
            SearchMsg::Grepped,
        );
    }

    /// Найдено: сохранённое, затем свежее, если оно другое. Выбор в списке того же искомого стоит.
    pub(super) fn grepped(&mut self, answer: Answer<ProjectMatches>, cx: &mut Cx<Self>) {
        let Some((line, _)) = self.grep() else {
            return;
        };
        let nothing = || ProjectMatches {
            query: (line.query.text().to_owned(), line.flags),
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
        (grep.of, grep.stale) = (Some(found.query), false);
        match again {
            true => {
                let last = grep.lines.len().saturating_sub(1);
                grep.list.select_in_place(grep.list.selected().min(last));
            }
            false => grep.list = List::default(),
        }
        grep.version += 1;
        self.tint(cx);
        self.peek(cx);
    }

    /// Цвета найденных строк: последний спрошенный файл разбирается первым.
    fn tint(&mut self, cx: &mut Cx<Self>) {
        self.forget_tints(cx);
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        let mut known = BTreeSet::new();
        let files = grep.lines.iter().map(|line| &line.path);
        let files = files.filter(|path| known.insert(*path)).cloned();
        grep.tinted = files.collect();
        for path in grep.tinted.iter().rev() {
            let (question, slot) = (
                Question {
                    path: path.clone(),
                    from_tabs: false,
                },
                RequestSlot::for_file(TINT, path),
            );
            let path = path.clone();
            cx.ask::<Parse>(question, slot, move |reply| SearchMsg::Tinted {
                path: path.clone(),
                reply,
            });
        }
    }

    /// Цвета прежнего списка не нужны.
    fn forget_tints(&mut self, cx: &mut Cx<Self>) {
        let tinted = self
            .grep_mut(cx)
            .map(|grep| std::mem::take(&mut grep.tinted));
        for path in tinted.unwrap_or_default() {
            cx.cancel(RequestSlot::for_file(TINT, &path));
        }
    }

    pub(super) fn tinted(&mut self, path: &PathBuf, reply: Reply<FileTint>, cx: &mut Cx<Self>) {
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
    fn peek(&mut self, cx: &mut Cx<Self>) {
        let picked = self.grep().and_then(|(_, grep)| {
            let line = grep.lines.get(grep.list.selected())?;
            let end = line.column + line.found.1 - line.found.0;

            Some((line.path.clone(), (line.line, line.column), end))
        });
        let Some((path, (line, column), end)) = picked else {
            return;
        };
        if self.peeked.get(&path).is_none() {
            self.unpeek(cx);
            if let Some(grep) = self.grep_mut(cx) {
                grep.inside = None;
            }
            self.peeked.insert(path.clone(), Peeked, cx);
        }
        let at = Some(Aim {
            end: Some(Cursor { line, column: end }),
            center: false,
            ..(line, column).into()
        });
        let how = How {
            peek: true,
            cause: Cause::Quiet,
            ..How::default()
        };
        cx.send(TextsMsg::Open { path, at, how });
    }

    /// Предпросмотра нет: текст, открытый ради него, закроет его владелец.
    pub(super) fn unpeek(&mut self, cx: &mut Cx<Self>) {
        for path in self.peeked.ids() {
            self.peeked.remove(&path, cx);
        }
    }

    /// Окошко закрыто: поиск и цвета не нужны.
    pub(super) fn rest_grep(&mut self, grep: Grep, cx: &mut Cx<Self>) {
        cx.cancel(GREP);
        for path in &grep.tinted {
            cx.cancel(RequestSlot::for_file(TINT, path));
        }
        self.unpeek(cx);
        self.kept.grep = grep.rest();
    }

    /// Колесо над окошком: список едет.
    pub(super) fn wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (files, page) = (self.file_rows(cx), self.grep_page(cx));
        let (height, now) = (cx.look().line() as f64, cx.now);
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        match &mut line.of {
            Of::Find(_) => {}
            Of::File(it) => it.list.wheel(wheel, height, files, now),
            Of::Grep(it) => {
                let count = it.rows.len();
                it.list
                    .wheel(wheel, height, Rows::Even { count, page }, now);
            }
        }
    }

    fn grep_page(&self, cx: &Cx<Self>) -> usize {
        paint::grep_page(cx.look(), &cx.views())
    }

    /// Действие списка: шаг и страница по найденному; `false` - оно не списка.
    pub(super) fn grep_step(&mut self, act: K, cx: &mut Cx<Self>) -> bool {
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
            grep.list.select_in_place(index);
            let row = entry_of(&grep.rows, index);
            grep.list.show(row, Rows::Even { count, page }, now);
        }
        self.peek(cx);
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
            Some(Entry::File(first, _) | Entry::Hit(first)) => *first,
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
            line.query = crate::widget::field::Field::new(guess);
            line.on_replace = line
                .with
                .as_ref()
                .is_some_and(|with| with.text().is_empty());
            self.retype(cx);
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
        let how = How {
            aside,
            show: true,
            cause: Cause::Chosen,
            ..How::default()
        };
        let at = Some(at.into());
        cx.send(TextsMsg::Open { path, at, how });
        cx.send(SearchMsg::Cancel);
    }

    /// Флажок замены у строки файла `row`.
    pub(super) fn flip_check(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(grep) = self.grep_mut(cx) else {
            return;
        };
        if let Some(Entry::File(first, _)) = grep.rows.get(row) {
            let path = grep.lines[*first].path.clone();
            if !grep.skipped.remove(&path) {
                grep.skipped.insert(path);
            }
            grep.version += 1;
        }
    }

    /// Путь `old` переехал в `new`: найденное под ним - по новому пути.
    pub(super) fn grep_moved(&mut self, (old, new): (&Path, &Path), cx: &mut Cx<Self>) {
        let root = self.root.clone().unwrap_or_default();
        let shift = |grep: &mut Grep| {
            for line in &mut grep.lines {
                if let Some(path) = moved(&line.path, old, new) {
                    line.name = relative(&path, &root).to_string_lossy().into_owned();
                    line.path = path;
                }
            }
            let skipped = std::mem::take(&mut grep.skipped).into_iter();
            grep.skipped = skipped
                .map(|path| moved(&path, old, new).unwrap_or(path))
                .collect();
            grep.version += 1;
        };
        shift(&mut self.kept.grep);
        if let Some(grep) = self.grep_mut(cx) {
            shift(grep);
        }
    }

    /// Диск сменился: найденное могло устареть. Показанный список остаётся, но то же искомое в
    /// другой раз ищется заново.
    pub(super) fn outdate(&mut self, cx: &mut Cx<Self>) {
        cx.invalidate_answers(WorkQueue::Search, crate::exec::work::Invalidation::All);
        self.kept.grep.stale = true;
        if let Some(grep) = self.grep_mut(cx) {
            grep.stale = true;
        }
    }
}
