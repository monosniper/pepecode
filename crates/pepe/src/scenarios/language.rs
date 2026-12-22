//! Язык и git: сроки своих проверок, вопрос об исправлениях, вставка дополнения и отмена его
//! вопроса, докблоки библиотек, подсказки в коде, значки иерархии типов, пространство имён в
//! дереве, подсказка у курсора, значки интерфейсов, подписи языков в настройках, отметки строк
//! git и сброс окошка веток.

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use pepe_core::TextPosition;
use pepe_lib::{
    config::settings::{Check, Settings},
    diag::{Code, Problem, checks::EDIT_PAUSE},
    lsp,
};
use pepe_ui::{
    draw::code::{FOLD, GIT, MARK, TEXT_PAD},
    text::{Phrase, UiText, t},
};
use serde_json::{Value, json};

use super::{
    harness::{self, Harness, default_capabilities, in_both_orders},
    vcs::{both_repo, git, words},
};
use crate::{
    config::view::Language,
    exec::{
        ComponentCall, ComponentId,
        input::Button,
        place_of,
        view::{AreaId, AreaKey, Point},
        work::WorkQueue,
    },
    hints::view::InlayHints,
    panes::view::ShownFiles,
    popup::view::{OpenMenu, OpenMenuView},
    settings_screen::view::SCREEN,
    system::ServerEvent,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Decorations, Text, Viewport},
    },
};

fn at(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn caret(h: &Harness, name: &str) -> TextPosition {
    h.see::<Caret>(&h.path(name)).unwrap().position
}

/// Курсор в тексте `name` переходом на место `at`.
fn go(h: &mut Harness, name: &str, at: (usize, usize)) {
    let path = h.path(name);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: at.into(),
        cause: JumpCause::Jump,
    });
}

/// Показанный текст и курсор в нём.
fn shown(h: &Harness) -> (String, TextPosition) {
    let path = h.see::<ShownFiles>(&()).and_then(|it| it.active()).unwrap();
    let position = h.see::<Caret>(path).unwrap().position;
    let name = path.file_name().unwrap().to_string_lossy().into_owned();

    (name, position)
}

fn menu(h: &Harness) -> Option<OpenMenuView> {
    h.see::<OpenMenu>(&()).cloned()
}

/// Подписи под строками меню.
fn subs(menu: &OpenMenuView) -> Vec<String> {
    let sub = |shown: &crate::popup::view::VisibleItem| menu.items[shown.item].detail.clone();

    menu.visible_items.iter().map(sub).collect()
}

/// Середина значка у строки `line` текста `name`: левее места сворачивания и полосы git.
fn sign(h: &Harness, name: &str, line: usize) -> Point {
    let area = h.text_area(name);
    let mut sign = h.at(&area, line, 0);
    sign.x -= f64::from(TEXT_PAD + FOLD + GIT + MARK / 2.0);

    sign
}

/// Сервер PHP запущен и умеет `capabilities` поверх умений по умолчанию.
fn php(h: &mut Harness, capabilities: Value) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
        settings.inlays = false;
    });
    let mut able = default_capabilities();
    for (key, value) in capabilities.as_object().unwrap() {
        able["result"]["capabilities"][key] = value.clone();
    }
    h.set_initialize_result(Some(able));
}

// Свои проверки и исправления.

const CHECKED: &[(&str, &str)] = &[
    ("a.rs", "fn a() {}\n"),
    ("b.rs", "TODO b\n"),
    ("a.txt", "слово\n"),
];

/// Своя проверка `.rs`: строки с `TODO`.
fn checking(h: &mut Harness) {
    h.configure(|settings| {
        settings.checks.push(Check {
            name: "todo".into(),
            command: "grep -Hn TODO".into(),
            extensions: vec!["rs".into()],
            enabled: true,
        });
    });
}

/// Строки подчёркнутых своими проверками мест текста `name`.
fn checked(h: &Harness, name: &str) -> Vec<usize> {
    let decor = h.see::<Decorations>(&(ComponentId::Diag, h.path(name)));
    let lines = decor.map(|it| it.problems.iter().map(|problem| problem.0).collect());

    lines.unwrap_or_default()
}

/// Набор во втором файле срок первого не отодвигает: каждый проверяется через паузу после своей
/// правки; файл, который не берёт ни одна проверка, не проверяется.
#[test]
fn each_edited_file_is_checked_after_its_own_pause() {
    in_both_orders(CHECKED, |h| {
        checking(h);
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.open("a.txt", false);
        h.advance_and_wake(EDIT_PAUSE);
        h.settle();
        let before = h.check_job_count();
        assert_eq!((checked(h, "a.rs"), checked(h, "b.rs")), (vec![], vec![0]));
        h.type_in("x");
        h.advance_and_wake(EDIT_PAUSE * 2);
        h.settle();
        assert_eq!(h.check_job_count(), before, "a.txt не проверяется");
        h.open("a.rs", false);
        h.key("Ctrl+Home");
        h.type_in("// TODO\n");
        h.advance_and_wake(EDIT_PAUSE / 2);
        h.settle();
        h.open("b.rs", false);
        h.key("Ctrl+Home");
        h.key("Enter");
        h.key("Up");
        h.type_in("TODO");
        h.advance_and_wake(EDIT_PAUSE / 2);
        h.settle();
        assert_eq!(h.check_job_count(), before + 1, "срок a.rs не отодвинут");
        assert_eq!(checked(h, "a.rs"), [0]);
        assert_eq!(checked(h, "b.rs"), [1], "b.rs ещё не проверен");
        h.advance_and_wake(EDIT_PAUSE / 2 - Duration::from_millis(1));
        h.settle();
        assert_eq!(h.check_job_count(), before + 1);
        h.wait(1);
        h.settle();
        assert_eq!(h.check_job_count(), before + 2);
        assert_eq!(checked(h, "b.rs"), [0, 1]);
        h.advance_and_wake(EDIT_PAUSE * 2);
        h.settle();
        assert_eq!(h.check_job_count(), before + 2, "сроков больше нет");
    });
}

