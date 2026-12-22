//! Вид нарисованного: колонка авторов, цвета имён по git и чужих файлов, значки вместо глифов,
//! хлебные крошки, значки наследования, оформленный докблок в широком окне, черта границы панели
//! файлов.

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
    panes::view::tab_bar_area,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Decorations, Viewport},
    },
    vcs::view::STATUS_DELAY,
};

/// Что нарисовано.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Mark {
    /// Прямоугольник: заливка, скругление, полоса.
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

    pub fn meets(&self, rect: Rect) -> bool {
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

/// Нарисованное списка по порядку; высота надписи - строка интерфейса `line`.
fn pieces(list: &DrawList, line: f64) -> Vec<Piece> {
    let (mut origins, mut found) = (vec![(0.0, 0.0)], Vec::new());
    for item in list.items() {
        let (x, y) = origins.last().copied().unwrap_or_default();
        let mut push = |mark, (left, top): (f64, f64), (width, height): (f64, f64), color| {
            found.push(Piece {
                mark,
                left: x + left,
                top: y + top,
                width,
                height,
                color,
            });
        };
        match item {
            Item::BeginClip(area) => origins.push((x + area.left as f64, y + area.top as f64)),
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
                let side = Scale::DEFAULT.icon(*size).into();
                push(
                    Mark::Icon(*icon),
                    (at.0.into(), at.1.into()),
                    (side, side),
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
                (text.width().into(), line),
                *color,
            ),
            _ => {}
        }
    }

    found
}

/// Нарисованное области `area` во всех её местах.
pub(super) fn drawn(h: &Harness, area: &AreaKey) -> Vec<Piece> {
    let line = h.exec.views().style().line() as f64;

    h.exec.drawn(area).flat_map(|it| pieces(it, line)).collect()
}

/// Нарисованное всего кадра.
pub(super) fn frame(h: &Harness) -> Vec<Piece> {
    let line = h.exec.views().style().line() as f64;

    h.exec.frame().flat_map(|it| pieces(it, line)).collect()
}

/// Цвет первой надписи `text` области.
pub(super) fn color(h: &Harness, area: &AreaKey, text: &str) -> Option<u32> {
    let drawn = drawn(h, area);
    let found = drawn.iter().find(|it| it.text() == Some(text));

    found.map(|it| it.color)
}

/// Ряд строки `line` текста `name` в координатах окна: верх и высота.
fn row(h: &Harness, name: &str, line: usize) -> (f64, f64) {
    let place = place_of(&h.exec, &h.text_area(name)).unwrap();
    let view = h.see::<Viewport>(&h.path(name)).unwrap();
    let rows = &view.rows;
    let at = rows.iter().position(|row| row.line == line).unwrap();
    let height = match rows.get(at + 1) {
        Some(next) => next.top - rows[at].top,
        None => view.grid.line as i32,
    };

    (place.y + f64::from(rows[at].top), f64::from(height))
}

/// Колонка авторов: у каждой записанной строки - автор и дата, у незаписанной - ничего; строку
/// курсора колонка не подсвечивает.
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
        let place = place_of(&h.exec, &column).unwrap();
        assert!(place.width > 0.0, "колонка показана");
        let drawn = drawn(h, &column);
        let middle = place.x + place.width / 2.0;
        let tint = |line: usize| {
            let (top, height) = row(h, "a.rs", line);
            let at = Point {
                x: middle,
                y: top + height / 2.0,
            };
            let mut fills = drawn.iter().filter(|it| it.mark == Mark::Fill);

            fills.rfind(|it| it.covers(at)).map(|it| it.color)
        };
        assert_eq!(tint(1), tint(0), "строка курсора не подсвечена");
        assert_eq!(tint(1), tint(2));
        for (line, written) in [true, true, true, false, true, true]
            .into_iter()
            .enumerate()
        {
            let (top, height) = row(h, "a.rs", line);
            let texts = drawn.iter().filter(|it| it.text().is_some());
            let signs = texts.filter(|it| (top..top + height).contains(&it.top));
            let expected = if written { 2 } else { 0 };
            assert_eq!(signs.count(), expected, "строка {line}: автор и дата");
        }
    });
}

