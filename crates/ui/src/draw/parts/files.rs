//! Панель файлов: шапка, подвал, свёрнутая панель, дерево с полем имени, список.

pub(crate) mod tree;

use std::path::{Path, PathBuf};

use pepe_core::{Tree, is_outside_project};

use super::{FieldState, GhostButton, Painter, RowBackground, RowState, Surface, visible_rows};
use crate::draw::{
    DrawList, Face, FieldLayout, Fonts, HAIRLINE_ALPHA, Icon, NameColors, PixelRect, Rect, Scale,
    Size, UiStyle,
    canvas::blend,
    layout::SPACE,
    name_color,
    parts::{
        field::{FIELD_PAD, FieldBorder, INLINE_FIELD_HEIGHT},
        files::tree::{
            BUTTON, FilesHeader, FilesHeaderSpot, GAP, HEADER_HEIGHT, ICON, NAME_RIGHT, RowContent,
            SEGMENT_PAD, SETTINGS, TreeEdit, TreeMarks, row_height, worst_problem_under,
        },
    },
};

/// Места шапки шириной `width`; переключатель из одного варианта не показывается.
#[derive(Clone, Debug)]
pub struct FilesHeaderLayout {
    segments: Vec<Rect>,
    add: Option<Rect>,
    hide: Rect,
}

impl FilesHeaderLayout {
    pub fn new((style, fonts): (&UiStyle, &Fonts), width: usize, head: &FilesHeader) -> Self {
        let (scale, ui) = (style.scale, style.scale.ui);
        let side = scale.size(BUTTON);
        let top = (scale.size(HEADER_HEIGHT) - side) as i32 / 2;
        let button = |left: f32, width: f32| Rect {
            left,
            top,
            width,
            height: side,
        };
        let mut left = SPACE * ui;
        let segments = head.segments.iter().map(|(label, count)| {
            let mut width = 2.0 * SEGMENT_PAD * ui + fonts.width(Face::Label, label, scale);
            if let Some(count) = count {
                width += GAP * ui + fonts.width(Face::Small, &count.to_string(), scale);
            }
            // Ширина - разность краёв.
            let right = left + width;
            let place = button(left, right - left);
            left += width + 2.0 * ui;

            place
        });
        let segments: Vec<Rect> = segments.collect();
        let shown = segments.len() > 1;
        let right = width as f32;

        FilesHeaderLayout {
            segments: if shown { segments } else { Vec::new() },
            add: (head.add).then(|| button(right - (SPACE + 2.0 * BUTTON + GAP) * ui, side as f32)),
            hide: button(right - (SPACE + BUTTON) * ui, side as f32),
        }
    }

    fn spot_rects(&self) -> impl Iterator<Item = (FilesHeaderSpot, Rect)> {
        let segments = self.segments.iter().enumerate();
        let segments = segments.map(|(index, rect)| (FilesHeaderSpot::Segment(index), *rect));
        let add = self.add.map(|rect| (FilesHeaderSpot::Add, rect));

        segments
            .chain(add)
            .chain([(FilesHeaderSpot::Hide, self.hide)])
    }

    /// Что под точкой.
    pub fn under(&self, at: (f64, f64)) -> Option<FilesHeaderSpot> {
        let mut spots = self.spot_rects();

        spots.find(|(_, rect)| rect.contains(at)).map(|(it, _)| it)
    }

    /// Место кнопки `spot`; её нет - `None`.
    pub fn rect(&self, spot: FilesHeaderSpot) -> Option<Rect> {
        let mut spots = self.spot_rects();

        spots.find(|(it, _)| *it == spot).map(|(_, rect)| rect)
    }
}

/// Кнопка настроек в подвале `rect` панели.
pub fn settings_button_rect((style, fonts): (&UiStyle, &Fonts), rect: PixelRect) -> Rect {
    let scale = style.scale;
    let footer = scale.size(HEADER_HEIGHT);
    let side = scale.size(BUTTON);
    let painter = Painter {
        out: &mut DrawList::default(),
        style,
        fonts,
    };
    let left = SPACE * scale.ui;
    let right = left + painter.labeled_width(Face::Body, SETTINGS);

    Rect {
        left,
        top: rect.height.saturating_sub(footer) as i32 + (footer as i32 - side as i32) / 2,
        width: right - left,
        height: side,
    }
}

/// Кнопки свёрнутой панели: файлы и настройки.
pub fn collapsed_panel_buttons(style: &UiStyle, rect: PixelRect) -> [Rect; 2] {
    let scale = style.scale;
    let (side, space) = (scale.size(BUTTON), scale.size(SPACE));
    let left = rect.left as f32 + (rect.width.saturating_sub(side) / 2) as f32;
    let place = |top: usize| Rect {
        left,
        top: top as i32,
        width: side as f32,
        height: side,
    };

    [
        place(rect.top + space),
        place((rect.top + rect.height).saturating_sub(space + side)),
    ]
}

