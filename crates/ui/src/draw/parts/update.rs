//! Плашка обновления в углу окна, метка о нём в строке статуса и кнопки со ссылками, общие у плашки
//! и раздела настроек "О программе".

use super::{GhostButton, Painter, button::narrowed};
use crate::{
    draw::{
        FILL_HOVER, Face, Fit, FloatingShape, Icon, Item, Label, Paragraph, PixelRect, Rect, Size,
        canvas::blend,
    },
    text::{Phrase, UiText, t},
};

/// Размеры плашки по макету при масштабе 1: ширина, поля, левый край текста после значка,
/// высота заголовка и строки под ним, сторона крестика.
const WIDTH: f32 = 360.0;
const PAD: f32 = 14.0;
const TEXT_LEFT: f32 = 26.0;
const TITLE_HEIGHT: f32 = 20.0;
const NOTE_LINE: f32 = 18.0;
const CLOSE: f32 = 24.0;
const HEAD_GAP: f32 = 10.0;
/// Пункты изменений: промежуток над ними, высота строки, промежуток между строками и после точки.
const CHANGES_GAP: f32 = 10.0;
const CHANGE_LINE: f32 = 18.0;
const CHANGE_GAP: f32 = 4.0;
const DOT_GAP: f32 = 8.0;
/// Сколько пунктов изменений помещается в плашке.
pub const VISIBLE_CHANGES: usize = 3;
/// Полоса хода: промежуток над ней и её высота.
const PROGRESS_GAP: f32 = 14.0;
const PROGRESS: f32 = 4.0;
/// Ряд кнопок: промежуток над ним, высота, поля кнопки вместе с рамкой, промежуток между кнопками.
const FOOT_GAP: f32 = 14.0;
pub(crate) const BUTTON: f32 = 32.0;
const BUTTON_PAD: f32 = 15.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_RADIUS: f32 = 6.0;
/// Место плашки: поля до правого края окна и до строки статуса.
const MARGIN: (f32, f32) = (18.0, 12.0);

/// Ссылка: промежуток перед значком и черта под текстом.
const LINK_GAP: f32 = 6.0;
const UNDERLINE_OFFSET: f32 = 3.0;

/// О чём плашка: значок перед заголовком.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateTone {
    /// Есть новая версия или она качается.
    News,
    Done,
    Failure,
    /// Ничего не происходит.
    Idle,
}

impl UpdateTone {
    /// Значок и его цвет.
    pub(crate) fn icon(self, painter: &Painter) -> (Icon, u32) {
        let theme = &painter.style.theme;

        match self {
            UpdateTone::News => (Icon::ArrowUp, theme.accent),
            UpdateTone::Done => (Icon::Check, theme.success),
            UpdateTone::Failure => (Icon::Error, theme.error),
            UpdateTone::Idle => (Icon::RotateCcw, theme.dim),
        }
    }
}

/// Кнопка плашки или раздела "О программе".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateButton<'a> {
    pub label: &'a str,
    pub is_primary: bool,
    pub disabled: bool,
}

impl<'a> UpdateButton<'a> {
    pub fn primary(label: &'a str) -> Self {
        UpdateButton {
            label,
            is_primary: true,
            disabled: false,
        }
    }

    pub fn secondary(label: &'a str) -> Self {
        UpdateButton {
            is_primary: false,
            ..Self::primary(label)
        }
    }
}

/// Что показывает плашка.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateCard<'a> {
    pub tone: UpdateTone,
    pub title: &'a str,
    /// Текст под заголовком, с переносом.
    pub note: &'a str,
    /// Изменения новой версии, каждое в одну строку; видны первые `VISIBLE_CHANGES`.
    pub changes: &'a [String],
    /// Доля сделанного.
    pub progress: Option<f32>,
    /// Сколько изменений в новых версиях всего: ссылка ведёт к ним и говорит, сколько не вошло в
    /// плашку. `None` - ссылки нет.
    pub total_changes: Option<usize>,
    pub has_close: bool,
    /// Кнопки слева направо; ряд прижат к правому краю.
    pub buttons: Vec<UpdateButton<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateCardSpot {
    Close,
    Link,
    /// Кнопка с этим номером.
    Button(usize),
}