const ACTION: &str = "textDocument/codeAction";

/// В вопрос об исправлениях идут замечания сервера, место которых накрывает курсор, и его конец
/// тоже; замечание без кода - тоже.
#[test]
fn fixes_are_asked_only_with_the_problems_the_cursor_is_in() {
    let line = format!("{}\n", "x".repeat(100));
    in_both_orders(&[("a.rs", &line)], |h| {
        let mut able = default_capabilities();
        able["result"]["capabilities"]["codeActionProvider"] = json!(true);
        h.set_initialize_result(Some(able));
        h.open("a.rs", false);
        let warning = Problem {
            start: at(0, 62),
            end: at(0, 87),
            is_error: false,
            message: "m".into(),
            code: Some(Code::Text("c".into())),
        };
        let error = Problem {
            start: at(0, 30),
            end: at(0, 50),
            is_error: true,
            message: "x".into(),
            code: None,
        };
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).map(|text| text.revision());
        let problems = vec![warning, error];
        h.signal(|| ServerEvent::Problems {
            path: path.clone(),
            revision,
            problems: problems.clone(),
        });
        h.settle();
        h.answers(ACTION, Ok(json!([])));
        let asked = |h: &mut Harness, column: usize| {
            h.key("Home");
            for _ in 0..column {
                h.key("Right");
            }
            assert_eq!(caret(h, "a.rs"), at(0, column));
            h.key("Alt+Enter");
            h.settle();
            h.key("Esc");
            let heard = h.take_requests(ACTION);
            assert_eq!(heard.len(), 1, "курсор на {column}");
            let all = heard[0]["context"]["diagnostics"].as_array().cloned();
            let all = all.unwrap_or_default().into_iter();

            all.map(|it| it["message"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(asked(h, 67), ["m"]);
        assert_eq!(asked(h, 87), ["m"], "курсор в конце места");
        assert!(asked(h, 61).is_empty());
        assert_eq!(asked(h, 40), ["x"], "замечание без кода");
    });
}

// Дополнение.

const COMPLETED: &[(&str, &str)] = &[("a.rs", "alpha\nal\n")];

/// Набрано "p" после "al" второй строки, сервер ответил вариантом `item`.
fn completing(h: &mut Harness, item: Value) {
    h.answers("textDocument/completion", Ok(json!([item])));
    h.open("a.rs", false);
    go(h, "a.rs", (1, 2));
    h.key("p");
    h.settle();
    assert!(
        h.see::<crate::completion::view::CompletionList>(&())
            .is_some()
    );
}

/// Вставка с переводом строки ставит курсор за вставленным: на последней вставленной строке;
/// место `$1` шаблона - тоже по вставленным строкам.
#[test]
fn caret_stands_after_the_inserted_lines() {
    in_both_orders(COMPLETED, |h| {
        completing(h, json!({"label": "alpha", "insertText": "alpha(\n    1)"}));
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpha(\n    1)\n");
        assert_eq!(caret(h, "a.rs"), at(2, 6));
    });
    in_both_orders(COMPLETED, |h| {
        let snippet = "alpha(\n  $1\n)";
        completing(
            h,
            json!({"label": "alpha", "insertText": snippet, "insertTextFormat": 2}),
        );
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpha(\n  \n)\n");
        assert_eq!(caret(h, "a.rs"), at(2, 2));
    });
}

/// Нажатие в дерево мимо списка дополнения закрывает список и доходит до строки: глуха панель
/// только под меню.
#[test]
fn press_on_the_tree_past_the_completion_reaches_the_row() {
    in_both_orders(COMPLETED, |h| {
        completing(h, json!({"label": "alpha"}));
        h.click_at(h.row("a.rs"), Button::Left);
        assert!(
            h.see::<crate::completion::view::CompletionList>(&())
                .is_none()
        );
        assert_eq!(h.tree(), ["a.rs*"]);
    });
}

/// Как бы ни закрылся список - Esc, окошко поверх, щелчок мимо, правый щелчок по тексту, - ждущий
/// вопрос о вариантах отменён.
#[test]
fn every_way_of_closing_the_list_withdraws_its_question() {
    type Close = fn(&mut Harness);
    let ways: [(&str, Close); 4] = [
        ("Esc", |h| h.key("Esc")),
        ("окошко", Harness::quit),
        ("щелчок мимо", |h| {
            h.click(&h.text_area("a.rs"), 0, 0)
        }),
        ("правый щелчок", |h| {
            let at = h.at(&h.text_area("a.rs"), 0, 1);
            h.click_at(at, Button::Right);
        }),
    ];
    for (way, close) in ways {
        in_both_orders(COMPLETED, |h| {
            completing(h, json!({"label": "alpha"}));
            h.key("h");
            let withdrawn = h.cancelled_requests();
            h.work();
            close(h);
            assert_eq!(
                h.see::<crate::completion::view::CompletionList>(&()),
                None,
                "{way}"
            );
            assert!(h.cancelled_requests() > withdrawn, "{way}: вопрос снят");
            h.settle();
            assert_eq!(
                h.see::<crate::completion::view::CompletionList>(&()),
                None,
                "{way}: ответ не открыл"
            );
        });
    }
}

// Докблоки.

const DOCBLOCK: &str = "<?php\nclass A\n{\n    /**\n     * Описание.\n     *\n     * @param int $a первый\n     */\n    function a($a) {}\n}\n";

fn php_on(h: &mut Harness) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = false;
    });
}

