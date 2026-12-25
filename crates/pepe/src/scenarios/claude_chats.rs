//! Чаты Claude: строка сообщения, новый чат со стенограммой и процессом, ответы чата во вкладке,
//! конец чата, запросы разрешений, список сохранённых чатов. Сочетаний клавиш у чатов нет, поэтому
//! сценарии начинают с `ClaudeChatsMsg::OpenMessageLine`, а дальше идёт сырой ввод.

use std::path::{Path, PathBuf};

use pepe_lib::chat::{self, ChatUpdate};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, t},
};
use serde_json::json;

use super::harness::{Harness, in_both_orders};
use crate::{
    claude_chats::{
        msg::ClaudeChatsMsg,
        view::{MESSAGE_LINE, PermissionRequest},
    },
    exec::{ComponentId, view::Stack},
    system::ChatEvent,
};

const FILES: &[(&str, &str)] = &[("a.txt", "а\n"), ("b.txt", "б\n")];

/// Стенограмма нового чата, который открыт `number`-м в потоке теста.
pub(super) fn transcript_path(number: u64) -> PathBuf {
    chat::transcripts_dir()
        .unwrap()
        .join(format!("{number}.md"))
}

/// Открывает строку сообщения.
pub(super) fn open_message_line(h: &mut Harness) {
    h.exec.send(ClaudeChatsMsg::OpenMessageLine);
    h.settle();
}

/// Набирает в строке сообщение `text` и отправляет его.
pub(super) fn send_message(h: &mut Harness, text: &str) {
    open_message_line(h);
    h.type_in(text);
    h.key("Enter");
    h.settle();
}

/// Открывает `a.txt` и отправляет первое сообщение: чат идёт, его стенограмма открыта.
pub(super) fn start_chat(h: &mut Harness) {
    h.open("a.txt", false);
    send_message(h, "сделай");
}

fn appended(text: &str) -> ChatEvent {
    ChatEvent::Update(ChatUpdate::Appended(text.into()))
}

fn update(update: ChatUpdate) -> ChatEvent {
    ChatEvent::Update(update)
}

fn text_of(h: &Harness, path: &Path) -> String {
    let text = h.see::<crate::texts::view::Text>(&path.to_path_buf());

    text.map_or(String::new(), |it| it.snapshot.text())
}

/// Начало стенограммы первого чата: каталог и номер сессии.
fn first_lines(h: &Harness) -> String {
    format!(
        "{}{}\n{}",
        chat::TITLE,
        h.path("").display().to_string().trim_end_matches('/'),
        chat::session_line("1")
    )
}

#[test]
fn new_chat_starts_after_its_script_is_opened_and_writes_into_it() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        open_message_line(h);
        assert!(h.is_visible(&MESSAGE_LINE), "строка сообщения открыта");
        assert_eq!(h.see::<Stack>(&()).unwrap().focused_area, MESSAGE_LINE);
        h.type_in("сделай");
        h.key("Enter");
        assert!(!h.is_visible(&MESSAGE_LINE), "Enter закрыл строку");
        h.settle();
        let transcript = transcript_path(1);
        assert_eq!(text_of(h, &transcript), first_lines(h));
        assert_eq!(h.tabs(), "!a.txt *1.md|");
        let start = h.started_chats().pop().expect("чат запущен");
        assert_eq!(
            (start.session.as_str(), &start.transcript),
            ("1", &transcript)
        );
        assert_eq!(start.root, h.path(""));
        let claude = pepe_lib::config::settings::Settings::default().claude;
        assert_eq!(start.command, claude);
        assert_eq!(h.chat_messages(&transcript).0, ["сделай"]);
        assert_eq!(h.indicator(), "Chatting", "ход идёт");

        h.claude(&transcript, ChatEvent::Launched(Ok(())));
        h.claude(&transcript, appended("\n> сделай\n\nГотово."));
        assert_eq!(
            text_of(h, &transcript),
            format!("{}\n> сделай\n\nГотово.", first_lines(h))
        );
        assert!(
            !h.is_dirty("1.md")
                && !h
                    .see::<crate::texts::view::Text>(&transcript)
                    .unwrap()
                    .is_dirty
        );
        h.claude(&transcript, update(ChatUpdate::Done));
        assert_eq!(h.indicator(), "", "ход окончен");

        h.claude(&transcript, update(ChatUpdate::Ended));
        assert!(h.chats().is_empty(), "процесс погашен");
        assert_eq!(h.notice(), Some((t(UiText::ChatEnded), Tone::Plain)));
        assert_eq!(
            text_of(h, &transcript),
            format!("{}\n> сделай\n\nГотово.", first_lines(h))
        );
    });
}