/// Раскладка плашки; места отсчитываются от её угла.
pub struct UpdateCardLayout {
    size: (f32, usize),
    note: Label,
    /// Сколько изменений видно.
    change_count: usize,
    changes_top: i32,
    progress_top: i32,
    close: Option<Rect>,
    /// Подпись ссылки и её место.
    link: Option<(String, Rect)>,
    buttons: Vec<Rect>,
}

/// Подпись ссылки, когда в плашку не вошло `hidden_count` изменений.
fn link_label(hidden_count: usize) -> String {
    match hidden_count {
        0 => t(UiText::WhatsNew).into(),
        _ => Phrase::More(hidden_count).to_string(),
    }
}

impl UpdateCardLayout {
    /// Раскладывает плашку в окне шириной `window_width` над строкой статуса с верхом `status_top`.
    /// В низком окне она теряет сначала изменения, потом строки пояснения.
    pub fn new(
        painter: &Painter,
        card: &UpdateCard,
        (window_width, status_top): (f32, f32),
    ) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size) as i32;
        let max_width = window_width - 2.0 * painter.scaled(MARGIN.0);
        let width = painter.scaled(WIDTH).min(max_width).max(1.0);
        let max_height = (status_top - 2.0 * painter.scaled(MARGIN.1)) as i32;
        let right = width - painter.scaled(PAD);
        let text_left = painter.scaled(PAD + TEXT_LEFT);
        let close = card.has_close.then(|| Rect {
            left: right - painter.scaled(CLOSE),
            top: px(PAD),
            width: painter.scaled(CLOSE),
            height: scale.size(CLOSE),
        });
        let note_right = close.map_or(right, |close| close.left - painter.scaled(HEAD_GAP));
        let note_frame = Rect {
            left: text_left,
            top: px(PAD) + px(TITLE_HEIGHT),
            width: note_right - text_left,
            height: usize::MAX,
        };
        let progress_height = match card.progress {
            Some(_) => px(PROGRESS_GAP) + px(PROGRESS),
            None => 0,
        };
        let foot_height = progress_height + px(FOOT_GAP) + px(BUTTON) + px(PAD);
        let room = (max_height - note_frame.top - foot_height).max(px(NOTE_LINE));
        let runs = [(Face::Caption, card.note)];
        let paragraph = Paragraph::new(&runs).with_row_height(scale.size(NOTE_LINE));
        let note_frame = Rect {
            height: room as usize,
            ..note_frame
        };
        let note = (painter.fonts)
            .paragraph(paragraph, note_frame, Fit::Wrap, scale)
            .in_own_height();
        let mut top = note_frame.top + note.height() as i32;
        let changes_top = top + px(CHANGES_GAP);
        let changes_room = room - note.height() as i32 - px(CHANGES_GAP) + px(CHANGE_GAP);
        let fitting_changes = changes_room.max(0) / (px(CHANGE_LINE) + px(CHANGE_GAP));
        let change_count = (card.changes.len().min(VISIBLE_CHANGES) as i32).min(fitting_changes);
        if change_count > 0 {
            top = changes_top + change_count * (px(CHANGE_LINE) + px(CHANGE_GAP)) - px(CHANGE_GAP);
        }
        let progress_top = top + px(PROGRESS_GAP);
        if card.progress.is_some() {
            top = progress_top + px(PROGRESS);
        }
        let foot_top = top + px(FOOT_GAP);
        // Ссылка и кнопки делят один ряд: в тесном сужаются самые длинные.
        let link_label = (card.total_changes)
            .map(|total| link_label(total.saturating_sub(change_count as usize)));
        let mut widths: Vec<f32> = (card.buttons.iter())
            .map(|button| painter.update_button_width(button.label))
            .collect();
        widths.extend(
            link_label
                .iter()
                .map(|label| painter.link_width(Face::Caption, label)),
        );
        let gaps = widths.len().saturating_sub(1) as f32 * painter.scaled(BUTTON_GAP);
        let row_left = match link_label {
            Some(_) => text_left,
            None => painter.scaled(PAD),
        };
        let widths = narrowed(widths, right - row_left - gaps);
        let mut button_right = right;
        let mut buttons: Vec<Rect> = (widths[..card.buttons.len()].iter().rev())
            .map(|&width| {
                let rect = Rect {
                    left: button_right - width,
                    top: foot_top,
                    width,
                    height: scale.size(BUTTON),
                };
                button_right = rect.left - painter.scaled(BUTTON_GAP);

                rect
            })
            .collect();
        buttons.reverse();
        let link = link_label.zip(widths.last()).map(|(label, &width)| {
            let rect = Rect {
                left: text_left,
                top: foot_top,
                width,
                height: scale.size(BUTTON),
            };

            (label, rect)
        });

        UpdateCardLayout {
            size: (width, (foot_top + px(BUTTON) + px(PAD)) as usize),
            note,
            change_count: change_count as usize,
            changes_top,
            progress_top,
            close,
            link,
            buttons,
        }
    }

    /// Место плашки в том же окне.
    pub fn place(&self, painter: &Painter, (window_width, status_top): (f32, f32)) -> PixelRect {
        let (width, height) = self.size;
        let left = window_width - painter.scaled(MARGIN.0) - width;
        let top = status_top - painter.scaled(MARGIN.1) - height as f32;

        PixelRect {
            left: left.max(0.0) as usize,
            top: top.max(0.0) as usize,
            width: width as usize,
            height,
        }
    }

    /// Что под точкой `at` от угла плашки. На отключённой кнопке - ничего.
    pub fn under(&self, card: &UpdateCard, at: (f64, f64)) -> Option<UpdateCardSpot> {
        let is_under = |rect: &Rect| rect.contains(at);
        if self.close.as_ref().is_some_and(is_under) {
            return Some(UpdateCardSpot::Close);
        }
        if self.link.as_ref().is_some_and(|(_, rect)| is_under(rect)) {
            return Some(UpdateCardSpot::Link);
        }
        let button = self.buttons.iter().position(is_under)?;

        (!card.buttons[button].disabled).then_some(UpdateCardSpot::Button(button))
    }

    /// Рисует плашку с левым верхним углом `corner`; `hovered` - что под указателем.
    pub fn paint(
        &self,
        painter: &mut Painter,
        card: &UpdateCard,
        corner: (usize, usize),
        hovered: Option<UpdateCardSpot>,
    ) {
        let theme = painter.style.theme;
        let (width, height) = self.size;
        let (edges, top) = ((corner.0 as f32, corner.0 as f32 + width), corner.1 as i32);
        let shape = FloatingShape::Card;
        painter.out.push(Item::Shadow {
            edges,
            top,
            height,
            shape,
        });
        let border = painter.style.scale.size(1.0);
        let radius = painter.scaled(shape.radius());
        painter.bordered_rect(
            (edges.0 - border as f32, edges.1 + border as f32),
            (top - border as i32, height + 2 * border),
            (radius + border as f32, border as f32),
            (theme.strong, theme.raised),
        );
        let area = PixelRect {
            left: corner.0,
            top: corner.1,
            width: width as usize,
            height,
        };
        painter.part(area, |painter| self.paint_content(painter, card, hovered));
    }

    fn paint_content(
        &self,
        painter: &mut Painter,
        card: &UpdateCard,
        hovered: Option<UpdateCardSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let (text_left, right) = (
            painter.scaled(PAD + TEXT_LEFT),
            self.size.0 - painter.scaled(PAD),
        );
        let top = scale.size(PAD) as i32;
        let title_height = scale.size(TITLE_HEIGHT);
        let (icon, icon_color) = card.tone.icon(painter);
        let icon_row = (painter.scaled(PAD), top, title_height);
        painter.icon(icon, Size::S16, icon_row, icon_color);
        let title_right = match self.close {
            Some(close) => close.left,
            None => right + painter.scaled(HEAD_GAP),
        };
        let row = (
            (text_left, title_right - painter.scaled(HEAD_GAP)),
            top,
            title_height,
        );
        painter.write_row((Face::Title, card.title), row, Fit::CutEnd, theme.text);
        painter.out.text(&self.note, theme.dim);
        let change_line = scale.size(CHANGE_LINE);
        let changes = card.changes.iter().take(self.change_count).enumerate();
        for (index, change) in changes {
            let row = index * (change_line + scale.size(CHANGE_GAP));
            let line_top = self.changes_top + row as i32;
            let dot_row = ((text_left, right), line_top, change_line);
            let dot_width = painter.write_row((Face::Body, "·"), dot_row, Fit::CutEnd, theme.dim);
            let left = text_left + dot_width + painter.scaled(DOT_GAP);
            let row = ((left, right), line_top, change_line);
            painter.write_row((Face::Body, change), row, Fit::CutEnd, theme.muted);
        }
        if let Some(progress) = card.progress {
            let bar_height = scale.size(PROGRESS);
            let radius = bar_height as f32 / 2.0;
            let rows = (self.progress_top, bar_height);
            painter
                .out
                .round((text_left, right), rows, radius, theme.active);
            let done = (right - text_left) * progress.clamp(0.0, 1.0);
            if done >= bar_height as f32 {
                let edges = (text_left, text_left + done);
                painter.out.round(edges, rows, radius, theme.accent);
            }
        }
        if let Some((label, rect)) = &self.link {
            let is_hovered = hovered == Some(UpdateCardSpot::Link);
            painter.link(Face::Caption, label, *rect, is_hovered);
        }
        for (index, (button, rect)) in card.buttons.iter().zip(&self.buttons).enumerate() {
            let is_hovered = hovered == Some(UpdateCardSpot::Button(index));
            painter.update_button(*button, *rect, theme.raised, is_hovered);
        }
        if let Some(rect) = self.close {
            let ghost = GhostButton {
                rect,
                radius: 4.0,
                surface: theme.raised,
                hovered: hovered == Some(UpdateCardSpot::Close),
                is_on: false,
                disabled: false,
            };
            painter.icon_button((Icon::X, theme.dim), ghost);
        }
    }
}

