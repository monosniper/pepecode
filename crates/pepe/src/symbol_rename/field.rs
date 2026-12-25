//! Поле нового имени на месте символа: виды, место и ввод.

use std::time::Instant;

use pepe_core::TextPosition;
use pepe_ui::{
    draw::{
        DrawList, Face, FieldLayout, Fonts, Rect, Scale, TooltipLabel, UiStyle,
        parts::{
            FIELD_PAD, FieldState, INLINE_FIELD_HEIGHT, Painter, char_at_x, tree_field_layout,
        },
    },
    keys::{KeyAction, Mods},
};

use super::{FIELD_AREA, SymbolRename, msg::RenameRequest};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, Input, PointerCapture},
        view::{
            self, Area, AreaKind, AreaView, HeldModifiers, KeyHandling, Place, PlaceView, Point,
            Window,
        },
    },
    panes::view::text_area,
    status::msg::StatusMsg,
    symbol_rename::msg::SymbolRenameMsg,
    texts::view::{PositionOnScreen, text_position},
    widget::{
        concat_actions,
        field::{self, Field, FieldOutcome},
    },
};

/// Действия поля сверх действий любого поля ввода.
const EXTRA_ACTIONS: &[KeyAction] = &[KeyAction::CommonCancel, KeyAction::ListAccept];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ EXTRA_ACTIONS.len() + field::ACTS.len() }>(&[EXTRA_ACTIONS, field::ACTS]);

/// Наименьшая ширина поля при масштабе 1: в стёртое имя есть куда попасть указателем.
const MIN_WIDTH: f32 = 24.0;

/// Что известно о местах имени, пока его набирают.
pub(super) struct ForeseenPlaces {
    /// Места в своём тексте, по порядку.
    pub(super) own_places: Vec<(TextPosition, TextPosition)>,
    /// Сколько мест в других файлах и сколько таких файлов.
    pub(super) other_count: usize,
    pub(super) other_files: usize,
}

pub(super) struct RenameField {
    pub(super) request: RenameRequest,
    /// Начало имени в тексте.
    pub(super) start: TextPosition,
    pub(super) old_name: String,
    pub(super) field: Field,
    /// Имя отправлено серверу, и ответа ещё нет.
    pub(super) is_waiting: bool,
    pub(super) error: Option<String>,
    /// `None` - сервер о местах ещё не ответил.
    pub(super) places: Option<ForeseenPlaces>,
}

impl RenameField {
    pub(super) fn new(request: RenameRequest, start: TextPosition, old_name: String) -> Self {
        let mut field = Field::new(old_name.clone());
        field.select(0, old_name.chars().count());

        RenameField {
            request,
            start,
            old_name,
            field,
            is_waiting: false,
            error: None,
            places: None,
        }
    }
}

impl ComputeView<Area> for RenameField {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: true,
                keeps_focus: false,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for RenameField {
    /// Поле накрывает имя и движется вместе с текстом. Оно растёт вправо по мере набора, но не
    /// выходит за текст.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let path = &self.request.path;
        let at = (self.start.line, self.start.column);
        let (Some(PositionOnScreen::Visible(point, animation)), Some((_, text_place))) = (
            text_position(path, at, views),
            views.place(&text_area(path.clone())),
        ) else {
            return PlaceView::default();
        };
        let text_rect = text_place.rect;
        let (scale, line_height) = (views.style().scale, views.style().line() as f64);
        let padding = f64::from(FIELD_PAD * scale.ui);
        let text_width = views.fonts().width(Face::Mono, self.field.text(), scale);
        let width = (f64::from(text_width) + 2.0 * padding).max(f64::from(MIN_WIDTH * scale.ui));
        let left = (point.x - padding).max(text_rect.x);
        let height = scale.size(INLINE_FIELD_HEIGHT) as f64;
        let rect = view::Rect::new(
            left,
            point.y - (line_height + height) / 2.0,
            width.min(text_rect.x + text_rect.width - left).max(1.0),
            height,
        );

        PlaceView {
            animation,
            ..rect.into()
        }
    }
}

