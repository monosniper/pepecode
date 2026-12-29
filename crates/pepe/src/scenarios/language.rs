//! Язык и git: проверки после паузы набора, исправления, дополнение, докблоки библиотек, подсказки
//! в коде, иерархия типов и её значки, подписи языков в настройках, отметки изменённых строк и
//! окошко веток.

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use pepe_core::TextPosition;
use pepe_lib::{
    config::settings::{Check, Settings},
    diag::{Problem, checks::EDIT_PAUSE},
    lsp,
};
use pepe_ui::{
    draw::code::{FOLD, GIT, MARK, TEXT_PAD},
    text::{Phrase, UiText, t},
};
use serde_json::{Value, json};

use super::{
    harness::{self, Harness, MAX_WORK_ROUNDS, default_capabilities, in_both_orders},
    nav::current_location,
    vcs::{both_repo, git, words},
};
use crate::{
    config::view::Language,
    exec::{
        ComponentCall, ComponentId,
        input::Button,
        place_of,
        view::{Activity, AreaId, AreaKey, Point, WorkIndicator, WorkIndicators},
        work::WorkQueue,
    },
    hints::view::InlayHints,
    popup::view::{OpenMenu, OpenMenuView},
    settings_screen::view::SCREEN,
    system::ServerEvent,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Decorations, Text, Viewport},
    },
};

fn position(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

/// Ставит курсор в тексте `name` переходом к месту `target`.
fn jump_to(h: &mut Harness, name: &str, target: (usize, usize)) {
    let path = h.path(name);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: target.into(),
        cause: JumpCause::Jump,
    });
}

fn open_menu(h: &Harness) -> Option<OpenMenuView> {
    h.see::<OpenMenu>(&()).cloned()
}

/// Пояснения под строками меню.
fn menu_details(menu: &OpenMenuView) -> Vec<String> {
    let detail = |visible_item: &crate::popup::view::VisibleItem| {
        menu.items[visible_item.item].detail.clone()
    };

    menu.visible_items.iter().map(detail).collect()
}

/// Середина значка у строки `line` текста `name`: он стоит левее места сворачивания и полосы git.
fn icon_point(h: &Harness, name: &str, line: usize) -> Point {
    let area = h.text_area(name);
    let mut point = h.at(&area, line, 0);
    point.x -= f64::from(TEXT_PAD + FOLD + GIT + MARK / 2.0);

    point
}

/// Запускает сервер PHP, который умеет `capabilities` сверх умений по умолчанию.
fn start_php_server(h: &mut Harness, capabilities: Value) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
        settings.inlays = false;
    });
    let mut initialize_result = default_capabilities();
    for (key, value) in capabilities.as_object().unwrap() {
        initialize_result["result"]["capabilities"][key] = value.clone();
    }
    h.set_initialize_result(Some(initialize_result));
}

// Проверки пользователя и исправления.

const CHECK_FILES: &[(&str, &str)] = &[
    ("a.rs", "fn a() {}\n"),
    ("b.rs", "TODO b\n"),
    ("a.txt", "слово\n"),
];

/// Включает свою проверку, которая находит в файлах `.rs` строки с `TODO`.
fn enable_todo_check(h: &mut Harness) {
    h.configure(|settings| {
        settings.checks.push(Check {
            name: "todo".into(),
            command: "grep -Hn TODO".into(),
            extensions: vec!["rs".into()],
            enabled: true,
        });
    });
}

/// Номера строк текста `name`, которые подчеркнули проверки.
fn checked_lines(h: &Harness, name: &str) -> Vec<usize> {
    let decorations = h.see::<Decorations>(&(ComponentId::Diag, h.path(name)));
    let lines = decorations.map(|it| it.problems.iter().map(|problem| problem.0).collect());

    lines.unwrap_or_default()
}

/// Каждый файл проверяется через паузу после своей правки, и набор в другом файле её не продлевает.
/// Файл, для которого проверок нет, не проверяется.
#[test]
fn each_edited_file_is_checked_after_its_own_pause() {
    in_both_orders(CHECK_FILES, |h| {
        enable_todo_check(h);
        h.open("a.rs", false);
        h.open("b.rs", false);
        h.open("a.txt", false);
        h.advance_and_wake(EDIT_PAUSE);
        h.settle();
        let check_count = h.check_job_count();
        assert_eq!(
            (checked_lines(h, "a.rs"), checked_lines(h, "b.rs")),
            (vec![], vec![0])
        );
        h.type_in("x");
        h.advance_and_wake(EDIT_PAUSE * 2);
        h.settle();
        assert_eq!(h.check_job_count(), check_count, "a.txt не проверяется");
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
        assert_eq!(
            h.check_job_count(),
            check_count + 1,
            "срок a.rs не отодвинут"
        );
        assert_eq!(checked_lines(h, "a.rs"), [0]);
        assert_eq!(checked_lines(h, "b.rs"), [1], "b.rs ещё не проверен");
        h.advance_and_wake(EDIT_PAUSE / 2 - Duration::from_millis(1));
        h.settle();
        assert_eq!(h.check_job_count(), check_count + 1);
        h.wait(1);
        h.settle();
        assert_eq!(h.check_job_count(), check_count + 2);
        assert_eq!(checked_lines(h, "b.rs"), [0, 1]);
        h.advance_and_wake(EDIT_PAUSE * 2);
        h.settle();
        assert_eq!(h.check_job_count(), check_count + 2, "сроков больше нет");
    });
}

const ACTION: &str = "textDocument/codeAction";