/// Блок строк `head..=last` текста `name` оформлен: свёрнут в высокую строку `head`.
fn tall(h: &Harness, name: &str, (head, last): (usize, usize)) -> bool {
    let rows = &h.see::<Viewport>(&h.path(name)).expect("вид").rows;
    assert!(
        rows.iter().any(|row| row.line == head),
        "строка блока видна"
    );

    !rows.iter().any(|row| (head + 1..=last).contains(&row.line))
}

/// Переход внутрь оформленного блока раскрывает его, и он остаётся раскрытым; правка в первой
/// строке раскрывает его, и она попадает в текст; курсор проходит оформленный блок одним шагом.
#[test]
fn jump_or_edit_inside_a_docblock_opens_it_and_it_stays_open() {
    let name = "vendor/lib.php";
    in_both_orders(&[(name, DOCBLOCK)], |h| {
        php_on(h);
        h.open(name, false);
        h.settle();
        assert!(tall(h, name, (3, 7)), "после открытия");
        go(h, name, (6, 8));
        h.settle();
        assert!(!tall(h, name, (3, 7)), "переход внутрь");
        h.wait(100);
        h.settle();
        assert!(!tall(h, name, (3, 7)), "остаётся раскрытым");
        h.click_at(sign(h, name, 3), Button::Left);
        h.settle();
        assert!(tall(h, name, (3, 7)), "знак снова оформляет");
        go(h, name, (3, 0));
        h.settle();
        assert!(tall(h, name, (3, 7)), "курсор в первой строке");
        h.type_in("x");
        h.settle();
        assert!(!tall(h, name, (3, 7)), "правка раскрывает");
        assert!(h.text(name).contains("x    /**"));
        h.key("Ctrl+Z");
        h.settle();
        assert!(!tall(h, name, (3, 7)), "после отмены - раскрыт");
        h.click_at(sign(h, name, 3), Button::Left);
        h.settle();
        assert!(tall(h, name, (3, 7)));
        go(h, name, (2, 0));
        h.key("Down");
        h.key("Down");
        h.settle();
        assert_eq!(caret(h, name).line, 8, "блок - одним шагом");
        assert!(tall(h, name, (3, 7)));
    });
}

const TWO_BLOCKS: &str = "<?php\nclass A\n{\n    /**\n     * Один.\n     */\n    function a() {}\n    /**\n     * Два.\n     */\n    function b() {}\n}\n";

/// Щелчок по блоку показывает его текстом; нажатие его значка снова оформляет только его.
#[test]
fn sign_of_a_docblock_shown_as_text_renders_only_it_again() {
    let name = "vendor/two.php";
    in_both_orders(&[(name, TWO_BLOCKS)], |h| {
        php_on(h);
        h.open(name, false);
        h.settle();
        assert!(tall(h, name, (3, 5)) && tall(h, name, (7, 9)));
        h.click(&h.text_area(name), 3, 6);
        h.settle();
        assert!(!tall(h, name, (3, 5)), "щелчок - текстом");
        assert!(tall(h, name, (7, 9)));
        h.click(&h.text_area(name), 7, 6);
        h.settle();
        assert!(!tall(h, name, (7, 9)));
        h.click_at(sign(h, name, 3), Button::Left);
        h.settle();
        assert!(tall(h, name, (3, 5)), "знак - оформленным");
        assert!(!tall(h, name, (7, 9)), "другой блок не тронут");
    });
}

/// Нарисованная в тексте `name` надпись, в которой есть `part`.
fn drawn(h: &Harness, name: &str, part: &str) -> Point {
    let rows = h.rows(&h.text_area(name));
    let found = rows.iter().find(|(_, text)| text.contains(part));
    let (rect, _) = found.unwrap_or_else(|| panic!("{part}: {rows:?}"));

    Point {
        x: rect.x + rect.width / 2.0,
        y: rect.y + rect.height / 2.0,
    }
}

/// Ссылка докблока: адрес открывает страницу; имя кода спрашивает определение в месте имени в
/// тексте блока, когда сервер готов; курсор и блок остаются.
#[test]
fn links_of_a_docblock_open_the_page_or_ask_where_the_name_is_defined() {
    let spot = "<?php\nclass A\n{\n    /**\n     * См. {@link https://x.y сайт}.\n     *\n     * @see Builder::make()\n     */\n    function a() {}\n}\n";
    let name = "vendor/links.php";
    in_both_orders(&[(name, spot)], |h| {
        php(h, json!({}));
        h.set_initialize_result(None);
        h.open(name, false);
        h.settle();
        assert!(tall(h, name, (3, 7)));
        h.click_at(drawn(h, name, "Builder"), Button::Left);
        h.settle();
        assert!(
            h.take_requests("textDocument/definition").is_empty(),
            "сервер не готов"
        );
        assert_eq!(caret(h, name), at(0, 0));
        assert!(tall(h, name, (3, 7)), "блок оформлен");
        h.servers_ready();
        h.settle();
        let asked = h.take_requests("textDocument/definition");
        assert_eq!(asked.len(), 1, "вопрос дождался сервера");
        assert_eq!(asked[0]["position"], json!({"line": 6, "character": 21}));
        h.click_at(drawn(h, name, "сайт"), Button::Left);
        h.settle();
        assert_eq!(h.browsed(), ["https://x.y"]);
        assert!(tall(h, name, (3, 7)));
    });
}

// Подсказки в коде.

fn inlays_on(h: &mut Harness) {
    let module = Language::Rust.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = true;
    });
}

fn inlays(h: &Harness, name: &str) -> Vec<(usize, usize, String)> {
    let list = h
        .see::<InlayHints>(&h.path(name))
        .map(|it| it.list.to_vec());
    let place = |it: pepe_core::Inlay| (it.at.line, it.at.column, it.label.to_string());

    list.unwrap_or_default().into_iter().map(place).collect()
}

