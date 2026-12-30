//! Предпросмотр справа от показанного текста: Markdown, таблица CSV, SVG. Разбирается последняя
//! ревизия показанного текста, и одновременно идёт только один разбор. Текст предпросмотра можно
//! выделить мышью и скопировать, по ссылкам - перейти, у SVG - менять масштаб, широкие блоки Markdown
//! - прокручивать вбок, а границу - двигать.

pub mod msg;
mod paint;
mod pointer;
pub mod view;
mod wide;

use std::{
    ffi::OsString,
    path::{self, Path, PathBuf},
    time::Instant,
};

use msg::PreviewMsg;
use pepe_lib::{
    editor::scroll::wheel_of,
    infra::panics::internal_error,
    platform,
    viewers::{
        kind::ContentKind,
        preview::{self, MAX_PREVIEW_SIZE, PreviewContent, keep_last, too_large},
        preview_images::Images,
        zoom::{PER_LINE, PictureZoom, ZOOM_STEP, ZoomOp},
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        buttons::ZoomButton,
        parts::{MarkdownPosition, PreviewSpot, ZoomState},
    },
    keys::Context,
    text::{Phrase, shown},
};
use view::{
    ACTS, DEFAULT_SHARE, MAX_SHARE, MIN_SHARE, PreviewPane, PreviewPaneView, PreviewSelection,
    PreviewState, PreviewStateView, preview_area,
};
use wide::WideScrolls;

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackedValue, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, PlaceId, Point, Rect},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::{ShownFiles, text_area},
    search::view::{Prompt, SearchKind},
    status::msg::StatusMsg,
    system::ClipboardText,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Text, content_kind},
    },
};

const SCROLL_DEADLINE: &str = "движение широкого блока";

/// Выделение в предпросмотре.
#[derive(Debug)]
struct Selection {
    path: PathBuf,
    from: MarkdownPosition,
    to: MarkdownPosition,
    is_dragging: bool,
    /// Адрес ссылки, на которой нажали. Если отпустить кнопку, не сдвинув указатель, ссылка
    /// откроется.
    link: Option<String>,
}

/// Общее для всех предпросмотров. `images` - картинки последнего разбора: следующий возьмёт их
/// готовыми.
struct PreviewData {
    is_enabled: bool,
    share: f32,
    is_parsing: bool,
    images: Images,
    selection: Option<Selection>,
}

impl Default for PreviewData {
    fn default() -> Self {
        PreviewData {
            is_enabled: true,
            share: DEFAULT_SHARE,
            is_parsing: false,
            images: Images::default(),
            selection: None,
        }
    }
}

/// Предпросмотр одного открытого текста: `parsed_content` - содержимое, разобранное из ревизии
/// `revision`, а `requested_revision` - последняя ревизия, отданная на разбор. `last_drag_point`
/// есть, пока тянут SVG.
#[derive(Debug, Default)]
struct TextPreview {
    parsed_content: Option<PreviewContent>,
    revision: Option<u64>,
    requested_revision: Option<u64>,
    zoom: Option<ZoomState>,
    last_drag_point: Option<Point>,
    wide_scrolls: WideScrolls,
}

#[derive(Default)]
pub struct Preview {
    state: TrackedValue<PreviewData>,
    text_previews: TrackedMap<TextPreview>,
}

views_from_state! { Preview {
    state: PreviewData[id: ()] => { PreviewPane(id), PreviewSelection(id) }
    text_previews: TextPreview[path: PathBuf] => {
        PreviewState(path),
        Area(AreaKey { component: ComponentId::Preview, area: AreaId::Preview(path) }),
    }
} }

/// Есть ли у текста `path` предпросмотр.
fn has_preview(path: &std::path::Path, views: &ViewReader) -> bool {
    preview::has(path)
        && content_kind(path, views).edits_text()
        && views.read::<Text>(&path.to_path_buf()).is_some()
}

/// Файл активной панели, если у него есть предпросмотр.
fn active_preview_path(views: &ViewReader) -> Option<PathBuf> {
    let path = views.read::<ShownFiles>(&())?.active()?;

    has_preview(path, views).then(|| path.clone())
}

