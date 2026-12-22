//! "Чаты Claude": строка сообщения по ответу `Requirements`, новый чат - стенограмма с заголовком и
//! процесс после её открытия, текст чата дописывается во вкладку, конец чата, запросы
//! разрешений. Сочетаний у чатов нет: вход - `ClaudeChatsMsg::OpenMessageLine`, дальше - сырой ввод.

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

/// Стенограмма `number`-го нового чата потока теста.
pub(super) fn transcript_path(number: u64) -> PathBuf {
    chat::transcripts_dir()
        .unwrap()
        .join(format!("{number}.md"))
}

/// Строка сообщения открыта: Claude Code есть.
pub(super) fn ask(h: &mut Harness) {
    h.exec.send(ClaudeChatsMsg::OpenMessageLine);
    h.settle();
}

/// Сообщение `text` набрано в строке и отправлено.
pub(super) fn tell(h: &mut Harness, text: &str) {
    ask(h);
    h.type_in(text);
    h.key("Enter");
    h.settle();
}

/// Показан `a.txt`, отправлено первое сообщение: стенограмма нового чата открыта, чат идёт.
pub(super) fn chatting(h: &mut Harness) {
    h.open("a.txt", false);
    tell(h, "сделай");
}

fn said(text: &str) -> ChatEvent {
    ChatEvent::Update(ChatUpdate::Appended(text.into()))
}

fn update(update: ChatUpdate) -> ChatEvent {
    ChatEvent::Update(update)
}

fn text_of(h: &Harness, path: &Path) -> String {
    let text = h.see::<crate::texts::view::Text>(&path.to_path_buf());

    text.map_or(String::new(), |it| it.snapshot.text())
}

fn title(h: &Harness) -> String {
    format!(
        "{}{}\n",
        chat::TITLE,
        h.path("").display().to_string().trim_end_matches('/')
    )
}

#[test]
fn new_chat_starts_after_its_script_is_opened_and_writes_into_it() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        ask(h);
        assert!(h.visible(&MESSAGE_LINE), "строка сообщения открыта");
        assert_eq!(h.see::<Stack>(&()).unwrap().focused_area, MESSAGE_LINE);
        h.type_in("сделай");
        h.key("Enter");
        assert!(!h.visible(&MESSAGE_LINE), "Enter закрыл строку");
        h.settle();
        let transcript = transcript_path(1);
        assert_eq!(text_of(h, &transcript), title(h));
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
        h.claude(&transcript, said("\n> сделай\n\nГотово."));
        assert_eq!(
            text_of(h, &transcript),
            format!("{}\n> сделай\n\nГотово.", title(h))
        );
        assert!(
            !h.dirty("1.md")
                && !h
                    .see::<crate::texts::view::Text>(&transcript)
                    .unwrap()
                    .dirty
        );
        h.claude(&transcript, update(ChatUpdate::Done));
        assert_eq!(h.indicator(), "", "ход окончен");

        h.claude(&transcript, update(ChatUpdate::Ended));
        assert!(h.chats().is_empty(), "процесс погашен");
        assert_eq!(h.notice(), Some((t(UiText::ChatEnded), Tone::Plain)));
        assert_eq!(
            text_of(h, &transcript),
            format!("{}\n> сделай\n\nГотово.", title(h))
        );
    });
}

/// Сообщение в показанную стенограмму - её чату; кончившийся чат запускается снова с той же
/// сессией в каталоге из первой строки.
#[test]
fn message_in_a_shown_script_goes_to_its_chat() {
    in_both_orders(FILES, |h| {
        chatting(h);
        let transcript = transcript_path(1);
        tell(h, "ещё");
        assert_eq!(h.chat_messages(&transcript).0, ["сделай", "ещё"]);
        assert_eq!(h.started_chats().len(), 1, "второго процесса нет");
        h.claude(&transcript, update(ChatUpdate::Ended));
        tell(h, "снова");
        let again = h.started_chats().pop().unwrap();
        assert_eq!((again.session.as_str(), again.root), ("1", h.path("")));
        assert_eq!(h.chat_messages(&transcript).0, ["снова"]);
        assert_eq!(h.started_chats().len(), 2);
    });
}

