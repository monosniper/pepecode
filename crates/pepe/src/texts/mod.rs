//! Открытые тексты: правки, курсор, перенос, прокрутка.

mod clip;
mod docs;
mod grid;
mod journal;
pub mod msg;
mod open;
mod paint;
mod pointer;
pub mod view;

use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Cursor, Encoding, Motion};
use pepe_lib::{
    editor::{
        blink::{caret, turn},
        scroll::wheel_of,
    },
    infra::util::moved,
    keymap::{Gesture, edit},
    session::places::Placement,
    viewers::{kind::ViewKind, preview},
};
use pepe_ui::{
    draw::base::SPACE,
    draw::{Display, Look},
    text::{Phrase, Text as Label},
};

use crate::hints::view::Inlaid;
use crate::{
    diag::msg::DiagMsg,
    disk::{msg::DiskEvent, view::Writing},
    exec::{
        Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Reader, Seen, Tracked, View,
        feeds,
        input::{Button, Context, Input, K, Source, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Keys, Place, PlaceId, PlaceView,
            Point, Project, Rect, Sign, Stack, StackView, Standing, Window,
        },
        work::{Answer, Lane, Query, Slot},
    },
    file_ops::msg::FileOpsEvent,
    guard::msg::GuardMsg,
    layout::msg::LayoutMsg,
    panes::{
        msg::{Order, PanesMsg},
        view::{Islands, Shown, text_area},
    },
    preview::view::{Aside, preview_area},
    session::view::Closed,
    status::msg::StatusMsg,
    talk::view::is_script,
    viewers::view::view_area,
};
use clip::Spot;
use msg::{Aim, Cause, Did, How, Loaded, Over, TextsEvent, TextsMsg};
use open::{Again, Follow, Open, Room};
use paint::Pane;
use view::{Caret, Journal, Kept, Pointed, Text, Viewport, decor, peeked};

use crate::widget::zoom::Zoom;

/// Текст `path` не сохранён: правлен после записанного или пишется не он.
fn unsaved(path: &PathBuf, open: &Open, cx: &Cx<Texts>) -> bool {
    open.unsaved(cx.see::<Writing>(path).copied())
}

/// Место чтения открываемого файла.
fn opening_slot(path: &Path) -> Slot {
    Slot::of("open", path)
}

const BLINK_DEADLINE: &str = "мигание курсора";
const SCROLL_DEADLINE: &str = "прокрутка и полоса";

#[derive(Default)]
pub struct Texts {
    open: Tracked<Open>,
    /// Тексты, вместо которых во вкладке вид: им место текста.
    covers: Tracked<Cover>,
    /// Тексты с предпросмотром справа: им его место.
    sides: Tracked<Side>,
    /// Читаемые файлы.
    opening: HashMap<PathBuf, Opening>,
    /// Есть, пока читается хоть один.
    waits: Tracked<Waits>,
    zoom: Zoom,
    /// Перенос закрытых файлов, у которых его переключали.
    wraps: HashMap<PathBuf, bool>,
    /// Вставки, которые ждут чтения буфера обмена, по порядку просьб.
    pasting: VecDeque<Spot>,
    /// С какого времени мигает курсор.
    blinks: Option<Instant>,
    /// Видимые строки текста с клавишами, когда мигание начали: начинает его их смена, а не всякая
    /// перемена вида.
    sight: Option<(PathBuf, Range<usize>)>,
    /// Клавиши у соседа редактора: курсора в тексте нет.
    away: bool,
    pointed: Tracked<Pointing>,
    /// Тексты с докблоками: показаны ли они исходным текстом.
    docs: HashMap<PathBuf, bool>,
    /// Проект, файлы которого открыты.
    root: Option<PathBuf>,
    /// Кодировки файлов из прошлого сеанса: в них они и читаются.
    encodings: HashMap<PathBuf, Encoding>,
}

/// Место текста под указателем.
struct Pointing((PathBuf, (usize, usize)));

/// Слой клавиш, пока файл открывается.
struct Waits;

/// Вид вкладки не текста стоит на месте текста.
struct Cover;

impl View<Place> for Cover {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let place = seen.place(&text_area(path.clone()));

        place.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}

/// Предпросмотр справа от текста: место его даёт текст, пока предпросмотр стоит у него.
struct Side;

impl View<Place> for Side {
    /// Место предпросмотра с его границей, как `Zone::AsideGrip` main: от заголовка окна до
    /// строки статуса, у Markdown - ещё половина зазора над текстом.
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let aside = seen.see::<Aside>(&()).cloned().flatten();
        let place = (seen.see::<Islands>(&()))
            .and_then(|islands| islands.1)
            .filter(|_| aside.is_some_and(|aside| aside.path == *path));
        let (Some((area, gap)), Some((_, editor))) = (place, seen.place(&EDITOR)) else {
            return PlaceView::default();
        };
        let (rect, editor) = (Rect::from(area), editor.rect);
        let half = match gap {
            0 => f64::from(SPACE * seen.look().scale.ui) / 2.0,
            _ => 0.0,
        };
        let width = rect.width + half;