impl Painter<'_> {
    pub(crate) fn update_button_width(&self, label: &str) -> f32 {
        self.width(Face::Strong, label) + 2.0 * self.scaled(BUTTON_PAD)
    }

    /// Рисует кнопку `button` на поверхности цвета `surface`.
    pub(crate) fn update_button(
        &mut self,
        button: UpdateButton,
        rect: Rect,
        surface: u32,
        is_hovered: bool,
    ) {
        let (theme, scale) = (self.style.theme, self.style.scale);
        let hover_fill = blend(surface, theme.text, FILL_HOVER);
        let (border_color, fill, color) = match (button.disabled, button.is_primary, is_hovered) {
            (true, ..) => (theme.strong, surface, theme.dim),
            (_, true, true) => (theme.primary_hover, theme.primary_hover, theme.on_primary),
            (_, true, false) => (theme.primary, theme.primary, theme.on_primary),
            (_, false, true) => (theme.control, hover_fill, theme.text),
            (_, false, false) => (theme.control, surface, theme.text),
        };
        self.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (self.scaled(BUTTON_RADIUS), scale.size(1.0) as f32),
            (border_color, fill),
        );
        let padding = self.scaled(BUTTON_PAD);
        let edges = (rect.left + padding, rect.right() - padding);
        let row = (edges, rect.top, rect.height);
        self.write_row((Face::Strong, button.label), row, Fit::CutEnd, color);
    }

    /// Ширина ссылки вместе со значком.
    pub(crate) fn link_width(&self, face: Face, label: &str) -> f32 {
        self.width(face, label) + self.scaled(LINK_GAP) + self.style.scale.icon(Size::S12)
    }

    /// Рисует ссылку `label` посередине высоты `rect` от его левого края: текст с чертой и значок.
    pub(crate) fn link(&mut self, face: Face, label: &str, rect: Rect, is_hovered: bool) {
        let (theme, scale) = (self.style.theme, self.style.scale);
        let (color, line_color) = match is_hovered {
            true => (theme.text, theme.control),
            false => (theme.muted, theme.strong),
        };
        let icon_room = self.scaled(LINK_GAP) + scale.icon(Size::S12);
        let edges = (rect.left, rect.right() - icon_room);
        let frame = scale.row_frame(face, (edges, rect.top, rect.height));
        let label = self.fonts.label(face, label, frame, Fit::CutEnd, scale);
        self.out.text(&label, color);
        let right = rect.left + label.width();
        for (line, at) in label.lines() {
            let baseline = at.1 + line.baseline().round() as i32;
            let rule_top = baseline + self.scaled(UNDERLINE_OFFSET).round() as i32;
            self.out
                .fill((rect.left, right), rule_top, scale.size(1.0), line_color);
        }
        let icon_row = (right + self.scaled(LINK_GAP), rect.top, rect.height);
        self.icon(Icon::External, Size::S12, icon_row, theme.dim);
    }

    /// Ширина метки об обновлении в строке статуса.
    pub fn update_mark_width(&self, label: &str) -> f32 {
        self.scaled(2.0 * MARK_PAD + MARK_GAP)
            + self.style.scale.icon(Size::S12)
            + self.width(Face::Caption, label)
    }

    /// Рисует метку об обновлении от левого края `left` строки статуса высотой `height`.
    pub fn update_mark(&mut self, label: &str, (left, height): (f32, usize), is_hovered: bool) {
        let (theme, scale) = (self.style.theme, self.style.scale);
        let mark_height = scale.size(MARK).min(height);
        let top = (height - mark_height) as i32 / 2;
        let edges = (left, left + self.update_mark_width(label));
        let fill = match is_hovered {
            true => theme.active,
            false => theme.hover,
        };
        self.out
            .round(edges, (top, mark_height), self.scaled(4.0), fill);
        let left = left + self.scaled(MARK_PAD);
        let icon_row = (left, top, mark_height);
        self.icon(Icon::ArrowUp, Size::S12, icon_row, theme.accent);
        let text_left = left + scale.icon(Size::S12) + self.scaled(MARK_GAP);
        let row = (
            (text_left, edges.1 - self.scaled(MARK_PAD)),
            top,
            mark_height,
        );
        self.write_row((Face::Caption, label), row, Fit::CutEnd, theme.accent);
    }
}

