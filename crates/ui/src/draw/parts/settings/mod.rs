//! Экран настроек посреди окна: затемнение вокруг, слева разделы и файл настроек, справа шапка
//! раздела и его строки или вкладка "Клавиши" (`keys`). То, что под точкой, определяется по той же
//! раскладке, по которой экран нарисован.

pub(crate) mod about;
pub(crate) mod card;
pub(crate) mod connections;
pub(crate) mod font_list;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod row;
mod rules;
pub(crate) mod view;

use super::{GhostButton, Painter};
use crate::{
    draw::{
        FILL_HOVER, FILL_SELECTED, Face, FieldLayout, Fit, FloatingShape, Icon, Item, PixelRect,
        Rect, Size,
        parts::language_list::{LanguageListLayout, LanguageListSpot, LanguageListView},
        parts::settings::{
            font_list::{FontListLayout, FontListView},
            layout::{SettingRowLayout, SettingsColumns, settings_columns},
            rules::RuleLayout,
            view::{
                Body, FOOTER_HEIGHT, NAV_PAD, NAV_ROW, NAV_TOP, RowPart, SettingRow, SettingsPart,
                SettingsView,
            },
        },
        work_counts::{CountedLayout, count_layout},
    },
    text::{UiText, t},
};

/// Что под указателем на экране настроек: часть экрана или поле ввода строки с этим номером.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSpot {
    Spot(SettingsPart),
    Field(usize),
}

/// Раскладка экрана настроек в окне.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsLayout {
    /// Место экрана настроек в окне.
    pub rect: PixelRect,
    /// Окно.
    window: PixelRect,
}

impl SettingsLayout {
    /// Раскладывает экран настроек на его месте `rect` в окне `window`.
    pub fn new(window: PixelRect, rect: PixelRect) -> Self {
        count_layout(CountedLayout::Settings);

        SettingsLayout { rect, window }
    }

    fn rect(&self) -> Rect {
        Rect {
            left: self.rect.left as f32,
            top: self.rect.top as i32,
            width: self.rect.width as f32,
            height: self.rect.height,
        }
    }

    fn columns(&self, painter: &Painter) -> SettingsColumns {
        settings_columns(self.rect.width, painter.style.scale.ui)
    }

    /// Верх подвала с файлом настроек под `section_count` разделами; `None` - в низком окне места ему
    /// нет.
    fn footer_top(&self, painter: &Painter, section_count: usize) -> Option<i32> {
        let top = (self.rect.height as f32 - painter.scaled(FOOTER_HEIGHT)) as i32;
        let sections_height = section_count * painter.style.scale.size(NAV_ROW);
        let sections_bottom = painter.scaled(NAV_TOP) as i32 + sections_height as i32;

        (sections_bottom <= top).then_some(top)
    }

    /// Что под точкой окна `at`; `None` - пустое место экрана настроек.
    pub fn under<A>(
        &self,
        painter: &Painter,
        form: &SettingsView<A>,
        at: (f64, f64),
    ) -> Option<SettingsSpot> {
        if !self.rect().contains(at) {
            return Some(SettingsSpot::Spot(SettingsPart::Outside));
        }
        let at = (at.0 - self.rect.left as f64, at.1 - self.rect.top as f64);
        let ui = painter.style.scale.ui;
        let frame = self.columns(painter);
        let (width, height) = (self.rect.width as f32, self.rect.height);
        let body = frame.body as usize;
        if let Body::Keys(view) = form.body
            && let Some(spot) =
                keys::popup::popup_under(painter, (frame, width, height), view, form.scroll, at)
        {
            return Some(SettingsSpot::Spot(SettingsPart::Keys(spot)));
        }
        if let Some((list, layout)) = self.font_list(painter, form)
            && let Some(spot) = layout.under(painter, list, at)
        {
            return Some(spot);
        }
        if let Some((row, list, layout)) = self.language_list(painter, form)
            && let Some(spot) = layout.under(painter, list, at)
        {
            return Some(match spot {
                LanguageListSpot::Field => SettingsSpot::Field(row),
                spot => SettingsSpot::Spot(SettingsPart::Languages(spot)),
            });
        }
        if self.close_button(painter).contains(at) {
            return Some(SettingsSpot::Spot(SettingsPart::Close));
        }
        if at.1 < body as f64 {
            return Some(SettingsSpot::Spot(SettingsPart::Head));
        }
        if at.0 < f64::from(frame.nav) {
            let footer_top = self.footer_top(painter, form.sections.len());
            if footer_top.is_some_and(|top| at.1 >= f64::from(top)) {
                return Some(SettingsSpot::Spot(SettingsPart::File));
            }
            let row_height = painter.style.scale.size(NAV_ROW);
            let top = (NAV_TOP * ui) as i32;
            let index = ((at.1 - f64::from(top)) / row_height as f64).floor();
            if index >= 0.0 && (index as usize) < form.sections.len() {
                return Some(SettingsSpot::Spot(SettingsPart::Section(index as usize)));
            }
            return None;
        }
        match form.body {
            Body::Rows(rows) => {
                let y = at.1 - body as f64;
                if y >= height.saturating_sub(body) as f64 {
                    return None;
                }
                row::row_spot_at(painter, frame, (rows, form.scroll), (at.0, y))
            }
            Body::About(view) => {
                about::under(painter, frame, (view, form.scroll, width as usize), at)
            }
            Body::Connections(view) => connections::under(painter, frame, (view, form.scroll), at),
            Body::Keys(view) => {
                keys::under(painter, frame, (view, form.scroll), (width, height), at)
            }
        }
    }

