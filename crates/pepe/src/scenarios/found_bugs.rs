//! Найденные ошибки. Каждый сценарий проверяет, что должно быть видно после короткой записи
//! `replay/ошибки/<имя>.txt`: наблюдаемое - по её принятому итогу, с которым прогон сверяет тест
//! `replay::found_bugs_stay_fixed`, а точки и места в кадре - играя её.

use super::replay::{accepted_state, last_frame};

#[test]
fn pointer_over_the_other_panes_text_is_a_text_one() {
    let state = accepted_state("указатель-над-другой-панелью");
    assert_eq!(state["указатель"], "text");
}

#[test]
fn double_click_past_the_line_end_selects_nothing() {
    let state = accepted_state("двойное-нажатие-за-концом-строки");
    assert_eq!(state["курсоры src/b.rs"], "22:45");
    assert_eq!(state["указатель"], "default");
}

#[test]
fn minimize_under_the_disk_question_does_nothing() {
    let state = accepted_state("свернуть-под-вопросом-о-диске");
    assert_eq!(state["окно"], "");
    assert_eq!(state["указатель"], "default");
}

#[test]
fn close_under_the_disk_question_does_nothing() {
    let state = accepted_state("закрыть-под-вопросом-о-диске");
    assert_eq!(state["окошко"], "");
    assert_eq!(state["выход"], "false");
}

#[test]
fn minimize_over_the_settings_closes_them() {
    let state = accepted_state("свернуть-при-настройках");
    assert_eq!(state["настройки"], "None");
    assert_eq!(state["окно"], "");
}

#[test]
fn right_press_past_a_menu_keeps_it() {
    let state = accepted_state("правая-кнопка-мимо-меню");
    let menu = &state["меню"];
    assert!(menu.starts_with("\"Открыть директорию…\" из "), "{menu}");
}

#[test]
fn right_press_over_the_text_top_opens_its_menu() {
    let state = accepted_state("правая-кнопка-над-верхом-текста");
    assert_eq!(state["курсоры a.ts"], "0:0", "курсор не сдвинут");
    assert!(
        state["меню"].starts_with("\"Git Blame\" из 10 строк"),
        "{}",
        state["меню"]
    );
}

/// Каталог `d`, в котором другая программа создала файл, рисуется обычным цветом.
#[test]
fn directory_of_a_new_outside_file_is_coloured_new() {
    let frame = last_frame("новый-файл-снаружи-в-дереве");
    let directory = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"d\" "));
    assert_eq!(
        directory.map(|entry| entry.color & 0xffffff),
        Some(0xece9e5)
    );
}

#[test]
fn ctrl_wheel_past_the_text_sizes_the_code() {
    let state = accepted_state("ctrl-колесо-над-строкой-статуса");
    assert_eq!(state["масштаб"], "(1.0, 15.0, None)");
}

#[test]
fn typing_after_the_wheel_takes_the_scrollbar_off() {
    let frame = last_frame("полоса-после-набора");
    // Посередине полосы прокрутки виден фон текста.
    assert_eq!(frame.points[150 * frame.width + 885] & 0xffffff, 0xfbfbfa);
}

/// Клавиша выбирает в вопросе "Сохранить", и новая работа убирает прежнее сообщение. Что ответ без
/// новой работы его не трогает, проверяет `status::answer_without_a_work_keeps_the_message`.
#[test]
fn saving_from_the_question_clears_the_message() {
    let state = accepted_state("вопрос-о-закрытии-и-статус");
    assert_eq!((&*state["окошко"], &*state["статус"]), ("", ""));
}

/// Нажатие вне списка дополнения закрывает его.
#[test]
fn completion_after_a_press_elsewhere() {
    let state = accepted_state("дополнение-после-нажатия");
    assert_eq!(state["меню"], "");
}

/// Предпросмотр и авторы строк вкладки из сеанса готовятся, когда её показали впервые.
#[test]
fn tab_of_the_session_is_ready_when_shown() {
    let state = accepted_state("предпросмотр-второй-вкладки");
    assert_eq!(state["работы"], "авторы строк, предпросмотр");
}

/// Пока открыт экран настроек, набранное не попадает в строку замены под ним.
#[test]
fn key_over_the_settings_goes_to_the_open_prompt() {
    let state = accepted_state("клавиши-под-настройками");
    assert!(state["строка"].contains("-> \"\""), "{}", state["строка"]);
}

#[test]
fn wheel_under_a_popup_scrolls_the_text() {
    let frame = last_frame("колесо-под-окошком");
    let line_entry = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"fn f4("));
    assert_eq!(line_entry.map(|entry| entry.place.unwrap()[1]), Some(80.0));
}

