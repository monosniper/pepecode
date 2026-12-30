//! Уведомления в углу окна: значок, заголовок, пояснение и действия. Стоят стопкой, нижнее -
//! последнее.

use super::{FilledButton, FilledButtonKind, GhostButton, Painter};
use crate::draw::{Face, Fit, FloatingShape, Icon, Item, Label, Paragraph, PixelRect, Rect, Size};

/// Размеры при масштабе 1: ширина, поля (сверху, справа, слева), промежуток между колонками и
/// между уведомлениями, строки заголовка и пояснения, высота кнопки и крестика.
const WIDTH: f32 = 380.0;
const PAD: f32 = 12.0;
const PAD_RIGHT: f32 = 8.0;
const GAP: f32 = 8.0;
const TITLE_LINE: f32 = 18.0;
const NOTE_LINE: f32 = 16.0;
const NOTE_GAP: f32 = 2.0;
const BUTTON: f32 = 24.0;
const BUTTON_GAP: f32 = 4.0;
/// Наименьшее поле до надписи кнопки.
const MIN_BUTTON_PAD: f32 = 4.0;
/// Место стопки: поля до правого края окна и до строки статуса.
const MARGIN: f32 = 8.0;

/// О чём уведомление: цвет значка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Warning,
    Success,
    Error,
}

/// Действие уведомления.
#[derive(Clone, Debug, PartialEq)]
pub struct ToastButton {
    pub label: String,
    /// Значок перед надписью.
    pub icon: Option<Icon>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast<'a> {
    pub icon: Icon,
    pub tone: ToastTone,
    pub title: &'a str,
    pub note: &'a str,
    /// Действия слева направо; первое - с рамкой.
    pub buttons: &'a [ToastButton],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastSpot {
    Close,
    Button(usize),
}

/// Раскладка одного уведомления от его угла.
struct ToastLayout {
    top: i32,
    height: usize,
    title: Label,
    note: Option<Label>,
    close: Rect,
    buttons: Vec<Rect>,
}

/// Раскладка стопки; места отсчитываются от её угла.
pub struct ToastsLayout {
    width: f32,
    height: usize,
    toasts: Vec<ToastLayout>,
}

impl ToastsLayout {
    pub fn new(painter: &Painter, toasts: &[Toast]) -> Self {
        let mut top = 0;
        let mut layouts = Vec::new();
        for toast in toasts {
            let layout = ToastLayout::new(painter, toast, top);
            top += layout.height as i32 + painter.scaled(GAP) as i32;
            layouts.push(layout);
        }

        ToastsLayout {
            width: painter.scaled(WIDTH),
            height: (layouts.last()).map_or(0, |last| last.top as usize + last.height),
            toasts: layouts,
        }
    }

    /// Место стопки в окне шириной `window_width` над тем, что начинается на высоте `bottom`.
    pub fn place(&self, painter: &Painter, (window_width, bottom): (f32, f32)) -> PixelRect {
        let margin = painter.scaled(MARGIN);

        PixelRect {
            left: (window_width - margin - self.width).max(0.0) as usize,
            top: (bottom - margin - self.height as f32).max(0.0) as usize,
            width: self.width as usize,
            height: self.height,
        }
    }

    /// Какое уведомление под точкой `at` от угла стопки и что в нём; `None` - точка между ними.
    pub fn under(&self, at: (f64, f64)) -> Option<(usize, Option<ToastSpot>)> {
        let index = self.toasts.iter().position(|toast| {
            let rows = f64::from(toast.top)..f64::from(toast.top) + toast.height as f64;

            rows.contains(&at.1)
        })?;
        let toast = &self.toasts[index];
        let button = toast.buttons.iter().position(|rect| rect.contains(at));
        let close = toast.close.contains(at).then_some(ToastSpot::Close);

        Some((index, button.map(ToastSpot::Button).or(close)))
    }

    /// Рисует стопку с левым верхним углом `corner`.
    pub fn paint(
        &self,
        painter: &mut Painter,
        toasts: &[Toast],
        corner: (usize, usize),
        hovered: Option<(usize, ToastSpot)>,
    ) {
        for (index, (toast, layout)) in toasts.iter().zip(&self.toasts).enumerate() {
            let hovered = hovered.filter(|(hovered, _)| *hovered == index);
            layout.paint(
                painter,
                toast,
                (corner, self.width),
                hovered.map(|(_, spot)| spot),
            );
        }
    }
}

