//! Вкладка "Изменения" панели файлов: группы изменённых файлов и под ними сообщение коммита с
//! кнопкой.

use super::{
    FieldState, FilledButton, FilledButtonKind, GhostButton, InputView, Painter, RowBackground,
    RowState, Surface, TextBoxLayout, button::LARGE,
};
use crate::{
    draw::{Face, Fit, HAIRLINE_ALPHA, Icon, PixelRect, Rect, Size, UiStyle, layout::SPACE},
    git_status::GitStatus,
    keys::KeyAction,
    theme::Theme,
};
use pepe_core::ShownName;

/// Размеры при масштабе 1: шапка группы и поля её строки, строка файла, кнопки строк, буква
/// состояния и промежутки.
const GROUP: f32 = 36.0;
const GROUP_TOP: f32 = 8.0;
const GROUP_PAD: f32 = 16.0;
const FILE: f32 = 24.0;
/// Строка файла с пояснением под именем и высоты её рядов.
const TALL_FILE: f32 = 36.0;
const TALL_NAME: f32 = 18.0;
const NOTE: f32 = 14.0;
const BUTTON: f32 = 24.0;
const LETTER: f32 = 12.0;
const GAP: f32 = 8.0;
const DIR_GAP: f32 = 4.0;
const NAME_LEFT: f32 = 24.0;
/// Сколько места метка оставляет имени файла.
const MIN_NAME: f32 = 40.0;
/// Метка "частично".
const BADGE: f32 = 18.0;
const BADGE_PAD: f32 = 6.0;
/// Ряд под списком: с чем сравнивают рабочую копию и кнопка точки.
const BAR: f32 = 32.0;
/// Поле коммита: поля вокруг, высота поля сообщения и ряда кнопок.
const COMMIT_PAD: f32 = 12.0;
const MESSAGE: f32 = 64.0;
const COMMIT_BUTTON: f32 = 28.0;
const COMMIT_GAP: f32 = 6.0;

/// Строка списка.
#[derive(Clone, Debug, PartialEq)]
pub enum ChangeRow<'a> {
    Group {
        label: &'a str,
        count: usize,
        /// Кнопка, которая переносит всю группу.
        button: Option<Icon>,
    },
    File(ChangedFileRow<'a>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangedFileRow<'a> {
    pub name: ShownName<'a>,
    /// Директория от корня репозитория.
    pub dir: ShownName<'a>,
    pub status: GitStatus,
    /// Сколько строк добавлено и удалено.
    pub lines: (usize, usize),
    /// Подпись файла, который добавлен в индекс не целиком; пустая - её нет.
    pub badge: &'a str,
    /// Кнопка строки; видна под указателем и у выбранной.
    pub button: Option<Icon>,
    /// Значок строки; `None` - выбирается по имени файла.
    pub icon: Option<Icon>,
    /// Пояснение под именем; пустое - его нет.
    pub note: &'a str,
}

/// Какой высоты строка списка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeRowHeight {
    Group,
    File,
    /// Файл с пояснением под именем.
    TallFile,
}

impl ChangeRowHeight {
    fn pixels(self, style: &UiStyle) -> usize {
        style.scale.size(match self {
            ChangeRowHeight::Group => GROUP,
            ChangeRowHeight::File => FILE,
            ChangeRowHeight::TallFile => TALL_FILE,
        })
    }
}

impl ChangedFileRow<'_> {
    fn height(&self) -> ChangeRowHeight {
        match self.note {
            "" => ChangeRowHeight::File,
            _ => ChangeRowHeight::TallFile,
        }
    }
}

/// Нижняя часть вкладки.
pub struct ChangesFooter<'a> {
    /// С чем сравнивают рабочую копию: с коммитом или с точкой.
    pub source: &'a str,
    pub content: FooterContent<'a>,
}

pub enum FooterContent<'a> {
    Commit(CommitView<'a>),
    /// Файлы показаны с точки: что с ними сделать.
    Point {
        accept: &'a str,
        revert: &'a str,
        /// С точки ничего не изменилось.
        is_empty: bool,
    },
}