        Rect::new(rect.x - half, editor.y, width, editor.height).into()
    }
}

impl Texts {
    /// Вид вместо текста `path` - у не текста, место предпросмотра - у текста с ним.
    fn cover(&mut self, path: &Path, cx: &mut Cx<Self>) {
        if !ViewKind::of(path).edits_text() {
            self.covers.insert(path.to_owned(), Cover, cx);
        } else if preview::has(path) {
            self.sides.insert(path.to_owned(), Side, cx);
        }
    }

    /// Текст `path` закрыт или переехал: места вида и предпросмотра у него нет.
    fn uncover(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.covers.remove(path, cx);
        self.sides.remove(path, cx);
    }

    /// Клавиши - тексту, а не его предпросмотру; `path` - только у этого текста, иначе у всех.
    fn unside(&mut self, path: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let aside = |(it, open): (&PathBuf, &Open)| {
            (open.aside && path.is_none_or(|path| path == it)).then(|| it.clone())
        };
        let paths: Vec<PathBuf> = self.open.iter().filter_map(aside).collect();
        for path in paths {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.aside = false;
            }
        }
    }

    /// Колесо над текстом `path` или его предпросмотром: прокрутка, с Ctrl - размер кода.
    fn wheel(&mut self, path: &PathBuf, (delta, phase): Wheel, cx: &mut Cx<Self>) {
        if cx.seen().held(Gesture::CodeSize.mods()) {
            let line = cx.look().line() as f64;
            return Self::zoom(self.zoom.wheel(wheel_of(delta, phase, line)), cx);
        }
        let place = Self::place(path, cx);
        let Some((open, place)) = self.open.get_mut(path, cx).zip(place) else {
            return;
        };
        open.wheel((delta, phase), place, &cx.seen(), cx.now);
        self.stop(Some(path), cx);
    }
}

type Wheel = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

/// Куда поставить курсор прочитанного файла и как его показать.
struct Opening {
    at: Option<Aim>,
    how: How,
    /// Спасённый после сбоя текст: встанет вместо прочитанного.
    rescued: Option<String>,
}

feeds! { Texts {
    open: Open[path: PathBuf] => {
        Text(path),
        Viewport(path),
        Caret(path),
        Journal(path),
        Kept(path),
        Area(AreaRef { part: Part::Texts, area: AreaId::Text(path) }),
    }
    covers: Cover[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { part: Part::Viewers, area: AreaId::View(path) }, .. })
            = PlaceId { area: view_area(path.clone()), by: text_area(path) },
    }
    sides: Side[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { part: Part::Preview, area: AreaId::Preview(path) }, .. })
            = PlaceId { area: preview_area(path.clone()), by: text_area(path) },
    }
    waits: Waits[id: ()] => {
        Area(OPENING),
        Place(PlaceId { area: OPENING, by: OPENING }),
    }
    pointed: Pointing[id: ()] => { Pointed(id) }
} }

impl View<Pointed> for Pointing {
    fn view(&self, (): &(), _: &mut Reader) -> (PathBuf, (usize, usize)) {
        self.0.clone()
    }
}

const OPENING: AreaRef = AreaRef {
    part: Part::Texts,
    area: AreaId::Opening,
};

impl View<Area> for Waits {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        let (dismiss, passes) = (false, true);

        AreaView {
            keys: Some(Keys {
                context: Context::Opening,
                text: false,
                passing: false,
            }),
            ..AreaView::plain(AreaKind::Overlay { dismiss, passes })
        }
    }
}

impl View<Place> for Waits {
    /// Над редактором; указателя не берёт.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let editor = seen.place(&EDITOR);

        editor.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}

/// Место текста, в котором рисуется курсор: предпросмотр поверх вкладок, если клавиши в нём, без
/// предпросмотра - вкладка активной панели; под затемнением его нет.
#[derive(PartialEq)]
struct Typed<'a> {
    path: &'a PathBuf,
    over: bool,
}

fn typed<'a>(seen: &Seen<'a>) -> Option<Typed<'a>> {
    if let Some(path) = peeked(seen) {
        let typed = seen.see::<Stack>(&())?.focus == text_area(path.clone());

        return typed.then_some(Typed { path, over: true });
    }
    // Затемнение окошка поиска по проекту; экран настроек текст под собой не прячет.
    let veils = |area: &AreaRef| {
        let view = seen.see::<Area>(area);

        area.area == AreaId::Veil && view.is_some_and(|view| view.kind == AreaKind::Veil)
    };
    if seen.see::<Stack>(&())?.order.iter().any(veils) {
        return None;
    }
    let path = seen.see::<Shown>(&())?.active()?;

    Some(Typed { path, over: false })
}

/// Рисуется ли курсор в тексте `typed`: клавиши у него или у строки ввода, взявшей их у редактора.
fn written(typed: &Typed, seen: &Seen) -> bool {
    let stack = seen.see::<Stack>(&());

    typed.over || stack.is_none_or(|stack| *stack.ground() == EDITOR)
}