    /// Раскрытый список шрифтов и его раскладка, в точках экрана настроек.
    fn font_list<'a, 'b, A>(
        &self,
        painter: &Painter,
        form: &'b SettingsView<'a, A>,
    ) -> Option<(&'b FontListView<'a>, FontListLayout)> {
        let (list, Body::Rows(rows)) = (form.font_list.as_ref()?, &form.body) else {
            return None;
        };
        let frame = self.columns(painter);
        let select = row::control_rect(painter, frame, (rows, form.scroll), list.row)?;
        let select = Rect {
            top: select.top + frame.body as i32,
            ..select
        };
        let area = (self.rect.width as f32, self.rect.height);

        Some((
            list,
            FontListLayout::new(painter, select, area, list.fonts.len()),
        ))
    }

    /// Сколько строк списка шрифтов видно сразу.
    pub fn font_page<A>(&self, painter: &Painter, form: &SettingsView<A>) -> usize {
        self.font_list(painter, form)
            .map_or(1, |(_, layout)| layout.page)
    }

    /// Список языков, раскрытый у правила: строка правила, сам список и его раскладка в точках экрана
    /// настроек.
    fn language_list<'a, 'b, A>(
        &self,
        painter: &Painter,
        form: &'b SettingsView<'a, A>,
    ) -> Option<(usize, &'b LanguageListView<'a>, LanguageListLayout)> {
        let (row, part, list) = form.languages.as_ref()?;
        let select = self.rule(painter, form, *row)?.part(*part)?;
        let area = (self.rect.width as f32, self.rect.height);
        let layout = LanguageListLayout::near(painter, select, area, list.rows.len());

        Some((*row, list, layout))
    }

    /// Сколько строк списка языков видно сразу.
    pub fn language_page<A>(&self, painter: &Painter, form: &SettingsView<A>) -> usize {
        self.language_list(painter, form)
            .map_or(1, |(.., layout)| layout.page)
    }

    /// Раскладка правила в строке `row`, в точках экрана настроек.
    fn rule<A>(&self, painter: &Painter, form: &SettingsView<A>, row: usize) -> Option<RuleLayout> {
        let Body::Rows(rows) = &form.body else {
            return None;
        };
        let frame = self.columns(painter);
        let scroll = form.scroll - frame.body.trunc();

        row::rule_layout(painter, frame, (rows, scroll), row)
    }

    /// Место части `part` правила в строке `row`, в точках окна.
    pub fn rule_part<A>(
        &self,
        painter: &Painter,
        form: &SettingsView<A>,
        (row, part): (usize, RowPart),
    ) -> Option<Rect> {
        let rect = self.rule(painter, form, row)?.part(part)?;

        Some(Rect {
            left: rect.left + self.rect.left as f32,
            top: rect.top + self.rect.top as i32,
            ..rect
        })
    }

    /// Место поля списка шрифтов, поля строки `index` раздела "Подключения" или поля поиска вкладки "Клавиши", в точках
    /// окна.
    pub fn field<A>(
        &self,
        painter: &Painter,
        form: &SettingsView<A>,
        index: usize,
    ) -> Option<FieldLayout> {
        let frame = self.columns(painter);
        let layout = match form.body {
            Body::Rows(_) => match (self.font_list(painter, form), form.languages.is_some()) {
                (Some((_, layout)), _) => layout.field(painter),
                (None, true) => self.language_list(painter, form)?.2.field(painter),
                (None, false) => self.rule(painter, form, index)?.field(painter),
            },
            Body::About(_) => return None,
            Body::Connections(view) => {
                connections::field(painter, frame, (view, form.scroll), index)?
            }
            Body::Keys(view) => keys::search_field(painter, frame, view),
        };

        Some(layout.translated(self.rect.left as f32, self.rect.top as i32))
    }

