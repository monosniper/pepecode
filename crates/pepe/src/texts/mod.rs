//! Открытые тексты: правки, курсор, перенос, прокрутка.

mod acts;
mod clip;
mod docs;
mod edit;
mod files;
mod grid;
mod journal;
pub mod msg;
mod open;
mod paint;
mod places;
mod pointer;
pub mod view;

use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Encoding};
use pepe_lib::{
    editor::blink::{caret, turn},
    viewers::kind::ViewKind,
};
use pepe_ui::draw::{Display, Look};

use crate::{
    diag::msg::DiagMsg,
    disk::{msg::DiskEvent, view::PendingWrite},
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, Input, InputSource, K},
        view::{
            Area, AreaId, AreaKind, AreaRef, EDITOR, FileQuestion, Place, PlaceId, PlaceView,
            Point, Project, Rect, Stack, StackView, Window,
        },
        views_from_state,
        work::RequestSlot,
    },
    file_ops::msg::FileOpsEvent,
    panes::view::text_area,
    preview::view::preview_area,
    talk::view::is_script,
    viewers::view::view_area,
};
use clip::Spot;
use edit::{Typed, command, typed, written};
use msg::{Aim, How, Over, TextsEvent, TextsMsg};
use open::{Follow, Open, Room};
use paint::Pane;
use places::{Cover, OPENING, Pointing, Side, Waits};
use view::{Caret, HoveredChar, Journal, Text, TextPlacement, Viewport, decor};

use crate::widget::zoom::Zoom;

/// Текст `path` не сохранён: правлен после записанного или пишется не он.
fn unsaved(path: &PathBuf, open: &Open, cx: &Cx<Texts>) -> bool {
    open.unsaved(cx.read::<PendingWrite>(path).copied())
}

/// Место чтения открываемого файла.
fn opening_slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("open", path)
}

const BLINK_DEADLINE: &str = "мигание курсора";
const SCROLL_DEADLINE: &str = "прокрутка и полоса";

#[derive(Default)]
pub struct Texts {
    open: TrackedMap<Open>,
    /// Тексты, вместо которых во вкладке вид: им место текста.
    covers: TrackedMap<Cover>,
    /// Тексты с предпросмотром справа: им его место.
    sides: TrackedMap<Side>,
    /// Читаемые файлы.
    opening: HashMap<PathBuf, Opening>,
    /// Есть, пока читается хоть один.
    waits: TrackedMap<Waits>,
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
    pointed: TrackedMap<Pointing>,
    /// Тексты с докблоками: показаны ли они исходным текстом.
    docs: HashMap<PathBuf, bool>,
    /// Проект, файлы которого открыты.
    root: Option<PathBuf>,
    /// Кодировки файлов из прошлого сеанса: в них они и читаются.
    encodings: HashMap<PathBuf, Encoding>,
}

/// Куда поставить курсор прочитанного файла и как его показать.
struct Opening {
    at: Option<Aim>,
    how: How,
    /// Спасённый после сбоя текст: встанет вместо прочитанного.
    rescued: Option<String>,
}

views_from_state! { Texts {
    open: Open[path: PathBuf] => {
        Text(path),
        Viewport(path),
        Caret(path),
        Journal(path),
        TextPlacement(path),
        Area(AreaRef { component: ComponentId::Texts, area: AreaId::Text(path) }),
    }
    covers: Cover[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { component: ComponentId::Viewers, area: AreaId::Viewer(path) }, .. })
            = PlaceId { area: view_area(path.clone()), parent: text_area(path) },
    }
    sides: Side[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { component: ComponentId::Preview, area: AreaId::Preview(path) }, .. })
            = PlaceId { area: preview_area(path.clone()), parent: text_area(path) },
    }
    waits: Waits[id: ()] => {
        Area(OPENING),
        Place(PlaceId { area: OPENING, parent: OPENING }),
    }
    pointed: Pointing[id: ()] => { HoveredChar(id) }
} }

impl Texts {
    /// Виден ли в `now` мигающий курсор текста `open` и когда фаза сменится; в окне без фокуса не
    /// мигает - `None`. Мигание начинает всё, что сменило курсор, видимое или показанный текст.
    fn blink(&self, open: &Open, now: Instant, seen: &ViewReader) -> Option<(bool, Instant)> {
        let focused = seen.read::<Window>(&())?.focused;
        let start = self.blinks.max(open.rests()).filter(|_| focused)?;
        let elapsed = now.saturating_duration_since(start);

        Some((caret(focused, elapsed), start + turn(elapsed)))
    }

    /// Строки текста `path`, видимые целиком с его верха.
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
        let (_, place) = cx.views().place(&text_area(path.to_owned()))?;