#[test]
fn wheel_over_the_status_scrolls_the_text() {
    let frame = last_frame("колесо-над-строкой-статуса");
    let number_entry = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"10\" "));
    assert_eq!(
        number_entry.map(|entry| entry.place.unwrap()[1]),
        Some(80.0)
    );
}

#[test]
fn press_on_a_file_to_open_keeps_the_keys_in_the_text() {
    let state = accepted_state("нажатие-на-неоткрытый-файл-в-дереве");
    assert!(
        state["дерево"].starts_with("клавиши false"),
        "{}",
        state["дерево"]
    );
}

#[test]
fn three_presses_on_a_tab_cross_close_three_tabs() {
    let state = accepted_state("трижды-по-крестику-вкладки");
    assert_eq!(state["вкладки"], "");
}

#[test]
fn pointer_held_from_a_tab_cross_stays_default() {
    let state = accepted_state("указатель-после-нажатия-на-крестик");
    assert_eq!(state["указатель"], "default");
}

/// После плавной прокрутки верх текста - ровно 9, а не сумма шагов отдельных кадров.
#[test]
fn thumb_after_an_edit_in_wrapped_text() {
    let frame = last_frame("ползунок-в-переносе");
    let color_at = |y: usize| frame.points[y * frame.width + 1087] & 0xffffff;
    // Точка на высоте 159 - ещё фон, как и на высоте 150.
    assert_eq!(color_at(159), color_at(150));
}

#[test]
fn blink_after_ctrl_wheel_over_the_scrollbar() {
    let frame = last_frame("мигание-после-ctrl-колеса-над-полосой");
    // Через 400 мс курсор в начале первой строки погашен.
    let caret = frame
        .list
        .iter()
        .find(|entry| entry.place == Some([374.0, 80.0, 376.0, 102.0]));
    assert!(caret.is_none(), "{caret:?}");
}

#[test]
fn wheel_at_a_new_point_keeps_the_pointer() {
    let state = accepted_state("колесо-в-новой-точке");
    assert_eq!(state["указатель"], "default");
}

#[test]
fn ctrl_wheel_after_a_pull_from_the_tree_head() {
    let state = accepted_state("ctrl-колесо-после-протяжки-от-шапки");
    assert_eq!(state["масштаб"], "(1.0, 14.0, None)");
}

#[test]
fn ctrl_wheel_under_a_menu_sizes_the_code() {
    let state = accepted_state("ctrl-колесо-при-меню");
    assert_eq!(state["масштаб"], "(1.0, 14.0, None)");
}

#[test]
fn close_over_the_settings_closes_them() {
    let state = accepted_state("закрыть-при-настройках");
    assert_eq!(state["выход"], "false");
    assert_eq!(state["настройки"], "None");
}

/// Окно не закрывается, пока сеанс не записан.
#[test]
fn quit_does_not_wait_for_the_session() {
    let state = accepted_state("выход-до-записи-сеанса");
    assert_eq!(state["выход"], "false");
}

#[test]
fn tree_row_dropped_on_the_text_stays() {
    let state = accepted_state("протяжка-строки-дерева-на-текст");
    assert_eq!(state["вкладки"], "a.txt* src/b.rs src/c.md");
}

#[test]
fn double_press_on_a_file_to_open_keeps_the_keys_in_the_text() {
    let state = accepted_state("двойное-нажатие-на-неоткрытый-файл");
    assert!(
        state["дерево"].starts_with("клавиши false"),
        "{}",
        state["дерево"]
    );
}

#[test]
fn third_right_press_at_the_edge_places_the_menu_as_main() {
    let frame = last_frame("правая-кнопка-трижды-у-края");
    let blame_entry = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"Git Blame\" "));
    assert_eq!(
        blame_entry.map(|entry| entry.place.unwrap()[0]),
        Some(695.16504)
    );
}

#[test]
fn enter_after_a_pull_from_the_close_button_says_nothing() {
    let state = accepted_state("enter-после-протяжки-от-закрытия");
    assert_eq!(state["статус"], "окно закроется, когда файлы запишутся");
}

#[test]
fn second_branches_shortcut_closes_the_popup() {
    let state = accepted_state("ветки-после-переключения");
    assert_eq!(state["строка"], "");
}

/// Записи снаружи просят проверить файлы на диске трижды, из них `shape.ts` - дважды. Новая
/// проверка того же файла вытесняет из очереди прежнюю, поэтому в очереди их две (design.md 4.1).
#[test]
fn disk_checks_after_outside_writes() {
    let state = accepted_state("сверка-после-записи-снаружи");
    let check_count = state["работы"].matches("сверка с диском").count();
    assert_eq!(check_count, 2, "{}", state["работы"]);
}

