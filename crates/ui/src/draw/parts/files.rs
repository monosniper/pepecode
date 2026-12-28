//! Панель файлов: шапка, подвал, свёрнутая панель, дерево с полем имени и список файлов.

pub(crate) mod tree;

use std::path::{Path, PathBuf};

use pepe_core::Tree;

use super::{
    FieldState, GhostButton, Painter, RowBackground, RowState, Surface, status_letter, visible_rows,
};
use crate::draw::{
    DrawList, Face, FieldLayout, Fonts, HAIRLINE_ALPHA, Icon, NameColors, PixelRect, Rect, Scale,
    Size, UiStyle,
    layout::SPACE,
    name_color,
    parts::{
        field::{FIELD_PAD, FieldBorder, INLINE_FIELD_HEIGHT},
        files::tree::{
            BUTTON, FilesHeader, FilesHeaderSpot, GAP, HEADER_HEIGHT, ICON, LETTER, MIN_NAME,
            NAME_RIGHT, NodeMark, RowContent, SEGMENT_PAD, SETTINGS, TreeEdit, TreeMarks,
            foreign_color, row_height, worst_problem_under,
        },
    },
};
use crate::git_status::{GitStatus, SubmoduleState};
use crate::project_files::is_outside_project;
use crate::text::{UiText, t};

/// Раскладка шапки панели файлов. Переключатель из одного варианта не показывается.
#[derive(Clone, Debug)]
pub struct FilesHeaderLayout {
    segments: Vec<Rect>,
    add: Option<Rect>,
    hide: Option<Rect>,
}

impl FilesHeaderLayout {
    pub fn new((style, fonts): (&UiStyle, &Fonts), width: usize, header: &FilesHeader) -> Self {
        let (scale, ui) = (style.scale, style.scale.ui);
        let button_side = scale.size(BUTTON);
        let top = (scale.size(HEADER_HEIGHT) - button_side) as i32 / 2;
        let button = |left: f32, width: f32| Rect {
            left,
            top,
            width,
            height: button_side,
        };
        let mut left = SPACE * ui;
        let segments = header.segments.iter().map(|(label, count)| {
            let mut width = 2.0 * SEGMENT_PAD * ui + fonts.width(Face::Label, label, scale);
            if let Some(count) = count {
                width += GAP * ui + fonts.width(Face::Small, &count.to_string(), scale);
            }
            // Ширина считается как разность краёв, чтобы место кнопки точно продолжало предыдущее.
            let right = left + width;
            let rect = button(left, right - left);
            left += width + 2.0 * ui;

            rect
        });
        let segments: Vec<Rect> = segments.collect();
        let has_switch = segments.len() > 1;
        let right = width as f32;
        let add_left = right - (SPACE + 2.0 * BUTTON + GAP) * ui;
        let hide_left = right - (SPACE + BUTTON) * ui;

        FilesHeaderLayout {
            segments: if has_switch { segments } else { Vec::new() },
            // В узкой панели кнопки уступают место переключателю.
            add: (header.add && (!has_switch || left <= add_left))
                .then(|| button(add_left, button_side as f32)),
            hide: (!has_switch || left <= hide_left).then(|| button(hide_left, button_side as f32)),
        }
    }

    fn spot_rects(&self) -> impl Iterator<Item = (FilesHeaderSpot, Rect)> {
        let segments = self.segments.iter().enumerate();
        let segments = segments.map(|(index, rect)| (FilesHeaderSpot::Segment(index), *rect));
        let add = self.add.map(|rect| (FilesHeaderSpot::Add, rect));

        let hide = self.hide.map(|rect| (FilesHeaderSpot::Hide, rect));

        segments.chain(add).chain(hide)
    }

    /// Что под точкой.
    pub fn under(&self, at: (f64, f64)) -> Option<FilesHeaderSpot> {
        let mut spots = self.spot_rects();

        spots
            .find(|(_, rect)| rect.contains(at))
            .map(|(spot, _)| spot)
    }

