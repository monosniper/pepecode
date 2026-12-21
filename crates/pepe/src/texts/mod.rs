//! Открытые тексты: правки, курсор, перенос, прокрутка.

mod actions;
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
use pepe_ui::draw::{DrawList, UiStyle};

use crate::{
    claude_chats::view::is_transcript,
    diag::msg::DiagMsg,
    disk::{msg::DiskEvent, view::PendingWrite},
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, Input, InputSource, KeyAction},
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
    viewers::view::view_area,
};
use clip::PasteTarget;
use edit::{CaretTarget, caret_target, command, shows_caret};
use msg::{JumpTarget, OpenParams, TextPointer, TextsEvent, TextsMsg};
use open::{OpenText, ScrollMode, VisibleSize};
use paint::TextPainter;
use places::{HoveredCharState, OPENING, OpeningLayer, PreviewPlace, ViewerPlace};
use view::{Caret, HoveredChar, Journal, Text, TextPlacement, Viewport, decorations};

use crate::widget::zoom::Zoom;

/// Текст `path` не сохранён: правлен после записанного или пишется не он.
fn unsaved(path: &PathBuf, open: &OpenText, cx: &Cx<Texts>) -> bool {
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
    open: TrackedMap<OpenText>,
    /// Тексты, вместо которых во вкладке вид: им место текста.
    viewer_places: TrackedMap<ViewerPlace>,
    /// Тексты с предпросмотром справа: им его место.
    preview_places: TrackedMap<PreviewPlace>,
    /// Читаемые файлы.
    opening: HashMap<PathBuf, Opening>,
    /// Есть, пока читается хоть один.
    opening_layer: TrackedMap<OpeningLayer>,
    zoom: Zoom,
    /// Перенос закрытых файлов, у которых его переключали.
    wraps: HashMap<PathBuf, bool>,
    /// Вставки, которые ждут чтения буфера обмена, по порядку просьб.
    pasting: VecDeque<PasteTarget>,
    /// С какого времени мигает курсор.
    blink_start: Option<Instant>,
    /// Видимые строки текста с клавишами, когда мигание начали: начинает его их смена, а не всякая
    /// перемена вида.
    visible_at_blink: Option<(PathBuf, Range<usize>)>,
    /// Клавиши у соседа редактора: курсора в тексте нет.
    focus_elsewhere: bool,
    hovered: TrackedMap<HoveredCharState>,
    /// Тексты с докблоками: показаны ли они исходным текстом.
    raw_docblocks: HashMap<PathBuf, bool>,
    /// Проект, файлы которого открыты.
    root: Option<PathBuf>,
    /// Кодировки файлов из прошлого сеанса: в них они и читаются.
    encodings: HashMap<PathBuf, Encoding>,
}

/// Куда поставить курсор прочитанного файла и как его показать.
struct Opening {
    at: Option<JumpTarget>,
    how: OpenParams,
    /// Спасённый после сбоя текст: встанет вместо прочитанного.
    rescued: Option<String>,
}

views_from_state! { Texts {
    open: OpenText[path: PathBuf] => {
        Text(path),
        Viewport(path),
        Caret(path),
        Journal(path),
        TextPlacement(path),
        Area(AreaRef { component: ComponentId::Texts, area: AreaId::Text(path) }),
    }
    viewer_places: ViewerPlace[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { component: ComponentId::Viewers, area: AreaId::Viewer(path) }, .. })
            = PlaceId { area: view_area(path.clone()), parent: text_area(path) },
    }
    preview_places: PreviewPlace[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { component: ComponentId::Preview, area: AreaId::Preview(path) }, .. })
            = PlaceId { area: preview_area(path.clone()), parent: text_area(path) },
    }
    opening_layer: OpeningLayer[id: ()] => {
        Area(OPENING),
        Place(PlaceId { area: OPENING, parent: OPENING }),
    }
    hovered: HoveredCharState[id: ()] => { HoveredChar(id) }
} }

impl Texts {
    /// Виден ли в `now` мигающий курсор текста `open` и когда фаза сменится; в окне без фокуса не
    /// мигает - `None`. Мигание начинает всё, что сменило курсор, видимое или показанный текст.
    fn blink(&self, open: &OpenText, now: Instant, seen: &ViewReader) -> Option<(bool, Instant)> {
        let focused = seen.read::<Window>(&())?.focused;
        let start = self
            .blink_start
            .max(open.scroll_end_time())
            .filter(|_| focused)?;
        let elapsed = now.saturating_duration_since(start);

        Some((caret(focused, elapsed), start + turn(elapsed)))
    }

