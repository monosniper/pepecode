//! Панель файлов: шапка, дерево с полем имени, список, подвал, полоска спрятанной панели.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use pepe_core::Tree;

use crate::paint::{
    Face, Painter, Rect,
    editor::layout::SPACE,
    kit::{
        Area, Canvas, FieldSpot, Frame, Ghost, Icon, Input, ListRow, Look, Mark, Role, Size,
        Target, Tip, Under, visible_rows,
    },
};
use crate::text::{Phrase, Text, t};

/// Место значка в строке и промежуток после значка или стрелки.
const ICON: f32 = 16.0;
pub(in crate::paint) const GAP: f32 = 6.0;
/// Буква git-состояния в строке дерева: место и отступ от правого края строки.
const GIT: f32 = 12.0;
const GIT_RIGHT: f32 = 8.0;
/// Кнопки шапки и подвала панели: высота (`size-control-sm`) и отступ внутри.
const BUTTON: f32 = 24.0;
/// Полоска спрятанной панели файлов у левого края окна.
pub(in crate::paint) const RAIL: f32 = 30.0;
const SEGMENT_PAD: f32 = 8.0;
/// Надпись кнопки настроек в подвале панели.
const SETTINGS: &str = t(Text::Settings);
/// Волосяная черта на раме (`line-hair`): доля `text` из 255.
const HAIR: u32 = 0x17;

/// Число строк дерева, помещающихся в панель высотой `height`.
pub fn tree_page(height: usize, scale: f32) -> f64 {
    height as f64 / row_height(scale) as f64
}

/// Высота строки дерева, списка и шапки панели (`size-row`).
pub fn row_height(scale: f32) -> usize {
    crate::paint::size(crate::paint::ROW, scale)
}

/// Высота подвала панели (`size-head`).
pub fn footer_height(scale: f32) -> usize {
    crate::paint::size(crate::paint::HEAD, scale)
}

impl Painter {
    /// Призрак перетаскиваемых строк дерева у указателя: плашка с именем первой и числом
    /// остальных, левый верх - `at`. Места в карте кадра не занимает.
    pub fn tree_ghost(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        name: &str,
        count: usize,
        at: (f32, f32),
    ) {
        let more = match count {
            0 | 1 => String::new(),
            _ => Phrase::AndMore(count - 1).to_string(),
        };
        let canvas = &mut canvas.above(crate::paint::Layer::Over);
        self.chip(
            canvas,
            scale,
            (at.0, at.1.round() as i32),
            (Face::Body, name),
            &more,
        );
    }

    /// Рисует полоску спрятанной панели на месте `rail` холста всего окна: сверху кнопка-значок
    /// "Файлы", внизу - "Настройки" (кнопка подвала спрятанной панели); у обеих подсказка с
    /// клавишей.
    /// В карте попаданий: кнопки - `Target::Rail` и `Target::Footer` (`Button`).
    pub fn rail(&mut self, canvas: &mut Canvas, scale: f32, rail: Area) {
        if rail.width == 0 {
            return;
        }
        let side = crate::paint::size(BUTTON, scale);
        let space = crate::paint::size(SPACE, scale);
        let left = rail.left as f32 + (rail.width.saturating_sub(side) / 2) as f32;
        let place = |top: usize| Rect {
            left,
            top: top as i32,
            width: side as f32,
            height: side,
        };
        let files = place(rail.top + space);
        let setup = place((rail.top + rail.height).saturating_sub(space + side));
        let buttons = [
            (
                files,
                Icon::Folder,
                Target::Rail,
                (t(Text::Files), "· Alt+1"),
            ),
            (
                setup,
                Icon::Sliders,
                Target::Footer,
                (t(Text::Settings), "· Ctrl+,"),
            ),
        ];
        for (rect, icon, target, (name, key)) in buttons {
            let ghost = Ghost {
                rect,
                radius: 4.0,
                surface: self.theme.chrome,
                target,
                role: Role::Button,
                disabled: false,
            };
            self.icon_button(canvas, scale, (icon, self.theme.dim), ghost, false);
            self.tip(target, Tip::Button { name, key });
        }
    }