/// С вопросом об исправлениях отправляются только замечания, внутри которых или в конце которых
/// стоит курсор.
#[test]
fn fixes_are_asked_only_with_the_problems_the_cursor_is_in() {
    let line = format!("{}\n", "x".repeat(100));
    in_both_orders(&[("a.rs", &line)], |h| {
        let mut initialize_result = default_capabilities();
        initialize_result["result"]["capabilities"]["codeActionProvider"] = json!(true);
        h.set_initialize_result(Some(initialize_result));
        h.open("a.rs", false);
        let problem = |(start, end), message: &str| Problem {
            start: position(0, start),
            end: position(0, end),
            is_error: true,
            message: message.into(),
            diagnostic: harness::sent_diagnostic(message),
        };
        let path = h.path("a.rs");
        let revision = h.see::<Text>(&path).map(|text| text.revision());
        let problems = vec![problem((62, 87), "m"), problem((30, 50), "x")];
        h.signal(|| ServerEvent::Problems {
            path: path.clone(),
            revision,
            problems: problems.clone(),
        });
        h.settle();
        h.answers(ACTION, Ok(json!([])));
        let sent_problems = |h: &mut Harness, column: usize| {
            h.key("Home");
            for _ in 0..column {
                h.key("Right");
            }
            assert_eq!(h.caret_position("a.rs"), position(0, column));
            h.key("Alt+Enter");
            h.settle();
            h.key("Esc");
            let requests = h.take_requests(ACTION);
            assert_eq!(requests.len(), 1, "курсор на {column}");
            let diagnostics = requests[0]["context"]["diagnostics"].as_array().cloned();
            let diagnostics = diagnostics.unwrap_or_default().into_iter();

            diagnostics
                .map(|it| it["message"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(sent_problems(h, 67), ["m"]);
        assert_eq!(sent_problems(h, 87), ["m"], "курсор в конце места");
        assert!(sent_problems(h, 61).is_empty());
        assert_eq!(sent_problems(h, 40), ["x"]);
    });
}

// Дополнение.

const COMPLETION_FILES: &[(&str, &str)] = &[("a.rs", "alpha\nal\n")];

/// Набирает "p" после "al" во второй строке; сервер предлагает вариант `item`.
fn open_completion(h: &mut Harness, item: Value) {
    h.answers("textDocument/completion", Ok(json!([item])));
    h.open("a.rs", false);
    jump_to(h, "a.rs", (1, 2));
    h.key("p");
    h.settle();
    assert!(
        h.see::<crate::completion::view::CompletionList>(&())
            .is_some()
    );
}

/// После вставки из нескольких строк курсор стоит за вставленным, на последней его строке, а место
/// `$1` шаблона тоже отсчитывается от вставленных строк.
#[test]
fn caret_stands_after_the_inserted_lines() {
    in_both_orders(COMPLETION_FILES, |h| {
        open_completion(h, json!({"label": "alpha", "insertText": "alpha(\n    1)"}));
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpha(\n    1)\n");
        assert_eq!(h.caret_position("a.rs"), position(2, 6));
    });
    in_both_orders(COMPLETION_FILES, |h| {
        let snippet = "alpha(\n  $1\n)";
        open_completion(
            h,
            json!({"label": "alpha", "insertText": snippet, "insertTextFormat": 2}),
        );
        h.key("Tab");
        assert_eq!(h.text("a.rs"), "alpha\nalpha(\n  \n)\n");
        assert_eq!(h.caret_position("a.rs"), position(2, 2));
    });
}

/// Нажатие в дерево закрывает список дополнения и выбирает строку: пропускать нажатие панель не
/// должна только при открытом меню.
#[test]
fn press_on_the_tree_past_the_completion_reaches_the_row() {
    in_both_orders(COMPLETION_FILES, |h| {
        open_completion(h, json!({"label": "alpha"}));
        h.click_at(h.row("a.rs"), Button::Left);
        assert!(
            h.see::<crate::completion::view::CompletionList>(&())
                .is_none()
        );
        assert_eq!(h.tree(), ["a.rs*"]);
    });
}

/// Как бы список ни закрылся, ждущий вопрос о вариантах отменяется.
#[test]
fn every_way_of_closing_the_list_withdraws_its_question() {
    type Close = fn(&mut Harness);
    let close_ways: [(&str, Close); 4] = [
        ("Esc", |h| h.key("Esc")),
        ("окошко", Harness::quit),
        ("щелчок мимо", |h| {
            h.click(&h.text_area("a.rs"), 0, 0)
        }),
        ("правый щелчок", |h| {
            let point = h.at(&h.text_area("a.rs"), 0, 1);
            h.click_at(point, Button::Right);
        }),
    ];
    for (way_name, close) in close_ways {
        in_both_orders(COMPLETION_FILES, |h| {
            open_completion(h, json!({"label": "alpha"}));
            h.key("h");
            let cancelled_count = h.cancelled_requests();
            h.work();
            close(h);
            assert_eq!(
                h.see::<crate::completion::view::CompletionList>(&()),
                None,
                "{way_name}"
            );
            assert!(
                h.cancelled_requests() > cancelled_count,
                "{way_name}: вопрос снят"
            );
            h.settle();
            assert_eq!(
                h.see::<crate::completion::view::CompletionList>(&()),
                None,
                "{way_name}: ответ не открыл"
            );
        });
    }
}

// Докблоки.

const DOCBLOCK: &str = "<?php\nclass A\n{\n    /**\n     * Описание.\n     *\n     * @param int $a первый\n     */\n    function a($a) {}\n}\n";

fn enable_php(h: &mut Harness) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = false;
    });
}

/// Оформлен ли докблок из строк `first..=last` текста `name`: все его строки свёрнуты в одну
/// высокую строку `first`.
fn is_block_rendered(h: &Harness, name: &str, (first, last): (usize, usize)) -> bool {
    let rows = &h.see::<Viewport>(&h.path(name)).expect("вид").rows;
    assert!(
        rows.iter().any(|row| row.line == first),
        "строка блока видна"
    );

    !rows
        .iter()
        .any(|row| (first + 1..=last).contains(&row.line))
}

/// Переход внутрь оформленного докблока или правка в его первой строке показывает его текстом, и он
/// остаётся текстом. Клавиша "вниз" проходит оформленный докблок за один шаг.
#[test]
fn jump_or_edit_inside_a_docblock_opens_it_and_it_stays_open() {
    let name = "vendor/lib.php";
    in_both_orders(&[(name, DOCBLOCK)], |h| {
        enable_php(h);
        h.open(name, false);
        h.settle();
        assert!(is_block_rendered(h, name, (3, 7)), "после открытия");
        jump_to(h, name, (6, 8));
        h.settle();
        assert!(!is_block_rendered(h, name, (3, 7)), "переход внутрь");
        h.wait(100);
        h.settle();
        assert!(!is_block_rendered(h, name, (3, 7)), "остаётся раскрытым");
        h.click_at(icon_point(h, name, 3), Button::Left);
        h.settle();
        assert!(is_block_rendered(h, name, (3, 7)), "знак снова оформляет");
        jump_to(h, name, (3, 0));
        h.settle();
        assert!(is_block_rendered(h, name, (3, 7)), "курсор в первой строке");
        h.type_in("x");
        h.settle();
        assert!(!is_block_rendered(h, name, (3, 7)), "правка раскрывает");
        assert!(h.text(name).contains("x    /**"));
        h.key("Ctrl+Z");
        h.settle();
        assert!(
            !is_block_rendered(h, name, (3, 7)),
            "после отмены - раскрыт"
        );
        h.click_at(icon_point(h, name, 3), Button::Left);
        h.settle();
        assert!(is_block_rendered(h, name, (3, 7)));
        jump_to(h, name, (2, 0));
        h.key("Down");
        h.key("Down");
        h.settle();
        assert_eq!(h.caret_position(name).line, 8, "блок - одним шагом");
        assert!(is_block_rendered(h, name, (3, 7)));
    });
}

const TWO_BLOCKS: &str = "<?php\nclass A\n{\n    /**\n     * Один.\n     */\n    function a() {}\n    /**\n     * Два.\n     */\n    function b() {}\n}\n";

/// Первая и последняя строки докблоков файла `name` и их тексты.
fn docblocks(h: &Harness, name: &str) -> Vec<(usize, usize, String)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Hints, h.path(name)));
    let blocks = decorations.into_iter().flat_map(|it| it.docs.iter());

    blocks
        .map(|block| (block.head, block.last, block.text.clone()))
        .collect()
}

