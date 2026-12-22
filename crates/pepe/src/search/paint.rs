//! Места строки и окошек поиска, что под точкой, рисование.

use std::time::Instant;

use pepe_lib::{
    infra::util::name,
    search::project_search::rows::{empty, entry_of, row, status},
};
use pepe_ui::{
    draw::{
        self, DrawList, FloatingShape, Fonts, PixelRect, UiStyle,
        parts::{
            FileFinderLayout, FileFinderView, FindLayout, FindSpot, FindView, FinderSpot,
            GrepLayout, GrepView, Painter, char_at_x, files_rows, grep_rows,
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
            Action, CursorIcon, HitInfo, HitSpot, KeyAction, PassThrough, TooltipContent,
            TooltipText,
        },
        view::{Point, Project, Rect},
    },
    panes::view::active_text_area,
    search::view::INPUT_LINE,
    widget::with_measuring_pen,
};

/// Прямоугольник `rect` от угла `area` - в окне.
fn to_window_rect(rect: draw::Rect, within: PixelRect) -> Rect {
    Rect::new(
        within.left as f64 + f64::from(rect.left),
        within.top as f64 + f64::from(rect.top),
        f64::from(rect.width),
        rect.height as f64,
    )
}

/// Видно ли что-то в активной панели: нет - нет места и окошкам.
fn has_room(rect: PixelRect) -> bool {
    rect.width > 0 && rect.height > 0
}

/// Место строки: у поиска в тексте - окошко, у прочих - текст активной панели: они листаются
/// и закрываются над ним всем.
pub(super) fn line_rect(line: &SearchLine, style: &UiStyle, views: &ViewReader) -> Rect {
    let area = active_text_area(views);
    match line.mode {
        SearchMode::Find(_) if has_room(area) => {
            with_measuring_pen(style, views.fonts(), |painter| {
                let view = find_view(line, (None, 0), None, false);

                to_window_rect(FindLayout::new(painter, &view, area).rect, area)
            })
        }
        _ => area.into(),
    }
}

/// Место предпросмотра в окошке поиска по проекту.
pub(super) fn preview_rect(replacing: bool, style: &UiStyle, views: &ViewReader) -> Rect {
    let area = active_text_area(views);
    let peek = with_measuring_pen(style, views.fonts(), |painter| {
        GrepLayout::new(painter, area, replacing).preview
    });
    let corner = Rect::from(peek);

    Rect {
        x: corner.x + area.left as f64,
        y: corner.y + area.top as f64,
        ..corner
    }
}

/// Строк в списке окошка поиска по проекту.
pub(super) fn grep_page(style: &UiStyle, views: &ViewReader) -> usize {
    grep_rows(style.scale.ui, active_text_area(views).height)
}

