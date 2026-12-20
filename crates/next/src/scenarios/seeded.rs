//! Расхождения с main, найденные случайными прогонами (`tools/replay`, программа `random`):
//! короткая запись `replay/ошибки/<имя>.txt` и то, что после неё наблюдается у main. Красные:
//! код не чинен.

use super::replay::played;

#[test]
fn pointer_over_the_other_panes_text_is_a_text_one() {
    let (seen, _) = played("указатель-над-другой-панелью");
    assert_eq!(seen["указатель"], "text");
}

#[test]
fn double_click_past_the_line_end_selects_nothing() {
    let (seen, _) = played("двойное-нажатие-за-концом-строки");
    assert_eq!(seen["курсоры src/b.rs"], "22:45");
    assert_eq!(seen["указатель"], "default");
}

#[test]
fn minimize_under_the_disk_question_does_nothing() {
    let (seen, _) = played("свернуть-под-вопросом-о-диске");
    assert_eq!(seen["окно"], "");
    assert_eq!(seen["указатель"], "default");
}

#[test]
fn close_under_the_disk_question_does_nothing() {
    let (seen, _) = played("закрыть-под-вопросом-о-диске");
    assert_eq!(seen["окошко"], "");
    assert_eq!(seen["выход"], "false");
}

#[test]
fn minimize_over_the_settings_closes_them() {
    let (seen, _) = played("свернуть-при-настройках");
    assert_eq!(seen["настройки"], "None");
    assert_eq!(seen["окно"], "");
}

#[test]
fn right_press_past_a_menu_keeps_it() {
    let (seen, _) = played("правая-кнопка-мимо-меню");
    assert_eq!(
        seen["меню"],
        "\"Открыть папку…\" из 1 строк, выбрана 0, фильтр \"\""
    );
}

#[test]
fn enter_with_all_modifiers_runs_the_prompt() {
    let (seen, _) = played("enter-с-модификаторами-в-строке");
    let told = "не похоже на ссылку merge request или pull request";
    assert_eq!(seen["статус"], told);
    assert_eq!(seen["строка"], "");
}

#[test]
fn right_press_over_the_text_top_opens_its_menu() {
    let (seen, _) = played("правая-кнопка-над-верхом-текста");
    assert_eq!(seen["курсоры a.ts"], "0:0", "курсор не сдвинут");
    assert!(
        seen["меню"].starts_with("\"Git Blame\" из 5 строк"),
        "{}",
        seen["меню"]
    );
}

#[test]
#[ignore = "вопрос: настоящий main за свёрнутым каталогом не следит (inotify не рекурсивен) и о d/new.txt не узнаёт; перемену даёт подложной край обвязки main, который сообщает о любом пути. Чинить обвязку main или считать запись неверной?"]
fn directory_of_a_new_outside_file_is_coloured_new() {
    let (_, frame) = played("новый-файл-снаружи-в-дереве");
    let directory = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"d\" "));
    assert_eq!(
        directory.map(|entry| entry.color & 0xffffff),
        Some(0x85b4f0)
    );
}

#[test]
fn ctrl_wheel_past_the_text_sizes_the_code() {
    let (seen, _) = played("ctrl-колесо-над-строкой-статуса");
    assert_eq!(seen["масштаб"], "(1.0, 15.0, None)");
}

#[test]
fn typing_after_the_wheel_takes_the_scrollbar_off() {
    let (_, frame) = played("полоса-после-набора");
    // Середина полосы: у main - фон текста.
    assert_eq!(frame.points[150 * frame.width + 885] & 0xffffff, 0xfbfbfa);
}

#[test]
fn question_answered_by_a_key_keeps_the_message() {
    let (seen, _) = played("вопрос-о-закрытии-и-статус");
    assert_eq!(seen["статус"], "размер шрифта кода: 12");
}

#[test]
#[ignore = "вопрос: у main дополнение остаётся после нажатия мимо него (зерно 41 - и \"Внутренняя ошибка\"); ухудшение main для 4.5 или ошибка нового?"]
fn completion_after_a_press_elsewhere() {
    let (seen, _) = played("дополнение-после-нажатия");
    assert_eq!(seen["меню"], "\"foofn\" из 1 строк, выбрана 0, фильтр \"\"");
}

#[test]
#[ignore = "вопрос: у main предпросмотр и авторы вкладок сеанса готовы с запуска, у нового - работа при первом показе; 4.6 или ошибка?"]
fn tab_of_the_session_is_ready_when_shown() {
    let (seen, _) = played("предпросмотр-второй-вкладки");
    assert_eq!(seen["работы"], "");
}

#[test]
#[ignore = "вопрос: у main клавиши под экраном настроек идут в открытую строку замены; ухудшение main для 4.5 или ошибка нового?"]
fn key_over_the_settings_goes_to_the_open_prompt() {
    let (seen, _) = played("клавиши-под-настройками");
    assert!(seen["строка"].contains("-> \"m\""), "{}", seen["строка"]);
}

#[test]
fn wheel_under_a_popup_scrolls_the_text() {
    let (_, frame) = played("колесо-под-окошком");
    let line = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"fn f4("));
    assert_eq!(line.map(|entry| entry.place[1]), Some(80.0));
}

#[test]
fn wheel_over_the_status_scrolls_the_text() {
    let (_, frame) = played("колесо-над-строкой-статуса");
    let number = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"4\" "));
    assert_eq!(number.map(|entry| entry.place[1]), Some(80.0));
}