        Some(place.rect).filter(|rect| !rect.is_empty())
    }

    /// Сколько текста `path` видно; места нет - `None`.
    fn room(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<Room> {
        Some(
            self.open
                .get(path)?
                .room(Self::place(path, cx)?, &cx.views()),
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
        (cx.read::<FileQuestion>(&(ComponentId::Disk, path.to_owned()))).is_some()
            || !ViewKind::of(path).edits_text()
            || is_script(path)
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
    const ID: ComponentId = ComponentId::Texts;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::Place,
        ViewTypeId::Style,
        ViewTypeId::WrapSetting,
        ViewTypeId::PendingWrite,
        ViewTypeId::Caret,
        ViewTypeId::Viewport,
        ViewTypeId::ShownFiles,
        ViewTypeId::Window,
        ViewTypeId::Stack,
        ViewTypeId::InlayHints,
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
                    // Перечитанный текст мигание начинает заново.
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
            TextsMsg::Menu { path, at } => self.menu(&path, at, InputSource::EditorMargin, cx),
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
    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Caret(path) | ViewId::Viewport(path) => {
                if !typed(&cx.views()).is_some_and(|typed| typed.path == path) {
                    return;
                }
                let sight = self.sight(path, cx).map(|lines| (path.clone(), lines));
                let moved = std::mem::replace(&mut self.sight, sight) != self.sight;
                if moved || matches!(key, ViewId::Caret(_)) {
                    self.blinks = Some(cx.now);
                }
            }
            ViewId::ShownFiles(()) | ViewId::Window(()) => self.blinks = Some(cx.now),
            ViewId::Stack(()) => {
                let stack = cx.read::<Stack>(&());
                // Экран настроек наверху - клавиши не у текста, хоть и вернутся к нему.
                let veiled = |stack: &StackView| {
                    let top = cx.read::<Area>(&stack.focused_root_child);

                    top.is_some_and(|view| view.kind == AreaKind::Backdrop)
                };
                let away = stack
                    .is_some_and(|stack| *stack.focus_without_input() != EDITOR || veiled(stack));
                if std::mem::replace(&mut self.away, away) && !away {
                    self.blinks = Some(cx.now);
                }
            }
            ViewId::Place(PlaceId {
                area:
                    AreaRef {
                        component: ComponentId::Texts,
                        area: AreaId::Text(path),
                    },
                ..
            }) => {
                self.lay(path, cx);
                self.unpeek(path, cx);
            }
            ViewId::Style(()) | ViewId::WrapSetting(()) => {
                let paths: Vec<PathBuf> = self.open.iter().map(|(path, _)| path.clone()).collect();
                for path in &paths {
                    self.lay(path, cx);
                }
            }
            ViewId::PendingWrite(path) => self.save_again(path, cx),
            ViewId::InlayHints(path) => self.inlays(path, cx),
            ViewId::Project(()) => {
                let root = cx.read::<Project>(&());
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
            Input::Action(K::FileSave, _) => self.save(path, (false, true), cx),
            Input::Action(K::CodeFixes, _) => cx.send(DiagMsg::Fixes { path: path.clone() }),
            Input::Action(act @ (K::EditCopy | K::EditCut), _) => {
                self.copy(path, act == K::EditCut, cx);
            }
            Input::Action(K::EditPaste, _) => self.paste(path, cx),
            Input::Action(act, _) => {
                let page = self.room(path, cx).map_or(1.0, |room| room.page);
                if let Some((command, follow)) = command(act, page) {
                    self.typed(path, command, follow, cx);
                }
            }
            Input::FocusChild(child) if child == preview_area(path.clone()) => {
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
            Input::Drag {
                at,
                source,
                autoscroll_seconds: pull,
            } => self.drag(path, at, (source, pull), cx),
            Input::Release {
                source: InputSource::Scrollbar,
                ..
            } => self.thumb(path, None, cx),
            Input::Moved { at } => {
                let hot = cx.views().hovered_source(&text_area(path.clone()));
                let open = self
                    .open
                    .get(path)
                    .filter(|_| hot == Some(InputSource::Text));
                let place = Self::place(path, cx);
                let (sign, letter) = match open.zip(place) {
                    Some((open, place)) => {
                        let seen = cx.views();
                        let sign = open.sign(at, place, cx.now, &seen);
                        (Some(sign), Some(open.letter(at, place, cx.now, &seen)))
                    }
                    None => (None, None),
                };
                let mark = match hot {
                    Some(InputSource::ProblemMark(line)) => Some(line),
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
            Input::Enter(InputSource::Scrollbar | InputSource::ProblemMark(_)) => {
                self.hover_bar(path, true, cx)
            }
            Input::Leave(source) => {
                if matches!(source, InputSource::Scrollbar | InputSource::ProblemMark(_)) {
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

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        seen: &ViewReader,
    ) -> Option<HitInfo> {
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
        look: &Look,
        seen: &ViewReader,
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
            if !open.editor().buffer().is_supported() {
                return paint::binary((path, open.bytes()), rect.area(), (look, seen), out);
            }
            let over = |place: &PlaceView| place.on_top && place.at(now) == rect;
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
                hot: seen.hovered_source(&area).filter(|_| typed),
            };
            pane.paint(rect.area(), out);
        }
    }

    /// Доезды, угасание полос, мигание курсора; едущий раньше ждущего.
    fn next_deadline(&self, now: Instant, seen: &ViewReader) -> Option<Deadline> {
        let dues = self.open.iter().filter_map(|(_, open)| open.due(now));
        let scroll = dues.map(|(at, moves)| match moves {
            true => (RedrawNeed::UntilDeadline, at, SCROLL_DEADLINE),
            false => (RedrawNeed::AtDeadline, at, SCROLL_DEADLINE),
        });
        let typed = typed(seen).filter(|typed| written(typed, seen));
        let typed = typed.and_then(|typed| self.open.get(typed.path));
        let blink = typed.and_then(|open| self.blink(open, now, seen));
        let blink = blink.map(|(_, at)| (RedrawNeed::AtDeadline, at, BLINK_DEADLINE));
        let (frames, at, why) = (scroll.chain(blink))
            .min_by_key(|&(frames, at, _)| (frames != RedrawNeed::UntilDeadline, at))?;

        Some(Deadline {
            at,
            redraw: frames,
            name: why,
        })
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