impl ToastLayout {
    fn new(painter: &Painter, toast: &Toast, top: i32) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size) as i32;
        let text_left = painter.scaled(PAD + GAP) + scale.icon(Size::S16);
        let close = Rect {
            left: painter.scaled(WIDTH - PAD_RIGHT - BUTTON),
            top: top + px(PAD - 4.0),
            width: painter.scaled(BUTTON),
            height: scale.size(BUTTON),
        };
        let text_width = close.left - painter.scaled(GAP) - text_left;
        let text = |(face, text), line_height: f32, top| {
            let frame = Rect {
                left: text_left,
                top,
                width: text_width,
                height: usize::MAX,
            };
            let runs = [(face, text)];
            let paragraph = Paragraph::new(&runs).with_row_height(scale.size(line_height));
            let label = (painter.fonts).paragraph(paragraph, frame, Fit::Wrap, scale);

            label.in_own_height()
        };
        let title = text((Face::Strong, toast.title), TITLE_LINE, top + px(PAD));
        let mut bottom = top + px(PAD) + title.height() as i32;
        let note = (!toast.note.is_empty()).then(|| {
            let note_top = bottom + px(NOTE_GAP);

            text((Face::Caption, toast.note), NOTE_LINE, note_top)
        });
        if let Some(note) = &note {
            bottom += px(NOTE_GAP) + note.height() as i32;
        }
        let mut buttons = Vec::new();
        // Ряд кнопок выступает влево на поле тихой кнопки; лишние переносятся.
        let row_left = text_left - painter.scaled(GAP);
        let max_width = close.right() - row_left;
        let mut left = row_left;
        for (index, button) in toast.buttons.iter().enumerate() {
            let width =
                (painter.solid_width(BUTTON, (button.icon, &button.label, None))).min(max_width);
            let is_over = left > row_left && left + width > close.left;
            if index == 0 {
                bottom += px(GAP);
            }
            if index == 0 || is_over {
                left = row_left;
                bottom += px(BUTTON) + if is_over { px(BUTTON_GAP) } else { 0 };
            }
            buttons.push(Rect {
                left,
                top: bottom - px(BUTTON),
                width,
                height: scale.size(BUTTON),
            });
            left += width + painter.scaled(BUTTON_GAP);
        }

        ToastLayout {
            top,
            height: (bottom + px(PAD) - top) as usize,
            title,
            note,
            close,
            buttons,
        }
    }

    fn paint(
        &self,
        painter: &mut Painter,
        toast: &Toast,
        (corner, width): ((usize, usize), f32),
        hovered: Option<ToastSpot>,
    ) {
        let theme = painter.style.theme;
        let edges = (corner.0 as f32, corner.0 as f32 + width);
        let top = corner.1 as i32 + self.top;
        let shape = FloatingShape::Card;
        painter.out.push(Item::Shadow {
            edges,
            top,
            height: self.height,
            shape,
        });
        let border = painter.style.scale.size(1.0);
        painter.bordered_rect(
            (edges.0 - border as f32, edges.1 + border as f32),
            (top - border as i32, self.height + 2 * border),
            (
                painter.scaled(shape.radius()) + border as f32,
                border as f32,
            ),
            (theme.strong, theme.raised),
        );
        let area = PixelRect {
            left: corner.0,
            top: corner.1,
            width: width as usize,
            height: self.top as usize + self.height,
        };
        painter.part(area, |painter| self.paint_content(painter, toast, hovered));
    }

    fn paint_content(&self, painter: &mut Painter, toast: &Toast, hovered: Option<ToastSpot>) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let icon_color = match toast.tone {
            ToastTone::Info => theme.info,
            ToastTone::Warning => theme.warning,
            ToastTone::Success => theme.success,
            ToastTone::Error => theme.error,
        };
        let top = self.top + scale.size(PAD) as i32;
        let icon_row = (painter.scaled(PAD), top, scale.size(TITLE_LINE));
        painter.icon(toast.icon, Size::S16, icon_row, icon_color);
        painter.out.label(&self.title, theme.text);
        if let Some(note) = &self.note {
            painter.out.label(note, theme.muted);
        }
        for (index, (button, &rect)) in toast.buttons.iter().zip(&self.buttons).enumerate() {
            let is_hovered = hovered == Some(ToastSpot::Button(index));
            let content = (button.icon, &*button.label, rect);
            painter.icon_text_button(content, index == 0, (theme.raised, is_hovered));
        }
        let ghost = GhostButton {
            rect: self.close,
            radius: 4.0,
            surface: theme.raised,
            hovered: hovered == Some(ToastSpot::Close),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.dim), ghost);
    }
}

