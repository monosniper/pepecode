//! Снимок окна для README: рисует кадр так же, как в окно, и пишет его в `docs/screenshot.png`.
//! Проект снимка - образец на PHP из `screenshot/shop`, ответ сервера о слове - `screenshot/hover.md`.
//! Запускается вручную: `cargo test -p pepe --lib -- --ignored screenshot`.

use std::{
    fs,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use pepe_lib::{hints::hover::HOVER_DELAY, infra::util::TempDir, lsp};
use pepe_ui::{
    draw::{DrawList, Item},
    theme::{STYLES, Theme},
};
use serde_json::{Value, json};

use super::{
    harness::{Harness, window},
    vcs::{git_command, refresh, words},
};
use crate::{
    config::view::Language,
    exec::{
        ComponentId,
        input::Button,
        place_of,
        view::{AreaId, AreaKey, Point, Rect},
    },
    hints::view::Breadcrumbs,
    layout::{
        msg::LayoutMsg,
        view::{TitleIcon, WINDOW_BACKGROUND},
    },
    panes::view::SplitLayout,
    status::view::STATUS_AREA,
    texts::view::{Decorations, Viewport},
};

const SIZE: (usize, usize) = (1600, 1000);

/// Имя каталога проекта: его видно в заголовке.
const PROJECT: &str = "shop";
const BRANCH: &str = "feature/coupons";

/// Стиль подсветки кода.
const SYNTAX_STYLE: &str = "onedark";

/// Файл левой панели: у него видны авторы строк и правки.
const SHOWN_FILE: &str = "app/Services/OrderService.php";
/// Вкладки левой панели до показанной.
const LEFT_TABS: [&str; 3] = [
    "app/Http/Controllers/OrderController.php",
    "app/Models/Order.php",
    "app/Services/DiscountCalculator.php",
];
/// Файл правой панели: он вызывает метод `place` из левой, и в коммитах его ещё нет.
const UNTRACKED_FILE: &str = "tests/Feature/OrderTest.php";
/// Вкладки правой панели до показанной.
const RIGHT_TABS: [&str; 3] = ["composer.json", "routes/api.php", "app/Models/Coupon.php"];
/// Где кончается левая панель: в ней ещё колонка авторов, и она шире правой.
const DIVIDER_X: f64 = 1032.0;

/// Каталоги, раскрытые в дереве.
const OPEN_DIRS: [&str; 5] = [
    "app",
    "app/Models",
    "app/Services",
    "tests",
    "tests/Feature",
];

/// Метод, на котором стоит курсор, файл с его объявлением и ответ сервера о нём.
const HOVERED_METHOD: &str = "amount";
const DECLARATION_FILE: &str = "app/Services/DiscountCalculator.php";
const HOVER_REPLY: &str = include_str!("screenshot/hover.md");

/// Коммит, от которого в показанном файле строки `lines`, считая с единицы.
struct SampleCommit {
    author: (&'static str, &'static str),
    date: &'static str,
    summary: &'static str,
    lines: &'static [RangeInclusive<usize>],
}

const MARIA: (&str, &str) = ("Мария Котова", "maria@shop.example");
const ILYA: (&str, &str) = ("Илья Соколов", "ilya@shop.example");
const ANNA: (&str, &str) = ("Анна Белова", "anna@shop.example");

/// Первый коммит: в нём все файлы проекта, а в показанном - строки, которых нет у остальных.
const FIRST_COMMIT: SampleCommit = SampleCommit {
    author: MARIA,
    date: "2026-03-12T11:20:00+0300",
    summary: "Оформление заказа",
    lines: &[],
};
/// Следующие коммиты по порядку.
const LATER_COMMITS: [SampleCommit; 3] = [
    SampleCommit {
        author: ILYA,
        date: "2026-06-24T16:05:00+0300",
        summary: "Стоимость доставки",
        lines: &[10..=10, 17..=17, 20..=24],
    },
    SampleCommit {
        author: ANNA,
        date: "2026-08-30T12:40:00+0300",
        summary: "Скидка по купону",
        lines: &[5..=5, 11..=14, 16..=17, 19..=19, 27..=27, 29..=33],
    },
    SampleCommit {
        author: MARIA,
        date: "2026-12-07T10:15:00+0300",
        summary: "Статус заказа",
        lines: &[25..=25, 26..=26],
    },
];

/// Строка, которой ещё нет в коммитах, и строка, которая в них другая, с прежним текстом.
const ADDED_LINE: usize = 22;
const MODIFIED_LINE: (usize, &str) = (10, "    private const int FREE_DELIVERY = 3000;");

/// Какая доля высоты над базовой линией нужна буквам под ней.
const DESCENT: f32 = 0.3;

const HOVER_CARD: AreaKey = AreaKey {
    component: ComponentId::Hints,
    area: AreaId::InfoPopup,
};

fn save_png(pixels: &[u32], path: &Path) {
    let file = std::io::BufWriter::new(fs::File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, SIZE.0 as u32, SIZE.1 as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let rgb_bytes: Vec<u8> = (pixels.iter())
        .flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8])
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgb_bytes).unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let source = entry.unwrap().path();
        let target = to.join(source.file_name().unwrap());
        match source.is_dir() {
            true => copy_dir(&source, &target),
            false => _ = fs::copy(&source, &target).unwrap(),
        }
    }
}

