//! Уведомления в углу окна: значок, заголовок, пояснение и действия. Стоят стопкой, нижнее -
//! последнее. Те, которым не хватило высоты окна, ждут места, и последнее видимое говорит, сколько
//! их.

use super::{
    FilledButton, FilledButtonKind, GhostButton, Painter,
    button::{narrowed, narrowed_heights},
};
use crate::{
    draw::{Face, Fit, FloatingShape, Icon, Item, Label, Paragraph, PixelRect, Rect, Size},
    text::Phrase,
};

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
    /// Сколько уведомлений ждёт места за этим.
    waiting: Option<Label>,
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
    /// Раскладывает стопку в окне шириной `window_width` над тем, что начинается на высоте `bottom`.
    pub fn new(painter: &Painter, toasts: &[Toast], (window_width, bottom): (f32, f32)) -> Self {
        let margin = 2.0 * painter.scaled(MARGIN);
        let width = painter.scaled(WIDTH).min(window_width - margin).max(1.0);
        let max_height = (bottom - margin).max(0.0) as usize;
        let gap = painter.scaled(GAP) as usize;
        let mut top = 0;
        let mut layouts: Vec<ToastLayout> = Vec::new();
        for (index, toast) in toasts.iter().enumerate() {
            // Первое видно всегда: в низком окне его длинный текст кончается многоточием.
            let max_height = if index == 0 { max_height } else { usize::MAX };
            let place = (top as i32, (width, max_height));
            layouts.push(ToastLayout::new(painter, toast, place, 0));
            top += layouts[index].height + gap;
        }
        // Подпись о ждущих тоже занимает место: из-за неё последнему видимому может его не хватить.
        let stack_height = |layouts: &[ToastLayout], waiting_count: usize| {
            layouts.last().map_or(0, |last| {
                let note = if waiting_count > 0 {
                    waiting_height(painter)
                } else {
                    0
                };

                last.top as usize + last.height + note
            })
        };
        while layouts.len() > 1 && stack_height(&layouts, toasts.len() - layouts.len()) > max_height
        {
            layouts.pop();
        }
        let waiting_count = toasts.len() - layouts.len();
        if waiting_count > 0
            && let Some(last) = layouts.pop()
        {
            let place = (
                last.top,
                (width, max_height.saturating_sub(last.top as usize)),
            );
            let toast = &toasts[layouts.len()];
            layouts.push(ToastLayout::new(painter, toast, place, waiting_count));
        }

        ToastsLayout {
            width,
            height: stack_height(&layouts, 0),
            toasts: layouts,
        }
    }

    /// Место стопки в том же окне.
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

/// Высота подписи о ждущих уведомлениях вместе с промежутком над ней.
fn waiting_height(painter: &Painter) -> usize {
    let scale = painter.style.scale;

    scale.size(NOTE_LINE) + scale.size(NOTE_GAP)
}

/// Расставляет кнопки шириной `widths` по рядам между краями `(left, right)`: левый край и ширина
/// каждой. Первая в ряду стоит в нём, даже если не помещается.
fn button_rows(widths: &[f32], (left, right): (f32, f32), gap: f32) -> Vec<Vec<(f32, f32)>> {
    let mut rows: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut next_left = left;
    for &width in widths {
        match rows.last_mut() {
            Some(row) if next_left + width <= right => row.push((next_left, width)),
            _ => {
                next_left = left;
                rows.push(vec![(left, width)]);
            }
        }
        next_left += width + gap;
    }

    rows
}

