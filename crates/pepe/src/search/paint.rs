//! Места строки и окошек поиска, что под точкой, рисование.

use std::time::Instant;

use pepe_lib::{
    infra::util::name,
    search::project_search::rows::{empty, entry_of, row, status},
};
use pepe_ui::{
    draw::{
        self, Area, DrawList, Elevation, Fonts, UiStyle,
        pen::{
            FilesLayout, FilesView, FindLayout, FindSpot, FindView, FinderSpot, GrepLayout,
            GrepView, Pen, field_at, files_rows, grep_rows,
        },
    },
    text::{Phrase, UiText, t},
};

use super::{
    Search,
    files::FileSearch,
    find::is_focused,
    grep::ProjectSearch,
    line::{SearchLine, SearchMode},
};
use crate::{
    exec::{
        ViewReader,
        input::{
            Action, Cursor, HitInfo, InputSource, KeyAction, PassThrough, TooltipContent,
            TooltipText,
        },
        view::{Point, Project, Rect},
    },
    layout::view::PROMPT,
    panes::view::active_text_area,
    widget::with_measuring_pen,
};

/// Прямоугольник `rect` от угла `area` - в окне.
fn to_window_rect(rect: draw::Rect, area: Area) -> Rect {
    Rect::new(
        area.left as f64 + f64::from(rect.left),
        area.top as f64 + f64::from(rect.top),
        f64::from(rect.width),
        rect.height as f64,
    )
}

/// Видно ли что-то в активной панели: нет - нет места и окошкам.
fn has_room(area: Area) -> bool {
    area.width > 0 && area.height > 0
}

/// Место строки: у поиска в тексте - окошко, у прочих - текст активной панели: они листаются
/// и закрываются над ним всем.
pub(super) fn place(line: &SearchLine, look: &UiStyle, seen: &ViewReader) -> Rect {
    let area = active_text_area(seen);
    match line.mode {
        SearchMode::Find(_) if has_room(area) => with_measuring_pen(look, seen.fonts(), |pen| {
            let view = find_view(line, (None, 0), None, false);

            to_window_rect(FindLayout::new(pen, &view, area).rect, area)
        }),
        _ => area.into(),
    }
}

/// Место предпросмотра в окошке поиска по проекту.
pub(super) fn preview_rect(replacing: bool, look: &UiStyle, seen: &ViewReader) -> Rect {
    let area = active_text_area(seen);
    let peek = with_measuring_pen(look, seen.fonts(), |pen| {
        GrepLayout::new(pen, area, replacing).preview
    });
    let corner = Rect::from(peek);

    Rect {
        x: corner.x + area.left as f64,
        y: corner.y + area.top as f64,
        ..corner
    }
}

/// Строк в списке окошка поиска по проекту.
pub(super) fn grep_page(look: &UiStyle, seen: &ViewReader) -> usize {
    grep_rows(look.scale.ui, active_text_area(seen).height)
}

/// Строк, которые помещаются в окошко поиска файла.
pub(super) fn files_page(look: &UiStyle, seen: &ViewReader) -> usize {
    files_rows(look.scale.ui, active_text_area(seen).height, usize::MAX)
}

fn find_view<'a>(
    line: &'a SearchLine,
    counter: (Option<usize>, usize),
    bad: Option<&'a str>,
    focus: bool,
) -> FindView<'a> {
    let empty = line.query_field.text().is_empty();

    FindView {
        input: line.query_field.input(),
        replace: line.replacement_field.as_ref().map(|with| with.input()),
        on_replace: line.replace_focused,
        focus,
        switches: line.switches(),
        counter: Some(counter).filter(|&(_, count)| count > 0 || !empty),
        bad,
    }
}

/// Окошко поиска файла с верхом списка `top`.
fn with_files<R>(
    (line, files, top): (&SearchLine, &FileSearch, f64),
    seen: &ViewReader,
    using: impl FnOnce(&FilesView) -> R,
) -> R {
    let root = seen
        .read::<Project>(&())
        .map_or(String::new(), |root| name(root));
    let row_at = |index: usize| files.rows[index].row(&root);
    let empty = match (files.names.is_empty(), line.query_field.text().is_empty()) {
        (true, _) => UiText::ReadingFileList,
        (false, true) => UiText::FileNameHint,
        (false, false) => UiText::NothingFound,
    };
    let total = Phrase::OfFiles {
        found: files.rows.len(),
        files: files.names.len(),
    }
    .to_string();

    using(&FilesView {
        input: line.query_field.input(),
        count: files.rows.len(),
        row_at: &row_at,
        top,
        picked: files.list.selected(),
        empty: t(empty),
        total: &total,
    })
}