/// Показанный файл `text`, каким он был после первых `count` из следующих коммитов.
fn committed_text(text: &str, count: usize) -> String {
    let is_from = |commit: &SampleCommit, number: usize| {
        commit.lines.iter().any(|lines| lines.contains(&number))
    };
    // Строку, названную в нескольких коммитах, последний из них переписал.
    let origin = |number| {
        let index = LATER_COMMITS.iter().rposition(|it| is_from(it, number));

        index.map_or(0, |index| index + 1)
    };
    let numbered_lines = (1..).zip(text.lines());
    let old_lines = numbered_lines
        .filter(|&(number, _)| number != ADDED_LINE && origin(number) <= count)
        .map(|(number, line)| match number == MODIFIED_LINE.0 {
            true => MODIFIED_LINE.1,
            false => line,
        });

    old_lines.map(|line| format!("{line}\n")).collect()
}

fn run_git(dir: &Path, arguments: &[&str]) {
    let output = git_command(dir, arguments).output().expect("git");
    assert!(output.status.success(), "{arguments:?}: {output:?}");
}

fn commit(dir: &Path, commit: &SampleCommit) {
    run_git(dir, &["add", "-A"]);
    let (name, email) = commit.author;
    let author = [format!("user.name={name}"), format!("user.email={email}")];
    let mut command = git_command(
        dir,
        &["-c", &author[0], "-c", &author[1], "commit", "-q", "-m"],
    );
    for role in ["AUTHOR", "COMMITTER"] {
        command
            .env_remove(format!("GIT_{role}_NAME"))
            .env_remove(format!("GIT_{role}_EMAIL"))
            .env(format!("GIT_{role}_DATE"), commit.date);
    }
    let output = command.arg(commit.summary).output().expect("git");
    assert!(output.status.success(), "{output:?}");
}

/// Кладёт образец в `dir` репозиторием с историей, правкой показанного файла и новым файлом.
fn create_project(dir: &Path) {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/scenarios/screenshot/shop");
    copy_dir(&sample, dir);
    let shown_path = dir.join(SHOWN_FILE);
    let shown_text = fs::read_to_string(&shown_path).unwrap();
    let untracked_path = dir.join(UNTRACKED_FILE);
    let untracked_text = fs::read_to_string(&untracked_path).unwrap();
    fs::remove_file(&untracked_path).unwrap();
    run_git(dir, &["init", "-q", "-b", BRANCH]);
    let commits = [&FIRST_COMMIT].into_iter().chain(&LATER_COMMITS);
    for (index, sample_commit) in commits.enumerate() {
        fs::write(&shown_path, committed_text(&shown_text, index)).unwrap();
        commit(dir, sample_commit);
    }
    fs::write(&shown_path, shown_text).unwrap();
    fs::write(&untracked_path, untracked_text).unwrap();
}