/// Сообщение и кнопка коммита.
pub struct CommitView<'a> {
    pub input: InputView<'a>,
    /// Первый видимый ряд сообщения.
    pub first_row: usize,
    pub placeholder: &'a str,
    pub has_focus: bool,
    pub label: &'a str,
    pub can_commit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangesSpot {
    Row(usize),
    /// Кнопка строки или шапки группы с этим номером.
    RowButton(usize),
    Message,
    Commit,
    /// Стрелка у кнопки коммита.
    CommitMenu,
    /// Кнопка, у которой выбирают, с чем сравнивать.
    Source,
    /// Кнопка, которая ставит точку.
    MakePoint,
    AcceptAll,
    RevertAll,
}

/// Буква состояния, как в `git status`.
pub fn status_letter(status: GitStatus) -> &'static str {
    match status {
        GitStatus::Modified => "M",
        GitStatus::Added => "A",
        GitStatus::Untracked => "U",
        GitStatus::Deleted => "D",
        GitStatus::Renamed => "R",
        GitStatus::Conflict => "!",
        GitStatus::Ignored => "",
    }
}

pub(crate) fn status_color(theme: &Theme, status: GitStatus) -> u32 {
    match status {
        GitStatus::Modified | GitStatus::Renamed => theme.modified,
        GitStatus::Added => theme.added,
        GitStatus::Untracked => theme.untracked,
        GitStatus::Deleted => theme.deleted,
        GitStatus::Conflict => theme.conflict,
        GitStatus::Ignored => theme.dim,
    }
}

/// Верх и низ каждой строки списка от его начала, в пикселях.
pub fn change_row_edges(
    style: &UiStyle,
    heights: impl Iterator<Item = ChangeRowHeight>,
) -> Vec<(f64, f64)> {
    let mut top = 0;
    let row_edges = heights.map(|height| {
        let start = top;
        top += height.pixels(style);

        (start as f64, top as f64)
    });

    row_edges.collect()
}

/// Раскладка вкладки в области `size`; места отсчитываются от её угла.
pub struct ChangesLayout {
    /// Высота списка над нижней частью.
    pub list_height: usize,
    height: usize,
    width: f32,
    source: Rect,
    point: Rect,
    /// Показаны изменения с точки: вместо сообщения и коммита - две кнопки.
    is_since_point: bool,
    pub message: TextBoxLayout,
    commit: Rect,
    menu: Rect,
}