/// Имена вкладок и дерева - цветом своего состояния в git: изменённый, добавленный в индекс,
/// новый; чистая вкладка - обычным цветом невыбранной, игнорируемый файл приглушён, папка с
/// изменениями внутри - цветом изменённого, чистая - цветом текста.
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
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::not_started(&files, reversed);
        std::fs::write(h.path(".gitignore"), "*.log\n").unwrap();
        git(&h, &["init", "-q", "-b", "trunk"]);
        let mut add = vec!["add", "--"];
        add.extend(tracked);
        git(&h, &add);
        git(&h, &["commit", "-q", "-m", "начало"]);
        std::fs::write(h.path("edited.rs"), "y\n").unwrap();
        std::fs::write(h.path("src/inner.rs"), "y\n").unwrap();
        git(&h, &["add", "--", "added.rs"]);
        h.begin();
        for name in ["kept.rs", "added.rs", "fresh.rs", "edited.rs"] {
            h.open(name, false);
        }
        h.focus_window(true);
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let theme = &DEFAULT_STYLE.theme;
        let tabs = tab_bar_area(false);
        assert_eq!(color(&h, &tabs, "edited.rs"), Some(theme.modified));
        assert_eq!(color(&h, &tabs, "added.rs"), Some(theme.added));
        assert_eq!(color(&h, &tabs, "fresh.rs"), Some(theme.untracked));
        assert_eq!(color(&h, &tabs, "kept.rs"), Some(theme.muted));
        assert_eq!(color(&h, &TREE, "edited.rs"), Some(theme.modified));
        assert_eq!(color(&h, &TREE, "kept.rs"), Some(theme.text));
        assert_eq!(color(&h, &TREE, "noise.log"), Some(theme.dim));
        assert_eq!(color(&h, &TREE, "src"), Some(theme.modified), "папка");
        assert_eq!(color(&h, &TREE, "clean"), Some(theme.text), "чистая папка");
        h.configure(|settings| settings.changed_folders = false);
        assert_eq!(
            color(&h, &TREE, "src"),
            Some(theme.text),
            "без подсветки папок"
        );
        h.check();
    }
}

/// Символ-глиф значкового шрифта: частная область, стрелки, рамки и фигуры, дингбаты, крестик.
fn glyph(text: &str) -> bool {
    text.chars().any(|sign| {
        matches!(sign as u32,
            0xe000..=0xf8ff | 0xf0000.. | 0x2190..=0x21ff | 0x2500..=0x25ff | 0x2700..=0x27bf)
            || sign == '×'
    })
}

/// Значки в кадре нарисованы значками: ни одна надпись не глиф значка.
fn signs_are_icons(h: &Harness, screen: &str) {
    let frame = frame(h);
    let icons = frame.iter().filter(|it| matches!(it.mark, Mark::Icon(_)));
    assert!(icons.count() > 0, "{screen}: значков нет");
    for text in frame.iter().filter_map(Piece::text) {
        assert!(!glyph(text), "{screen}: глиф вместо значка: {text}");
    }
}

/// Значки интерфейса - значки, а не глифы шрифта: на занятом экране с двумя панелями и колонкой
/// авторов, в пустом редакторе и на стартовом экране без проекта.
#[test]
fn interface_signs_are_icons_and_never_glyphs_of_an_icon_font() {
    let files = &[("a.php", "x\n"), ("b.rs", "x\n"), ("dir/c.ts", "x\n")];
    both_repo(files, |h| {
        h.resize(1400.0, 800.0);
        h.open("a.php", false);
        h.open("b.rs", true);
        h.key("Ctrl+Alt+A");
        h.work();
        signs_are_icons(h, "занятый");
    });
    both_repo(files, |h| {
        h.resize(1400.0, 800.0);
        signs_are_icons(h, "пустой");
    });
    for reversed in [false, true] {
        let dir = Harness::folder(&[]);
        let mut h = Harness::with_root(dir, PathBuf::new(), window(1400.0, 800.0), reversed);
        h.begin();
        signs_are_icons(&h, "стартовый");
        h.check();
    }
}

const CRUMBED: &[(&str, &str)] = &[(
    "a.rs",
    "struct A;\nimpl A {\n    fn run() {\n        go();\n    }\n}\n",
)];

fn bar(h: &Harness, name: &str) -> AreaKey {
    AreaKey {
        component: ComponentId::Hints,
        area: AreaId::Breadcrumbs(h.path(name)),
    }
}