/// Команда текста по действию и как за ней идёт область; `page` - рядов на странице.
fn command(act: K, page: f64) -> Option<(Command, Follow)> {
    let turn = |lines: f64, select| {
        let motion = Motion::Lines(lines as isize);

        Some((Command::Move { motion, select }, Follow::Page(lines)))
    };
    match act {
        K::CommonCancel => Some((Command::SingleCaret, Follow::Reveal)),
        K::CaretPageUp => turn(-page, false),
        K::CaretPageDown => turn(page, false),
        K::CaretPageUpSelect => turn(-page, true),
        K::CaretPageDownSelect => turn(page, true),
        K::EditSelectAll => Some((Command::SelectAll, Follow::Stay)),
        _ => Some((edit(act, false)?, Follow::Reveal)),
    }
}

impl Texts {
    /// Виден ли в `now` мигающий курсор текста `open` и когда фаза сменится; в окне без фокуса не
    /// мигает - `None`. Мигание начинает всё, что сменило курсор, видимое или показанный текст.
    fn blink(&self, open: &Open, now: Instant, seen: &Seen) -> Option<(bool, Instant)> {
        let focused = seen.see::<Window>(&())?.focused;
        let start = self.blinks.max(open.rests()).filter(|_| focused)?;
        let elapsed = now.saturating_duration_since(start);

        Some((caret(focused, elapsed), start + turn(elapsed)))
    }

