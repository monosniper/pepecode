//! Указатель над предпросмотром: масштаб и перетаскивание SVG, прокрутка широких блоков Markdown,
//! граница с текстом.

use pepe_lib::{editor::scroll::WheelInput, keymap::Gesture};
use pepe_ui::draw::Face;
use winit::event::MouseScrollDelta;

use super::*;
use crate::widget::{scroll::wheel_by_axis, with_measuring_pen};

/// Масштаб SVG и граница предпросмотра.
impl Preview {
    /// Меняет масштаб SVG текста `path`, как просит `op`.
    fn zoom(&mut self, path: &PathBuf, op: ZoomOp, cx: &mut Cx<Self>) {
        let Some(svg_rect) = paint::svg_area(path, &cx.views()) else {
            return;
        };
        let Some(text_preview) = self.text_previews.get_mut(path, cx) else {
            return;
        };
        let Some(PreviewContent::Svg(svg)) = &text_preview.parsed_content else {
            return;
        };
        let Some(picture) = &svg.picture else {
            return;
        };
        let size = (svg_rect.width as usize, svg_rect.height as usize);
        text_preview.zoom =
            PictureZoom::new(picture, text_preview.zoom, size, (0.0, 0.0)).apply(op);
    }

    pub(super) fn press(
        &mut self,
        path: &PathBuf,
        (spot, at, clicks): (PreviewSpot, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            PreviewSpot::Text | PreviewSpot::Link => {
                self.select(path, (at, clicks, spot == PreviewSpot::Link), cx)
            }
            PreviewSpot::Scrollbar(block) => {
                cx.capture_pointer(PointerCapture::Drag);
                self.drag_bar(path, block, at, cx);
            }
            PreviewSpot::Grip => cx.capture_pointer(PointerCapture::Drag),
            PreviewSpot::Zoom(button) => {
                let op = match button {
                    ZoomButton::Out => ZoomOp::By(1.0 / ZOOM_STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(ZOOM_STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx);
            }
            PreviewSpot::Picture => {
                if let Some(text_preview) = self.text_previews.get_mut(path, cx) {
                    text_preview.last_drag_point = Some(at);
                    cx.capture_pointer(PointerCapture::Drag);
                }
            }
        }
    }

    /// Перетаскивание границы, картинки SVG, ползунка широкого блока или конца выделения.
    pub(super) fn drag(&mut self, path: &PathBuf, (at, spot): (Point, HitSpot), cx: &mut Cx<Self>) {
        match spot {
            HitSpot::Preview(PreviewSpot::Grip) => self.drag_divider(path, at.x, cx),
            HitSpot::Preview(PreviewSpot::Picture) => {
                let from = (self.text_previews.get_mut(path, cx))
                    .and_then(|text_preview| text_preview.last_drag_point.replace(at));
                if let Some(from) = from {
                    self.zoom(path, ZoomOp::Pan((at.x - from.x, at.y - from.y)), cx);
                }
            }
            HitSpot::Preview(PreviewSpot::Scrollbar(_)) => {
                let held_bar = self
                    .text_previews
                    .get(path)
                    .and_then(|text_preview| text_preview.wide_scrolls.held_bar());
                if let Some(block) = held_bar {
                    self.drag_bar(path, block, at, cx);
                }
            }
            _ => self.drag_to(path, at, cx),
        }
    }

    /// Границу тянут к точке `x` окна: предпросмотр займёт долю от неё до своего правого края.
    fn drag_divider(&mut self, path: &std::path::Path, x: f64, cx: &mut Cx<Self>) {
        let views = cx.views();
        let Some((left, right)) = paint::divider_range(path, &views) else {
            return;
        };
        let share = (right - x) / (right - left).max(1.0);
        let state = self.state.get_mut(cx);
        state.share = (share as f32).clamp(MIN_SHARE, MAX_SHARE);
    }

    /// Ползунок блока `block` тянут к точке `at` окна.
    fn drag_bar(&mut self, path: &PathBuf, block: usize, at: Point, cx: &mut Cx<Self>) {
        let (views, now) = (cx.views(), cx.now);
        let scale = views.style().scale.ui;
        let Some(layout) = (self.text_previews.get(path))
            .and_then(|text_preview| paint::markdown_layout(path, text_preview, (&views, now)))
        else {
            return;
        };
        let mut wide_blocks = layout.document.wide_blocks().iter();
        let wide_block = wide_blocks.find(|wide_block| wide_block.first_block() == block);
        if let Some((wide_block, text_preview)) =
            wide_block.zip(self.text_previews.get_mut(path, cx))
        {
            let x = layout.bar_x(wide_block, at);
            (text_preview.wide_scrolls).drag_bar(wide_block, x, scale, now);
        }
    }

    /// Движение колеса или пальцев вбок сдвигает широкий блок под точкой `at`, а мимо такого блока
    /// ничего не сдвигает. Возвращает движение вниз, если оно есть: оно достаётся тексту.
    fn wheel_sideways(
        &mut self,
        path: &PathBuf,
        (at, wheel): (Point, WheelEvent),
        cx: &mut Cx<Self>,
    ) -> Option<WheelEvent> {
        let views = cx.views();
        let is_sideways = views.are_modifiers_held(Gesture::Sideways.mods());
        let cell = with_measuring_pen(views.style(), views.fonts(), |painter| {
            f64::from(painter.width(Face::Mono, " "))
        });
        let line = views.style().line() as f64;
        let (horizontal_input, vertical_input) = wheel_by_axis(wheel, is_sideways, (cell, line));
        if let Some(input) = horizontal_input {
            self.scroll_wide_block(path, at, input.times(cell), cx);
        }
        let vertical_delta = match wheel.0 {
            MouseScrollDelta::LineDelta(_, vertical) => MouseScrollDelta::LineDelta(0.0, vertical),
            delta => delta,
        };

        vertical_input.map(|_| (vertical_delta, wheel.1))
    }

    fn scroll_wide_block(
        &mut self,
        path: &PathBuf,
        at: Point,
        input: WheelInput,
        cx: &mut Cx<Self>,
    ) {
        let (views, now) = (cx.views(), cx.now);
        let layout = (self.text_previews.get(path))
            .and_then(|text_preview| paint::markdown_layout(path, text_preview, (&views, now)));
        let wide_block = layout.as_ref().and_then(|layout| layout.wide_block_at(at));
        if let Some((wide_block, text_preview)) =
            wide_block.zip(self.text_previews.get_mut(path, cx))
        {
            text_preview.wide_scrolls.wheel(wide_block, input, now);
        }
    }

    /// Документ разложен заново или скрыт: сдвиги широких блоков возвращаются в пределы, а у
    /// скрытого останавливаются.
    pub(super) fn update_wide_scrolls(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let (views, now) = (cx.views(), cx.now);
        let Some(text_preview) =
            (self.text_previews.get(path)).filter(|it| !it.wide_scrolls.is_empty())
        else {
            return;
        };
        let layout = paint::markdown_layout(path, text_preview, (&views, now));
        let Some(text_preview) = self.text_previews.get_mut(path, cx) else {
            return;
        };
        match layout {
            Some(layout) => text_preview.wide_scrolls.clamp_to(&layout.document, now),
            None => text_preview.wide_scrolls.hide(now),
        }
    }

    /// Колесо над SVG меняет его масштаб вокруг точки `at`, а над остальным прокручивает текст.
    pub(super) fn wheel(
        &mut self,
        path: &PathBuf,
        (at, wheel): (Point, WheelEvent),
        cx: &mut Cx<Self>,
    ) {
        let has_picture = |it: &TextPreview| {
            matches!(
                &it.parsed_content,
                Some(PreviewContent::Svg(svg)) if svg.picture.is_some()
            )
        };
        let is_svg = self.text_previews.get(path).is_some_and(has_picture);
        if !is_svg {
            let is_markdown =
                |it: &TextPreview| matches!(&it.parsed_content, Some(PreviewContent::Markdown(_)));
            let is_markdown = self.text_previews.get(path).is_some_and(is_markdown);
            let changes_code_size = cx.views().are_modifiers_held(Gesture::CodeSize.mods());
            let wheel = match is_markdown && !changes_code_size {
                true => match self.wheel_sideways(path, (at, wheel), cx) {
                    Some(wheel) => wheel,
                    None => return,
                },
                false => wheel,
            };
            let path = path.clone();
            return cx.send(TextsMsg::Scroll { path, wheel });
        }
        let views = cx.views();
        let (Some(svg_rect), line) = (paint::svg_area(path, &views), views.style().line() as f64)
        else {
            return;
        };
        use pepe_lib::editor::scroll::WheelInput::{Fingers, Notch};
        if let Notch(lines) | Fingers(lines) = wheel_of(wheel.0, wheel.1, line) {
            let at = (at.x - svg_rect.x, at.y - svg_rect.y);
            self.zoom(path, ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at)), cx);
        }
    }
}
