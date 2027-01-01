//! Раздел "О программе" экрана настроек: значок и версия редактора, строка обновления и строки со
//! ссылками и переключателем. Размеры - по макету.

use super::{RowPart, SettingsPart, SettingsSpot, layout::SettingsColumns, view::COLUMN};
use crate::{
    draw::{
        Face, Fit, Item, PixelRect, Rect, Size,
        parts::{
            Painter,
            settings::layout::settings_columns,
            update::{BUTTON, UpdateButton, UpdateTone},
        },
    },
    picture::{Picture, shrink},
};

/// Размеры при масштабе 1: поля раздела, значок и промежуток после него, строки имени и версии.
const PAD: f32 = 28.0;
const LOGO: f32 = 56.0;
const LOGO_GAP: f32 = 16.0;
const NAME_LINE: f32 = 26.0;
const VERSION_LINE: f32 = 20.0;
/// Строка обновления: промежутки над и под ней, высота, поля, скругление, промежуток между
/// значком, текстом и ссылкой.
const STATUS_GAP: f32 = 24.0;
const STATUS: f32 = 56.0;
const STATUS_PAD: f32 = 14.0;
const STATUS_RADIUS: f32 = 8.0;
const STATUS_ITEM_GAP: f32 = 10.0;
/// Строка раздела вместе с чертой над ней, строка подписи и пояснения, промежуток между ними.
const ROW: f32 = 57.0;
const LABEL_LINE: f32 = 18.0;
const CAPTION_LINE: f32 = 16.0;
const CAPTION_GAP: f32 = 2.0;
/// Переключатель: ширина, высота, ручка.
const SWITCH: (f32, f32) = (34.0, 20.0);
const KNOB: f32 = 16.0;