/// Места ответа - в символах (смайлик - две единицы UTF-16), подпись из частей склеена; до нового
/// ответа подсказки сдвигаются вслед за правкой, у удалённого символа - пропадают.
#[test]
fn inlays_take_characters_and_label_parts_and_go_with_their_sign() {
    in_both_orders(&[("a.rs", "<?php\nf($a, '😀', $b);\n")], |h| {
        inlays_on(h);
        let hint = |character: usize, label: Value| json!({"position": {"line": 1, "character": character}, "label": label, "kind": 2});
        let parts = json!([{"value": "z", "tooltip": "имя"}, {"value": ":"}]);
        let answer = json!([hint(2, json!("x:")), hint(6, json!("y:")), hint(12, parts)]);
        h.answers("textDocument/inlayHint", Ok(answer));
        h.open("a.rs", false);
        h.settle();
        let labels = |h: &Harness| {
            let all = inlays(h, "a.rs").into_iter();
            all.map(|(_, column, label)| (column, label))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(h),
            [(2, "x:".into()), (6, "y:".into()), (11, "z:".into())]
        );
        h.key("Down");
        h.type_in("g(");
        let columns = |h: &Harness| labels(h).into_iter().map(|it| it.0).collect::<Vec<_>>();
        assert_eq!(columns(h), [4, 8, 13]);
        for _ in 0..6 {
            h.key("Right");
        }
        assert_eq!(caret(h, "a.rs"), at(1, 8));
        h.key("Delete");
        assert_eq!(columns(h), [4, 12]);
    });
}

/// Ответ о части строк сменяет подсказки только этих строк, список - по порядку мест; видимые
/// строки, о которых при той же ревизии уже спрошено, не спрашиваются снова.
#[test]
fn arrived_inlays_replace_only_their_lines_and_stay_sorted() {
    let long = "x\n".repeat(45);
    in_both_orders(&[("a.rs", &long)], |h| {
        inlays_on(h);
        // Правило ответа по спрошенным строкам `start..end`.
        type Rule = fn(usize, usize) -> Vec<usize>;
        let rule: Arc<Mutex<Rule>> =
            Arc::new(Mutex::new(|start, end| vec![end - 1, start, end + 5]));
        let by = rule.clone();
        h.answers_with("textDocument/inlayHint", move |params| {
            let line = |key: &str| params["range"][key]["line"].as_u64().unwrap() as usize;
            let lines = (by.lock().unwrap())(line("start"), line("end"));
            let hint = |line: usize| {
                json!({"position": {"line": line, "character": 0}, "label": line.to_string()})
            };

            Value::Array(lines.into_iter().map(hint).collect())
        });
        let range = |asked: &Value| {
            let line = |key: &str| asked["range"][key]["line"].as_u64().unwrap() as usize;
            (line("start"), line("end"))
        };
        let lines = |h: &Harness| {
            let all = inlays(h, "a.rs").into_iter();
            all.map(|(line, ..)| line).collect::<Vec<_>>()
        };
        h.open("a.rs", false);
        h.settle();
        let asked = h.take_requests("textDocument/inlayHint");
        assert_eq!(asked.len(), 1);
        let (start, end) = range(&asked[0]);
        assert_eq!(start, 0);
        assert_eq!(
            lines(h),
            [0, end - 1],
            "чужая строка забыта, порядок - по месту"
        );
        *rule.lock().unwrap() = |start, _| vec![start];
        let at = h.at(&h.text_area("a.rs"), 2, 0);
        h.wheel(at, 1.0);
        h.wait(1000);
        h.settle();
        assert!(
            h.take_requests("textDocument/inlayHint").is_empty(),
            "строки уже спрошены"
        );
        h.key("Ctrl+End");
        h.wait(1000);
        h.settle();
        let asked = h.take_requests("textDocument/inlayHint");
        assert_eq!(asked.len(), 1);
        let (again, _) = range(&asked[0]);
        assert!(again > 0 && again < end - 1, "{again} {end}");
        assert_eq!(lines(h), [0, again], "строка обоих ответов сменилась");
    });
}

// Иерархия типов.

/// Тип поддельного сервера: файл, имя, строка объявления, интерфейс ли, методы со строками,
/// родители и прямые наследники. Тип объявлен с символа 6 своей строки, метод - с символа 4.
#[derive(Clone, Copy)]
struct Type {
    file: &'static str,
    name: &'static str,
    line: usize,
    interface: bool,
    methods: &'static [(&'static str, usize)],
    supers: &'static [&'static str],
    subs: &'static [&'static str],
}

/// `C extends B implements I`, `B extends A`; наследники `C` - `D` (у него свой `E`) и `F`.
const TYPES: &[Type] = &[
    Type {
        file: "C.php",
        name: "C",
        line: 1,
        interface: false,
        methods: &[("run", 3), ("stop", 4), ("own", 5)],
        supers: &["B", "I"],
        subs: &["D", "F"],
    },
    Type {
        file: "B.php",
        name: "B",
        line: 1,
        interface: false,
        methods: &[("stop", 5)],
        supers: &["A"],
        subs: &[],
    },
    Type {
        file: "A.php",
        name: "A",
        line: 1,
        interface: false,
        methods: &[("run", 6)],
        supers: &[],
        subs: &[],
    },
    Type {
        file: "I.php",
        name: "I",
        line: 1,
        interface: true,
        methods: &[("stop", 2), ("run", 3)],
        supers: &[],
        subs: &[],
    },
    Type {
        file: "D.php",
        name: "D",
        line: 1,
        interface: false,
        methods: &[("own", 3), ("run", 4)],
        supers: &["C"],
        subs: &["E"],
    },
    Type {
        file: "E.php",
        name: "E",
        line: 1,
        interface: false,
        methods: &[("run", 2)],
        supers: &["D"],
        subs: &[],
    },
    Type {
        file: "F.php",
        name: "F",
        line: 1,
        interface: false,
        methods: &[("other", 2)],
        supers: &["C"],
        subs: &[],
    },
];

