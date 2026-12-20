//! Общие элементы интерфейса списком примитивов: поверхности, кнопки, клавиши, строки списков,
//! поле ввода. Состояние - под указателем ли, выбрано ли - говорит владелец области.

pub(crate) mod blame;
pub(crate) mod branches;
pub(crate) mod button;
pub(crate) mod crumbs;
pub(crate) mod empty;
pub(crate) mod field;
pub(crate) mod files;
pub(crate) mod find;
pub(crate) mod finder;
pub(crate) mod form;
pub(crate) mod key_chip;
pub(crate) mod list;
pub(crate) mod markdown;
pub(crate) mod modal;
pub(crate) mod popup;
pub(crate) mod status;
pub(crate) mod surface;
pub(crate) mod table;
pub(crate) mod tabs;
pub(crate) mod viewer;
pub(crate) mod welcome;

pub use crate::draw::float::anchor_by;
pub use branches::{BranchLine, BranchesPlace, BranchesView, Spot as BranchSpot};
pub use button::{CHECK, Fill, Ghost, Solid};
pub use crumbs::{CRUMBS, crumb_spots};
pub use empty::EmptyPlace;
pub use field::{FieldLook, FieldSpot, Frame, Input, field_at, status_field};
pub use files::tree::{
    Head, HeadSpot, Names, TreeEdit, TreeMarks, flag_of, footer_height, name_color, row_height,
};
pub use files::{
    HeadPlace, TreeLit, rail_buttons, setup_button, tree_field_at, tree_field_spot, tree_node,
    tree_rows,
};
pub use find::{FindPlace, FindSpot, FindView};
pub use finder::grep::{GrepRow, GrepView, grep_rows};
pub use finder::{FileRow, FilesPlace, FilesView, FinderSpot, GrepPlace, Strip, files_rows};
pub use form::card::{style_cards, theme_cards};
pub use form::keys::popup::{KeyPopup, Verdict, VerdictTone};
pub use form::keys::view::{
    KeyChipView, KeyLine, KeyRow, KeySearch, KeySpot, KeysView, keys_extent, keys_span,
};
pub use form::layout::form_area;
pub use form::view::{
    Body, Card, Control, Field, Form, Part, ROW as FORM_ROW, Spot, form_extent, form_span,
};
pub use form::{FormPlace, FormSpot};
pub use key_chip::{ChipLook, KEY_CHIP, KeyChip};
pub use list::{FOOT, Mark, NOTHING, ROW_BUTTON_ROOM, Row, RowLook, Surface, visible_rows};
pub use markdown::select::MarkdownSpot;
pub use markdown::{AsideSpot, Document, Pointed};
pub use modal::{Check, Dialog, Focus, ModalPlace, ModalSpot, Role};
pub use popup::PopupPlace;
pub use popup::view::{POPUP_ROWS, PopRow, PopupKind, PopupSpot, PopupView, Sign};
pub use status::{Job, STATUS, Status, Tone};
pub use table::TableText;
pub use tabs::{
    TAB_ROWS, Tab, tab_cross, tab_places, tab_row_top, tab_slot, tab_spread, tab_width,
};
pub use viewer::archive::{ArchiveSheet, archive_rows};
pub use viewer::image::{ImageView, Zoom, fit_zoom};
pub use viewer::pdf::{PdfPages, PdfStrip};
pub use viewer::{Notice, ViewBar, ViewSpot, zoom_off};
pub use welcome::{Spot as WelcomeSpot, WelcomePlace};

use super::{Display, Face, Fonts, Icon, Item, Look, Size};

/// Куда рисуют, под какой вид и чем мерят.
pub struct Pen<'a> {
    pub out: &'a mut Display,
    pub look: &'a Look,
    pub fonts: &'a Fonts,
}

impl Pen<'_> {
    /// Нарисованное `draw` - внутри `area` этой области.
    pub fn part(&mut self, area: super::Area, draw: impl FnOnce(&mut Pen)) {
        let (look, fonts) = (self.look, self.fonts);
        self.out
            .part(area, |out| draw(&mut Pen { out, look, fonts }));
    }

    pub fn width(&self, face: Face, text: &str) -> f32 {
        self.fonts.width(face, text, self.look.scale)
    }

    /// Подпись `text` от точки `at`, верха строки начертания; возвращает её ширину.
    pub fn write(&mut self, face: Face, text: &str, at: (f32, i32), color: u32) -> f32 {
        let line = self.fonts.lay(face, text, self.look.scale);
        self.out.text(&line, at, color);

        line.width()
    }

    /// Волна замечаний под текстом от края до края над нижним краем `bottom`: ошибка - красная,
    /// предупреждение - жёлтая.
    pub fn wave(&mut self, edges: (f32, f32), bottom: i32, error: bool) {
        let theme = &self.look.theme;
        let color = if error { theme.error } else { theme.warning };
        self.out.push(Item::Wave {
            edges,
            bottom,
            color,
        });
    }

    /// Значок посередине полосы с верхом `top` и высотой `height`.
    pub fn icon(
        &mut self,
        icon: Icon,
        size: Size,
        (x, top, height): (f32, i32, usize),
        color: u32,
    ) {
        let at = (x, self.look.scale.icon_top(size, top, height));
        self.out.icon(icon, size, at, color);
    }

    /// Скруглённый прямоугольник цвета `fill` в кольце толщиной `ring` цвета `edge`.
    pub fn ringed(
        &mut self,
        (left, right): (f32, f32),
        (top, height): (i32, usize),
        (radius, ring): (f32, f32),
        (edge, fill): (u32, u32),
    ) {
        self.out.round((left, right), (top, height), radius, edge);
        let inner = (top + ring as i32, height.saturating_sub(2 * ring as usize));
        let radius = (radius - ring).max(0.0);
        self.out
            .round((left + ring, right - ring), inner, radius, fill);
    }

    /// Величина `size` при масштабе 1 в пикселях, дробная.
    fn ui(&self, size: f32) -> f32 {
        size * self.look.scale.ui
    }
}

#[cfg(test)]
pub(super) mod tests {

    pub(in crate::draw) const SIZE: (usize, usize) = (420, 200);
}