/// После правки докблоки сразу стоят на новых строках, а сам текст перечитывается в фоне.
#[test]
fn docblocks_follow_the_edit_and_are_read_again_in_the_background() {
    let name = "vendor/lib.php";
    in_both_orders(&[(name, TWO_BLOCKS)], |h| {
        enable_php(h);
        h.open(name, false);
        h.settle();
        let [first, second] = &docblocks(h, name)[..] else {
            panic!("{:?}", docblocks(h, name));
        };
        assert_eq!(((first.0, first.1), (second.0, second.1)), ((3, 5), (7, 9)));
        let (first, second) = (first.2.clone(), second.2.clone());
        assert!(first.contains("Один.") && second.contains("Два."));

        jump_to(h, name, (1, 0));
        h.key("Enter");
        let shifted = vec![(4, 6, first.clone()), (8, 10, second.clone())];
        assert_eq!(docblocks(h, name), shifted);
        assert!(is_block_rendered(h, name, (4, 6)) && is_block_rendered(h, name, (8, 10)));
        h.settle();
        assert_eq!(docblocks(h, name), shifted);

        // Правка внутри блока: до ответа у него прежний текст, но уже новые края.
        jump_to(h, name, (5, 7));
        h.key("Enter");
        h.type_in("* Новый. ");
        assert_eq!(docblocks(h, name)[0], (4, 7, first.clone()));
        h.settle();
        let blocks = docblocks(h, name);
        assert_eq!((blocks[0].0, blocks[0].1), (4, 7));
        assert!(blocks[0].2.contains("Новый."), "{}", blocks[0].2);
        assert_eq!(blocks[1], (9, 11, second.clone()));
        assert!(is_block_rendered(h, name, (9, 11)));

        // Новый блок находит только чтение текста.
        jump_to(h, name, (1, 0));
        for line in ["/**", "* Три.", "*/"] {
            h.type_in(line);
            h.key("Enter");
        }
        assert_eq!(docblocks(h, name).len(), 2);
        h.settle();
        assert_eq!(docblocks(h, name).len(), 3);
        assert_eq!(docblocks(h, name)[0].0, 1);
    });
}

/// Паника между правкой и ответом: поиск прерван, но текст читается снова.
#[test]
fn interrupted_docblock_search_is_repeated() {
    let name = "vendor/lib.php";
    in_both_orders(&[(name, TWO_BLOCKS)], |h| {
        enable_php(h);
        h.open(name, false);
        h.settle();
        jump_to(h, name, (4, 7));
        h.type_in("Ещё ");
        h.exec.panic_component(ComponentId::Hints);
        h.settle();
        assert!(docblocks(h, name)[0].2.contains("Ещё"));
    });
}

/// Щелчок по докблоку показывает его текстом, а нажатие его значка снова оформляет только его.
#[test]
fn sign_of_a_docblock_shown_as_text_renders_only_it_again() {
    let name = "vendor/two.php";
    in_both_orders(&[(name, TWO_BLOCKS)], |h| {
        enable_php(h);
        h.open(name, false);
        h.settle();
        assert!(is_block_rendered(h, name, (3, 5)) && is_block_rendered(h, name, (7, 9)));
        h.click(&h.text_area(name), 3, 6);
        h.settle();
        assert!(!is_block_rendered(h, name, (3, 5)), "щелчок - текстом");
        assert!(is_block_rendered(h, name, (7, 9)));
        h.click(&h.text_area(name), 7, 6);
        h.settle();
        assert!(!is_block_rendered(h, name, (7, 9)));
        h.click_at(icon_point(h, name, 3), Button::Left);
        h.settle();
        assert!(is_block_rendered(h, name, (3, 5)), "знак - оформленным");
        assert!(!is_block_rendered(h, name, (7, 9)), "другой блок не тронут");
    });
}

/// Середина нарисованной в тексте `name` надписи, в которой есть `part`.
fn label_center(h: &Harness, name: &str, part: &str) -> Point {
    let rows = h.rows(&h.text_area(name));
    let row = rows.iter().find(|(_, text)| text.contains(part));
    let (rect, _) = row.unwrap_or_else(|| panic!("{part}: {rows:?}"));

    Point {
        x: rect.x + rect.width / 2.0,
        y: rect.y + rect.height / 2.0,
    }
}

/// Адрес в докблоке открывает страницу. Имя из кода спрашивает у сервера определение, как только
/// сервер готов, а курсор и оформление докблока не меняются.
#[test]
fn links_of_a_docblock_open_the_page_or_ask_where_the_name_is_defined() {
    let docblock = "<?php\nclass A\n{\n    /**\n     * См. {@link https://x.y сайт}, {@link mailto:a@b.c почта}.\n     *\n     * @see Builder::make()\n     */\n    function a() {}\n}\n";
    let name = "vendor/links.php";
    in_both_orders(&[(name, docblock)], |h| {
        start_php_server(h, json!({}));
        h.set_initialize_result(None);
        h.open(name, false);
        h.settle();
        assert!(is_block_rendered(h, name, (3, 7)));
        h.click_at(label_center(h, name, "Builder"), Button::Left);
        h.settle();
        assert!(
            h.take_requests("textDocument/definition").is_empty(),
            "сервер не готов"
        );
        assert_eq!(h.caret_position(name), position(0, 0));
        assert!(is_block_rendered(h, name, (3, 7)), "блок оформлен");
        h.servers_ready();
        h.settle();
        let requests = h.take_requests("textDocument/definition");
        assert_eq!(requests.len(), 1, "вопрос дождался сервера");
        assert_eq!(requests[0]["position"], json!({"line": 6, "character": 21}));
        h.click_at(label_center(h, name, "сайт"), Button::Left);
        h.settle();
        assert_eq!(h.browsed_links(), ["https://x.y"]);
        h.click_at(label_center(h, name, "почта"), Button::Left);
        h.settle();
        assert_eq!(h.browsed_links(), ["mailto:a@b.c"]);
        assert!(h.take_requests("textDocument/definition").is_empty());
        assert!(is_block_rendered(h, name, (3, 7)));
    });
}

/// Текст поправили, пока вопрос о ссылке ждал сервера: спрашивают о том же имени, а не о слове у
/// курсора.
#[test]
fn link_of_a_docblock_follows_the_edits_made_while_it_waits() {
    let docblock = "<?php\nclass A\n{\n    /**\n     * @see Builder::make()\n     */\n    function a() {}\n}\n";
    let name = "vendor/links.php";
    in_both_orders(&[(name, docblock)], |h| {
        start_php_server(h, json!({}));
        h.set_initialize_result(None);
        h.open(name, false);
        h.settle();
        h.click_at(label_center(h, name, "Builder"), Button::Left);
        h.settle();
        h.key("End");
        h.key("Enter");
        h.settle();
        assert!(
            h.text(name).starts_with("<?php\n\nclass"),
            "{}",
            h.text(name)
        );
        h.servers_ready();
        h.settle();
        let requests = h.take_requests("textDocument/definition");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["position"], json!({"line": 5, "character": 21}));
    });
}