/// Строк, которые помещаются в окошко поиска файла.
pub(super) fn files_page(style: &UiStyle, views: &ViewReader) -> usize {
    files_rows(style.scale.ui, active_text_area(views).height, usize::MAX)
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
    views: &ViewReader,
    using: impl FnOnce(&FileFinderView) -> R,
) -> R {
    let root = views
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

    using(&FileFinderView {
        input: line.query_field.input(),
        count: files.rows.len(),
        row_at: &row_at,
        top,
        selected: files.list.selected(),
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
    let selected = grep.lines.get(grep.list.selected());
    let dir = selected.and_then(|line| Some(format!("{}/", line.name.rsplit_once('/')?.0)));
    let place = selected.map(|line| {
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
        selected: entry_of(&grep.rows, grep.list.selected()),
        status: &status,
        empty: empty(grep.busy, typed),
        guess: grep.guess.as_deref().filter(|_| grep.lines.is_empty()),
        more: &more,
        place,
    })
}

/// Кнопка, строка, поле: вид указателя, место счёта нажатий, подсказка.
fn hit_info(spot: FinderSpot, rect: Rect, off: bool) -> HitInfo {
    let hand = match off {
        true => CursorIcon::Default,
        false => CursorIcon::Pointer,
    };
    let button = HitInfo {
        spot: HitSpot::Finder(spot),
        cursor_icon: hand,
        keeps_focus: true,
        ..HitInfo::default()
    };
    match spot {
        FinderSpot::Find(FindSpot::Field(_)) => HitInfo {
            cursor_icon: CursorIcon::Text,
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
    fn counter(&self, views: &ViewReader) -> (Option<usize>, usize) {
        let path = self.find().map(|(_, find)| &find.path);
        let found = path.and_then(|path| Some((path, self.found.get(path)?)));

        found.map_or((None, 0), |(path, found)| found.counter(path, views))
    }

    /// Поле `id` строки - от угла активной панели; угол - вторым.
    pub(super) fn field_layout(
        &self,
        id: usize,
        views: &ViewReader,
    ) -> Option<(draw::FieldLayout, f64)> {
        let (line, area) = (self.line.get(&())?, active_text_area(views));
        let (bad, replace) = (line.error_text(), id == 1);
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(views), bad.as_deref(), false);

                FindLayout::new(painter, &view, area).field(painter, replace)
            }
            SearchMode::File(files) => {
                Some(FileFinderLayout::new(painter, area, files.rows.len()).field(painter))
            }
            SearchMode::Grep(_) => {
                GrepLayout::new(painter, area, line.replacement_field.is_some()).field(replace)
            }
        })?;

        Some((spot, area.left as f64))
    }

    /// Символ поля `id` под точкой `at`.
    fn field_char_at(&self, id: usize, at: Point, views: &ViewReader) -> usize {
        let line = self.line.get(&());
        let input = line.and_then(|line| match (id, &line.replacement_field) {
            (1, with) => with.as_ref().map(|with| with.input()),
            _ => Some(line.query_field.input()),
        });
        let spot = self.field_layout(id, views).zip(input);

        spot.map_or(0, |((spot, left), input)| {
            char_at_x(
                (views.fonts(), views.style().scale),
                spot,
                input,
                at.x - left,
            )
        })
    }

    /// Что под точкой окна.
    pub(super) fn point(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        let Some(line) = self.line.get(&()) else {
            return HitInfo::default();
        };
        let area = active_text_area(views);
        let point = (at.x - area.left as f64, at.y - area.top as f64);
        let bad = line.error_text();
        let nowhere = HitInfo::default();
        let found = with_measuring_pen(views.style(), views.fonts(), |painter| match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(views), bad.as_deref(), false);
                let place = FindLayout::new(painter, &view, area);
                let spot = place.under(painter, point);

                Ok(spot.map(|(spot, rect, off)| (FinderSpot::Find(spot), rect, off)))
            }
            SearchMode::File(files) => {
                let place = FileFinderLayout::new(painter, area, files.rows.len());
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
                    .under(painter, point, list)
                    .map(|spot| (spot, place.rect, false)))
            }
            SearchMode::Grep(grep) => {
                let place = GrepLayout::new(painter, area, line.replacement_field.is_some());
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
                    |view| place.under(painter, point, view),
                ))
            }
        });
        let past = PassThrough {
            wheel: matches!(line.mode, SearchMode::Find(_)),
            ..PassThrough::default()
        };
        let under = match found {
            Err(under) => return under,
            Ok(Some((spot, rect, off))) => hit_info(spot, to_window_rect(rect, area), off),
            // Само окошко: у поиска в тексте нажатие на неё ничего не делает.
            Ok(None) => HitInfo {
                keeps_focus: matches!(line.mode, SearchMode::Find(_)),
                ..nowhere
            },
        };
        let spot = match under.spot {
            HitSpot::Finder(FinderSpot::Find(FindSpot::Field(id))) => {
                (1 + id, self.field_char_at(id, at, views))
            }
            HitSpot::Finder(FinderSpot::Line(row)) => (3, self.first_match_index(row)),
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
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(line) = self.line.get(&()) else {
            return;
        };
        let (rect, fonts): (PixelRect, &Fonts) = (active_text_area(views), views.fonts());
        let hovered = match views.hovered_spot(&INPUT_LINE) {
            Some(HitSpot::Finder(spot)) => Some(spot),
            _ => None,
        };
        let focus = is_focused(&INPUT_LINE, views);
        let bad = line.error_text();
        let mut painter = Painter { out, style, fonts };
        match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(views), bad.as_deref(), focus);
                let hovered_spot = match hovered {
                    Some(FinderSpot::Find(spot)) => Some(spot),
                    _ => None,
                };
                painter.part(rect, |painter| {
                    FindLayout::new(painter, &view, rect).paint(painter, &view, hovered_spot);
                });
            }
            SearchMode::File(files) => {
                with_files((line, files, files.list.drawn_top(now)), views, |view| {
                    painter.part(rect, |painter| {
                        FileFinderLayout::new(painter, rect, view.count)
                            .paint(painter, view, hovered);
                    });
                })
            }
            SearchMode::Grep(grep) => {
                with_grep((line, grep, grep.list.drawn_top(now)), focus, |view| {
                    let place = GrepLayout::new(&painter, rect, view.replace.is_some());
                    painter.part(rect, |painter| place.paint(painter, view, hovered));
                })
            }
        }
    }

    /// Затемняет окно вокруг окошка поиска по проекту.
    pub(super) fn paint_backdrop(
        &self,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (area, fonts) = (active_text_area(views), views.fonts());
        let Some(line) = self.line.get(&()).filter(|_| has_room(area)) else {
            return;
        };
        let mut painter = Painter { out, style, fonts };
        let rect = GrepLayout::new(&painter, area, line.replacement_field.is_some()).rect;
        let hole = draw::Rect {
            left: rect.left + area.left as f32,
            top: rect.top + area.top as i32,
            ..rect
        };
        painter.scrim(hole, FloatingShape::Dialog);
    }
}