    /// Кнопка закрытия в шапке, в точках экрана настроек.
    fn close_button(&self, painter: &Painter) -> Rect {
        let body = self.columns(painter).body as usize;
        let button_side = painter.scaled(24.0);

        Rect {
            left: self.rect.width as f32 - painter.scaled(8.0) - button_side,
            top: (body as i32 - button_side as i32) / 2,
            width: button_side,
            height: button_side as usize,
        }
    }

    /// Рисует экран настроек `form` и затемнение вокруг; `hovered` - что под указателем.
    pub fn paint<A>(
        &self,
        painter: &mut Painter,
        form: &SettingsView<A>,
        hovered: Option<SettingsSpot>,
    ) {
        let rect = self.rect();
        painter.part(self.window, |painter| {
            let rect_in_window = Rect {
                left: rect.left - self.window.left as f32,
                top: rect.top - self.window.top as i32,
                ..rect
            };
            painter.out.push(Item::Scrim(None));
            let theme = &painter.style.theme;
            let (edges, top, height) = (
                (rect_in_window.left, rect_in_window.right()),
                rect_in_window.top,
                rect_in_window.height,
            );
            painter.out.push(Item::Shadow {
                edges,
                top,
                height,
                shape: FloatingShape::Dialog,
            });
            let border = painter.style.scale.size(1.0);
            let outer_edges = (edges.0 - border as f32, edges.1 + border as f32);
            let radius = FloatingShape::Dialog.radius() * painter.style.scale.ui + border as f32;
            let outer_rows = (top - border as i32, height + 2 * border);
            painter
                .out
                .round(outer_edges, outer_rows, radius, theme.strong);
        });
        let area = self.rect;
        painter.part(area, |painter| self.paint_content(painter, form, hovered));
    }

    /// Рисует содержимое экрана настроек, отсчитывая места от его угла.
    fn paint_content<A>(
        &self,
        painter: &mut Painter,
        form: &SettingsView<A>,
        hovered: Option<SettingsSpot>,
    ) {
        let theme = painter.style.theme;
        let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
        let (width, height) = (self.rect.width, self.rect.height);
        let frame = self.columns(painter);
        let hovered_part = match hovered {
            Some(SettingsSpot::Spot(spot)) => Some(spot),
            _ => None,
        };
        let radius = FloatingShape::Dialog.radius() * ui;
        painter
            .out
            .round((0.0, width as f32), (0, height), radius, theme.chrome);
        let background_left = (frame.nav - radius).max(0.0);
        painter.out.round(
            (background_left, width as f32),
            (0, height),
            radius,
            theme.background,
        );
        painter
            .out
            .fill((background_left, frame.nav), 0, height, theme.chrome);
        let padding = NAV_PAD * ui;
        let nav_right = frame.nav - 4.0 * ui;
        let title_row = (
            (padding + 6.0 * ui, nav_right),
            (8.0 * ui) as i32,
            scale.size(20.0),
        );
        let title = (Face::Title, t(UiText::Settings));
        painter.write_row(title, title_row, Fit::CutEnd, theme.text);
        let row_height = scale.size(NAV_ROW);
        for (index, &name) in form.sections.iter().enumerate() {
            let row_top = (NAV_TOP * ui) as i32 + (index * row_height) as i32;
            // В низком окне разделы, которым нет места, пропадают.
            if row_top + row_height as i32 > height as i32 {
                break;
            }
            let row_edges = (padding - 6.0 * ui, frame.nav - padding + 6.0 * ui);
            let is_chosen = index == form.section;
            let fill = match () {
                _ if is_chosen => Some(painter.style.on_chrome(FILL_SELECTED)),
                _ if hovered_part == Some(SettingsPart::Section(index)) => {
                    Some(painter.style.on_chrome(FILL_HOVER))
                }
                _ => None,
            };
            if let Some(fill) = fill {
                painter
                    .out
                    .round(row_edges, (row_top, row_height), 4.0 * ui, fill);
            }
            let (face, color) = match is_chosen {
                true => (Face::Strong, theme.text),
                false => (Face::Body, theme.muted),
            };
            let row = ((padding + 2.0 * ui, nav_right), row_top, row_height);
            painter.write_row((face, t(name)), row, Fit::CutEnd, color);
        }
        if let Some(top) = self.footer_top(painter, form.sections.len()) {
            let is_hovered = hovered_part == Some(SettingsPart::File);
            paint_footer(painter, (frame.nav, top), form.file, is_hovered);
        }
        painter
            .out
            .fill((frame.nav, frame.nav + ui.max(1.0)), 0, height, theme.hair);

        let body = frame.body as usize;
        match form.body {
            Body::Rows(rows) => {
                let area = PixelRect {
                    left: 0,
                    top: body,
                    width,
                    height: height.saturating_sub(body),
                };
                painter.viewport(area, |painter| {
                    let rows = (rows, form.scroll);
                    row::rows(painter, (frame, area.height), (form, rows), hovered);
                });
            }
            Body::Connections(view) => connections::paint(
                painter,
                frame,
                (view, form.scroll, form.focused(), form.editing),
                (width, height),
                hovered,
            ),
            Body::About(view) => about::paint(
                painter,
                frame,
                (view, form.scroll, form.focused()),
                (width, height),
                hovered,
            ),
            Body::Keys(view) => keys::paint(
                painter,
                frame,
                (view, form.scroll),
                (width, height),
                hovered,
            ),
        }
        painter.out.fill(
            (frame.nav, width as f32),
            body as i32 - scale.size(1.0) as i32,
            scale.size(1.0),
            theme.hair,
        );
        let name = form.sections.get(form.section).map_or("", |&name| t(name));
        let title_left = frame.nav + 16.0 * ui;
        let title_right = self.close_button(painter).left - 8.0 * ui;
        let row_of = |left| ((left, title_right), 0, body);
        let title = (Face::Title, name);
        let title_width = painter.write_row(title, row_of(title_left), Fit::CutEnd, theme.text);
        if !matches!(form.body, Body::About(_)) {
            let note = (Face::Caption, t(UiText::AppliedAtOnce));
            let note_row = row_of(title_left + title_width + 8.0 * ui);
            painter.write_row(note, note_row, Fit::CutEnd, theme.dim);
        }
        let ghost = GhostButton {
            rect: self.close_button(painter),
            radius: 6.0,
            surface: theme.background,
            hovered: hovered_part == Some(SettingsPart::Close),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.dim), ghost);
        if let Body::Keys(view) = form.body {
            let size = (width, height);
            keys::paint_record_popup(painter, frame, (view, form.scroll), size, hovered);
        }
        if let Some((list, layout)) = self.font_list(painter, form) {
            layout.paint(painter, list, hovered_part);
        }
        if let Some((row, list, layout)) = self.language_list(painter, form) {
            let spot = match hovered {
                Some(SettingsSpot::Field(it)) if it == row => Some(LanguageListSpot::Field),
                Some(SettingsSpot::Spot(SettingsPart::Languages(spot))) => Some(spot),
                _ => None,
            };
            layout.paint(painter, list, spot);
        }
    }
}