/// Пустое сообщение не уходит, Esc закрывает строку без сообщения.
#[test]
fn empty_message_and_esc_start_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        ask(h);
        h.type_in("  ");
        h.key("Enter");
        h.settle();
        ask(h);
        h.type_in("нет");
        h.key("Esc");
        h.settle();
        assert!(!h.visible(&MESSAGE_LINE));
        assert!(h.started_chats().is_empty());
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

/// Закрытая стенограмма останавливает процесс своего чата; его ответ после этого отброшен.
#[test]
fn closed_script_puts_its_chat_out() {
    in_both_orders(FILES, |h| {
        chatting(h);
        let transcript = transcript_path(1);
        h.key("Ctrl+W");
        h.settle();
        assert!(h.chats().is_empty(), "процесс пережил закрытие стенограммы");
        assert_eq!(h.indicator(), "");
        assert_eq!(h.tabs(), "!*a.txt|");
        let _ = transcript;
    });
}

/// Стенограмма не правится с клавиатуры: правка - отказ.
#[test]
fn script_is_not_edited_by_keys() {
    in_both_orders(FILES, |h| {
        chatting(h);
        let transcript = transcript_path(1);
        let before = text_of(h, &transcript);
        h.key("x");
        h.settle();
        assert_eq!(h.notice().map(|it| it.0), Some(t(UiText::EditNotEditable)));
        h.key("Ctrl+V");
        h.settle();
        assert_eq!(text_of(h, &transcript), before);
        assert_eq!(h.notice(), Some((t(UiText::PasteNotEditable), Tone::Plain)));
    });
}

/// Дописанное чатом в файл стенограммы - не изменение снаружи: слежка, которая услышала запись
/// раньше, чем текст дошёл до вкладки, её не перечитывает.
#[test]
fn appended_script_is_not_a_foreign_change() {
    in_both_orders(FILES, |h| {
        chatting(h);
        let transcript = transcript_path(1);
        h.claude_wrote(&transcript, "Готово.");
        h.watched(&[transcript.to_str().unwrap()]);
        h.settle();
        h.claude_said(&transcript, said("Готово."));
        assert_eq!(text_of(h, &transcript), format!("{}Готово.", title(h)));
        assert_eq!(h.questions(), 0);
    });
}

/// Переименованная стенограмма - тот же чат: ответ дописывается в неё, записанное системой в
/// файл изменением снаружи не считается, закрытие останавливает процесс.
#[test]
fn renamed_script_keeps_its_chat() {
    in_both_orders(FILES, |h| {
        chatting(h);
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
        // Система держит открытый файл: пишет в переименованный.
        h.claude_wrote(&renamed, "Готово.");
        h.watched(&[names[1]]);
        h.settle();
        h.claude_said(&transcript, said("Готово."));
        assert_eq!(text_of(h, &renamed), format!("{}Готово.", title(h)));
        assert_eq!(h.tabs(), "!a.txt *переименован.md|");
        h.key("Ctrl+W");
        h.settle();
        assert!(h.chats().is_empty());
    });
}