/// Чем управляет строка раздела.
#[derive(Clone, Debug, PartialEq)]
pub enum AboutControl {
    Toggle(bool),
    Link(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AboutRow {
    pub label: String,
    pub caption: String,
    pub control: AboutControl,
}

/// Строка обновления: что с ним, ссылка рядом и кнопка справа.
#[derive(Clone, Debug, PartialEq)]
pub struct AboutStatus {
    pub tone: UpdateTone,
    pub text: String,
    pub link: Option<&'static str>,
    pub button: Option<UpdateButton<'static>>,
}

/// Что показывает раздел. Строка номер ноль - обновление, за ней `rows`.
#[derive(Clone, Debug)]
pub struct AboutView {
    pub name: &'static str,
    pub version: String,
    pub logo: Option<std::sync::Arc<Picture>>,
    pub status: AboutStatus,
    pub rows: Vec<AboutRow>,
}

/// Места частей раздела от верха содержимого.
struct AboutLayout {
    left: f32,
    right: f32,
    status: Rect,
    /// Есть, если помещается до кнопки.
    link: Option<Rect>,
    button: Option<Rect>,
    /// Верх первой строки после строки обновления и высота каждой.
    rows_top: i32,
    row_height: usize,
}

impl AboutLayout {
    fn new(painter: &Painter, frame: SettingsColumns, width: usize, view: &AboutView) -> Self {
        let scale = painter.style.scale;
        let left = frame.nav + painter.scaled(PAD);
        let right = (width as f32 - painter.scaled(PAD)).min(left + painter.scaled(COLUMN));
        let status = Rect {
            left,
            top: status_top(scale.ui) as i32,
            width: (right - left).max(0.0),
            height: scale.size(STATUS),
        };
        let button = view.status.button.map(|button| {
            let width = painter.update_button_width(button.label);

            Rect {
                left: status.right() - painter.scaled(STATUS_PAD) - width,
                top: status.top + (status.height as i32 - scale.size(BUTTON) as i32) / 2,
                width,
                height: scale.size(BUTTON),
            }
        });
        let text_left = left + painter.scaled(STATUS_PAD + STATUS_ITEM_GAP) + scale.icon(Size::S16);
        let link = view.status.link.map(|label| Rect {
            left: text_left
                + painter.width(Face::Body, &view.status.text)
                + painter.scaled(STATUS_ITEM_GAP),
            width: painter.link_width(Face::Body, label),
            ..status
        });
        let link_right = button.map_or(status.right(), |button| button.left);
        let link = link.filter(|link| link.right() <= link_right);

        AboutLayout {
            left,
            right,
            status,
            link,
            button,
            rows_top: rows_top(scale.ui) as i32,
            row_height: scale.size(ROW),
        }
    }

    /// Место строки `index` из `AboutView::rows`.
    fn row(&self, index: usize) -> Rect {
        Rect {
            left: self.left,
            top: self.rows_top + (index * self.row_height) as i32,
            width: self.right - self.left,
            height: self.row_height,
        }
    }
}

fn status_top(ui: f32) -> f32 {
    (PAD + LOGO + STATUS_GAP) * ui
}

fn rows_top(ui: f32) -> f32 {
    status_top(ui) + (STATUS + STATUS_GAP) * ui
}

/// Высота содержимого раздела с `row_count` строками после строки обновления и видимой его части.
pub fn about_extent(ui: f32, row_count: usize, rect: PixelRect) -> (f32, f32) {
    let frame = settings_columns(rect.width, ui);

    (
        rows_top(ui) + (row_count as f32 * ROW + PAD) * ui,
        rect.height as f32 - frame.body,
    )
}

/// Какой отрезок раздела виден, когда выбрана строка `index`; у строки обновления - с самого верха.
pub fn about_span(ui: f32, index: usize) -> (f32, f32) {
    match index.checked_sub(1) {
        None => (0.0, rows_top(ui)),
        Some(row) => {
            let top = rows_top(ui) + row as f32 * ROW * ui;

            (top, top + ROW * ui)
        }
    }
}

/// Что под точкой `at` от угла экрана настроек.
pub(super) fn under(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll, width): (&AboutView, f32, usize),
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let layout = AboutLayout::new(painter, frame, width, view);
    let at = (
        at.0,
        at.1 - f64::from(frame.body.trunc()) + f64::from(scroll),
    );
    let row_spot = |index, part| Some(SettingsSpot::Spot(SettingsPart::Row(index, part)));
    if let Some(button) = view.status.button
        && layout.button.is_some_and(|rect| rect.contains(at))
    {
        return match button.disabled {
            true => None,
            false => row_spot(0, None),
        };
    }
    if layout.link.is_some_and(|link| link.contains(at)) {
        return row_spot(0, Some(RowPart::Link));
    }

    (0..view.rows.len())
        .find(|&index| layout.row(index).contains(at))
        .and_then(|index| row_spot(index + 1, None))
}

/// Рисует раздел в месте размером `size`, прокрученный на `scroll`; `focused` - выбранная строка с
/// видимым кольцом фокуса.
pub(super) fn paint(
    painter: &mut Painter,
    frame: SettingsColumns,
    (view, scroll, focused): (&AboutView, f32, Option<usize>),
    (width, height): (usize, usize),
    hovered: Option<SettingsSpot>,
) {
    let body = frame.body as usize;
    let area = PixelRect {
        left: 0,
        top: body,
        width,
        height: height.saturating_sub(body),
    };
    painter.viewport(area, |painter| {
        let layout = AboutLayout::new(painter, frame, width, view);
        let shift = -(scroll as i32);
        paint_head(painter, view, (layout.left, layout.right), shift);
        let hovered_row = match hovered {
            Some(SettingsSpot::Spot(SettingsPart::Row(row, part))) => Some((row, part)),
            _ => None,
        };
        paint_status(
            painter,
            view,
            &layout,
            shift,
            (focused == Some(0), hovered_row),
        );
        for (index, row) in view.rows.iter().enumerate() {
            let rect = shifted_rect(layout.row(index), shift);
            let is_hovered = hovered_row == Some((index + 1, None));
            paint_row(painter, row, rect, (focused == Some(index + 1), is_hovered));
        }
    });
}

fn shifted_rect(rect: Rect, shift: i32) -> Rect {
    Rect {
        top: rect.top + shift,
        ..rect
    }
}

/// Рисует значок, имя и версию.
fn paint_head(painter: &mut Painter, view: &AboutView, (left, right): (f32, f32), shift: i32) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let top = scale.size(PAD) as i32 + shift;
    let logo_side = scale.size(LOGO);
    if let Some(logo) = &view.logo {
        painter.out.push(Item::Picture {
            pixels: shrink(logo, (logo_side, logo_side)).into(),
            width: logo_side,
            at: (left as usize, top),
        });
    }
    let text_left = left + painter.scaled(LOGO + LOGO_GAP);
    let (name_height, version_height) = (scale.size(NAME_LINE), scale.size(VERSION_LINE));
    let name_top = top + (logo_side as i32 - (name_height + version_height) as i32) / 2;
    let name_row = ((text_left, right), name_top, name_height);
    painter.write_row(
        (Face::Product, view.name),
        name_row,
        Fit::CutEnd,
        theme.text,
    );
    let version_top = name_top + name_height as i32;
    let version_row = ((text_left, right), version_top, version_height);
    let version = (Face::Body, &*view.version);
    painter.write_row(version, version_row, Fit::CutEnd, theme.muted);
}