    /// Место кнопки `spot`; `None`, если такой кнопки нет.
    pub fn rect(&self, spot: FilesHeaderSpot) -> Option<Rect> {
        let mut spots = self.spot_rects();

        spots
            .find(|(candidate, _)| *candidate == spot)
            .map(|(_, rect)| rect)
    }
}

/// Место кнопки настроек в подвале панели `rect`.
pub fn settings_button_rect((style, fonts): (&UiStyle, &Fonts), rect: PixelRect) -> Rect {
    let scale = style.scale;
    let footer_height = scale.size(HEADER_HEIGHT);
    let button_side = scale.size(BUTTON);
    let painter = Painter {
        out: &mut DrawList::default(),
        style,
        fonts,
    };
    let left = SPACE * scale.ui;
    let right = left + painter.labeled_width(Face::Body, t(SETTINGS));

    Rect {
        left,
        top: rect.height.saturating_sub(footer_height) as i32
            + (footer_height as i32 - button_side as i32) / 2,
        width: right - left,
        height: button_side,
    }
}

/// Места кнопок свёрнутой панели: файлы и настройки.
pub fn collapsed_panel_buttons(style: &UiStyle, rect: PixelRect) -> [Rect; 2] {
    let scale = style.scale;
    let (button_side, space) = (scale.size(BUTTON), scale.size(SPACE));
    let left = rect.left as f32 + (rect.width.saturating_sub(button_side) / 2) as f32;
    let button_at = |top: usize| Rect {
        left,
        top: top as i32,
        width: button_side as f32,
        height: button_side,
    };

    [
        button_at(rect.top + space),
        button_at((rect.top + rect.height).saturating_sub(space + button_side)),
    ]
}

/// Место поля имени в строке дерева шириной `width`: строка начинается от `top` и стоит на уровне
/// `depth`.
pub fn tree_row_field_layout(
    scale: Scale,
    width: usize,
    (depth, top): (usize, i32),
) -> FieldLayout {
    let ui = scale.ui;
    let margin = SPACE * ui;
    let step = (ICON + GAP) * ui;
    let (left, right) = (
        margin + depth as f32 * step + 2.0 * step,
        width as f32 - margin,
    );
    let (row_height, field_height) = (row_height(ui), scale.size(INLINE_FIELD_HEIGHT));

    tree_field_layout(
        scale,
        Rect {
            left,
            top: top + (row_height as i32 - field_height as i32) / 2,
            width: (right - left).max(1.0),
            height: field_height,
        },
    )
}

/// Сколько строк показывает дерево из `count` строк вместе с полем имени `edit`.
pub fn tree_rows(count: usize, edit: Option<TreeEdit>) -> usize {
    count + edit.map_or(0, |edit| edit.extra())
}

/// Какая строка дерева показана в строке `line`. `None` - там поле имени или его ошибка.
pub fn tree_node(edit: Option<TreeEdit>, line: usize) -> Option<usize> {
    let Some(edit) = edit else {
        return Some(line);
    };
    let is_renamed = !edit.creates_folder && edit.at == line;
    match edit.row_content(line) {
        RowContent::Node(index) if !is_renamed => Some(index),
        _ => None,
    }
}

/// Показана ли в строке `line` ошибка под полем имени.
pub fn is_error_row(edit: Option<TreeEdit>, line: usize) -> bool {
    edit.is_some_and(|edit| edit.row_content(line) == RowContent::Error)
}