// Подсказки в коде.

fn enable_inlays(h: &mut Harness) {
    let module = Language::Rust.module();
    h.configure(|settings| {
        settings.languages[module] = true;
        settings.inlays = true;
    });
}

fn inlay_labels(h: &Harness, name: &str) -> Vec<(usize, usize, String)> {
    let inlays = h
        .see::<InlayHints>(&h.path(name))
        .map(|it| it.list.to_vec());
    let describe =
        |inlay: pepe_core::Inlay| (inlay.at.line, inlay.at.column, inlay.label.to_string());

    inlays
        .unwrap_or_default()
        .into_iter()
        .map(describe)
        .collect()
}

/// Места в ответе переводятся в символы (смайлик занимает две единицы UTF-16), а надпись из частей
/// склеивается. До нового ответа подсказки сдвигаются вслед за правкой, а подсказка у удалённого
/// символа исчезает.
#[test]
fn inlays_take_characters_and_label_parts_and_go_with_their_sign() {
    in_both_orders(&[("a.rs", "<?php\nf($a, '😀', $b);\n")], |h| {
        enable_inlays(h);
        let hint = |character: usize, label: Value| json!({"position": {"line": 1, "character": character}, "label": label, "kind": 2});
        let label_parts = json!([{"value": "z", "tooltip": "имя"}, {"value": ":"}]);
        let answer = json!([
            hint(2, json!("x:")),
            hint(6, json!("y:")),
            hint(12, label_parts)
        ]);
        h.answers("textDocument/inlayHint", Ok(answer));
        h.open("a.rs", false);
        h.settle();
        let labels = |h: &Harness| {
            let inlays = inlay_labels(h, "a.rs").into_iter();
            inlays
                .map(|(_, column, label)| (column, label))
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
        assert_eq!(h.caret_position("a.rs"), position(1, 8));
        h.key("Delete");
        assert_eq!(columns(h), [4, 12]);
    });
}

/// Ответ о части строк заменяет подсказки только в этих строках, и список остаётся упорядоченным.
/// Видимые строки, о которых при той же ревизии уже спрашивали, не спрашиваются снова.
#[test]
fn arrived_inlays_replace_only_their_lines_and_stay_sorted() {
    let long_text = "x\n".repeat(45);
    in_both_orders(&[("a.rs", &long_text)], |h| {
        enable_inlays(h);
        // По спрошенным строкам `start..end` правило даёт строки, у которых будут подсказки.
        type Rule = fn(usize, usize) -> Vec<usize>;
        let rule: Arc<Mutex<Rule>> =
            Arc::new(Mutex::new(|start, end| vec![end - 1, start, end + 5]));
        let server_rule = rule.clone();
        h.answers_with("textDocument/inlayHint", move |params| {
            let line = |key: &str| params["range"][key]["line"].as_u64().unwrap() as usize;
            let lines = (server_rule.lock().unwrap())(line("start"), line("end"));
            let hint = |line: usize| {
                json!({"position": {"line": line, "character": 0}, "label": line.to_string()})
            };

            Value::Array(lines.into_iter().map(hint).collect())
        });
        let asked_lines = |request: &Value| {
            let line = |key: &str| request["range"][key]["line"].as_u64().unwrap() as usize;
            (line("start"), line("end"))
        };
        let inlay_lines = |h: &Harness| {
            let inlays = inlay_labels(h, "a.rs").into_iter();
            inlays.map(|(line, ..)| line).collect::<Vec<_>>()
        };
        h.open("a.rs", false);
        h.settle();
        let requests = h.take_requests("textDocument/inlayHint");
        assert_eq!(requests.len(), 1);
        let (start, end) = asked_lines(&requests[0]);
        assert_eq!(start, 0);
        assert_eq!(
            inlay_lines(h),
            [0, end - 1],
            "чужая строка забыта, порядок - по месту"
        );
        *rule.lock().unwrap() = |start, _| vec![start];
        let point = h.at(&h.text_area("a.rs"), 2, 0);
        h.wheel(point, 1.0);
        h.wait(1000);
        h.settle();
        assert!(
            h.take_requests("textDocument/inlayHint").is_empty(),
            "строки уже спрошены"
        );
        h.key("Ctrl+End");
        h.wait(1000);
        h.settle();
        let requests = h.take_requests("textDocument/inlayHint");
        assert_eq!(requests.len(), 1);
        let (second_start, _) = asked_lines(&requests[0]);
        assert!(
            second_start > 0 && second_start < end - 1,
            "{second_start} {end}"
        );
        assert_eq!(
            inlay_lines(h),
            [0, second_start],
            "строка обоих ответов сменилась"
        );
    });
}

// Иерархия типов.

/// Тип, о котором знает поддельный сервер. Имя типа стоит с символа 6 его строки, имя метода - с
/// символа 4.
#[derive(Clone, Copy)]
struct Type {
    file: &'static str,
    name: &'static str,
    line: usize,
    is_interface: bool,
    methods: &'static [(&'static str, usize)],
    supertypes: &'static [&'static str],
    subtypes: &'static [&'static str],
}

/// `C extends B implements I`, `B extends A`; наследники `C` - `F` и `D`, у которого есть свой
/// наследник `E`.
const TYPES: &[Type] = &[
    Type {
        file: "C.php",
        name: "C",
        line: 1,
        is_interface: false,
        methods: &[("run", 3), ("stop", 4), ("own", 5)],
        supertypes: &["B", "I"],
        subtypes: &["D", "F"],
    },
    Type {
        file: "B.php",
        name: "B",
        line: 1,
        is_interface: false,
        methods: &[("stop", 5)],
        supertypes: &["A"],
        subtypes: &[],
    },
    Type {
        file: "A.php",
        name: "A",
        line: 1,
        is_interface: false,
        methods: &[("run", 6)],
        supertypes: &[],
        subtypes: &[],
    },
    Type {
        file: "I.php",
        name: "I",
        line: 1,
        is_interface: true,
        methods: &[("stop", 2), ("run", 3)],
        supertypes: &[],
        subtypes: &[],
    },
    Type {
        file: "D.php",
        name: "D",
        line: 1,
        is_interface: false,
        methods: &[("own", 3), ("run", 4)],
        supertypes: &["C"],
        subtypes: &["E"],
    },
    Type {
        file: "E.php",
        name: "E",
        line: 1,
        is_interface: false,
        methods: &[("run", 2)],
        supertypes: &["D"],
        subtypes: &[],
    },
    Type {
        file: "F.php",
        name: "F",
        line: 1,
        is_interface: false,
        methods: &[("other", 2)],
        supertypes: &["C"],
        subtypes: &[],
    },
];