    /// Рисует список в панели файлов: строки `rows` (подпись и файл, о котором строка; пустой
    /// путь - строка не о файле) начиная с `top`, строка `picked` выделена.
    /// В карте попаданий: строки - `Target::Row` (`Item`).
    pub fn list<'a>(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rows: impl Iterator<Item = (&'a str, &'a Path)>,
        picked: usize,
        top: f64,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let row_height = row_height(scale);
        let left = SPACE * scale;
        let mut visible = visible_rows(top, row_height, height, usize::MAX).peekable();
        let first = visible.peek().map_or(0, |&(row, _)| row);
        for ((row, (text, path)), (_, y)) in rows.enumerate().skip(first).zip(visible) {
            let line = Rect {
                left: 0.0,
                top: y,
                width: width as f32,
                height: row_height,
            };
            let mark = match row == picked {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let ink = self.list_row(
                canvas,
                scale,
                ListRow {
                    hit: line,
                    fill: Rect {
                        left,
                        width: width as f32 - 2.0 * left,
                        ..line
                    },
                    target: Target::Row(row),
                    role: Role::Item,
                    mark,
                    under: Under::Frame,
                },
            );
            // Строка о файле начинается со значка его типа.
            let name = path.file_name().map(|name| name.to_string_lossy());
            let indent = match name {
                Some(name) => {
                    let (sign, color) = self.file_sign(&name, ink.faint);
                    self.row_icon(canvas, scale, sign, (left, y, row_height), color)
                }
                None => left,
            };
            let top = Face::Body.centered(y, row_height, scale);
            self.write(canvas, scale, Face::Body, text, (indent, top), theme.text);
        }
    }