/// Сообщение, отправленное из стенограммы, попадает в её чат. Если он кончился, процесс запускается
/// снова с той же сессией и в том же каталоге.
#[test]
fn message_in_a_shown_script_goes_to_its_chat() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        send_message(h, "ещё");
        assert_eq!(h.chat_messages(&transcript).0, ["сделай", "ещё"]);
        assert_eq!(h.started_chats().len(), 1, "второго процесса нет");
        h.claude(&transcript, update(ChatUpdate::Ended));
        send_message(h, "снова");
        let restarted = h.started_chats().pop().unwrap();
        assert_eq!(
            (restarted.session.as_str(), restarted.root),
            ("1", h.path(""))
        );
        assert_eq!(h.chat_messages(&transcript).0, ["снова"]);
        assert_eq!(h.started_chats().len(), 2);
    });
}

/// Пустое сообщение не отправляется, Esc закрывает строку без отправки.
#[test]
fn empty_message_and_esc_start_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        open_message_line(h);
        h.type_in("  ");
        h.key("Enter");
        h.settle();
        open_message_line(h);
        h.type_in("нет");
        h.key("Esc");
        h.settle();
        assert!(!h.is_visible(&MESSAGE_LINE));
        assert!(h.started_chats().is_empty());
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

/// Когда стенограмму закрывают, процесс её чата останавливается.
#[test]
fn closed_script_puts_its_chat_out() {
    in_both_orders(FILES, |h| {
        start_chat(h);

        h.key("Ctrl+W");
        h.settle();
        assert!(h.chats().is_empty(), "процесс пережил закрытие стенограммы");
        assert_eq!(h.indicator(), "");
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

/// Стенограмму нельзя править с клавиатуры: на попытку редактор отвечает отказом.
#[test]
fn script_is_not_edited_by_keys() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        let old_text = text_of(h, &transcript);
        h.key("x");
        h.settle();
        assert_eq!(h.notice().map(|it| it.0), Some(t(UiText::EditNotEditable)));
        h.key("Ctrl+V");
        h.settle();
        assert_eq!(text_of(h, &transcript), old_text);
        assert_eq!(h.notice(), Some((t(UiText::PasteNotEditable), Tone::Plain)));
    });
}

/// То, что чат дописал в файл стенограммы, - не изменение снаружи. Если слежка заметила запись
/// раньше, чем текст дошёл до вкладки, вкладка файл не перечитывает.
#[test]
fn appended_script_is_not_a_foreign_change() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        h.claude_wrote(&transcript, "Готово.");
        h.watched(&[transcript.to_str().unwrap()]);
        h.settle();
        h.claude_said(&transcript, appended("Готово."));
        assert_eq!(
            text_of(h, &transcript),
            format!("{}Готово.", first_lines(h))
        );
        assert_eq!(h.questions(), 0);
    });
}

/// Переименованная стенограмма остаётся стенограммой того же чата: ответ дописывается в неё, запись
/// системы не считается изменением снаружи, а закрытие останавливает процесс.
#[test]
fn renamed_script_keeps_its_chat() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let (transcript, renamed) = (
            transcript_path(1),
            chat::transcripts_dir().unwrap().join("переименован.md"),
        );
        let names = [transcript.to_str().unwrap(), renamed.to_str().unwrap()];
        h.rename(names[0], names[1]);
        h.settle();
        assert_eq!(
            h.chats(),
            std::slice::from_ref(&transcript),
            "процесс тот же"
        );
        // Файл у процесса уже открыт: он пишет в переименованный.
        h.claude_wrote(&renamed, "Готово.");
        h.watched(&[names[1]]);
        h.settle();
        h.claude_said(&transcript, appended("Готово."));
        assert_eq!(text_of(h, &renamed), format!("{}Готово.", first_lines(h)));
        assert_eq!(h.tabs(), "!a.txt *переименован.md|");
        h.claude(&transcript, update(ChatUpdate::Ended));
        send_message(h, "снова");
        let restarted = h.started_chats().pop().unwrap();
        assert_eq!(
            (restarted.session.as_str(), restarted.transcript),
            ("1", renamed),
            "та же сессия"
        );
        h.key("Ctrl+W");
        h.settle();
        assert!(h.chats().is_empty());
    });
}

