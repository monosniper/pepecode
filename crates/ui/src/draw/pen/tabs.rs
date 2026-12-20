//! Ряды вкладок: сами вкладки, знак закрытия или точка правок, протягиваемая вкладка.

use std::path::Path;

use super::Pen;
use crate::{
    draw::base::{
        FILL_HOVER, Names, Rect, blend,
        editor::tabs::{CLOSE, TAB_LEFT, TAB_RIGHT},
        files::tree::GAP,
        name_color,
    },
    draw::{Area, Elevation, Face, Icon, Item, Size},
};

/// Вкладка на своём месте в полосе.
#[derive(Clone, Copy, Debug)]
pub struct Tab<'a> {
    /// Имя файла.
    pub name: &'a str,
    pub rect: Rect,
    /// Есть несохранённые правки.
    pub dirty: bool,
    /// Файл не из проекта.
    pub outside: bool,
    /// Путь файла и чем красить имена; без них - только чужой проекту файл.
    pub tint: Option<(&'a Path, Names<'a>)>,
    /// Замечания к файлу: есть ли среди них ошибка.
    pub flagged: Option<bool>,
    /// Показана в своей панели.
    pub shown: bool,
    /// Под указателем.
    pub lit: bool,
    /// Указатель на знаке закрытия.
    pub closing: bool,
}

/// Место знака закрытия вкладки `rect`: оно нажимается целиком, до её правого края.
pub fn tab_cross(rect: Rect, ui: f32) -> Rect {
    let left = rect.right() - (CLOSE + TAB_RIGHT) * ui;

    Rect {
        left,
        width: rect.right() - left,
        ..rect
    }
}