/// Окошко поиска по проекту с верхом списка `top`.
fn with_grep<R>(
    (line, grep, top): (&SearchLine, &ProjectSearch, f64),
    focus: bool,
    using: impl FnOnce(&GrepView) -> R,
) -> R {
    let swap = line
        .replacement_field
        .as_ref()
        .map(|with| (line.query.as_deref(), with.text()));
    let row_at = |index: usize| {
        row(&grep.lines, grep.rows[index], swap, |path| {
            !grep.excluded_files.contains(path)
        })
    };
    let typed = !line.query_field.text().is_empty();
    let wrong = line.error_text();
    let bad = wrong.is_some();
    let status = wrong.unwrap_or_else(|| status((grep.busy, typed), &grep.lines, grep.more));
    let picked = grep.lines.get(grep.list.selected());
    let dir = picked.and_then(|line| Some(format!("{}/", line.name.rsplit_once('/')?.0)));
    let place = picked.map(|line| {
        let name = line.name.rsplit_once('/').map_or(&*line.name, |it| it.1);

        (dir.as_deref().unwrap_or(""), name, line.line + 1)
    });
    let more = match grep.more {
        true => Phrase::ShownFirst(grep.lines.len()).to_string(),
        false => String::new(),
    };

    using(&GrepView {
        input: line.query_field.input(),
        replace: line.replacement_field.as_ref().map(|with| with.input()),
        on_replace: line.replace_focused,
        switches: line.switches(),
        bad,
        focus,
        count: grep.rows.len(),
        row_at: &row_at,
        top,
        picked: entry_of(&grep.rows, grep.list.selected()),
        status: &status,
        empty: empty(grep.busy, typed),
        guess: grep.guess.as_deref().filter(|_| grep.lines.is_empty()),
        more: &more,
        place,
    })
}

/// Кнопка, строка, поле: вид указателя, место счёта нажатий, подсказка.
fn describe_spot(spot: FinderSpot, rect: Rect, off: bool) -> HitInfo {
    let hand = match off {
        true => Cursor::Default,
        false => Cursor::Pointer,
    };
    let button = HitInfo {
        source: InputSource::Finder(spot),
        cursor: hand,
        keeps_focus: true,
        ..HitInfo::default()
    };
    match spot {
        FinderSpot::Find(FindSpot::Field(_)) => HitInfo {
            cursor: Cursor::Text,
            keeps_focus: false,
            ..button
        },
        FinderSpot::Find(find) => {
            let tip = find.tip().map(|(name, act)| TooltipContent {
                text: TooltipText::Button { name, action: act },
                anchor: rect,
            });

            HitInfo {
                tooltip: tip,
                ..button
            }
        }
        FinderSpot::Line(_) => HitInfo {
            keeps_focus: false,
            ..button
        },
        FinderSpot::Check(_) => button,
    }
}

impl Search {
    /// Счётчик поиска в тексте.
    fn counter(&self, seen: &ViewReader) -> (Option<usize>, usize) {
        let path = self.find().map(|(_, find)| &find.path);
        let found = path.and_then(|path| Some((path, self.found.get(path)?)));

        found.map_or((None, 0), |(path, found)| found.counter(path, seen))
    }

