//! Открытые тексты: правки, курсоры, перенос строк и прокрутка.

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
mod visibility;

use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, FileEncoding, TextPosition};
use pepe_lib::{
    config::editorconfig,
    editor::blink::{BLINK_INTERVAL, is_caret_visible, turn},
};
use pepe_ui::{
    draw::{DrawList, UiStyle, parts::StatusSlot},
    text::UiText,
};

use crate::{
    config::view::InvisiblesSetting,
    diag::msg::DiagMsg,
    diffs::view::diff_area,
    disk::{
        msg::{DiskEvent, DiskMsg, Overwrite},
        view::PendingWrite,
    },
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input, KeyAction, TextInput},
        view::{
            Area, AreaId, AreaKey, AreaKind, EDITOR, Place, PlaceId, PlaceView, Point, Project,
            Rect, Stack, StackView, Window,
        },
        views_from_state,
        work::RequestSlot,
    },
    file_ops::msg::FileOpsEvent,
    panes::view::text_area,
    preview::view::preview_area,
    status::{
        msg::StatusEvent,
        view::{StatusParts, StatusSubject},
    },
    vcs::view::is_in_request,
    viewers::view::viewer_area,
    widget::zoom::Zoom,
};
use clip::PasteTarget;
use edit::{CaretTarget, caret_target, command_for, comment_marks, is_covered, shows_caret};
use msg::{JumpTarget, OpenParams, RescuedText, TextPointer, TextsEvent, TextsMsg};
use open::{OpenText, ScrollMode, VisibleSize};
use paint::TextPainter;
use places::{DiffPlace, HoveredCharState, OPENING, OpeningLayer, PreviewPlace, ViewerPlace};
use view::{Caret, HoveredChar, Journal, Text, TextViewState, Viewport, decorations};

/// Есть ли в тексте `path` правки, которых нет на диске: он правлен после записи или сейчас пишется
/// другая его ревизия.
fn is_unsaved(path: &PathBuf, open_text: &OpenText, cx: &Cx<Texts>) -> bool {
    open_text.is_unsaved(cx.read::<PendingWrite>(path).copied())
}

/// Слот запроса, которым читают открываемый файл.
fn opening_slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("open", path)
}

const BLINK_DEADLINE: &str = "мигание курсора";
const SCROLL_DEADLINE: &str = "прокрутка и полоса";

#[derive(Default)]
pub struct Texts {
    open_texts: TrackedMap<OpenText>,
    /// Тексты, вместо которых вкладка показывает картинку, PDF, архив или видео. Место текста
    /// отдано этому показу.
    viewer_places: TrackedMap<ViewerPlace>,
    diff_places: TrackedMap<DiffPlace>,
    /// Тексты с предпросмотром справа: здесь публикуется место предпросмотра.
    preview_places: TrackedMap<PreviewPlace>,
    /// Файлы, которые сейчас читаются.
    pending_openings: HashMap<PathBuf, Opening>,
    /// Слой клавиш, который стоит, пока читается хотя бы один файл.
    opening_layer: TrackedMap<OpeningLayer>,
    zoom: Zoom,
    /// Включён ли перенос у закрытых файлов, в которых его переключали.
    wraps: HashMap<PathBuf, bool>,
    /// Вставки, которые ждут чтения буфера обмена, в том порядке, в каком о них просили.
    pending_pastes: VecDeque<PasteTarget>,
    /// С какого времени мигает курсор.
    blink_start: Option<Instant>,
    /// Видимые строки текста с курсором на начало мигания. Мигание начинается заново, когда
    /// меняются они, а не любое поле вида.
    visible_at_blink: Option<(PathBuf, Range<usize>)>,
    /// Клавиши принимает не редактор: курсора в тексте нет.
    is_focus_elsewhere: bool,
    hovered: TrackedMap<HoveredCharState>,
    /// Для текстов с докблоками: показаны ли докблоки исходным текстом.
    raw_docblocks: HashMap<PathBuf, bool>,
    /// Проект, файлы которого открыты.
    root: Option<PathBuf>,
    /// Кодировки файлов из прошлого сеанса: эти файлы читаются в них.
    encodings: HashMap<PathBuf, FileEncoding>,
}