/// Поле имени в строке дерева шириной `width` с верхом `top` на уровне `depth`.
pub fn tree_row_field_layout(
    scale: Scale,
    width: usize,
    (depth, top): (usize, i32),
) -> FieldLayout {
    let ui = scale.ui;
    let edge = SPACE * ui;
    let step = (ICON + GAP) * ui;
    let (left, right) = (edge + depth as f32 * step + 2.0 * step, width as f32 - edge);
    let (row, inline) = (row_height(ui), scale.size(INLINE_FIELD_HEIGHT));

    tree_field_layout(
        scale,
        Rect {
            left,
            top: top + (row as i32 - inline as i32) / 2,
            width: (right - left).max(1.0),
            height: inline,
        },
    )
}

/// Сколько строк у дерева из `count` строк с полем имени `edit`.
pub fn tree_rows(count: usize, edit: Option<TreeEdit>) -> usize {
    count + edit.map_or(0, |edit| edit.extra())
}

/// Строка дерева, показанная строкой `line`; `None` - там поле имени или его ошибка.
pub fn tree_node(edit: Option<TreeEdit>, line: usize) -> Option<usize> {
    let Some(edit) = edit else {
        return Some(line);
    };
    let renamed = edit.new.is_none() && edit.at == line;
    match edit.row_content(line) {
        RowContent::Node(index) if !renamed => Some(index),
        _ => None,
    }
}

/// Поле имени на месте `rect`.
pub fn tree_field_layout(scale: Scale, rect: Rect) -> FieldLayout {
    let pad = FIELD_PAD * scale.ui;

    FieldLayout {
        rect,
        text: (rect.left + pad, (rect.width - 2.0 * pad).max(1.0)),
        face: Face::Mono,
        // Цвет под рамкой ставит `Painter::tree`: он от темы.
        frame: Some(FieldBorder {
            radius: 4.0,
            surface_color: 0,
        }),
    }
}

/// Что в дереве под указателем.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TreeSpot {
    Row(usize),
    Field,
}