    /// Поле `id` строки - от угла активной панели; угол - вторым.
    pub(super) fn field_spot(
        &self,
        id: usize,
        seen: &ViewReader,
    ) -> Option<(draw::FieldLayout, f64)> {
        let (line, area) = (self.line.get(&())?, active_text_area(seen));
        let (bad, replace) = (line.error_text(), id == 1);
        let spot = with_measuring_pen(seen.look(), seen.fonts(), |pen| match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(seen), bad.as_deref(), false);

                FindLayout::new(pen, &view, area).field(pen, replace)
            }
            SearchMode::File(files) => {
                Some(FilesLayout::new(pen, area, files.rows.len()).field(pen))
            }
            SearchMode::Grep(_) => {
                GrepLayout::new(pen, area, line.replacement_field.is_some()).field(replace)
            }
        })?;

        Some((spot, area.left as f64))
    }

    /// Символ поля `id` под точкой `at`.
    fn field_char_at(&self, id: usize, at: Point, seen: &ViewReader) -> usize {
        let line = self.line.get(&());
        let input = line.and_then(|line| match (id, &line.replacement_field) {
            (1, with) => with.as_ref().map(|with| with.input()),
            _ => Some(line.query_field.input()),
        });
        let spot = self.field_spot(id, seen).zip(input);

        spot.map_or(0, |((spot, left), input)| {
            field_at((seen.fonts(), seen.look().scale), spot, input, at.x - left)
        })
    }

    /// Что под точкой окна.
    pub(super) fn point(&self, at: Point, now: Instant, seen: &ViewReader) -> HitInfo {
        let Some(line) = self.line.get(&()) else {
            return HitInfo::default();
        };
        let area = active_text_area(seen);
        let point = (at.x - area.left as f64, at.y - area.top as f64);
        let bad = line.error_text();
        let nowhere = HitInfo::default();
        let found = with_measuring_pen(seen.look(), seen.fonts(), |pen| match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(seen), bad.as_deref(), false);
                let place = FindLayout::new(pen, &view, area);
                let spot = place.under(pen, point);

                Ok(spot.map(|(spot, rect, off)| (FinderSpot::Find(spot), rect, off)))
            }
            SearchMode::File(files) => {
                let place = FilesLayout::new(pen, area, files.rows.len());
                if !place.rect.contains(point) {
                    let past = PassThrough {
                        press: true,
                        hover: true,
                        ..PassThrough::default()
                    };
                    return Err(HitInfo {
                        passes_through: past,
                        ..HitInfo::default()
                    });
                }
                let list = (files.list.drawn_top(now), files.rows.len());

                Ok(place
                    .under(pen, point, list)
                    .map(|spot| (spot, place.rect, false)))
            }
            SearchMode::Grep(grep) => {
                let place = GrepLayout::new(pen, area, line.replacement_field.is_some());
                // Мимо окошка под затемнением левая кнопка только закрывает его,
                // правая - меню того, что под ним.
                if !place.rect.contains(point) {
                    let act = Some(Action::Key(KeyAction::CommonCancel));
                    let past = PassThrough {
                        right_press: true,
                        ..PassThrough::default()
                    };
                    return Err(HitInfo {
                        action: act,
                        passes_through: past,
                        ..HitInfo::default()
                    });
                }

                Ok(with_grep(
                    (line, grep, grep.list.drawn_top(now)),
                    false,
                    |view| place.under(pen, point, view),
                ))
            }
        });
        let past = PassThrough {
            wheel: matches!(line.mode, SearchMode::Find(_)),
            ..PassThrough::default()
        };
        let under = match found {
            Err(under) => return under,
            Ok(Some((spot, rect, off))) => describe_spot(spot, to_window_rect(rect, area), off),
            // Поверхность окошка: у поиска в тексте нажатие на неё ничего не делает.
            Ok(None) => HitInfo {
                keeps_focus: matches!(line.mode, SearchMode::Find(_)),
                ..nowhere
            },
        };
        let spot = match under.source {
            InputSource::Finder(FinderSpot::Find(FindSpot::Field(id))) => {
                (1 + id, self.field_char_at(id, at, seen))
            }
            InputSource::Finder(FinderSpot::Line(row)) => (3, self.first_match_index(row)),
            _ => (0, 0),
        };

        HitInfo {
            passes_through: past,
            click_group: spot,
            ..under
        }
    }

    /// Номер найденной строки в строке `row` списка: у файла и его первой найденной он один, и
    /// нажатия по ним - подряд.
    fn first_match_index(&self, row: usize) -> usize {
        use pepe_lib::search::project_search::rows::ResultRow;
        let entry = self.grep().and_then(|(_, grep)| grep.rows.get(row));

        entry.map_or(row, |entry| match entry {
            ResultRow::File(first, _) | ResultRow::Hit(first) => *first,
        })
    }

    pub(super) fn draw(
        &self,
        now: Instant,
        (look, seen): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(line) = self.line.get(&()) else {
            return;
        };
        let (area, fonts): (Area, &Fonts) = (active_text_area(seen), seen.fonts());
        let lit = match seen.hovered_source(&PROMPT) {
            Some(InputSource::Finder(spot)) => Some(spot),
            _ => None,
        };
        let focus = is_focused(&PROMPT, seen);
        let bad = line.error_text();
        let mut pen = Pen { out, look, fonts };
        match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(seen), bad.as_deref(), focus);
                let lit = match lit {
                    Some(FinderSpot::Find(spot)) => Some(spot),
                    _ => None,
                };
                pen.part(area, |pen| {
                    FindLayout::new(pen, &view, area).paint(pen, &view, lit);
                });
            }
            SearchMode::File(files) => {
                with_files((line, files, files.list.drawn_top(now)), seen, |view| {
                    pen.part(area, |pen| {
                        FilesLayout::new(pen, area, view.count).paint(pen, view, lit);
                    });
                })
            }
            SearchMode::Grep(grep) => {
                with_grep((line, grep, grep.list.drawn_top(now)), focus, |view| {
                    let place = GrepLayout::new(&pen, area, view.replace.is_some());
                    pen.part(area, |pen| place.paint(pen, view, lit));
                })
            }
        }
    }

    /// Затемняет окно вокруг окошка поиска по проекту.
    pub(super) fn paint_backdrop(&self, (look, seen): (&UiStyle, &ViewReader), out: &mut DrawList) {
        let (area, fonts) = (active_text_area(seen), seen.fonts());
        let Some(line) = self.line.get(&()).filter(|_| has_room(area)) else {
            return;
        };
        let mut pen = Pen { out, look, fonts };
        let rect = GrepLayout::new(&pen, area, line.replacement_field.is_some()).rect;
        let hole = draw::Rect {
            left: rect.left + area.left as f32,
            top: rect.top + area.top as i32,
            ..rect
        };
        pen.scrim(hole, Elevation::High);
    }
}