/// Сброс `ClaudeChats` останавливает чаты, а стенограммы снова сверяются с диском как обычные
/// файлы.
#[test]
fn reset_of_claude_chats_puts_chats_out_and_transcripts_are_checked_again() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        h.exec.panic_component(ComponentId::ClaudeChats);
        h.settle();
        assert!(h.chats().is_empty(), "процесс пережил сброс");
        assert_eq!(h.indicator(), "");
        std::fs::write(&transcript, "снаружи\n").unwrap();
        h.watched(&[transcript.to_str().unwrap()]);
        h.settle();
        assert_eq!(
            text_of(h, &transcript),
            "снаружи\n",
            "стенограмма не сверяется"
        );
    });
}

/// Пока чат шёл, стенограмму изменили снаружи: после паники чатов вкладка сверяется сама.
#[test]
fn change_made_during_a_chat_is_seen_after_a_panic() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        std::fs::write(&transcript, "снаружи\n").unwrap();
        h.watched(&[transcript.to_str().unwrap()]);
        h.settle();
        assert_ne!(text_of(h, &transcript), "снаружи\n");
        h.exec.panic_component(ComponentId::ClaudeChats);
        h.settle();
        assert_eq!(text_of(h, &transcript), "снаружи\n");
    });
}

/// Запрос разрешения виден в строке статуса, пока на него не ответят или чат не кончится.
#[test]
fn permission_request_is_shown_until_answered() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        let request =
            ChatUpdate::PermissionAsked("r1".into(), "Bash: ls".into(), json!({"command": "ls"}));
        h.claude(&transcript, update(request));
        let question = Phrase::ClaudeAsks(&"Bash: ls").to_string();
        assert_eq!(
            h.see::<PermissionRequest>(&()).unwrap().as_deref(),
            Some(question.as_str())
        );
        let status = h.rows(&crate::status::view::STATUS_AREA);
        assert!(status.iter().any(|(_, it)| *it == question), "{status:?}");
        h.exec.send(ClaudeChatsMsg::PermissionAnswered(true));
        h.settle();
        assert_eq!(h.see::<PermissionRequest>(&()).unwrap(), &None);
        assert_eq!(h.chat_messages(&transcript).1, [("r1".to_owned(), true)]);
        let request = ChatUpdate::PermissionAsked("r2".into(), "Edit".into(), json!({}));
        h.claude(&transcript, update(request));
        h.claude(&transcript, update(ChatUpdate::Ended));
        assert_eq!(
            h.see::<PermissionRequest>(&()).unwrap(),
            &None,
            "запрос кончившегося чата"
        );
    });
}

/// Claude Code не запустился: строка статуса показывает ошибку, чат остановлен.
#[test]
fn failed_launch_stops_the_chat() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        h.claude(&transcript, ChatEvent::Launched(Err("нет claude".into())));
        assert!(h.chats().is_empty());
        assert_eq!(h.notice(), Some(("нет claude", Tone::Error)));
    });
}

/// Строка сообщения стоит на месте строки статуса: в ней подпись и набранное.
#[test]
fn line_is_drawn_over_the_status_bar() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        open_message_line(h);
        h.type_in("сделай");
        let rows: Vec<String> = h
            .rows(&MESSAGE_LINE)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(rows, [t(UiText::ClaudeLabel), "сделай"]);
        let views = h.exec.views();
        let rect = |area| views.place(area).map(|(_, it)| it.rect);
        assert_eq!(rect(&MESSAGE_LINE), rect(&crate::status::view::STATUS_AREA));
    });
}