impl Pen<'_> {
    /// Полоса `area` с вкладками `tabs`: показанная - на цвете листа с чертой над ней, яркой, пока
    /// клавиши у редактора (`focused`); в нижнем ряду она срастается с листом.
    pub fn tabs(&mut self, area: Area, tabs: &[Tab], focused: bool) {
        let (look, height) = (self.look, area.height as i32);
        let theme = &look.theme;
        self.out
            .fill((0.0, area.width as f32), 0, area.height, theme.chrome);
        let mut sheet = None;
        for tab in tabs {
            let Rect {
                top, height: tall, ..
            } = tab.rect;
            let edges = (tab.rect.left, tab.rect.right());
            // Нижний видимый ряд: скругление только сверху, низ уходит за край полосы.
            let low = top + tall as i32 >= height;
            let mut under = |radius: f32, color| {
                let radius = self.ui(radius);
                let reach = if low { tall + radius as usize } else { tall };
                self.out.round(edges, (top, reach), radius, color);
            };
            let color = if tab.shown {
                under(if low { 10.0 } else { 6.0 }, theme.background);
                sheet = Some((edges, top, low));

                theme.text
            } else if tab.lit {
                under(6.0, look.on_frame(FILL_HOVER));

                theme.text
            } else {
                theme.muted
            };
            self.tab_label(*tab, color);
        }
        let Some(((left, right), top, low)) = sheet else {
            return;
        };
        if low {
            let radius = self.ui(6.0);
            let bottom = height as f32 - radius;
            for (x, across) in [(left - radius, 1.0), (right + radius, -1.0)] {
                self.out.push(Item::Fillet {
                    center: (x, bottom),
                    radius,
                    toward: (across, 1.0),
                    color: theme.background,
                });
            }
        }
        let line = if focused { theme.accent } else { theme.dim };
        let inset = self.ui(8.0);
        let thick = look.scale.size(2.0);
        self.out
            .fill((left + inset, right - inset), top, thick, line);
    }

    /// Протягиваемая вкладка: над всем окном, с тенью.
    pub fn tab_ghost(&mut self, tab: Tab) {
        let theme = &self.look.theme;
        let Rect { top, height, .. } = tab.rect;
        let edges = (tab.rect.left, tab.rect.right());
        let lift = Elevation::Low;
        self.out.push(Item::Shadow {
            edges,
            top,
            height,
            lift,
        });
        let radius = self.ui(lift.radius());
        self.out
            .round(edges, (top, height), radius, theme.background);
        self.tab_label(tab, theme.text);
    }

    /// Имя вкладки с точкой правок или знаком закрытия.
    fn tab_label(&mut self, tab: Tab, color: u32) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let Rect {
            left, top, height, ..
        } = tab.rect;
        let close = tab_cross(tab.rect, scale.ui).left;
        let wide = self.ui(CLOSE);
        if tab.closing {
            let side = scale.size(CLOSE);
            let top = top + (height as i32 - side as i32) / 2;
            let edges = (close, close + wide);
            self.out
                .round(edges, (top, side), self.ui(4.0), theme.active);
        }
        let (x, y) = (close + wide / 2.0, top as f32 + height as f32 / 2.0);
        if tab.dirty && !tab.lit {
            let side = scale.size(5.0);
            let half = side as f32 / 2.0;
            let top = (y - half).round() as i32;
            self.out
                .round((x - half, x + half), (top, side), half, theme.muted);
        } else if tab.shown || tab.lit {
            let color = if tab.closing { theme.text } else { theme.dim };
            let half = scale.icon(Size::S12) / 2.0;
            let at = (x - half, (y - half).round() as i32);
            self.out.icon(Icon::X, Size::S12, at, color);
        }
        let (sign, tint) = self.file_icon(tab.name, theme.dim);
        let left = left + self.ui(TAB_LEFT);
        self.icon(sign, Size::S16, (left, top, height), tint);
        let left = left + scale.icon(Size::S16) + self.ui(GAP);
        let color = match tab.tint {
            Some((path, names)) => name_color(theme, names, (path, false), color),
            None if tab.outside => blend(color, theme.foreign, 170),
            None => color,
        };
        let at = (left, scale.centered(Face::Body, top, height));
        let named = self.write(Face::Body, tab.name, at, color);
        // Имя файла с замечаниями подчёркнуто волной.
        if let Some(error) = tab.flagged {
            let bottom = at.1 + scale.line(Face::Body) as i32;
            self.wave((left, left + named), bottom, error);
        }
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::Editor;

    use super::super::tests::{SIZE, same};
    use super::*;
    use crate::draw::base::{Target, tab_places, tab_row_top, tab_width, tests};

    const NAMES: [&str; 5] = ["a.rs", "b.txt", "длинное имя.toml", "c.php", "d"];

    /// Вкладки `NAMES` рядами, первый видимый ряд - `top`; показана `shown`, под указателем `lit`,
    /// его знак закрытия - с `closing`; правлена `b.txt`.
    fn tabs(
        pen: &Pen,
        (shown, top): (usize, usize),
        lit: Option<(usize, bool)>,
        outside: bool,
    ) -> Vec<Tab<'static>> {
        let ui = pen.look.scale.ui;
        let size = |name: &&str| tab_width(pen.width(Face::Body, name), ui);
        let sizes: Vec<f32> = NAMES.iter().map(size).collect();
        let places = tab_places(ui, &sizes, SIZE.0);
        let tab = tab_row_top(1, ui) - tab_row_top(0, ui);
        let rows = places.iter().zip(NAMES).enumerate();
        let rows = rows.filter(|(_, ((row, ..), _))| *row >= top);

        rows.map(|(at, (&(row, left, right), name))| Tab {
            name,
            rect: Rect {
                left,
                top: tab_row_top(row - top, ui) as i32,
                width: right - left,
                height: tab,
            },
            dirty: at == 1,
            outside,
            tint: None,
            flagged: None,
            shown: at == shown,
            lit: lit.is_some_and(|(it, _)| it == at),
            closing: lit == Some((at, true)),
        })
        .collect()
    }

    fn editors() -> Vec<Editor> {
        let mut editors = Vec::from(NAMES.map(|name| tests::editor(name, "")));
        editors[1].apply(pepe_core::Command::Insert("x".into()));

        editors
    }

    #[test]
    fn rows_of_tabs_are_drawn_as_by_the_painter() {
        let editors = editors();
        let editors: Vec<&Editor> = editors.iter().collect();
        let states = [
            ((0, 0), None, true),
            ((1, 0), Some((1, false)), false),
            ((3, 0), Some((0, false)), true),
            ((4, 1), Some((4, true)), true),
        ];
        for (outside, (place, lit, focused)) in [true, false]
            .into_iter()
            .flat_map(|it| states.map(|state| (it, state)))
        {
            let hover = lit.map_or(Target::Nothing, |(at, closing)| Target::Tab(at, closing));
            let (shown, top) = place;
            same(
                |painter, canvas, ui| {
                    painter.hover(hover);
                    let root = if outside { "/нет" } else { "/" };
                    painter.names(root.as_ref(), Default::default(), false);
                    let moved = (&[][..], None);
                    painter.tabs(canvas, ui, &editors, (shown, top, 0), focused, moved, None);
                },
                |pen| {
                    let tabs = tabs(pen, place, lit, outside);
                    let (width, height) = SIZE;
                    let area = Area {
                        left: 0,
                        top: 0,
                        width,
                        height,
                    };
                    pen.tabs(area, &tabs, focused);
                },
            );
        }
    }

    #[test]
    fn dragged_tab_is_drawn_as_by_the_painter() {
        let editors = editors();
        for (at, editor) in editors.iter().enumerate().take(2) {
            same(
                |painter, canvas, ui| {
                    painter.names("/".as_ref(), Default::default(), false);
                    painter.tab_ghost(canvas, ui, editor, (40.5, 30.0));
                },
                |pen| {
                    let mut tab = tabs(pen, (at, 0), None, false)[at];
                    (tab.rect.left, tab.rect.top) = (40.5, 30);
                    pen.tab_ghost(tab);
                },
            );
        }
    }
}