    /// Рисует панель файлов: видимые строки дерева с отметками `marks`. Поле имени `edit`
    /// стоит в своей строке.
    /// В карте попаданий: строки дерева - `Target::Row` (`Item`), поле имени - своим полем ввода.
    pub fn tree(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (tree, edit): (&Tree, Option<TreeEdit>),
        marks: TreeMarks,
    ) {
        let TreeMarks {
            shown,
            found,
            focused,
            changed: marked,
            drop,
            cut,
        } = marks;
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let row_height = row_height(scale);
        let row_left = SPACE * scale;
        let place = (row_left, width as f32 - row_left);
        let hair = crate::paint::on_frame(&theme, HAIR);
        let step = (ICON + GAP) * scale;
        let total = tree.nodes().len() + edit.map_or(0, |edit| edit.extra());
        for (line, top) in visible_rows(tree.top(), row_height, height, total) {
            let slot = edit.map_or(Slot::Node(line), |edit| edit.slot(line));
            let (index, depth) = match slot {
                Slot::Node(index) => (Some(index), tree.nodes()[index].depth),
                _ => (None, edit.map_or(0, |edit| edit.depth)),
            };
            // Направляющие уровней вложенности.
            for level in 0..depth {
                let x = (row_left + level as f32 * step + (ICON / 2.0 - 1.0) * scale).round();
                canvas.fill(x, x + scale.round().max(1.0), top, row_height, hair);
            }
            let left = row_left + depth as f32 * step;
            let icon_top = Size::S16.top(top, row_height, scale);
            let text_left = left + 2.0 * step;
            let Some(index) = index else {
                match (slot, edit) {
                    (Slot::New, Some(edit)) => {
                        let (sign, color) = match edit.new == Some(true) {
                            true => (Icon::Folder, theme.dim),
                            false => self.file_sign(edit.input.text, theme.dim),
                        };
                        self.icons.draw(
                            canvas,
                            scale,
                            sign,
                            Size::S16,
                            (left + step, icon_top),
                            color,
                        );
                        self.tree_field(canvas, scale, (text_left, place.1, top), edit);
                    }
                    (_, Some(edit)) => self.tree_error(canvas, scale, (left + step, top), edit),
                    _ => {}
                }
                continue;
            };
            let node = &tree.nodes()[index];
            let renamed = edit.filter(|edit| edit.new.is_none() && edit.at == index);
            let line_rect = Rect {
                left: 0.0,
                top,
                width: width as f32,
                height: row_height,
            };
            if renamed.is_none() {
                let mark = match () {
                    _ if drop == Some(index) => Mark::Drop,
                    _ if (focused || found == Some(&*node.path)) && tree.is_marked(index) => {
                        Mark::Picked
                    }
                    _ if shown == Some(&node.path) => Mark::Shown,
                    _ => Mark::Plain,
                };
                let row = ListRow {
                    hit: line_rect,
                    fill: Rect {
                        left: place.0,
                        width: place.1 - place.0,
                        ..line_rect
                    },
                    target: Target::Row(index),
                    role: Role::Item,
                    mark,
                    under: Under::Frame,
                };
                self.list_row(canvas, scale, row);
            }
            let name = node.name();
            let (sign, color) = match (node.dir, node.open) {
                (true, true) => (Icon::FolderOpen, theme.dim),
                (true, false) => (Icon::Folder, theme.dim),
                _ => self.file_sign(&name, theme.dim),
            };
            if node.dir {
                let chevron = if node.open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                self.icons.draw(
                    canvas,
                    scale,
                    chevron,
                    Size::S16,
                    (left, icon_top),
                    theme.dim,
                );
            }
            self.icons.draw(
                canvas,
                scale,
                sign,
                Size::S16,
                (left + step, icon_top),
                color,
            );
            if let Some(edit) = renamed {
                self.tree_field(canvas, scale, (text_left, place.1, top), edit);
                continue;
            }
            let changed = marked.contains(&node.path);
            let color = match () {
                _ if cut.iter().any(|path| node.path.starts_with(path)) => theme.dim,
                _ if changed => theme.modified,
                _ => theme.text,
            };
            let text_top = Face::Body.centered(top, row_height, scale);
            // Имя не заходит на букву git-состояния и край строки.
            let end = match changed {
                true => place.1 - (GIT_RIGHT + GIT + GAP) * scale,
                false => place.1 - GIT_RIGHT * scale,
            };
            let name = self.fit(Face::Body, &name, end - text_left, scale);
            let named = self.write(
                canvas,
                scale,
                Face::Body,
                &*name,
                (text_left, text_top),
                color,
            );
            if changed {
                let letter = place.1 - (GIT_RIGHT + GIT) * scale;
                let laid = self.measure(Face::Small, "M", scale);
                let at = (
                    letter + (GIT * scale - laid) / 2.0,
                    Face::Small.centered(top, row_height, scale),
                );
                self.write(canvas, scale, Face::Small, "M", at, theme.modified);
            }
            // Файл с замечаниями и каталоги над ним подчёркнуты волной.
            if let Some(color) = self.wave_color(&node.path, node.dir) {
                let bottom = text_top + Face::Body.line(scale) as i32;
                crate::paint::wave(canvas, text_left, text_left + named, bottom, scale, color);
            }
        }
    }