/// Куда поставить курсор прочитанного файла и как его показать.
struct Opening {
    target: Option<JumpTarget>,
    params: OpenParams,
    /// Спасённый после сбоя текст: он заменит прочитанный.
    rescued_text: Option<RescuedText>,
    /// Кодировка прошлого сеанса: помнится до конца чтения, потому что его начинают и снова.
    encoding: Option<FileEncoding>,
}

views_from_state! { Texts {
    open_texts: OpenText[path: PathBuf] => {
        Text(path),
        Viewport(path),
        Caret(path),
        Journal(path),
        TextViewState(path),
        StatusParts((ComponentId::Texts, StatusSubject::File(path))),
        Area(AreaKey { component: ComponentId::Texts, area: AreaId::Text(path) }),
    }
    viewer_places: ViewerPlace[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Viewers, area: AreaId::Viewer(path) }, .. })
            = PlaceId { area: viewer_area(path.clone()), parent: text_area(path) },
    }
    diff_places: DiffPlace[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Diffs, area: AreaId::Viewer(path) }, .. })
            = PlaceId { area: diff_area(path.clone()), parent: text_area(path) },
    }
    preview_places: PreviewPlace[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Preview, area: AreaId::Preview(path) }, .. })
            = PlaceId { area: preview_area(path.clone()), parent: text_area(path) },
    }
    opening_layer: OpeningLayer[id: ()] => {
        Area(OPENING),
        Place(PlaceId { area: OPENING, parent: OPENING }),
    }
    hovered: HoveredCharState[id: ()] => { HoveredChar(id) }
} }

fn is_editorconfig(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == editorconfig::FILE_NAME)
}