/// Текст файла `file`, в котором типы и методы объявлены на своих строках.
fn type_source(types: &[Type], file: &str) -> String {
    let file_types: Vec<&Type> = types.iter().filter(|it| it.file == file).collect();
    let last_line = file_types
        .iter()
        .flat_map(|it| it.methods.iter().map(|(_, line)| *line).chain([it.line]))
        .max();
    let mut lines = vec![String::new(); last_line.unwrap_or(1) + 2];
    lines[0] = "<?php".into();
    for file_type in file_types {
        let keyword = if file_type.is_interface {
            "interface"
        } else {
            "class"
        };
        lines[file_type.line] = format!("{keyword} {}", file_type.name);
        for (method, line) in file_type.methods {
            lines[*line] = format!("    function {method}() {{}}");
        }
    }

    lines.join("\n") + "\n"
}

/// Записывает в проект файлы с типами `types`.
fn write_sources(h: &Harness, types: &[Type]) {
    for file_type in types {
        let path = h.path(file_type.file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, type_source(types, file_type.file)).unwrap();
    }
}

fn protocol_range(line: usize, column: usize, last_line: usize) -> Value {
    json!({"start": {"line": line, "character": column},
        "end": {"line": last_line, "character": column + 1}})
}

fn symbol_kind(file_type: &Type) -> u32 {
    match file_type.is_interface {
        true => 11,
        false => 5,
    }
}

/// Ответ протокола о типе `name` в иерархии.
fn hierarchy_item(root: &Path, types: &[Type], name: &str) -> Value {
    let found_type = types.iter().find(|it| it.name == name).unwrap();
    let uri = lsp::uri(&root.join(found_type.file));
    let line = found_type.line;

    json!({"name": found_type.name, "kind": symbol_kind(found_type), "uri": uri.as_str(),
        "range": protocol_range(line, 0, line + 29), "selectionRange": protocol_range(line, 6, line)})
}

/// Ответ протокола о структуре файла `file`: его типы с методами.
fn document_symbols(root: &Path, types: &[Type], file: &Path) -> Value {
    let file_types = types.iter().filter(|it| root.join(it.file) == file);
    let symbols = file_types.map(|it| {
        let methods: Vec<Value> = (it.methods.iter())
            .map(|&(name, line)| {
                json!({"name": format!("{name}()"), "kind": 6,
                    "range": protocol_range(line, 4, line), "selectionRange": protocol_range(line, 4, line)})
            })
            .collect();
        let line = it.line;

        json!({"name": it.name, "kind": symbol_kind(it), "range": protocol_range(line, 0, line + 29),
            "selectionRange": protocol_range(line, 6, line), "children": methods})
    });

    Value::Array(symbols.collect())
}

/// Запускает поддельный сервер PHP, который отвечает о структуре файлов и иерархии по списку типов,
/// и открывает `C.php`. Возвращённый список можно менять по ходу сценария; `has_hierarchy` -
/// сообщает ли сервер, что умеет иерархию.
fn start_typed_server(
    h: &mut Harness,
    types: &'static [Type],
    has_hierarchy: bool,
) -> Arc<Mutex<&'static [Type]>> {
    start_php_server(h, json!({"typeHierarchyProvider": has_hierarchy}));
    write_sources(h, types);
    let shared_types = Arc::new(Mutex::new(types));
    let root = h.path("");
    let requested_path = |params: &Value| {
        let uri = params["textDocument"]["uri"].as_str().unwrap();
        lsp::path(uri).unwrap()
    };
    let (server_types, server_root) = (shared_types.clone(), root.clone());
    h.answers_with("textDocument/documentSymbol", move |params| {
        document_symbols(
            &server_root,
            &server_types.lock().unwrap(),
            &requested_path(params),
        )
    });
    let (server_types, server_root) = (shared_types.clone(), root.clone());
    h.answers_with("textDocument/prepareTypeHierarchy", move |params| {
        let types = *server_types.lock().unwrap();
        let (path, line) = (
            requested_path(params),
            params["position"]["line"].as_u64().unwrap(),
        );
        let found_type = types
            .iter()
            .find(|it| server_root.join(it.file) == path && it.line as u64 == line);

        found_type.map_or(Value::Null, |found_type| {
            json!([hierarchy_item(&server_root, types, found_type.name)])
        })
    });
    for (method, is_supertypes) in [
        ("typeHierarchy/supertypes", true),
        ("typeHierarchy/subtypes", false),
    ] {
        let (server_types, server_root) = (shared_types.clone(), root.clone());
        h.answers_with(method, move |params| {
            let types = *server_types.lock().unwrap();
            let name = params["item"]["name"].as_str().unwrap();
            let Some(found_type) = types.iter().find(|it| it.name == name) else {
                return Value::Null;
            };
            let names = if is_supertypes {
                found_type.supertypes
            } else {
                found_type.subtypes
            };

            Value::Array(
                names
                    .iter()
                    .map(|name| hierarchy_item(&server_root, types, name))
                    .collect(),
            )
        });
    }
    h.open("C.php", false);
    h.settle();

    shared_types
}

/// Значки у методов текста `name`: строка, ведёт ли к родителю, унаследован ли метод, подсказка.
fn method_icons(h: &Harness, name: &str) -> Vec<(usize, bool, bool, String)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Nav, h.path(name)));
    let icons = decorations.map(|it| {
        let icons = it.method_icons.iter();
        icons
            .map(|icon| {
                (
                    icon.line,
                    icon.to_parent,
                    icon.is_inherited,
                    icon.tooltip.to_string(),
                )
            })
            .collect()
    });

    icons.unwrap_or_default()
}

/// Места, к которым ведёт значок у строки `line` файла `C.php`, - из открывшегося списка или по
/// месту перехода.
fn icon_targets(h: &mut Harness, line: usize) -> Vec<String> {
    h.open("C.php", false);
    h.click_at(icon_point(h, "C.php", line), Button::Left);
    h.settle();
    if let Some(menu) = open_menu(h) {
        h.key("Esc");
        return menu_details(&menu);
    }
    let (name, position) = current_location(h);

    vec![format!("{name}:{}:{}", position.line + 1, position.column)]
}

/// Значки строятся по иерархии сервера: направление, унаследованность и подсказка. Значок ведёт к
/// родителю, интерфейсу и всем наследникам в глубину.
#[test]
fn signs_come_from_the_type_hierarchy_of_the_server() {
    in_both_orders(&[], |h| {
        start_typed_server(h, TYPES, true);
        let run_tooltip = "Переопределяет A::run; Реализует I::run; Переопределён в 2 классах";
        let stop_tooltip = "Переопределяет B::stop; Реализует I::stop";
        let own_tooltip = Phrase::OverriddenIn(1).to_string();
        assert_eq!(
            method_icons(h, "C.php"),
            [
                (3, true, true, run_tooltip.to_owned()),
                (4, true, true, stop_tooltip.to_owned()),
                (5, false, true, own_tooltip),
            ]
        );
        assert_eq!(
            icon_targets(h, 3),
            ["A.php:7", "I.php:4", "D.php:5", "E.php:3"]
        );
        assert_eq!(icon_targets(h, 4), ["B.php:6", "I.php:3"]);
        assert_eq!(icon_targets(h, 5), ["D.php:4:4"]);
    });
}