impl ChangesLayout {
    pub fn new(
        painter: &Painter,
        area: PixelRect,
        (message, source, is_since_point): (&str, &str, bool),
    ) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size);
        let width = area.width as f32;
        let message_height = if is_since_point {
            0
        } else {
            px(MESSAGE) + px(GAP)
        };
        let commit_height = px(COMMIT_PAD) * 2 + message_height + px(COMMIT_BUTTON);
        let list_height = area.height.saturating_sub(commit_height + px(BAR));
        let bar_top = list_height as i32 + (px(BAR) - px(BUTTON)) as i32 / 2 + px(1.0) as i32;
        let (left, right) = (
            painter.scaled(COMMIT_PAD),
            width - painter.scaled(COMMIT_PAD),
        );
        let message_rect = Rect {
            left,
            top: (list_height + px(BAR)) as i32
                + if is_since_point {
                    px(COMMIT_PAD) as i32
                } else {
                    0
                },
            width: (right - left).max(1.0),
            height: if is_since_point { 0 } else { px(MESSAGE) },
        };
        let buttons_top = message_rect.top + message_height as i32;
        let point = Rect {
            left: right - painter.scaled(BUTTON),
            top: bar_top,
            width: painter.scaled(BUTTON),
            height: px(BUTTON),
        };
        let source_width = painter.width(Face::Caption, source)
            + painter.style.scale.icon(Size::S12)
            + painter.scaled(3.0 * COMMIT_GAP);
        let source = Rect {
            left: left - painter.scaled(COMMIT_GAP),
            top: bar_top,
            width: source_width.min(point.left - left).max(0.0),
            height: px(BUTTON),
        };
        if is_since_point {
            let half = ((right - left - painter.scaled(COMMIT_GAP)) / 2.0).max(0.0);
            let button = |left| Rect {
                left,
                top: buttons_top,
                width: half,
                height: px(COMMIT_BUTTON),
            };

            return ChangesLayout {
                list_height,
                height: area.height,
                width,
                source,
                point,
                is_since_point,
                message: TextBoxLayout::new(painter, message_rect, message),
                commit: button(left),
                menu: button(right - half),
            };
        }
        let menu = Rect {
            left: right - painter.scaled(COMMIT_BUTTON),
            top: buttons_top,
            width: painter.scaled(COMMIT_BUTTON),
            height: px(COMMIT_BUTTON),
        };

        ChangesLayout {
            list_height,
            height: area.height,
            width,
            source,
            point,
            is_since_point,
            message: TextBoxLayout::new(painter, message_rect, message),
            commit: Rect {
                left,
                top: buttons_top,
                width: (menu.left - painter.scaled(COMMIT_GAP) - left).max(0.0),
                height: px(COMMIT_BUTTON),
            },
            menu,
        }
    }

    /// Место кнопки строки, верх которой в точке `top` списка.
    fn row_button(&self, painter: &Painter, row: &ChangeRow, top: i32) -> Option<Rect> {
        let side = painter.style.scale.size(BUTTON);
        let button = |right: f32, top: i32| Rect {
            left: right - painter.scaled(BUTTON),
            top,
            width: painter.scaled(BUTTON),
            height: side,
        };
        match row {
            ChangeRow::Group { button: None, .. } => None,
            ChangeRow::Group { .. } => {
                let right = self.width - painter.scaled(GAP);

                Some(button(
                    right,
                    top + painter.style.scale.size(GROUP_TOP) as i32,
                ))
            }
            ChangeRow::File(file) => {
                file.button?;

                let row_height = file.height().pixels(painter.style);
                let top = top + (row_height - side) as i32 / 2;

                Some(button(self.aside_left(painter, file), top))
            }
        }
    }

    /// Левый край сведений у правого края строки файла: счётчиков строк и буквы.
    fn aside_left(&self, painter: &Painter, file: &ChangedFileRow) -> f32 {
        let letter_left = self.width - painter.scaled(SPACE + GAP + LETTER);
        let measured = |sign: char, count: usize| match count {
            0 => 0.0,
            _ => painter.width(Face::Small, &format!("{sign}{count}")),
        };
        let (added, deleted) = file.lines;
        let gap = if added > 0 && deleted > 0 {
            painter.scaled(GAP)
        } else {
            0.0
        };
        let totals = measured('+', added) + measured('-', deleted) + gap;

        letter_left - painter.scaled(GAP) - totals - painter.scaled(DIR_GAP)
    }

    /// Что под точкой `at`; `row` - строка списка под ней и верх строки.
    pub fn under(
        &self,
        painter: &Painter,
        at: (f64, f64),
        row: Option<(usize, &ChangeRow, i32)>,
    ) -> Option<ChangesSpot> {
        let [first, second] = match self.is_since_point {
            true => [ChangesSpot::AcceptAll, ChangesSpot::RevertAll],
            false => [ChangesSpot::Commit, ChangesSpot::CommitMenu],
        };
        let places = [
            (self.source, ChangesSpot::Source),
            (self.point, ChangesSpot::MakePoint),
            (self.message.rect, ChangesSpot::Message),
            (self.commit, first),
            (self.menu, second),
        ];
        if let Some((_, spot)) = places.into_iter().find(|(rect, _)| rect.contains(at)) {
            return Some(spot);
        }
        let (index, row, top) = row.filter(|_| at.1 < self.list_height as f64)?;
        let is_on_button =
            (self.row_button(painter, row, top)).is_some_and(|rect| rect.contains(at));

        match (row, is_on_button) {
            (_, true) => Some(ChangesSpot::RowButton(index)),
            (ChangeRow::File(_), false) => Some(ChangesSpot::Row(index)),
            (ChangeRow::Group { .. }, false) => None,
        }
    }

    /// Место кнопки `spot`: у неё стоят подсказка и меню.
    pub fn button_rect(
        &self,
        painter: &Painter,
        spot: ChangesSpot,
        row: Option<(&ChangeRow, i32)>,
    ) -> Option<Rect> {
        match spot {
            ChangesSpot::Commit | ChangesSpot::AcceptAll => Some(self.commit),
            ChangesSpot::CommitMenu | ChangesSpot::RevertAll => Some(self.menu),
            ChangesSpot::Source => Some(self.source),
            ChangesSpot::MakePoint => Some(self.point),
            ChangesSpot::Message => Some(self.message.rect),
            ChangesSpot::Row(_) | ChangesSpot::RowButton(_) => {
                let (row, top) = row?;

                self.row_button(painter, row, top)
            }
        }
    }

    /// Рисует видимые строки `rows` (номер, строка, верх) и поле коммита. У выбранной строки сказано,
    /// у списка ли клавиши.
    pub fn paint<'a>(
        &self,
        painter: &mut Painter,
        rows: impl Iterator<Item = (usize, ChangeRow<'a>, i32)>,
        (selected, hovered): (Option<(usize, bool)>, Option<ChangesSpot>),
        footer: &ChangesFooter,
    ) {
        let theme = painter.style.theme;
        let edges = (0.0, self.width);
        let commit_top = self.list_height as i32;
        let list = PixelRect {
            left: 0,
            top: 0,
            width: self.width as usize,
            height: self.list_height,
        };
        (painter.out).fill(edges, 0, self.height, theme.chrome);
        painter.viewport(list, |painter| {
            for (index, row, top) in rows {
                let hovered = match hovered {
                    Some(ChangesSpot::Row(row)) if row == index => Some(false),
                    Some(ChangesSpot::RowButton(row)) if row == index => Some(true),
                    _ => None,
                };
                let button = self.row_button(painter, &row, top);
                match &row {
                    ChangeRow::Group {
                        label,
                        count,
                        button: icon,
                    } => self.paint_group(painter, (label, *count), top, (*icon, button, hovered)),
                    ChangeRow::File(file) => {
                        let mark = match selected {
                            Some((selected, has_focus)) if selected == index => match has_focus {
                                true => RowState::Selected,
                                false => RowState::Shown,
                            },
                            _ => RowState::Plain,
                        };
                        self.paint_file(painter, file, top, (mark, button, hovered));
                    }
                }
            }
        });
        let hair = painter.style.on_chrome(HAIRLINE_ALPHA);
        let border = painter.style.scale.size(1.0);
        painter.out.fill(edges, commit_top, border, hair);
        self.paint_bar(painter, footer.source, hovered);
        match &footer.content {
            FooterContent::Commit(commit) => self.paint_commit(painter, commit, hovered),
            FooterContent::Point {
                accept,
                revert,
                is_empty,
            } => {
                let button = |rect, kind, label, spot| FilledButton {
                    rect,
                    kind,
                    surface: theme.chrome,
                    hovered: hovered == Some(spot),
                    disabled: *is_empty,
                    focus: false,
                    icon: None,
                    label,
                    key: None,
                };
                let primary = FilledButtonKind::Primary;
                let accept = button(self.commit, primary, *accept, ChangesSpot::AcceptAll);
                painter.centered_solid(accept, None);
                let secondary = FilledButtonKind::Secondary;
                painter.solid(button(self.menu, secondary, "", ChangesSpot::RevertAll));
                let color = if *is_empty {
                    theme.disabled
                } else {
                    theme.text
                };
                let row = (
                    (self.menu.left, self.menu.right()),
                    self.menu.top,
                    self.menu.height,
                );
                painter.write_centered((Face::Strong, revert), row, color);
            }
        }
    }

    fn paint_bar(&self, painter: &mut Painter, source: &str, hovered: Option<ChangesSpot>) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let is_hovered = |spot| hovered == Some(spot);
        let button = ghost(self.source, theme.chrome, is_hovered(ChangesSpot::Source));
        let color = painter.ghost(button, theme.muted);
        let rect = self.source;
        let icon_left = rect.right() - painter.scaled(COMMIT_GAP) - scale.icon(Size::S12);
        let left = rect.left + painter.scaled(COMMIT_GAP);
        let edges = (left, icon_left - painter.scaled(COMMIT_GAP));
        let row = (edges, rect.top, rect.height);
        painter.write_row((Face::Caption, source), row, Fit::CutEnd, color);
        let row = (icon_left, rect.top, rect.height);
        painter.icon(Icon::ChevronDown, Size::S12, row, color);
        let button = ghost(self.point, theme.chrome, is_hovered(ChangesSpot::MakePoint));
        painter.icon_button((Icon::Commit, theme.muted), button);
    }

    fn paint_group(
        &self,
        painter: &mut Painter,
        (label, count): (&str, usize),
        top: i32,
        (icon, button, hovered): (Option<Icon>, Option<Rect>, Option<bool>),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let top = top + scale.size(GROUP_TOP) as i32;
        let height = scale.size(BUTTON);
        let left = painter.scaled(SPACE + GROUP_PAD);
        let right = button.map_or(self.width, |rect| rect.left);
        let row_of = |left, right| ((left, right), top, height);
        let label = (Face::Label, label);
        // Число важнее конца подписи.
        let (count, gap) = (count.to_string(), painter.scaled(DIR_GAP));
        let label_right = right - gap - painter.width(Face::Small, &count);
        let label_row = row_of(left, label_right.max(left));
        let width = painter.write_row(label, label_row, Fit::CutEnd, theme.muted);
        let count_row = row_of(left + width + gap, right);
        painter.write_row((Face::Small, &count), count_row, Fit::CutEnd, theme.dim);
        if let Some((icon, rect)) = icon.zip(button) {
            painter.icon_button(
                (icon, theme.muted),
                ghost(rect, theme.chrome, hovered == Some(true)),
            );
        }
    }

    fn paint_file(
        &self,
        painter: &mut Painter,
        file: &ChangedFileRow,
        top: i32,
        (mark, button, hovered): (RowState, Option<Rect>, Option<bool>),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let height = file.height().pixels(painter.style);
        let left = painter.scaled(SPACE);
        let row_colors = painter.row(RowBackground {
            rect: Rect {
                left,
                top,
                width: self.width - 2.0 * left,
                height,
            },
            mark,
            hovered: hovered.is_some(),
            surface: Surface::Chrome,
        });
        let color = status_color(&theme, file.status);
        let letter_left = self.width - painter.scaled(SPACE + GAP + LETTER);
        let letter = (Face::Small, status_letter(file.status));
        let letter_edges = (letter_left, letter_left + painter.scaled(LETTER));
        painter.write_centered(letter, (letter_edges, top, height), color);
        let totals_right = letter_left - painter.scaled(GAP);
        let totals_row = ((left, totals_right), top, height);
        painter.line_totals(file.lines, totals_row);
        let mut right = self.aside_left(painter, file);
        if let Some((icon, rect)) = file.button.zip(button)
            && (mark != RowState::Plain || hovered.is_some())
        {
            let ghost = ghost(rect, row_colors.fill, hovered == Some(true));
            painter.icon_button((icon, theme.muted), ghost);
            right = rect.left;
        }
        let name_left = left + painter.scaled(NAME_LEFT);
        if !file.badge.is_empty() {
            let min_left = name_left + painter.scaled(MIN_NAME);
            let place = ((min_left, right), (top, height));
            right = self.paint_badge(painter, file.badge, place, row_colors.fill);
        }
        let (icon, icon_color) = match file.icon {
            Some(icon) => (icon, row_colors.faint),
            None => painter.file_icon(&file.name.text, row_colors.faint),
        };
        painter.icon(icon, Size::S16, (left, top, height), icon_color);
        let text_right = right - painter.scaled(DIR_GAP);
        let (top, height) = match file.note {
            "" => (top, height),
            note => {
                let (name_height, note_height) = (scale.size(TALL_NAME), scale.size(NOTE));
                let top = top + (height - name_height - note_height) as i32 / 2;
                let note_row = (
                    (name_left, text_right),
                    top + name_height as i32,
                    note_height,
                );
                painter.write_row((Face::Small, note), note_row, Fit::CutEnd, color);

                (top, name_height)
            }
        };
        let row_of = |edges| (edges, top, height);
        let name = (Face::Body, &file.name);
        let name_width =
            painter.write_name(name, row_of((name_left, text_right)), Fit::CutEnd, color);
        let mut end = name_left + name_width;
        let dir_left = end + painter.scaled(DIR_GAP);
        if !file.dir.text.is_empty() && text_right - dir_left > painter.scaled(LETTER) {
            let dir_row = row_of((dir_left, text_right));
            let dir = (Face::Caption, &file.dir);
            end = dir_left + painter.write_name(dir, dir_row, Fit::CutStart, row_colors.faint);
        }
        if file.status == GitStatus::Deleted {
            let thickness = scale.size(1.0);
            let middle = top + height as i32 / 2;
            painter.out.fill((name_left, end), middle, thickness, color);
        }
    }

    /// Рисует метку у правого края `right`; возвращает её левый край. Метка, которая не помещается
    /// правее `min_left`, не рисуется.
    fn paint_badge(
        &self,
        painter: &mut Painter,
        label: &str,
        ((min_left, right), (top, height)): ((f32, f32), (i32, usize)),
        surface: u32,
    ) -> f32 {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let badge_height = scale.size(BADGE);
        let width = painter.width(Face::Label, label) + painter.scaled(2.0 * BADGE_PAD);
        let left = right - width - painter.scaled(DIR_GAP);
        if left < min_left {
            return right;
        }
        let badge_top = top + (height - badge_height) as i32 / 2;
        let fill = crate::draw::canvas::blend(surface, theme.text, crate::draw::FILL_ACTIVE);
        let radius = painter.scaled(4.0);
        (painter.out).round(
            (left, left + width),
            (badge_top, badge_height),
            radius,
            fill,
        );
        let padding = painter.scaled(BADGE_PAD);
        let edges = (left + padding, left + width - padding);
        let row = (edges, badge_top, badge_height);
        painter.write_row((Face::Label, label), row, Fit::CutEnd, theme.muted);

        left
    }

    fn paint_commit(
        &self,
        painter: &mut Painter,
        commit: &CommitView,
        hovered: Option<ChangesSpot>,
    ) {
        let theme = painter.style.theme;
        let state = FieldState {
            focus: commit.has_focus,
            hovered: hovered == Some(ChangesSpot::Message),
            is_error: false,
        };
        let first_row_and_placeholder = (commit.first_row, commit.placeholder);
        self.message
            .paint(painter, commit.input, first_row_and_placeholder, state);
        let button = FilledButton {
            rect: self.commit,
            kind: FilledButtonKind::Primary,
            surface: theme.chrome,
            hovered: hovered == Some(ChangesSpot::Commit),
            disabled: !commit.can_commit,
            focus: false,
            icon: None,
            label: commit.label,
            key: None,
        };
        painter.centered_solid(button, Some(KeyAction::GitCommit));
        let menu_button = FilledButton {
            rect: self.menu,
            kind: FilledButtonKind::Secondary,
            hovered: hovered == Some(ChangesSpot::CommitMenu),
            disabled: false,
            label: "",
            ..button
        };
        painter.solid(menu_button);
        let icon_left =
            self.menu.left + (self.menu.width - painter.style.scale.icon(Size::S16)) / 2.0;
        let place = (icon_left, self.menu.top, self.menu.height);
        painter.icon(Icon::ChevronDown, Size::S16, place, theme.muted);
    }
}

