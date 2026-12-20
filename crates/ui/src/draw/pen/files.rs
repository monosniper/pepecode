//! Панель файлов: шапка, подвал, полоска спрятанной панели, дерево с полем имени, список.

use std::path::{Path, PathBuf};

use pepe_core::{Tree, is_outside_project};

use super::{FieldLook, Ghost, Mark, Pen, Row, Surface, visible_rows};
use crate::{
    draw::base::{
        FIELD_PAD, FieldSpot, HEAD, Head, HeadSpot, INLINE, Names, Rect, TreeEdit, TreeMarks,
        blend,
        editor::layout::SPACE,
        files::tree::{
            BUTTON, GAP, HAIR, ICON, NAME_RIGHT, RowContent,
            head::{SEGMENT_PAD, SETTINGS},
        },
        flag_of,
        kit::Frame,
        name_color, row_height,
    },
    draw::{Area, Display, Face, Fonts, Icon, Look, Scale, Size},
};

/// Места шапки шириной `width`; переключатель из одного варианта не показывается.
#[derive(Clone, Debug)]
pub struct HeadPlace {
    segments: Vec<Rect>,
    add: Option<Rect>,
    hide: Rect,
}

impl HeadPlace {
    pub fn new((look, fonts): (&Look, &Fonts), width: usize, head: &Head) -> Self {
        let (scale, ui) = (look.scale, look.scale.ui);
        let side = scale.size(BUTTON);
        let top = (scale.size(HEAD) - side) as i32 / 2;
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
            // Ширина - разность краёв, как её считает `Painter`.
            let right = left + width;
            let place = button(left, right - left);
            left += width + 2.0 * ui;

            place
        });
        let segments: Vec<Rect> = segments.collect();
        let shown = segments.len() > 1;
        let right = width as f32;

        HeadPlace {
            segments: if shown { segments } else { Vec::new() },
            add: (head.add).then(|| button(right - (SPACE + 2.0 * BUTTON + GAP) * ui, side as f32)),
            hide: button(right - (SPACE + BUTTON) * ui, side as f32),
        }
    }

    fn spots(&self) -> impl Iterator<Item = (HeadSpot, Rect)> {
        let segments = self.segments.iter().enumerate();
        let segments = segments.map(|(index, rect)| (HeadSpot::Segment(index), *rect));
        let add = self.add.map(|rect| (HeadSpot::Add, rect));

        segments.chain(add).chain([(HeadSpot::Hide, self.hide)])
    }

    /// Что под точкой.
    pub fn under(&self, at: (f64, f64)) -> Option<HeadSpot> {
        let mut spots = self.spots();

        spots.find(|(_, rect)| rect.contains(at)).map(|(it, _)| it)
    }

    /// Место кнопки `spot`; её нет - `None`.
    pub fn rect(&self, spot: HeadSpot) -> Option<Rect> {
        let mut spots = self.spots();

        spots.find(|(it, _)| *it == spot).map(|(_, rect)| rect)
    }
}

/// Кнопка настроек в подвале `area` панели.
pub fn setup_button((look, fonts): (&Look, &Fonts), area: Area) -> Rect {
    let scale = look.scale;
    let footer = scale.size(HEAD);
    let side = scale.size(BUTTON);
    let pen = Pen {
        out: &mut Display::default(),
        look,
        fonts,
    };
    let left = SPACE * scale.ui;
    let right = left + pen.labeled_width(Face::Body, SETTINGS);

    Rect {
        left,
        top: area.height.saturating_sub(footer) as i32 + (footer as i32 - side as i32) / 2,
        width: right - left,
        height: side,
    }
}

/// Кнопки полоски спрятанной панели: файлы и настройки.
pub fn rail_buttons(look: &Look, area: Area) -> [Rect; 2] {
    let scale = look.scale;
    let (side, space) = (scale.size(BUTTON), scale.size(SPACE));
    let left = area.left as f32 + (area.width.saturating_sub(side) / 2) as f32;
    let place = |top: usize| Rect {
        left,
        top: top as i32,
        width: side as f32,
        height: side,
    };

    [
        place(area.top + space),
        place((area.top + area.height).saturating_sub(space + side)),
    ]
}

