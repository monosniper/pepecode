//! Как нарисован интерфейс: колонка авторов, цвета имён файлов, значки, хлебные крошки, значки
//! наследования, оформленный докблок, граница панели файлов.

use std::path::PathBuf;

use pepe_lib::lsp;
use pepe_ui::{
    draw::{DEFAULT_STYLE, DrawList, Icon, Item, Scale, blend, docblock},
    text::Phrase,
};
use serde_json::{Value, json};

use super::{
    harness::{Harness, default_capabilities, in_both_orders, window},
    vcs::{both_repo, git},
};
use crate::{
    exec::{
        ComponentId,
        input::{HitSpot, TOOLTIP_DELAY, TooltipText},
        place_of,
        view::{AreaId, AreaKey, Point, Rect, Tooltip},
    },
    files::view::TREE,
    layout::view::WindowLayout,
    panes::view::SplitLayout,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Decorations, Viewport},
    },
    vcs::view::STATUS_DELAY,
};

/// Что нарисовано.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Mark {
    /// Прямоугольник: заливка, скруглённый или полоса.
    Fill,
    Icon(Icon),
    Text(String),
}

/// Нарисованное в координатах окна.
#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub mark: Mark,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub color: u32,
}

impl Piece {
    pub fn right(&self) -> f64 {
        self.left + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }

    pub fn covers(&self, at: Point) -> bool {
        (self.left..=self.right()).contains(&at.x) && (self.top..=self.bottom()).contains(&at.y)
    }

    pub fn intersects(&self, rect: Rect) -> bool {
        self.left < rect.x + rect.width
            && rect.x < self.right()
            && self.top < rect.y + rect.height
            && rect.y < self.bottom()
    }