    /// Строки текста `path`, видимые целиком с его верха, как их считает main.
    fn sight(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<Range<usize>> {
        let editor = self.open.get(path)?.editor();
        let height = Self::place(path, cx)?.height as usize;
        let line = cx.look().line().max(1);
        let end = editor.rows().saturating_sub(1);
        let first = (editor.top().max(0.0) as usize).min(end);
        let last = (first + (height / line).max(1) - 1).min(end);

        Some(editor.line_at(first)..editor.line_at(last) + 1)
    }

    /// Видимое место текста, кто бы его ни дал; есть и до того, как текст открыт.
    fn place(path: &Path, cx: &Cx<Self>) -> Option<Rect> {
        let (_, place) = cx.seen().place(&text_area(path.to_owned()))?;

        Some(place.rect).filter(|rect| !rect.is_empty())
    }

    /// Сколько текста `path` видно; места нет - `None`.
    fn room(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<Room> {
        Some(
            self.open
                .get(path)?
                .room(Self::place(path, cx)?, &cx.seen()),
        )
    }

    /// Текст по своему месту; места нет - стоит.
    fn lay(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let room = self.room(path, cx);
        if let Some(open) = self.open.get_mut(path, cx) {
            match room {
                Some(room) => open.lay(room, cx.now),
                None => open.hide(cx.now),
            }
        }
    }

    /// Текст не правится: он под вопросом о диске, вместо него во вкладке вид или это
    /// стенограмма чата.
    fn held(path: &Path, cx: &Cx<Self>) -> bool {
        (cx.see::<Standing>(&(Part::Disk, path.to_owned()))).is_some()
            || !ViewKind::of(path).edits_text()
            || is_script(path)
    }

    /// Текст дописан в конец: показанный, у которого был виден конец, идёт за ним.
    fn append(&mut self, path: &PathBuf, text: String, cx: &mut Cx<Self>) {
        let shown = cx.see::<Shown>(&()).and_then(|it| it.active()) == Some(path);
        let room = self.room(path, cx).filter(|_| shown);
        if let Some(open) = self.open.get_mut(path, cx) {
            open.append(text, room, cx.now);
        }
    }

    /// Команда тексту, доезд прерван. Текст под вопросом о диске не правится.
    fn run(&mut self, path: &PathBuf, command: Command, follow: Follow, cx: &mut Cx<Self>) {
        self.run_as(path, command, (follow, false), cx);
    }

    /// Команда тексту; `aimed` - она ставит курсор на место перехода.
    fn run_as(
        &mut self,
        path: &PathBuf,
        command: Command,
        (follow, aimed): (Follow, bool),
        cx: &mut Cx<Self>,
    ) {
        if command.changes_text() && Self::held(path, cx) {
            return cx.refuse(Label::EditNotEditable);
        }
        let (place, did) = (Self::place(path, cx), Did::from(&command));
        if let Some(open) = self.open.get_mut(path, cx) {
            let before = open.editor().buffer().revision();
            open.stop(cx.now);
            open.apply(command);
            // Ширина колонки номеров - от числа строк.
            let room = place.map(|place| open.room(place, &cx.seen()));
            if let Some(room) = room.filter(|room| room.wrap != open.editor().wrap_width()) {
                open.apply(Command::Wrap(room.wrap));
            }
            open.follow(follow, room, cx.now);
            open.temporary &= open.editor().buffer().revision() == before;
            // Предпросмотр ставит место сам: команды пользователя не было.
            if !matches!(follow, Follow::Third) {
                let path = path.clone();
                cx.emit(TextsEvent::Ran { path, did, aimed });
            }
        }
    }

    /// Подсказки в коде, опубликованные о нынешнем тексте; нет их - без подсказок.
    fn inlays(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(revision) = self
            .open
            .get(path)
            .map(|it| it.editor().buffer().revision())
        else {
            return;
        };
        let list = match cx.see::<Inlaid>(path) {
            Some(inlaid) if inlaid.revision != revision => return,
            Some(inlaid) => inlaid.list.to_vec(),
            None => Vec::new(),
        };
        if let Some(open) = self.open.get_mut(path, cx) {
            open.apply(Command::Inlays(list));
        }
    }

    /// Команда от клавиши: курсор ушёл из-под указателя, протяжка выделения прервана.
    fn typed(&mut self, path: &PathBuf, command: Command, follow: Follow, cx: &mut Cx<Self>) {
        if cx.seen().grabbed(&text_area(path.clone())) == Some(Source::Text) {
            cx.let_go();
        }
        self.run(path, command, follow, cx);
    }

    /// Строка `line` выделена целиком, область стоит.
    fn select_line(&mut self, path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(open) = self.open.get(path) else {
            return;
        };
        let end = open.editor().buffer().line_len(line);
        for (column, select) in [(0, false), (end, true)] {
            let cursor = Cursor { line, column };
            self.run(path, Command::Place { cursor, select }, Follow::Stay, cx);
        }
    }

    /// Перенос строк текста с клавишами - противоположный нынешнему.
    fn wrap(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = typed(&cx.seen()).map(|typed| typed.path.clone()) else {
            return;
        };
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.wraps = Some(!open.wrapped(&cx.seen()));
            self.lay(&path, cx);
        }
    }

    /// Слой открытия стоит, пока что-то читается.
    fn wait(&mut self, cx: &mut Cx<Self>) {
        match (self.opening.is_empty(), self.waits.get(&()).is_some()) {
            (false, false) => _ = self.waits.insert((), Waits, cx),
            (true, true) => _ = self.waits.remove(&(), cx),
            _ => {}
        }
    }

    /// Показанное место: файл с клавишами и курсор в нём.
    fn here(&self, cx: &Cx<Self>) -> Option<(PathBuf, Cursor)> {
        let path = cx.see::<Shown>(&())?.active()?;

        Some((path.clone(), self.open.get(path)?.editor().cursor()))
    }

    /// Переход к файлу `path`, а с `aim` - к месту в нём; предпросмотр (`peek`) ставит его в
    /// треть области.
    fn jump(
        &mut self,
        path: &PathBuf,
        (aim, peek): (Option<Aim>, bool),
        cause: Cause,
        cx: &mut Cx<Self>,
    ) {
        let from = self.here(cx);
        let to = aim.and_then(|aim| {
            let center = aim.center;
            let follow = match peek {
                true => Follow::Third,
                false => Follow::Land { center },
            };

            self.aim(path, aim, follow, cx)
        });
        cx.emit(TextsEvent::Jumped {
            path: path.clone(),
            from,
            to,
            cause,
        });
    }

    /// Курсор - на место `aim`; место в самом тексте - итогом.
    fn aim(
        &mut self,
        path: &PathBuf,
        aim: Aim,
        follow: Follow,
        cx: &mut Cx<Self>,
    ) -> Option<Cursor> {
        let buffer = self.open.get(path)?.editor().buffer();
        let within = |at: Cursor| match aim.utf16 {
            true => pepe_lib::lsp::cursor(buffer, at.line, at.column),
            false => at,
        };
        let (cursor, end) = (within(aim.at), aim.end.map(within));
        let place = |cursor, select| Command::Place { cursor, select };
        match end {
            Some(end) => {
                let start = match follow {
                    Follow::Third => follow,
                    _ => Follow::Stay,
                };
                self.run_as(path, place(cursor, false), (start, true), cx);
                self.run_as(path, place(end, true), (follow, true), cx);
            }
            None => self.run_as(path, place(cursor, false), (follow, true), cx),
        }

        Some(cursor)
    }

    /// Запись нынешнего текста, если он правлен; файл уже пишется - ещё раз после неё.
    fn save(&mut self, path: &PathBuf, (over, asked): (bool, bool), cx: &mut Cx<Self>) {
        let during = cx.seen().version::<Writing>(path);
        let Some(open) = self.open.get_mut(path, cx) else {
            return;
        };
        if asked {
            cx.emit(TextsEvent::Saving);
        }
        open.again = during.map(|during| Again {
            over: over || open.again.is_some_and(|again| again.over),
            during,
        });
        if during.is_none() && open.editor().is_dirty() {
            open.write(over, cx);
        }
    }

    /// Запись файла кончилась, а просили ещё раз, - пишется; просьба снята, когда видно, что
    /// следующая запись началась или писать нечего.
    fn save_again(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(again) = self.open.get(path).and_then(|open| open.again) else {
            return;
        };
        let writing = cx.seen().version::<Writing>(path);
        if writing == Some(again.during) {
            return;
        }
        if let Some(open) = self.open.get_mut(path, cx) {
            match writing {
                None if open.editor().is_dirty() => open.write(again.over, cx),
                _ => open.again = None,
            }
        }
    }

    /// Открывает файл: второго чтения читаемого нет. Предпросмотр открытого ставит его на место и
    /// вкладок не меняет, читаемого не ради него - не трогает.
    fn read(&mut self, path: PathBuf, at: Option<Aim>, how: How, cx: &mut Cx<Self>) {
        if how.peek && self.open.get(&path).is_some() {
            return self.jump(&path, (at, true), Cause::Quiet, cx);
        }
        if how.peek && self.opening.get(&path).is_some_and(|it| !it.how.peek) {
            return;
        }
        let rescued = None;
        if self.open.get(&path).is_some() {
            return self.show(path, Opening { at, how, rescued }, cx);
        }
        // Клавиши - редактору сразу, а не когда файл прочтут, как в main.
        if how.show && !how.stay && !how.peek {
            cx.focus(EDITOR);
        }
        if let Some(opening) = self.opening.get_mut(&path) {
            (opening.at, opening.how) = (at, how);
            return;
        }
        self.opening
            .insert(path.clone(), Opening { at, how, rescued });
        self.wait(cx);
        let (file, wanted, template) = (
            path.clone(),
            self.encodings.get(&path).copied(),
            how.template,
        );
        let read = Query::new(Lane::Reads, move |world| {
            let created = template.map_or(Ok(()), |template| world.create(&file, template));
            let read = created.and_then(|()| world.read(&file, wanted));

            read.map_err(|error| format!("{}: {error}", file.display()))
        });
        let read = read.at(opening_slot(&path)).sign(Sign::Opening);
        cx.query(read, move |answer| {
            let path = path.clone();

            TextsMsg::Loaded { path, answer }
        });
    }

    /// Файл прочитан; не ждали - итог отброшен.
    fn loaded(&mut self, path: PathBuf, answer: Answer<Loaded>, cx: &mut Cx<Self>) {
        let Some(opening) = self.opening.remove(&path) else {
            return;
        };
        self.wait(cx);
        let (buffer, stamp) = match answer {
            Answer::Fresh(Ok(read)) => read,
            Answer::Fresh(Err(error)) => return cx.to(StatusMsg::Fail(error)),
            Answer::Cached(_) | Answer::Failed => {
                let failed = Phrase::ReadFailed(&path.display()).to_string();

                return cx.to(StatusMsg::Fail(failed));
            }
        };
        let mut open = Open::new(buffer, Some(stamp), opening.how.peek);
        open.wraps = self.wraps.remove(&path);
        if let Some(text) = &opening.rescued {
            open.replace(text);
        }
        // Место прошлого закрытия; цель перехода важнее его курсора.
        if let Some(placement) = cx.see::<Closed>(&path) {
            open.put(placement);
        }
        self.open.insert(path.clone(), open, cx);
        self.cover(&path, cx);
        self.lay(&path, cx);
        self.show(path, opening, cx);
    }

    /// Вкладки прошлого сеанса: окно пустое - раскладка панелей, показанное и доля сеанса, иначе
    /// только порядок; кодировки и перенос - свои. Файлы открываются без истории переходов,
    /// показанный - первым: его чтение не ждёт остальных.
    fn resume(&mut self, resume: msg::Resume, cx: &mut Cx<Self>) {
        let msg::Resume {
            tabs,
            sides,
            shown,
            other,
            share,
            encodings,
            wraps,
        } = resume;
        let all: Vec<PathBuf> = tabs.iter().chain(&sides).cloned().collect();
        let empty = self.open.iter().next().is_none() && self.opening.is_empty();
        let order = match empty {
            true => Order {
                rows: [tabs, sides],
                shown,
                other,
            },
            false => Order {
                rows: [all.clone(), Vec::new()],
                ..Order::default()
            },
        };
        if !all.is_empty() {
            if let Some(share) = share.filter(|_| empty) {
                cx.to(LayoutMsg::Share(share));
            }
            cx.to(PanesMsg::Resume(order.clone()));
        }
        self.encodings = encodings;
        self.wraps.extend(wraps);
        let how = How {
            cause: Cause::Quiet,
            ..How::default()
        };
        let first = [&order.shown, &order.other].into_iter().flatten();
        let first: Vec<PathBuf> = first.filter(|path| all.contains(path)).cloned().collect();
        let rest = all.into_iter().filter(|path| !first.contains(path));
        for path in first.clone().into_iter().chain(rest) {
            self.read(path, None, how, cx);
        }
    }

    /// Спасённый после сбоя текст файла `path`: открытому - вместо его текста, остальной
    /// открывается с ним, без истории переходов.
    fn rescued(&mut self, path: PathBuf, text: String, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.stop(cx.now);
            open.replace(&text);
            return self.lay(&path, cx);
        }
        let how = How {
            show: true,
            cause: Cause::Quiet,
            ..How::default()
        };
        self.read(path.clone(), None, how, cx);
        if let Some(opening) = self.opening.get_mut(&path) {
            opening.rescued = Some(text);
        }
    }