    /// Поле имени в строке дерева с верхом `top` от `left` до `right`
    /// (`size-inline-control`, утоплено, в рамке; с ошибкой - рамка `error`).
    fn tree_field(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, right, top): (f32, f32, i32),
        edit: TreeEdit,
    ) {
        let (row, inline) = (
            row_height(scale),
            crate::paint::size(crate::paint::INLINE, scale),
        );
        let pad = crate::paint::FIELD_PAD * scale;
        let spot = FieldSpot {
            rect: Rect {
                left,
                top: top + (row as i32 - inline as i32) / 2,
                width: (right - left).max(1.0),
                height: inline,
            },
            text: (left + pad, (right - left - 2.0 * pad).max(1.0)),
            face: Face::Mono,
            frame: Some(Frame {
                radius: 4.0,
                under: self.theme.chrome,
            }),
        };
        let look = Look {
            id: 0,
            focus: true,
            error: edit.error.is_some(),
        };
        self.input_field(canvas, scale, spot, edit.input, look);
    }

    /// Строка ошибки под полем имени: значок и текст цветом `error` от `left`, верх `top`.
    fn tree_error(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, top): (f32, i32),
        edit: TreeEdit,
    ) {
        let (theme, row) = (self.theme, row_height(scale));
        let text = edit.error.unwrap_or_default();
        let icon_top = Size::S16.top(top, row, scale);
        self.icons.draw(
            canvas,
            scale,
            Icon::Warning,
            Size::S16,
            (left, icon_top),
            theme.error,
        );
        let at = (
            left + (ICON + GAP) * scale,
            Face::Caption.centered(top, row, scale),
        );
        let room = canvas.area.width as f32 - SPACE * scale - at.0;
        let text = self.fit(Face::Caption, text, room, scale);
        self.write(canvas, scale, Face::Caption, &*text, at, theme.error);
    }
}

/// Отметки строк дерева.
#[derive(Clone, Copy)]
pub struct TreeMarks<'a> {
    /// Файл показанной вкладки: подложка `shown` без фокуса.
    pub shown: Option<&'a Path>,
    /// Показанное в дереве (`show_in_tree`): подложкой выбранной, пока выделено, и без фокуса.
    pub found: Option<&'a Path>,
    /// Клавиши у панели: выделенные строки - подложкой выбранной.
    pub focused: bool,
    /// Изменённые в окне просмотра: цветом изменённого, с буквой M справа.
    pub changed: &'a HashSet<PathBuf>,
    /// Строка папки, в которую ляжет перетаскиваемое.
    pub drop: Option<usize>,
    /// Вырезанные до вставки: приглушённо, со всем содержимым.
    pub cut: &'a [PathBuf],
}

/// Поле имени в строке дерева: новое под каталогом или новое имя строки.
#[derive(Clone, Copy)]
pub struct TreeEdit<'a> {
    /// Строка поля среди показанных: у переименования - строка дерева, у нового - следующая
    /// за его каталогом (у корня - первая).
    pub at: usize,
    /// Новое: папка ли (`Some(true)`); `None` - переименование.
    pub new: Option<bool>,
    /// Уровень вложенности нового.
    pub depth: usize,
    pub input: Input<'a>,
    /// Ошибка под полем.
    pub error: Option<&'a str>,
}

/// Что в показанной строке дерева с полем имени.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    /// Строка дерева с этим номером.
    Node(usize),
    /// Строка нового.
    New,
    /// Ошибка под полем.
    Error,
}

impl TreeEdit<'_> {
    /// Сколько строк поле добавляет к дереву: строку нового и строку ошибки.
    fn extra(&self) -> usize {
        usize::from(self.new.is_some()) + usize::from(self.error.is_some())
    }

    /// Что в показанной строке `line`.
    fn slot(&self, line: usize) -> Slot {
        match line {
            _ if line < self.at => Slot::Node(line),
            _ if line == self.at && self.new.is_some() => Slot::New,
            _ if line == self.at => Slot::Node(line),
            _ if line == self.at + 1 && self.error.is_some() => Slot::Error,
            _ => Slot::Node(line - self.extra()),
        }
    }
}

/// Шапка панели файлов: переключатель того, что в панели (надписи и счётчики, включённый
/// `on`), и кнопка нового файла справа.
#[derive(Clone, Copy)]
pub struct Head<'a> {
    pub segments: &'a [(String, Option<usize>)],
    pub on: usize,
    pub add: bool,
}

/// Нажимаемое место шапки панели.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeadSpot {
    Segment(usize),
    Add,
    /// Спрятать панель файлов в полоску у края окна.
    Hide,
}