/// Части хлебных крошек: последняя, у курсора, - цветом текста, внешняя приглушена, между ними
/// шеврон.
#[test]
fn crumb_parts_are_muted_but_the_last_and_a_chevron_stands_between() {
    in_both_orders(CRUMBED, |h| {
        h.set_initialize_result(Some(default_capabilities()));
        let range = |from: (u32, u32), to: (u32, u32)| json!({"start": {"line": from.0, "character": from.1}, "end": {"line": to.0, "character": to.1}});
        h.answers_with("textDocument/documentSymbol", move |_| {
            let run = json!({"name": "run", "kind": 6, "range": range((2, 4), (4, 5)), "selectionRange": range((2, 7), (2, 10))});

            json!([{"name": "A", "kind": 5, "range": range((1, 0), (5, 1)), "selectionRange": range((1, 5), (1, 6)), "children": [run]}])
        });
        h.open("a.rs", false);
        h.settle();
        h.click(&h.text_area("a.rs"), 3, 9);
        h.settle();
        let drawn = drawn(h, &bar(h, "a.rs"));
        let part = |name: &str| drawn.iter().find(|it| it.text() == Some(name)).cloned();
        let (outer, inner) = (part("A").expect("A"), part("run").expect("run"));
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(inner.color, theme.text, "часть у курсора");
        assert_eq!(outer.color, theme.muted, "внешняя часть");
        assert!(outer.right() < inner.left);
        let chevron = drawn
            .iter()
            .find(|it| it.mark == Mark::Icon(Icon::ChevronRight));
        let chevron = chevron.expect("шеврон между частями");
        assert!(
            chevron.left >= outer.right() && chevron.right() <= inner.left,
            "{chevron:?} {outer:?} {inner:?}"
        );
    });
}

/// Файлы иерархии: класс `C` наследует класс `B` и интерфейс `I`, его наследник - `D`.
const TYPES: &[(&str, &str)] = &[
    (
        "h/c.rs",
        "struct C;\nimpl C {\n    fn run() {}\n    fn stop() {}\n    fn own() {}\n}\n",
    ),
    ("h/b.rs", "struct B;\n    fn run() {}\n"),
    ("h/i.rs", "trait I {\n    fn stop();\n}\n"),
    ("h/d.rs", "struct D;\n    fn own() {}\n"),
];