impl ToastLayout {
    /// Раскладывает уведомление `toast` с верхом `top`, за которым ждёт места ещё `waiting_count`.
    fn new(
        painter: &Painter,
        toast: &Toast,
        (top, (width, max_height)): (i32, (f32, usize)),
        waiting_count: usize,
    ) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size) as i32;
        let text_left = painter.scaled(PAD + GAP) + scale.icon(Size::S16);
        let close = Rect {
            left: width - painter.scaled(PAD_RIGHT + BUTTON),
            top: top + px(PAD - 4.0),
            width: painter.scaled(BUTTON),
            height: scale.size(BUTTON),
        };
        let text_width = close.left - painter.scaled(GAP) - text_left;
        let text = |(face, text), line_height: f32, (top, height)| {
            let frame = Rect {
                left: text_left,
                top,
                width: text_width,
                height,
            };
            let runs = [(face, text)];
            let paragraph = Paragraph::new(&runs).with_row_height(scale.size(line_height));
            let label = (painter.fonts).paragraph(paragraph, frame, Fit::Wrap, scale);

            label.in_own_height()
        };
        let title = |place| text((Face::Strong, toast.title), TITLE_LINE, place);
        let note = |place| text((Face::Caption, toast.note), NOTE_LINE, place);
        let (has_note, whole) = (!toast.note.is_empty(), (0, usize::MAX));
        // Ряд кнопок выступает влево на поле тихой кнопки; лишние переносятся, а если ряды не
        // помещаются по высоте, все стоят в одном.
        let row_left = text_left - painter.scaled(GAP);
        let max_width = close.right() - row_left;
        let widths = toast.buttons.iter().map(|button| {
            (painter.solid_width(BUTTON, (button.icon, &button.label, None))).min(max_width)
        });
        let widths: Vec<f32> = widths.collect();
        let gap = painter.scaled(BUTTON_GAP);
        let rows = button_rows(&widths, (row_left, close.left), gap);
        let rows_height = |rows: &[Vec<(f32, f32)>]| match rows.len() {
            0 => 0,
            count => px(GAP) + count as i32 * (px(BUTTON) + px(BUTTON_GAP)) - px(BUTTON_GAP),
        };
        let note_gap = if has_note { px(NOTE_GAP) } else { 0 };
        let waiting = (waiting_count > 0).then(|| waiting_height(painter) as i32);
        let fixed_height = 2 * px(PAD) + note_gap + waiting.unwrap_or(0);
        let min_texts = px(TITLE_LINE) + if has_note { px(NOTE_LINE) } else { 0 };
        let is_low = (fixed_height + min_texts + rows_height(&rows)) as usize > max_height;
        let rows = match is_low && rows.len() > 1 {
            true => {
                let gaps = gap * widths.len().saturating_sub(1) as f32;
                let widths = narrowed(widths, max_width - gaps);

                button_rows(&widths, (row_left, f32::INFINITY), gap)
            }
            false => rows,
        };
        let texts_room = max_height.saturating_sub((fixed_height + rows_height(&rows)) as usize);
        let note_height = if has_note { note(whole).height() } else { 0 };
        let heights = narrowed_heights([title(whole).height(), note_height], texts_room);
        let title = title((top + px(PAD), heights[0]));
        let mut bottom = top + px(PAD) + title.height() as i32;
        let note = has_note.then(|| note((bottom + note_gap, heights[1])));
        if let Some(note) = &note {
            bottom += note_gap + note.height() as i32;
        }
        let waiting_text = Phrase::ToastsWait(waiting_count).to_string();
        let waiting = waiting.map(|height| {
            let place = (bottom + px(NOTE_GAP), scale.size(NOTE_LINE));
            bottom += height;

            text((Face::Caption, &waiting_text), NOTE_LINE, place)
        });
        let mut buttons = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            bottom += px(BUTTON) + px(if index == 0 { GAP } else { BUTTON_GAP });
            buttons.extend(row.iter().map(|&(left, width)| Rect {
                left,
                top: bottom - px(BUTTON),
                width,
                height: scale.size(BUTTON),
            }));
        }

        ToastLayout {
            top,
            height: (bottom + px(PAD) - top) as usize,
            title,
            note,
            waiting,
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
        painter.out.text(&self.title, theme.text);
        if let Some(note) = &self.note {
            painter.out.text(note, theme.muted);
        }
        if let Some(waiting) = &self.waiting {
            painter.out.text(waiting, theme.dim);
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
        let layout = ToastsLayout::new(&painter, &[toast, short], (1280.0, 800.0));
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