/// Сообщения сервера о работе `token`: запрос метки и начало.
fn work_start(token: &str) -> [Value; 2] {
    [
        json!({"id": 1, "method": "window/workDoneProgress/create", "params": {"token": token}}),
        work_progress(
            token,
            json!({"kind": "begin", "title": token, "percentage": 0}),
        ),
    ]
}

fn work_progress(token: &str, value: Value) -> Value {
    json!({"method": "$/progress", "params": {"token": token, "value": value}})
}

/// Вопросы ради значков у методов хода не просят, а работы, которые сервер всё же завёл ради них,
/// строка состояния не показывает: ни вместе с полным индексом, ни после него. Процент индекса
/// растёт до конца. У вопроса пользователя свой значок.
#[test]
fn background_questions_do_not_disturb_the_progress_of_the_index() {
    const INDEX: &str = "phpantom/full-index/2";
    let activity = |h: &mut Harness| {
        h.receive_all();
        let activity = h.see::<Activity>(&ComponentId::Servers).cloned().flatten();

        activity.map(|activity| (activity.indicator, activity.percent))
    };
    let is_querying = |h: &Harness| {
        let indicators = h.see::<WorkIndicators>(&()).unwrap();
        let mut indicators = indicators.iter();

        indicators.any(|(indicator, _)| *indicator == WorkIndicator::QueryingServer)
    };
    let report = |token: &str, percent: u64| {
        work_progress(token, json!({"kind": "report", "percentage": percent}))
    };
    let end = |token: &str| work_progress(token, json!({"kind": "end"}));
    in_both_orders(&[], |h| {
        start_typed_server(h, TYPES, true);
        for method in [
            "textDocument/prepareTypeHierarchy",
            "typeHierarchy/supertypes",
            "typeHierarchy/subtypes",
        ] {
            let requests = h.take_requests(method);
            assert!(!requests.is_empty(), "{method}");
            for params in requests {
                assert_eq!(params.get("workDoneToken"), None, "{method}");
            }
        }

        h.send_work_messages(&work_start("phpantom/indexing/1"));
        assert_eq!(activity(h), Some((WorkIndicator::ScanningProject, Some(0))));
        // Работа ради фонового вопроса не кончает и первого чтения проекта.
        h.send_work_messages(&work_start("type_hierarchy_subtypes/7"));
        h.send_work_messages(&[end("type_hierarchy_subtypes/7")]);
        assert_eq!(activity(h), Some((WorkIndicator::ScanningProject, Some(0))));
        h.send_work_messages(&[end("phpantom/indexing/1")]);
        assert_eq!(activity(h), None);

        h.send_work_messages(&work_start(INDEX));
        for (number, percent) in [(3, 40), (4, 84), (5, 100)] {
            let background = format!("type_hierarchy_subtypes/{number}");
            h.send_work_messages(&[report(INDEX, percent)]);
            h.send_work_messages(&work_start(&background));
            h.send_work_messages(&[report(&background, percent / 2)]);
            assert_eq!(
                activity(h),
                Some((WorkIndicator::IndexingUsages, Some(percent)))
            );
        }
        h.send_work_messages(&[end(INDEX)]);
        assert_eq!(activity(h), None, "индекс кончился");
        h.send_work_messages(&[
            report("type_hierarchy_subtypes/5", 80),
            end("type_hierarchy_subtypes/5"),
        ]);
        h.send_work_messages(&work_start("type_hierarchy_subtypes/6"));
        assert_eq!(activity(h), None, "значок не возвращается");

        assert!(!is_querying(h));
        jump_to(h, "C.php", (3, 5));
        h.settle();
        h.key("Ctrl+Alt+B");
        h.work();
        assert_eq!(h.take_requests("textDocument/implementation").len(), 1);
        assert!(is_querying(h), "вопрос пользователя у сервера");
        h.settle();
        assert!(!is_querying(h));
    });
}

/// Значок с одной целью сразу переходит к ней, а с несколькими открывает список определений метода.
#[test]
fn press_on_a_sign_goes_to_the_only_method_and_lists_several() {
    in_both_orders(&[], |h| {
        start_typed_server(h, TYPES, true);
        h.click_at(icon_point(h, "C.php", 5), Button::Left);
        h.settle();
        assert_eq!(current_location(h), ("D.php".into(), position(3, 4)));
        h.open("C.php", false);
        h.click_at(icon_point(h, "C.php", 3), Button::Left);
        h.settle();
        let menu = open_menu(h).expect("список мест");
        assert_eq!(menu.items.len(), 4);
        let header = menu.places.expect("шапка мест");
        assert!(header.title.starts_with("Определения"), "{}", header.title);
        assert_eq!(header.name, "run");
    });
}

/// У метода, который только реализует метод интерфейса, значок ведёт к родителю, но не помечен
/// унаследованным.
#[test]
fn interface_only_sign_is_up_but_not_inherited() {
    const ONLY: &[Type] = &[
        Type {
            file: "C.php",
            name: "C",
            line: 1,
            is_interface: false,
            methods: &[("run", 3)],
            supertypes: &["I"],
            subtypes: &[],
        },
        Type {
            file: "I.php",
            name: "I",
            line: 1,
            is_interface: true,
            methods: &[("run", 2)],
            supertypes: &[],
            subtypes: &[],
        },
    ];
    in_both_orders(&[], |h| {
        start_typed_server(h, ONLY, true);
        assert_eq!(
            method_icons(h, "C.php"),
            [(3, true, false, "Реализует I::run".to_owned())]
        );
    });
}

/// Значок не ведёт к наследникам из библиотек и к наследникам ниже в том же файле.
#[test]
fn heirs_in_libraries_and_in_the_same_file_are_left_out() {
    const HEIRS: &[Type] = &[
        Type {
            file: "C.php",
            name: "C",
            line: 1,
            is_interface: false,
            methods: &[("run", 3)],
            supertypes: &[],
            subtypes: &["L", "D", "Z"],
        },
        Type {
            file: "vendor/x/L.php",
            name: "L",
            line: 1,
            is_interface: false,
            methods: &[("run", 2)],
            supertypes: &["C"],
            subtypes: &[],
        },
        Type {
            file: "D.php",
            name: "D",
            line: 1,
            is_interface: false,
            methods: &[("run", 2)],
            supertypes: &["C"],
            subtypes: &[],
        },
        Type {
            file: "C.php",
            name: "Z",
            line: 40,
            is_interface: false,
            methods: &[("run", 42)],
            supertypes: &["C"],
            subtypes: &[],
        },
    ];
    in_both_orders(&[], |h| {
        start_typed_server(h, HEIRS, true);
        assert_eq!(icon_targets(h, 3), ["D.php:3:4"]);
    });
}