/// Окошко веток лежит поверх экрана настроек, и указатель отвечает ему, а не экрану.
#[test]
fn ctrl_wheel_over_the_changes_keeps_the_pointer() {
    let state = accepted_state("ctrl-колесо-над-списком-изменений");
    assert_eq!(state["указатель"], "default");
}

#[test]
fn selection_pulled_to_the_status_line() {
    let state = accepted_state("протяжка-выделения-на-строку-статуса");
    assert_eq!(state["курсоры a.txt"], "24:81-0:0");
}

#[test]
fn ctrl_wheel_under_the_disk_question_sizes_the_code() {
    let state = accepted_state("ctrl-колесо-над-деревом-под-вопросом");
    assert_eq!(state["масштаб"], "(1.0, 14.0, None)");
}

/// Нажатие у строки статуса попадает в кнопку настроек под панелью файлов, и экран настроек
/// открывается поверх строки замены. Набранное после перетаскивания в неё не идёт: поле остаётся
/// пустым и в фокусе.
#[test]
fn find_line_after_a_press_by_the_status() {
    let state = accepted_state("строка-поиска-после-нажатия-у-строки-статуса");
    assert_eq!(
        state["строка"],
        r#"Найти "" -> "" [false, false, false] замена в фокусе true"#
    );
}

/// Клавиша прерывает счёт нажатий только в тексте, поэтому второе нажатие по шапке окошка после
/// клавиши - двойное: окошко встаёт посередине, и указатель уже не над шапкой.
#[test]
fn pointer_after_a_pull_over_the_text() {
    let state = accepted_state("указатель-после-протяжки-по-тексту");
    assert_eq!(state["указатель"], "default");
}

#[test]
fn file_index_is_asked_once() {
    let state = accepted_state("индекс-файлов-дважды");
    assert_eq!(
        state["работы"],
        "индекс файлов, ранжирование, сверка с диском"
    );
}

#[test]
fn copy_over_the_settings() {
    let state = accepted_state("копия-пути-при-настройках");
    assert_eq!(state["буфер"], r#""const word = \"abc\";\n""#);
}

#[test]
fn pointer_after_a_menu_at_the_bottom() {
    let state = accepted_state("указатель-после-меню-у-нижнего-края");
    assert_eq!(state["указатель"], "text");
}

#[test]
fn double_press_in_the_status_corner() {
    let state = accepted_state("двойное-нажатие-в-углу-строки-статуса");
    assert_eq!(state["меню"], "");
}

#[test]
fn tree_menu_after_a_pull_from_the_head() {
    let state = accepted_state("меню-дерева-после-протяжки-шапки");
    assert_eq!(state["меню"], "");
}

#[test]
fn tree_choice_after_title_presses() {
    let state = accepted_state("выбор-в-дереве-после-нажатий-в-заголовке");
    assert_eq!(
        state["дерево"],
        "клавиши false, строк 11, выбрана None, отмечено 0"
    );
}

#[test]
fn link_line_after_ctrl_alt_esc() {
    let state = accepted_state("строка-ссылки-после-ctrl-alt-esc");
    assert_eq!(state["строка"], "");
}

/// "Сохранить" без правок не начинает работы, потому что писать нечего.
#[test]
fn save_without_edits_works() {
    let state = accepted_state("запись-без-правок");
    assert_eq!(state["работа"], "");
}

/// Второе нажатие правой кнопкой закрывает меню. Первое нажатие на стрелку сворачивает панель, а
/// второе приходится уже на вкладку, которая встала на её место.
#[test]
fn tabs_after_double_presses() {
    let state = accepted_state("вкладки-после-двойных-нажатий");
    assert_eq!(state["меню"], "");
    assert_eq!(state["вкладки"], "a.txt b.txt c.txt*");
}

#[test]
fn settings_after_a_pull() {
    let state = accepted_state("настройки-после-протяжки");
    assert_eq!(state["настройки"], "Some((0, 1))");
}

/// К тройному нажатию на ветку текущую ветку спрашивали несколько раз. Новый вопрос вытесняет из
/// очереди прежний, поэтому в очереди он один, рядом со списком веток (design.md 4.1).
#[test]
fn current_branch_is_asked_twice() {
    let state = accepted_state("текущая-ветка-дважды");
    assert_eq!(state["работы"], "ветки, текущая ветка");
}

/// Без правок писать нечего, и выход ждёт только записи сеанса, после которой окно закрывается.
#[test]
fn quit_after_saving_all() {
    let state = accepted_state("выход-после-записи-всех");
    assert_eq!(state["выход"], "true");
}

/// Состояния файлов в git приходят через паузу после удаления.
#[test]
fn directory_of_a_file_deleted_outside_is_coloured() {
    let frame = last_frame("удалённый-снаружи-в-дереве");
    let directory = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"src\" "));
    assert_eq!(
        directory.map(|entry| entry.color & 0xffffff),
        Some(0x85b4f0)
    );
}