impl Painter {
    /// Левый и правый край каждого сегмента переключателя шапки.
    fn segments(&mut self, scale: f32, head: Head) -> Vec<(f32, f32)> {
        let mut left = SPACE * scale;
        (head.segments.iter())
            .map(|(label, count)| {
                let mut width = 2.0 * SEGMENT_PAD * scale + self.measure(Face::Label, label, scale);
                if let Some(count) = count {
                    width += GAP * scale + self.measure(Face::Small, count.to_string(), scale);
                }
                let place = (left, left + width);
                left += width + 2.0 * scale;

                place
            })
            .collect()
    }

    /// Левый край кнопки нового файла в шапке шириной `width`.
    fn add_left(width: usize, scale: f32) -> f32 {
        width as f32 - (SPACE + 2.0 * BUTTON + GAP) * scale
    }

    /// Рисует шапку панели файлов: переключатель (включённый сегмент на подложке) и кнопку
    /// нового файла.
    /// В карте попаданий: сегменты - `HeadSpot::Segment` (`Toggle`), кнопки - `HeadSpot::Add` и
    /// `HeadSpot::Hide` (`Button`), все в `Target::Head`.
    pub fn header(&mut self, canvas: &mut Canvas, scale: f32, head: Head) {
        let theme = self.theme;
        let width = canvas.area.width;
        let height = crate::paint::size(crate::paint::HEAD, scale);
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let side = crate::paint::size(BUTTON, scale);
        let top = (height - side) as i32 / 2;
        // Переключатель из одного варианта не показывается.
        let shown = if head.segments.len() > 1 {
            head.segments
        } else {
            &[]
        };
        let places = self.segments(scale, head);
        for (index, ((label, count), place)) in shown.iter().zip(places).enumerate() {
            let ghost = Ghost {
                rect: Rect {
                    left: place.0,
                    top,
                    width: place.1 - place.0,
                    height: side,
                },
                radius: 6.0,
                surface: theme.chrome,
                target: Target::Head(HeadSpot::Segment(index)),
                role: Role::Toggle,
                // Щелчок по показанному дереву ничего не делает.
                disabled: index == 0 && index == head.on,
            };
            let color = self.ghost(canvas, scale, ghost, index == head.on, theme.muted);
            let left = place.0 + SEGMENT_PAD * scale;
            let at = (left, Face::Label.centered(top, side, scale));
            let written = self.write(canvas, scale, Face::Label, label, at, color);
            if let Some(count) = count {
                let at = (
                    left + written + GAP * scale,
                    Face::Small.centered(top, side, scale),
                );
                self.write(canvas, scale, Face::Small, count.to_string(), at, theme.dim);
            }
        }
        if head.add {
            let left = Self::add_left(width, scale);
            let ghost = Ghost {
                rect: Rect {
                    left,
                    top,
                    width: side as f32,
                    height: side,
                },
                radius: 4.0,
                surface: theme.chrome,
                target: Target::Head(HeadSpot::Add),
                role: Role::Button,
                disabled: false,
            };
            self.icon_button(canvas, scale, (Icon::Plus, theme.muted), ghost, false);
        }
        // Кнопка, прячущая панель, - самая правая; "+" - левее неё.
        let left = width as f32 - (SPACE + BUTTON) * scale;
        let ghost = Ghost {
            rect: Rect {
                left,
                top,
                width: side as f32,
                height: side,
            },
            radius: 4.0,
            surface: theme.chrome,
            target: Target::Head(HeadSpot::Hide),
            role: Role::Button,
            disabled: false,
        };
        self.icon_button(
            canvas,
            scale,
            (Icon::ChevronLeft, theme.muted),
            ghost,
            false,
        );
    }