/// О классах вдали от экрана сервер не спрашивают, пока до них не прокрутят: в большом файле их
/// тысячи.
#[test]
fn hierarchy_is_asked_only_for_classes_near_the_screen() {
    const FAR: &[Type] = &[
        Type {
            file: "C.php",
            name: "C",
            line: 1,
            is_interface: false,
            methods: &[("run", 3)],
            supertypes: &["I"],
            subtypes: &[],
        },
        Type {
            file: "C.php",
            name: "F",
            line: 1000,
            is_interface: false,
            methods: &[("run", 1002)],
            supertypes: &["I"],
            subtypes: &[],
        },
        Type {
            file: "I.php",
            name: "I",
            line: 1,
            is_interface: true,
            methods: &[("run", 2)],
            supertypes: &[],
            subtypes: &[],
        },
    ];
    in_both_orders(&[], |h| {
        start_typed_server(h, FAR, true);
        let asked_lines = |h: &Harness| -> Vec<u64> {
            let requests = h
                .take_requests("textDocument/prepareTypeHierarchy")
                .into_iter();

            requests
                .map(|params| params["position"]["line"].as_u64().unwrap())
                .collect()
        };
        let icon_lines = |h: &Harness| -> Vec<usize> {
            method_icons(h, "C.php").iter().map(|icon| icon.0).collect()
        };
        assert_eq!((asked_lines(h), icon_lines(h)), (vec![1], vec![3]));
        h.key("Ctrl+End");
        h.settle();
        assert_eq!((asked_lines(h), icon_lines(h)), (vec![1000], vec![1002]));
        h.key("Ctrl+Home");
        h.settle();
        assert_eq!((asked_lines(h), icon_lines(h)), (vec![], vec![3]));
    });
}

/// Сервер, который не умеет иерархию типов, о ней не спрашивается, и значков нет.
#[test]
fn server_without_type_hierarchy_is_not_asked_and_gives_no_signs() {
    in_both_orders(&[], |h| {
        start_typed_server(h, TYPES, false);
        assert!(
            h.take_requests("textDocument/prepareTypeHierarchy")
                .is_empty()
        );
        assert!(h.take_requests("typeHierarchy/supertypes").is_empty());
        assert_eq!(method_icons(h, "C.php"), []);
    });
}

/// Когда файл родителя меняется на диске, иерархия спрашивается заново, а от изменения несвязанного
/// файла - нет.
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
        let types = start_typed_server(h, TYPES, true);
        let take_request_count = |h: &Harness| {
            let methods = [
                "textDocument/prepareTypeHierarchy",
                "typeHierarchy/supertypes",
            ];
            methods
                .iter()
                .map(|method| h.take_requests(method).len())
                .sum::<usize>()
        };
        // Вопросы, заданные при открытии файла, не считаются.
        take_request_count(h);
        h.change_on_disk("Other.php", "<?php\n\n");
        assert_eq!(take_request_count(h), 0, "несвязанный файл");
        *types.lock().unwrap() = CHANGED;
        write_sources(h, CHANGED);
        h.watched(&["B.php"]);
        h.settle();
        assert!(take_request_count(h) > 0, "спрошено заново");
        assert_eq!(icon_targets(h, 3)[0], "B.php:10");
        let tooltip = &method_icons(h, "C.php")[0].3;
        assert!(tooltip.starts_with("Переопределяет B::run;"), "{tooltip}");
    });
}

// Переходы.

const NAV_HINT: AreaKey = AreaKey {
    component: ComponentId::Nav,
    area: AreaId::InfoPopup,
};

fn is_hint_shown(h: &Harness) -> bool {
    h.see::<crate::exec::view::Area>(&NAV_HINT).is_some()
}