    pub fn text(&self) -> Option<&str> {
        match &self.mark {
            Mark::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// Элементы списка рисования по порядку; высотой надписи считается `line_height`.
fn pieces(list: &DrawList, line_height: f64) -> Vec<Piece> {
    let (mut origins, mut pieces) = (vec![(0.0, 0.0)], Vec::new());
    for item in list.items() {
        let (x, y) = origins.last().copied().unwrap_or_default();
        let mut push = |mark, (left, top): (f64, f64), (width, height): (f64, f64), color| {
            pieces.push(Piece {
                mark,
                left: x + left,
                top: y + top,
                width,
                height,
                color,
            });
        };
        match item {
            Item::BeginClip(clip) => origins.push((x + clip.left as f64, y + clip.top as f64)),
            Item::EndClip => _ = origins.pop(),
            Item::Fill {
                edges,
                top,
                height,
                color,
            }
            | Item::Round {
                edges,
                top,
                height,
                color,
                ..
            } => push(
                Mark::Fill,
                (edges.0.into(), (*top).into()),
                ((edges.1 - edges.0).into(), *height as f64),
                *color,
            ),
            Item::FillAlpha {
                edges,
                top,
                height,
                color,
                ..
            }
            | Item::Pill {
                edges,
                top,
                height,
                color,
                ..
            } => push(
                Mark::Fill,
                (edges.0 as f64, *top as f64),
                ((edges.1 - edges.0) as f64, *height as f64),
                *color,
            ),
            Item::Icon {
                icon,
                size,
                at,
                color,
            } => {
                let icon_size = Scale::DEFAULT.icon(*size).into();
                push(
                    Mark::Icon(*icon),
                    (at.0.into(), at.1.into()),
                    (icon_size, icon_size),
                    *color,
                );
            }
            Item::Text {
                line: text,
                at,
                color,
                ..
            } => push(
                Mark::Text(text.text().to_owned()),
                (at.0.into(), at.1.into()),
                (text.width().into(), line_height),
                *color,
            ),
            _ => {}
        }
    }

    pieces
}

/// Элементы области `area` во всех местах, где она нарисована.
pub(super) fn drawn_pieces(h: &Harness, area: &AreaKey) -> Vec<Piece> {
    let line_height = h.exec.views().style().line() as f64;

    h.exec
        .drawn(area)
        .flat_map(|it| pieces(it, line_height))
        .collect()
}

/// Элементы всего кадра.
pub(super) fn frame(h: &Harness) -> Vec<Piece> {
    let line_height = h.exec.views().style().line() as f64;

    h.exec
        .frame()
        .flat_map(|it| pieces(it, line_height))
        .collect()
}

/// Цвет первой надписи `text` в области.
pub(super) fn color(h: &Harness, area: &AreaKey, text: &str) -> Option<u32> {
    let pieces = drawn_pieces(h, area);
    let piece = pieces.iter().find(|it| it.text() == Some(text));

    piece.map(|it| it.color)
}

/// Верх и высота ряда со строкой `line` текста `name` в координатах окна.
fn row(h: &Harness, name: &str, line: usize) -> (f64, f64) {
    let place = place_of(&h.exec, &h.text_area(name)).unwrap();
    let viewport = h.see::<Viewport>(&h.path(name)).unwrap();
    let rows = &viewport.rows;
    let index = rows.iter().position(|row| row.line == line).unwrap();
    let height = match rows.get(index + 1) {
        Some(next) => next.top - rows[index].top,
        None => viewport.grid.line as i32,
    };

    (place.y + f64::from(rows[index].top), f64::from(height))
}

/// В колонке авторов у каждой записанной строки стоят автор и дата, у незаписанной - ничего. Строка
/// курсора в ней не подсвечена.
#[test]
fn authors_column_signs_every_committed_row_and_leaves_the_cursor_row_plain() {
    let files = &[("a.rs", "0\n1\n2\n4\n5\n")];
    both_repo(files, |h| {
        std::fs::write(h.path("a.rs"), "0\n1\n2\n3\n4\n5\n").unwrap();
        h.open("a.rs", false);
        h.key("Down");
        h.key("Ctrl+Alt+A");
        h.work();
        let column = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.rs")),
        };
        let rect = place_of(&h.exec, &column).unwrap();
        assert!(rect.width > 0.0, "колонка показана");
        let pieces = drawn_pieces(h, &column);
        let middle = rect.x + rect.width / 2.0;
        let fill_color = |line: usize| {
            let (top, height) = row(h, "a.rs", line);
            let at = Point {
                x: middle,
                y: top + height / 2.0,
            };
            let mut fills = pieces.iter().filter(|it| it.mark == Mark::Fill);

            fills.rfind(|it| it.covers(at)).map(|it| it.color)
        };
        assert_eq!(fill_color(1), fill_color(0), "строка курсора не подсвечена");
        assert_eq!(fill_color(1), fill_color(2));
        for (line, is_committed) in [true, true, true, false, true, true]
            .into_iter()
            .enumerate()
        {
            let (top, height) = row(h, "a.rs", line);
            let texts = pieces.iter().filter(|it| it.text().is_some());
            let labels = texts.filter(|it| (top..top + height).contains(&it.top));
            let expected = if is_committed { 2 } else { 0 };
            assert_eq!(labels.count(), expected, "строка {line}: автор и дата");
        }
    });
}

/// Имена вкладок и файлов в дереве окрашены по состоянию в git: изменённый, добавленный, новый,
/// игнорируемый. Директория с изменениями внутри окрашена как изменённая.
#[test]
fn names_take_the_colour_of_their_git_state_in_tabs_and_tree() {
    let names = [
        "edited.rs",
        "added.rs",
        "fresh.rs",
        "kept.rs",
        "noise.log",
        "src/inner.rs",
        "clean/x.rs",
    ];
    let files: Vec<(&str, &str)> = names.iter().map(|name| (*name, "x\n")).collect();
    let tracked = [
        ".gitignore",
        "edited.rs",
        "kept.rs",
        "src/inner.rs",
        "clean/x.rs",
    ];
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::not_started(&files, is_order_reversed);
        std::fs::write(h.path(".gitignore"), "*.log\n").unwrap();
        git(&h, &["init", "-q", "-b", "trunk"]);
        let mut arguments = vec!["add", "--"];
        arguments.extend(tracked);
        git(&h, &arguments);
        git(&h, &["commit", "-q", "-m", "начало"]);
        std::fs::write(h.path("edited.rs"), "y\n").unwrap();
        std::fs::write(h.path("src/inner.rs"), "y\n").unwrap();
        git(&h, &["add", "--", "added.rs"]);
        h.begin();
        for name in ["kept.rs", "added.rs", "fresh.rs", "edited.rs"] {
            h.open(name, false);
        }
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let theme = &DEFAULT_STYLE.theme;
        let tabs = h.tab_bar(0);
        assert_eq!(color(&h, &tabs, "edited.rs"), Some(theme.modified));
        assert_eq!(color(&h, &tabs, "added.rs"), Some(theme.added));
        assert_eq!(color(&h, &tabs, "fresh.rs"), Some(theme.untracked));
        assert_eq!(color(&h, &tabs, "kept.rs"), Some(theme.muted));
        assert_eq!(color(&h, &TREE, "edited.rs"), Some(theme.modified));
        assert_eq!(color(&h, &TREE, "kept.rs"), Some(theme.text));
        assert_eq!(color(&h, &TREE, "noise.log"), Some(theme.dim));
        assert_eq!(color(&h, &TREE, "src"), Some(theme.modified), "директория");
        assert_eq!(
            color(&h, &TREE, "clean"),
            Some(theme.text),
            "чистая директория"
        );
        h.configure(|settings| settings.changed_folders = false);
        assert_eq!(
            color(&h, &TREE, "src"),
            Some(theme.text),
            "без подсветки директорий"
        );
        h.check();
    }
}

/// Есть ли в тексте символ, который рисует шрифт значков: стрелка, рамка, дингбат, крестик.
fn has_glyph(text: &str) -> bool {
    text.chars().any(|character| {
        matches!(character as u32,
            0xe000..=0xf8ff | 0xf0000.. | 0x2190..=0x21ff | 0x2500..=0x25ff | 0x2700..=0x27bf)
            || character == '×'
    })
}

/// Проверяет, что значки в кадре есть и ни один не нарисован символом шрифта.
fn assert_icons_not_glyphs(h: &Harness, screen: &str) {
    let frame = frame(h);
    let icons = frame.iter().filter(|it| matches!(it.mark, Mark::Icon(_)));
    assert!(icons.count() > 0, "{screen}: значков нет");
    for text in frame.iter().filter_map(Piece::text) {
        assert!(!has_glyph(text), "{screen}: глиф вместо значка: {text}");
    }
}

/// Значки нарисованы значками, а не символами шрифта: в окне с двумя панелями и колонкой авторов, в
/// пустом редакторе и на стартовом экране.
#[test]
fn interface_signs_are_icons_and_never_glyphs_of_an_icon_font() {
    let files = &[("a.php", "x\n"), ("b.rs", "x\n"), ("dir/c.ts", "x\n")];
    both_repo(files, |h| {
        h.resize(1400.0, 800.0);
        h.open("a.php", false);
        h.open("b.rs", true);
        h.key("Ctrl+Alt+A");
        h.work();
        assert_icons_not_glyphs(h, "занятый");
    });
    both_repo(files, |h| {
        h.resize(1400.0, 800.0);
        assert_icons_not_glyphs(h, "пустой");
    });
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(&[]);
        let mut h = Harness::with_root(
            dir,
            PathBuf::new(),
            window(1400.0, 800.0),
            is_order_reversed,
        );
        h.begin();
        assert_icons_not_glyphs(&h, "стартовый");
        h.check();
    }
}

