//! Общие элементы интерфейса списком примитивов: поверхности, кнопки, клавиши, строки списков,
//! поле ввода. Состояние - под указателем ли, выбрано ли - говорит владелец области.

mod blame;
mod branches;
mod button;
mod crumbs;
mod empty;
mod field;
mod files;
mod find;
mod finder;
mod form;
mod key_chip;
mod list;
mod markdown;
mod modal;
mod popup;
mod status;
mod surface;
mod table;
mod tabs;
mod viewer;
mod welcome;

pub use branches::{BranchesPlace, Spot as BranchSpot};
pub use button::{CHECK, Fill, Ghost, Solid};
pub use crumbs::{CRUMBS, crumb_spots};
pub use empty::EmptyPlace;
pub use field::{FieldLook, field_at, status_field};
pub use files::{
    HeadPlace, TreeLit, rail_buttons, setup_button, tree_field_at, tree_field_spot, tree_node,
    tree_rows,
};
pub use find::{FindPlace, FindSpot};
pub use finder::{FilesPlace, FinderSpot, GrepPlace, Strip};
pub use form::{FormPlace, FormSpot};
pub use key_chip::{KEY_CHIP, KeyChip};
pub use list::{FOOT, Mark, NOTHING, ROW_BUTTON_ROOM, Row, RowLook, Surface, visible_rows};
pub use markdown::{AsideSpot, Document, Pointed};
pub use modal::ModalPlace;
pub use popup::PopupPlace;
pub use table::TableText;
pub use tabs::{Tab, tab_cross};
pub use viewer::{ViewSpot, zoom_off};
pub use welcome::{Spot as WelcomeSpot, WelcomePlace};

pub use crate::draw::base::kit::{Frame, anchor_by};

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
    use super::*;
    use crate::{
        draw::base::{Canvas, Painter},
        draw::{Raster, Scale},
        keys::{Act, KeyName, Labels, Mods, Stroke},
        theme::Theme,
    };

    pub(in crate::draw) const SIZE: (usize, usize) = (420, 200);

    /// Список рисует точка в точку то же, что `Painter`, во всех масштабах и темах.
    pub(in crate::draw) fn same(
        by: impl Fn(&mut Painter, &mut Canvas, f32),
        list: impl Fn(&mut Pen),
    ) {
        same_in(SIZE, by, list);
    }

    /// То же на холсте `size`.
    pub(in crate::draw) fn same_in(
        size: (usize, usize),
        by: impl Fn(&mut Painter, &mut Canvas, f32),
        list: impl Fn(&mut Pen),
    ) {
        let (width, height) = size;
        let enter = Stroke {
            mods: Mods::NONE,
            key: KeyName::Enter,
        };
        for (ui, theme) in [(1.0, "dark"), (1.5, "light"), (2.0, "dark")] {
            let theme = Theme::named(theme).unwrap();
            let keys = Labels::new([(Act::ListAccept, enter)]);
            let scale = Scale { ui, code: 1.0 };
            let look = Look { theme, scale, keys };
            let mut own = vec![theme.raised; width * height];
            let (mut out, fonts) = (Display::default(), Fonts::new());
            list(&mut Pen {
                out: &mut out,
                look: &look,
                fonts: &fonts,
            });
            Raster::default().draw(&out, (&look, &fonts), &mut own, size);
            let mut theirs = vec![theme.raised; width * height];
            let mut painter = Painter::new();
            painter.set_theme(theme);
            painter.set_keys(look.keys.clone());
            let canvas = &mut crate::draw::base::tests::whole(&mut theirs, width);
            by(&mut painter, canvas, ui);
            assert!(theirs.iter().any(|&pixel| pixel != theme.raised), "пусто");
            let differ = own.iter().zip(&theirs).filter(|(a, b)| a != b).count();
            assert_eq!(differ, 0, "масштаб {ui}");
        }
    }
}