/// Место поля имени с рамкой `rect`.
pub fn tree_field_layout(scale: Scale, rect: Rect) -> FieldLayout {
    let padding = FIELD_PAD * scale.ui;

    FieldLayout {
        rect,
        text: (rect.left + padding, (rect.width - 2.0 * padding).max(1.0)),
        face: Face::Mono,
        // Цвет под рамкой зависит от темы, его ставит `Painter::tree`.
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

/// Левый край содержимого строки дерева на уровне `depth` от края дерева.
pub fn tree_row_left(scale: Scale, depth: usize) -> f32 {
    (SPACE + depth as f32 * (ICON + GAP)) * scale.ui
}

impl Painter<'_> {
    /// Рисует шапку шириной `width`: переключатель (включённый сегмент - на подложке), кнопку
    /// нового файла и кнопку, которая сворачивает панель.
    pub fn files_head(
        &mut self,
        width: usize,
        header: &FilesHeader,
        hovered: Option<FilesHeaderSpot>,
    ) {
        let layout = FilesHeaderLayout::new((self.style, self.fonts), width, header);
        let theme = &self.style.theme;
        let scale = self.style.scale;
        self.out.fill(
            (0.0, width as f32),
            0,
            scale.size(HEADER_HEIGHT),
            theme.chrome,
        );
        let ghost_button = |rect, radius, spot| GhostButton {
            rect,
            radius,
            surface: theme.chrome,
            hovered: hovered == Some(spot),
            is_on: false,
            disabled: false,
        };
        let segments = header.segments.iter().zip(&layout.segments).enumerate();
        for (index, ((label, count), rect)) in segments {
            let is_on = index == header.active_segment;
            let button = GhostButton {
                is_on,
                ..ghost_button(*rect, 6.0, FilesHeaderSpot::Segment(index))
            };
            let color = self.ghost(button, theme.muted);
            let left = rect.left + self.scaled(SEGMENT_PAD);
            let text_top = |face: Face| scale.centered(face, rect.top, rect.height);
            let label_width = self.write(Face::Label, label, (left, text_top(Face::Label)), color);
            if let Some(count) = count {
                let left = left + label_width + self.scaled(GAP);
                self.write(
                    Face::Small,
                    &count.to_string(),
                    (left, text_top(Face::Small)),
                    theme.dim,
                );
            }
        }
        if let Some(rect) = layout.add {
            self.icon_button(
                (Icon::Plus, theme.muted),
                ghost_button(rect, 4.0, FilesHeaderSpot::Add),
            );
        }
        let hide = layout
            .hide
            .map(|rect| ghost_button(rect, 4.0, FilesHeaderSpot::Hide));
        if let Some(hide) = hide {
            self.icon_button((Icon::ChevronLeft, theme.muted), hide);
        }
    }

    /// Рисует подвал панели `rect`: волосяную черту и кнопку настроек.
    pub fn files_footer(&mut self, rect: PixelRect, hovered: bool) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let footer_height = scale.size(HEADER_HEIGHT);
        let (edges, top) = (
            (0.0, rect.width as f32),
            rect.height.saturating_sub(footer_height) as i32,
        );
        self.out.fill(edges, top, footer_height, theme.chrome);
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
        self.labeled_button((Icon::Sliders, t(SETTINGS), Face::Body), ghost, theme.muted);
    }

    /// Рисует свёрнутую панель `rect`; `hovered` - номер кнопки под указателем.
    pub fn files_rail(&mut self, rect: PixelRect, hovered: Option<usize>) {
        let theme = &self.style.theme;
        let icons = [Icon::Folder, Icon::Sliders];
        let buttons = collapsed_panel_buttons(self.style, rect)
            .into_iter()
            .zip(icons);
        for (index, (button_rect, icon)) in buttons.enumerate() {
            let ghost = GhostButton {
                rect: button_rect,
                radius: 4.0,
                surface: theme.chrome,
                hovered: hovered == Some(index),
                is_on: false,
                disabled: false,
            };
            self.icon_button((icon, theme.dim), ghost);
        }
    }

    /// Рисует список в панели файлов `rect`, прокрученный до строки `top`. У каждой строки -
    /// подпись и файл, о котором она; пустой путь - строка не о файле.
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
        let first_visible = visible.peek().map_or(0, |&(index, _)| index);
        for ((index, (text, path)), (_, row_top)) in
            rows.enumerate().skip(first_visible).zip(visible)
        {
            let row_state = match index == selected {
                true => RowState::Selected,
                false => RowState::Plain,
            };
            let row_colors = self.row(RowBackground {
                rect: Rect {
                    left,
                    top: row_top,
                    width: width as f32 - 2.0 * left,
                    height: row_height,
                },
                mark: row_state,
                hovered: hovered == Some(index),
                surface: Surface::Chrome,
            });
            let name = path.file_name().map(|name| name.to_string_lossy());
            let text_left = match name {
                Some(name) => {
                    let (icon, color) = self.file_icon(&name, row_colors.faint);

                    self.row_icon(icon, (left, row_top, row_height), color)
                }
                None => left,
            };
            let text_top = scale.centered(Face::Body, row_top, row_height);
            self.write(Face::Body, text, (text_left, text_top), theme.text);
        }
    }

    /// Рисует дерево в `rect`, прокрученное до строки `top`. Поле имени `edit` стоит в своей
    /// строке. Имена файлов с замечаниями `flagged` (по порядку путей) и директорий над ними подчёркнуты
    /// волной.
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
        let row_edges = (self.scaled(SPACE), width as f32 - self.scaled(SPACE));
        let guide_color = self.style.on_chrome(HAIRLINE_ALPHA);
        let indent = (ICON + GAP) * scale.ui;
        let total = tree_rows(tree.nodes().len(), edit);
        for (shown_line, top) in visible_rows(top, row_height, height, total) {
            let row_content = edit.map_or(RowContent::Node(shown_line), |edit| {
                edit.row_content(shown_line)
            });
            let node = match row_content {
                RowContent::Node(index) => Some((index, &tree.nodes()[index])),
                _ => None,
            };
            let depth = match node {
                Some((_, node)) => node.depth,
                None => edit.map_or(0, |edit| edit.depth),
            };
            // Вертикальные линии уровней вложенности.
            for level in 0..depth {
                let guide_left =
                    (row_edges.0 + level as f32 * indent + (ICON / 2.0 - 1.0) * scale.ui).round();
                let thickness = scale.ui.round().max(1.0);
                self.out.fill(
                    (guide_left, guide_left + thickness),
                    top,
                    row_height,
                    guide_color,
                );
            }
            let left = row_edges.0 + depth as f32 * indent;
            let text_left = left + 2.0 * indent;
            let icon_place = |x: f32| (x, top, row_height);
            let Some((index, node)) = node else {
                match (row_content, edit) {
                    (RowContent::New, Some(edit)) => {
                        let place = icon_place(left + indent);
                        self.icon(Icon::Folder, Size::S16, place, theme.dim);
                        self.tree_field((width, depth, top), edit, hovered);
                    }
                    (_, Some(edit)) => self.tree_error(width, icon_place(left + indent), edit),
                    _ => {}
                }
                continue;
            };
            let node_mark = (marks.node_mark)(&node.path);
            let is_hovered = hovered == Some(TreeSpot::Row(index));
            let mut faint = theme.dim;
            let renaming = edit.filter(|edit| !edit.creates_folder && edit.at == index);
            if renaming.is_none() {
                let is_revealed = marks.revealed_path == Some(&*node.path);
                let row_state = match () {
                    _ if marks.drop == Some(index) => RowState::Drop,
                    _ if (marks.focused || is_revealed) && tree.is_marked(index) => {
                        RowState::Selected
                    }
                    _ if marks.shown_path == Some(&*node.path) => RowState::Shown,
                    _ => RowState::Plain,
                };
                let row_colors = self.row(RowBackground {
                    rect: Rect {
                        left: row_edges.0,
                        top,
                        width: row_edges.1 - row_edges.0,
                        height: row_height,
                    },
                    mark: row_state,
                    hovered: is_hovered,
                    surface: Surface::Chrome,
                });
                faint = match is_hovered {
                    true => theme.muted,
                    false => row_colors.faint,
                };
            }
            let is_missing =
                node_mark == Some(NodeMark::Submodule(SubmoduleState::Missing)) && !node.open;
            let name = node.name();
            let (icon, color) = match (node.dir, node.open) {
                _ if is_missing => (Icon::LogoGit, theme.dim),
                _ if matches!(node_mark, Some(NodeMark::Submodule(_))) => {
                    (Icon::LogoGit, theme.muted)
                }
                (true, true) => (Icon::FolderOpen, theme.dim),
                (true, false) => (Icon::Folder, theme.dim),
                _ => self.file_icon(&name, theme.dim),
            };
            if node.dir && !is_missing {
                let chevron = match node.open {
                    true => Icon::ChevronDown,
                    false => Icon::ChevronRight,
                };
                self.icon(chevron, Size::S16, icon_place(left), theme.dim);
            }
            self.icon(icon, Size::S16, icon_place(left + indent), color);
            if let Some(edit) = renaming {
                self.tree_field((width, depth, top), edit, hovered);
                continue;
            }
            let color = match names {
                _ if marks
                    .cut_paths
                    .iter()
                    .any(|path| node.path.starts_with(path)) =>
                {
                    theme.dim
                }
                _ if is_missing => theme.dim,
                Some(names) => {
                    let is_shifted =
                        node_mark == Some(NodeMark::Submodule(SubmoduleState::Shifted));
                    let base_color = if is_shifted {
                        theme.modified
                    } else {
                        theme.text
                    };

                    name_color(theme, names, (&node.path, node.dir), base_color)
                }
                None if is_outside_project(&node.path, tree.root()) => {
                    foreign_color(theme, theme.text)
                }
                None => theme.text,
            };
            let mut name_right = row_edges.1 - self.scaled(NAME_RIGHT);
            if let Some(node_mark) = node_mark {
                let wanted = self.width(Face::Body, &name).min(self.scaled(MIN_NAME));
                let place = ((text_left + wanted, name_right), (top, row_height));
                name_right = self.node_mark(node_mark, place, faint);
            }
            let name = self
                .fonts
                .fit(Face::Body, &name, name_right - text_left, scale);
            let name_top = scale.centered(Face::Body, top, row_height);
            self.out.text(&name, (text_left, name_top), color);
            if let Some(error) = worst_problem_under(flagged, &node.path, node.dir) {
                let bottom = name_top + scale.line(Face::Body) as i32;
                self.wave((text_left, text_left + name.width()), bottom, error);
            }
        }
    }

    /// Рисует метку строки у правого края места `(left, right)`; возвращает её левый край с
    /// промежутком перед ней. Метка, которая не помещается, не рисуется.
    fn node_mark(
        &mut self,
        node_mark: NodeMark,
        ((left, mut right), (top, height)): ((f32, f32), (i32, usize)),
        faint: u32,
    ) -> f32 {
        let theme = &self.style.theme;
        let (label, color, letter) = match node_mark {
            NodeMark::Submodule(SubmoduleState::Recorded) => return right,
            NodeMark::Submodule(SubmoduleState::Shifted) => (
                UiText::SubmoduleShifted,
                theme.modified,
                status_letter(GitStatus::Modified),
            ),
            NodeMark::Submodule(SubmoduleState::Missing) => (UiText::SubmoduleMissing, faint, ""),
            NodeMark::LfsPointer => (UiText::LfsRowMark, faint, ""),
        };
        let gap = self.scaled(GAP);
        let letter_room = match letter {
            "" => 0.0,
            _ => self.scaled(LETTER) + gap,
        };
        if right - letter_room - self.width(Face::Mark, t(label)) - gap < left {
            return right;
        }
        if !letter.is_empty() {
            let inset = (self.scaled(LETTER) - self.width(Face::Small, letter)) / 2.0;
            self.row_aside((Face::Small, letter), (right - inset, top, height), color);
            right -= letter_room;
        }

        self.row_aside((Face::Mark, t(label)), (right, top, height), color) - gap
    }

    fn tree_field(
        &mut self,
        (width, depth, top): (usize, usize, i32),
        edit: TreeEdit,
        hovered: Option<TreeSpot>,
    ) {
        let mut layout = tree_row_field_layout(self.style.scale, width, (depth, top));
        if let Some(frame) = &mut layout.frame {
            frame.surface_color = self.style.theme.chrome;
        }
        let state = FieldState {
            focus: true,
            hovered: hovered == Some(TreeSpot::Field),
            is_error: edit.error.is_some(),
        };
        self.field(layout, edit.input, state);
    }

    /// Рисует строку ошибки под полем имени.
    fn tree_error(
        &mut self,
        width: usize,
        (left, top, row_height): (f32, i32, usize),
        edit: TreeEdit,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        self.icon(
            Icon::Warning,
            Size::S16,
            (left, top, row_height),
            theme.error,
        );
        let left = left + self.scaled(ICON + GAP);
        let max_width = width as f32 - self.scaled(SPACE) - left;
        let text = edit.error.unwrap_or_default();
        let line = self.fonts.fit(Face::Caption, text, max_width, scale);
        let text_top = scale.centered(Face::Caption, top, row_height);
        self.out.text(&line, (left, text_top), theme.error);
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
        let header = |segments| FilesHeader {
            segments,
            active_segment: 0,
            add,
        };
        let without_switch = FilesHeaderLayout::new((style, &fonts), 272, &header(&segments[..1]));
        let spot_at = |layout: &FilesHeaderLayout, x| layout.under((x, 18.0));
        assert_eq!(
            spot_at(&without_switch, 20.0),
            None,
            "переключатель из одного варианта"
        );
        assert_eq!(spot_at(&without_switch, 255.0), Some(FilesHeaderSpot::Hide));
        assert_eq!(spot_at(&without_switch, 225.0), Some(FilesHeaderSpot::Add));
        assert_eq!(without_switch.under((255.0, 2.0)), None);
        assert_eq!(without_switch.rect(FilesHeaderSpot::Segment(0)), None);
        let with_switch = FilesHeaderLayout::new((style, &fonts), 272, &header(&segments));
        assert_eq!(
            spot_at(&with_switch, 20.0),
            Some(FilesHeaderSpot::Segment(0))
        );
        assert_eq!(
            spot_at(&with_switch, 80.0),
            Some(FilesHeaderSpot::Segment(1))
        );
    }

    #[test]
    fn head_marks_the_chosen_segment_and_the_one_under_the_pointer() {
        use crate::draw::{DEFAULT_STYLE, DrawList, Item};
        let segments = [("Файлы".to_owned(), None), ("Список".to_owned(), Some(3))];
        let header = FilesHeader {
            segments: &segments,
            active_segment: 0,
            add: true,
        };
        let fonts = Fonts::new();
        let marks = |hovered| {
            let mut out = DrawList::default();
            let mut painter = Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            painter.files_head(272, &header, hovered);
            let texts: Vec<_> = out.texts().iter().map(|it| it.text).collect();
            assert_eq!(texts, ["Файлы", "Список", "3"]);
            let icons = out.items().iter();
            let icons = icons.filter(|item| matches!(item, Item::Icon { .. }));
            assert_eq!(icons.count(), 2);
            let items = out.items().iter();

            items
                .filter_map(|item| match item {
                    Item::Round { edges, .. } => Some(edges.0),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let layout = FilesHeaderLayout::new((&DEFAULT_STYLE, &fonts), 272, &header);
        let left = |spot| layout.rect(spot).unwrap().left;
        let (chosen, other) = (FilesHeaderSpot::Segment(0), FilesHeaderSpot::Segment(1));
        assert_eq!(marks(None), [left(chosen)]);
        assert_eq!(marks(Some(other)), [left(chosen), left(other)]);
        for spot in [FilesHeaderSpot::Hide, FilesHeaderSpot::Add] {
            assert_eq!(marks(Some(spot)), [left(chosen), left(spot)]);
        }
    }
}