/// Структура файла, о котором спросили: класс и его метод `quote`.
fn document_symbols(params: &Value) -> Value {
    let path = lsp::path(params["textDocument"]["uri"].as_str().unwrap()).unwrap();
    let text = fs::read_to_string(path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    // Объявление кончается скобкой с тем же отступом.
    let symbol = |declaration: &str, name: &str, kind: usize| {
        let start = lines.iter().position(|line| line.contains(declaration))?;
        let indent = lines[start].len() - lines[start].trim_start().len();
        let closing_line = format!("{}}}", " ".repeat(indent));
        let end = start + lines[start..].iter().position(|it| *it == closing_line)?;
        let range = json!({
            "start": {"line": start, "character": indent},
            "end": {"line": end, "character": indent + 1},
        });

        Some(json!({"name": name, "kind": kind, "range": range, "selectionRange": range}))
    };
    let Some(mut class) = symbol("class OrderService", "OrderService", 5) else {
        return json!([]);
    };
    class["children"] = json!([symbol("function quote(", "quote", 6)]);

    json!([class])
}

/// Надпись кадра: текст, занятое буквами место и видимая часть окна вокруг неё.
struct Label {
    text: String,
    rect: Rect,
    visible: Rect,
}

fn intersection(one: Rect, other: Rect) -> Rect {
    let (left, top) = (one.x.max(other.x), one.y.max(other.y));
    let right = (one.x + one.width).min(other.x + other.width);
    let bottom = (one.y + one.height).min(other.y + other.height);

    Rect::new(left, top, right - left, bottom - top)
}

/// Непустые надписи списка `list`.
fn labels(list: &DrawList) -> Vec<Label> {
    let window_rect = Rect::new(0.0, 0.0, SIZE.0 as f64, SIZE.1 as f64);
    // Угол вложенной области в окне и её видимая часть.
    let mut areas = vec![((0.0, 0.0), window_rect)];
    let mut labels = Vec::new();
    for item in list.items() {
        let ((x, y), visible) = *areas.last().unwrap();
        match item {
            Item::BeginClip(area) => {
                let corner = (x + area.left as f64, y + area.top as f64);
                let rect = Rect::new(corner.0, corner.1, area.width as f64, area.height as f64);
                areas.push((corner, intersection(visible, rect)));
            }
            Item::EndClip => _ = areas.pop(),
            Item::Text { line, at, .. } if !line.text().trim().is_empty() => {
                // Пробелы по краям места не занимают.
                let text = line.text();
                let stops = line.stops();
                let start = text.chars().take_while(|it| it.is_whitespace()).count();
                let end = text.trim_end().chars().count();
                let (left, right) = (stops[start], stops[end]);
                let height = line.baseline() * (1.0 + DESCENT);
                labels.push(Label {
                    text: text.trim().to_owned(),
                    rect: Rect::new(
                        x + f64::from(at.0 + left),
                        y + f64::from(at.1),
                        f64::from(right - left),
                        f64::from(height),
                    ),
                    visible,
                });
            }
            _ => {}
        }
    }

    labels
}

/// Проверяет, что каждая надпись кадра видна целиком и ни одна не лежит на другой, а окошко
/// подсказки не закрывает ни кода, ни прочих надписей.
fn check_labels(h: &Harness) {
    let all_labels: Vec<Label> = h.exec.frame().flat_map(labels).collect();
    let is_overlapping = |one: Rect, other: Rect| {
        let common = intersection(one, other);

        // Полпикселя - округление мест.
        common.width > 0.5 && common.height > 0.5
    };
    for (index, label) in all_labels.iter().enumerate() {
        let (text, rect) = (&label.text, label.rect);
        let visible = intersection(rect, label.visible);
        assert!(
            visible.width >= rect.width - 0.5 && visible.height >= rect.height - 0.5,
            "обрезано {text:?}: {rect:?} в {:?}",
            label.visible
        );
        assert!(!text.contains('…'), "сокращено {text:?}");
        for other in &all_labels[..index] {
            assert!(
                !is_overlapping(rect, other.rect),
                "{text:?} поверх {:?}",
                other.text
            );
        }
    }
    let card_rect = place_of(&h.exec, &HOVER_CARD).expect("подсказка открыта");
    let card_texts = words(h, &HOVER_CARD);
    let covered: Vec<&String> = (all_labels.iter())
        .filter(|label| is_overlapping(label.rect, card_rect))
        .map(|label| &label.text)
        .filter(|text| !card_texts.iter().any(|it| it.trim() == *text))
        .collect();
    assert!(covered.is_empty(), "под подсказкой {covered:?}");
}

/// Проверяет, что в кадре есть всё, ради чего он снят, и нет сообщений редактора.
fn check_contents(h: &Harness) {
    let path = h.path(SHOWN_FILE);
    assert_eq!(
        h.tabs(),
        "!OrderController.php Order.php DiscountCalculator.php *OrderService.php\
         |composer.json api.php Coupon.php *OrderTest.php"
    );
    for index in 0..2 {
        let tab_rows = h.rows(&h.tab_bar(index));
        let is_one_row = tab_rows.iter().all(|(rect, _)| rect.y == tab_rows[0].0.y);
        assert!(is_one_row, "вкладки в один ряд: {tab_rows:?}");
    }
    assert_eq!(
        h.changed_lines(SHOWN_FILE),
        [MODIFIED_LINE.0 - 1, ADDED_LINE - 1]
    );
    for name in [SHOWN_FILE, UNTRACKED_FILE] {
        let path = h.path(name);
        let colors = h.see::<Decorations>(&(ComponentId::Highlighting, path.clone()));
        assert!(colors.is_some_and(|it| it.syntax_colors.is_some()));
        let line_count = h.text(name).lines().count();
        let rows = &h.see::<Viewport>(&path).unwrap().rows;
        let shown_lines = rows.iter().filter(|row| row.line < line_count).count();
        assert_eq!(shown_lines, line_count, "{name} виден целиком");
    }

    let blame_area = AreaKey::new(ComponentId::Vcs, AreaId::Blame(path.clone()));
    let blame_texts = words(h, &blame_area);
    for author in ["М. Котова", "И. Соколов", "А. Белова"] {
        assert!(blame_texts.iter().any(|it| it == author), "{blame_texts:?}");
    }
    let mut reply_lines = HOVER_REPLY.lines();
    let declaration = reply_lines.find(|line| line.contains(HOVERED_METHOD));
    assert!(h.on_disk(DECLARATION_FILE).contains(declaration.unwrap()));
    let card_text = words(h, &HOVER_CARD).concat();
    let last_word = HOVER_REPLY.split_whitespace().last().unwrap();
    assert!(card_text.contains(HOVERED_METHOD) && card_text.contains(last_word));
    assert_eq!(
        h.see::<Breadcrumbs>(&path).unwrap(),
        &["OrderService", "quote"]
    );
    let title_texts = words(h, &WINDOW_BACKGROUND);
    assert!(title_texts.iter().any(|it| it == BRANCH), "{title_texts:?}");
    let logo = &h.see::<TitleIcon>(&()).expect("логотип").pixels;
    let mut title_items = (h.exec.drawn(&WINDOW_BACKGROUND)).flat_map(|list| list.items());
    let is_logo_drawn =
        title_items.any(|item| matches!(item, Item::Picture { pixels, .. } if pixels == logo));
    assert!(is_logo_drawn, "логотип у имени проекта");
    let status_texts = words(h, &STATUS_AREA);
    assert!(
        status_texts.iter().any(|it| it.starts_with("PHP")),
        "{status_texts:?}"
    );

    assert_eq!((h.notice(), h.title()), (None, None));
    assert!(h.problem_messages(SHOWN_FILE).is_empty());
    assert_eq!(h.shown_work(), None);
    assert_eq!(h.exec.views().style().theme, code_theme());
}

/// Тёмная тема со стилем подсветки снимка.
fn code_theme() -> Theme {
    let style = STYLES.iter().find(|(it, _)| *it == SYNTAX_STYLE);

    Theme::DARK.styled(style.expect("стиль подсветки").1)
}

/// Перетаскивает границу панелей в `DIVIDER_X`.
fn move_divider(h: &mut Harness) {
    let gap = h.see::<SplitLayout>(&()).unwrap().dividers[0].gap;
    let y = SIZE.1 as f64 / 2.0;
    let start = Point {
        x: gap.left as f64 + gap.width as f64 / 2.0,
        y,
    };
    h.exec.move_pointer(start);
    h.exec.press(start, Button::Left);
    let end = Point { x: DIVIDER_X, y };
    h.exec.move_pointer(end);
    h.exec.release(end, Button::Left);
    h.settle();
}

/// Открывает образец: дерево, две панели вкладок, авторов строк и подсказку о методе у курсора.
fn open_project(dir: PathBuf) -> Harness {
    let mut h = Harness::with_project(dir, window(SIZE.0 as f64, SIZE.1 as f64), false);
    h.name_server_program("phpantom_lsp");
    h.answers_with("textDocument/documentSymbol", document_symbols);
    let hover_reply = json!({"contents": {"kind": "markdown", "value": HOVER_REPLY}});
    h.answers("textDocument/hover", Ok(hover_reply));
    h.begin();
    // При масштабе кадра 1 редактор берёт эту же картинку.
    let logo = include_bytes!("../../../../assets/icons/pepe-256.png");
    let logo = pepe_lib::viewers::picture::png(logo).expect("логотип");
    h.exec.send(LayoutMsg::Favicon(logo));
    h.configure(|settings| {
        settings.languages[Language::Php.module()] = true;
        settings.theme = code_theme();
    });
    for name in LEFT_TABS.iter().chain([&SHOWN_FILE]) {
        h.open(name, false);
    }
    for (index, name) in RIGHT_TABS.iter().chain([&UNTRACKED_FILE]).enumerate() {
        h.open(name, index == 0);
    }
    move_divider(&mut h);
    h.click_at(h.tab("OrderService.php"), Button::Left);
    for dir in OPEN_DIRS {
        h.click_row(dir);
    }
    h.click_row(SHOWN_FILE);
    h.key("Ctrl+Alt+A");
    refresh(&mut h);

    let text = h.text(SHOWN_FILE);
    let mut lines = text.lines().enumerate();
    let word_start = lines.find_map(|(line, text)| Some((line, text.find(HOVERED_METHOD)?)));
    let point = h.code(SHOWN_FILE, word_start.expect("вызов метода"));
    h.click_at(point, Button::Left);
    h.exec.move_pointer(point);
    h.advance_and_wake(HOVER_DELAY);
    h.settle();

    h
}

#[test]
#[ignore = "снимок для README, запуск руками"]
fn screenshot() {
    let parent = TempDir::new("screenshot");
    let dir = parent.join(PROJECT);
    create_project(&dir);
    let mut h = open_project(dir);
    check_contents(&h);
    check_labels(&h);
    let mut pixels = vec![0; SIZE.0 * SIZE.1];
    h.exec.raster(&mut pixels, SIZE);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    save_png(&pixels, &root.join("docs/screenshot.png"));
}