/// Рисует строку обновления. `hovered` - строка и часть под указателем.
fn paint_status(
    painter: &mut Painter,
    view: &AboutView,
    layout: &AboutLayout,
    shift: i32,
    (is_selected, hovered): (bool, Option<(usize, Option<RowPart>)>),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let rect = shifted_rect(layout.status, shift);
    painter.out.round(
        (rect.left, rect.right()),
        (rect.top, rect.height),
        painter.scaled(STATUS_RADIUS),
        theme.hover,
    );
    let status = &view.status;
    let (icon, icon_color) = status.tone.icon(painter);
    let icon_left = rect.left + painter.scaled(STATUS_PAD);
    painter.icon(
        icon,
        Size::S16,
        (icon_left, rect.top, rect.height),
        icon_color,
    );
    let text_left = icon_left + scale.icon(Size::S16) + painter.scaled(STATUS_ITEM_GAP);
    let right = layout.button.map_or(rect.right(), |button| button.left);
    let link_left = (layout.link).map_or(right - painter.scaled(STATUS_PAD), |link| {
        link.left - painter.scaled(STATUS_ITEM_GAP) / 2.0
    });
    let row = ((text_left, link_left), rect.top, rect.height);
    painter.write_row((Face::Body, &status.text), row, Fit::CutEnd, theme.text);
    if let Some((label, link)) = status.link.zip(layout.link) {
        let is_hovered = hovered == Some((0, Some(RowPart::Link)));
        painter.link(Face::Body, label, shifted_rect(link, shift), is_hovered);
    }
    if let Some((button, button_rect)) = status.button.zip(layout.button) {
        let button_rect = shifted_rect(button_rect, shift);
        if is_selected && !button.disabled {
            painter.focus_ring(button_rect, painter.scaled(6.0), theme.hover);
        }
        painter.update_button(button, button_rect, theme.hover, hovered == Some((0, None)));
    }
}

