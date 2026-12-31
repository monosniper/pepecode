//! Предпросмотр переименования: дерево мест с отметками и выбранное место - как было и как станет.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Buffer, Snapshot, TAB_WIDTH, TextPosition};
use pepe_lib::infra::util::{folder, name};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{
            CheckState, DiffRow, DiffSide, DiffView, Painter, RenameFocus, RenamePreview,
            RenamePreviewLayout, RenamePreviewSpot, RenameRow, diff_row_edges, rename_row_edges,
        },
    },
    syntax::{FileHighlight, LineSpans, Span},
    text::{Phrase, UiText, t},
};

use super::{
    SymbolRename,
    field::RenameField,
    msg::{PlaceKind, PlannedFile, PlannedPlace, RenamePlan},
    plan::apply_edits,
};
use crate::{
    config::view::{IndentationSetting, Style},
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceView, Point,
            Project, Rect, Window,
        },
    },
    highlighting::msg::FileLineColors,
    texts::view::Text,
    widget::{
        list::{List, Rows},
        with_measuring_pen,
    },
};

pub(super) const PREVIEW_AREA: AreaKey = AreaKey {
    component: ComponentId::SymbolRename,
    area: AreaId::RenamePreview,
};

const ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ButtonPress,
    KeyAction::ChoicePrev,
    KeyAction::ChoiceNext,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
    KeyAction::CodeNextChange,
    KeyAction::CodePrevChange,
];

/// Кнопки окна.
const CANCEL: usize = 0;
const ONLY_HERE: usize = 1;
const EVERYWHERE: usize = 2;
const BUTTON_COUNT: usize = 3;

/// Сколько строк вокруг выбранного места видно справа.
const CONTEXT_LINES: usize = 3;

/// Строка дерева: группа, файл плана или его место.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TreeRow {
    Group(PlaceKind),
    File(PlaceKind, usize),
    Place(usize, usize),
}

pub(super) struct Preview {
    path: PathBuf,
    /// Место имени, от которого начали.
    at: TextPosition,
    old_name: String,
    new_name: String,
    plan: RenamePlan,
    colors: HashMap<PathBuf, FileLineColors>,
    /// Раскрытые файлы каждой группы.
    expanded_files: BTreeSet<(PlaceKind, usize)>,
    rows: Vec<TreeRow>,
    list: List,
    focus: RenameFocus,
}

/// Строки вокруг места до замены и после неё, с цветами.
struct Excerpt {
    old: Snapshot,
    new: Snapshot,
    old_colors: FileHighlight,
    new_colors: FileHighlight,
    /// Номер первой строки в файле.
    first_line: usize,
    rows: Vec<DiffRow>,
    /// Конец нового имени: его видно и в длинной строке.
    name_end: usize,
}

/// Надпись строки дерева: строка файла без отступа, её цвета и где в ней имя.
type PlaceText = (String, Vec<Span>, (usize, usize));

fn check_of(places: impl Iterator<Item = bool>) -> CheckState {
    let (mut has_on, mut has_off) = (false, false);
    for is_checked in places {
        has_on |= is_checked;
        has_off |= !is_checked;
    }
    match (has_on, has_off) {
        (true, true) => CheckState::Mixed,
        (true, false) => CheckState::On,
        _ => CheckState::Off,
    }
}

/// Цвета строки, в которой байты `start..end` заменены текстом длиной `new_len`.
fn spans_after(spans: &[Span], (start, end): (usize, usize), new_len: usize) -> LineSpans {
    let (start, end, new_len) = (start as u32, end as u32, new_len as u32);
    let shifted_byte = |byte: u32| match byte {
        byte if byte >= end => byte - end + start + new_len,
        byte if byte > start => start + new_len,
        byte => byte,
    };

    (spans.iter())
        .map(|&(from, to, kind)| (shifted_byte(from), shifted_byte(to), kind))
        .filter(|(from, to, _)| from < to)
        .collect()
}