impl Component for Texts {
    const ID: ComponentId = ComponentId::Texts;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::Place,
        ViewTypeId::Style,
        ViewTypeId::WrapSetting,
        ViewTypeId::IndentationSetting,
        ViewTypeId::PendingWrite,
        ViewTypeId::Caret,
        ViewTypeId::Viewport,
        ViewTypeId::ShownFiles,
        ViewTypeId::Window,
        ViewTypeId::Stack,
        ViewTypeId::InlayHints,
        ViewTypeId::LineGaps,
    ];
    type Msg = TextsMsg;
    type Event = TextsEvent;

    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open {
                path,
                at: target,
                params,
            } => self.read(path, target, params, cx),
            TextsMsg::New { folder } => {
                let is_refused = |folder: &PathBuf| is_in_request(folder, &cx.views());
                match folder.as_ref().is_some_and(is_refused) {
                    true => cx.refuse(UiText::RequestReadOnly),
                    false => self.open_untitled(folder, cx),
                }
            }
            TextsMsg::Loaded { path, answer } => self.handle_load(path, answer, cx),
            TextsMsg::EditorconfigRead(answer) => self.editorconfig_read(answer, cx),
            TextsMsg::Close { paths } => self.close(paths, cx),
            TextsMsg::CloseDiscarding { paths } => self.close_discarding(&paths, cx),
            TextsMsg::Reload {
                path,
                revision,
                buffer,
                detected_indentation,
                stamp,
            } => {
                let views = cx.views();
                let now = cx.now;
                let is_same_revision =
                    |open_text: &OpenText| open_text.editor().buffer().revision() == revision;
                if self.open_texts.get(&path).is_some_and(is_same_revision)
                    && let Some(open_text) = self.open_texts.get_mut(&path, cx)
                {
                    let old_kind = open_text.content_kind(&path);
                    open_text.reload(buffer, stamp, now);
                    let is_same_kind = old_kind == open_text.content_kind(&path);
                    open_text.set_detected_indentation(detected_indentation);
                    open_text.update_indentation(&path, &views, now);
                    self.wrap_rest(&path, cx);
                    // После перечитывания мигание начинается заново.
                    self.blink_start = Some(cx.now);
                    if !is_same_kind {
                        self.remove_places(&path, cx);
                        self.add_places(&path, cx);
                    }
                }
            }
            TextsMsg::Save { paths, overwrite } => {
                paths
                    .iter()
                    .for_each(|path| self.format_and_save(path, (overwrite, true), cx));
            }
            TextsMsg::SaveAs(path) => self.save_as(path, cx),
            TextsMsg::WriteAs { source, target } => {
                if let Some(open_text) = self.open_texts.get_mut(&source, cx) {
                    open_text.write_as(source, target, cx);
                }
            }
            TextsMsg::SavedAs {
                source,
                target,
                revision,
                state,
                stamp,
            } => self.saved_as((source, target), (revision, state), stamp, cx),
            TextsMsg::SaveAnswered(paths) => {
                paths.iter().for_each(|path| {
                    self.format_and_save(path, (Overwrite::default(), false), cx);
                });
            }
            TextsMsg::SaveFormatted { path, overwrite } => self.save(&path, (overwrite, false), cx),
            TextsMsg::Saved {
                path,
                revision,
                state,
                stamp,
            } => {
                let is_in_history = |open_text: &OpenText| open_text.is_in_history(revision);
                if self.open_texts.get(&path).is_some_and(is_in_history)
                    && let Some(open_text) = self.open_texts.get_mut(&path, cx)
                {
                    open_text.apply_disk_state(Command::Saved(state), stamp, cx.now);
                    cx.emit(TextsEvent::Saved { path });
                }
            }
            TextsMsg::MoveCaret {
                path,
                at: target,
                cause,
            } => {
                self.jump(&path, (Some(target), false), cause, cx);
            }
            TextsMsg::EditTogether {
                path,
                revision,
                command,
                group,
            } => self.edit_together(&path, (revision, command), group, cx),
            TextsMsg::UndoTogether(request) => self.undo_together(request, cx),
            TextsMsg::Edit {
                path,
                revision,
                command,
                reveal,
            } => {
                let is_current =
                    |open_text: &OpenText| open_text.editor().buffer().revision() == revision;
                let scroll_mode = match reveal {
                    true => ScrollMode::Reveal,
                    false => ScrollMode::Stay,
                };
                if self.open_texts.get(&path).is_some_and(is_current) {
                    self.run(&path, command, scroll_mode, cx);
                }
            }
            TextsMsg::Fold { path, head, last } => {
                self.run(&path, Command::Fold(head, last), ScrollMode::Stay, cx);
            }
            TextsMsg::SetEncoding { path, encoding } => {
                if is_in_request(&path, &cx.views()) {
                    return cx.refuse(UiText::RequestReadOnly);
                }
                self.run(
                    &path,
                    Command::RelabelEncoding(encoding),
                    ScrollMode::Stay,
                    cx,
                );
            }
            TextsMsg::Wrap => self.toggle_wrap(cx),
            TextsMsg::Wrapped { path, answer } => self.wrapped(&path, answer, cx),
            TextsMsg::Pasted(clipboard) => self.paste_clipboard(clipboard, cx),
            TextsMsg::Blocks {
                path,
                revision,
                blocks,
                change,
            } => self.update_docblocks((path, revision), blocks, change, cx),
            TextsMsg::Rescued { path, text } => self.restore_rescued(path, text, cx),
            TextsMsg::RestoreTabs(saved_tabs) => self.restore_tabs(saved_tabs, cx),
            TextsMsg::Menu { path, at } => self.menu(&path, at, HitSpot::EditorMargin, cx),
            TextsMsg::Scroll { path, wheel } => self.wheel(&path, wheel, cx),
            TextsMsg::Focus(path) => self.focus_text(Some(&path), cx),
        }
    }

    /// Если запись не удалась, просьба записать ещё раз отменяется. У переехавшего файла текст
    /// остаётся тем же. Когда сменился `.editorconfig`, отступы открытых файлов читаются заново.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Status(StatusEvent::PartChosen {
                component: ComponentId::Texts,
                slot: StatusSlot::Encoding,
                place,
            }) => {
                let at = Point {
                    x: place.x,
                    y: place.y + cx.style().line() as f64,
                };
                cx.send(DiskMsg::Encoding { at });
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: Some(_),
            }) => {
                if let Some(open_text) = self.open_texts.get_mut(path, cx) {
                    open_text.pending_save = None;
                }
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) if is_editorconfig(path) => self.read_editorconfig(cx),
            Event::Disk(DiskEvent::Changed { paths, all, .. })
                if *all || paths.iter().any(|path| is_editorconfig(path)) =>
            {
                self.read_editorconfig(cx);
            }
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.rename_texts(old, new, cx),
            _ => {}
        }
    }

    /// Когда меняется место текста, его строки переносятся по новой ширине, а видимый курсор
    /// остаётся на экране, если окно прежнее. Если пропал предпросмотр, закрывается текст, открытый
    /// только ради него. После конца записи файл пишется ещё раз, если об этом просили. При смене
    /// проекта файлы прежнего больше не открываются, а открытые закрываются.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Caret(path) | ViewId::Viewport(path) => {
                if !caret_target(&cx.views()).is_some_and(|target| target.path == path) {
                    return;
                }
                let visible = self
                    .visible_lines(path, cx)
                    .map(|lines| (path.clone(), lines));
                let is_visible_changed =
                    std::mem::replace(&mut self.visible_at_blink, visible) != self.visible_at_blink;
                if is_visible_changed || matches!(view_id, ViewId::Caret(_)) {
                    self.blink_start = Some(cx.now);
                }
            }
            ViewId::ShownFiles(()) | ViewId::Window(()) => self.blink_start = Some(cx.now),
            ViewId::Stack(()) => {
                let stack = cx.read::<Stack>(&());
                // Под экраном настроек курсора нет, хотя после него клавиши вернутся тексту.
                let is_under_backdrop = |stack: &StackView| {
                    let top_area = cx.read::<Area>(&stack.focused_root_child);

                    top_area.is_some_and(|view| view.kind == AreaKind::Backdrop)
                };
                let is_elsewhere = stack.is_some_and(|stack| {
                    *stack.focus_without_input() != EDITOR || is_under_backdrop(stack)
                });
                if std::mem::replace(&mut self.is_focus_elsewhere, is_elsewhere) && !is_elsewhere {
                    self.blink_start = Some(cx.now);
                }
            }
            ViewId::Place(PlaceId {
                area:
                    AreaKey {
                        component: ComponentId::Texts,
                        area: AreaId::Text(path),
                    },
                ..
            }) => {
                self.update_layout(path, true, cx);
                self.close_preview_text(path, cx);
            }
            ViewId::Style(()) | ViewId::WrapSetting(()) => {
                let paths: Vec<PathBuf> = self
                    .open_texts
                    .iter()
                    .map(|(path, _)| path.clone())
                    .collect();
                for path in &paths {
                    self.update_layout(path, false, cx);
                }
            }
            ViewId::IndentationSetting(()) => {
                let views = cx.views();
                for path in self.open_texts.ids() {
                    let now = cx.now;
                    if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
                        open_text.update_indentation(&path, &views, now);
                    }
                    self.wrap_rest(&path, cx);
                }
            }
            ViewId::PendingWrite(path) => self.save_again(path, cx),
            ViewId::InlayHints(path) => self.update_inlays(path, cx),
            ViewId::LineGaps((_, path)) => self.update_gaps(path, cx),
            ViewId::Project(()) => {
                let root = cx.read::<Project>(&());
                let is_foreign =
                    |path: &PathBuf, _: &mut _| root.is_none_or(|root| !path.starts_with(root));
                for (path, _) in self.pending_openings.extract_if(is_foreign) {
                    cx.cancel(opening_slot(&path));
                }
                self.update_opening_layer(cx);
                // Тексты прежнего проекта закрываются без вопроса: о правках уже спросил
                // `UnsavedChanges`.
                let root = root.cloned().unwrap_or_default();
                if self.root.as_ref().is_some_and(|old_root| *old_root != root) {
                    let paths: Vec<PathBuf> = self
                        .open_texts
                        .iter()
                        .map(|(path, _)| path.clone())
                        .collect();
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
            Input::Text(TextInput::Typed(text)) => {
                self.run_key_command(path, Command::Type(text), ScrollMode::Reveal, cx)
            }
            Input::Text(TextInput::Composed(text)) => {
                self.run_key_command(path, Command::Insert(text), ScrollMode::Reveal, cx)
            }
            Input::Text(TextInput::Preedit(preedit)) => self.compose(path, preedit, cx),
            Input::Action(KeyAction::FileSave, _) => {
                self.format_and_save(path, (Overwrite::default(), true), cx)
            }
            Input::Action(KeyAction::CodeFixes, _) => {
                cx.send(DiagMsg::Fixes { path: path.clone() })
            }
            Input::Action(action @ (KeyAction::EditCopy | KeyAction::EditCut), _) => {
                self.copy(path, action == KeyAction::EditCut, cx);
            }
            Input::Action(KeyAction::EditPaste, _) => self.paste(path, cx),
            Input::Action(KeyAction::EditComment, _) => {
                let text = (self.open_texts.get(path)).map(|it| it.editor().buffer().snapshot());
                if let Some(marks) = text.and_then(|text| comment_marks(path, &text, &cx.views())) {
                    let command = Command::ToggleComment(marks);
                    self.run_key_command(path, command, ScrollMode::Reveal, cx);
                }
            }
            Input::Action(action, _) => {
                let page = self
                    .visible_size(path, cx)
                    .map_or(1.0, |size| size.page_rows);
                if let Some((command, scroll_mode)) = command_for(action, page) {
                    self.run_key_command(path, command, scroll_mode, cx);
                }
            }
            Input::FocusChild(child) if child == preview_area(path.clone()) => {
                if let Some(open_text) = self.open_texts.get_mut(path, cx) {
                    open_text.preview_focused = true;
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => {
                self.focus_text(None, cx);
                self.press(path, at, (spot, clicks), cx);
            }
            Input::Pointer {
                at,
                button: Button::Right,
                spot,
                ..
            } => self.menu(path, at, spot, cx),
            Input::Drag {
                at,
                spot,
                autoscroll_seconds: seconds,
            } => self.drag(path, at, (spot, seconds), cx),
            Input::Release {
                spot: HitSpot::Scrollbar,
                ..
            } => self.drag_thumb(path, None, cx),
            Input::Moved { at } => {
                let hovered_spot = cx.views().hovered_spot(&text_area(path.clone()));
                let open_text = self
                    .open_texts
                    .get(path)
                    .filter(|_| hovered_spot == Some(HitSpot::Text));
                let rect = Self::text_rect(path, cx);
                let (pointed_char, word_char) = match open_text.zip(rect) {
                    Some((open_text, rect)) => {
                        let views = cx.views();
                        let pointed_char = open_text.char_at(at, rect, cx.now, &views);
                        (
                            Some(pointed_char),
                            Some(open_text.char_for_word(at, rect, cx.now, &views)),
                        )
                    }
                    None => (None, None),
                };
                let problem_mark = match hovered_spot {
                    Some(HitSpot::ProblemMark(line)) => Some(line),
                    _ => None,
                };
                match pointed_char {
                    Some(TextPosition { line, column }) => {
                        let hovered = HoveredCharState((path.clone(), (line, column)));
                        self.hovered.insert((), hovered, cx);
                    }
                    None => _ = self.hovered.remove(&(), cx),
                }
                let path = path.clone();
                cx.emit(TextsEvent::PointerMoved(Some(TextPointer {
                    path,
                    at,
                    hovered_char: word_char,
                    problem_mark,
                })));
            }
            // Отметки замечаний лежат на полосе прокрутки: над ними она тоже под указателем.
            Input::Enter(HitSpot::Scrollbar | HitSpot::ProblemMark(_)) => {
                self.hover_bar(path, true, cx)
            }
            Input::Leave(hit_spot) => {
                if matches!(hit_spot, HitSpot::Scrollbar | HitSpot::ProblemMark(_)) {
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
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::Text(path) => Some(self.point_at(path, at, now, views)),
            _ => None,
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let AreaId::Text(path) = area else {
            return;
        };
        if let Some(open_text) = self
            .open_texts
            .get(path)
            .filter(|open_text| open_text.content_kind(path).edits_text())
        {
            if !open_text.editor().buffer().is_supported() {
                return paint::binary((path, open_text.bytes()), rect.area(), (style, views), out);
            }
            let area_key = text_area(path.clone());
            let is_preview_here = |place: &PlaceView| place.on_top && place.at(now) == rect;
            let painted_target = CaretTarget {
                path,
                in_preview: (views.place(&area_key))
                    .is_some_and(|(_, place)| is_preview_here(place)),
            };
            let is_caret_target =
                caret_target(views).is_some_and(|target| target == painted_target);
            let area = rect.area();
            let painter = TextPainter {
                layout: open_text.row_layout(rect, now, views),
                viewport: (area.width, area.height),
                rows: open_text.published_rows(path, rect, now, views),
                decorations: &decorations(path, views),
                preedit: open_text.preedit.as_ref(),
                shows_invisibles: views.read::<InvisiblesSetting>(&()).is_none_or(|it| *it),
                takes_text: (views.read::<Stack>(&()))
                    .is_some_and(|stack| stack.focused_area == area_key),
                shows_caret: is_caret_target
                    && shows_caret(&painted_target, views)
                    && self.blink(open_text, now, views).0,
                scrollbar_alpha: (is_caret_target && !painted_target.in_preview)
                    .then(|| open_text.scrollbar_alpha(now)),
                hovered: views.hovered_spot(&area_key).filter(|_| is_caret_target),
            };
            painter.paint(area, out);
        }
    }

    /// Ближайший кадр прокрутки, угасания полосы прокрутки или мигания курсора. Анимация, которой
    /// нужен каждый кадр, важнее срока, наступающего раньше неё.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let redraws =
            (self.open_texts.iter()).filter_map(|(_, open_text)| open_text.next_redraw(now));
        let scroll_deadlines = redraws.map(|(at, is_animating)| match is_animating {
            true => (RedrawNeed::UntilDeadline, at, SCROLL_DEADLINE),
            false => (RedrawNeed::AtDeadline, at, SCROLL_DEADLINE),
        });
        let target = caret_target(views).filter(|target| shows_caret(target, views));
        let focused_text = target
            .and_then(|target| Some((target.path, self.open_texts.get(target.path)?)))
            .filter(|(path, open_text)| open_text.content_kind(path).edits_text())
            .map(|(_, open_text)| open_text)
            .filter(|open_text| open_text.editor().buffer().is_supported());
        let blink = focused_text.and_then(|open_text| self.blink(open_text, now, views).1);
        let blink_deadline = blink.map(|at| (RedrawNeed::AtDeadline, at, BLINK_DEADLINE));
        let (redraw, at, name) = (scroll_deadlines.chain(blink_deadline))
            .min_by_key(|&(redraw, at, _)| (redraw != RedrawNeed::UntilDeadline, at))?;

        Some(Deadline { at, redraw, name })
    }

    /// Тексты и их перенос остаются, плавная прокрутка прерывается, а чтение открываемых файлов
    /// отменено вместе с запросами и начинается снова.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Texts {
            open_texts: std::mem::take(&mut self.open_texts),
            viewer_places: std::mem::take(&mut self.viewer_places),
            diff_places: std::mem::take(&mut self.diff_places),
            preview_places: std::mem::take(&mut self.preview_places),
            wraps: std::mem::take(&mut self.wraps),
            root: self.root.take(),
            encodings: std::mem::take(&mut self.encodings),
            raw_docblocks: std::mem::take(&mut self.raw_docblocks),
            pending_openings: std::mem::take(&mut self.pending_openings),
            ..Texts::default()
        };
        for path in self.pending_openings.keys().cloned().collect::<Vec<_>>() {
            self.read_opening(path, cx);
        }
        self.update_opening_layer(cx);
        self.stop_animations(None, cx);
    }
}