fn ghost(rect: Rect, surface: u32, hovered: bool) -> GhostButton {
    GhostButton {
        rect,
        radius: 4.0,
        surface,
        hovered,
        is_on: false,
        disabled: false,
    }
}

impl Painter<'_> {
    /// Рисует кнопку шире её содержимого: надпись и клавиша `key` стоят посередине. Клавиша
    /// пропадает, если не помещается.
    pub(crate) fn centered_solid(&mut self, button: FilledButton, key: Option<KeyAction>) {
        // Ту же высоту сравнивает с этим пределом `solid`: в точках, а не до округления.
        let height = match button.rect.height >= self.style.scale.size(LARGE) {
            true => LARGE,
            false => 0.0,
        };
        let mut key = key;
        let mut width = self.solid_width(height, (button.icon, button.label, key));
        if width > button.rect.width {
            key = None;
            width = self.solid_width(height, (button.icon, button.label, key));
        }
        self.solid(FilledButton {
            icon: None,
            label: "",
            key: None,
            ..button
        });
        let content = Rect {
            left: button.rect.left + ((button.rect.width - width) / 2.0).max(0.0).round(),
            width: width.min(button.rect.width),
            ..button.rect
        };
        self.solid(FilledButton {
            rect: content,
            key,
            focus: false,
            ..button
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    fn file<'a>(name: &'a str, dir: &'a str) -> ChangedFileRow<'a> {
        ChangedFileRow {
            name: ShownName::plain(name),
            dir: ShownName::plain(dir),
            status: GitStatus::Modified,
            lines: (14, 2),
            badge: "",
            button: Some(Icon::Plus),
            icon: None,
            note: "",
        }
    }

    /// Содержимое кнопки во всю ширину меряется так же, как рисуется: надпись не сокращена ни при
    /// каком размере шрифта.
    #[test]
    fn label_of_a_wide_button_is_whole_at_any_font_size() {
        let fonts = Fonts::new();
        for font_size in 8..=32 {
            let mut style = DEFAULT_STYLE.clone();
            style.scale.ui = font_size as f32 / 13.0;
            let height = style.scale.size(LARGE);
            let mut out = DrawList::default();
            let mut painter = Painter {
                out: &mut out,
                style: &style,
                fonts: &fonts,
            };
            let button = FilledButton {
                rect: Rect {
                    left: 0.0,
                    top: 0,
                    width: 1000.0,
                    height,
                },
                kind: FilledButtonKind::Primary,
                surface: 0,
                hovered: false,
                disabled: false,
                focus: false,
                icon: None,
                label: "Закоммитить",
                key: None,
            };
            painter.centered_solid(button, None);
            let texts = out.texts();
            assert!(
                texts.iter().any(|it| it.text == "Закоммитить"),
                "{font_size}"
            );
        }
    }

    #[test]
    fn parts_are_found_where_they_are_drawn() {
        let fonts = Fonts::new();
        let painter = Painter {
            out: &mut DrawList::default(),
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let area = PixelRect {
            left: 0,
            top: 0,
            width: 340,
            height: 800,
        };
        let layout = ChangesLayout::new(&painter, area, ("", "", false));
        assert_eq!(layout.list_height, 800 - 156);
        let row = ChangeRow::File(file("a.rs", "src"));
        let at = |x: f32, y: i32, row| layout.under(&painter, (x.into(), y.into()), row);
        let rect = layout.row_button(&painter, &row, 48).unwrap();
        let hovered_row = Some((3, &row, 48));
        assert_eq!(
            at(rect.left + 2.0, 50, hovered_row),
            Some(ChangesSpot::RowButton(3))
        );
        assert_eq!(at(20.0, 50, hovered_row), Some(ChangesSpot::Row(3)));
        assert_eq!(at(20.0, 690, None), Some(ChangesSpot::Message));
        let commit = (layout.commit.left + 1.0, layout.commit.top + 1);
        assert_eq!(at(commit.0, commit.1, None), Some(ChangesSpot::Commit));
        let menu = (layout.menu.left + 1.0, layout.menu.top + 1);
        assert_eq!(at(menu.0, menu.1, None), Some(ChangesSpot::CommitMenu));
        let group = ChangeRow::Group {
            label: "В индексе",
            count: 3,
            button: Some(Icon::Minus),
        };
        assert_eq!(at(20.0, 10, Some((0, &group, 0))), None, "шапка группы");
        let button = layout.row_button(&painter, &group, 0).unwrap();
        let spot = at(button.left + 1.0, button.top + 1, Some((0, &group, 0)));
        assert_eq!(spot, Some(ChangesSpot::RowButton(0)));
    }

    /// Подпись группы уступает место своему числу: и в самой узкой панели оно видно.
    #[test]
    fn long_title_of_a_group_keeps_its_count() {
        let (fonts, mut out) = (Fonts::new(), DrawList::default());
        let mut painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let area = PixelRect {
            left: 0,
            top: 0,
            width: 120,
            height: 800,
        };
        let layout = ChangesLayout::new(&painter, area, ("", "", false));
        let label = "Новые файлы, показаны не все";
        let row = ChangeRow::Group {
            label,
            count: 1234,
            button: Some(Icon::Plus),
        };
        let button = layout.row_button(&painter, &row, 0);
        let parts = (Some(Icon::Plus), button, None);
        layout.paint_group(&mut painter, (label, 1234), 0, parts);
        let texts = out.texts();
        assert!(texts.iter().any(|it| it.text == "1234"));
        assert!(texts.iter().any(|it| it.text.ends_with('…')));
    }

    /// Имя, директория и сведения справа не налезают друг на друга даже в узкой панели.
    #[test]
    fn long_names_leave_room_for_the_totals() {
        let fonts = Fonts::new();
        for width in [90, 120, 150, 200, 340, 600] {
            let mut out = DrawList::default();
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            let area = PixelRect {
                left: 0,
                top: 0,
                width,
                height: 400,
            };
            let layout = ChangesLayout::new(painter, area, ("", "", false));
            let file = ChangedFileRow {
                badge: "частично",
                ..file("ОченьДлинноеИмяФайла.php", "app/Services/Security")
            };
            layout.paint_file(painter, &file, 0, (RowState::Selected, None, None));
            let texts = out.texts();
            let totals = texts.iter().find(|it| it.text == "+14").unwrap();
            let name = texts.iter().find(|it| it.text.starts_with('О'));
            assert!(name.is_none_or(|name| name.left + name.width <= totals.left));
            let directory = texts.iter().find(|it| it.text.starts_with("app"));
            if let (Some(name), Some(directory)) = (name, directory) {
                assert!(name.left + name.width <= directory.left, "{width}");
                assert!(directory.left + directory.width <= totals.left, "{width}");
            }
            assert_eq!(directory.is_some(), width > 340, "{width}");
            let badge = texts.iter().find(|it| it.text == "частично");
            assert!(
                badge.is_none_or(|badge| badge.left >= SPACE + NAME_LEFT),
                "{width}"
            );
            assert_eq!(badge.is_some(), width > 200);
            // Метка не вытесняет имя.
            assert!(
                badge.is_none() || name.is_some_and(|name| name.width > 24.0),
                "{width}"
            );
        }
    }
    #[test]
    fn note_stands_under_the_name_in_a_taller_row() {
        let fonts = Fonts::new();
        let mut out = DrawList::default();
        let painter = &mut Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let area = PixelRect {
            left: 0,
            top: 0,
            width: 340,
            height: 400,
        };
        let layout = ChangesLayout::new(painter, area, ("", "", false));
        let file = ChangedFileRow {
            note: "подмодуль",
            icon: Some(Icon::LogoGit),
            lines: (0, 0),
            ..file("storybook", "frontend")
        };
        let edges = change_row_edges(
            &DEFAULT_STYLE,
            [ChangeRowHeight::Group, file.height()].into_iter(),
        );
        assert_eq!(edges, [(0.0, 36.0), (36.0, 72.0)]);
        let button = layout.row_button(painter, &ChangeRow::File(file.clone()), 36);
        assert_eq!(button.unwrap().top, 42);
        layout.paint_file(painter, &file, 36, (RowState::Plain, None, None));
        let texts = out.texts();
        let text = |text: &str| texts.iter().find(|it| it.text == text).unwrap();
        assert_eq!(text("storybook").left, text("подмодуль").left);
        assert!(text("storybook").top < text("подмодуль").top);
        assert!(text("подмодуль").top < 72);
    }
}