/// Байт символа `column` строки.
fn byte_at(line: &str, column: usize) -> usize {
    line.char_indices()
        .nth(column)
        .map_or(line.len(), |(byte, _)| byte)
}

/// Ширина таба в файле плана: такая же, с какой он показан во вкладке.
fn tab_width(file: &PlannedFile, views: &ViewReader) -> usize {
    if let Some(text) = views.read::<Text>(&file.path) {
        return text.indentation.tab_width;
    }
    let (setting, language) = (views.read::<IndentationSetting>(&()))
        .map(|it| {
            let (path, text) = (&file.path, &file.snapshot);

            (it.of_file(path, text), it.language_default(path, text))
        })
        .unwrap_or_default();

    (file.editorconfig.or(setting).or(language).resolve()).tab_width
}

impl Preview {
    pub(super) fn new(
        field: RenameField,
        plan: RenamePlan,
        colors: HashMap<PathBuf, FileLineColors>,
    ) -> Self {
        let mut preview = Preview {
            new_name: field.field.text().trim().to_owned(),
            path: field.request.path,
            at: field.start,
            old_name: field.old_name,
            plan,
            colors,
            expanded_files: BTreeSet::new(),
            rows: Vec::new(),
            list: List::new(0),
            focus: RenameFocus::Tree,
        };
        let own_place = (preview.plan.files.iter().enumerate())
            .find(|(_, file)| file.path == preview.path)
            .and_then(|(index, file)| {
                let place = file
                    .places
                    .iter()
                    .position(|place| place.start == preview.at)?;

                Some((index, place))
            });
        if let Some((file, place)) = own_place {
            let kind = preview.plan.files[file].places[place].kind;
            preview.expanded_files.insert((kind, file));
        }
        preview.update_rows();
        let row = own_place.map(|(file, place)| TreeRow::Place(file, place));
        let selected_index = (preview.rows.iter()).position(|it| Some(*it) == row);
        preview.list = List::new(selected_index.unwrap_or(0));

        preview
    }

    pub(super) fn own_path(&self) -> &PathBuf {
        &self.path
    }