/// Сброс `ClaudeChats` останавливает процессы чатов, а стенограммы снова сверяются с диском.
#[test]
fn reset_of_claude_chats_puts_chats_out_and_transcripts_are_checked_again() {
    in_both_orders(FILES, |h| {
        chatting(h);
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

/// Запрос разрешения - в строке статуса, пока чат идёт; ответ уходит процессу.
#[test]
fn permission_request_is_shown_until_answered() {
    in_both_orders(FILES, |h| {
        chatting(h);
        let transcript = transcript_path(1);
        let asked =
            ChatUpdate::PermissionAsked("r1".into(), "Bash: ls".into(), json!({"command": "ls"}));
        h.claude(&transcript, update(asked));
        let line = Phrase::ClaudeAsks(&"Bash: ls").to_string();
        assert_eq!(
            h.see::<PermissionRequest>(&()).unwrap().as_deref(),
            Some(line.as_str())
        );
        let status = h.rows(&crate::status::view::STATUS_AREA);
        assert!(status.iter().any(|(_, it)| *it == line), "{status:?}");
        h.exec.send(ClaudeChatsMsg::PermissionAnswered(true));
        h.settle();
        assert_eq!(h.see::<PermissionRequest>(&()).unwrap(), &None);
        assert_eq!(h.chat_messages(&transcript).1, [("r1".to_owned(), true)]);
        let asked = ChatUpdate::PermissionAsked("r2".into(), "Edit".into(), json!({}));
        h.claude(&transcript, update(asked));
        h.claude(&transcript, update(ChatUpdate::Ended));
        assert_eq!(
            h.see::<PermissionRequest>(&()).unwrap(),
            &None,
            "запрос кончившегося чата"
        );
    });
}

/// Claude Code не запустился: отказ в строке статуса, чат остановлен.
#[test]
fn failed_launch_stops_the_chat() {
    in_both_orders(FILES, |h| {
        chatting(h);
        let transcript = transcript_path(1);
        h.claude(&transcript, ChatEvent::Launched(Err("нет claude".into())));
        assert!(h.chats().is_empty());
        assert_eq!(h.notice(), Some(("нет claude", Tone::Error)));
    });
}

/// Строка - на месте строки статуса: подпись и набранное.
#[test]
fn line_is_drawn_over_the_status_bar() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        ask(h);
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

/// Щелчок в текст фокус у строки не отнимает: набранное - в её поле; щелчок в поле -
/// фокус у строки. Другая строка ввода закрывает строку сообщения.
#[test]
fn keys_go_where_the_click_was_and_another_line_closes_this_one() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        ask(h);
        h.type_in("с");
        h.click(&h.text_area("a.txt"), 0, 0);
        h.key("z");
        assert_eq!(h.text("a.txt"), "а\n");
        assert!(h.visible(&MESSAGE_LINE));
        let field = crate::exec::view::Point {
            x: 300.0,
            y: super::harness::HEIGHT - 10.0,
        };
        h.click_at(field, crate::exec::input::Button::Left);
        h.key("д");
        let rows: Vec<String> = h
            .rows(&MESSAGE_LINE)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(rows[1], "сzд");
        h.key("Ctrl+F");
        h.settle();
        assert!(!h.visible(&MESSAGE_LINE), "одна строка ввода");
        assert!(h.started_chats().is_empty());
    });
}

/// Claude Code нет и его не поставили: строки нет.
#[test]
fn no_claude_no_line() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.set_missing_programs(&["claude"]);
        h.exec
            .send(crate::requirements::msg::RequirementsMsg::Recheck);
        h.settle();
        ask(h);
        assert!(!h.visible(&MESSAGE_LINE));
        // Окошко "не хватает программы": отмена.
        h.key("Esc");
        h.settle();
        assert!(!h.visible(&MESSAGE_LINE));
    });
}

/// Сохранённые чаты - списком в панели файлов, свежие сверху, подпись - первая реплика; Enter
/// открывает выбранный, список остаётся; Esc его закрывает.
#[test]
fn saved_chats_are_listed_and_opened() {
    in_both_orders(FILES, |h| {
        let home = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let (old, new) = (home.join("старый.md"), home.join("новый.md"));
        std::fs::write(&old, "# Claude: /p\n\n> раньше\n").unwrap();
        std::fs::write(&new, "# Claude: /p\n\n> сейчас\n").unwrap();
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(earlier)
            .unwrap();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        let area = crate::files::view::panel_list_area(ComponentId::ClaudeChats);
        assert!(h.visible(&area));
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
        assert!(h.visible(&area), "список остаётся");
        h.click(&area, 0, 0);
        h.settle();
        assert_eq!(h.tabs(), "!старый.md *новый.md|");
        h.key("Esc");
        h.settle();
        assert!(!h.visible(&area));
    });
}