/// Метка: высота, поля и промежуток после значка.
const MARK: f32 = 20.0;
const MARK_PAD: f32 = 6.0;
const MARK_GAP: f32 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    const WINDOW: (f32, f32) = (1280.0, 800.0);

    fn with_painter<R>(check: impl FnOnce(&mut Painter) -> R) -> R {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());

        check(&mut Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        })
    }

    fn card<'a>(changes: &'a [String]) -> UpdateCard<'a> {
        UpdateCard {
            tone: UpdateTone::News,
            title: "Вышла версия 1.0.0-beta.2",
            note: "У вас 1.0.0-beta.1",
            changes,
            progress: None,
            total_changes: Some(changes.len()),
            has_close: true,
            buttons: vec![
                UpdateButton::secondary("Позже"),
                UpdateButton::primary("Обновить"),
            ],
        }
    }

    /// Высоты - из макета: поля 14, заголовок с пояснением 38, пункты по 18 через 4, кнопки 32.
    #[test]
    fn height_follows_the_content() {
        with_painter(|painter| {
            let changes: Vec<String> = (0..5).map(|number| format!("пункт {number}")).collect();
            let height = |card: &UpdateCard| UpdateCardLayout::new(painter, card, WINDOW).size.1;
            assert_eq!(height(&card(&changes[..3])), 184);
            assert_eq!(height(&card(&changes)), 184, "видны три пункта");
            assert_eq!(height(&card(&changes[..1])), 140);
            let loading = UpdateCard {
                progress: Some(0.4),
                ..card(&[])
            };
            assert_eq!(height(&loading), 130);
            let long_note = UpdateCard {
                note: "Включится после перезапуска. Вкладки и курсоры вернутся на место.",
                ..card(&[])
            };
            assert_eq!(height(&long_note), 130, "две строки пояснения");
        });
    }

    /// Ссылка говорит о каждом изменении, которого в плашке нет, даже если оно не вошло по высоте.
    #[test]
    fn link_counts_every_change_that_is_not_shown() {
        with_painter(|painter| {
            let changes: Vec<String> = (0..5).map(|number| format!("пункт {number}")).collect();
            let link = |shown: usize, total: usize, height: f32| {
                let card = UpdateCard {
                    total_changes: Some(total),
                    ..card(&changes[..shown])
                };
                let layout = UpdateCardLayout::new(painter, &card, (WINDOW.0, height));

                (layout.change_count, layout.link.unwrap().0)
            };
            let news = || t(UiText::WhatsNew).to_owned();
            let more = |count| Phrase::More(count).to_string();
            assert_eq!(link(5, 7, WINDOW.1), (3, more(4)));
            assert_eq!(link(3, 3, WINDOW.1), (3, news()));
            let full_height = 184.0 + 2.0 * MARGIN.1;
            assert_eq!(link(3, 3, full_height), (3, news()));
            assert_eq!(link(3, 3, full_height - 1.0), (2, more(1)));
            assert_eq!(link(3, 3, 120.0), (0, more(3)));
        });
    }

    #[test]
    fn spots_are_found_by_a_point() {
        with_painter(|painter| {
            let changes = ["пункт".to_owned()];
            let card = card(&changes);
            let layout = UpdateCardLayout::new(painter, &card, WINDOW);
            let middle = |rect: Rect| {
                let y = f64::from(rect.top) + rect.height as f64 / 2.0;

                (f64::from(rect.left + rect.width / 2.0), y)
            };
            let spot = |rect: Rect| layout.under(&card, middle(rect));
            assert_eq!(spot(layout.close.unwrap()), Some(UpdateCardSpot::Close));
            assert_eq!(
                spot(layout.link.as_ref().unwrap().1),
                Some(UpdateCardSpot::Link)
            );
            for (index, &rect) in layout.buttons.iter().enumerate() {
                assert_eq!(spot(rect), Some(UpdateCardSpot::Button(index)));
            }
            assert_eq!(layout.under(&card, (100.0, 20.0)), None);
            let right = layout.buttons[1].right();
            assert_eq!(right, WIDTH - PAD);
            let mut disabled = card.clone();
            disabled.buttons[1].disabled = true;
            assert_eq!(layout.under(&disabled, middle(layout.buttons[1])), None);
        });
    }

    #[test]
    fn card_stands_in_the_corner_above_the_status_bar() {
        with_painter(|painter| {
            let card = card(&[]);
            let layout = UpdateCardLayout::new(painter, &card, WINDOW);
            let place = layout.place(painter, (1200.0, 690.0));
            assert_eq!(place.left + place.width, 1200 - 18);
            assert_eq!(place.top + place.height, 690 - 12);
            // Плашка выше окна: её угол с заголовком виден, остальное уходит за край.
            let low_window = (300.0, 50.0);
            let low_layout = UpdateCardLayout::new(painter, &card, low_window);
            assert!(low_layout.size.1 as f32 > low_window.1);
            let narrow = low_layout.place(painter, low_window);
            assert_eq!((narrow.left, narrow.top), (18, 0));
        });
    }
}
