//! Раскладка и рисование строки поиска и её окошек; что в них лежит под указателем.

use std::time::Instant;

use pepe_lib::{
    infra::util::name,
    search::project_search::rows::{empty, entry_of, row, status},
};
use pepe_ui::{
    draw::{
        self, DrawList, FloatingShape, Fonts, Item, PixelRect, UiStyle,
        parts::{
            FindLayout, FindSpot, FindView, FinderSpot, GrepLayout, GrepShape, GrepView,
            NameFinderLayout, NameFinderView, NameRow, Painter, char_at_x, files_rows, grep_rows,
        },
    },
    text::{Phrase, UiText, t},
};

use super::{
    Search,
    file_symbols::FileSymbolSearch,
    files::FileSearch,
    find::is_focused,
    grep::ProjectSearch,
    line::{SearchLine, SearchMode},
    symbols::SymbolSearch,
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

/// Группа счёта нажатий у строк найденного; у полей это их номер, увеличенный на 1.
const ROW_CLICKS: usize = 10;

/// Переводит прямоугольник, отсчитанный от угла `within`, в координаты окна.
fn to_window_rect(rect: draw::Rect, within: PixelRect) -> Rect {
    Rect::new(
        within.left as f64 + f64::from(rect.left),
        within.top as f64 + f64::from(rect.top),
        f64::from(rect.width),
        rect.height as f64,
    )
}

/// Есть ли в активной панели место для окошка.
fn has_room(rect: PixelRect) -> bool {
    rect.width > 0 && rect.height > 0
}

/// Место строки поиска. Поиск в тексте занимает только своё окошко, остальные - весь текст активной
/// панели: колесо и нажатие в любом его месте относятся к ним.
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

pub(super) fn preview_rect(has_replacement: bool, style: &UiStyle, views: &ViewReader) -> Rect {
    let area = active_text_area(views);
    let preview = with_measuring_pen(style, views.fonts(), |painter| {
        let shape = GrepShape {
            has_replace: has_replacement,
            ..GrepShape::default()
        };

        GrepLayout::new(painter, area, shape).preview
    });
    let corner = Rect::from(preview);

    Rect {
        x: corner.x + area.left as f64,
        y: corner.y + area.top as f64,
        ..corner
    }
}

/// Сводка в поле запроса окошка поиска по проекту и ошибка ли это.
fn grep_status(line: &SearchLine, grep: &ProjectSearch) -> (String, bool) {
    let error_text = (line.error_text()).or_else(|| grep.scope.error_text().map(str::to_owned));
    if let Some(error_text) = error_text {
        return (error_text, true);
    }
    let has_query = !line.query_field.text().is_empty();
    let progress = (grep.is_searching, has_query);

    (status(progress, &grep.lines, grep.is_truncated), false)
}

/// Раскладка окошка поиска по проекту.
pub(super) fn grep_layout(
    painter: &Painter,
    area: PixelRect,
    (line, grep): (&SearchLine, &ProjectSearch),
) -> GrepLayout {
    let shape = GrepShape {
        has_replace: line.replacement_field.is_some(),
        has_directory: grep.scope.is_directory,
        status: &grep_status(line, grep).0,
        summary: &grep.scope.summary(),
    };

    GrepLayout::new(painter, area, shape)
}

/// Сколько строк видно в списке поиска по проекту.
pub(super) fn visible_grep_rows(style: &UiStyle, views: &ViewReader) -> usize {
    grep_rows(style.scale.ui, active_text_area(views).height)
}

/// Сколько строк помещается в окошко поиска по имени.
pub(super) fn visible_name_rows(style: &UiStyle, views: &ViewReader) -> usize {
    files_rows(style.scale.ui, active_text_area(views).height, usize::MAX)
}

fn find_view<'a>(
    line: &'a SearchLine,
    counter: (Option<usize>, usize),
    error_text: Option<&'a str>,
    has_focus: bool,
) -> FindView<'a> {
    let is_empty = line.query_field.text().is_empty();

    FindView {
        input: line.query_field.input(),
        replace: line.replacement_field.as_ref().map(|field| field.input()),
        on_replace: line.replace_focused,
        focus: has_focus,
        switches: line.switches(),
        counter: Some(counter).filter(|&(_, count)| count > 0 || !is_empty),
        bad: error_text,
    }
}