impl ComputeView<PreviewPane> for PreviewData {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<PreviewPaneView> {
        let is_grep_open = views
            .read::<Prompt>(&())
            .is_some_and(|it| it.kind == SearchKind::Grep);
        let path = views.read::<ShownFiles>(&())?.active()?.clone();
        // Текст читается только у файла с предпросмотром: тогда правка остальных не пересчитывает
        // вид.
        let supports_preview = preview::has(&path) && ContentKind::of(&path).edits_text();
        if !supports_preview
            || !self.is_enabled
            || is_grep_open
            || views.read::<Text>(&path).is_none()
            || !content_kind(&path, &views.views()).edits_text()
        {
            return None;
        }
        let is_separate_pane = preview::is_table(&path);

        Some(PreviewPaneView {
            path,
            share: self.share,
            is_separate_pane,
        })
    }
}

impl ComputeView<PreviewSelection> for PreviewData {
    fn compute_view(
        &self,
        (): &(),
        _: &mut TrackingReader,
    ) -> Option<(PathBuf, MarkdownPosition, MarkdownPosition)> {
        let selection = self.selection.as_ref()?;

        Some((selection.path.clone(), selection.from, selection.to))
    }
}

impl ComputeView<PreviewState> for TextPreview {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> PreviewStateView {
        PreviewStateView {
            revision: self.revision,
            zoom: self.zoom,
            wide_block_shifts: self.wide_scrolls.positions(),
        }
    }
}

impl ComputeView<Area> for TextPreview {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        // Клавиши принимает только Markdown: в нём можно выделить текст и скопировать его.
        let key_handling = matches!(self.parsed_content, Some(PreviewContent::Markdown(_)))
            .then_some(KeyHandling {
                context: Context::Viewer,
                accepts_text: false,
                sees_unhandled: false,
            });