/// Текст файла `file` с объявлениями его типов и методов на их строках.
fn source(types: &[Type], file: &str) -> String {
    let own: Vec<&Type> = types.iter().filter(|it| it.file == file).collect();
    let last = own
        .iter()
        .flat_map(|it| it.methods.iter().map(|(_, line)| *line));
    let mut lines = vec![String::new(); last.max().unwrap_or(1) + 2];
    lines[0] = "<?php".into();
    for kind in own {
        let word = if kind.interface { "interface" } else { "class" };
        lines[kind.line] = format!("{word} {}", kind.name);
        for (method, line) in kind.methods {
            lines[*line] = format!("    function {method}() {{}}");
        }
    }

    lines.join("\n") + "\n"
}

/// Файлы проекта по типам `types`.
fn sources(h: &Harness, types: &[Type]) {
    for kind in types {
        let path = h.path(kind.file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source(types, kind.file)).unwrap();
    }
}

fn range(line: usize, column: usize, last: usize) -> Value {
    json!({"start": {"line": line, "character": column},
        "end": {"line": last, "character": column + 1}})
}

fn kind(it: &Type) -> u32 {
    match it.interface {
        true => 11,
        false => 5,
    }
}

/// Элемент иерархии типа `name`.
fn item(root: &Path, types: &[Type], name: &str) -> Value {
    let it = types.iter().find(|it| it.name == name).unwrap();
    let uri = lsp::uri(&root.join(it.file));
    let line = it.line;

    json!({"name": it.name, "kind": kind(it), "uri": uri.as_str(),
        "range": range(line, 0, line + 29), "selectionRange": range(line, 6, line)})
}

/// Структура файла `file`: его типы с методами.
fn outline(root: &Path, types: &[Type], file: &Path) -> Value {
    let own = types.iter().filter(|it| root.join(it.file) == file);
    let symbols = own.map(|it| {
        let methods: Vec<Value> = (it.methods.iter())
            .map(|&(name, line)| {
                json!({"name": format!("{name}()"), "kind": 6,
                    "range": range(line, 4, line), "selectionRange": range(line, 4, line)})
            })
            .collect();
        let line = it.line;

        json!({"name": it.name, "kind": kind(it), "range": range(line, 0, line + 29),
            "selectionRange": range(line, 6, line), "children": methods})
    });

    Value::Array(symbols.collect())
}