/// Собирает вид окошка поиска файла с прокруткой `top` и передаёт его `show`.
fn with_files<R>(
    (line, files, top): (&SearchLine, &FileSearch, f64),
    views: &ViewReader,
    show: impl FnOnce(&NameFinderView) -> R,
) -> R {
    let root = views
        .read::<Project>(&())
        .map_or(String::new(), |root| name(root));
    let row_at = |index: usize| NameRow::File(files.rows[index].row(&root));
    let placeholder = match (files.names.count() == 0, line.query_field.text().is_empty()) {
        (true, _) => UiText::ReadingFileList,
        (false, true) => UiText::FileNameHint,
        (false, false) => UiText::NothingFound,
    };
    let counter = Phrase::OfFiles {
        found_count: files.rows.len(),
        files: files.names.count(),
    }
    .to_string();

    show(&NameFinderView {
        title: UiText::FindFile,
        action: KeyAction::FindFile,
        input: line.query_field.input(),
        count: files.rows.len(),
        row_at: &row_at,
        top,
        selected: files.list.selected(),
        empty: t(placeholder),
        total: &counter,
    })
}

/// Собирает вид окошка поиска символа с прокруткой `top` и передаёт его `show`.
fn with_symbols<R>(
    (line, symbols, top): (&SearchLine, &SymbolSearch, f64),
    views: &ViewReader,
    show: impl FnOnce(&NameFinderView) -> R,
) -> R {
    let row_at = |index: usize| NameRow::Symbol(symbols.rows[index].row());
    let is_empty = line.query_field.text().trim().is_empty();
    let counter = match symbols.rows.len() {
        0 => String::new(),
        count => Phrase::Symbols(count).to_string(),
    };

    show(&NameFinderView {
        title: UiText::FindSymbol,
        action: KeyAction::FindSymbol,
        input: line.query_field.input(),
        count: symbols.rows.len(),
        row_at: &row_at,
        top,
        selected: symbols.list.selected(),
        empty: &symbols.empty_text(is_empty, views),
        total: &counter,
    })
}

/// Собирает вид окошка символов файла с прокруткой `top` и передаёт его `show`.
fn with_file_symbols<R>(
    (line, symbols, top): (&SearchLine, &FileSymbolSearch, f64),
    views: &ViewReader,
    show: impl FnOnce(&NameFinderView) -> R,
) -> R {
    let row_at = |index: usize| NameRow::Symbol(symbols.row(index));

    show(&NameFinderView {
        title: UiText::FindSymbolInFile,
        action: KeyAction::FindSymbolInFile,
        input: line.query_field.input(),
        count: symbols.rows.len(),
        row_at: &row_at,
        top,
        selected: symbols.list.selected(),
        empty: symbols.empty_text(views),
        total: "",
    })
}

/// Собирает вид окошка поиска по проекту с прокруткой `top` и передаёт его `show`.
fn with_grep<R>(
    (line, grep, top): (&SearchLine, &ProjectSearch, f64),
    (has_focus, views): (bool, &ViewReader),
    show: impl FnOnce(&GrepView) -> R,
) -> R {
    let replacement = line
        .replacement_field
        .as_ref()
        .map(|field| (line.query.as_deref(), field.text()));
    let row_at = |index: usize| {
        row(&grep.lines, grep.rows[index], replacement, |path| {
            !grep.excluded_files.contains(path)
        })
    };
    let has_query = !line.query_field.text().is_empty();
    let (status_text, has_error) = grep_status(line, grep);
    let root = views.read::<Project>(&());
    let selected = grep.lines.get(grep.list.selected());
    let dir = selected.and_then(|line| Some(format!("{}/", line.name.rsplit_once('/')?.0)));
    let location = selected.map(|line| {
        let name = line.name.rsplit_once('/').map_or(&*line.name, |it| it.1);

        (dir.as_deref().unwrap_or(""), name, line.line + 1)
    });
    let truncation_note = match (grep.is_incomplete, grep.is_truncated) {
        (true, _) => t(UiText::SearchIncomplete).into(),
        (false, true) => Phrase::ShownFirst(grep.lines.len()).to_string(),
        (false, false) => String::new(),
    };

    show(&GrepView {
        input: line.query_field.input(),
        replace: line.replacement_field.as_ref().map(|with| with.input()),
        on_replace: line.replace_focused,
        switches: line.switches(),
        bad: has_error,
        focus: has_focus,
        count: grep.rows.len(),
        row_at: &row_at,
        top,
        selected: entry_of(&grep.rows, grep.list.selected()),
        status: &status_text,
        scope: grep.scope.view(),
        summary: &grep.scope.summary(),
        is_scope_pending: root.is_some_and(|root| grep.scope.has_unchosen_directory(root)),
        empty: empty(grep.is_searching, has_query),
        suggestion: grep.suggestion.as_deref().filter(|_| grep.lines.is_empty()),
        truncation_note: &truncation_note,
        place: location,
    })
}