        AreaView {
            key_handling,
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

/// Разбор текста.
impl Preview {
    /// Заводит предпросмотр текста `path`, если он ему нужен, или убирает его.
    fn update_text_preview(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if has_preview(path, &cx.views()) {
            if self.text_previews.get(path).is_none() {
                self.text_previews
                    .insert(path.clone(), TextPreview::default(), cx);
            }
            return;
        }
        self.text_previews.remove(path, cx);
        let state = &self.state;
        if state.selection.as_ref().is_some_and(|it| it.path == *path) {
            self.state.get_mut(cx).selection = None;
        }
    }

    /// Отдаёт на разбор показанный текст, если его ревизия ещё не спрошена. Если уже идёт разбор,
    /// просьба повторится после ответа. Вместо слишком большого файла показывается надпись.
    fn request_parse(&mut self, cx: &mut Cx<Self>) {
        let state = &self.state;
        let views = cx.views();
        let Some(path) = active_preview_path(&views).filter(|_| state.is_enabled) else {
            return;
        };
        let Some(snapshot) = views.read::<Text>(&path).map(|text| text.snapshot.clone()) else {
            return;
        };
        let revision = snapshot.revision();
        let is_parsing = state.is_parsing;
        let images = state.images.clone();
        let Some(text_preview) = self.text_previews.get(&path) else {
            return;
        };
        if text_preview.requested_revision == Some(revision) || is_parsing {
            return;
        }
        let text_preview = self
            .text_previews
            .get_mut(&path, cx)
            .expect("предпросмотр есть");
        text_preview.requested_revision = Some(revision);
        if snapshot.len_bytes() > MAX_PREVIEW_SIZE {
            (text_preview.parsed_content, text_preview.revision) =
                (Some(too_large()), Some(revision));
            return;
        }
        self.state.get_mut(cx).is_parsing = true;
        let file_path = path.clone();
        let query = Query::new(WorkQueue::Highlight, move |system| {
            system.preview(&file_path, &snapshot.text(), images)
        });
        let query = query.in_slot(RequestSlot::new("preview"));
        cx.query(query, move |answer| PreviewMsg::Parsed {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Разобран текст файла `path` ревизии `revision`. Если с тех пор спросили о другой ревизии или
    /// предпросмотра уже нет, содержимое отбрасывается. Затем разбирается показанный текст, если он
    /// успел смениться.
    fn store_parse_result(
        &mut self,
        (path, revision): (PathBuf, u64),
        answer: Answer<(PreviewContent, Images)>,
        cx: &mut Cx<Self>,
    ) {
        let (content, images) = match answer {
            Answer::Fresh(it) | Answer::Cached(it) => (Some(it.0), it.1),
            Answer::Failed => (None, Images::default()),
        };
        let state = self.state.get_mut(cx);
        (state.is_parsing, state.images) = (false, images);
        let is_latest = self
            .text_previews
            .get(&path)
            .is_some_and(|it| it.requested_revision == Some(revision));
        if let (true, Some(content)) = (is_latest, content) {
            let text_preview = self
                .text_previews
                .get_mut(&path, cx)
                .expect("предпросмотр есть");
            if let (Some(PreviewContent::Markdown(old)), PreviewContent::Markdown(new)) =
                (&text_preview.parsed_content, &content)
            {
                text_preview.wide_scrolls.follow_edit(old, new);
            }
            text_preview.parsed_content =
                Some(keep_last(text_preview.parsed_content.as_ref(), content));
            text_preview.revision = Some(revision);
            self.update_wide_scrolls(&path, cx);
        }
        self.request_parse(cx);
    }

    /// Включает или выключает предпросмотр справа.
    fn toggle(&mut self, cx: &mut Cx<Self>) {
        let state = self.state.get_mut(cx);
        state.is_enabled = !state.is_enabled;
        self.request_parse(cx);
    }
}

/// Выделение, копирование и ссылки.
impl Preview {
    /// Нажатие в точке `at` Markdown. Одиночное начинает выделение мышью и запоминает ссылку под
    /// собой, второе подряд выделяет слово, третье - абзац. Нажатие мимо текста снимает выделение и
    /// отдаёт клавиши редактору.
    fn select(
        &mut self,
        path: &PathBuf,
        (at, clicks, has_link): (Point, usize, bool),
        cx: &mut Cx<Self>,
    ) {
        let views = cx.views();
        let layout = self
            .text_previews
            .get(path)
            .and_then(|text_preview| paint::markdown_layout(path, text_preview, (&views, cx.now)));
        let clicked = layout.and_then(|layout| {
            let position = layout.position_at(at, &views)?;
            let (from, to) = match clicks {
                1 => (position, position),
                2 => layout.document.word(position),
                _ => layout.document.paragraph(position),
            };
            let link = layout.link(at, &views).filter(|_| has_link && clicks == 1);

            Some((from, to, link))
        });
        let state = self.state.get_mut(cx);
        let Some((from, to, link)) = clicked else {
            state.selection = None;
            return cx.send(TextsMsg::Focus(path.clone()));
        };
        state.selection = Some(Selection {
            path: path.clone(),
            from,
            to,
            is_dragging: clicks == 1,
            link,
        });
        if clicks == 1 {
            cx.capture_pointer(PointerCapture::Drag);
        }
    }

    /// Тянет конец выделения за указателем. После этого ссылка под нажатием уже не откроется.
    fn drag_to(&mut self, path: &PathBuf, at: Point, cx: &mut Cx<Self>) {
        let views = cx.views();
        let layout = self
            .text_previews
            .get(path)
            .and_then(|text_preview| paint::markdown_layout(path, text_preview, (&views, cx.now)));
        let Some(position) = layout.and_then(|layout| layout.position_at(at, &views)) else {
            return;
        };
        let state = &self.state;
        let is_end_moved = state
            .selection
            .as_ref()
            .is_some_and(|it| it.is_dragging && it.to != position);
        if !is_end_moved {
            return;
        }
        let state = self.state.get_mut(cx);
        let selection = state.selection.as_mut().expect("выделение есть");
        selection.to = position;
        if selection.from != position {
            selection.link = None;
        }
    }

    /// Кнопку мыши отпустили: если нажали на ссылке и не выделяли, она открывается - файл в
    /// редакторе, остальное в браузере.
    fn release(&mut self, cx: &mut Cx<Self>) {
        let state = &self.state;
        if !state.selection.as_ref().is_some_and(|it| it.is_dragging) {
            return;
        }
        let state = self.state.get_mut(cx);
        let selection = state.selection.as_mut().expect("выделение есть");
        selection.is_dragging = false;
        let path = selection.path.clone();
        let Some(url) = selection.link.take() else {
            return;
        };
        if let Some(path) = linked_file(&path, &url) {
            let params = OpenParams {
                show: true,
                ..OpenParams::default()
            };
            let at = None;

            return cx.send(TextsMsg::Open { path, at, params });
        }
        let address = url.clone();
        let query = Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
        cx.query(query, move |answer| PreviewMsg::Browsed {
            url: url.clone(),
            answer,
        });
    }

    /// Копирует выделенное в предпросмотре текста `path`, если выделено что-нибудь.
    fn copy(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let views = cx.views();
        let state = &self.state;
        let selection = state.selection.as_ref().filter(|it| it.path == *path);
        let layout = self
            .text_previews
            .get(path)
            .and_then(|text_preview| paint::markdown_layout(path, text_preview, (&views, cx.now)));
        let text = selection
            .zip(layout)
            .map(|(selection, layout)| layout.document.text(selection.from, selection.to));
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            cx.copy(ClipboardText {
                text,
                whole_lines: false,
            });
        }
    }

    /// Снимает выделение, если клавиши перешли от предпросмотра к самому тексту. Если их на время
    /// взяла другая область, например дерево файлов, выделение остаётся.
    fn clear_selection(&mut self, cx: &mut Cx<Self>) {
        let state = &self.state;
        let Some(path) = state.selection.as_ref().map(|it| it.path.clone()) else {
            return;
        };
        let views = cx.views();
        let text = views.read::<Area>(&text_area(path.clone()));
        if text.and_then(|it| it.focused_child.as_ref()) != Some(&preview_area(path)) {
            self.state.get_mut(cx).selection = None;
        }
    }
}

/// Файл, на который ссылается `link` из документа `document`: относительный путь считается от его
/// каталога. `None` - ссылка не на файл: у неё есть схема, или она ведёт внутрь документа.
fn linked_file(document: &Path, link: &str) -> Option<PathBuf> {
    let has_scheme = link.split_once(':').is_some_and(|(scheme, _)| {
        let is_scheme_char = |it: char| it.is_ascii_alphanumeric() || "+-.".contains(it);

        scheme.starts_with(|it: char| it.is_ascii_alphabetic())
            && scheme.chars().all(is_scheme_char)
    });
    let relative = link.split(['#', '?']).next().unwrap_or_default();
    if has_scheme || relative.is_empty() {
        return None;
    }
    let mut target = document.parent()?.to_owned();
    for part in Path::new(&decode_percents(relative)).components() {
        match part {
            path::Component::ParentDir => _ = target.pop(),
            path::Component::CurDir => {}
            part => target.push(part),
        }
    }

    Some(target)
}

/// Заменяет в адресе `%XX` байтами, которые они значат.
fn decode_percents(text: &str) -> OsString {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = (*first == b'%').then(|| tail.get(..2)).flatten();
        let code = code.and_then(|digits| std::str::from_utf8(digits).ok());
        let byte = code.and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &tail[2..] } else { tail };
    }

    platform::os_string(bytes)
}

type WheelEvent = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

impl Component for Preview {
    const ID: ComponentId = ComponentId::Preview;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
        ViewTypeId::Area,
        ViewTypeId::Place,
    ];
    type Msg = PreviewMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PreviewMsg, cx: &mut Cx<Self>) {
        match msg {
            PreviewMsg::Toggle => self.toggle(cx),
            PreviewMsg::Parsed {
                path,
                revision,
                answer,
            } => self.store_parse_result((path, revision), answer, cx),
            PreviewMsg::Browsed { url, answer } => match answer {
                Answer::Fresh(Ok(())) | Answer::Cached(Ok(())) => {
                    cx.send(StatusMsg::Show(Phrase::Opening(shown(url)).to_string()));
                }
                Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                    cx.send(StatusMsg::Fail(error.into()));
                }
                Answer::Failed => cx.send(StatusMsg::Fail(internal_error().into())),
            },
        }
    }

    /// Надписи вместо содержимого составлены на прежнем языке, поэтому тексты разбираются заново.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if !matches!(event, Event::Exec(ExecEvent::LanguageChanged)) {
            return;
        }
        for path in self.text_previews.ids() {
            if let Some(text_preview) = self.text_previews.get_mut(&path, cx) {
                text_preview.requested_revision = None;
            }
        }
        self.request_parse(cx);
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => self.update_text_preview(path, cx),
            ViewId::Area(_) => return self.clear_selection(cx),
            ViewId::Place(PlaceId { area, .. }) => {
                if let AreaId::Preview(path) = &area.area {
                    self.update_wide_scrolls(path, cx);
                }
                return;
            }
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
                spot: HitSpot::Preview(spot),
                clicks,
            } => self.press(path, (spot, at, clicks), cx),
            Input::Drag { at, spot, .. } => self.drag(path, (at, spot), cx),
            Input::Release { .. } | Input::Cancel(_) => {
                if let Some(text_preview) = self.text_previews.get_mut(path, cx) {
                    text_preview.last_drag_point = None;
                    text_preview.wide_scrolls.release_bar();
                }
                self.release(cx);
            }
            Input::Enter(HitSpot::Preview(PreviewSpot::Scrollbar(block))) => {
                if let Some(text_preview) = self.text_previews.get_mut(path, cx) {
                    text_preview.wide_scrolls.enter_bar(block, cx.now);
                }
            }
            Input::Leave(HitSpot::Preview(PreviewSpot::Scrollbar(_))) => {
                if let Some(text_preview) = self.text_previews.get_mut(path, cx) {
                    text_preview.wide_scrolls.leave_bar(cx.now);
                }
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
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let AreaId::Preview(path) = area else {
            return None;
        };
        let text_preview = self.text_previews.get(path)?;

        Some(paint::hit_info(path, text_preview, (at, now), views))
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let AreaId::Preview(path) = area else {
            return;
        };
        let Some(text_preview) = self.text_previews.get(path) else {
            return;
        };
        let selection = (self.state.selection.as_ref())
            .filter(|it| it.path == *path)
            .map(|it| (it.from, it.to));
        paint::paint(path, (text_preview, selection), now, (style, views), out);
    }

    /// Ближайший кадр прокрутки широкого блока или угасания его полосы.
    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let (at, is_animating) = (self.text_previews.iter())
            .filter_map(|(_, text_preview)| text_preview.wide_scrolls.next_redraw(now))
            .min_by_key(|&(at, is_animating)| (!is_animating, at))?;
        let redraw = match is_animating {
            true => RedrawNeed::UntilDeadline,
            false => RedrawNeed::AtDeadline,
        };

        Some(Deadline {
            at,
            redraw,
            name: SCROLL_DEADLINE,
        })
    }

    /// Разбор, перетаскивание, выделение и движение широких блоков забываются, а готовое
    /// содержимое, масштаб и сдвиги остаются. Показанный текст разбирается заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Self {
            state: std::mem::take(&mut self.state),
            text_previews: std::mem::take(&mut self.text_previews),
        };
        let state = self.state.get_mut(cx);
        (state.is_parsing, state.images, state.selection) = (false, Images::default(), None);
        for path in self.text_previews.ids() {
            if let Some(text_preview) = self.text_previews.get_mut(&path, cx) {
                (
                    text_preview.requested_revision,
                    text_preview.last_drag_point,
                ) = (None, None);
                text_preview.wide_scrolls.hide(cx.now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_leads_to_a_name_that_is_not_utf8() {
        let name = platform::os_string(b"\xff .txt".to_vec());
        let file = linked_file(Path::new("/d/a.md"), "%FF%20.txt");
        assert_eq!(file, Some(Path::new("/d").join(name)));
    }
}