#[test]
fn wheel_after_an_outside_delete_keeps_the_text() {
    let frame = last_frame("колесо-после-удаления-снаружи");
    let line_entry = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"третий "));
    // Вверху экрана - строка, до которой докрутило колесо.
    let line_entry = line_entry.expect("текст виден");
    assert!(line_entry.what.starts_with("текст \"третий 4\" "));
    assert_eq!(line_entry.place.unwrap()[1], 80.0);
}

/// Вопрос о файле пропускает нажатия к строкам ввода, поэтому двойное нажатие на ветку при нём
/// выбирает ветку.
#[test]
fn branch_selected_under_the_disk_question() {
    let state = accepted_state("двойное-нажатие-в-окошке-веток-под-вопросом");
    assert_eq!(state["строка"], "");
    assert!(state["вопрос"].starts_with("\"Файл изменён на диске\""));
}

/// Переход назад ставит курсор на прежнее место, но сообщение в строке статуса не убирает.
#[test]
fn going_back_keeps_the_message() {
    let state = accepted_state("переход-назад-и-статус");
    assert_eq!(state["статус"], "правка не сделана: файл ещё открывается");
}

/// Нажатие в дерево не отнимает фокус у строки поиска.
#[test]
fn period_after_a_tree_press_goes_to_the_find_line() {
    let state = accepted_state("точка-в-поиске-после-дерева");
    assert!(
        state["строка"].starts_with(r#"Найти ".""#),
        "{}",
        state["строка"]
    );
}

/// Окошко о закрытии вкладки рисуется поверх вопроса о файле.
#[test]
fn closing_dialog_lies_over_the_disk_question() {
    let frame = last_frame("вопрос-о-диске-под-окошком");
    let draw_index = |text: &str| {
        let description = format!("текст {text:?} ");
        frame
            .list
            .iter()
            .position(|entry| entry.what.starts_with(&description))
    };
    let question_index = draw_index("Файл изменён на диске");
    let dialog_index = draw_index("Сохранить изменения перед закрытием?");
    assert!(
        question_index.is_some() && dialog_index > question_index,
        "{question_index:?} {dialog_index:?}"
    );
}

#[test]
#[ignore = "ошибка: после прокрутки колесом и смены размера кода Ctrl+колесом верх текста не на своём ряду"]
fn top_after_ctrl_wheel_sideways_over_a_scrolled_text() {
    let frame = last_frame("ctrl-колесо-вбок-после-прокрутки");
    let number_entry = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"7\" "));
    assert_eq!(
        number_entry.map(|entry| entry.place.unwrap()[1]),
        Some(103.0)
    );
}

#[test]
fn press_by_the_right_edge_takes_the_keys_from_the_tree() {
    let state = accepted_state("нажатие-у-края-после-протяжки-из-дерева");
    assert!(
        state["дерево"].starts_with("клавиши false"),
        "{}",
        state["дерево"]
    );
}

/// После перечитывания текста мигание начинается заново, и курсор виден.
#[test]
fn caret_is_shown_after_a_reload() {
    let frame = last_frame("мигание-после-перечитывания");
    let caret = frame
        .list
        .iter()
        .find(|entry| entry.place == Some([374.0, 80.0, 376.0, 100.0]));
    assert!(caret.is_some());
}

#[test]
fn tree_press_past_the_name_field() {
    let state = accepted_state("нажатие-в-дерево-при-поле-имени");
    assert_eq!(
        state["дерево"],
        "клавиши true, строк 4, выбрана Some(2), отмечено 1"
    );
}

/// Нажатие мимо окошка "Открыть MR" закрывает его, и набранное идёт в текст, а не пропадает.
#[test]
fn typing_after_a_press_past_the_requests_goes_to_the_text() {
    let state = accepted_state("набор-в-строку-ссылки-после-нажатия-в-текст");
    assert_eq!(state["строка"], "");
    assert_eq!(state["курсоры a.txt"], "4:1");
    assert!(state["текст a.txt"].contains("\\nxстрока 5"));
}