    pub(super) fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.list.animation_end(now)
    }

    fn update_rows(&mut self) {
        let mut rows = Vec::new();
        for kind in [PlaceKind::Code, PlaceKind::Text] {
            let files: Vec<usize> = (0..self.plan.files.len())
                .filter(|&file| self.places(kind, file).next().is_some())
                .collect();
            if files.is_empty() {
                continue;
            }
            rows.push(TreeRow::Group(kind));
            for file in files {
                rows.push(TreeRow::File(kind, file));
                if self.expanded_files.contains(&(kind, file)) {
                    let places = self.places(kind, file);
                    rows.extend(places.map(|(place, _)| TreeRow::Place(file, place)));
                }
            }
        }
        self.rows = rows;
    }

    /// Места вида `kind` в файле плана с номером `file`.
    fn places(&self, kind: PlaceKind, file: usize) -> impl Iterator<Item = (usize, &PlannedPlace)> {
        let places = self.plan.files[file].places.iter().enumerate();

        places.filter(move |(_, place)| place.kind == kind)
    }

    /// Отметки всех мест строки `row`.
    fn check(&self, row: TreeRow) -> CheckState {
        match row {
            TreeRow::Group(kind) => check_of(
                (self.plan.files.iter().flat_map(|file| &file.places))
                    .filter(|place| place.kind == kind)
                    .map(|place| place.is_checked),
            ),
            TreeRow::File(kind, file) => {
                check_of(self.places(kind, file).map(|(_, place)| place.is_checked))
            }
            TreeRow::Place(file, place) => {
                check_of([self.plan.files[file].places[place].is_checked].into_iter())
            }
        }
    }

    /// Ставит или снимает отметку у строки и всего, что под ней; частичная становится полной.
    fn toggle(&mut self, row: usize) {
        let Some(&row) = self.rows.get(row) else {
            return;
        };
        let is_checked = self.check(row) != CheckState::On;
        for (index, file) in self.plan.files.iter_mut().enumerate() {
            for (place_index, place) in file.places.iter_mut().enumerate() {
                let is_under = match row {
                    TreeRow::Group(kind) => place.kind == kind,
                    TreeRow::File(kind, file) => place.kind == kind && index == file,
                    TreeRow::Place(file, place) => (index, place_index) == (file, place),
                };
                if is_under {
                    place.is_checked = is_checked;
                }
            }
        }
    }

    /// Раскрывает или сворачивает файл строки `row`.
    fn set_open(&mut self, row: usize, is_open: bool) {
        if let Some(&TreeRow::File(kind, file)) = self.rows.get(row) {
            match is_open {
                true => _ = self.expanded_files.insert((kind, file)),
                false => _ = self.expanded_files.remove(&(kind, file)),
            }
            self.update_rows();
        }
    }

    fn is_open(&self, row: usize) -> bool {
        matches!(self.rows.get(row), Some(&TreeRow::File(kind, file))
            if self.expanded_files.contains(&(kind, file)))
    }

    /// Место, которое показано справа: выбранное, а у файла и группы - первое под ними.
    fn shown_place(&self) -> Option<(usize, usize)> {
        let first = |kind, file| Some((file, self.places(kind, file).next()?.0));
        match *self.rows.get(self.list.selected())? {
            TreeRow::Place(file, place) => Some((file, place)),
            TreeRow::File(kind, file) => first(kind, file),
            TreeRow::Group(kind) => (0..self.plan.files.len()).find_map(|file| first(kind, file)),
        }
    }

    /// Все места в порядке дерева, раскрыты их файлы или нет.
    fn all_places(&self) -> Vec<(PlaceKind, usize, usize)> {
        let kinds = [PlaceKind::Code, PlaceKind::Text].into_iter();
        let places = kinds.flat_map(|kind| {
            let files = 0..self.plan.files.len();

            files.flat_map(move |file| {
                (self.places(kind, file)).map(move |(place, _)| (kind, file, place))
            })
        });

        places.collect()
    }

    /// Строка соседнего места: его файл раскрывается. За последним идёт первое.
    fn next_place(&mut self, is_forward: bool) -> Option<usize> {
        let places = self.all_places();
        let shown = self.shown_place()?;
        let current = (places.iter()).position(|&(_, file, place)| (file, place) == shown)?;
        let selected = self.rows.get(self.list.selected());
        let is_place = matches!(selected, Some(TreeRow::Place(..)));
        // У файла и группы показано их первое место: шаг вперёд ведёт к нему.
        let next = match (is_forward, is_place) {
            (true, true) => (current + 1) % places.len(),
            (true, false) => current,
            (false, _) => (current + places.len() - 1) % places.len(),
        };
        let (kind, file, place) = places[next];
        self.expanded_files.insert((kind, file));
        self.update_rows();

        (self.rows.iter()).position(|row| *row == TreeRow::Place(file, place))
    }

    fn line_spans(&self, path: &Path, line: usize) -> Vec<Span> {
        let colors = self.colors.get(path).and_then(Option::as_ref);
        let spans = colors.and_then(|colors| colors.get(line));

        spans.map_or_else(Vec::new, |spans| spans.to_vec())
    }

    fn place_text(&self, file: usize, place: usize) -> PlaceText {
        let file = &self.plan.files[file];
        let place = &file.places[place];
        let line = file.snapshot.line(place.start.line);
        let text = line.trim_start();
        let indent = line.len() - text.len();
        let indent_chars = line.chars().count() - text.chars().count();
        let spans = self.line_spans(&file.path, place.start.line).into_iter();
        let unindented = |byte: u32| (byte as usize).saturating_sub(indent) as u32;
        let spans = spans.map(|(from, to, kind)| (unindented(from), unindented(to), kind));
        let end = match place.end.line == place.start.line {
            true => place.end.column,
            false => line.chars().count(),
        };
        let name_columns = (
            place.start.column.saturating_sub(indent_chars),
            end.saturating_sub(indent_chars),
        );

        (
            text.trim_end().to_owned(),
            spans.filter(|(from, to, _)| from < to).collect(),
            name_columns,
        )
    }

    /// Строки вокруг места с одной этой заменой.
    fn excerpt(&self, (file, place): (usize, usize)) -> Excerpt {
        let file = &self.plan.files[file];
        let place = &file.places[place];
        let line_count = file.snapshot.line_count();
        let first_line = place.start.line.saturating_sub(CONTEXT_LINES);
        let last_line = (place.end.line + CONTEXT_LINES).min(line_count - 1);
        let lines: Vec<String> = (first_line..=last_line)
            .map(|line| file.snapshot.line(line))
            .collect();
        let old = Buffer::decoded(&file.path, lines.join("\n").as_bytes(), None).snapshot();
        let here = |at: TextPosition| TextPosition {
            line: at.line - first_line,
            ..at
        };
        let (start, end) = (here(place.start), here(place.end));
        let new = apply_edits(&old, vec![(start, end, place.new_text.clone())]);
        let old_colors: FileHighlight = (first_line..=last_line)
            .map(|line| self.line_spans(&file.path, line).into())
            .collect();
        let mut new_colors = old_colors.clone();
        let is_one_line = start.line == end.line && !place.new_text.contains('\n');
        if is_one_line && let Some(spans) = old_colors.get(start.line) {
            let line = &lines[start.line];
            let bytes = (byte_at(line, start.column), byte_at(line, end.column));
            let spans = spans_after(spans, bytes, place.new_text.len());
            new_colors.replace(start.line..start.line + 1, [spans]);
        }
        let changed = end.line - start.line + 1;
        let new_changed = new.line_count() + changed - old.line_count();
        let same = |line: usize| match line < start.line {
            true => DiffRow::Same {
                old: line,
                new: line,
            },
            false => DiffRow::Same {
                old: line,
                new: line + new_changed - changed,
            },
        };
        let pair = |line: usize| (changed == new_changed).then_some(line);
        let changed_lines = start.line..start.line + changed;
        let new_lines = start.line..start.line + new_changed;
        let rows = (0..start.line)
            .map(same)
            .chain(changed_lines.map(|line| DiffRow::Old {
                line,
                pair: pair(line),
                change: 0,
            }))
            .chain(new_lines.map(|line| DiffRow::New {
                line,
                pair: pair(line),
                change: 0,
            }))
            .chain((end.line + 1..old.line_count()).map(same));

        Excerpt {
            rows: rows.collect(),
            name_end: start.column + place.new_text.chars().count(),
            old,
            new,
            old_colors,
            new_colors,
            first_line,
        }
    }

    /// Описание окна, по которому оно рисуется и ищется место под указателем.
    fn with<R>(
        &self,
        (now, painter, layout): (Instant, &Painter, &RenamePreviewLayout),
        views: &ViewReader,
        callback: impl FnOnce(&RenamePreview) -> R,
    ) -> R {
        let project = views.read::<Project>(&());
        let files: Vec<(String, String)> = (self.plan.files.iter())
            .map(|file| {
                let root = project.map_or(Path::new(""), PathBuf::as_path);

                (name(&file.path), folder(&file.path, root))
            })
            .collect();
        let texts: Vec<Option<PlaceText>> = (self.rows.iter())
            .map(|row| match *row {
                TreeRow::Place(file, place) => Some(self.place_text(file, place)),
                _ => None,
            })
            .collect();
        let rows: Vec<RenameRow> = (self.rows.iter().zip(&texts))
            .map(|(row, text)| self.tree_row(*row, text.as_ref(), &files))
            .collect();
        let edges = self.edges(painter.style);
        let shown = self.shown_place();
        let excerpt = shown.map(|shown| self.excerpt(shown));
        let diff_edges = excerpt
            .as_ref()
            .map(|excerpt| diff_row_edges(painter.style, &excerpt.rows));
        let shown_tab_width = shown.map_or(TAB_WIDTH, |(file, _)| {
            tab_width(&self.plan.files[file], views)
        });
        let mut diff = (excerpt.as_ref().zip(diff_edges.as_ref())).map(|(excerpt, edges)| {
            let side = |text, colors| DiffSide {
                text,
                colors: Some(colors),
            };

            DiffView {
                old: side(&excerpt.old, &excerpt.old_colors),
                new: side(&excerpt.new, &excerpt.new_colors),
                first_line: excerpt.first_line,
                rows: &excerpt.rows,
                edges,
                is_split: false,
                top: 0.0,
                left: 0.0,
                tab_width: shown_tab_width,
                revert_label: None,
                hovered: None,
                removed_note: None,
            }
        });
        if let (Some(diff), Some(excerpt)) = (&mut diff, &excerpt) {
            // Имя в конце длинной строки остаётся на виду.
            let width = layout.diff_rect(painter).width as f32;
            diff.left = diff.max_left(painter, width, excerpt.name_end);
        }
        let about = shown.map_or(String::new(), |(file, place)| {
            let line = self.plan.files[file].places[place].start.line + 1;
            let line = Phrase::AtLine(line).to_string();
            match files[file].1.as_str() {
                "" => format!(" · {line}"),
                dir => format!(" · {} · {line}", dir.trim_end_matches('/')),
            }
        });
        let (count, file_count) = self.plan.checked_counts();
        let counter = Phrase::RenameChecked {
            count,
            files: file_count,
        }
        .to_string();
        let key = painter.style.keys.get(KeyAction::CodeNextChange);
        let hint = match key {
            "" => String::new(),
            key => Phrase::NextPlace(key.into()).to_string(),
        };

        callback(&RenamePreview {
            title: t(UiText::RenamePreviewTitle),
            names: (&self.old_name, &self.new_name),
            counter: &counter,
            rows: &rows,
            edges: &edges,
            selected: self.list.selected(),
            scroll_offset: self.list.drawn_top(now),
            place: (shown.map_or("", |(file, _)| &files[file].0), &about),
            place_hint: &hint,
            diff,
            note: t(UiText::SpaceTogglesMark),
            buttons: button_labels(),
            nothing_checked: count == 0,
            focus: self.focus,
        })
    }

    fn tree_row<'a>(
        &self,
        row: TreeRow,
        text: Option<&'a PlaceText>,
        files: &'a [(String, String)],
    ) -> RenameRow<'a> {
        let check = self.check(row);
        match row {
            TreeRow::Group(kind) => {
                let of_kind = |place: &&PlannedPlace| place.kind == kind;
                let places = || self.plan.files.iter().flat_map(|file| &file.places);
                let count = places().filter(of_kind).count();
                let checked = places().filter(of_kind).filter(|it| it.is_checked).count();
                let has_places = |file: &&super::msg::PlannedFile| {
                    file.places.iter().any(|place| place.kind == kind)
                };

                RenameRow::Group {
                    title: t(match kind {
                        PlaceKind::Code => UiText::PlacesInCode,
                        PlaceKind::Text => UiText::PlacesInText,
                    }),
                    counts: Phrase::PlacesInGroup {
                        checked,
                        count,
                        files: self.plan.files.iter().filter(has_places).count(),
                    }
                    .to_string(),
                    check,
                }
            }
            TreeRow::File(kind, file) => RenameRow::File {
                name: &files[file].0,
                dir: files[file].1.trim_end_matches('/'),
                count: self.places(kind, file).count(),
                is_open: self.expanded_files.contains(&(kind, file)),
                check,
            },
            TreeRow::Place(file, place) => {
                let (code, spans, name_columns) = text.expect("у места есть строка");

                RenameRow::Place {
                    line: self.plan.files[file].places[place].start.line + 1,
                    code: (code, spans, *name_columns),
                    check,
                }
            }
        }
    }

    fn edges(&self, style: &UiStyle) -> Vec<(f64, f64)> {
        let is_group = |row: &TreeRow| matches!(row, TreeRow::Group(_));

        rename_row_edges(style, self.rows.iter().map(is_group))
    }
}