    /// Строки текста `path`, видимые целиком с его верха.
    fn visible_lines(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<Range<usize>> {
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
    fn visible_size(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<VisibleSize> {
        Some(
            self.open
                .get(path)?
                .visible_size(Self::place(path, cx)?, &cx.views()),
        )
    }

    /// Текст по своему месту; места нет - стоит.
    fn update_layout(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let room = self.visible_size(path, cx);
        if let Some(open) = self.open.get_mut(path, cx) {
            match room {
                Some(room) => open.update_layout(room, cx.now),
                None => open.hide(cx.now),
            }
        }
    }

    /// Текст не правится: он под вопросом о диске, вместо него во вкладке вид или это
    /// стенограмма чата.
    fn is_read_only(path: &Path, cx: &Cx<Self>) -> bool {
        (cx.read::<FileQuestion>(&(ComponentId::Disk, path.to_owned()))).is_some()
            || !ViewKind::of(path).edits_text()
            || is_transcript(path)
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё.
    fn hover_bar(&mut self, path: &PathBuf, hovered: bool, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(path, cx) {
            open.hover_bar(hovered, cx.now);
        }
    }

    /// Доезды прерваны; у `but` - нет.
    fn stop_animations(&mut self, but: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let now = cx.now;
        let others = self
            .open
            .iter()
            .filter(|(path, open)| Some(*path) != but && open.moving(now));
        for path in others.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.stop_animations(now);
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
            TextsMsg::CloseDiscarding { paths } => self.close_discarding(&paths, cx),
            TextsMsg::Reload {
                path,
                revision,
                buffer,
                stamp,
            } => {
                let same = |open: &OpenText| open.editor().buffer().revision() == revision;
                if self.open.get(&path).is_some_and(same)
                    && let Some(open) = self.open.get_mut(&path, cx)
                {
                    open.reload(buffer, stamp, cx.now);
                    // Перечитанный текст мигание начинает заново.
                    self.blink_start = Some(cx.now);
                }
            }
            TextsMsg::Save {
                paths,
                overwrite: over,
            } => {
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
                let own = |open: &OpenText| open.owns(revision);
                if self.open.get(&path).is_some_and(own)
                    && let Some(open) = self.open.get_mut(&path, cx)
                {
                    open.apply_disk_state(Command::Saved(state), stamp, cx.now);
                }
            }
            TextsMsg::MoveCursor { path, at, cause } => {
                self.jump(&path, (Some(at), false), cause, cx);
            }
            TextsMsg::Edit {
                path,
                revision,
                command,
                reveal,
            } => {
                let now = |open: &OpenText| open.editor().buffer().revision() == revision;
                let follow = match reveal {
                    true => ScrollMode::Reveal,
                    false => ScrollMode::Stay,
                };
                if self.open.get(&path).is_some_and(now) {
                    self.run(&path, command, follow, cx);
                }
            }
            TextsMsg::Fold { path, head, last } => {
                self.run(&path, Command::Fold(head, last), ScrollMode::Stay, cx);
            }
            TextsMsg::Encode { path, encoding } => {
                self.run(
                    &path,
                    Command::RelabelEncoding(encoding),
                    ScrollMode::Stay,
                    cx,
                );
            }
            TextsMsg::Wrap => self.wrap(cx),
            TextsMsg::Pasted(pasted) => self.pasted(pasted, cx),
            TextsMsg::Blocks {
                path,
                revision,
                blocks,
                shape,
            } => self.update_docblocks((path, revision), blocks, shape, cx),
            TextsMsg::Rescued { path, text } => self.rescued(path, text, cx),
            TextsMsg::RestoreTabs(resume) => self.resume(resume, cx),
            TextsMsg::Append { path, text } => self.append(&path, text, cx),
            TextsMsg::Menu { path, at } => self.menu(&path, at, InputSource::EditorMargin, cx),
            TextsMsg::Scroll { path, wheel } => self.wheel(&path, wheel, cx),
            TextsMsg::Focus(path) => self.focus_text(Some(&path), cx),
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
                    open.pending_save = None;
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
                if !caret_target(&cx.views()).is_some_and(|typed| typed.path == path) {
                    return;
                }
                let sight = self
                    .visible_lines(path, cx)
                    .map(|lines| (path.clone(), lines));
                let moved =
                    std::mem::replace(&mut self.visible_at_blink, sight) != self.visible_at_blink;
                if moved || matches!(key, ViewId::Caret(_)) {
                    self.blink_start = Some(cx.now);
                }
            }
            ViewId::ShownFiles(()) | ViewId::Window(()) => self.blink_start = Some(cx.now),
            ViewId::Stack(()) => {
                let stack = cx.read::<Stack>(&());
                // Экран настроек наверху - клавиши не у текста, хоть и вернутся к нему.
                let veiled = |stack: &StackView| {
                    let top = cx.read::<Area>(&stack.focused_root_child);

                    top.is_some_and(|view| view.kind == AreaKind::Backdrop)
                };
                let away = stack
                    .is_some_and(|stack| *stack.focus_without_input() != EDITOR || veiled(stack));
                if std::mem::replace(&mut self.focus_elsewhere, away) && !away {
                    self.blink_start = Some(cx.now);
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
                self.update_layout(path, cx);
                self.close_preview_text(path, cx);
            }
            ViewId::Style(()) | ViewId::WrapSetting(()) => {
                let paths: Vec<PathBuf> = self.open.iter().map(|(path, _)| path.clone()).collect();
                for path in &paths {
                    self.update_layout(path, cx);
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
                self.update_opening_layer(cx);
                // Проект сменился: тексты прежнего закрыты, о правках уже спросил `Guard`.
                let root = root.cloned().unwrap_or_default();
                if self.root.as_ref().is_some_and(|was| *was != root) {
                    let paths: Vec<PathBuf> =
                        self.open.iter().map(|(path, _)| path.clone()).collect();
                    self.close_discarding(&paths, cx);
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
            Input::Text(text) => {
                self.run_key_command(path, Command::Type(text), ScrollMode::Reveal, cx)
            }
            Input::Action(KeyAction::FileSave, _) => self.save(path, (false, true), cx),
            Input::Action(KeyAction::CodeFixes, _) => {
                cx.send(DiagMsg::Fixes { path: path.clone() })
            }
            Input::Action(act @ (KeyAction::EditCopy | KeyAction::EditCut), _) => {
                self.copy(path, act == KeyAction::EditCut, cx);
            }
            Input::Action(KeyAction::EditPaste, _) => self.paste(path, cx),
            Input::Action(act, _) => {
                let page = self.visible_size(path, cx).map_or(1.0, |room| room.page);
                if let Some((command, follow)) = command(act, page) {
                    self.run_key_command(path, command, follow, cx);
                }
            }
            Input::FocusChild(child) if child == preview_area(path.clone()) => {
                if let Some(open) = self.open.get_mut(path, cx) {
                    open.preview_focused = true;
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                source,
                clicks,
            } => {
                self.focus_text(None, cx);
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
            } => self.drag_thumb(path, None, cx),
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
                        let sign = open.char_at(at, place, cx.now, &seen);
                        (
                            Some(sign),
                            Some(open.char_for_word(at, place, cx.now, &seen)),
                        )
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
                        self.hovered.insert((), HoveredCharState(at), cx);
                    }
                    None => _ = self.hovered.remove(&(), cx),
                }
                let path = path.clone();
                cx.emit(TextsEvent::PointerMoved(Some(TextPointer {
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
                self.hovered.remove(&(), cx);
                cx.emit(TextsEvent::PointerMoved(None));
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
        look: &UiStyle,
        seen: &ViewReader,
        out: &mut DrawList,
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
            let here = CaretTarget {
                path,
                in_preview: (seen.place(&text_area(path.clone())))
                    .is_some_and(|(_, place)| over(place)),
            };
            let typed = caret_target(seen).is_some_and(|typed| typed == here);
            let area = text_area(path.clone());
            let pane = TextPainter {
                layout: open.row_layout(rect, now, seen),
                rows: open.published_rows(path, rect, now, seen),
                decor: &decorations(path, seen),
                caret: typed
                    && shows_caret(&here, seen)
                    && self.blink(open, now, seen).is_none_or(|blink| blink.0),
                bar: (typed && !here.in_preview).then(|| open.bar(now)),
                hovered: seen.hovered_source(&area).filter(|_| typed),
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
        let typed = caret_target(seen).filter(|typed| shows_caret(typed, seen));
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
            viewer_places: std::mem::take(&mut self.viewer_places),
            preview_places: std::mem::take(&mut self.preview_places),
            wraps: std::mem::take(&mut self.wraps),
            root: self.root.take(),
            encodings: std::mem::take(&mut self.encodings),
            ..Texts::default()
        };
        self.stop_animations(None, cx);
    }
}
