//! Предпросмотр справа от показанного текста: Markdown, таблица CSV, SVG. Разбор - работой по
//! последней ревизии показанного, по одному сразу; выделение мышью и его копия, ссылки, масштаб
//! SVG, доля места под предпросмотром.

pub mod msg;
mod paint;
pub mod view;

use std::{path::PathBuf, time::Instant};

use msg::PreviewMsg;
use pepe_lib::{
    editor::scroll::wheel_of,
    viewers::{
        kind::ViewKind,
        preview::{self, LIMIT, Preview as Ready, keep_last, too_large},
        preview_images::Images,
        zoom::{PER_LINE, PictureZoom, STEP, ZoomOp},
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        hits::ZoomButton,
        pen::{MarkdownSpot, PreviewSpot, ZoomState},
    },
    keys::Context,
    text::Phrase,
};
use view::{
    ACTS, PreviewPane, PreviewPaneView, PreviewSelection, PreviewState, PreviewStateView,
    preview_area,
};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, TrackedMap, TrackingReader, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, Input, InputSource, KeyAction, PointerCapture},
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, KeyHandling, Point, Rect},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::{ShownFiles, text_area},
    search::view::{Prompt, SearchKind},
    status::msg::StatusMsg,
    system::ClipboardText,
    texts::{msg::TextsMsg, view::Text},
};

/// Доля места текста под предпросмотром: при запуске и после двойного щелчка по границе,
/// ближайшие к краям.
const DEFAULT_SHARE: f32 = 0.5;
const MIN_SHARE: f32 = 0.15;
const MAX_SHARE: f32 = 0.85;

/// Выделение в предпросмотре.
#[derive(Debug)]
struct Selection {
    path: PathBuf,
    from: MarkdownSpot,
    to: MarkdownSpot,
    dragging: bool,
    /// Адрес ссылки под нажатием: отпускание без протяжки открывает её.
    link: Option<String>,
}

/// Общее: включён ли, доля места, идёт ли разбор, картинки разбора, выделение.
struct PreviewData {
    enabled: bool,
    share: f32,
    parsing: bool,
    images: Images,
    selection: Option<Selection>,
}

impl Default for PreviewData {
    fn default() -> Self {
        PreviewData {
            enabled: true,
            share: DEFAULT_SHARE,
            parsing: false,
            images: Images::default(),
            selection: None,
        }
    }
}

/// Предпросмотр открытого текста: готовое и его ревизия, спрошенная ревизия, масштаб SVG,
/// протяжка SVG.
#[derive(Debug, Default)]
struct TextPreview {
    parsed: Option<Ready>,
    revision: Option<u64>,
    requested_revision: Option<u64>,
    zoom: Option<ZoomState>,
    last_drag_point: Option<Point>,
}

pub struct Preview {
    state: TrackedMap<PreviewData>,
    text_previews: TrackedMap<TextPreview>,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            state: TrackedMap::with_initial([((), PreviewData::default())]),
            text_previews: TrackedMap::default(),
        }
    }
}

views_from_state! { Preview {
    state: PreviewData[id: ()] => { PreviewPane(id), PreviewSelection(id) }
    text_previews: TextPreview[path: PathBuf] => {
        PreviewState(path),
        Area(AreaRef { component: ComponentId::Preview, area: AreaId::Preview(path) }),
    }
} }

/// Есть ли у текста `path` предпросмотр.
fn has_preview(path: &std::path::Path, seen: &ViewReader) -> bool {
    preview::has(path)
        && ViewKind::of(path).edits_text()
        && seen.read::<Text>(&path.to_path_buf()).is_some()
}

/// Показанный текст активной панели с предпросмотром.
fn active_preview_path(seen: &ViewReader) -> Option<PathBuf> {
    let path = seen.read::<ShownFiles>(&())?.active()?;

    has_preview(path, seen).then(|| path.clone())
}