fn paint_row(
    painter: &mut Painter,
    row: &AboutRow,
    rect: Rect,
    (is_selected, is_hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let line = scale.size(1.0);
    let edges = (rect.left, rect.right());
    painter.out.fill(edges, rect.top, line, theme.hair);
    let (content_top, content_height) = (rect.top + line as i32, rect.height - line);
    let (label_height, caption_height) = (scale.size(LABEL_LINE), scale.size(CAPTION_LINE));
    let gap = scale.size(CAPTION_GAP);
    let text_height = label_height + gap + caption_height;
    let label_top = content_top + (content_height as i32 - text_height as i32) / 2;
    let control_width = match &row.control {
        AboutControl::Toggle(_) => painter.scaled(SWITCH.0),
        AboutControl::Link(label) => (painter.link_width(Face::Body, label)).min(rect.width / 2.0),
    };
    let control_left = rect.right() - control_width;
    let edges = (rect.left, control_left - painter.scaled(24.0));
    let label_row = (edges, label_top, scale.line(Face::Body));
    painter.write_row((Face::Body, &row.label), label_row, Fit::CutEnd, theme.text);
    let caption_top = label_top + (label_height + gap) as i32;
    let caption_row = (edges, caption_top, scale.line(Face::Caption));
    painter.write_row(
        (Face::Caption, &row.caption),
        caption_row,
        Fit::CutEnd,
        theme.dim,
    );
    match &row.control {
        AboutControl::Link(label) => {
            let link = Rect {
                left: control_left,
                top: content_top,
                width: control_width,
                height: content_height,
            };
            if is_selected {
                let ring = Rect {
                    top: scale.centered(Face::Body, content_top, content_height),
                    height: scale.line(Face::Body),
                    ..link
                };
                painter.focus_ring(ring, painter.scaled(4.0), theme.background);
                painter.out.fill(
                    (ring.left, ring.right()),
                    ring.top,
                    ring.height,
                    theme.background,
                );
            }
            painter.link(Face::Body, label, link, is_hovered);
        }
        AboutControl::Toggle(is_on) => {
            let height = scale.size(SWITCH.1);
            let switch = Rect {
                left: control_left,
                top: content_top + (content_height as i32 - height as i32) / 2,
                width: control_width,
                height,
            };
            paint_switch(painter, *is_on, switch, (is_selected, is_hovered));
        }
    }
}

fn paint_switch(
    painter: &mut Painter,
    is_on: bool,
    rect: Rect,
    (is_selected, is_hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let radius = rect.height as f32 / 2.0;
    if is_selected {
        painter.focus_ring(rect, radius, theme.background);
    }
    painter.switch(rect, scale.size(KNOB), (is_on, is_hovered));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    const SIZE: PixelRect = PixelRect {
        left: 0,
        top: 0,
        width: 900,
        height: 480,
    };

    fn view() -> AboutView {
        let row = |control| AboutRow {
            label: "строка".into(),
            caption: "пояснение".into(),
            control,
        };

        AboutView {
            name: "PepeCode",
            version: "Версия 1.0.0".into(),
            logo: None,
            status: AboutStatus {
                tone: UpdateTone::News,
                text: "Вышла версия 1.0.1".into(),
                link: Some("Что нового"),
                button: Some(UpdateButton::primary("Обновить")),
            },
            rows: vec![
                row(AboutControl::Toggle(true)),
                row(AboutControl::Link("Открыть".into())),
            ],
        }
    }

    /// Места - из макета: поля 28, значок 56, строка обновления 56 через 24, строки по 57.
    #[test]
    fn parts_are_found_by_a_point() {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let frame = settings_columns(SIZE.width, 1.0);
        let view = view();
        let layout = AboutLayout::new(&painter, frame, SIZE.width, &view);
        assert_eq!((layout.status.top, layout.status.height), (108, 56));
        assert_eq!((layout.rows_top, layout.row(1).top), (188, 245));
        assert_eq!(layout.left, frame.nav + 28.0);
        assert_eq!(layout.right, 900.0 - 28.0);
        let spot_at = |x: f32, y: f32, scroll: f32| {
            let at = (f64::from(x), f64::from(frame.body + y));

            under(&painter, frame, (&view, scroll, SIZE.width), at)
        };
        let row = |index, part| Some(SettingsSpot::Spot(SettingsPart::Row(index, part)));
        let button = layout.button.unwrap();
        assert_eq!(spot_at(button.left + 5.0, 136.0, 0.0), row(0, None));
        let link = layout.link.unwrap();
        assert_eq!(
            spot_at(link.left + 5.0, 136.0, 0.0),
            row(0, Some(RowPart::Link))
        );
        assert_eq!(spot_at(layout.left + 5.0, 136.0, 0.0), None);
        assert_eq!(spot_at(layout.left + 5.0, 189.0, 0.0), row(1, None));
        assert_eq!(spot_at(layout.left + 5.0, 189.0, 57.0), row(2, None));
        assert_eq!(spot_at(layout.left + 5.0, 310.0, 0.0), None);
        let mut busy = view.clone();
        busy.status.button = busy.status.button.map(|button| UpdateButton {
            disabled: true,
            ..button
        });
        let at = (f64::from(button.left + 5.0), f64::from(frame.body + 136.0));
        assert_eq!(under(&painter, frame, (&busy, 0.0, SIZE.width), at), None);
    }

    /// Ссылка, которой не хватило места, не нажимается: кнопка на её месте остаётся кнопкой.
    #[test]
    fn link_without_room_does_not_take_the_button() {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let view = view();
        let width = (300..SIZE.width)
            .rev()
            .find(|&width| {
                let frame = settings_columns(width, 1.0);

                AboutLayout::new(&painter, frame, width, &view)
                    .link
                    .is_none()
            })
            .unwrap();
        let frame = settings_columns(width, 1.0);
        let layout = AboutLayout::new(&painter, frame, width, &view);
        let button = layout.button.unwrap();
        for x in [button.left + 1.0, button.right() - 1.0] {
            let at = (f64::from(x), f64::from(frame.body + 136.0));
            let spot = under(&painter, frame, (&view, 0.0, width), at);
            assert_eq!(spot, Some(SettingsSpot::Spot(SettingsPart::Row(0, None))));
        }
    }

    #[test]
    fn extent_holds_every_row() {
        let (total_height, visible_height) = about_extent(1.0, 3, SIZE);
        assert_eq!(total_height, 188.0 + 3.0 * 57.0 + 28.0);
        assert_eq!(visible_height, 480.0 - 36.0);
        assert_eq!(about_span(1.0, 0), (0.0, 188.0));
        assert_eq!(about_span(1.0, 3), (188.0 + 114.0, 188.0 + 171.0));
    }

    /// Прокрученный за верх логотип рисуется частью, а не пропадает целиком.
    #[test]
    fn logo_scrolled_past_the_top_is_cut() {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let logo = Picture {
            width: 4,
            height: 4,
            pixels: vec![0xff_ffffff; 16],
            frames: Vec::new(),
        };
        let view = AboutView {
            logo: Some(logo.into()),
            ..view()
        };
        let mut painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let frame = settings_columns(SIZE.width, 1.0);
        let size = (SIZE.width, SIZE.height);
        paint(&mut painter, frame, (&view, PAD + 10.0, None), size, None);
        let top = out.items().iter().find_map(|item| match item {
            Item::Picture { at, .. } => Some(at.1),
            _ => None,
        });
        assert_eq!(top, Some(-10));
    }
}