/// Поддельной сервер PHP отвечает о структуре файла и иерархии по типам `types`, сменить которые
/// можно по ходу; `hierarchy` - говорит ли он, что умеет иерархию.
fn typed(h: &mut Harness, types: &'static [Type], hierarchy: bool) -> Arc<Mutex<&'static [Type]>> {
    php(h, json!({"typeHierarchyProvider": hierarchy}));
    sources(h, types);
    let shared = Arc::new(Mutex::new(types));
    let root = h.path("");
    let file = |params: &Value| {
        let uri = params["textDocument"]["uri"].as_str().unwrap();
        lsp::path(uri).unwrap()
    };
    let (known, at) = (shared.clone(), root.clone());
    h.answers_with("textDocument/documentSymbol", move |params| {
        outline(&at, &known.lock().unwrap(), &file(params))
    });
    let (known, at) = (shared.clone(), root.clone());
    h.answers_with("textDocument/prepareTypeHierarchy", move |params| {
        let types = *known.lock().unwrap();
        let (path, line) = (file(params), params["position"]["line"].as_u64().unwrap());
        let found = types
            .iter()
            .find(|it| at.join(it.file) == path && it.line as u64 == line);

        found.map_or(Value::Null, |it| json!([item(&at, types, it.name)]))
    });
    for (method, supers) in [
        ("typeHierarchy/supertypes", true),
        ("typeHierarchy/subtypes", false),
    ] {
        let (known, at) = (shared.clone(), root.clone());
        h.answers_with(method, move |params| {
            let types = *known.lock().unwrap();
            let name = params["item"]["name"].as_str().unwrap();
            let Some(it) = types.iter().find(|it| it.name == name) else {
                return Value::Null;
            };
            let names = if supers { it.supers } else { it.subs };

            Value::Array(names.iter().map(|name| item(&at, types, name)).collect())
        });
    }
    h.open("C.php", false);
    h.settle();

    shared
}

/// Значки у методов текста `name`: строка, вверх ли, унаследован ли, подсказка.
fn signs(h: &Harness, name: &str) -> Vec<(usize, bool, bool, String)> {
    let decor = h.see::<Decorations>(&(ComponentId::Nav, h.path(name)));
    let signs = decor.map(|it| {
        let all = it.method_icons.iter();
        all.map(|sign| {
            (
                sign.line,
                sign.to_parent,
                sign.inherited,
                sign.tooltip.to_string(),
            )
        })
        .collect()
    });

    signs.unwrap_or_default()
}

/// Места, к которым ведёт значок у строки `line` `C.php`: списком или переходом.
fn targets(h: &mut Harness, line: usize) -> Vec<String> {
    h.open("C.php", false);
    h.click_at(sign(h, "C.php", line), Button::Left);
    h.settle();
    if let Some(list) = menu(h) {
        h.key("Esc");
        return subs(&list);
    }
    let (name, position) = shown(h);

    vec![format!("{name}:{}:{}", position.line + 1, position.column)]
}

/// Значки по иерархии сервера: вверх и вниз, унаследованность, подсказки; цели - родитель,
/// интерфейс, наследники по глубине.
#[test]
fn signs_come_from_the_type_hierarchy_of_the_server() {
    in_both_orders(&[], |h| {
        typed(h, TYPES, true);
        let run = "Переопределяет A::run; Реализует I::run; Переопределён в 2 классах";
        let stop = "Переопределяет B::stop; Реализует I::stop";
        let own = Phrase::OverriddenIn(1).to_string();
        assert_eq!(
            signs(h, "C.php"),
            [
                (3, true, true, run.to_owned()),
                (4, true, true, stop.to_owned()),
                (5, false, true, own),
            ]
        );
        assert_eq!(targets(h, 3), ["A.php:7", "I.php:4", "D.php:5", "E.php:3"]);
        assert_eq!(targets(h, 4), ["B.php:6", "I.php:3"]);
        assert_eq!(targets(h, 5), ["D.php:4:4"]);
    });
}

/// Одна цель значка - переход к ней, несколько - список мест "определения run".
#[test]
fn press_on_a_sign_goes_to_the_only_method_and_lists_several() {
    in_both_orders(&[], |h| {
        typed(h, TYPES, true);
        h.click_at(sign(h, "C.php", 5), Button::Left);
        h.settle();
        assert_eq!(shown(h), ("D.php".into(), at(3, 4)));
        h.open("C.php", false);
        h.click_at(sign(h, "C.php", 3), Button::Left);
        h.settle();
        let list = menu(h).expect("список мест");
        assert_eq!(list.items.len(), 4);
        let head = list.places.expect("шапка мест");
        assert!(head.title.starts_with("Определения"), "{}", head.title);
        assert_eq!(head.name, "run");
    });
}

/// Метод, который только реализует метод интерфейса, - значок вверх, но не унаследованный.
#[test]
fn interface_only_sign_is_up_but_not_inherited() {
    const ONLY: &[Type] = &[
        Type {
            file: "C.php",
            name: "C",
            line: 1,
            interface: false,
            methods: &[("run", 3)],
            supers: &["I"],
            subs: &[],
        },
        Type {
            file: "I.php",
            name: "I",
            line: 1,
            interface: true,
            methods: &[("run", 2)],
            supers: &[],
            subs: &[],
        },
    ];
    in_both_orders(&[], |h| {
        typed(h, ONLY, true);
        assert_eq!(
            signs(h, "C.php"),
            [(3, true, false, "Реализует I::run".to_owned())]
        );
    });
}

/// Наследники из библиотек и из того же файла ниже класса в цели значка не берутся.
#[test]
fn heirs_in_libraries_and_in_the_same_file_are_left_out() {
    const HEIRS: &[Type] = &[
        Type {
            file: "C.php",
            name: "C",
            line: 1,
            interface: false,
            methods: &[("run", 3)],
            supers: &[],
            subs: &["L", "D", "Z"],
        },
        Type {
            file: "vendor/x/L.php",
            name: "L",
            line: 1,
            interface: false,
            methods: &[("run", 2)],
            supers: &["C"],
            subs: &[],
        },
        Type {
            file: "D.php",
            name: "D",
            line: 1,
            interface: false,
            methods: &[("run", 2)],
            supers: &["C"],
            subs: &[],
        },
        Type {
            file: "C.php",
            name: "Z",
            line: 40,
            interface: false,
            methods: &[("run", 42)],
            supers: &["C"],
            subs: &[],
        },
    ];
    in_both_orders(&[], |h| {
        typed(h, HEIRS, true);
        assert_eq!(targets(h, 3), ["D.php:3:4"]);
    });
}

/// Сервер без иерархии типов о ней не спрашивается, значков нет.
#[test]
fn server_without_type_hierarchy_is_not_asked_and_gives_no_signs() {
    in_both_orders(&[], |h| {
        typed(h, TYPES, false);
        assert!(
            h.take_requests("textDocument/prepareTypeHierarchy")
                .is_empty()
        );
        assert!(h.take_requests("typeHierarchy/supertypes").is_empty());
        assert_eq!(signs(h, "C.php"), []);
    });
}

/// Файл родителя сменился на диске - иерархия спрашивается заново; несвязанный файл её не
/// сбрасывает.
#[test]
fn changed_parent_file_on_disk_is_asked_again() {
    const CHANGED: &[Type] = &[
        TYPES[0],
        Type {
            methods: &[("stop", 5), ("run", 9)],
            ..TYPES[1]
        },
        TYPES[2],
        TYPES[3],
        TYPES[4],
        TYPES[5],
        TYPES[6],
    ];
    in_both_orders(&[("Other.php", "<?php\n")], |h| {
        let types = typed(h, TYPES, true);
        let hierarchy = |h: &Harness| {
            let asked = [
                "textDocument/prepareTypeHierarchy",
                "typeHierarchy/supertypes",
            ];
            asked
                .iter()
                .map(|method| h.take_requests(method).len())
                .sum::<usize>()
        };
        // Вопросы при открытии - не в счёт.
        hierarchy(h);
        h.change_on_disk("Other.php", "<?php\n\n");
        assert_eq!(hierarchy(h), 0, "несвязанный файл");
        *types.lock().unwrap() = CHANGED;
        sources(h, CHANGED);
        h.watched(&["B.php"]);
        h.settle();
        assert!(hierarchy(h) > 0, "спрошено заново");
        assert_eq!(targets(h, 3)[0], "B.php:10");
        let tip = &signs(h, "C.php")[0].3;
        assert!(tip.starts_with("Переопределяет B::run;"), "{tip}");
    });
}

// Переходы.

const TIP: AreaKey = AreaKey {
    component: ComponentId::Nav,
    area: AreaId::InfoPopup,
};

fn is_tip_shown(h: &Harness) -> bool {
    h.see::<crate::exec::view::Area>(&TIP).is_some()
}

/// Ctrl+B на пространстве имён при спрятанной панели: она открывается, строка каталога выбрана и
/// видна выбранной, фокус у текста; раскрыты только родители; первая клавиша дерева снимает
/// отметку найденного.
#[test]
fn found_namespace_dir_opens_the_panel_and_its_row_is_seen_selected() {
    let files = &[
        ("a.php", "<?php\nnamespace Crm\\Bots\\Model;\n"),
        ("Crm/Bots/Model/x.txt", ""),
    ];
    in_both_orders(files, |h| {
        php_on(h);
        h.open("a.php", false);
        let panel = |h: &Harness| h.see::<crate::layout::view::Split>(&()).unwrap().panel;
        for _ in 0..2 {
            if panel(h) > 0.0 {
                h.key("Alt+1");
                h.settle();
            }
        }
        assert_eq!(panel(h), 0.0, "панель спрятана");
        go(h, "a.php", (1, 15));
        h.key("Ctrl+B");
        h.settle();
        assert!(panel(h) > 0.0, "панель открыта");
        assert!(!is_tip_shown(h), "не найдено - не сказано");
        let tree = h.see::<crate::files::view::FileTree>(&()).unwrap();
        assert_eq!(
            tree.revealed_path.as_deref(),
            Some(h.path("Crm/Bots").as_path())
        );
        assert!(!tree.has_focus, "клавиши у текста");
        assert_eq!(h.focus(), h.text_area("a.php"));
        let rows = h.tree();
        assert!(rows.contains(&"Crm<".to_owned()), "{rows:?}");
        assert!(
            rows.contains(&" Bots<*".to_owned()),
            "строка выбрана: {rows:?}"
        );
        assert!(rows.contains(&"  Model>".to_owned()), "{rows:?}");
        h.key("Alt+1");
        assert_eq!(h.focus(), crate::files::view::TREE, "клавиши - дереву");
        h.key("Up");
        h.settle();
        let rows = h.tree();
        assert!(
            rows.contains(&"Crm<*".to_owned()),
            "клавиша дерева: {rows:?}"
        );
        assert!(rows.contains(&" Bots<".to_owned()), "{rows:?}");
        h.click(&h.text_area("a.php"), 0, 0);
        let tree = h.see::<crate::files::view::FileTree>(&()).unwrap();
        assert_eq!(tree.revealed_path, None, "отметки найденного нет");
    });
}

/// Подсказка у курсора исчезает от указателя только дальше дрожания от его первой точки.
#[test]
fn tip_at_the_cursor_stays_while_the_pointer_only_jitters() {
    in_both_orders(&[("a.rs", "fn main() {\n    beta();\n}\n")], |h| {
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 1, 6);
        h.answers("textDocument/definition", Ok(json!([])));
        h.key("Ctrl+B");
        h.settle();
        assert!(is_tip_shown(h));
        let first = h.at(&h.text_area("a.rs"), 0, 3);
        h.exec.move_pointer(first);
        h.settle();
        assert!(is_tip_shown(h), "первая точка указателя");
        let jitter = pepe_lib::nav::HINT_POINTER_SLACK;
        h.exec.move_pointer(Point {
            x: first.x + jitter / 2.0,
            ..first
        });
        h.settle();
        assert!(is_tip_shown(h), "дрожание");
        h.exec.move_pointer(Point {
            x: first.x + 2.0 * jitter,
            ..first
        });
        h.settle();
        assert!(!is_tip_shown(h), "указатель ушёл");
    });
}