impl ComputeView<PreviewPane> for PreviewData {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> Option<PreviewPaneView> {
        let grepping = seen
            .read::<Prompt>(&())
            .is_some_and(|it| it.kind == SearchKind::Grep);
        let path = seen.read::<ShownFiles>(&())?.active()?.clone();
        // Текст читается только у файла с предпросмотром: правка прочих вид не пересчитывает.
        let has = preview::has(&path) && ViewKind::of(&path).edits_text();
        if !has || !self.enabled || grepping || seen.read::<Text>(&path).is_none() {
            return None;
        }
        let apart = preview::is_table(&path);

        Some(PreviewPaneView {
            path,
            share: self.share,
            is_separate_pane: apart,
        })
    }
}

impl ComputeView<PreviewSelection> for PreviewData {
    fn compute_view(
        &self,
        (): &(),
        _: &mut TrackingReader,
    ) -> Option<(PathBuf, MarkdownSpot, MarkdownSpot)> {
        let chosen = self.selection.as_ref()?;

        Some((chosen.path.clone(), chosen.from, chosen.to))
    }
}

impl ComputeView<PreviewState> for TextPreview {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> PreviewStateView {
        PreviewStateView {
            revision: self.revision,
            zoom: self.zoom,
        }
    }
}

impl ComputeView<Area> for TextPreview {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        // Клавиши - у Markdown: щелчок в нём - выделение, Ctrl+C - его копия.
        let keys = matches!(self.parsed, Some(Ready::Markdown(_))).then_some(KeyHandling {
            context: Context::Viewer,
            accepts_text: false,
            sees_unhandled: false,
        });