/// Щелчок в текст не отнимает фокус у строки сообщения: набранное попадает в неё. Другая строка
/// ввода её закрывает.
#[test]
fn keys_go_where_the_click_was_and_another_line_closes_this_one() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        open_message_line(h);
        h.type_in("с");
        h.click(&h.text_area("a.txt"), 0, 0);
        h.key("z");
        assert_eq!(h.text("a.txt"), "а\n");
        assert!(h.is_visible(&MESSAGE_LINE));
        let point = crate::exec::view::Point {
            x: 300.0,
            y: super::harness::HEIGHT - 10.0,
        };
        h.click_at(point, crate::exec::input::Button::Left);
        h.key("д");
        let rows: Vec<String> = h
            .rows(&MESSAGE_LINE)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(rows[1], "сzд");
        h.key("Ctrl+F");
        h.settle();
        assert!(!h.is_visible(&MESSAGE_LINE), "одна строка ввода");
        assert!(h.started_chats().is_empty());
    });
}

/// Claude Code нет, и его не установили: строка сообщения не открывается.
#[test]
fn no_claude_no_line() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.set_missing_programs(&["claude"]);
        h.exec
            .send(crate::requirements::msg::RequirementsMsg::Recheck);
        h.settle();
        open_message_line(h);
        assert!(!h.is_visible(&MESSAGE_LINE));
        // Esc закрывает окошко, которое предлагает установить программу.
        h.key("Esc");
        h.settle();
        assert!(!h.is_visible(&MESSAGE_LINE));
    });
}

/// Сохранённые чаты стоят списком в панели файлов: свежие сверху, подпись - первая реплика. Enter
/// открывает выбранный и оставляет список, Esc список закрывает.
#[test]
fn saved_chats_are_listed_and_opened() {
    in_both_orders(FILES, |h| {
        let chats_dir = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&chats_dir).unwrap();
        let (older_file, newer_file) = (chats_dir.join("старый.md"), chats_dir.join("новый.md"));
        std::fs::write(&older_file, "# Claude: /p\n\n> раньше\n").unwrap();
        std::fs::write(&newer_file, "# Claude: /p\n\n> сейчас\n").unwrap();
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&older_file)
            .unwrap()
            .set_modified(earlier)
            .unwrap();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        let area = crate::files::view::panel_list_area(ComponentId::ClaudeChats);
        assert!(h.is_visible(&area));
        assert_eq!(
            h.see::<Stack>(&()).unwrap().focused_area,
            area,
            "клавиши - списку"
        );
        let rows: Vec<String> = h.rows(&area).into_iter().map(|(_, it)| it).collect();
        assert_eq!(rows, ["сейчас", "раньше"]);
        h.key("Down");
        h.key("Enter");
        h.settle();
        assert_eq!(h.tabs(), "!*старый.md|");
        assert!(h.is_visible(&area), "список остаётся");
        h.click(&area, 0, 0);
        h.settle();
        assert_eq!(h.tabs(), "!старый.md *новый.md|");
        h.key("Esc");
        h.settle();
        assert!(!h.is_visible(&area));
    });
}

/// Колесо над шапкой панели прокручивает список чатов так же, как над самим списком.
#[test]
fn the_wheel_over_the_panel_head_scrolls_the_chats() {
    in_both_orders(FILES, |h| {
        let chats_dir = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&chats_dir).unwrap();
        for number in 0..40 {
            let text = format!("# Claude: /p\n\n> реплика {number}\n");
            std::fs::write(chats_dir.join(format!("{number}.md")), text).unwrap();
        }
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        let area = crate::files::view::panel_list_area(ComponentId::ClaudeChats);
        let first_row = |h: &Harness| h.rows(&area).first().map(|(_, it)| it.clone());
        let first_before = first_row(h);
        assert!(first_before.is_some());
        let panel = h
            .exec
            .views()
            .place(&crate::files::view::PANEL)
            .unwrap()
            .1
            .rect;
        let header = crate::exec::view::Point {
            x: panel.x + 100.0,
            y: panel.y + 5.0,
        };
        h.wheel(header, 3.0);
        h.wait(1000);
        assert_ne!(first_row(h), first_before);
    });
}

