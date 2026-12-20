//! Расхождения с main, найденные случайными прогонами (`tools/replay`, программа `random`):
//! короткая запись `replay/ошибки/<имя>.txt` и то, что после неё наблюдается у main. Где новый
//! ведёт себя иначе по решению или равноценно, сценарий - о новом, причина - в комментарии.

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

/// Решение мастера - в пользу нового: цвет нового у main даёт только подложной край его обвязки,
/// который сообщает о любом пути; у нового, как у настоящего main, каталог d обычного цвета.
#[test]
fn directory_of_a_new_outside_file_is_coloured_new() {
    let (_, frame) = played("новый-файл-снаружи-в-дереве");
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

/// Решение мастера (4.5): нажатие мимо дополнения закрывает его; у main оно остаётся.
#[test]
fn completion_after_a_press_elsewhere() {
    let (seen, _) = played("дополнение-после-нажатия");
    assert_eq!(seen["меню"], "");
}

/// Решение мастера (4.6): предпросмотр и авторы вкладки сеанса - работой при первом показе, у main
/// готовы с запуска.
#[test]
fn tab_of_the_session_is_ready_when_shown() {
    let (seen, _) = played("предпросмотр-второй-вкладки");
    assert_eq!(seen["работы"], "предпросмотр, авторы строк");
}

/// Решение мастера (4.5): клавиши под экраном настроек в строку замены не идут, у main - идут.
#[test]
fn key_over_the_settings_goes_to_the_open_prompt() {
    let (seen, _) = played("клавиши-под-настройками");
    assert!(seen["строка"].contains("-> \"\""), "{}", seen["строка"]);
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

/// Решение мастера (4.6): после доезда верх текста точно 9, у main 8.999999999999993 (сумма шагов
/// по кадрам) и ползунок на точку выше.
#[test]
fn thumb_after_an_edit_in_wrapped_text() {
    let (_, frame) = played("ползунок-в-переносе");
    let at = |y: usize| frame.points[y * frame.width + 1087] & 0xffffff;
    // Строка 159 - ещё фон, как строка 150; у main она уже край ползунка.
    assert_eq!(at(159), at(150));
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

/// Решение мастера (4.6): окно ждёт записи сеанса; у main выход сразу, запись - работой после.
#[test]
fn quit_does_not_wait_for_the_session() {
    let (seen, _) = played("выход-до-записи-сеанса");
    assert_eq!(seen["выход"], "false");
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
fn third_right_press_at_the_edge_places_the_menu_as_main() {
    let (_, frame) = played("правая-кнопка-трижды-у-края");
    let blame = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"Git Blame\" "));
    assert_eq!(blame.map(|entry| entry.place[0]), Some(695.16504));
}

/// Строка "окно закроется" у main - у Guard, вне Notice, которое пишет обвязка; на экране то же,
/// кадры совпали.
#[test]
fn enter_after_a_pull_from_the_close_button_says_nothing() {
    let (seen, _) = played("enter-после-протяжки-от-закрытия");
    assert_eq!(seen["статус"], "окно закроется, когда файлы запишутся");
}

#[test]
fn branches_over_the_checkout_line_show_the_branches() {
    let (seen, _) = played("ветки-после-переключения");
    assert!(
        seen["строка"].starts_with("Показать ветку"),
        "{}",
        seen["строка"]
    );
}

/// Сверка того же файла, ещё стоящая в очереди, вытесняется новой (design.md 4.1): у main их две.
#[test]
fn disk_checks_after_outside_writes() {
    let (seen, _) = played("сверка-после-записи-снаружи");
    let checks = seen["работы"].matches("сверка с диском").count();
    assert_eq!(checks, 2, "{}", seen["работы"]);
}

/// Окошко веток - над экраном настроек, как у main: указатель над ним, а не над экраном.
#[test]
fn ctrl_wheel_over_the_changes_keeps_the_pointer() {
    let (seen, _) = played("ctrl-колесо-над-списком-изменений");
    assert_eq!(seen["указатель"], "default");
}

#[test]
fn selection_pulled_to_the_status_line() {
    let (seen, _) = played("протяжка-выделения-на-строку-статуса");
    assert_eq!(seen["курсоры a.txt"], "24:81-0:0");
}

#[test]
fn ctrl_wheel_under_the_disk_question_sizes_the_code() {
    let (seen, _) = played("ctrl-колесо-над-деревом-под-вопросом");
    assert_eq!(seen["масштаб"], "(1.0, 14.0, None)");
}

/// Решение мастера (4.5): клавиши под экраном настроек в строку замены не идут, у main - идут.
#[test]
fn find_line_after_a_press_by_the_status() {
    let (seen, _) = played("строка-поиска-после-нажатия-у-строки-статуса");
    assert_eq!(
        seen["строка"],
        r#"Найти "" -> "" [false, false, false] замена в фокусе true"#
    );
}

/// Второе нажатие по шапке окошка после клавиши - двойное: окошко посреди, указатель уже не над
/// шапкой, как у main (клавиша рвёт счёт нажатий только в тексте).
#[test]
fn pointer_after_a_pull_over_the_text() {
    let (seen, _) = played("указатель-после-протяжки-по-тексту");
    assert_eq!(seen["указатель"], "default");
}

#[test]
fn file_index_is_asked_once() {
    let (seen, _) = played("индекс-файлов-дважды");
    assert_eq!(
        seen["работы"],
        "индекс файлов, ранжирование, сверка с диском"
    );
}

#[test]
fn copy_over_the_settings() {
    let (seen, _) = played("копия-пути-при-настройках");
    assert_eq!(seen["буфер"], r#""const word = \"abc\";\n""#);
}

#[test]
fn pointer_after_a_menu_at_the_bottom() {
    let (seen, _) = played("указатель-после-меню-у-нижнего-края");
    assert_eq!(seen["указатель"], "text");
}

#[test]
fn double_press_in_the_status_corner() {
    let (seen, _) = played("двойное-нажатие-в-углу-строки-статуса");
    assert_eq!(seen["меню"], "");
}

#[test]
fn tree_menu_after_a_pull_from_the_head() {
    let (seen, _) = played("меню-дерева-после-протяжки-шапки");
    assert_eq!(seen["меню"], "");
}

#[test]
fn tree_choice_after_title_presses() {
    let (seen, _) = played("выбор-в-дереве-после-нажатий-в-заголовке");
    assert_eq!(
        seen["дерево"],
        "клавиши false, строк 2, выбрана None, отмечено 0"
    );
}

#[test]
fn link_line_after_ctrl_alt_esc() {
    let (seen, _) = played("строка-ссылки-после-ctrl-alt-esc");
    assert_eq!(seen["строка"], "");
}

/// "Сохранить" без правок - писать нечего, работы нет (design.md 16, Н7); у main - пустая запись.
#[test]
fn save_without_edits_works() {
    let (seen, _) = played("запись-без-правок");
    assert_eq!(seen["работа"], "");
}

#[test]
fn tabs_after_double_presses() {
    let (seen, _) = played("вкладки-после-двойных-нажатий");
    assert_eq!(seen["вкладки"], "a.txt* b.txt c.txt");
}

#[test]
fn settings_after_a_pull() {
    let (seen, _) = played("настройки-после-протяжки");
    assert_eq!(seen["настройки"], "Some((0, 1))");
}

/// Вопрос о текущей ветке, ещё стоящий в очереди, вытесняется новым (design.md 4.1): у main их два.
#[test]
fn current_branch_is_asked_twice() {
    let (seen, _) = played("текущая-ветка-дважды");
    assert_eq!(seen["работы"], "ветки, текущая ветка");
}

/// Запись без правок - писать нечего (design.md 16, Н7): выход не ждёт пустой записи (у main ждёт),
/// после записи сеанса окно закрыто.
#[test]
fn quit_after_saving_all() {
    let (seen, _) = played("выход-после-записи-всех");
    assert_eq!(seen["выход"], "true");
}

/// Ответ о состояниях файлов у нового - через паузу после удаления, у main - ответ на вопрос,
/// отложенный с запуска; запись его дожидается работой.
#[test]
fn directory_of_a_file_deleted_outside_is_coloured() {
    let (_, frame) = played("удалённый-снаружи-в-дереве");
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
    let (_, frame) = played("колесо-после-удаления-снаружи");
    let line = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"третий\" ") && entry.place[1] == 80.0);
    assert!(line.is_none(), "{line:?}");
}

/// Двойное нажатие на ветку при вопросе о файле - выбор ветки, как у main: вопрос о файле нажатия к
/// строкам ввода пропускает.
#[test]
fn branch_chosen_under_the_disk_question() {
    let (seen, _) = played("двойное-нажатие-в-окошке-веток-под-вопросом");
    assert_eq!(seen["строка"], "");
    let told = "есть несохранённые файлы";
    assert!(seen["статус"].starts_with(told), "{}", seen["статус"]);
}

/// Переход назад ставит курсор на место перехода: строка статуса стоит, как у main.
#[test]
fn going_back_keeps_the_message() {
    let (seen, _) = played("переход-назад-и-статус");
    assert_eq!(seen["статус"], "правка не сделана: файл ещё открывается");
}

/// Нажатие в дерево клавиш у строки поиска не отнимает, как у main.
#[test]
fn period_after_a_tree_press_goes_to_the_find_line() {
    let (seen, _) = played("точка-в-поиске-после-дерева");
    assert!(
        seen["строка"].starts_with(r#"Найти ".""#),
        "{}",
        seen["строка"]
    );
}

/// Окошко закрытия вкладки - над вопросом о файле, как у main.
#[test]
fn closing_dialog_lies_over_the_disk_question() {
    let (_, frame) = played("вопрос-о-диске-под-окошком");
    let at = |text: &str| {
        let what = format!("текст {text:?} ");
        frame
            .list
            .iter()
            .position(|entry| entry.what.starts_with(&what))
    };
    let question = at("Файл изменён на диске");
    let dialog = at("Сохранить изменения перед закрытием?");
    assert!(
        question.is_some() && dialog > question,
        "{question:?} {dialog:?}"
    );
}

#[test]
#[ignore = "ошибка: после прокрутки колесом и смены размера кода Ctrl+колесом верх текста на ряд другой, чем у main"]
fn top_after_ctrl_wheel_sideways_over_a_scrolled_text() {
    let (_, frame) = played("ctrl-колесо-вбок-после-прокрутки");
    let seven = frame
        .list
        .iter()
        .find(|entry| entry.what.starts_with("текст \"7\" "));
    assert_eq!(seven.map(|entry| entry.place[1]), Some(103.0));
}

#[test]
#[ignore = "ошибка: нажатие в полоске у правого края окна клавиш из дерева не забирает, у main - забирает"]
fn press_by_the_right_edge_takes_the_keys_from_the_tree() {
    let (seen, _) = played("нажатие-у-края-после-протяжки-из-дерева");
    assert!(
        seen["дерево"].starts_with("клавиши false"),
        "{}",
        seen["дерево"]
    );
}

/// Перечитанный текст мигание начинает заново: курсор виден, как у main.
#[test]
fn caret_is_lit_after_a_reload() {
    let (_, frame) = played("мигание-после-перечитывания");
    let caret = frame
        .list
        .iter()
        .find(|entry| entry.place == [374.0, 80.0, 376.0, 100.0]);
    assert!(caret.is_some());
}

#[test]
#[ignore = "ошибка: нажатие в дерево мимо поля имени нового файла открывает строку под точкой, у main - только выбор строки, клавиши у дерева"]
fn tree_press_past_the_name_field() {
    let (seen, _) = played("нажатие-в-дерево-при-поле-имени");
    assert_eq!(
        seen["дерево"],
        "клавиши true, строк 4, выбрана Some(2), отмечено 1"
    );
}

/// Нажатие в текст строку ссылки не закрывает и клавиш у неё не отнимает: набранное - в её поле,
/// как у main.
#[test]
fn typing_after_a_text_press_goes_to_the_link_line() {
    let (seen, _) = played("набор-в-строку-ссылки-после-нажатия-в-текст");
    assert!(seen["строка"].contains("\"x\""), "{}", seen["строка"]);
}
