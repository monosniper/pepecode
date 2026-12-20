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