/// Пока открыта строка ввода со своим списком в панели, список чатов не открывается. Поиск по
/// проекту своего списка там не показывает и открыть чаты не мешает.
#[test]
fn saved_chats_are_not_listed_under_a_line_with_its_own_list() {
    in_both_orders(FILES, |h| {
        let chats_dir = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&chats_dir).unwrap();
        std::fs::write(chats_dir.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
        let area = crate::files::view::panel_list_area(ComponentId::ClaudeChats);
        h.key("Ctrl+Shift+N");
        h.settle();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(!h.is_visible(&area), "под строкой файла");
        assert!(h.prompt().is_some(), "строка стоит");
        h.key("Esc");
        h.key("Alt+1");
        h.add_from_files_panel(UiText::NewFolder);
        assert_eq!(h.focus(), crate::file_ops::view::NAME);
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(!h.is_visible(&area), "под полем имени в дереве");
        h.key("Esc");
        h.grep("а");
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(
            h.is_visible(&area),
            "у поиска по проекту списка в панели нет"
        );
    });
}

/// При открытом окошке веток список чатов тоже не открывается.
#[test]
fn saved_chats_are_not_listed_under_the_branches() {
    super::vcs::both_repo(FILES, |h| {
        let chats_dir = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&chats_dir).unwrap();
        std::fs::write(chats_dir.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
        h.key("Ctrl+Shift+G");
        h.work();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(!h.is_visible(&crate::files::view::panel_list_area(
            ComponentId::ClaudeChats
        )));
    });
}

/// Если сохранённых чатов нет, об этом сообщает строка статуса, а список не открывается.
#[test]
fn no_saved_chats_are_reported() {
    in_both_orders(FILES, |h| {
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::NoSavedChats), Tone::Plain)));
        assert!(!h.is_visible(&crate::files::view::panel_list_area(
            ComponentId::ClaudeChats
        )));
    });
}

/// Если виден конец стенограммы, вкладка прокручивается вслед за дописанным, а если она прокручена
/// вверх - остаётся на месте.
#[test]
fn shown_script_follows_its_end() {
    in_both_orders(FILES, |h| {
        start_chat(h);
        let transcript = transcript_path(1);
        let top = |h: &Harness| {
            let viewport = h.see::<crate::texts::view::Viewport>(&transcript);

            viewport.expect("вкладка открыта").top
        };
        // Виден ли последний ряд текста.
        let shows_end = |h: &Harness| {
            let text = h.see::<crate::texts::view::Text>(&transcript).unwrap();
            let viewport = h.see::<crate::texts::view::Viewport>(&transcript).unwrap();
            let last_line = text.snapshot.line_count() - 1;

            viewport.rows.iter().any(|row| row.line == last_line)
        };
        let lines: String = (0..60).map(|line| format!("строка {line}\n")).collect();
        h.claude(&transcript, appended(&lines));
        let top_at_end = top(h);
        assert!(top_at_end > 0.0 && shows_end(h), "конец виден");
        h.key("Ctrl+Home");
        h.settle();
        assert_eq!(top(h), 0.0);
        h.claude(&transcript, appended(&lines));
        assert_eq!(top(h), 0.0, "прокрученная вверх стоит");
    });
}

/// Чат сохранённой стенограммы работает в каталоге из её первой строки, а не в каталоге проекта.
#[test]
fn chat_works_in_the_folder_of_its_first_line() {
    in_both_orders(FILES, |h| {
        let chats_dir = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&chats_dir).unwrap();
        let saved = chats_dir.join("сессия.md");
        std::fs::write(&saved, "# Claude: /где-то\n\n> раньше\n").unwrap();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        h.key("Enter");
        h.settle();
        send_message(h, "дальше");
        let start = h.started_chats().pop().expect("чат запущен");
        assert_eq!(start.root, PathBuf::from("/где-то"));
        assert_eq!(
            (start.session.as_str(), start.transcript),
            ("сессия", saved)
        );
    });
}

/// Строка списка сохранённых чатов нажимается, и указатель над ней - рука.
#[test]
fn saved_chat_is_pointed_by_a_hand() {
    in_both_orders(FILES, |h| {
        let chats_dir = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&chats_dir).unwrap();
        std::fs::write(chats_dir.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        let list = crate::files::view::panel_list_area(ComponentId::ClaudeChats);
        let row = h.label(&list, "раз");
        h.exec.move_pointer(row);
        assert_eq!(
            h.exec.cursor_icon(),
            crate::exec::input::CursorIcon::Pointer
        );
    });
}