impl Painter<'_> {
    /// Шапка шириной `width`: переключатель, включённый сегмент - на подложке, кнопка нового файла
    /// и кнопка, прячущая панель.
    pub fn files_head(
        &mut self,
        width: usize,
        head: &FilesHeader,
        hovered: Option<FilesHeaderSpot>,
    ) {
        let place = FilesHeaderLayout::new((self.style, self.fonts), width, head);
        let theme = &self.style.theme;
        let scale = self.style.scale;
        self.out.fill(
            (0.0, width as f32),
            0,
            scale.size(HEADER_HEIGHT),
            theme.chrome,
        );
        let ghost = |rect, radius, spot| GhostButton {
            rect,
            radius,
            surface: theme.chrome,
            hovered: hovered == Some(spot),
            is_on: false,
            disabled: false,
        };
        let segments = head.segments.iter().zip(&place.segments).enumerate();
        for (index, ((label, count), rect)) in segments {
            let on = index == head.on;
            let ghost = GhostButton {
                is_on: on,
                // Щелчок по показанному дереву ничего не делает.
                disabled: index == 0 && on,
                ..ghost(*rect, 6.0, FilesHeaderSpot::Segment(index))
            };
            let color = self.ghost(ghost, theme.muted);
            let left = rect.left + self.scaled(SEGMENT_PAD);
            let at = |face: Face| scale.centered(face, rect.top, rect.height);
            let written = self.write(Face::Label, label, (left, at(Face::Label)), color);
            if let Some(count) = count {
                let left = left + written + self.scaled(GAP);
                self.write(
                    Face::Small,
                    &count.to_string(),
                    (left, at(Face::Small)),
                    theme.dim,
                );
            }
        }
        if let Some(rect) = place.add {
            self.icon_button(
                (Icon::Plus, theme.muted),
                ghost(rect, 4.0, FilesHeaderSpot::Add),
            );
        }
        let hide = ghost(place.hide, 4.0, FilesHeaderSpot::Hide);
        self.icon_button((Icon::ChevronLeft, theme.muted), hide);
    }

    /// Подвал панели `rect`: волосяная черта и кнопка настроек.
    pub fn files_footer(&mut self, rect: PixelRect, hovered: bool) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let footer = scale.size(HEADER_HEIGHT);
        let (edges, top) = (
            (0.0, rect.width as f32),
            rect.height.saturating_sub(footer) as i32,
        );
        self.out.fill(edges, top, footer, theme.chrome);
        self.out.fill(
            edges,
            top,
            scale.size(1.0),
            self.style.on_chrome(HAIRLINE_ALPHA),
        );
        let ghost = GhostButton {
            rect: settings_button_rect((self.style, self.fonts), rect),
            radius: 4.0,
            surface: theme.chrome,
            hovered,
            is_on: false,
            disabled: false,
        };
        self.labeled_button((Icon::Sliders, SETTINGS, Face::Body), ghost, theme.muted);
    }

    /// Свёрнутая панель `rect`; `hovered` - какая кнопка под указателем.
    pub fn files_rail(&mut self, within: PixelRect, hovered: Option<usize>) {
        let theme = &self.style.theme;
        let icons = [Icon::Folder, Icon::Sliders];
        let buttons = collapsed_panel_buttons(self.style, within)
            .into_iter()
            .zip(icons);
        for (index, (rect, icon)) in buttons.enumerate() {
            let ghost = GhostButton {
                rect,
                radius: 4.0,
                surface: theme.chrome,
                hovered: hovered == Some(index),
                is_on: false,
                disabled: false,
            };
            self.icon_button((icon, theme.dim), ghost);
        }
    }

    /// Список в панели файлов `rect` с места `top` в строках: подпись и файл, о котором строка
    /// (пустой путь - не о файле); выбрана `selected`, под указателем `hovered`.
    pub fn files_list<'a>(
        &mut self,
        rect: PixelRect,
        rows: impl Iterator<Item = (&'a str, &'a Path)>,
        (selected, hovered): (usize, Option<usize>),
        top: f64,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let PixelRect { width, height, .. } = rect;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let row_height = row_height(scale.ui);
        let left = self.scaled(SPACE);
        let mut visible = visible_rows(top, row_height, height, usize::MAX).peekable();
        let first = visible.peek().map_or(0, |&(row, _)| row);
        for ((row, (text, path)), (_, y)) in rows.enumerate().skip(first).zip(visible) {
            let mark = match row == selected {
                true => RowState::Selected,
                false => RowState::Plain,
            };
            let ink = self.row(RowBackground {
                rect: Rect {
                    left,
                    top: y,
                    width: width as f32 - 2.0 * left,
                    height: row_height,
                },
                mark,
                hovered: hovered == Some(row),
                surface: Surface::Chrome,
            });
            let name = path.file_name().map(|name| name.to_string_lossy());
            let indent = match name {
                Some(name) => {
                    let (icon, color) = self.file_icon(&name, ink.faint);

                    self.row_icon(icon, (left, y, row_height), color)
                }
                None => left,
            };
            let y = scale.centered(Face::Body, y, row_height);
            self.write(Face::Body, text, (indent, y), theme.text);
        }
    }

    /// Дерево в `rect` с места `top` в строках; поле имени `edit` стоит в своей строке; имена
    /// файлов с замечаниями `flagged` (по порядку путей) и папок над ними подчёркнуты волной.
    pub fn tree(
        &mut self,
        rect: PixelRect,
        (tree, top, names, flagged): (&Tree, f64, Option<NameColors>, &[(PathBuf, bool)]),
        edit: Option<TreeEdit>,
        marks: TreeMarks,
        hovered: Option<TreeSpot>,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let PixelRect { width, height, .. } = rect;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let row_height = row_height(scale.ui);
        let place = (self.scaled(SPACE), width as f32 - self.scaled(SPACE));
        let hair = self.style.on_chrome(HAIRLINE_ALPHA);
        let step = (ICON + GAP) * scale.ui;
        let total = tree_rows(tree.nodes().len(), edit);
        for (line, top) in visible_rows(top, row_height, height, total) {
            let slot = edit.map_or(RowContent::Node(line), |edit| edit.row_content(line));
            let node = match slot {
                RowContent::Node(index) => Some((index, &tree.nodes()[index])),
                _ => None,
            };
            let depth = match node {
                Some((_, node)) => node.depth,
                None => edit.map_or(0, |edit| edit.depth),
            };
            // Направляющие уровней вложенности.
            for level in 0..depth {
                let x = (place.0 + level as f32 * step + (ICON / 2.0 - 1.0) * scale.ui).round();
                let thick = scale.ui.round().max(1.0);
                self.out.fill((x, x + thick), top, row_height, hair);
            }
            let left = place.0 + depth as f32 * step;
            let text_left = left + 2.0 * step;
            let strip = |x: f32| (x, top, row_height);
            let Some((index, node)) = node else {
                match (slot, edit) {
                    (RowContent::New, Some(edit)) => {
                        let (icon, color) = match edit.new == Some(true) {
                            true => (Icon::Folder, theme.dim),
                            false => self.file_icon(edit.input.text, theme.dim),
                        };
                        self.icon(icon, Size::S16, strip(left + step), color);
                        self.tree_field((width, depth, top), edit, hovered);
                    }
                    (_, Some(edit)) => self.tree_error(width, strip(left + step), edit),
                    _ => {}
                }
                continue;
            };
            let renamed = edit.filter(|edit| edit.new.is_none() && edit.at == index);
            if renamed.is_none() {
                let found = marks.found == Some(&*node.path);
                let mark = match () {
                    _ if marks.drop == Some(index) => RowState::Drop,
                    _ if (marks.focused || found) && tree.is_marked(index) => RowState::Selected,
                    _ if marks.shown == Some(&*node.path) => RowState::Shown,
                    _ => RowState::Plain,
                };
                self.row(RowBackground {
                    rect: Rect {
                        left: place.0,
                        top,
                        width: place.1 - place.0,
                        height: row_height,
                    },
                    mark,
                    hovered: hovered == Some(TreeSpot::Row(index)),
                    surface: Surface::Chrome,
                });
            }
            let name = node.name();
            let (icon, color) = match (node.dir, node.open) {
                (true, true) => (Icon::FolderOpen, theme.dim),
                (true, false) => (Icon::Folder, theme.dim),
                _ => self.file_icon(&name, theme.dim),
            };
            if node.dir {
                let chevron = match node.open {
                    true => Icon::ChevronDown,
                    false => Icon::ChevronRight,
                };
                self.icon(chevron, Size::S16, strip(left), theme.dim);
            }
            self.icon(icon, Size::S16, strip(left + step), color);
            if let Some(edit) = renamed {
                self.tree_field((width, depth, top), edit, hovered);
                continue;
            }
            let color = match names {
                _ if marks.cut.iter().any(|path| node.path.starts_with(path)) => theme.dim,
                Some(names) => name_color(theme, names, (&node.path, node.dir), theme.text),
                None if is_outside_project(&node.path, tree.root()) => {
                    blend(theme.text, theme.foreign, 170)
                }
                None => theme.text,
            };
            let end = place.1 - self.scaled(NAME_RIGHT);
            let name = self.fonts.fit(Face::Body, &name, end - text_left, scale);
            let y = scale.centered(Face::Body, top, row_height);
            self.out.text(&name, (text_left, y), color);
            if let Some(error) = worst_problem_under(flagged, &node.path, node.dir) {
                let bottom = y + scale.line(Face::Body) as i32;
                self.wave((text_left, text_left + name.width()), bottom, error);
            }
        }
    }

    fn tree_field(
        &mut self,
        (width, depth, top): (usize, usize, i32),
        edit: TreeEdit,
        hovered: Option<TreeSpot>,
    ) {
        let mut spot = tree_row_field_layout(self.style.scale, width, (depth, top));
        if let Some(frame) = &mut spot.frame {
            frame.surface_color = self.style.theme.chrome;
        }
        let style = FieldState {
            focus: true,
            hovered: hovered == Some(TreeSpot::Field),
            is_error: edit.error.is_some(),
        };
        self.field(spot, edit.input, style);
    }

    /// Строка ошибки под полем имени.
    fn tree_error(&mut self, width: usize, (left, top, row): (f32, i32, usize), edit: TreeEdit) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        self.icon(Icon::Warning, Size::S16, (left, top, row), theme.error);
        let left = left + self.scaled(ICON + GAP);
        let room = width as f32 - self.scaled(SPACE) - left;
        let text = edit.error.unwrap_or_default();
        let line = self.fonts.fit(Face::Caption, text, room, scale);
        let y = scale.centered(Face::Caption, top, row);
        self.out.text(&line, (left, y), theme.error);
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn buttons_of_the_head_are_where_they_are_drawn() {
        let segments = [("Файлы".to_owned(), None), ("Список".to_owned(), Some(3))];
        let (add, style) = (true, &crate::draw::DEFAULT_STYLE);
        let fonts = Fonts::new();
        let head = |segments| FilesHeader {
            segments,
            on: 0,
            add,
        };
        let one = FilesHeaderLayout::new((style, &fonts), 272, &head(&segments[..1]));
        let under = |place: &FilesHeaderLayout, x| place.under((x, 18.0));
        assert_eq!(under(&one, 20.0), None, "переключатель из одного варианта");
        assert_eq!(under(&one, 255.0), Some(FilesHeaderSpot::Hide));
        assert_eq!(under(&one, 225.0), Some(FilesHeaderSpot::Add));
        assert_eq!(one.under((255.0, 2.0)), None);
        assert_eq!(one.rect(FilesHeaderSpot::Segment(0)), None);
        let two = FilesHeaderLayout::new((style, &fonts), 272, &head(&segments));
        assert_eq!(under(&two, 20.0), Some(FilesHeaderSpot::Segment(0)));
        assert_eq!(under(&two, 80.0), Some(FilesHeaderSpot::Segment(1)));
    }
}