    /// Рисует подвал панели файлов: волосяная черта сверху и кнопка настроек - значок и
    /// надпись, подсвеченные под указателем; подвал лежит поверх дерева и списка.
    /// В карте попаданий: кнопка настроек - `Target::Footer` (`Button`).
    pub fn footer(&mut self, canvas: &mut Canvas, scale: f32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let footer = footer_height(scale);
        let top = height.saturating_sub(footer) as i32;
        canvas.fill(0.0, width as f32, top, footer, theme.chrome);
        let hair = crate::paint::on_frame(&theme, HAIR);
        canvas.fill(0.0, width as f32, top, crate::paint::size(1.0, scale), hair);
        let (left, right) = self.footer_button(scale);
        let side = crate::paint::size(BUTTON, scale);
        let button_top = top + (footer as i32 - side as i32) / 2;
        let ghost = Ghost {
            rect: Rect {
                left,
                top: button_top,
                width: right - left,
                height: side,
            },
            radius: 4.0,
            surface: theme.chrome,
            target: Target::Footer,
            role: Role::Button,
            disabled: false,
        };
        let sign = (Icon::Sliders, SETTINGS, Face::Body);
        self.labeled_button(canvas, scale, sign, ghost, theme.muted);
    }

    /// Левый и правый край кнопки настроек в подвале.
    fn footer_button(&mut self, scale: f32) -> (f32, f32) {
        let left = SPACE * scale;

        (left, left + self.labeled_width(Face::Body, SETTINGS, scale))
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::Entry;

    use super::*;
    use crate::paint::tests::editor;
    use crate::theme::Theme;

    const BACKGROUND: u32 = Theme::DARK.background;
    const STATUS_BACKGROUND: u32 = Theme::DARK.chrome;
    const SHOWN: u32 = Theme::DARK.shown;

    const WIDTH: usize = 1000;
    const HEIGHT: usize = 200;

    #[test]
    fn active_tab_and_active_tree_row_are_highlighted() {
        let mut painter = Painter::new();
        let tabs = [editor("one", ""), editor("two", "")];
        let area = Area {
            left: 100,
            top: 50,
            // Обе вкладки помещаются в один ряд при любой длине номера процесса в имени файла.
            width: 800,
            height: 36,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let canvas = &mut Canvas::new(&mut pixels, WIDTH, area);
        painter.tabs(
            canvas,
            1.0,
            &tabs,
            (1, 0, 0),
            true,
            &HashSet::new(),
            (&[], None),
            None,
            std::path::Path::new("/"),
        );
        let second = 100 + 6 + painter.tab_sizes(1.0, &tabs)[0] as usize + 1;

        // Вне области ничего не тронуто; ряд на раме, вкладка 30 на его нижней кромке: вторая -
        // цвета листа, с чертой сверху и вогнутым углом слева внизу.
        assert_eq!(pixels[49 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 99], 0);
        assert_eq!(pixels[86 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 100], STATUS_BACKGROUND);
        assert_eq!(pixels[55 * WIDTH + second + 20], STATUS_BACKGROUND);
        assert_eq!(pixels[56 * WIDTH + second + 20], Theme::DARK.accent);
        assert_eq!(pixels[60 * WIDTH + second + 20], BACKGROUND);
        assert_eq!(pixels[85 * WIDTH + second + 20], BACKGROUND);
        assert_eq!(pixels[85 * WIDTH + second - 1], BACKGROUND);
        assert_eq!(pixels[80 * WIDTH + second - 5], STATUS_BACKGROUND);
        assert_eq!(pixels[56 * WIDTH + 899], STATUS_BACKGROUND);

        let mut tree = Tree::new("/p".into());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        tree.list(
            Path::new("/p"),
            vec![entry("src", true), entry("a.rs", false)],
        );
        let area = Area {
            left: 0,
            top: 0,
            width: 200,
            height: HEIGHT,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let active = Some(Path::new("/p/a.rs"));
        let changed = HashSet::new();
        let marks = TreeMarks {
            shown: active,
            found: None,
            focused: false,
            changed: &changed,
            drop: None,
            cut: &[],
        };
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            (&tree, None),
            marks,
        );
        let row = row_height(1.0);
        assert_eq!(row, 24);

        // Подложка строки - на 6 от краёв панели.
        assert_eq!(pixels[0], STATUS_BACKGROUND);
        assert_eq!(pixels[(row + 12) * WIDTH + 2], STATUS_BACKGROUND);
        assert_eq!(pixels[(row + 12) * WIDTH + 100], SHOWN);
        assert_eq!(pixels[(2 * row + 12) * WIDTH + 100], STATUS_BACKGROUND);
        assert_eq!(pixels[200], 0);
        // В первой строке есть текст.
        assert!(
            pixels[10 * WIDTH..][..200]
                .iter()
                .any(|&pixel| pixel != STATUS_BACKGROUND)
        );
        // Папка броска - подложкой выбранной даже без фокуса.
        painter.begin();
        let mut dropped = vec![0; WIDTH * HEIGHT];
        let drop = TreeMarks {
            drop: Some(1),
            ..marks
        };
        painter.tree(
            &mut Canvas::new(&mut dropped, WIDTH, area),
            1.0,
            (&tree, None),
            drop,
        );
        assert_eq!(dropped[(row + 12) * WIDTH + 100], painter.theme.picked);
        // Показанное в дереве - подложкой выбранной и без фокуса, пока выделено.
        tree.choose("/p/src".into());
        painter.begin();
        let mut found = vec![0; WIDTH * HEIGHT];
        let marks_found = TreeMarks {
            found: Some(Path::new("/p/src")),
            ..marks
        };
        painter.tree(
            &mut Canvas::new(&mut found, WIDTH, area),
            1.0,
            (&tree, None),
            marks_found,
        );
        assert_eq!(found[12 * WIDTH + 100], painter.theme.picked);
        painter.begin();
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            (&tree, None),
            marks,
        );
        // Строки оставляют места в карте кадра во всю ширину панели.
        let hit = painter.hits().at((2.0, row as f64 * 1.5));
        assert_eq!(hit.map(|hit| hit.target), Some(Target::Row(1)));

        // Новое под каталогом в строке 0 с ошибкой: поле во второй строке, ошибка в третьей,
        // строка файла - в четвёртой.
        let input = Input {
            text: "a.rs",
            caret: Some(4),
            selection: None,
        };
        let edit = TreeEdit {
            at: 1,
            new: Some(false),
            depth: 1,
            input,
            error: Some("a.rs уже есть в этой папке"),
        };
        let slots: Vec<Slot> = (0..4).map(|line| edit.slot(line)).collect();
        assert_eq!(
            slots,
            [Slot::Node(0), Slot::New, Slot::Error, Slot::Node(1)]
        );
        painter.begin();
        let mut pixels = vec![0; WIDTH * HEIGHT];
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            (&tree, Some(edit)),
            marks,
        );
        let at = |painter: &Painter, line: usize, x: f64| {
            let hit = painter.hits().at((x, (line * row) as f64 + 12.0));
            hit.map(|hit| (hit.target, hit.role))
        };
        assert_eq!(
            at(&painter, 1, 100.0),
            Some((Target::Field(0), Role::Input))
        );
        assert_eq!(at(&painter, 2, 100.0), None);
        assert_eq!(at(&painter, 3, 100.0), Some((Target::Row(1), Role::Item)));
        // Переименование - на месте строки, без ошибки строк не прибавляется.
        let rename = TreeEdit {
            at: 1,
            new: None,
            error: None,
            ..edit
        };
        let slots: Vec<Slot> = (0..3).map(|line| rename.slot(line)).collect();
        assert_eq!(slots, [Slot::Node(0), Slot::Node(1), Slot::Node(2)]);
        painter.begin();
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            (&tree, Some(rename)),
            marks,
        );
        assert_eq!(
            at(&painter, 1, 100.0),
            Some((Target::Field(0), Role::Input))
        );
        assert_eq!(at(&painter, 0, 100.0), Some((Target::Row(0), Role::Item)));
    }
}