fn button_labels() -> [&'static str; BUTTON_COUNT] {
    [
        UiText::RenameCancelButton,
        UiText::OnlyHere,
        UiText::RenameEverywhere,
    ]
    .map(t)
}

impl ComputeView<Area> for Preview {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Modal,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: false,
                click_through: false,
            })
        }
    }
}

impl ComputeView<Place> for Preview {
    /// Занимает всё окно: под предпросмотром затемнение.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Style>(&());
        let window = views.read::<Window>(&());

        window.map_or(PlaceView::default(), |window| {
            Rect::new(0.0, 0.0, window.width, window.height).into()
        })
    }
}

impl SymbolRename {
    /// Высота видимой части дерева и верх и низ его строк.
    fn tree_extent(&self, views: &ViewReader) -> Option<(f64, Vec<(f64, f64)>)> {
        let preview = self.preview.get(&())?;
        let area = views.place(&PREVIEW_AREA)?.1.rect.area();

        with_measuring_pen(views.style(), views.fonts(), |painter| {
            let layout = RenamePreviewLayout::new(painter, button_labels(), area);
            let height = layout.tree_height(painter) as f64;

            Some((height, preview.edges(painter.style)))
        })
    }

    /// Делает с деревом то, что просят, и передаёт его строки: они могут смениться.
    fn with_tree(&mut self, cx: &mut Cx<Self>, change: impl FnOnce(&mut Preview, Rows, Instant)) {
        let Some((height, edges)) = self.tree_extent(&cx.views()) else {
            return;
        };
        let bottom = edges.last().map_or(0.0, |edges| edges.1);
        let row_height = edges.last().map_or(1.0, |edges| edges.1 - edges.0);
        let rows = Rows::Uneven {
            edges: &edges,
            page: ((height / row_height) as usize).max(1),
            view: height,
            max_top: (bottom - height).max(0.0),
        };
        let now = cx.now;
        if let Some(preview) = self.preview.get_mut(&(), cx) {
            change(preview, rows, now);
        }
    }