        AreaView {
            key_handling: keys,
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

/// Разбор.
impl Preview {
    /// Текст `path` появился, сменился или закрылся: предпросмотр встаёт или уходит.
    fn update_text_preview(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if has_preview(path, &cx.views()) {
            if self.text_previews.get(path).is_none() {
                self.text_previews
                    .insert(path.clone(), TextPreview::default(), cx);
            }
            return;
        }
        self.text_previews.remove(path, cx);
        let board = self.state.get(&()).expect("одна доска");
        if board.selection.as_ref().is_some_and(|it| it.path == *path) {
            self.state.get_mut(&(), cx).expect("одна доска").selection = None;
        }
    }

    /// Предпросмотр показанного текста: ревизия ещё не спрошена - разбор работой (идёт разбор
    /// другого - по его ответу), крупный файл - надпись вместо разбора.
    fn request_parse(&mut self, cx: &mut Cx<Self>) {
        let board = self.state.get(&()).expect("одна доска");
        let seen = cx.views();
        let Some(path) = active_preview_path(&seen).filter(|_| board.enabled) else {
            return;
        };
        let Some(snapshot) = seen.read::<Text>(&path).map(|text| text.snapshot.clone()) else {
            return;
        };
        let revision = snapshot.revision();
        let parsing = board.parsing;
        let images = board.images.clone();
        let Some(shot) = self.text_previews.get(&path) else {
            return;
        };
        if shot.requested_revision == Some(revision) || parsing {
            return;
        }
        let shot = self
            .text_previews
            .get_mut(&path, cx)
            .expect("предпросмотр есть");
        shot.requested_revision = Some(revision);
        if snapshot.len_bytes() > LIMIT {
            (shot.parsed, shot.revision) = (Some(too_large()), Some(revision));
            return;
        }
        self.state.get_mut(&(), cx).expect("одна доска").parsing = true;
        let owned = path.clone();
        let query = Query::new(WorkQueue::Highlight, move |world| {
            world.preview(&owned, &snapshot.text(), images)
        });
        let query = query.in_slot(RequestSlot::new("preview"));
        cx.query(query, move |answer| PreviewMsg::Parsed {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Разобран текст номер `revision` файла `path`: текста нет или ревизия не последняя
    /// спрошенная - отброшен; дальше - разбор показанного, если он новее.
    fn parsed(
        &mut self,
        (path, revision): (PathBuf, u64),
        answer: Answer<(Ready, Images)>,
        cx: &mut Cx<Self>,
    ) {
        let (ready, images) = match answer {
            Answer::Fresh(it) | Answer::Cached(it) => (Some(it.0), it.1),
            Answer::Failed => (None, Images::default()),
        };
        let board = self.state.get_mut(&(), cx).expect("одна доска");
        (board.parsing, board.images) = (false, images);
        let asked = self
            .text_previews
            .get(&path)
            .is_some_and(|it| it.requested_revision == Some(revision));
        if let (true, Some(ready)) = (asked, ready) {
            let shot = self
                .text_previews
                .get_mut(&path, cx)
                .expect("предпросмотр есть");
            shot.parsed = Some(keep_last(shot.parsed.as_ref(), ready));
            shot.revision = Some(revision);
        }
        self.request_parse(cx);
    }

    /// Ctrl+Shift+V: предпросмотр справа включается или выключается.
    fn toggle(&mut self, cx: &mut Cx<Self>) {
        let board = self.state.get_mut(&(), cx).expect("одна доска");
        board.enabled = !board.enabled;
        self.request_parse(cx);
    }
}

/// Выделение, копия, ссылки.
impl Preview {
    /// Нажатие в Markdown в точке `at`: место по раскладке, слово (второе нажатие подряд) или
    /// абзац (третье); с одиночного начинается протяжка, и ссылка под ним запоминается. Мимо
    /// текста - как нажатие мимо предпросмотра: клавиши редактору.
    fn select(
        &mut self,
        path: &PathBuf,
        (at, clicks, link): (Point, usize, bool),
        cx: &mut Cx<Self>,
    ) {
        let seen = cx.views();
        let laid = self
            .text_previews
            .get(path)
            .and_then(|shot| paint::markdown_layout(path, shot, (&seen, cx.now)));
        let picked = laid.and_then(|laid| {
            let spot = laid.spot(at, &seen)?;
            let (from, to) = match clicks {
                1 => (spot, spot),
                2 => laid.document.word(spot),
                _ => laid.document.paragraph(spot),
            };
            let link = laid.link(at, &seen).filter(|_| link && clicks == 1);

            Some((from, to, link))
        });
        let board = self.state.get_mut(&(), cx).expect("одна доска");
        let Some((from, to, link)) = picked else {
            board.selection = None;
            return cx.send(TextsMsg::Focus(path.clone()));
        };
        board.selection = Some(Selection {
            path: path.clone(),
            from,
            to,
            dragging: clicks == 1,
            link,
        });
        if clicks == 1 {
            cx.capture_pointer(PointerCapture::Drag);
        }
    }

    /// Протяжка: конец выделения идёт за указателем, ссылка под нажатием уже не откроется.
    fn drag_to(&mut self, path: &PathBuf, at: Point, cx: &mut Cx<Self>) {
        let seen = cx.views();
        let laid = self
            .text_previews
            .get(path)
            .and_then(|shot| paint::markdown_layout(path, shot, (&seen, cx.now)));
        let Some(spot) = laid.and_then(|laid| laid.spot(at, &seen)) else {
            return;
        };
        let board = self.state.get(&()).expect("одна доска");
        let moves = board
            .selection
            .as_ref()
            .is_some_and(|it| it.dragging && it.to != spot);
        if !moves {
            return;
        }
        let board = self.state.get_mut(&(), cx).expect("одна доска");
        let chosen = board.selection.as_mut().expect("выделение есть");
        chosen.to = spot;
        if chosen.from != spot {
            chosen.link = None;
        }
    }

    /// Кнопка отпущена: нажатие на ссылке без протяжки открывает её браузером.
    fn release(&mut self, cx: &mut Cx<Self>) {
        let board = self.state.get(&()).expect("одна доска");
        if !board.selection.as_ref().is_some_and(|it| it.dragging) {
            return;
        }
        let board = self.state.get_mut(&(), cx).expect("одна доска");
        let chosen = board.selection.as_mut().expect("выделение есть");
        chosen.dragging = false;
        let Some(url) = chosen.link.take() else {
            return;
        };
        let address = url.clone();
        let query = Query::new(WorkQueue::Programs, move |world| world.open_url(&address));
        cx.query(query, move |answer| PreviewMsg::Browsed {
            url: url.clone(),
            answer,
        });
    }

    /// Ctrl+C: выделенное у показанного текста - в буфер обмена; без выделения - ничего.
    fn copy(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let seen = cx.views();
        let board = self.state.get(&()).expect("одна доска");
        let chosen = board.selection.as_ref().filter(|it| it.path == *path);
        let laid = self
            .text_previews
            .get(path)
            .and_then(|shot| paint::markdown_layout(path, shot, (&seen, cx.now)));
        let text = chosen
            .zip(laid)
            .map(|(chosen, laid)| laid.document.text(chosen.from, chosen.to));
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            cx.copy(ClipboardText {
                text,
                whole_lines: false,
            });
        }
    }

    /// Текст выбрал себя, а не предпросмотр (нажатие в текст): выделение снято.
    /// Клавиши, ушедшие к дереву и вернувшиеся, его не снимают.
    fn clear_selection(&mut self, cx: &mut Cx<Self>) {
        let board = self.state.get(&()).expect("одна доска");
        let Some(path) = board.selection.as_ref().map(|it| it.path.clone()) else {
            return;
        };
        let seen = cx.views();
        let text = seen.read::<Area>(&text_area(path.clone()));
        if text.and_then(|it| it.focused_child.as_ref()) != Some(&preview_area(path)) {
            self.state.get_mut(&(), cx).expect("одна доска").selection = None;
        }
    }
}

/// Масштаб SVG и граница.
impl Preview {
    /// Масштаб SVG текста `path` после `op` в его месте.
    fn zoom(&mut self, path: &PathBuf, op: ZoomOp, cx: &mut Cx<Self>) {
        let Some(room) = paint::svg_area(path, &cx.views()) else {
            return;
        };
        let Some(shot) = self.text_previews.get_mut(path, cx) else {
            return;
        };
        let Some(Ready::Svg(svg)) = &shot.parsed else {
            return;
        };
        let Some(picture) = &svg.picture else {
            return;
        };
        let room = (room.width as usize, room.height as usize);
        shot.zoom = PictureZoom::new(picture, shot.zoom, room, (0.0, 0.0)).apply(op);
    }

    fn press(
        &mut self,
        path: &PathBuf,
        (spot, at, clicks): (PreviewSpot, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            PreviewSpot::Text | PreviewSpot::Link => {
                self.select(path, (at, clicks, spot == PreviewSpot::Link), cx)
            }
            PreviewSpot::Grip => cx.capture_pointer(PointerCapture::Drag),
            PreviewSpot::Zoom(button) => {
                let op = match button {
                    ZoomButton::Out => ZoomOp::By(1.0 / STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx);
            }
            PreviewSpot::Picture => {
                if let Some(shot) = self.text_previews.get_mut(path, cx) {
                    shot.last_drag_point = Some(at);
                    cx.capture_pointer(PointerCapture::Drag);
                }
            }
        }
    }

    /// Протяжка: граница, картинка SVG или выделение.
    fn drag(&mut self, path: &PathBuf, (at, source): (Point, InputSource), cx: &mut Cx<Self>) {
        match source {
            InputSource::Preview(PreviewSpot::Grip) => self.drag_divider(path, at.x, cx),
            InputSource::Preview(PreviewSpot::Picture) => {
                let from = (self.text_previews.get_mut(path, cx))
                    .and_then(|shot| shot.last_drag_point.replace(at));
                if let Some(from) = from {
                    self.zoom(path, ZoomOp::Pan((at.x - from.x, at.y - from.y)), cx);
                }
            }
            _ => self.drag_to(path, at, cx),
        }
    }

    /// Границу ведут к точке `x` окна: доля от неё до правого края предпросмотра.
    fn drag_divider(&mut self, path: &std::path::Path, x: f64, cx: &mut Cx<Self>) {
        let seen = cx.views();
        let Some((left, right)) = paint::divider_range(path, &seen) else {
            return;
        };
        let share = (right - x) / (right - left).max(1.0);
        let board = self.state.get_mut(&(), cx).expect("одна доска");
        board.share = (share as f32).clamp(MIN_SHARE, MAX_SHARE);
    }

    /// Колесо над SVG - его масштаб вокруг точки `at`, над прочим - прокрутка текста.
    fn wheel(&mut self, path: &PathBuf, (at, wheel): (Point, WheelEvent), cx: &mut Cx<Self>) {
        let svg =
            |it: &TextPreview| matches!(&it.parsed, Some(Ready::Svg(svg)) if svg.picture.is_some());
        let svg = self.text_previews.get(path).is_some_and(svg);
        if !svg {
            let path = path.clone();
            return cx.send(TextsMsg::Scroll { path, wheel });
        }
        let seen = cx.views();
        let (Some(room), line) = (paint::svg_area(path, &seen), seen.look().line() as f64) else {
            return;
        };
        use pepe_lib::editor::scroll::WheelInput::{Fingers, Notch};
        if let Notch(lines) | Fingers(lines) = wheel_of(wheel.0, wheel.1, line) {
            let at = (at.x - room.x, at.y - room.y);
            self.zoom(path, ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at)), cx);
        }
    }
}

type WheelEvent = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

impl Component for Preview {
    const ID: ComponentId = ComponentId::Preview;
    const WATCHES: &'static [ViewTypeId] =
        &[ViewTypeId::Text, ViewTypeId::ShownFiles, ViewTypeId::Area];
    type Msg = PreviewMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PreviewMsg, cx: &mut Cx<Self>) {
        match msg {
            PreviewMsg::Toggle => self.toggle(cx),
            PreviewMsg::Parsed {
                path,
                revision,
                answer,
            } => self.parsed((path, revision), answer, cx),
            PreviewMsg::Browsed { url, answer } => match answer {
                Answer::Fresh(Ok(())) | Answer::Cached(Ok(())) => {
                    cx.send(StatusMsg::Show(Phrase::Opening(&url).to_string()));
                }
                Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                    cx.send(StatusMsg::Fail(error));
                }
                Answer::Failed => {}
            },
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.update_text_preview(path, cx),
            ViewId::Area(_) => return self.clear_selection(cx),
            _ => {}
        }
        self.request_parse(cx);
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let AreaId::Preview(path) = area else {
            return;
        };
        match input {
            Input::Action(KeyAction::EditCopy, _) => self.copy(path, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source: InputSource::Preview(spot),
                clicks,
            } => self.press(path, (spot, at, clicks), cx),
            Input::Drag { at, source, .. } => self.drag(path, (at, source), cx),
            Input::Release { .. } | Input::Cancel(_) => {
                if let Some(shot) = self.text_previews.get_mut(path, cx) {
                    shot.last_drag_point = None;
                }
                self.release(cx);
            }
            Input::Wheel { at, delta, phase } => self.wheel(path, (at, (delta, phase)), cx),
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
        let AreaId::Preview(path) = area else {
            return None;
        };
        let shot = self.text_previews.get(path)?;

        Some(paint::under(path, shot, (at, now), seen))
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        look: &UiStyle,
        seen: &ViewReader,
        out: &mut DrawList,
    ) {
        let AreaId::Preview(path) = area else {
            return;
        };
        let (Some(shot), Some(board)) = (self.text_previews.get(path), self.state.get(&())) else {
            return;
        };
        let chosen = (board.selection.as_ref())
            .filter(|it| it.path == *path)
            .map(|it| (it.from, it.to));
        paint::paint(path, (shot, chosen), now, (look, seen), out);
    }

    /// Разбор, протяжки и выделение забыты, готовое и масштаб остались: разбор показанного -
    /// заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Self {
            state: std::mem::take(&mut self.state),
            text_previews: std::mem::take(&mut self.text_previews),
        };
        if let Some(board) = self.state.get_mut(&(), cx) {
            (board.parsing, board.images, board.selection) = (false, Images::default(), None);
        }
        for path in self.text_previews.ids() {
            if let Some(shot) = self.text_previews.get_mut(&path, cx) {
                (shot.requested_revision, shot.last_drag_point) = (None, None);
            }
        }
    }
}