/// Колесо над шапкой панели листает список чатов, как над ним самим.
#[test]
fn the_wheel_over_the_panel_head_scrolls_the_chats() {
    in_both_orders(FILES, |h| {
        let home = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&home).unwrap();
        for number in 0..40 {
            let text = format!("# Claude: /p\n\n> реплика {number}\n");
            std::fs::write(home.join(format!("{number}.md")), text).unwrap();
        }
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        let area = crate::files::view::panel_list_area(ComponentId::ClaudeChats);
        let first = |h: &Harness| h.rows(&area).first().map(|(_, it)| it.clone());
        let top = first(h);
        assert!(top.is_some());
        let panel = h
            .exec
            .views()
            .place(&crate::files::view::PANEL)
            .unwrap()
            .1
            .rect;
        let head = crate::exec::view::Point {
            x: panel.x + 100.0,
            y: panel.y + 5.0,
        };
        h.wheel(head, 3.0);
        h.wait(1000);
        assert_ne!(first(h), top);
    });
}

/// Открыта строка со своим списком (файл по имени) - список чатов сразу отклонён;
/// строка поиска по проекту его не держит.
#[test]
fn saved_chats_are_not_listed_under_a_line_with_its_own_list() {
    in_both_orders(FILES, |h| {
        let home = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
        let area = crate::files::view::panel_list_area(ComponentId::ClaudeChats);
        h.key("Ctrl+Shift+N");
        h.settle();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(!h.visible(&area), "под строкой файла");
        assert!(h.prompt().is_some(), "строка стоит");
        h.key("Esc");
        h.key("Alt+1");
        h.key("Insert");
        h.settle();
        assert_eq!(h.focus(), crate::file_ops::view::NAME);
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(!h.visible(&area), "под полем имени в дереве");
        h.key("Esc");
        h.grep("а");
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(h.visible(&area), "у поиска по проекту списка в панели нет");
    });
}

/// Под окошком веток список чатов тоже отклонён.
#[test]
fn saved_chats_are_not_listed_under_the_branches() {
    super::vcs::both_repo(FILES, |h| {
        let home = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
        h.key("Ctrl+Shift+G");
        h.work();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(!h.visible(&crate::files::view::panel_list_area(
            ComponentId::ClaudeChats
        )));
    });
}

/// Сохранённых чатов нет: так и сказано; без проекта списка нет.
#[test]
fn no_saved_chats_are_reported() {
    in_both_orders(FILES, |h| {
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::NoSavedChats), Tone::Plain)));
        assert!(!h.visible(&crate::files::view::panel_list_area(
            ComponentId::ClaudeChats
        )));
    });
}

/// Показанная стенограмма, у которой виден конец, идёт за дописанным; прокрученная вверх стоит.
#[test]
fn shown_script_follows_its_end() {
    in_both_orders(FILES, |h| {
        chatting(h);
        let transcript = transcript_path(1);
        let top = |h: &Harness| {
            let viewport = h.see::<crate::texts::view::Viewport>(&transcript);

            viewport.map_or(0.0, |it| it.top)
        };
        let many: String = (0..60).map(|line| format!("строка {line}\n")).collect();
        h.claude(&transcript, said(&many));
        let followed = top(h);
        assert!(followed > 0.0, "конец виден");
        h.key("Ctrl+Home");
        h.settle();
        assert_eq!(top(h), 0.0);
        h.claude(&transcript, said(&many));
        assert_eq!(top(h), 0.0, "прокрученная вверх стоит");
    });
}

/// Чат открытой из списка стенограммы работает в каталоге её первой строки, а не проекта.
#[test]
fn chat_works_in_the_folder_of_its_first_line() {
    in_both_orders(FILES, |h| {
        let home = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let saved = home.join("сессия.md");
        std::fs::write(&saved, "# Claude: /где-то\n\n> раньше\n").unwrap();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        h.key("Enter");
        h.settle();
        tell(h, "дальше");
        let start = h.started_chats().pop().expect("чат запущен");
        assert_eq!(start.root, PathBuf::from("/где-то"));
        assert_eq!(
            (start.session.as_str(), start.transcript),
            ("сессия", saved)
        );
    });
}