/// Непрозрачность рамки поверх фона: у группы строк, карточки и выбранного сегмента.
const BORDER_ALPHA: u32 = 0x26;

/// Строки раздела и на сколько они прокручены.
type Rows<'a, A> = (&'a [SettingRow<A>], f32);

/// Видна ли строка `layout`, если колонка высотой `height` прокручена на `scroll_top`.
fn is_visible(layout: &SettingRowLayout, scroll_top: f32, height: usize) -> bool {
    let top = layout.top - scroll_top;

    top + layout.height >= 0.0 && top <= height as f32
}

/// Сдвигает место на `(x, y)`.
trait Translate {
    fn translated(self, x: f32, y: i32) -> Self;
}

impl Translate for FieldLayout {
    fn translated(mut self, x: f32, y: i32) -> Self {
        self.rect.left += x;
        self.rect.top += y;
        self.text.0 += x;

        self
    }
}

/// Рисует подвал колонки разделов шириной `width` с верхом `top`: файл, в котором лежат настройки.
fn paint_footer(painter: &mut Painter, (width, top): (f32, i32), file: &str, is_hovered: bool) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    painter
        .out
        .fill((0.0, width), top, scale.size(1.0), theme.hair);
    let padding = painter.scaled(NAV_PAD);
    let left = padding + painter.scaled(4.0);
    let caption_top = top + painter.scaled(12.0) as i32;
    let right = width - painter.scaled(4.0);
    let caption = (Face::Caption, t(UiText::StoredInFile));
    let caption_row = ((left, right), caption_top, scale.line(Face::Caption));
    painter.write_row(caption, caption_row, Fit::CutEnd, theme.dim);
    let path_top = caption_top + scale.size(22.0) as i32;
    let color = match is_hovered {
        true => theme.text,
        false => theme.muted,
    };
    let path_right = left + width - 2.0 * padding - painter.scaled(28.0);
    let path_row = ((left, path_right), path_top, scale.line(Face::Mono));
    let path_width = painter.write_row((Face::Mono, file), path_row, Fit::CutStart, color);
    let icon_top = scale.icon_top(Size::S16, path_top, scale.line(Face::Mono));
    let icon_left = left + path_width + painter.scaled(8.0);
    let icon_place = (icon_left, icon_top);
    (painter.out).icon(Icon::External, Size::S16, icon_place, color);
}