    /// Открытый файл - на место в нём и во вкладку.
    fn show(&mut self, path: PathBuf, Opening { at, how, .. }: Opening, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.temporary &= how.peek;
        }
        let How {
            aside,
            show,
            stay,
            cause,
            peek,
            ..
        } = how;
        // Предпросмотр клавиш не уводит.
        let cause = if peek { Cause::Quiet } else { cause };
        self.jump(&path, (at, peek), cause, cx);
        let settled = self.opening.is_empty();
        cx.to(PanesMsg::Put {
            path,
            aside,
            show,
            stay,
            settled,
        });
    }

    /// Предпросмотра у файла нет: открытое только ради него закрыто, чтение отменено.
    fn unpeek(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let opening = self.opening.get(path).is_some_and(|it| it.how.peek);
        if !opening && !self.open.get(path).is_some_and(|open| open.temporary) {
            return;
        }
        let area = text_area(path.clone());
        let peeked =
            |id: &&PlaceId| id.area == area && cx.see::<Place>(id).is_some_and(|place| place.over);
        if cx.ids::<Place>().find(peeked).is_none() {
            self.drop_all(std::slice::from_ref(path), cx);
        }
    }

    /// Файл или папка `old` переехали в `new`. Текст с правками, который уже открыт под новым
    /// путём, не замещается: оба остаются, и о перемене на диске каждого спросит `Disk`.
    fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let moves = |(path, _): (&PathBuf, _)| Some((path.clone(), moved(path, old, new)?));
        let kept = |to: &PathBuf| self.open.get(to).is_some_and(|it| unsaved(to, it, cx));
        let moves = self.open.iter().filter_map(moves);
        let moves = moves.filter(|(_, to)| !kept(to));
        for (from, to) in moves.collect::<Vec<_>>() {
            self.uncover(&from, cx);
            self.cover(&to, cx);
            if let Some(open) = self.open.rename(&from, to.clone(), cx) {
                open.apply(Command::Retarget(to));
            }
        }
    }

    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let dirty = |path: &PathBuf| self.open.get(path).is_some_and(|it| unsaved(path, it, cx));
        let (dirty, clean): (Vec<_>, Vec<_>) = paths.into_iter().partition(dirty);
        self.drop_all(&clean, cx);
        if !dirty.is_empty() {
            cx.to(GuardMsg::Close(dirty));
        }
    }

    fn drop_all(&mut self, paths: &[PathBuf], cx: &mut Cx<Self>) {
        for path in paths {
            if self.opening.remove(path).is_some() {
                cx.cancel(opening_slot(path));
            }
            self.uncover(path, cx);
            let Some(open) = self.open.remove(path, cx) else {
                continue;
            };
            if let Some(wraps) = open.wraps {
                self.wraps.insert(path.clone(), wraps);
            }
            let (path, placement) = (path.clone(), Placement::of(open.editor()));
            let root = self.root.clone().unwrap_or_default();
            cx.emit(TextsEvent::Closed {
                path,
                placement,
                root,
            });
        }
        self.wait(cx);
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё.
    fn hover_bar(&mut self, path: &PathBuf, hovered: bool, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(path, cx) {
            open.hover_bar(hovered, cx.now);
        }
    }

    /// Доезды прерваны; у `but` - нет.
    fn stop(&mut self, but: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let now = cx.now;
        let others = self
            .open
            .iter()
            .filter(|(path, open)| Some(*path) != but && open.moving(now));
        for path in others.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.stop(now);
            }
        }
    }
}