/// Что под указателем: вид указателя, подсказка и берёт ли нажатие фокус. `is_disabled` - кнопка не
/// действует.
fn hit_info(spot: FinderSpot, rect: Rect, is_disabled: bool) -> HitInfo {
    let cursor_icon = match is_disabled {
        true => CursorIcon::Default,
        false => CursorIcon::Pointer,
    };
    let hit_info = HitInfo {
        spot: HitSpot::Finder(spot),
        cursor_icon,
        keeps_focus: true,
        ..HitInfo::default()
    };
    match spot {
        FinderSpot::Find(FindSpot::Field(_)) => HitInfo {
            cursor_icon: match is_disabled {
                true => CursorIcon::Default,
                false => CursorIcon::Text,
            },
            keeps_focus: is_disabled,
            ..hit_info
        },
        FinderSpot::Find(find_spot) => {
            let tooltip = find_spot.tip().map(|(name, action)| TooltipContent {
                text: TooltipText::Button { name, action },
                anchor: rect,
            });

            HitInfo {
                tooltip,
                ..hit_info
            }
        }
        FinderSpot::Line(_) | FinderSpot::Action(_) => HitInfo {
            keeps_focus: false,
            ..hit_info
        },
        FinderSpot::Scope(scope_spot) => {
            // Флажок без надписи уже высоты строки.
            let tip = scope_spot.tip(rect.width > rect.height);
            let tooltip = tip.map(|(name, action)| TooltipContent {
                text: TooltipText::Button { name, action },
                anchor: rect,
            });

            HitInfo {
                tooltip,
                ..hit_info
            }
        }
        FinderSpot::Check(_) => hit_info,
    }
}

impl Search {
    /// Номер выделенного вхождения и сколько их; для поиска в тексте.
    fn counter(&self, views: &ViewReader) -> (Option<usize>, usize) {
        let path = self.find().map(|(_, find)| &find.path);
        let matches = path.and_then(|path| Some((path, self.text_matches.get(path)?)));

        matches.map_or((None, 0), |(path, matches)| matches.counter(path, views))
    }

    /// Раскладка поля `id` от угла активной панели и левый край этой панели.
    pub(super) fn field_layout(
        &self,
        id: usize,
        views: &ViewReader,
    ) -> Option<(draw::FieldLayout, f64)> {
        let (line, area) = (self.line.get(&())?, active_text_area(views));
        let (error_text, is_replacement) = (line.error_text(), id == 1);
        let layout =
            with_measuring_pen(views.style(), views.fonts(), |painter| match &line.mode {
                SearchMode::Find(_) => {
                    let view = find_view(line, self.counter(views), error_text.as_deref(), false);

                    FindLayout::new(painter, &view, area).field(painter, is_replacement)
                }
                SearchMode::Grep(grep) => grep_layout(painter, area, (line, grep)).field(id),
                mode => mode.name_list().map(|(_, count, _)| {
                    NameFinderLayout::new(painter, area, count).field(painter)
                }),
            })?;

        Some((layout, area.left as f64))
    }

    /// Номер символа поля `id` под точкой `at`.
    fn field_char_at(&self, id: usize, at: Point, views: &ViewReader) -> usize {
        let input = self.line.get(&()).map(|line| line.field(id).input());
        let layout = self.field_layout(id, views).zip(input);

        layout.map_or(0, |((layout, left), input)| {
            char_at_x(
                (views.fonts(), views.style().scale),
                layout,
                input,
                at.x - left,
            )
        })
    }