const BREADCRUMBS_FILES: &[(&str, &str)] = &[(
    "a.rs",
    "struct A;\nimpl A {\n    fn run() {\n        go();\n    }\n}\n",
)];

fn breadcrumbs_area(h: &Harness, name: &str) -> AreaKey {
    AreaKey {
        component: ComponentId::Hints,
        area: AreaId::Breadcrumbs(h.path(name)),
    }
}

/// В хлебных крошках последняя часть - цветом текста, прочие приглушены, а между ними стоит шеврон.
#[test]
fn crumb_parts_are_muted_but_the_last_and_a_chevron_stands_between() {
    in_both_orders(BREADCRUMBS_FILES, |h| {
        h.set_initialize_result(Some(default_capabilities()));
        let range = |start: (u32, u32), end: (u32, u32)| json!({"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}});
        h.answers_with("textDocument/documentSymbol", move |_| {
            let run = json!({"name": "run", "kind": 6, "range": range((2, 4), (4, 5)), "selectionRange": range((2, 7), (2, 10))});

            json!([{"name": "A", "kind": 5, "range": range((1, 0), (5, 1)), "selectionRange": range((1, 5), (1, 6)), "children": [run]}])
        });
        h.open("a.rs", false);
        h.settle();
        h.click(&h.text_area("a.rs"), 3, 9);
        h.settle();
        let pieces = drawn_pieces(h, &breadcrumbs_area(h, "a.rs"));
        let part = |name: &str| pieces.iter().find(|it| it.text() == Some(name)).cloned();
        let (outer, inner) = (part("A").expect("A"), part("run").expect("run"));
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(inner.color, theme.text, "часть у курсора");
        assert_eq!(outer.color, theme.muted, "внешняя часть");
        assert!(outer.right() < inner.left);
        let chevron = pieces
            .iter()
            .find(|it| it.mark == Mark::Icon(Icon::ChevronRight));
        let chevron = chevron.expect("шеврон между частями");
        assert!(
            chevron.left >= outer.right() && chevron.right() <= inner.left,
            "{chevron:?} {outer:?} {inner:?}"
        );
    });
}

/// Класс `C` наследует класс `B` и интерфейс `I`, а от него наследует `D`.
const HIERARCHY_FILES: &[(&str, &str)] = &[
    (
        "h/c.rs",
        "struct C;\nimpl C {\n    fn run() {}\n    fn stop() {}\n    fn own() {}\n}\n",
    ),
    ("h/b.rs", "struct B;\n    fn run() {}\n"),
    ("h/i.rs", "trait I {\n    fn stop();\n}\n"),
    ("h/d.rs", "struct D;\n    fn own() {}\n"),
];

/// Поддельный сервер отдаёт иерархию `HIERARCHY_FILES`: в каждом файле один тип с методами.
fn answer_hierarchy(h: &mut Harness) {
    let mut capabilities = default_capabilities();
    capabilities["result"]["capabilities"]["typeHierarchyProvider"] = json!(true);
    h.set_initialize_result(Some(capabilities));
    let range = |line: u32, column: u32| json!({"start": {"line": line, "character": column}, "end": {"line": line, "character": column + 1}});
    // Имя, номер вида, файл, строка имени и методы с номерами их строк.
    type TypeInfo = (
        &'static str,
        u32,
        &'static str,
        u32,
        &'static [(&'static str, u32)],
    );
    let types: [TypeInfo; 4] = [
        ("C", 5, "h/c.rs", 0, &[("run", 2), ("stop", 3), ("own", 4)]),
        ("B", 5, "h/b.rs", 0, &[("run", 1)]),
        ("I", 11, "h/i.rs", 0, &[("stop", 1)]),
        ("D", 5, "h/d.rs", 0, &[("own", 1)]),
    ];
    let types: Vec<(TypeInfo, String)> = (types.into_iter())
        .map(|it| (it, lsp::uri(&h.path(it.2)).as_str().to_owned()))
        .collect();
    let type_item = {
        let types = types.clone();
        move |name: &str| {
            let ((name, kind, _, line, _), uri) = types.iter().find(|it| it.0.0 == name).unwrap();
            let name_range = range(*line, 7);

            json!({"name": name, "kind": kind, "uri": uri, "range": name_range, "selectionRange": name_range})
        }
    };
    let type_by_uri = {
        let types = types.clone();
        move |params: &Value| {
            let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
            types.iter().find(|it| it.1 == uri).map(|it| it.0)
        }
    };
    let file_type = type_by_uri.clone();
    h.answers_with("textDocument/documentSymbol", move |params| {
        let Some((name, kind, _, line, methods)) = file_type(params) else {
            return json!([]);
        };
        let methods: Vec<Value> = (methods.iter())
            .map(|(method, line)| json!({"name": method, "kind": 6, "range": range(*line, 7), "selectionRange": range(*line, 7)}))
            .collect();
        let file_range = json!({"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}});

        json!([{"name": name, "kind": kind, "range": file_range, "selectionRange": range(line, 7), "children": methods}])
    });
    let prepared_item = type_item.clone();
    h.answers_with(
        "textDocument/prepareTypeHierarchy",
        move |params| match type_by_uri(params) {
            Some((name, ..)) => json!([prepared_item(name)]),
            None => json!([]),
        },
    );
    let parent_item = type_item.clone();
    h.answers_with(
        "typeHierarchy/supertypes",
        move |params| match params["item"]["name"].as_str() {
            Some("C") => json!([parent_item("B"), parent_item("I")]),
            Some("D") => json!([parent_item("C")]),
            _ => json!([]),
        },
    );
    h.answers_with(
        "typeHierarchy/subtypes",
        move |params| match params["item"]["name"].as_str() {
            Some("C") => json!([type_item("D")]),
            _ => json!([]),
        },
    );
}

/// Значок наследования у строки `line` текста `name` и его цвет.
fn method_icon(h: &Harness, name: &str, line: usize) -> Option<(Icon, u32)> {
    let (top, height) = row(h, name, line);
    let pieces = drawn_pieces(h, &h.text_area(name));
    let known_icons = [Icon::ImplUp, Icon::ImplDown].map(Mark::Icon);
    let piece = pieces
        .iter()
        .find(|it| known_icons.contains(&it.mark) && it.top >= top && it.top < top + height);

    piece.map(|it| match it.mark {
        Mark::Icon(icon) => (icon, it.color),
        _ => unreachable!(),
    })
}

/// Подсказка значка у строки `line`: наводит на него указатель и ждёт.
fn method_icon_tooltip(h: &mut Harness, name: &str, line: usize) -> String {
    let area = h.text_area(name);
    let place = place_of(&h.exec, &area).unwrap();
    let gutter = f64::from(h.see::<Viewport>(&h.path(name)).unwrap().grid.gutter);
    let (top, height) = row(h, name, line);
    let points = (0..gutter as usize).step_by(2).map(|x| Point {
        x: place.x + x as f64 + 0.5,
        y: top + height / 2.0,
    });
    let mut icon_point = None;
    for at in points {
        h.exec.move_pointer(at);
        if h.exec.views().hovered_spot(&area) == Some(HitSpot::ImplementationIcon(line)) {
            icon_point = Some(at);
            break;
        }
    }
    icon_point.unwrap_or_else(|| panic!("знака строки {line} нет под указателем"));
    h.advance_and_wake(TOOLTIP_DELAY);
    let tooltip = h.see::<Tooltip>(&()).unwrap().as_ref();
    let text = tooltip.map(|tooltip| match &tooltip.text {
        TooltipText::Text(text) => text.to_string(),
        TooltipText::Button { name, .. } => (*name).to_owned(),
    });

    text.unwrap_or_else(|| panic!("подсказки знака строки {line} нет"))
}

/// Метод, который переопределяет метод класса, отмечен синей стрелкой вверх, а метод интерфейса -
/// зелёной. Переопределённый наследником отмечен синей стрелкой вниз. У каждого значка своя
/// подсказка, а у строки класса значка нет.
#[test]
fn method_signs_are_blue_for_classes_and_green_for_interfaces_with_their_tips() {
    in_both_orders(HIERARCHY_FILES, |h| {
        answer_hierarchy(h);
        h.open("h/c.rs", false);
        h.settle();
        let theme = &DEFAULT_STYLE.theme;
        let path = h.path("h/c.rs");
        let decorations = h
            .see::<Decorations>(&(ComponentId::Nav, path))
            .expect("знаки");
        let lines: Vec<usize> = decorations.method_icons.iter().map(|it| it.line).collect();
        assert_eq!(lines, [2, 3, 4], "у строк класса знаков нет");
        assert_eq!(method_icon(h, "h/c.rs", 0), None);
        assert_eq!(method_icon(h, "h/c.rs", 1), None);
        let overrides = Phrase::Overrides {
            owner: "B",
            method: "run",
        };
        let implements = Phrase::Implements {
            owner: "I",
            method: "stop",
        };
        let expected = [
            (2, Icon::ImplUp, theme.info, overrides.to_string()),
            (3, Icon::ImplUp, theme.success, implements.to_string()),
            (
                4,
                Icon::ImplDown,
                theme.info,
                Phrase::OverriddenIn(1).to_string(),
            ),
        ];
        for (line, icon, color, tooltip) in expected {
            assert_eq!(
                method_icon(h, "h/c.rs", line),
                Some((icon, color)),
                "строка {line}"
            );
            assert_eq!(
                method_icon_tooltip(h, "h/c.rs", line),
                tooltip,
                "строка {line}"
            );
        }
    });
}

/// Оформленный докблок в широком окне: текст не шире предела, слева черта во всю высоту блока, а
/// подложка не темнее фона.
#[test]
fn rendered_docblock_in_a_wide_window_is_capped_and_has_a_guide_and_no_darker_backing() {
    let description =
        "A very long method description that does not fit into a single line of the block. "
            .repeat(6);
    let code = format!(
        "<?php\nclass A\n{{\n    /**\n     * {description}\n     *\n     * @param int $a number\n     */\n    function a($a) {{}}\n}}\n"
    );
    in_both_orders(&[("vendor/lib.php", &code)], |h| {
        h.resize(2400.0, 800.0);
        let module = crate::config::view::Language::Php.module();
        h.configure(|settings| {
            settings.languages[module] = true;
            settings.inlays = false;
        });
        h.open("vendor/lib.php", false);
        h.settle();
        let rows = &h.see::<Viewport>(&h.path("vendor/lib.php")).unwrap().rows;
        assert!(
            !rows.iter().any(|row| (4..=7).contains(&row.line)),
            "блок оформлен"
        );
        let (top, height) = row(h, "vendor/lib.php", 3);
        let pieces = drawn_pieces(h, &h.text_area("vendor/lib.php"));
        let texts: Vec<&Piece> = (pieces.iter())
            // Номера строк к блоку не относятся.
            .filter(|it| {
                it.text()
                    .is_some_and(|text| !text.trim().chars().all(|it| it.is_ascii_digit()))
            })
            .filter(|it| it.top >= top && it.top < top + height)
            .collect();
        assert!(texts.len() > 2, "блок оформлен: {texts:?}");
        let left = texts.iter().map(|it| it.left).fold(f64::MAX, f64::min);
        let right = texts.iter().map(|it| it.right()).fold(f64::MIN, f64::max);
        let text_top = texts.iter().map(|it| it.top).fold(f64::MAX, f64::min);
        let text_bottom = texts.iter().map(|it| it.bottom()).fold(f64::MIN, f64::max);
        assert!(
            right - left <= f64::from(docblock::BLOCK_WIDTHS.1),
            "ширина текста {}",
            right - left
        );
        let background = DEFAULT_STYLE.theme.background;
        let guide = pieces.iter().find(|it| {
            it.mark == Mark::Fill
                && it.width <= 3.0
                && it.right() <= left
                && left - it.right() < 40.0
                && it.top <= text_top
                && it.bottom()
                    >= text_bottom - f64::from(h.exec.views().style().line() as u32) / 2.0
        });
        assert!(
            guide.is_some_and(|it| it.color != background),
            "черта слева: {:?}",
            pieces
                .iter()
                .filter(|it| it.mark == Mark::Fill && it.width <= 3.0)
                .collect::<Vec<_>>()
        );
        let block = Rect::new(left, text_top, right - left, text_bottom - text_top);
        let brightness = |color: u32| (color >> 16 & 0xff) + (color >> 8 & 0xff) + (color & 0xff);
        let darker = (pieces.iter())
            .filter(|it| it.mark == Mark::Fill && it.intersects(block))
            .find(|it| brightness(it.color) < brightness(background));
        assert!(darker.is_none(), "подложка темнее фона: {darker:?}");
    });
}

/// Имена вкладок с файлами вне проекта и из каталогов библиотек смещены к цвету чужих файлов, а
/// своих - обычные.
#[test]
fn tabs_of_foreign_files_are_signed_in_the_foreign_tint_and_own_in_the_plain_one() {
    let files = &[
        ("p/shown.rs", "x\n"),
        ("p/own.rs", "x\n"),
        ("p/vendor/lib.php", "x\n"),
        ("p/node_modules/m.js", "x\n"),
        ("far.rs", "x\n"),
    ];
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let dir = Harness::folder(files);
        let root = dir.join("p");
        let mut h = Harness::with_root(dir, root, window(1600.0, 600.0), is_order_reversed);
        h.begin();
        for name in [
            "p/shown.rs",
            "p/own.rs",
            "p/vendor/lib.php",
            "p/node_modules/m.js",
            "far.rs",
        ] {
            h.open(name, false);
        }
        let params = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        let path = h.path("p/shown.rs");
        h.exec.send(TextsMsg::Open {
            path,
            at: None,
            params,
        });
        h.settle();
        let tabs = h.tab_bar(0);
        let plain = color(&h, &tabs, "own.rs").expect("own.rs");
        assert_eq!(plain, DEFAULT_STYLE.theme.muted);
        let foreign = blend(plain, DEFAULT_STYLE.theme.foreign, 170);
        assert_ne!(foreign, plain);
        for name in ["lib.php", "m.js", "far.rs"] {
            assert_eq!(color(&h, &tabs, name), Some(foreign), "{name}");
        }
        h.check();
    }
}

/// Черта на границе панели файлов под указателем не выходит из зазора и не задевает редактор, даже
/// когда активна правая панель.
#[test]
fn tree_grip_lies_on_the_tree_border_also_with_the_right_pane_active() {
    for has_two_panes in [false, true] {
        in_both_orders(&[("a.rs", "x\n"), ("b.rs", "x\n")], |h| {
            h.resize(1400.0, 600.0);
            h.open("a.rs", false);
            h.open("b.rs", has_two_panes);
            let layout = *h.see::<WindowLayout>(&()).unwrap();
            let panes = &h.see::<SplitLayout>(&()).unwrap().panes;
            assert_eq!(panes.len() > 1, has_two_panes, "две панели");
            let divider = layout.panel_divider.expect("зазор панели файлов");
            let at = Point {
                x: divider.left as f64 + divider.width as f64 / 2.0,
                y: divider.top as f64 + divider.height as f64 / 2.0,
            };
            h.exec.move_pointer(at);
            let guide_color = DEFAULT_STYLE.theme.strong;
            let frame = frame(h);
            let guides: Vec<&Piece> = (frame.iter())
                .filter(|it| it.mark == Mark::Fill && it.color == guide_color)
                .filter(|it| it.width <= 3.0 && it.height > 100.0)
                .collect();
            assert!(!guides.is_empty(), "черта видна");
            let panes = h.see::<SplitLayout>(&()).unwrap().panes.iter();
            let panes: Vec<Rect> = panes.map(|(_, rect)| Rect::from(*rect)).collect();
            for guide in guides {
                let (left, right) = (divider.left as f64, (divider.left + divider.width) as f64);
                assert!(
                    guide.left >= left && guide.right() <= right,
                    "{guide:?} {divider:?}"
                );
                assert!(
                    panes.iter().all(|pane| !guide.intersects(*pane)),
                    "не в редакторе: {guide:?} {panes:?}"
                );
            }
        });
    }
}