/// Раскладка поля в координатах окна.
fn field_layout(now: Instant, views: &ViewReader) -> Option<FieldLayout> {
    let place = views.place(&FIELD_AREA)?.1.at(now);
    let rect = Rect {
        left: place.x as f32,
        top: place.y as i32,
        width: place.width as f32,
        height: place.height as usize,
    };
    let mut layout = tree_field_layout(views.style().scale, rect);
    if let Some(frame) = &mut layout.frame {
        frame.surface_color = views.style().theme.background;
    }

    (!place.is_empty()).then_some(layout)
}

impl SymbolRename {
    pub(super) fn field_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(KeyAction::ListAccept, _) => self.submit(cx),
            Input::Action(KeyAction::CommonCancel, _) | Input::Close => self.close_field(cx),
            Input::Text(text) => self.edit(cx, |field, _| field.insert_typed(&text)),
            Input::Action(action, _) => {
                let serial = self.serial;
                self.edit(cx, |field, cx| {
                    let on_paste = move |clipboard| SymbolRenameMsg::Pasted(serial, clipboard);

                    field.act_with_clipboard(action, on_paste, cx)
                });
            }
            Input::Pointer {
                at,
                button: Button::Left,
                clicks,
                ..
            } => {
                let is_shift_held = cx
                    .read::<HeldModifiers>(&())
                    .is_some_and(|it| it.has(Mods::SHIFT));
                self.with_field_at(at, cx, |field, pointer, font_metrics| {
                    field.press(pointer, (clicks, is_shift_held), font_metrics);
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Input::Drag { at, .. } => self.with_field_at(at, cx, Field::drag_selection),
            _ => {}
        }
    }

    /// Правит поле. Новый текст убирает ошибку и отзывает имя, отправленное серверу.
    pub(super) fn edit(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(rename_field) = self.field.get_mut(&(), cx) else {
            return;
        };
        if edit(&mut rename_field.field, cx) != FieldOutcome::Edited {
            return;
        }
        rename_field.error = None;
        let names = format!(
            "{} → {}",
            rename_field.old_name,
            rename_field.field.text().trim()
        );
        cx.send(StatusMsg::Show(names));
        if std::mem::take(&mut rename_field.is_waiting) {
            self.cancel_requests(cx);
        }
    }

    fn with_field_at(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        apply: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let (font_metrics, layout) = (
            (cx.fonts(), cx.style().scale),
            field_layout(cx.now, &cx.views()),
        );
        if let Some((rename_field, layout)) = self.field.get_mut(&(), cx).zip(layout) {
            apply(&mut rename_field.field, (at.x, layout), font_metrics);
        }
    }

    /// Нажатия в один символ поля считаются подряд.
    pub(super) fn field_hit_test(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let rename_field = self.field.get(&())?;
        let layout = field_layout(now, views)?;
        let font_metrics = (views.fonts(), views.style().scale);

        Some(HitInfo {
            cursor_icon: CursorIcon::Text,
            click_group: (
                0,
                char_at_x(font_metrics, layout, rename_field.field.input(), at.x),
            ),
            ..HitInfo::default()
        })
    }

    /// Рисует поле, а под ним - подсказку или ошибку.
    pub(super) fn paint_field(
        &self,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let (Some(rename_field), Some(layout)) = (self.field.get(&()), field_layout(now, views))
        else {
            return;
        };
        rename_field.paint_names(layout, now, (style, views), out);
        let fonts = views.fonts();
        let state = FieldState {
            focus: true,
            hovered: views.hovered_spot(&FIELD_AREA).is_some(),
            is_error: rename_field.error.is_some(),
        };
        let mut painter = Painter { out, style, fonts };
        painter.field(layout, rename_field.field.input(), state);
        let window = views.read::<Window>(&());
        if let (Some(error), Some(window)) = (&rename_field.error, window) {
            let label = TooltipLabel {
                face: Face::Caption,
                text: error,
                hint: "",
            };
            let field_rect = view::Rect::new(
                f64::from(layout.rect.left),
                f64::from(layout.rect.top),
                f64::from(layout.rect.width),
                layout.rect.height as f64,
            );
            let window = view::Rect::new(0.0, 0.0, window.width, window.height);
            label.draw_below(out, style, fonts, field_rect.area(), window.area());
        } else {
            rename_field.paint_hint(layout.rect, (style, views), out);
        }
    }
}