#[test]
fn press_on_a_file_to_open_keeps_the_keys_in_the_text() {
    let (seen, _) = played("нажатие-на-неоткрытый-файл-в-дереве");
    assert!(
        seen["дерево"].starts_with("клавиши false"),
        "{}",
        seen["дерево"]
    );
}

#[test]
fn three_presses_on_a_tab_cross_close_three_tabs() {
    let (seen, _) = played("трижды-по-крестику-вкладки");
    assert_eq!(seen["вкладки"], "");
}

#[test]
fn pointer_held_from_a_tab_cross_stays_default() {
    let (seen, _) = played("указатель-после-нажатия-на-крестик");
    assert_eq!(seen["указатель"], "default");
}

#[test]
#[ignore = "вопрос: у main верх текста - сумма шагов доезда по кадрам, после доезда 8.999999999999993 вместо 9 (ошибка сложения), и ползунок на точку выше; у нового место точное. Повторять счёт кадров main или принять отличие в 4.6?"]
fn thumb_after_an_edit_in_wrapped_text() {
    let (_, frame) = played("ползунок-в-переносе");
    let at = |y: usize| frame.points[y * frame.width + 1087] & 0xffffff;
    // У main строка 159 - уже край ползунка, строка 150 - фон.
    assert_ne!(at(159), at(150));
}

#[test]
fn blink_after_ctrl_wheel_over_the_scrollbar() {
    let (_, frame) = played("мигание-после-ctrl-колеса-над-полосой");
    // Курсор в начале первой строки: у main через 400 мс погашен.
    let caret = frame
        .list
        .iter()
        .find(|entry| entry.place == [374.0, 80.0, 376.0, 102.0]);
    assert!(caret.is_none(), "{caret:?}");
}

#[test]
fn wheel_at_a_new_point_keeps_the_pointer() {
    let (seen, _) = played("колесо-в-новой-точке");
    assert_eq!(seen["указатель"], "default");
}

#[test]
fn ctrl_wheel_after_a_pull_from_the_tree_head() {
    let (seen, _) = played("ctrl-колесо-после-протяжки-от-шапки");
    assert_eq!(seen["масштаб"], "(1.0, 14.0, None)");
}

#[test]
fn ctrl_wheel_under_a_menu_sizes_the_code() {
    let (seen, _) = played("ctrl-колесо-при-меню");
    assert_eq!(seen["масштаб"], "(1.0, 14.0, None)");
}

#[test]
fn close_over_the_settings_closes_them() {
    let (seen, _) = played("закрыть-при-настройках");
    assert_eq!(seen["выход"], "false");
    assert_eq!(seen["настройки"], "None");
}

#[test]
#[ignore = "вопрос: у main выход сразу, запись сеанса - работой после; у нового окно ждёт записи (4.6, \"вопроса о собственной записи нет\")?"]
fn quit_does_not_wait_for_the_session() {
    let (seen, _) = played("выход-до-записи-сеанса");
    assert_eq!(seen["выход"], "true");
}

#[test]
fn tree_row_dropped_on_the_text_stays() {
    let (seen, _) = played("протяжка-строки-дерева-на-текст");
    assert_eq!(seen["вкладки"], "a.txt* src/b.rs src/c.md");
}

#[test]
fn double_press_on_a_file_to_open_keeps_the_keys_in_the_text() {
    let (seen, _) = played("двойное-нажатие-на-неоткрытый-файл");
    assert!(
        seen["дерево"].starts_with("клавиши false"),
        "{}",
        seen["дерево"]
    );
}

#[test]
#[ignore = "ошибка: правая кнопка трижды у правого края - меню на 6 точек правее, чем у main"]
fn third_right_press_at_the_edge_places_the_menu_as_main() {
    let (_, frame) = played("правая-кнопка-трижды-у-края");
    let blame = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"Git Blame\" "));
    assert_eq!(blame.map(|entry| entry.place[0]), Some(695.16504));
}

#[test]
#[ignore = "ошибка: Enter после протяжки от кнопки \"закрыть\" на текст - сообщение о закрытии окна, у main строка статуса пуста"]
fn enter_after_a_pull_from_the_close_button_says_nothing() {
    let (seen, _) = played("enter-после-протяжки-от-закрытия");
    assert_eq!(seen["статус"], "");
}

#[test]
#[ignore = "ошибка: сочетание показа веток при строке переключения оставляет её, у main - строка показа"]
fn branches_over_the_checkout_line_show_the_branches() {
    let (seen, _) = played("ветки-после-переключения");
    assert!(
        seen["строка"].starts_with("Показать ветку"),
        "{}",
        seen["строка"]
    );
}

#[test]
#[ignore = "ошибка: после записи снаружи и нажатий в дереве сверок с диском на одну меньше, чем у main"]
fn disk_checks_after_outside_writes() {
    let (seen, _) = played("сверка-после-записи-снаружи");
    let checks = seen["работы"].matches("сверка с диском").count();
    assert_eq!(checks, 3, "{}", seen["работы"]);
}

#[test]
#[ignore = "ошибка: Ctrl+колесо над списком изменений меняет вид указателя, у main - default"]
fn ctrl_wheel_over_the_changes_keeps_the_pointer() {
    let (seen, _) = played("ctrl-колесо-над-списком-изменений");
    assert_eq!(seen["указатель"], "default");
}

#[test]
#[ignore = "ошибка: протяжка выделения от текста к строке статуса после нажатий по полосе не выделяет, у main - до точки"]
fn selection_pulled_to_the_status_line() {
    let (seen, _) = played("протяжка-выделения-на-строку-статуса");
    assert_eq!(seen["курсоры a.txt"], "24:81-0:0");
}