impl Component for Texts {
    const PART: Part = Part::Texts;
    const WATCHES: &'static [Family] = &[
        Family::Project,
        Family::Place,
        Family::Style,
        Family::Wraps,
        Family::Writing,
        Family::Caret,
        Family::Viewport,
        Family::Shown,
        Family::Window,
        Family::Stack,
        Family::Inlaid,
    ];
    type Msg = TextsMsg;
    type Event = TextsEvent;

    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open { path, at, how } => self.read(path, at, how, cx),
            TextsMsg::Loaded { path, answer } => self.loaded(path, answer, cx),
            TextsMsg::Close { paths } => self.close(paths, cx),
            TextsMsg::Drop { paths } => self.drop_all(&paths, cx),
            TextsMsg::Reload {
                path,
                revision,
                buffer,
                stamp,
            } => {
                let same = |open: &Open| open.editor().buffer().revision() == revision;
                if self.open.get(&path).is_some_and(same)
                    && let Some(open) = self.open.get_mut(&path, cx)
                {
                    open.reload(buffer, stamp, cx.now);
                    // Перечитанный текст мигание начинает заново, как у main.
                    self.blinks = Some(cx.now);
                }
            }
            TextsMsg::Save { paths, over } => {
                paths
                    .iter()
                    .for_each(|path| self.save(path, (over, true), cx));
            }
            TextsMsg::SaveAnswered(paths) => {
                paths
                    .iter()
                    .for_each(|path| self.save(path, (false, false), cx));
            }
            TextsMsg::Saved {
                path,
                revision,
                state,
                stamp,
            } => {
                let own = |open: &Open| open.owns(revision);
                if self.open.get(&path).is_some_and(own)
                    && let Some(open) = self.open.get_mut(&path, cx)
                {
                    open.synced(Command::Saved(state), stamp, cx.now);
                }
            }
            TextsMsg::Go { path, at, cause } => {
                self.jump(&path, (Some(at), false), cause, cx);
            }
            TextsMsg::Edit {
                path,
                revision,
                command,
                reveal,
            } => {
                let now = |open: &Open| open.editor().buffer().revision() == revision;
                let follow = match reveal {
                    true => Follow::Reveal,
                    false => Follow::Stay,
                };
                if self.open.get(&path).is_some_and(now) {
                    self.run(&path, command, follow, cx);
                }
            }
            TextsMsg::Fold { path, head, last } => {
                self.run(&path, Command::Fold(head, last), Follow::Stay, cx);
            }
            TextsMsg::Encode { path, encoding } => {
                self.run(&path, Command::Recode(encoding), Follow::Stay, cx);
            }
            TextsMsg::Wrap => self.wrap(cx),
            TextsMsg::Pasted(pasted) => self.pasted(pasted, cx),
            TextsMsg::Blocks {
                path,
                revision,
                blocks,
                shape,
            } => self.blocks((path, revision), blocks, shape, cx),
            TextsMsg::Rescued { path, text } => self.rescued(path, text, cx),
            TextsMsg::Resume(resume) => self.resume(resume, cx),
            TextsMsg::Append { path, text } => self.append(&path, text, cx),
            TextsMsg::Menu { path, at } => self.menu(&path, at, Source::Around, cx),
            TextsMsg::Scroll { path, wheel } => self.wheel(&path, wheel, cx),
            TextsMsg::Keys(path) => self.unside(Some(&path), cx),
        }
    }

    /// Отказ записи снимает просьбу записать ещё раз; переехавший файл - тот же текст.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Disk(DiskEvent::Written {
                path,
                failure: Some(_),
            }) => {
                if let Some(open) = self.open.get_mut(path, cx) {
                    open.again = None;
                }
            }
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.moved(old, new, cx),
            _ => {}
        }
    }

    /// Место текста другое: перенос по его ширине, курсор на экране; предпросмотра нет - нет и
    /// открытого ради него. Запись кончилась - просили ли ещё раз. Проект другой: файлы прежнего
    /// не открываются.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Caret(path) | KeyRef::Viewport(path) => {
                if !typed(&cx.seen()).is_some_and(|typed| typed.path == path) {
                    return;
                }
                let sight = self.sight(path, cx).map(|lines| (path.clone(), lines));
                let moved = std::mem::replace(&mut self.sight, sight) != self.sight;
                if moved || matches!(key, KeyRef::Caret(_)) {
                    self.blinks = Some(cx.now);
                }
            }
            KeyRef::Shown(()) | KeyRef::Window(()) => self.blinks = Some(cx.now),
            KeyRef::Stack(()) => {
                let stack = cx.see::<Stack>(&());
                // Экран настроек наверху - клавиши не у текста, хоть и вернутся к нему.
                let veiled = |stack: &StackView| {
                    let top = cx.see::<Area>(&stack.top);

                    top.is_some_and(|view| view.kind == AreaKind::Veil)
                };
                let away = stack.is_some_and(|stack| *stack.ground() != EDITOR || veiled(stack));
                if std::mem::replace(&mut self.away, away) && !away {
                    self.blinks = Some(cx.now);
                }
            }
            KeyRef::Place(PlaceId {
                area:
                    AreaRef {
                        part: Part::Texts,
                        area: AreaId::Text(path),
                    },
                ..
            }) => {
                self.lay(path, cx);
                self.unpeek(path, cx);
            }
            KeyRef::Style(()) | KeyRef::Wraps(()) => {
                let paths: Vec<PathBuf> = self.open.iter().map(|(path, _)| path.clone()).collect();
                for path in &paths {
                    self.lay(path, cx);
                }
            }
            KeyRef::Writing(path) => self.save_again(path, cx),
            KeyRef::Inlaid(path) => self.inlays(path, cx),
            KeyRef::Project(()) => {
                let root = cx.see::<Project>(&());
                let foreign =
                    |path: &PathBuf, _: &mut _| root.is_none_or(|root| !path.starts_with(root));
                for (path, _) in self.opening.extract_if(foreign) {
                    cx.cancel(opening_slot(&path));
                }
                self.wait(cx);
                // Проект сменился: тексты прежнего закрыты, о правках уже спросил `Guard`.
                let root = root.cloned().unwrap_or_default();
                if self.root.as_ref().is_some_and(|was| *was != root) {
                    let paths: Vec<PathBuf> =
                        self.open.iter().map(|(path, _)| path.clone()).collect();
                    self.drop_all(&paths, cx);
                }
                self.root = Some(root);
            }
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let AreaId::Text(path) = area else {
            return;
        };
        match input {
            Input::Text(text) => self.typed(path, Command::Type(text), Follow::Reveal, cx),
            Input::Act(K::FileSave, _) => self.save(path, (false, true), cx),
            Input::Act(K::CodeFixes, _) => cx.to(DiagMsg::Fixes { path: path.clone() }),
            Input::Act(act @ (K::EditCopy | K::EditCut), _) => {
                self.copy(path, act == K::EditCut, cx);
            }
            Input::Act(K::EditPaste, _) => self.paste(path, cx),
            Input::Act(act, _) => {
                let page = self.room(path, cx).map_or(1.0, |room| room.page);
                if let Some((command, follow)) = command(act, page) {
                    self.typed(path, command, follow, cx);
                }
            }
            Input::Activate(child) if child == preview_area(path.clone()) => {
                if let Some(open) = self.open.get_mut(path, cx) {
                    open.aside = true;
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                source,
                clicks,
            } => {
                self.unside(None, cx);
                self.press(path, at, (source, clicks), cx);
            }
            Input::Pointer {
                at,
                button: Button::Right,
                source,
                ..
            } => self.menu(path, at, source, cx),
            Input::Drag { at, source, pull } => self.drag(path, at, (source, pull), cx),
            Input::Drop {
                source: Source::Scrollbar,
                ..
            } => self.thumb(path, None, cx),
            Input::Moved { at } => {
                let hot = cx.seen().hot(&text_area(path.clone()));
                let open = self.open.get(path).filter(|_| hot == Some(Source::Text));
                let place = Self::place(path, cx);
                let (sign, letter) = match open.zip(place) {
                    Some((open, place)) => {
                        let seen = cx.seen();
                        let sign = open.sign(at, place, cx.now, &seen);
                        (Some(sign), Some(open.letter(at, place, cx.now, &seen)))
                    }
                    None => (None, None),
                };
                let mark = match hot {
                    Some(Source::Mark(line)) => Some(line),
                    _ => None,
                };
                match sign {
                    Some(sign) => {
                        let at = (path.clone(), (sign.line, sign.column));
                        self.pointed.insert((), Pointing(at), cx);
                    }
                    None => _ = self.pointed.remove(&(), cx),
                }
                let path = path.clone();
                cx.emit(TextsEvent::Over(Some(Over {
                    path,
                    at,
                    spot: letter,
                    mark,
                })));
            }
            // Отметка у полосы - часть полосы.
            Input::Enter(Source::Scrollbar | Source::Mark(_)) => self.hover_bar(path, true, cx),
            Input::Leave(source) => {
                if matches!(source, Source::Scrollbar | Source::Mark(_)) {
                    self.hover_bar(path, false, cx);
                }
                self.pointed.remove(&(), cx);
                cx.emit(TextsEvent::Over(None));
            }
            Input::Wheel { delta, phase, .. } => self.wheel(path, (delta, phase), cx),
            Input::Pinch { delta, phase, .. } => Self::zoom(self.zoom.pinch(delta, phase), cx),
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        match area {
            AreaId::Text(path) => Some(self.point_at(path, at, now, seen)),
            _ => None,
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        _: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let AreaId::Text(path) = area else {
            return;
        };
        if let Some(open) = self
            .open
            .get(path)
            .filter(|_| ViewKind::of(path).edits_text())
        {
            let over = |place: &PlaceView| place.over && place.at(now) == rect;
            let here = Typed {
                path,
                over: (seen.place(&text_area(path.clone()))).is_some_and(|(_, place)| over(place)),
            };
            let typed = typed(seen).is_some_and(|typed| typed == here);
            let area = text_area(path.clone());
            let pane = Pane {
                sheet: open.sheet(rect, now, seen),
                rows: open.laid(path, rect, now, seen),
                decor: &decor(path, seen),
                caret: typed
                    && written(&here, seen)
                    && self.blink(open, now, seen).is_none_or(|blink| blink.0),
                bar: (typed && !here.over).then(|| open.bar(now)),
                hot: seen.hot(&area).filter(|_| typed),
            };
            pane.paint(rect.area(), out);
        }
    }

    /// Доезды, угасание полос, мигание курсора; едущий раньше ждущего.
    fn next_deadline(&self, now: Instant, seen: &Seen) -> Option<Due> {
        let dues = self.open.iter().filter_map(|(_, open)| open.due(now));
        let scroll = dues.map(|(at, moves)| match moves {
            true => (Frames::Until, at, SCROLL_DEADLINE),
            false => (Frames::Once, at, SCROLL_DEADLINE),
        });
        let typed = typed(seen).filter(|typed| written(typed, seen));
        let typed = typed.and_then(|typed| self.open.get(typed.path));
        let blink = typed.and_then(|open| self.blink(open, now, seen));
        let blink = blink.map(|(_, at)| (Frames::Once, at, BLINK_DEADLINE));
        let (frames, at, why) =
            (scroll.chain(blink)).min_by_key(|&(frames, at, _)| (frames != Frames::Until, at))?;

        Some(Due { at, frames, why })
    }

    /// Тексты и их перенос остаются, доезды прерваны.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Texts {
            open: std::mem::take(&mut self.open),
            covers: std::mem::take(&mut self.covers),
            sides: std::mem::take(&mut self.sides),
            wraps: std::mem::take(&mut self.wraps),
            root: self.root.take(),
            encodings: std::mem::take(&mut self.encodings),
            ..Texts::default()
        };
        self.stop(None, cx);
    }
}