/// Ctrl+B на пространстве имён при спрятанной панели открывает её и показывает каталог: его строка
/// выбрана, раскрыты только родители, а фокус остаётся у текста. Первая клавиша в дереве снимает
/// отметку найденного.
#[test]
fn found_namespace_dir_opens_the_panel_and_its_row_is_seen_selected() {
    let files = &[
        ("a.php", "<?php\nnamespace Crm\\Bots\\Model;\n"),
        ("Crm/Bots/Model/x.txt", ""),
    ];
    in_both_orders(files, |h| {
        enable_php(h);
        h.open("a.php", false);
        let panel_share =
            |h: &Harness| *h.see::<crate::layout::view::FilesPanelWidth>(&()).unwrap();
        for _ in 0..2 {
            if panel_share(h) > 0.0 {
                h.key("Alt+1");
                h.settle();
            }
        }
        assert_eq!(panel_share(h), 0.0, "панель спрятана");
        jump_to(h, "a.php", (1, 15));
        h.key("Ctrl+B");
        h.settle();
        assert!(panel_share(h) > 0.0, "панель открыта");
        assert!(!is_hint_shown(h), "не найдено - не сказано");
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

/// Подсказка у курсора не исчезает, пока указатель лишь дрожит возле точки, где был сначала.
#[test]
fn tip_at_the_cursor_stays_while_the_pointer_only_jitters() {
    in_both_orders(&[("a.rs", "fn main() {\n    beta();\n}\n")], |h| {
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 1, 6);
        h.answers("textDocument/definition", Ok(json!([])));
        h.key("Ctrl+B");
        h.settle();
        assert!(is_hint_shown(h));
        let first_point = h.at(&h.text_area("a.rs"), 0, 3);
        h.exec.move_pointer(first_point);
        h.settle();
        assert!(is_hint_shown(h), "первая точка указателя");
        let slack = pepe_lib::nav::HINT_POINTER_SLACK;
        h.exec.move_pointer(Point {
            x: first_point.x + slack / 2.0,
            ..first_point
        });
        h.settle();
        assert!(is_hint_shown(h), "дрожание");
        h.exec.move_pointer(Point {
            x: first_point.x + 2.0 * slack,
            ..first_point
        });
        h.settle();
        assert!(!is_hint_shown(h), "указатель ушёл");
    });
}

// Значки интерфейсов.

/// Значки интерфейса и его методов и места сворачивания сдвигаются вслед за текстом ниже
/// вставленной строки, даже если пришёл ответ о прежнем тексте.
#[test]
fn interface_signs_below_an_inserted_line_follow_their_text() {
    let source = "<?php\ninterface A\n{\n    function a();\n}\n";
    in_both_orders(&[("marks.php", source)], |h| {
        enable_php(h);
        let marks = |h: &Harness| {
            let decorations = h
                .see::<Decorations>(&(ComponentId::Highlighting, h.path("marks.php")))
                .unwrap();
            let interfaces: Vec<(usize, usize)> = (decorations.interface_names.iter())
                .map(|it| (it.line, it.column))
                .collect();

            (decorations.foldable.to_vec(), interfaces)
        };
        h.open("marks.php", false);
        h.settle();
        let (folds, interfaces) = marks(h);
        assert_eq!(interfaces, [(1, 10), (3, 13)]);
        assert!(!folds.is_empty(), "свёртка интерфейса");
        let shifted_marks = |line_count: usize| {
            let folds = folds
                .iter()
                .map(|&(head, last)| (head + line_count, last + line_count));
            let interfaces = [(1 + line_count, 10), (3 + line_count, 13)];

            (folds.collect::<Vec<_>>(), interfaces.to_vec())
        };
        h.key("Enter");
        assert_eq!(marks(h), shifted_marks(1));
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(marks(h), shifted_marks(0));
        // Разбор идёт, когда вставляется строка: его ответ применяется со сдвигом.
        h.type_in("x");
        let parse_works = take_parse_works(h);
        assert!(!parse_works.is_empty(), "разбор взят");
        h.key("Enter");
        let finished_works: Vec<_> = parse_works
            .into_iter()
            .map(|work| work.run(&*h.system))
            .collect();
        h.finish(finished_works);
        h.receive_all();
        assert_eq!(marks(h), shifted_marks(1), "ответ о прежнем тексте");
        h.settle();
        assert_eq!(marks(h), shifted_marks(1));
    });
}

/// Выполняет все работы, кроме разборов, и возвращает разборы невыполненными.
fn take_parse_works(h: &mut Harness) -> Vec<crate::exec::work::RunnableWork> {
    let mut parse_works = Vec::new();
    for _ in 0..MAX_WORK_ROUNDS {
        let works = h.exec.take_works().into_iter();
        let (parses, other_works): (Vec<_>, Vec<_>) =
            works.partition(|it| it.queue() == WorkQueue::Highlight);
        parse_works.extend(parses);
        if other_works.is_empty() && !h.exec.receive_background() {
            return parse_works;
        }
        let finished_works = other_works
            .into_iter()
            .map(|work| work.run(&*h.system))
            .collect();
        h.finish(finished_works);
    }
    panic!("работа не стихает за {MAX_WORK_ROUNDS} кругов");
}

// Подписи языков в настройках.

/// Подпись справа от имени языка `name` на экране настроек.
fn language_row(h: &Harness, name: &str) -> String {
    let rows = h.rows(&SCREEN);
    let name_row = rows.iter().find(|(_, text)| text == name);
    let (rect, _) = name_row.unwrap_or_else(|| panic!("{name}: {rows:?}"));
    let labels = rows.iter().filter(|(it, text)| {
        (it.y - rect.y).abs() < rect.height / 2.0 && it.x > rect.x && text != name
    });
    let words: Vec<&str> = labels.map(|(_, text)| text.as_str()).collect();

    words.join(" ")
}

/// Открывает раздел языков экрана настроек в высоком окне.
fn open_language_settings(h: &mut Harness) {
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

/// Подпись языка говорит, что он выключен, что сервер запустится с первым файлом, готовится или уже
/// запущен. Строк у языков без сервера нет.
#[test]
fn language_row_tells_what_its_server_is_doing() {
    let files = &[("a.py", "x = 1\n")];
    in_both_orders(files, |h| {
        let change_settings = |settings: &mut Settings| {
            settings.languages[Language::Php.module()] = false;
            settings.languages[Language::Go.module()] = false;
            settings.languages[Language::Python.module()] = true;
            settings.servers[Language::Python.module()].command = "pylsp".into();
        };
        h.configure(change_settings);
        open_language_settings(h);
        assert_eq!(language_row(h, "php"), t(UiText::LanguageOff));
        assert_eq!(language_row(h, "python"), t(UiText::ServerWithFirstFile));
        // Ниже идёт форматирование: оно есть у всех языков.
        let rows: Vec<_> = (h.rows(&SCREEN).into_iter())
            .take_while(|(_, text)| text != t(UiText::Formatting))
            .collect();
        for name in ["go", "markdown", "html"] {
            assert!(
                rows.iter().all(|(_, text)| text != name),
                "{name}: {rows:?}"
            );
        }
        h.key("Esc");
        // Команду сервера ещё ищут: работа поиска взята, но не выполнена.
        h.ask_open("a.py", false);
        let mut program_works = Vec::new();
        loop {
            let works = h.exec.take_works().into_iter();
            let (searches, other_works): (Vec<_>, Vec<_>) =
                works.partition(|it| it.queue() == WorkQueue::Programs);
            program_works.extend(searches);
            if other_works.is_empty() && !h.exec.receive_background() {
                break;
            }
            let finished_works = other_works
                .into_iter()
                .map(|work| work.run(&*h.system))
                .collect();
            h.finish(finished_works);
        }
        assert!(!program_works.is_empty(), "поиск команды");
        open_language_settings(h);
        assert_eq!(language_row(h, "python"), t(UiText::PreparingServer));
        h.key("Esc");
        let finished_works = program_works
            .into_iter()
            .map(|work| work.run(&*h.system))
            .collect();
        h.finish(finished_works);
        h.settle();
        open_language_settings(h);
        assert_eq!(language_row(h, "python"), t(UiText::ServerRunning));
        h.key("Esc");
    });
}

// Git.

/// У запроса на слияние отметки изменённых строк и авторы строк сдвигаются вслед за текстом ниже
/// вставленной строки.
#[test]
fn changed_lines_and_authors_below_an_inserted_line_follow_their_text() {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[("a.txt", "1\n2\n3\n4\n5\n"), ("b.txt", "б\n")];
        let changed = &[("a.txt", "1\n2\n3\nчетыре\n5\n")];
        let mut h = super::vcs::review_window(files, changed, is_order_reversed);
        h.open("a.txt", false);
        h.key("Ctrl+Alt+A");
        h.settle();
        let authors_area = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.txt")),
        };
        // Ряды, у которых в колонке авторов есть подпись. Над изменённой строкой стоит её прежний
        // вид: он занимает ряд, и автор у него свой.
        let signed_rows = |h: &Harness| {
            let top = place_of(&h.exec, &authors_area).unwrap().y;
            let line_height = h.exec.views().style().line() as f64;
            let rows = h.rows(&authors_area);
            let rows = rows
                .iter()
                .map(|(rect, _)| ((rect.y - top) / line_height) as usize);

            rows.collect::<std::collections::BTreeSet<usize>>()
        };
        assert_eq!(h.changed_lines("a.txt"), [3]);
        assert_eq!(signed_rows(&h), (0..=5).collect());
        // Набором файл запроса не правится, поэтому строку вставляет команда другого компонента.
        let (path, start) = (
            h.path("a.txt"),
            pepe_core::TextPosition { line: 0, column: 0 },
        );
        let revision = h.see::<Text>(&path).unwrap().revision();
        h.exec.send(TextsMsg::EditTogether {
            path,
            revision,
            command: pepe_core::Command::Replace(vec![(start, start, "\n".into())]),
            group: 0,
        });
        h.work();
        assert_eq!(
            h.changed_lines("a.txt"),
            [0, 4],
            "отметка уехала, новая строка отмечена"
        );
        assert_eq!(
            signed_rows(&h),
            (1..=6).collect(),
            "у новой строки автора нет"
        );
        h.check();
    }
}

const BRANCH_LINE: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
};

/// `Vcs` запаниковал, получив список веток для открытого окошка: окошко закрывается, и его можно
/// открыть снова.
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