/// Поле имени в строке дерева шириной `width` с верхом `top` на уровне `depth`.
pub fn tree_field_spot(scale: Scale, width: usize, (depth, top): (usize, i32)) -> FieldSpot {
    let ui = scale.ui;
    let edge = SPACE * ui;
    let step = (ICON + GAP) * ui;
    let (left, right) = (edge + depth as f32 * step + 2.0 * step, width as f32 - edge);
    let (row, inline) = (row_height(ui), scale.size(INLINE));

    tree_field_at(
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
    match edit.slot(line) {
        RowContent::Node(index) if !renamed => Some(index),
        _ => None,
    }
}

/// Поле имени на месте `rect`.
pub fn tree_field_at(scale: Scale, rect: Rect) -> FieldSpot {
    let pad = FIELD_PAD * scale.ui;

    FieldSpot {
        rect,
        text: (rect.left + pad, (rect.width - 2.0 * pad).max(1.0)),
        face: Face::Mono,
        // Цвет под рамкой ставит `Pen::tree`: он от темы.
        frame: Some(Frame {
            radius: 4.0,
            under: 0,
        }),
    }
}

/// Что в дереве под указателем.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TreeLit {
    Row(usize),
    Field,
}

impl Pen<'_> {
    /// Шапка шириной `width`: переключатель, включённый сегмент - на подложке, кнопка нового файла
    /// и кнопка, прячущая панель.
    pub fn files_head(&mut self, width: usize, head: &Head, lit: Option<HeadSpot>) {
        let place = HeadPlace::new((self.look, self.fonts), width, head);
        let theme = &self.look.theme;
        let scale = self.look.scale;
        self.out
            .fill((0.0, width as f32), 0, scale.size(HEAD), theme.chrome);
        let ghost = |rect, radius, spot| Ghost {
            rect,
            radius,
            surface: theme.chrome,
            lit: lit == Some(spot),
            on: false,
            disabled: false,
        };
        let segments = head.segments.iter().zip(&place.segments).enumerate();
        for (index, ((label, count), rect)) in segments {
            let on = index == head.on;
            let ghost = Ghost {
                on,
                // Щелчок по показанному дереву ничего не делает.
                disabled: index == 0 && on,
                ..ghost(*rect, 6.0, HeadSpot::Segment(index))
            };
            let color = self.ghost(ghost, theme.muted);
            let left = rect.left + self.ui(SEGMENT_PAD);
            let at = |face: Face| scale.centered(face, rect.top, rect.height);
            let written = self.write(Face::Label, label, (left, at(Face::Label)), color);
            if let Some(count) = count {
                let left = left + written + self.ui(GAP);
                self.write(
                    Face::Small,
                    &count.to_string(),
                    (left, at(Face::Small)),
                    theme.dim,
                );
            }
        }
        if let Some(rect) = place.add {
            self.icon_button((Icon::Plus, theme.muted), ghost(rect, 4.0, HeadSpot::Add));
        }
        let hide = ghost(place.hide, 4.0, HeadSpot::Hide);
        self.icon_button((Icon::ChevronLeft, theme.muted), hide);
    }

    /// Подвал панели `area`: волосяная черта и кнопка настроек.
    pub fn files_footer(&mut self, area: Area, lit: bool) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let footer = scale.size(HEAD);
        let (edges, top) = (
            (0.0, area.width as f32),
            area.height.saturating_sub(footer) as i32,
        );
        self.out.fill(edges, top, footer, theme.chrome);
        self.out
            .fill(edges, top, scale.size(1.0), self.look.on_frame(HAIR));
        let ghost = Ghost {
            rect: setup_button((self.look, self.fonts), area),
            radius: 4.0,
            surface: theme.chrome,
            lit,
            on: false,
            disabled: false,
        };
        self.labeled_button((Icon::Sliders, SETTINGS, Face::Body), ghost, theme.muted);
    }

    /// Полоска спрятанной панели `area`; `lit` - какая кнопка под указателем.
    pub fn files_rail(&mut self, area: Area, lit: Option<usize>) {
        let theme = &self.look.theme;
        let icons = [Icon::Folder, Icon::Sliders];
        let buttons = rail_buttons(self.look, area).into_iter().zip(icons);
        for (index, (rect, icon)) in buttons.enumerate() {
            let ghost = Ghost {
                rect,
                radius: 4.0,
                surface: theme.chrome,
                lit: lit == Some(index),
                on: false,
                disabled: false,
            };
            self.icon_button((icon, theme.dim), ghost);
        }
    }

    /// Список в панели файлов `area` с места `top` в строках: подпись и файл, о котором строка
    /// (пустой путь - не о файле); выбрана `picked`, под указателем `lit`.
    pub fn files_list<'a>(
        &mut self,
        area: Area,
        rows: impl Iterator<Item = (&'a str, &'a Path)>,
        (picked, lit): (usize, Option<usize>),
        top: f64,
    ) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let Area { width, height, .. } = area;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let row_height = row_height(scale.ui);
        let left = self.ui(SPACE);
        let mut visible = visible_rows(top, row_height, height, usize::MAX).peekable();
        let first = visible.peek().map_or(0, |&(row, _)| row);
        for ((row, (text, path)), (_, y)) in rows.enumerate().skip(first).zip(visible) {
            let mark = match row == picked {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let ink = self.row(Row {
                rect: Rect {
                    left,
                    top: y,
                    width: width as f32 - 2.0 * left,
                    height: row_height,
                },
                mark,
                lit: lit == Some(row),
                under: Surface::Frame,
            });
            let name = path.file_name().map(|name| name.to_string_lossy());
            let indent = match name {
                Some(name) => {
                    let (sign, color) = self.file_icon(&name, ink.faint);

                    self.row_icon(sign, (left, y, row_height), color)
                }
                None => left,
            };
            let y = scale.centered(Face::Body, y, row_height);
            self.write(Face::Body, text, (indent, y), theme.text);
        }
    }

    /// Дерево в `area` с места `top` в строках; поле имени `edit` стоит в своей строке; имена
    /// файлов с замечаниями `flagged` (по порядку путей) и папок над ними подчёркнуты волной.
    pub fn tree(
        &mut self,
        area: Area,
        (tree, top, names, flagged): (&Tree, f64, Option<Names>, &[(PathBuf, bool)]),
        edit: Option<TreeEdit>,
        marks: TreeMarks,
        lit: Option<TreeLit>,
    ) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let Area { width, height, .. } = area;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let row_height = row_height(scale.ui);
        let place = (self.ui(SPACE), width as f32 - self.ui(SPACE));
        let hair = self.look.on_frame(HAIR);
        let step = (ICON + GAP) * scale.ui;
        let total = tree_rows(tree.nodes().len(), edit);
        for (line, top) in visible_rows(top, row_height, height, total) {
            let slot = edit.map_or(RowContent::Node(line), |edit| edit.slot(line));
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
                        let (sign, color) = match edit.new == Some(true) {
                            true => (Icon::Folder, theme.dim),
                            false => self.file_icon(edit.input.text, theme.dim),
                        };
                        self.icon(sign, Size::S16, strip(left + step), color);
                        self.tree_field((width, depth, top), edit, lit);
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
                    _ if marks.drop == Some(index) => Mark::Drop,
                    _ if (marks.focused || found) && tree.is_marked(index) => Mark::Picked,
                    _ if marks.shown == Some(&*node.path) => Mark::Shown,
                    _ => Mark::Plain,
                };
                self.row(Row {
                    rect: Rect {
                        left: place.0,
                        top,
                        width: place.1 - place.0,
                        height: row_height,
                    },
                    mark,
                    lit: lit == Some(TreeLit::Row(index)),
                    under: Surface::Frame,
                });
            }
            let name = node.name();
            let (sign, color) = match (node.dir, node.open) {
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
            self.icon(sign, Size::S16, strip(left + step), color);
            if let Some(edit) = renamed {
                self.tree_field((width, depth, top), edit, lit);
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
            let end = place.1 - self.ui(NAME_RIGHT);
            let name = self.fonts.fit(Face::Body, &name, end - text_left, scale);
            let y = scale.centered(Face::Body, top, row_height);
            self.out.text(&name, (text_left, y), color);
            if let Some(error) = flag_of(flagged, &node.path, node.dir) {
                let bottom = y + scale.line(Face::Body) as i32;
                self.wave((text_left, text_left + name.width()), bottom, error);
            }
        }
    }

    fn tree_field(
        &mut self,
        (width, depth, top): (usize, usize, i32),
        edit: TreeEdit,
        lit: Option<TreeLit>,
    ) {
        let mut spot = tree_field_spot(self.look.scale, width, (depth, top));
        if let Some(frame) = &mut spot.frame {
            frame.under = self.look.theme.chrome;
        }
        let look = FieldLook {
            focus: true,
            lit: lit == Some(TreeLit::Field),
            error: edit.error.is_some(),
        };
        self.field(spot, edit.input, look);
    }

    /// Строка ошибки под полем имени.
    fn tree_error(&mut self, width: usize, (left, top, row): (f32, i32, usize), edit: TreeEdit) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        self.icon(Icon::Warning, Size::S16, (left, top, row), theme.error);
        let left = left + self.ui(ICON + GAP);
        let room = width as f32 - self.ui(SPACE) - left;
        let text = edit.error.unwrap_or_default();
        let line = self.fonts.fit(Face::Caption, text, room, scale);
        let y = scale.centered(Face::Caption, top, row);
        self.out.text(&line, (left, y), theme.error);
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::Entry;

    use super::super::tests::{SIZE, same};
    use super::*;
    use crate::draw::base::{Input, Painter, Target};

    fn area() -> Area {
        let (width, height) = SIZE;

        Area {
            left: 0,
            top: 0,
            width,
            height,
        }
    }

    fn entry(name: &str) -> Entry {
        Entry {
            name: name.trim_end_matches('/').into(),
            dir: name.ends_with('/'),
        }
    }

    /// Раскрытый каталог `src` с длинным именем внутри, чужой каталог и файлы.
    fn tree() -> Tree {
        let mut tree = Tree::new("/p".into());
        let names = ["src/", "vendor/", "a.rs", "b.txt", "c.php", "d", "e", "f"];
        tree.list(Path::new("/p"), names.map(entry).into());
        let row = tree.nodes().iter().position(|it| it.name() == "src");
        tree.toggle(row.unwrap());
        let long = "очень длинное имя файла, которое в панель никак не помещается.toml";
        tree.list(Path::new("/p/src"), [long, "in/"].map(entry).into());

        tree
    }

    const NO_MARKS: TreeMarks = TreeMarks {
        shown: None,
        found: None,
        focused: false,
        drop: None,
        cut: &[],
    };

    fn same_tree(rows: f64, edit: Option<TreeEdit>, marks: TreeMarks, lit: Option<TreeLit>) {
        let mut tree = tree();
        tree.choose_all(vec!["/p/a.rs".into(), "/p/src/in".into()]);
        let hover = match lit {
            Some(TreeLit::Row(row)) => Target::Row(row),
            Some(TreeLit::Field) => Target::Field(0),
            None => Target::Nothing,
        };
        tree.scroll(rows, 1.0);
        same(
            |painter, canvas, ui| {
                painter.names("/p".as_ref(), Default::default(), false);
                painter.hover(hover);
                painter.tree(canvas, ui, (&tree, edit), marks);
            },
            |pen| pen.tree(area(), (&tree, tree.top(), None, &[]), edit, marks, lit),
        );
    }

    #[test]
    fn tree_is_drawn_as_by_the_painter() {
        let cut = ["/p/src".into()];
        same_tree(0.0, None, NO_MARKS, None);
        let marks = TreeMarks {
            shown: Some(Path::new("/p/b.txt")),
            focused: true,
            drop: Some(0),
            cut: &cut,
            ..NO_MARKS
        };
        same_tree(0.4, None, marks, Some(TreeLit::Row(5)));
        let marks = TreeMarks {
            found: Some(Path::new("/p/a.rs")),
            ..NO_MARKS
        };
        same_tree(3.5, None, marks, None);
    }

    #[test]
    fn name_field_is_drawn_as_by_the_painter() {
        let input = Input {
            text: "имя.rs",
            caret: Some(3),
            selection: Some((0, 3)),
        };
        let new = TreeEdit {
            at: 1,
            new: Some(false),
            depth: 1,
            input,
            error: Some("имя.rs уже есть в этой папке, и строка об этом длиннее панели файлов"),
        };
        same_tree(0.0, Some(new), NO_MARKS, None);
        let folder = TreeEdit {
            new: Some(true),
            error: None,
            ..new
        };
        same_tree(0.0, Some(folder), NO_MARKS, Some(TreeLit::Field));
        let renamed = TreeEdit {
            new: None,
            at: 3,
            ..new
        };
        same_tree(0.0, Some(renamed), NO_MARKS, None);
    }

    #[test]
    fn head_footer_and_rail_are_drawn_as_by_the_painter() {
        let segments = [("Файлы".to_owned(), None), ("Список".to_owned(), Some(12))];
        let heads = [
            (&segments[..1], 0, true, HeadSpot::Add),
            (&segments[..], 1, false, HeadSpot::Segment(0)),
            (&segments[..], 0, true, HeadSpot::Hide),
        ];
        for (segments, on, add, lit) in heads {
            let head = Head { segments, on, add };
            same(
                |painter, canvas, ui| {
                    painter.hover(Target::Head(lit));
                    painter.header(canvas, ui, head);
                },
                |pen| pen.files_head(SIZE.0, &head, Some(lit)),
            );
        }
        for lit in [false, true] {
            let target = if lit { Target::Footer } else { Target::Nothing };
            same(
                |painter, canvas, ui| {
                    painter.hover(target);
                    painter.footer(canvas, ui);
                },
                |pen| pen.files_footer(area(), lit),
            );
            let rail = Area {
                width: 60,
                top: 10,
                height: 150,
                ..area()
            };
            same(
                |painter, canvas, ui| {
                    painter.hover(target);
                    painter.rail(canvas, ui, rail);
                },
                |pen| pen.files_rail(rail, lit.then_some(1)),
            );
        }
    }

    #[test]
    fn list_is_drawn_as_by_the_painter() {
        let rows = [("a.rs", "/p/a.rs"), ("чат", ""), ("b", "/p/b"), ("c", "")];
        let rows = || rows.iter().map(|(text, path)| (*text, Path::new(path)));
        let by = |painter: &mut Painter| painter.hover(Target::Row(2));
        same(
            |painter, canvas, ui| {
                by(painter);
                painter.list(canvas, ui, rows(), 1, 0.5);
            },
            |pen| pen.files_list(area(), rows(), (1, Some(2)), 0.5),
        );
    }

    #[test]
    fn buttons_of_the_head_are_where_they_are_drawn() {
        let segments = [("Файлы".to_owned(), None), ("Список".to_owned(), Some(3))];
        let (add, look) = (true, &crate::draw::USUAL);
        let fonts = Fonts::new();
        let head = |segments| Head {
            segments,
            on: 0,
            add,
        };
        let one = HeadPlace::new((look, &fonts), 272, &head(&segments[..1]));
        let under = |place: &HeadPlace, x| place.under((x, 18.0));
        assert_eq!(under(&one, 20.0), None, "переключатель из одного варианта");
        assert_eq!(under(&one, 255.0), Some(HeadSpot::Hide));
        assert_eq!(under(&one, 225.0), Some(HeadSpot::Add));
        assert_eq!(one.under((255.0, 2.0)), None);
        assert_eq!(one.rect(HeadSpot::Segment(0)), None);
        let two = HeadPlace::new((look, &fonts), 272, &head(&segments));
        assert_eq!(under(&two, 20.0), Some(HeadSpot::Segment(0)));
        assert_eq!(under(&two, 80.0), Some(HeadSpot::Segment(1)));
    }
}