impl Painter<'_> {
    /// Рисует кнопку с надписью: с рамкой (`is_framed`) или без неё, на поверхности цвета
    /// `surface`. Ширину ей считает `solid_width` без значка и клавиши.
    pub(crate) fn text_button(
        &mut self,
        (label, rect): (&str, Rect),
        is_framed: bool,
        colors: (u32, bool),
    ) {
        self.icon_text_button((None, label, rect), is_framed, colors);
    }

    /// То же со значком перед надписью.
    fn icon_text_button(
        &mut self,
        (icon, label, rect): (Option<Icon>, &str, Rect),
        is_framed: bool,
        (surface, is_hovered): (u32, bool),
    ) {
        if is_framed {
            return self.solid(FilledButton {
                rect,
                kind: FilledButtonKind::Secondary,
                surface,
                hovered: is_hovered,
                disabled: false,
                focus: false,
                icon,
                label,
                key: None,
            });
        }
        let ghost = GhostButton {
            rect,
            radius: 4.0,
            surface,
            hovered: is_hovered,
            is_on: false,
            disabled: false,
        };
        let color = self.ghost(ghost, self.style.theme.text);
        let icon_room = icon.map_or(0.0, |_| {
            self.solid_width(BUTTON, (icon, "", None)) - self.solid_width(BUTTON, (None, "", None))
        });
        let label_width = self.width(Face::Strong, label);
        let min_padding = self.scaled(MIN_BUTTON_PAD);
        let padding = ((rect.width - icon_room - label_width) / 2.0).max(min_padding);
        let left = rect.left + padding;
        if let Some(icon) = icon {
            self.icon(icon, Size::S16, (left, rect.top, rect.height), color);
        }
        let edges = (left + icon_room, rect.right() - padding);
        let row = (edges, rect.top, rect.height);
        self.write_row((Face::Strong, label), row, Fit::CutEnd, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    #[test]
    fn long_titles_and_buttons_wrap_and_every_button_is_found() {
        let fonts = Fonts::new();
        let painter = Painter {
            out: &mut DrawList::default(),
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let labels = ["Слить с сервера и отправить", "Посмотреть коммиты сервера"];
        let labels = labels.map(|label| ToastButton {
            label: label.to_owned(),
            icon: None,
        });
        let toast = Toast {
            icon: Icon::CloudOff,
            tone: ToastTone::Error,
            title: "Отправка отклонена: на сервере есть новые коммиты",
            note: "origin/x",
            buttons: &labels,
        };
        let short = Toast {
            title: "Готово",
            note: "",
            buttons: &labels[..1],
            ..toast.clone()
        };
        let layout = ToastsLayout::new(&painter, &[toast, short]);
        assert_eq!(layout.toasts[0].title.lines().len(), 2);
        assert_eq!(layout.toasts[1].title.lines().len(), 1);
        for (index, toast) in layout.toasts.iter().enumerate() {
            for (button, rect) in toast.buttons.iter().enumerate() {
                let at = (f64::from(rect.left + 2.0), f64::from(rect.top + 2));
                let spot = Some(ToastSpot::Button(button));
                assert_eq!(layout.under(at), Some((index, spot)));
                assert!(rect.right() <= toast.close.left);
            }
        }
        let [first, second] = &layout.toasts[0].buttons[..] else {
            panic!("две кнопки");
        };
        assert!(second.top > first.top, "вторая перенесена");
        let between = f64::from(layout.toasts[1].top) - 2.0;
        assert_eq!(layout.under((100.0, between)), None);
    }
}