// Значки интерфейсов.

/// Места имён интерфейса и его методов и свёртки ниже вставленной строки сдвигаются вслед за
/// текстом, и в ответе о прежнем тексте.
#[test]
fn interface_signs_below_an_inserted_line_follow_their_text() {
    let spot = "<?php\ninterface A\n{\n    function a();\n}\n";
    in_both_orders(&[("marks.php", spot)], |h| {
        php_on(h);
        let decor = |h: &Harness| {
            let decor = h
                .see::<Decorations>(&(ComponentId::Highlighting, h.path("marks.php")))
                .unwrap();
            let interfaces: Vec<(usize, usize)> = (decor.interface_names.iter())
                .map(|it| (it.line, it.column))
                .collect();

            (decor.foldable.to_vec(), interfaces)
        };
        h.open("marks.php", false);
        h.settle();
        let (folds, interfaces) = decor(h);
        assert_eq!(interfaces, [(1, 10), (3, 13)]);
        assert!(!folds.is_empty(), "свёртка интерфейса");
        let below = |by: usize| {
            let folds = folds.iter().map(|&(head, last)| (head + by, last + by));
            let interfaces = [(1 + by, 10), (3 + by, 13)];

            (folds.collect::<Vec<_>>(), interfaces.to_vec())
        };
        h.key("Enter");
        assert_eq!(decor(h), below(1));
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(decor(h), below(0));
        // Разбор текста с набранным держится, строка вставлена: ответ ставится сдвинутым.
        h.type_in("x");
        let held = held_parses(h);
        assert!(!held.is_empty(), "разбор взят");
        h.key("Enter");
        let done: Vec<_> = held.into_iter().map(|work| work.run(&*h.system)).collect();
        h.finish(done);
        while h.exec.receive_background() {}
        assert_eq!(decor(h), below(1), "ответ о прежнем тексте");
        h.settle();
        assert_eq!(decor(h), below(1));
    });
}

/// Всё, кроме разбора, - до тишины; разборы - взятыми.
fn held_parses(h: &mut Harness) -> Vec<crate::exec::work::RunnableWork> {
    let mut held = Vec::new();
    loop {
        let works = h.exec.take_works().into_iter();
        let (parses, rest): (Vec<_>, Vec<_>) =
            works.partition(|it| it.queue() == WorkQueue::Highlight);
        held.extend(parses);
        if rest.is_empty() && !h.exec.receive_background() {
            return held;
        }
        let done = rest.into_iter().map(|work| work.run(&*h.system)).collect();
        h.finish(done);
    }
}

// Подписи языков в настройках.