    fn select_row(&mut self, row: usize, cx: &mut Cx<Self>) {
        self.with_tree(cx, |preview, rows, now| {
            preview.focus = RenameFocus::Tree;
            preview.list.select(row, rows, now);
        });
    }

    fn close_preview(&mut self, cx: &mut Cx<Self>) {
        self.preview.remove(&(), cx);
        super::withdraw_message(cx);
    }

    fn press_button(&mut self, button: usize, cx: &mut Cx<Self>) {
        let Some(preview) = self.preview.get(&()) else {
            return;
        };
        if button == EVERYWHERE && preview.plan.checked_counts().0 == 0 {
            return;
        }
        let Some(mut preview) = self.preview.remove(&(), cx) else {
            return;
        };
        let own_caret = (preview.path.clone(), preview.at);
        match button {
            CANCEL => super::withdraw_message(cx),
            ONLY_HERE => {
                for file in &mut preview.plan.files {
                    for place in &mut file.places {
                        place.is_checked = file.path == preview.path && place.start == preview.at;
                    }
                }
                self.prepare(preview.plan, own_caret, cx);
            }
            _ => self.prepare(preview.plan, own_caret, cx),
        }
    }

    fn preview_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(preview) = self.preview.get(&()) else {
            return;
        };
        let (row, focus) = (preview.list.selected(), preview.focus);
        match (action, focus) {
            (KeyAction::CommonCancel, _) => self.close_preview(cx),
            (KeyAction::ListAccept, RenameFocus::Tree) => self.press_button(EVERYWHERE, cx),
            (KeyAction::ListAccept | KeyAction::ButtonPress, RenameFocus::Button(button)) => {
                self.press_button(button, cx);
            }
            (KeyAction::ButtonPress, RenameFocus::Tree) => {
                if let Some(preview) = self.preview.get_mut(&(), cx) {
                    preview.toggle(row);
                }
            }
            (KeyAction::FocusNext | KeyAction::FocusPrev, _) => {
                let count = BUTTON_COUNT + 1;
                let current = match focus {
                    RenameFocus::Tree => 0,
                    RenameFocus::Button(button) => button + 1,
                };
                let step = if action == KeyAction::FocusNext {
                    1
                } else {
                    count - 1
                };
                let next = (current + step) % count;
                if let Some(preview) = self.preview.get_mut(&(), cx) {
                    preview.focus = match next {
                        0 => RenameFocus::Tree,
                        next => RenameFocus::Button(next - 1),
                    };
                }
            }
            (KeyAction::ChoicePrev | KeyAction::ChoiceNext, RenameFocus::Button(button)) => {
                let next = match action {
                    KeyAction::ChoiceNext => (button + 1).min(BUTTON_COUNT - 1),
                    _ => button.saturating_sub(1),
                };
                if let Some(preview) = self.preview.get_mut(&(), cx) {
                    preview.focus = RenameFocus::Button(next);
                }
            }
            (KeyAction::ChoiceNext, RenameFocus::Tree) => {
                if let Some(preview) = self.preview.get_mut(&(), cx) {
                    preview.set_open(row, true);
                }
            }
            (KeyAction::ChoicePrev, RenameFocus::Tree) => self.collapse(row, cx),
            (KeyAction::CodeNextChange | KeyAction::CodePrevChange, _) => {
                let is_forward = action == KeyAction::CodeNextChange;
                let preview = self.preview.get_mut(&(), cx);
                if let Some(row) = preview.and_then(|preview| preview.next_place(is_forward)) {
                    self.select_row(row, cx);
                }
            }
            _ => self.with_tree(cx, |preview, rows, now| {
                if let Some(row) = preview.list.step(action, rows, true, |_| false) {
                    preview.focus = RenameFocus::Tree;
                    preview.list.select(row, rows, now);
                }
            }),
        }
    }

    /// Сворачивает файл, а от места идёт к его файлу.
    fn collapse(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(preview) = self.preview.get_mut(&(), cx) else {
            return;
        };
        if preview.is_open(row) {
            return preview.set_open(row, false);
        }
        if let Some(TreeRow::Place(..)) = preview.rows.get(row) {
            let is_file = |row: &TreeRow| matches!(row, TreeRow::File(..));
            if let Some(file_row) = preview.rows[..row].iter().rposition(is_file) {
                self.select_row(file_row, cx);
            }
        }
    }

    pub(super) fn preview_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.preview_action(action, cx),
            Input::Close => self.close_preview(cx),
            Input::Wheel { delta, phase, .. } => {
                let line_height = cx.style().line() as f64;
                self.with_tree(cx, |preview, rows, now| {
                    preview.list.wheel((delta, phase), line_height, rows, now);
                });
            }
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::RenamePreview(spot),
                ..
            } => match spot {
                RenamePreviewSpot::Close => self.close_preview(cx),
                RenamePreviewSpot::Button(button) => self.press_button(button, cx),
                RenamePreviewSpot::Row(row) => {
                    self.select_row(row, cx);
                    if let Some(preview) = self.preview.get_mut(&(), cx) {
                        let is_open = preview.is_open(row);
                        preview.set_open(row, !is_open);
                    }
                }
                RenamePreviewSpot::Check(row) => {
                    self.select_row(row, cx);
                    if let Some(preview) = self.preview.get_mut(&(), cx) {
                        preview.toggle(row);
                    }
                }
                RenamePreviewSpot::Tree | RenamePreviewSpot::Diff => {}
            },
            _ => {}
        }
    }

    pub(super) fn preview_hit_test(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let preview = self.preview.get(&())?;
        let area = views.place(&PREVIEW_AREA)?.1.rect.area();
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            let layout = RenamePreviewLayout::new(painter, button_labels(), area);

            preview.with((now, painter, &layout), views, |view| {
                let spot = layout.under(painter, view, (at.x, at.y))?;
                let is_disabled =
                    spot == RenamePreviewSpot::Button(EVERYWHERE) && view.nothing_checked;

                Some((spot, is_disabled))
            })
        });

        Some(match spot {
            None => HitInfo::default(),
            Some((spot, is_disabled)) => HitInfo {
                spot: HitSpot::RenamePreview(spot),
                cursor_icon: match spot {
                    RenamePreviewSpot::Tree | RenamePreviewSpot::Diff => CursorIcon::Default,
                    _ if is_disabled => CursorIcon::Default,
                    _ => CursorIcon::Pointer,
                },
                ..HitInfo::default()
            },
        })
    }

    pub(super) fn paint_preview(
        &self,
        rect: Rect,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(preview) = self.preview.get(&()) else {
            return;
        };
        let hovered = match views.hovered_spot(&PREVIEW_AREA) {
            Some(HitSpot::RenamePreview(spot)) => Some(spot),
            _ => None,
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let layout = RenamePreviewLayout::new(painter, button_labels(), rect.area());
        with_measuring_pen(style, fonts, |measuring| {
            preview.with((now, measuring, &layout), views, |view| {
                layout.paint(painter, view, hovered);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_ui::syntax::HighlightKind;

    /// Таб в предпросмотре - как во вкладке: у открытого файла из его отступа, у закрытого - из
    /// `.editorconfig`, а без него - принятый в языке.
    #[test]
    fn tab_is_as_wide_as_in_the_editor() {
        let files = [
            (".editorconfig", "root = true\n[*.rs]\ntab_width = 7\n"),
            ("a.rs", "\ta\n"),
        ];
        let mut h = crate::scenarios::harness::Harness::new(&files, false);
        let planned_file = |h: &crate::scenarios::harness::Harness, name: &str| PlannedFile {
            path: h.path(name),
            snapshot: Buffer::decoded(&h.path(name), b"\ta\n", None).snapshot(),
            stamp: None,
            editorconfig: crate::system::System::editorconfig(&*h.system, &h.path(name)),
            places: Vec::new(),
        };
        let width = |h: &crate::scenarios::harness::Harness, name: &str| {
            tab_width(&planned_file(h, name), &h.exec.views())
        };
        assert_eq!(width(&h, "a.rs"), 7);
        h.open("a.rs", false);
        h.settle();
        assert_eq!(width(&h, "a.rs"), 7);
        assert_eq!(width(&h, "b.txt"), TAB_WIDTH);
    }

    /// Цвета сдвигаются вместе с кодом после имени, а имя красится целиком.
    #[test]
    fn colors_follow_the_replaced_name() {
        let kind = HighlightKind::Function;
        let spans = [(0, 2, kind), (3, 8, kind), (8, 9, kind)];
        assert_eq!(
            *spans_after(&spans, (3, 8), 4),
            [(0, 2, kind), (3, 7, kind), (7, 8, kind)]
        );
    }

    #[test]
    fn group_mark_sums_up_its_places() {
        let check = |places: &[bool]| check_of(places.iter().copied());
        assert_eq!(check(&[true, true]), CheckState::On);
        assert_eq!(check(&[true, false]), CheckState::Mixed);
        assert_eq!(check(&[false]), CheckState::Off);
    }
}