    /// Что под точкой окна `at`.
    pub(super) fn hit_info_at(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        let Some(line) = self.line.get(&()) else {
            return HitInfo::default();
        };
        let area = active_text_area(views);
        let point = (at.x - area.left as f64, at.y - area.top as f64);
        let error_text = line.error_text();
        let background = HitInfo::default();
        let result = with_measuring_pen(views.style(), views.fonts(), |painter| match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(views), error_text.as_deref(), false);
                let layout = FindLayout::new(painter, &view, area);
                let spot = layout.under(painter, point);

                Ok(spot
                    .map(|(spot, rect, is_disabled)| (FinderSpot::Find(spot), rect, is_disabled)))
            }
            SearchMode::File(_) | SearchMode::Symbol(_) | SearchMode::FileSymbol(_) => {
                let Some((list, count, _)) = line.mode.name_list() else {
                    return Ok(None);
                };
                let layout = NameFinderLayout::new(painter, area, count);
                if !layout.rect.contains(point) {
                    let passes_through = PassThrough {
                        press: true,
                        hover: true,
                        ..PassThrough::default()
                    };
                    return Err(HitInfo {
                        passes_through,
                        ..HitInfo::default()
                    });
                }
                let list = (list.drawn_top(now), count);

                Ok(layout
                    .under(painter, point, list)
                    .map(|spot| (spot, layout.rect, false)))
            }
            SearchMode::Grep(grep) => {
                let layout = grep_layout(painter, area, (line, grep));
                // Нажатие мимо окошка попадает в затемнение: левая кнопка закрывает окошко, правая
                // открывает меню того, что под ним.
                if !layout.rect.contains(point) {
                    let action = Some(Action::Key(KeyAction::CommonCancel));
                    let passes_through = PassThrough {
                        right_press: true,
                        ..PassThrough::default()
                    };
                    return Err(HitInfo {
                        action,
                        passes_through,
                        ..HitInfo::default()
                    });
                }

                Ok(with_grep(
                    (line, grep, grep.list.drawn_top(now)),
                    (false, views),
                    |view| layout.under(painter, point, view),
                ))
            }
        });
        let passes_through = PassThrough {
            wheel: matches!(line.mode, SearchMode::Find(_)),
            ..PassThrough::default()
        };
        let hit_info = match result {
            Err(hit_info) => return hit_info,
            Ok(Some((spot, rect, is_disabled))) => {
                let hit_info = hit_info(spot, to_window_rect(rect, area), is_disabled);
                let has_list = self.scope_list.get(&()).is_some();

                // Подсказка кнопки закрыла бы открытый под ней список.
                HitInfo {
                    tooltip: hit_info.tooltip.filter(|_| !has_list),
                    ..hit_info
                }
            }
            // Пустое место окошка: у поиска в тексте нажатие на него ничего не делает.
            Ok(None) => HitInfo {
                keeps_focus: matches!(line.mode, SearchMode::Find(_)),
                ..background
            },
        };
        let click_group = match hit_info.spot {
            HitSpot::Finder(FinderSpot::Find(FindSpot::Field(id))) => {
                (1 + id, self.field_char_at(id, at, views))
            }
            HitSpot::Finder(FinderSpot::Line(row)) => (ROW_CLICKS, self.first_match_index(row)),
            _ => (0, 0),
        };

        HitInfo {
            passes_through,
            click_group,
            ..hit_info
        }
    }

    /// Номер найденной строки в строке `row` списка. У файла и первой найденной в нём он один,
    /// поэтому нажатия по ним считаются подряд.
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
        let has_focus = is_focused(&INPUT_LINE, views);
        let error_text = line.error_text();
        let mut painter = Painter { out, style, fonts };
        match &line.mode {
            SearchMode::Find(_) => {
                let view = find_view(line, self.counter(views), error_text.as_deref(), has_focus);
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
                        NameFinderLayout::new(painter, rect, view.count)
                            .paint(painter, view, hovered);
                    });
                })
            }
            SearchMode::FileSymbol(symbols) => {
                let top = symbols.list.drawn_top(now);
                with_file_symbols((line, symbols, top), views, |view| {
                    painter.part(rect, |painter| {
                        NameFinderLayout::new(painter, rect, view.count)
                            .paint(painter, view, hovered);
                    });
                })
            }
            SearchMode::Symbol(symbols) => {
                let top = symbols.list.drawn_top(now);
                with_symbols((line, symbols, top), views, |view| {
                    painter.part(rect, |painter| {
                        NameFinderLayout::new(painter, rect, view.count)
                            .paint(painter, view, hovered);
                    });
                })
            }
            SearchMode::Grep(grep) => {
                let top = grep.list.drawn_top(now);
                with_grep((line, grep, top), (has_focus, views), |view| {
                    let layout = grep_layout(&painter, rect, (line, grep));
                    painter.part(rect, |painter| layout.paint(painter, view, hovered));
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
        let painter = Painter { out, style, fonts };
        let shape = GrepShape {
            has_replace: line.replacement_field.is_some(),
            ..GrepShape::default()
        };
        let rect = GrepLayout::new(&painter, area, shape).rect;
        let popup_rect = draw::Rect {
            left: rect.left + area.left as f32,
            top: rect.top + area.top as i32,
            ..rect
        };
        (painter.out).push(Item::Scrim(Some((popup_rect, FloatingShape::Dialog))));
    }
}