/// Подпись строки языка `name` на экране настроек: надписи правее имени на его высоте.
fn language_row(h: &Harness, name: &str) -> String {
    let rows = h.rows(&SCREEN);
    let found = rows.iter().find(|(_, text)| text == name);
    let (rect, _) = found.unwrap_or_else(|| panic!("{name}: {rows:?}"));
    let beside = rows.iter().filter(|(it, text)| {
        (it.y - rect.y).abs() < rect.height / 2.0 && it.x > rect.x && text != name
    });
    let words: Vec<&str> = beside.map(|(_, text)| text.as_str()).collect();

    words.join(" ")
}

/// Раздел языков экрана настроек открыт в высоком окне.
fn languages(h: &mut Harness) {
    h.resize(harness::WIDTH, 1600.0);
    h.key("Ctrl+Comma");
    h.key("Tab");
    h.key("Tab");
    h.settle();
    assert_eq!(
        h.see::<crate::settings_screen::view::SettingsState>(&())
            .map(|it| it.selected.0),
        Some(2)
    );
}

/// Подпись языка: выключен; сервер поднимется с первым файлом; готовится; запущен; у языка без
/// сервера подписи нет.
#[test]
fn language_row_tells_what_its_server_is_doing() {
    let files = &[("a.py", "x = 1\n")];
    in_both_orders(files, |h| {
        let markdown = Language::Markdown.module();
        let php = Language::Php.module();
        let change = |settings: &mut Settings| {
            settings.languages[markdown] = true;
            settings.languages[php] = true;
            settings.languages[Language::Go.module()] = false;
            settings.languages[Language::Python.module()] = true;
            settings.servers[Language::Python.module()].command = "pylsp".into();
        };
        h.configure(change);
        languages(h);
        assert_eq!(language_row(h, "go"), t(UiText::LanguageOff));
        assert_eq!(language_row(h, "python"), t(UiText::ServerWithFirstFile));
        assert_eq!(language_row(h, "markdown"), "");
        h.key("Esc");
        // Команда сервера ищется: поиск взят и не кончен.
        h.ask_open("a.py", false);
        let mut tools = Vec::new();
        loop {
            let works = h.exec.take_works().into_iter();
            let (found, rest): (Vec<_>, Vec<_>) =
                works.partition(|it| it.queue() == WorkQueue::Programs);
            tools.extend(found);
            if rest.is_empty() && !h.exec.receive_background() {
                break;
            }
            let done = rest.into_iter().map(|work| work.run(&*h.system)).collect();
            h.finish(done);
        }
        assert!(!tools.is_empty(), "поиск команды");
        languages(h);
        assert_eq!(language_row(h, "python"), t(UiText::PreparingServer));
        h.key("Esc");
        let done = tools.into_iter().map(|work| work.run(&*h.system)).collect();
        h.finish(done);
        h.settle();
        languages(h);
        assert_eq!(language_row(h, "python"), t(UiText::ServerRunning));
        h.key("Esc");
    });
}

// Git.

/// Отметки изменённых строк окна просмотра и колонка авторов ниже вставленной строки
/// сдвигаются вслед за текстом.
#[test]
fn changed_lines_and_authors_below_an_inserted_line_follow_their_text() {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[("a.txt", "1\n2\n3\n4\n5\n"), ("b.txt", "б\n")];
        let mut h = Harness::not_started(files, reversed);
        git(&h, &["init", "-q", "-b", "trunk"]);
        git(&h, &["add", "-A"]);
        git(&h, &["commit", "-q", "-m", "начало"]);
        let base = std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(h.path(""))
            .output()
            .expect("git");
        let base = String::from_utf8_lossy(&base.stdout).trim().to_owned();
        std::fs::write(h.path("a.txt"), "1\n2\n3\nчетыре\n5\n").unwrap();
        git(&h, &["commit", "-q", "-am", "ветка"]);
        h.begin();
        let label = Some("ветка".into());
        h.exec
            .send(crate::vcs::msg::VcsMsg::ReviewWindow { base, label });
        h.settle();
        h.open("a.txt", false);
        h.key("Ctrl+Alt+A");
        h.settle();
        let changed = |h: &Harness| {
            let decor = h.see::<Decorations>(&(ComponentId::Vcs, h.path("a.txt")));
            decor
                .map(|it| it.changed_lines.to_vec())
                .unwrap_or_default()
        };
        let column = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.txt")),
        };
        // Строки текста, у которых в колонке есть подпись.
        let signed = |h: &Harness| {
            let top = place_of(&h.exec, &column).unwrap().y;
            let line = h.exec.views().style().line() as f64;
            let mut rows: Vec<usize> = (h.rows(&column).iter())
                .map(|(rect, _)| ((rect.y - top) / line) as usize)
                .collect();
            rows.dedup();

            rows
        };
        assert_eq!(changed(&h), [3]);
        assert_eq!(signed(&h), [0, 1, 2, 3, 4]);
        h.key("Ctrl+Home");
        h.key("Enter");
        h.work();
        assert_eq!(changed(&h), [4], "отметка уехала");
        assert_eq!(signed(&h), [1, 2, 3, 4, 5], "у новой строки автора нет");
        h.check();
    }
}

const BRANCH_LINE: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
};

/// `Vcs` паникует на приходе веток в открытое окошко: после сброса строка окошка закрыта, а не
/// висит; окошко открывается снова.
#[test]
fn panic_on_the_arriving_branches_closes_the_branch_line() {
    both_repo(&[("a.txt", "один\n")], |h| {
        git(h, &["branch", "dev"]);
        h.key("Ctrl+Shift+G");
        h.panic_at(ComponentId::Vcs, ComponentCall::Handle, 0);
        h.work();
        h.assert_panicked();
        h.settle();
        assert!(words(h, &BRANCH_LINE).is_empty(), "строка закрыта");
        h.key("Ctrl+Shift+G");
        h.work();
        assert!(words(h, &BRANCH_LINE).iter().any(|it| it == "dev"));
        h.key("Esc");
    });
}