/// Поддельной сервер иерархии `TYPES`: у каждого файла один тип с методами.
fn hierarchy(h: &mut Harness) {
    let mut able = default_capabilities();
    able["result"]["capabilities"]["typeHierarchyProvider"] = json!(true);
    h.set_initialize_result(Some(able));
    let range = |line: u32, column: u32| json!({"start": {"line": line, "character": column}, "end": {"line": line, "character": column + 1}});
    // Имя, вид, файл, строка имени, методы со строками.
    type Known = (
        &'static str,
        u32,
        &'static str,
        u32,
        &'static [(&'static str, u32)],
    );
    let known: [Known; 4] = [
        ("C", 5, "h/c.rs", 0, &[("run", 2), ("stop", 3), ("own", 4)]),
        ("B", 5, "h/b.rs", 0, &[("run", 1)]),
        ("I", 11, "h/i.rs", 0, &[("stop", 1)]),
        ("D", 5, "h/d.rs", 0, &[("own", 1)]),
    ];
    let known: Vec<(Known, String)> = (known.into_iter())
        .map(|it| (it, lsp::uri(&h.path(it.2)).as_str().to_owned()))
        .collect();
    let item = {
        let known = known.clone();
        move |name: &str| {
            let ((name, kind, _, line, _), uri) = known.iter().find(|it| it.0.0 == name).unwrap();
            let at = range(*line, 7);

            json!({"name": name, "kind": kind, "uri": uri, "range": at, "selectionRange": at})
        }
    };
    let by_uri = {
        let known = known.clone();
        move |params: &Value| {
            let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
            known.iter().find(|it| it.1 == uri).map(|it| it.0)
        }
    };
    let symbols = by_uri.clone();
    h.answers_with("textDocument/documentSymbol", move |params| {
        let Some((name, kind, _, line, methods)) = symbols(params) else {
            return json!([]);
        };
        let methods: Vec<Value> = (methods.iter())
            .map(|(method, at)| json!({"name": method, "kind": 6, "range": range(*at, 7), "selectionRange": range(*at, 7)}))
            .collect();
        let whole = json!({"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}});

        json!([{"name": name, "kind": kind, "range": whole, "selectionRange": range(line, 7), "children": methods}])
    });
    let named = item.clone();
    h.answers_with(
        "textDocument/prepareTypeHierarchy",
        move |params| match by_uri(params) {
            Some((name, ..)) => json!([named(name)]),
            None => json!([]),
        },
    );
    let named = item.clone();
    h.answers_with(
        "typeHierarchy/supertypes",
        move |params| match params["item"]["name"].as_str() {
            Some("C") => json!([named("B"), named("I")]),
            Some("D") => json!([named("C")]),
            _ => json!([]),
        },
    );
    h.answers_with(
        "typeHierarchy/subtypes",
        move |params| match params["item"]["name"].as_str() {
            Some("C") => json!([item("D")]),
            _ => json!([]),
        },
    );
}

/// Значок у строки `line` текста `name` и его цвет.
fn sign(h: &Harness, name: &str, line: usize) -> Option<(Icon, u32)> {
    let (top, height) = row(h, name, line);
    let drawn = drawn(h, &h.text_area(name));
    let signs = [Icon::ImplUp, Icon::ImplDown].map(Mark::Icon);
    let found = drawn
        .iter()
        .find(|it| signs.contains(&it.mark) && it.top >= top && it.top < top + height);

    found.map(|it| match it.mark {
        Mark::Icon(icon) => (icon, it.color),
        _ => unreachable!(),
    })
}

/// Подсказка значка строки `line`: указатель над ним, пауза.
fn sign_tip(h: &mut Harness, name: &str, line: usize) -> String {
    let area = h.text_area(name);
    let place = place_of(&h.exec, &area).unwrap();
    let gutter = f64::from(h.see::<Viewport>(&h.path(name)).unwrap().grid.gutter);
    let (top, height) = row(h, name, line);
    let spots = (0..gutter as usize).step_by(2).map(|x| Point {
        x: place.x + x as f64 + 0.5,
        y: top + height / 2.0,
    });
    let mut found = None;
    for at in spots {
        h.exec.move_pointer(at);
        if h.exec.views().hovered_spot(&area) == Some(HitSpot::ImplementationIcon(line)) {
            found = Some(at);
            break;
        }
    }
    found.unwrap_or_else(|| panic!("знака строки {line} нет под указателем"));
    h.advance_and_wake(TOOLTIP_DELAY);
    let tip = h.see::<Tooltip>(&()).unwrap().as_ref();
    let told = tip.map(|tip| match &tip.text {
        TooltipText::Text(text) => text.to_string(),
        TooltipText::Button { name, .. } => (*name).to_owned(),
    });

    told.unwrap_or_else(|| panic!("подсказки знака строки {line} нет"))
}

/// Значки наследования: переопределённый метод класса - синяя стрелка вверх, метод интерфейса -
/// зелёная, переопределённый наследником - синяя вниз; у каждого своя подсказка, у строки класса
/// значка нет.
#[test]
fn method_signs_are_blue_for_classes_and_green_for_interfaces_with_their_tips() {
    in_both_orders(TYPES, |h| {
        hierarchy(h);
        h.open("h/c.rs", false);
        h.settle();
        let theme = &DEFAULT_STYLE.theme;
        let path = h.path("h/c.rs");
        let decor = h
            .see::<Decorations>(&(ComponentId::Nav, path))
            .expect("знаки");
        let lines: Vec<usize> = decor.method_icons.iter().map(|it| it.line).collect();
        assert_eq!(lines, [2, 3, 4], "у строк класса знаков нет");
        assert_eq!(sign(h, "h/c.rs", 0), None);
        assert_eq!(sign(h, "h/c.rs", 1), None);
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
        for (line, icon, color, tip) in expected {
            assert_eq!(
                sign(h, "h/c.rs", line),
                Some((icon, color)),
                "строка {line}"
            );
            assert_eq!(sign_tip(h, "h/c.rs", line), tip, "строка {line}");
        }
    });
}

/// Оформленный докблок в широком окне: текст не шире предела, слева черта во всю высоту блока,
/// подложки темнее фона нет.
#[test]
fn rendered_docblock_in_a_wide_window_is_capped_and_has_a_guide_and_no_darker_backing() {
    let long = "A very long method description that does not fit into a single line of the block. "
        .repeat(6);
    let spot = format!(
        "<?php\nclass A\n{{\n    /**\n     * {long}\n     *\n     * @param int $a number\n     */\n    function a($a) {{}}\n}}\n"
    );
    in_both_orders(&[("vendor/lib.php", &spot)], |h| {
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
        let drawn = drawn(h, &h.text_area("vendor/lib.php"));
        let prose: Vec<&Piece> = (drawn.iter())
            // Номера строк - не блок.
            .filter(|it| {
                it.text()
                    .is_some_and(|text| !text.trim().chars().all(|it| it.is_ascii_digit()))
            })
            .filter(|it| it.top >= top && it.top < top + height)
            .collect();
        assert!(prose.len() > 2, "блок оформлен: {prose:?}");
        let left = prose.iter().map(|it| it.left).fold(f64::MAX, f64::min);
        let right = prose.iter().map(|it| it.right()).fold(f64::MIN, f64::max);
        let first = prose.iter().map(|it| it.top).fold(f64::MAX, f64::min);
        let last = prose.iter().map(|it| it.bottom()).fold(f64::MIN, f64::max);
        assert!(
            right - left <= f64::from(docblock::BLOCK_WIDTHS.1),
            "ширина текста {}",
            right - left
        );
        let background = DEFAULT_STYLE.theme.background;
        let guide = drawn.iter().find(|it| {
            it.mark == Mark::Fill
                && it.width <= 3.0
                && it.right() <= left
                && left - it.right() < 40.0
                && it.top <= first
                && it.bottom() >= last - f64::from(h.exec.views().style().line() as u32) / 2.0
        });
        assert!(
            guide.is_some_and(|it| it.color != background),
            "черта слева: {:?}",
            drawn
                .iter()
                .filter(|it| it.mark == Mark::Fill && it.width <= 3.0)
                .collect::<Vec<_>>()
        );
        let block = Rect::new(left, first, right - left, last - first);
        let light = |color: u32| (color >> 16 & 0xff) + (color >> 8 & 0xff) + (color & 0xff);
        let darker = (drawn.iter())
            .filter(|it| it.mark == Mark::Fill && it.meets(block))
            .find(|it| light(it.color) < light(background));
        assert!(darker.is_none(), "подложка темнее фона: {darker:?}");
    });
}

/// Вкладки файлов вне проекта и в каталогах библиотек подписаны цветом, смещённым к цвету чужих;
/// своих - обычным.
#[test]
fn tabs_of_foreign_files_are_signed_in_the_foreign_tint_and_own_in_the_plain_one() {
    let files = &[
        ("p/shown.rs", "x\n"),
        ("p/own.rs", "x\n"),
        ("p/vendor/lib.php", "x\n"),
        ("p/node_modules/m.js", "x\n"),
        ("far.rs", "x\n"),
    ];
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let dir = Harness::folder(files);
        let root = dir.join("p");
        let mut h = Harness::with_root(dir, root, window(1600.0, 600.0), reversed);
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
        let how = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        let path = h.path("p/shown.rs");
        h.exec.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
        h.settle();
        let tabs = tab_bar_area(false);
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

/// Черта границы панели файлов под указателем - в её зазоре и не задевает панели редактора, и
/// когда активна правая панель.
#[test]
fn tree_grip_lies_on_the_tree_border_also_with_the_right_pane_active() {
    for split in [false, true] {
        in_both_orders(&[("a.rs", "x\n"), ("b.rs", "x\n")], |h| {
            h.resize(1400.0, 600.0);
            h.open("a.rs", false);
            h.open("b.rs", split);
            let rooms = *h.see::<WindowLayout>(&()).unwrap();
            assert_eq!(rooms.columns[1].width > 0, split, "две панели");
            let gap = rooms.dividers[0].expect("зазор панели файлов");
            let at = Point {
                x: gap.left as f64 + gap.width as f64 / 2.0,
                y: gap.top as f64 + gap.height as f64 / 2.0,
            };
            h.exec.move_pointer(at);
            let strong = DEFAULT_STYLE.theme.strong;
            let frame = frame(h);
            let strips: Vec<&Piece> = (frame.iter())
                .filter(|it| it.mark == Mark::Fill && it.color == strong)
                .filter(|it| it.width <= 3.0 && it.height > 100.0)
                .collect();
            assert!(!strips.is_empty(), "черта видна");
            let panes = rooms.columns.map(|it| {
                Rect::new(
                    it.left as f64,
                    it.top as f64,
                    it.width as f64,
                    it.height as f64,
                )
            });
            for strip in strips {
                let (left, right) = (gap.left as f64, (gap.left + gap.width) as f64);
                assert!(
                    strip.left >= left && strip.right() <= right,
                    "{strip:?} {gap:?}"
                );
                assert!(
                    panes
                        .iter()
                        .all(|pane| pane.width == 0.0 || !strip.meets(*pane)),
                    "не в редакторе: {strip:?} {panes:?}"
                );
            }
        });
    }
}
