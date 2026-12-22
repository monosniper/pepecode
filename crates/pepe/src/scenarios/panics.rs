//! Паника в любом месте любого вызова кода компонента.

use std::time::Duration;

use pepe_core::TextPosition;
use pepe_lib::{config::settings::Check, diag::checks::EDIT_PAUSE};

use super::{
    claude_chats, completion,
    harness::{CLOSE, Harness, editor_components, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg, TextPresence},
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{
        ComponentCall, ComponentId, PANIC_WINDOW,
        input::Button,
        panic_injection::{self, InjectedPanic},
        view::{AreaId, Point},
    },
    layout::msg::LayoutMsg,
    requirements::msg::RequirementsMsg,
    search::view::{INPUT_LINE, Prompt},
    servers::{msg::QuestionKind, view::TYPING_DELAY},
    session::view::SAVE_INTERVAL,
    status::msg::StatusMsg,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text, Viewport},
    },
    vcs::view::STATUS_DELAY,
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

/// Опубликованное согласовано с текстом, правка и отмена работают.
fn assert_consistent(h: &mut Harness, text: &str) {
    let path = h.path("a.rs");
    assert_eq!(h.text("a.rs"), text);
    let line = h.see::<Caret>(&path).unwrap().position.line;
    assert!(line < h.see::<Text>(&path).unwrap().snapshot.line_count());
    assert!(!h.see::<Viewport>(&path).unwrap().rows.is_empty());
    assert_eq!(h.focus(), h.text_area("a.rs"));
    // Щелчок кончает набор: отмена снимает только следующую букву.
    h.click(&h.text_area("a.rs"), 0, 0);
    h.key("z");
    assert_ne!(h.text("a.rs"), text);
    h.key("Ctrl+Z");
    assert_eq!(h.text("a.rs"), text);
    let area = h.text_area("a.rs");
    assert_eq!(h.rows(&area)[0].1, text.lines().next().unwrap());
}

/// Что делает сценарий: сначала без подстроенной паники, затем с ней.
pub type PanicCase = (fn(&mut Harness), fn(&mut Harness));

fn nothing(_: &mut Harness) {}

fn text(h: &mut Harness) {
    h.open("a.rs", false);
}

fn edited(h: &mut Harness) {
    text(h);
    h.key("x");
}

fn letter(h: &mut Harness) {
    h.key("x");
    h.settle();
}

/// Своя проверка файлов `.rs`, показан `a.rs`.
fn checking(h: &mut Harness) {
    h.configure(|settings| {
        settings.checks.push(Check {
            name: "lint".into(),
            command: "true".into(),
            extensions: vec!["rs".into()],
            enabled: true,
        });
    });
    text(h);
}

/// Набор затих.
fn disable_checks(h: &mut Harness) {
    letter(h);
    h.advance_and_wake(EDIT_PAUSE);
}

fn fixing(h: &mut Harness) {
    h.key("Alt+Enter");
    h.settle();
}

fn opening(h: &mut Harness) {
    h.ask_open("a.rs", false);
    h.settle();
}

fn frame(h: &mut Harness) {
    for x in [5.0, 400.0] {
        h.exec.move_pointer(Point {
            x,
            y: super::harness::TITLE_BUTTON_Y,
        });
    }
}

fn resize(h: &mut Harness) {
    h.resize(600.0, 300.0);
}

fn search(h: &mut Harness) {
    for key in ["Ctrl+F", "a", "Backspace", "F3", "Ctrl+Shift+N", "b"] {
        h.key(key);
        h.work();
    }
    h.key("Esc");
    grep(h);
    h.key("Esc");
}

fn grep(h: &mut Harness) {
    h.grep("beta");
    h.work();
}

fn line(h: &mut Harness) {
    text(h);
    h.key("Ctrl+F");
}

/// Указатель над строкой ввода под рамкой.
fn over_line(h: &mut Harness) {
    h.exec.move_pointer(Point { x: 400.0, y: 106.0 });
}

fn quitting(h: &mut Harness) {
    for key in [CLOSE, "Right", "Left", "Esc"] {
        h.act(key);
    }
}

fn quitting_after_save(h: &mut Harness) {
    for key in ["Ctrl+S", CLOSE, "Down"] {
        h.act(key);
    }
}

fn asked(h: &mut Harness) {
    edited(h);
    h.quit();
}

/// Указатель над окошком посреди окна.
fn over_window(h: &mut Harness) {
    h.exec.move_pointer(Point { x: 400.0, y: 201.0 });
}

fn saving(h: &mut Harness) {
    h.key("Ctrl+S");
    h.settle();
}

fn foreign(h: &mut Harness) {
    h.change_on_disk("a.rs", "с диска\n");
}

fn held(h: &mut Harness) {
    edited(h);
    foreign(h);
}

fn enter(h: &mut Harness) {
    h.key("Enter");
    h.settle();
}

fn pointing(h: &mut Harness) {
    h.point("a.rs", 0, 0);
    h.settle();
}

/// Ctrl+B: определения нет - подсказка у курсора.
fn reported(h: &mut Harness) {
    h.key("Ctrl+B");
    h.settle();
}

/// Подсказка о переходе исчезла по сроку.
fn reported_out(h: &mut Harness) {
    reported(h);
    h.wait(2000);
}

fn hinted(h: &mut Harness) {
    text(h);
    pointing(h);
}

/// Указатель ушёл со слова на подсказку под ним.
fn over_tip(h: &mut Harness) {
    let at = h.at(&h.text_area("a.rs"), 0, 0);
    h.exec.move_pointer(Point {
        y: at.y + super::harness::ROW_HEIGHT,
        ..at
    });
    h.settle();
}

fn pause(h: &mut Harness) {
    h.advance_and_wake(TYPING_DELAY);
    h.settle();
}

fn language(h: &mut Harness) {
    for _ in 0..2 {
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
    }
}

/// `Disk` сброшен: проверка файлов на диске ждёт своего срока.
fn panicked_disk(h: &mut Harness) {
    text(h);
    h.panic_at(ComponentId::Disk, ComponentCall::OnEvent, 0);
    h.key("Down");
    h.assert_panicked();
}

fn other_project(h: &mut Harness) {
    let root = h.path("другой");
    std::fs::create_dir_all(&root).unwrap();
    h.exec.set_project(root);
}

/// Проект стал репозиторием, редактор ещё не знает.
fn init_repository(h: &mut Harness) {
    text(h);
    for arguments in [
        &["init", "-q", "-b", "trunk"][..],
        &["add", "-A"],
        &["commit", "-qm", "н"],
    ] {
        super::vcs::git(h, arguments);
    }
}

/// Окно получило фокус: git проекта найден.
fn found(h: &mut Harness) {
    h.focus_window(true);
    h.settle();
}

fn repo(h: &mut Harness) {
    init_repository(h);
    found(h);
}

fn two_sides(h: &mut Harness) {
    h.open("a.rs", false);
    h.open("b.rs", true);
}

fn other_side(h: &mut Harness) {
    h.click(&h.text_area("a.rs"), 0, 0);
}

fn hiding(h: &mut Harness) {
    for msg in [LayoutMsg::TogglePanel, LayoutMsg::ExpandPanel] {
        h.exec.send(msg);
    }
}

fn back(h: &mut Harness) {
    for key in ["Alt+Left", "Alt+Right"] {
        h.key(key);
    }
}

/// Вкладку правой панели перетаскивают в левую и отпускают.
fn dragging(h: &mut Harness) {
    other_side(h);
    let (from, to) = (h.tab("b.rs"), h.tab("a.rs"));
    h.exec.press(from, Button::Left);
    h.exec.move_pointer(to);
    h.exec.release(to, Button::Left);
}

fn dragged(h: &mut Harness) {
    two_sides(h);
    dragging(h);
}

fn closing(h: &mut Harness) {
    for key in ["Ctrl+W", "Enter"] {
        h.key(key);
        h.settle();
    }
}

/// Вкладка закрыта без сохранения.
fn dropping(h: &mut Harness) {
    for key in ["Ctrl+W", "Right", "Enter"] {
        h.key(key);
    }
    h.settle();
}

/// Отказ записи сказан, значок работы показан.
fn failing(h: &mut Harness) {
    edited(h);
    h.no_writes(true);
    h.key("Ctrl+S");
    h.settle();
    h.no_writes(false);
    h.exec.send(StatusMsg::Show("сказано".into()));
}

fn speaking(h: &mut Harness) {
    h.exec.send(StatusMsg::Fail("отказ".into()));
}

/// Указатель и нажатие в строке статуса.
fn over_status(h: &mut Harness) {
    let at = Point {
        x: 20.0,
        y: super::harness::HEIGHT - 10.0,
    };
    h.exec.move_pointer(at);
    h.click_at(at, Button::Left);
}

/// Окружение проверено снова: нет одной программы.
fn recheck(h: &mut Harness) {
    h.set_missing_programs(&["ffmpeg"]);
    h.exec.send(RequirementsMsg::Recheck);
    h.settle();
}

/// Фокус - у дерева и обратно.
fn to_tree(h: &mut Harness) {
    for key in ["Alt+1", "Down", "Esc"] {
        h.key(key);
    }
    h.settle();
}

/// Открытый `b.rs` переименован полем в дереве.
fn renaming(h: &mut Harness) {
    h.key("Alt+1");
    let at = h.row("b.rs");
    h.exec.move_pointer(at);
    h.exec.press(at, Button::Right);
    for key in ["Esc", "Shift+F6", "d", "Enter"] {
        h.key(key);
        h.settle();
    }
}

/// Поле имени открыто, указатель над ним.
fn naming(h: &mut Harness) {
    h.key("Alt+1");
    let at = h.row("b.rs");
    h.exec.move_pointer(at);
    h.exec.press(at, Button::Right);
    for key in ["Esc", "Shift+F6"] {
        h.key(key);
    }
    h.click_at(at, Button::Left);
}

fn folder(h: &mut Harness) {
    text(h);
    std::fs::create_dir_all(h.path("папка")).unwrap();
    h.watched(&["папка"]);
    h.settle();
}

/// Файл держат над свёрнутой папкой, затем кладут в неё.
fn carrying(h: &mut Harness) {
    let to = h.row("папка");
    h.exec.press(h.row("c.rs"), Button::Left);
    h.exec.move_pointer(to);
    h.wait(700);
    h.settle();
    h.exec.release(to, Button::Left);
    h.settle();
}

/// Открыта картинка.
fn picture(h: &mut Harness) {
    std::fs::write(h.path("a.png"), super::viewers::PNG).unwrap();
    h.open("a.png", false);
    h.settle();
}

/// Открыто видео: кадр даёт поддельный ffmpeg.
fn video(h: &mut Harness) {
    std::fs::write(h.path("clip.mp4"), "кадр").unwrap();
    h.open("clip.mp4", false);
    h.settle();
}

/// Открыт Markdown с разобранным предпросмотром.
fn markdown(h: &mut Harness) {
    std::fs::write(h.path("a.md"), "# Заголовок\n\nтекст\n").unwrap();
    h.open("a.md", false);
    h.settle();
}

/// Нажатие в текст предпросмотра.
fn into_preview(h: &mut Harness) {
    let area = crate::preview::view::preview_area(h.path("a.md"));
    let at = h.label(&area, "Заголовок");
    h.click_at(at, Button::Left);
    h.settle();
}

/// Сценарий, который доводит до вызова, либо причина, по которой его не бывает.
fn panic_case(component: ComponentId, at: ComponentCall) -> Result<PanicCase, &'static str> {
    const NO_AREA: &str = "областей нет";
    const NO_DEADLINE: &str = "своего срока нет";
    const NO_WATCH: &str = "ни за чем не следит";

    Ok(match (component, at) {
        // Событие рассылается всем, срок спрашивают у всех.
        (_, ComponentCall::OnEvent) => (edited, saving),
        (_, ComponentCall::NextDeadline) => (text, letter),

        (ComponentId::Layout, ComponentCall::Handle) => (text, hiding),
        (
            ComponentId::Files | ComponentId::FileOps,
            ComponentCall::Handle | ComponentCall::Input,
        ) => (two_sides, renaming),
        (ComponentId::FileOps, ComponentCall::ComputeView | ComponentCall::Paint) => {
            (two_sides, renaming)
        }
        (ComponentId::FileOps, ComponentCall::HitTest) => (text, naming),
        (ComponentId::Files, ComponentCall::HitTest) => (two_sides, renaming),
        (
            ComponentId::Files,
            ComponentCall::Changed | ComponentCall::ComputeView | ComponentCall::Paint,
        ) => (text, to_tree),
        (ComponentId::Files, ComponentCall::Deadline) => (folder, carrying),
        (ComponentId::History, ComponentCall::Handle) => (two_sides, back),
        (ComponentId::Config, ComponentCall::Handle) => (text, language),
        (ComponentId::Panes | ComponentId::Texts, ComponentCall::Handle) => (nothing, opening),
        (ComponentId::Disk, ComponentCall::Handle) => (edited, saving),
        (ComponentId::Highlighting, ComponentCall::Handle) => (text, letter),
        (ComponentId::Requirements, ComponentCall::Handle) => (nothing, recheck),
        (ComponentId::Servers | ComponentId::Hints, ComponentCall::Handle) => (edited, pointing),
        (ComponentId::Search, ComponentCall::Handle) => (text, search),
        (ComponentId::Popup, ComponentCall::Handle) => (edited, quitting),
        (
            ComponentId::Completion,
            ComponentCall::Handle | ComponentCall::ComputeView | ComponentCall::Paint,
        ) => (completion::prepare_server, completion::type_letter),
        (ComponentId::Completion, ComponentCall::Changed) => {
            (completion::open_list, |h| h.key("b"))
        }
        (ComponentId::Completion, ComponentCall::Input) => {
            (completion::open_list, |h| h.key("Down"))
        }
        (ComponentId::Completion, ComponentCall::HitTest) => {
            (completion::open_list, completion::hover_list)
        }
        (ComponentId::UnsavedChanges, ComponentCall::Handle) => (edited, closing),
        (ComponentId::Status, ComponentCall::Handle) => (failing, speaking),
        (
            ComponentId::Viewers,
            ComponentCall::Handle | ComponentCall::Changed | ComponentCall::ComputeView,
        ) => (nothing, video),
        (ComponentId::Viewers, ComponentCall::Input | ComponentCall::Paint) => {
            (picture, |h| h.key("Equal"))
        }
        (ComponentId::Viewers, ComponentCall::HitTest) => (picture, |h| {
            h.exec.move_pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (ComponentId::Preview, ComponentCall::Handle) => (markdown, |h| h.key("Ctrl+Shift+V")),
        (
            ComponentId::Preview,
            ComponentCall::Changed | ComponentCall::ComputeView | ComponentCall::Paint,
        ) => (markdown, letter),
        (ComponentId::Preview, ComponentCall::Input) => (markdown, into_preview),
        (ComponentId::Preview, ComponentCall::HitTest) => (markdown, |h| {
            let area = crate::preview::view::preview_area(h.path("a.md"));
            let at = h.label(&area, "текст");
            h.exec.move_pointer(at);
            h.settle();
        }),
        (ComponentId::Viewers, ComponentCall::Deadline) => {
            return Err("срок кадра и плавной прокрутки - только кадры, доставки у него нет");
        }
        (
            ComponentId::Vcs,
            ComponentCall::Handle | ComponentCall::ComputeView | ComponentCall::Subscribed,
        ) => (init_repository, found),
        (ComponentId::Vcs, ComponentCall::Changed) => (nothing, opening),
        (ComponentId::Vcs, ComponentCall::Deadline) => (repo, |h| {
            h.focus_window(false);
            h.focus_window(true);
            h.advance_and_wake(STATUS_DELAY);
        }),
        (ComponentId::Vcs, ComponentCall::Paint) => (repo, |h| {
            h.open("a.rs", false);
            h.key("Ctrl+Alt+A");
            h.settle();
        }),
        (ComponentId::Vcs, ComponentCall::Input | ComponentCall::HitTest) => {
            return Err("колонка авторов ввода не берёт");
        }
        (ComponentId::Diag, ComponentCall::Handle) => (text, fixing),
        (ComponentId::Nav, ComponentCall::Handle) => (text, reported),
        (ComponentId::Nav, ComponentCall::Changed) => (nothing, opening),
        (ComponentId::Nav, ComponentCall::Input | ComponentCall::HitTest) => {
            return Err("подсказка о переходе указателя не берёт");
        }
        (ComponentId::Nav, ComponentCall::Deadline) => (text, reported_out),
        (ComponentId::Nav, ComponentCall::ComputeView | ComponentCall::Paint) => (text, reported),
        (ComponentId::ClaudeChats, ComponentCall::Handle) => {
            (text, claude_chats::open_message_line)
        }
        (ComponentId::ClaudeChats, ComponentCall::Changed) => {
            (claude_chats::start_chat, |h| h.key("Ctrl+W"))
        }
        (ComponentId::ClaudeChats, ComponentCall::Input) => {
            (open_message_line, |h| h.type_in("да"))
        }
        (ComponentId::ClaudeChats, ComponentCall::ComputeView | ComponentCall::Paint) => {
            (text, claude_chats::open_message_line)
        }
        (ComponentId::ClaudeChats, ComponentCall::HitTest) => {
            (open_message_line, over_message_line)
        }
        (ComponentId::ClaudeChats, ComponentCall::Subscribed) => {
            (text, |h| claude_chats::send_message(h, "да"))
        }

        (ComponentId::Layout | ComponentId::FileOps, ComponentCall::Changed) => {
            return Err(NO_WATCH);
        }
        (ComponentId::UnsavedChanges, ComponentCall::Changed) => (edited, closing),
        (ComponentId::Search, ComponentCall::Changed) => (text, search),
        (
            ComponentId::Config
            | ComponentId::Panes
            | ComponentId::Texts
            | ComponentId::Requirements
            | ComponentId::Servers
            | ComponentId::Highlighting
            | ComponentId::Status
            | ComponentId::Diag,
            ComponentCall::Changed,
        ) => (nothing, opening),
        (ComponentId::Disk, ComponentCall::Changed) => (held, dropping),
        (ComponentId::History, ComponentCall::Changed) => (two_sides, other_project),
        (ComponentId::Hints, ComponentCall::Changed) => (hinted, letter),
        (ComponentId::Popup, ComponentCall::Changed) => (edited, foreign),

        (
            ComponentId::Config
            | ComponentId::Requirements
            | ComponentId::Servers
            | ComponentId::UnsavedChanges
            | ComponentId::Highlighting
            | ComponentId::History
            | ComponentId::Diag,
            ComponentCall::Input,
        ) => {
            return Err(NO_AREA);
        }
        (ComponentId::Layout, ComponentCall::Input) => (text, frame),
        (ComponentId::Status, ComponentCall::Input | ComponentCall::HitTest) => {
            (failing, over_status)
        }
        (ComponentId::Status, ComponentCall::ComputeView | ComponentCall::Paint) => {
            (failing, speaking)
        }
        (ComponentId::Panes, ComponentCall::Input) => (two_sides, dragging),
        (ComponentId::Texts, ComponentCall::Input) => (text, letter),
        (ComponentId::Disk, ComponentCall::Input) => (held, enter),
        (ComponentId::Hints, ComponentCall::Input) => (hinted, over_tip),
        (ComponentId::Search, ComponentCall::Input) => (text, search),
        (ComponentId::Popup, ComponentCall::Input) => (edited, quitting),

        (ComponentId::Disk, ComponentCall::Deadline) => (panicked_disk, pause),
        (ComponentId::Session, ComponentCall::Deadline) => (text, |h| {
            h.key("x");
            h.advance_and_wake(SAVE_INTERVAL);
        }),
        (ComponentId::Servers, ComponentCall::Deadline) => (edited, pause),
        (ComponentId::Diag, ComponentCall::Deadline) => (checking, disable_checks),
        (ComponentId::Search, ComponentCall::Deadline) => (text, grep),
        (ComponentId::Panes, ComponentCall::Deadline) => (dragged, |h| h.wait(1000)),
        (ComponentId::Texts, ComponentCall::Deadline) => {
            return Err("срок доезда - только кадры: он всегда впереди, доставки у него нет");
        }
        (ComponentId::Status, ComponentCall::Deadline) => {
            return Err("срок - только кадр знака, доставлять ему нечего");
        }
        (_, ComponentCall::Deadline) => return Err(NO_DEADLINE),

        (ComponentId::History, ComponentCall::ComputeView) => return Err("видов нет"),
        (ComponentId::UnsavedChanges, ComponentCall::ComputeView) => (edited, quitting_after_save),
        (ComponentId::Config, ComponentCall::ComputeView) => (text, language),
        (ComponentId::Layout, ComponentCall::ComputeView) => (text, resize),
        (
            ComponentId::Panes
            | ComponentId::Texts
            | ComponentId::Servers
            | ComponentId::Highlighting
            | ComponentId::Diag,
            ComponentCall::ComputeView,
        ) => (nothing, opening),
        (ComponentId::Disk, ComponentCall::ComputeView) => (edited, foreign),
        (ComponentId::Requirements, ComponentCall::ComputeView) => (nothing, recheck),
        (ComponentId::Hints, ComponentCall::ComputeView) => (text, pointing),
        (ComponentId::Search, ComponentCall::ComputeView) => (text, search),
        (ComponentId::Popup, ComponentCall::ComputeView) => (edited, quitting),

        (
            ComponentId::Config
            | ComponentId::Disk
            | ComponentId::Requirements
            | ComponentId::Servers
            | ComponentId::UnsavedChanges
            | ComponentId::Highlighting
            | ComponentId::History
            | ComponentId::Diag,
            ComponentCall::HitTest | ComponentCall::Paint,
        ) => {
            return Err(NO_AREA);
        }
        (ComponentId::Layout, ComponentCall::HitTest) => (text, frame),
        (ComponentId::Panes, ComponentCall::HitTest) => (nothing, |h| {
            h.exec.move_pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (ComponentId::Texts, ComponentCall::HitTest) => (text, pointing),
        (ComponentId::Hints, ComponentCall::HitTest) => (hinted, over_tip),
        (ComponentId::Search, ComponentCall::HitTest) => (line, over_line),
        (ComponentId::Popup, ComponentCall::HitTest) => (asked, over_window),
        (ComponentId::Layout | ComponentId::Panes | ComponentId::Texts, ComponentCall::Paint) => {
            (text, letter)
        }
        (ComponentId::Hints, ComponentCall::Paint) => (text, pointing),
        (ComponentId::Search, ComponentCall::Paint) => (text, search),
        (ComponentId::Popup, ComponentCall::Paint) => (edited, quitting),
        (ComponentId::Disk, ComponentCall::Subscribed) => (text, other_project),
        (ComponentId::Servers, ComponentCall::Subscribed) => (nothing, opening),
        (_, ComponentCall::Subscribed) => return Err("подписок нет"),
        (ComponentId::Session, ComponentCall::Handle) => (text, |h| {
            let root = h.path("другой");
            std::fs::create_dir_all(&root).unwrap();
            h.exec.send(crate::session::msg::SessionMsg::Open(root));
            h.settle();
        }),
        (ComponentId::Session, ComponentCall::Changed) => (two_sides, other_project),
        (
            ComponentId::Session,
            ComponentCall::Input | ComponentCall::HitTest | ComponentCall::Paint,
        ) => {
            return Err("область - стартовый экран без проекта: его паники - в session.rs");
        }
        (ComponentId::Session, ComponentCall::ComputeView) => (text, |h| {
            h.key("End");
            h.close("a.rs");
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::Handle) => (text, settings),
        (ComponentId::SettingsScreen, ComponentCall::Changed) => (settings, |h| {
            h.resize(700.0, 380.0);
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::Input) => (settings, |h| {
            h.key("Down");
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::ComputeView) => (settings, |h| {
            h.key("Tab");
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::HitTest) => (settings, |h| {
            h.exec.move_pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::Paint) => (settings, |h| {
            h.key("Down");
            h.settle();
        }),
        (ComponentId::EchoProbe | ComponentId::ObserverProbe, _) => return Err("пробный"),
    })
}

/// Экран настроек над текстом.
fn settings(h: &mut Harness) {
    text(h);
    h.key("Ctrl+Comma");
    h.settle();
}

fn open_message_line(h: &mut Harness) {
    text(h);
    claude_chats::open_message_line(h);
}

fn over_message_line(h: &mut Harness) {
    h.exec.move_pointer(Point {
        x: 300.0,
        y: super::harness::HEIGHT - 10.0,
    });
    h.settle();
}

/// Редактор цел: правда одна у всех, файл открывается, клавиши доходят до текста.
pub(super) fn check_editor_works(h: &mut Harness, name: &str) {
    h.settle();
    h.advance_and_wake(PANIC_WINDOW);
    h.check();
    assert!(!h.exec.should_close(), "{name}");
    for _ in 0..3 {
        h.key("Esc");
    }
    if h.questions() > 0 {
        h.open("a.rs", false);
        h.key("Enter");
        h.settle();
        assert_eq!(h.questions(), 0, "{name}");
    }
    h.open("a.rs", false);
    h.click(&h.text_area("a.rs"), 0, 0);
    assert_eq!(h.focus(), h.text_area("a.rs"), "{name}");
    let before = h.text("a.rs");
    h.key("z");
    assert_eq!(h.text("a.rs"), format!("z{before}"), "{name}");
    h.key("Ctrl+Z");
    assert_eq!(h.text("a.rs"), before, "{name}");
    h.check();
}

/// Паника в каждой точке каждого вызова `at`, до которого доводит `way`; сколько их случилось.
pub fn panic_at_every_point(
    component: ComponentId,
    at: ComponentCall,
    way: PanicCase,
    after: impl Fn(&mut Harness, &str),
) -> usize {
    panic_at_every_point_in(FILES, (component, at), way, after)
}

/// То же в проекте из файлов `files`.
pub fn panic_at_every_point_in(
    files: &[(&str, &str)],
    (component, at): (ComponentId, ComponentCall),
    (setup, act): PanicCase,
    after: impl Fn(&mut Harness, &str),
) -> usize {
    let mut fell = 0;
    for reversed in [false, true] {
        for call in 0.. {
            let mut step = 0;
            loop {
                pepe_core::local_revisions(1);
                let mut h = Harness::new(files, reversed);
                setup(&mut h);
                let times = 1;
                panic_injection::inject(Some(InjectedPanic {
                    component,
                    method: at,
                    call_number: call,
                    checkpoint: step,
                    times,
                }));
                act(&mut h);
                if panic_injection::pending().is_some() {
                    panic_injection::inject(None);
                    break;
                }
                after(
                    &mut h,
                    &format!("{component:?}.{at:?} вызов {call} точка {step}"),
                );
                (fell, step) = (fell + 1, step + 1);
            }
            if step == 0 {
                break;
            }
        }
    }

    fell
}

fn every_owner_survives(at: ComponentCall) {
    for component in editor_components() {
        match panic_case(component, at) {
            Ok(way) => {
                let fell = panic_at_every_point(component, at, way, check_editor_works);
                println!("{component:?}.{at:?}: {fell}");
                assert!(fell > 0, "{component:?}.{at:?}: паника не случилась");
            }
            Err(why) => {
                for other in editor_components() {
                    let Ok((setup, act)) = panic_case(other, at) else {
                        continue;
                    };
                    let mut h = Harness::new(FILES, false);
                    setup(&mut h);
                    h.panic_at(component, at, 0);
                    act(&mut h);
                    assert!(
                        panic_injection::pending().is_some(),
                        "{component:?}.{at:?} бывает, а сказано: {why}"
                    );
                    panic_injection::inject(None);
                }
            }
        }
    }
}

macro_rules! every_call {
    ($($name:ident: $at:ident),+ $(,)?) => {
        $(#[test]
        fn $name() {
            every_owner_survives(ComponentCall::$at);
        })+

        #[test]
        fn every_call_is_swept() {
            assert_eq!([$(ComponentCall::$at),+], ComponentCall::ALL);
        }
    };
}

every_call! {
    every_owner_survives_a_panic_in_handle: Handle,
    every_owner_survives_a_panic_in_on: OnEvent,
    every_owner_survives_a_panic_in_changed: Changed,
    every_owner_survives_a_panic_in_input: Input,
    every_owner_survives_a_panic_in_deadline: Deadline,
    every_owner_survives_a_panic_in_view: ComputeView,
    every_owner_survives_a_panic_in_under: HitTest,
    every_owner_survives_a_panic_in_paint: Paint,
    every_owner_survives_a_panic_in_next_deadline: NextDeadline,
    every_owner_survives_a_panic_before_the_sub_is_kept: Subscribed,
}

#[test]
fn texts_keep_the_edit_made_before_the_panic() {
    let fell = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Input,
        (text, letter),
        |h, name| {
            let text = h.text("a.rs");
            assert!(["alpha\n", "xalpha\n"].contains(&&*text), "{name}");
            assert_consistent(h, &text);
            // Правка прерванной доставки - в истории.
            h.key("Ctrl+Z");
            assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("alpha\n".into(), false));
        },
    );
    assert!(fell > 4, "{fell}");
}

/// Между паникой вида и сбросом опубликованное прежнее: вид соседа исчезновения не видел.
#[test]
fn panic_in_a_view_keeps_the_former_until_the_reset_and_then_agrees() {
    fn watched(h: &mut Harness) {
        text(h);
        h.key("Ctrl+F");
        h.focus_text_below("a.rs");
        h.exec
            .send(ObserverProbeMsg::WatchTextPresence(h.path("a.rs")));
        VERSION.set(has(h));
    }
    thread_local! {
        static VERSION: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    }
    fn has(h: &Harness) -> Option<u64> {
        h.exec.views().version::<TextPresence>(&h.path("a.rs"))
    }
    let mut h = Harness::new(FILES, false);
    watched(&mut h);
    let before = h.exec.views().version::<Text>(&h.path("a.rs"));
    h.key("x");
    assert_ne!(h.exec.views().version::<Text>(&h.path("a.rs")), before);
    let fell = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::ComputeView,
        (watched, |h| h.key("x")),
        |h, name| {
            assert_eq!(has(h), VERSION.get(), "{name}");
            assert!(h.see::<Prompt>(&()).is_some(), "остальные целы");
            h.key("Esc");
            assert_consistent(h, "xalpha\n");
        },
    );
    assert!(fell > 4, "{fell}");
}

#[test]
fn panic_in_hit_test_cancels_this_press_only() {
    in_both_orders(FILES, |h| {
        text(h);
        h.panic_at(ComponentId::Texts, ComponentCall::HitTest, 0);
        h.click(&h.text_area("a.rs"), 0, 3);
        h.assert_panicked();
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().position.column, 0);
        h.click(&h.text_area("a.rs"), 0, 3);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().position.column, 3);
        assert_consistent(h, "alpha\n");
    });
}

#[test]
fn panic_in_paint_resets_the_owner_and_the_next_frame_is_whole() {
    in_both_orders(FILES, |h| {
        text(h);
        h.panic_at(ComponentId::Texts, ComponentCall::Paint, 0);
        h.key("x");
        h.assert_panicked();
        assert_eq!(
            h.exec.drawn(&h.text_area("a.rs")).count(),
            1,
            "кадр целый сразу"
        );
        assert_consistent(h, "xalpha\n");
        h.key("Ctrl+F");
        h.panic_at(ComponentId::Search, ComponentCall::Paint, 0);
        h.key("f");
        h.assert_panicked();
        assert!(h.see::<Prompt>(&()).is_none(), "сброшен");
        assert!(!h.visible(&INPUT_LINE));
        assert_consistent(h, "xalpha\n");
    });
}

/// Паника в рисовании, после которой опубликовано то же, что было: следующий кадр всё равно целый.
#[test]
fn panic_in_paint_without_news_gives_a_whole_frame() {
    use crate::layout::view::{PANE_CORNERS, RESIZE_BORDER, TOOLTIP, WINDOW_BACKGROUND};
    in_both_orders(FILES, |h| {
        text(h);
        let count = |h: &Harness| {
            [WINDOW_BACKGROUND, RESIZE_BORDER, TOOLTIP, PANE_CORNERS]
                .map(|area| h.exec.drawn(&area).count())
        };
        let before = count(h);
        assert_ne!(before, [0; 4]);
        h.panic_at(ComponentId::Layout, ComponentCall::Paint, 0);
        h.key("Right");
        h.assert_panicked();
        assert_eq!(count(h), before);
        // О панике уже сказано, указатель клавишей не считается: паника нового не публикует.
        h.panic_at(ComponentId::Layout, ComponentCall::Paint, 0);
        let tab = h.tab("a.rs");
        h.exec.move_pointer(tab);
        h.assert_panicked();
        assert_eq!(count(h), before);
    });
}

#[test]
fn panic_of_the_popup_is_a_refusal_for_the_asker() {
    let fell = panic_at_every_point(
        ComponentId::Popup,
        ComponentCall::Handle,
        (edited, |h| h.quit()),
        |h, name| {
            h.settle();
            assert!(!h.popup(AreaId::Modal) && !h.exec.should_close(), "{name}");
            assert_consistent(h, "xalpha\n");
            h.quit();
            assert!(h.popup(AreaId::Modal), "следующее окошко открывается");
        },
    );
    assert!(fell > 0);
}

/// Вопрос задан, но службе ещё не доставлен: спросивший запаниковал на виде, который
/// сам же изменил.
#[test]
fn question_of_the_panicked_asker_does_not_reach_the_service() {
    in_both_orders(FILES, |h| {
        text(h);
        h.panic_at(ComponentId::ObserverProbe, ComponentCall::ComputeView, 0);
        h.exec.send(ObserverProbeMsg::AskQuestion);
        h.assert_panicked();
        assert!(!h.popup(AreaId::Modal));
        h.exec.send(ObserverProbeMsg::AskQuestion);
        assert!(h.popup(AreaId::Modal), "без паники окошко открыто");
        h.key("Enter");
    });
}

#[test]
fn reset_of_the_asker_takes_its_question_off() {
    in_both_orders(FILES, |h| {
        asked(h);
        h.panic_at(ComponentId::UnsavedChanges, ComponentCall::OnEvent, 0);
        h.key("Left");
        h.assert_panicked();
        assert!(!h.popup(AreaId::Modal));
        assert_consistent(h, "xalpha\n");
    });
}

#[test]
fn disk_questions_outlive_the_reset_of_disk_and_of_popup() {
    in_both_orders(FILES, |h| {
        for name in ["c.rs", "b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
        }
        for name in ["a.rs", "b.rs", "c.rs"] {
            h.change_on_disk(name, "с диска");
        }
        assert_eq!(h.questions(), 3);
        h.panic_at(ComponentId::Disk, ComponentCall::Handle, 0);
        h.change_on_disk("a.rs", "с диска 2");
        h.assert_panicked();
        assert_eq!(h.questions(), 3);
        assert!(h.visible(&h.question("a.rs")));
        h.panic_at(ComponentId::Popup, ComponentCall::Input, 0);
        h.key("Left");
        h.assert_panicked();
        assert_eq!(h.questions(), 3);
        assert!(h.visible(&h.question("a.rs")));
        enter(h);
        assert_eq!((h.questions(), h.text("a.rs")), (2, "с диска 2".into()));
    });
}

#[test]
fn watch_survives_the_reset_and_lost_changes_are_checked() {
    let foreign: fn(&mut Harness) = |h| h.change_on_disk("a.rs", "один\n");
    let fell = panic_at_every_point(
        ComponentId::Disk,
        ComponentCall::Handle,
        (text, foreign),
        |h, name| {
            // Доставка прервана паникой вместе с начатой проверкой файлов:
            // полная проверка - по сроку.
            h.wait(0);
            h.settle();
            assert_eq!(h.text("a.rs"), "один\n", "{name}");
            h.change_on_disk("a.rs", "два\n");
            assert_eq!(h.text("a.rs"), "два\n", "{name}");
        },
    );
    assert!(fell > 0);
}

#[test]
fn servers_reset_stops_the_process_and_opens_the_texts_anew() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        assert_eq!(h.server_start_count(), 1);
        h.panic_at(ComponentId::Servers, ComponentCall::Changed, 0);
        h.key("x");
        h.assert_panicked();
        h.settle();
        assert_eq!((h.server_start_count(), h.servers().len()), (2, 1));
        h.point("b.rs", 0, 1);
        h.settle();
        assert!(h.hint().unwrap().starts_with("xbeta"));
    });
}

/// Слежка начата, а её значение до поля не дошло: система о ней не знает.
#[test]
fn watch_ordered_and_not_retained_is_never_opened() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(FILES, reversed);
        h.panic_at(ComponentId::Disk, ComponentCall::Subscribed, 0);
        h.exec.start();
        h.assert_panicked();
        h.settle();
        h.check();
        assert_eq!(h.watches_opened_total(), 1);
    }
}

/// Слежка начата и записана в поле, а доставка прервана паникой до, между и после.
#[test]
fn watch_ordered_by_a_panicked_delivery_is_opened_once() {
    for reversed in [false, true] {
        let mut step = 0;
        loop {
            let mut h = Harness::not_started(FILES, reversed);
            h.panic_at(ComponentId::Disk, ComponentCall::Changed, step);
            h.exec.start();
            if panic_injection::pending().is_some() {
                panic_injection::inject(None);
                break;
            }
            h.settle();
            h.check();
            text(&mut h);
            h.change_on_disk("a.rs", "один\n");
            assert_eq!(h.text("a.rs"), "один\n", "точка {step}");
            assert_eq!(
                h.watches_opened_total(),
                1,
                "край не знал о заказанной и брошенной"
            );
            step += 1;
        }
        assert!(step > 3, "{step}");
    }
}

/// Полная проверка файлов на диске `check_editor_works` требует ровно одну слежку - за нынешним корнем.
#[test]
fn changed_root_moves_the_watch_wherever_disk_panics() {
    assert!(
        panic_at_every_point(
            ComponentId::Disk,
            ComponentCall::Changed,
            (text, other_project),
            check_editor_works
        ) > 3
    );
}

#[test]
fn tabs_follow_the_texts_wherever_panes_panics() {
    for at in [ComponentCall::Handle, ComponentCall::Changed] {
        let close: fn(&mut Harness) = |h| {
            h.close("b.rs");
            h.settle();
        };
        for way in [
            (nothing as fn(&mut Harness), opening as fn(&mut Harness)),
            (two_sides, close),
        ] {
            let fell = panic_at_every_point(ComponentId::Panes, at, way, |h, name| {
                h.check();
                check_editor_works(h, name);
            });
            assert!(fell > 0 || at == ComponentCall::Handle);
        }
    }
}

/// Закрыты сразу два текста под вопросом: вторая половина доставки не потеряна.
#[test]
fn question_of_a_closed_file_does_not_return_with_it() {
    fn two_held(h: &mut Harness) {
        for name in ["b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
            h.change_on_disk(name, "с диска\n");
        }
        assert_eq!(h.questions(), 2);
    }
    let close: fn(&mut Harness) = |h| {
        let paths = ["a.rs", "b.rs"].map(|name| h.path(name)).into();
        h.exec.send(TextsMsg::CloseDiscarding { paths });
    };
    let fell = panic_at_every_point(
        ComponentId::Disk,
        ComponentCall::Changed,
        (two_held, close),
        |h, name| {
            h.settle();
            h.wait(1000);
            h.settle();
            for file in ["a.rs", "b.rs"] {
                h.open(file, false);
                assert_eq!((h.questions(), h.dirty(file)), (0, false), "{name}");
            }
        },
    );
    assert!(fell > 8, "{fell}");
}

/// Вопрос отменён, а перечитывание пропало вместе с доставкой.
#[test]
fn file_taken_from_disk_is_taken_or_asked_about_again() {
    let fell = panic_at_every_point(
        ComponentId::Disk,
        ComponentCall::Handle,
        (held, enter),
        |h, name| {
            h.settle();
            h.wait(0);
            h.settle();
            let taken = h.text("a.rs") == "с диска\n";
            assert_eq!(h.questions(), usize::from(!taken), "{name}");
        },
    );
    assert!(fell > 2, "{fell}");
}

/// Текст отправлен, вопрос передан, - и между ними.
#[test]
fn question_to_the_panicked_servers_is_refused_and_the_process_is_one() {
    fn asking(h: &mut Harness) {
        text(h);
        h.exec.send(ObserverProbeMsg::AskOnEdit(QuestionKind::Hover(
            TextPosition { line: 0, column: 0 },
        )));
    }
    let fell = panic_at_every_point(
        ComponentId::Servers,
        ComponentCall::Handle,
        (asking, letter),
        |h, name| {
            h.settle();
            assert_eq!(
                h.see::<ObserverLog>(&()).unwrap().answers.len(),
                1,
                "{name}"
            );
            assert_eq!(h.servers(), [Language::Rust], "{name}");
            h.point("a.rs", 0, 0);
            h.settle();
            assert!(h.hint().unwrap().starts_with("xalpha"), "{name}");
        },
    );
    assert!(fell > 3, "{fell}");
}

/// "Читаю" записано, а чтение пропало.
#[test]
fn file_is_opened_again_after_the_panicked_opening() {
    let ask: fn(&mut Harness) = |h| h.ask_open("a.rs", false);
    let fell = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Handle,
        (nothing, ask),
        |h, name| {
            h.settle();
            h.ask_open("a.rs", false);
            h.settle();
            assert_eq!(h.text("a.rs"), "alpha\n", "{name}");
        },
    );
    assert!(fell > 1, "{fell}");
}

/// Прерванную доставку возвращают сброшенному, и он снова паникует на ней.
#[test]
fn second_panic_in_a_row_is_survived() {
    in_both_orders(FILES, |h| {
        text(h);
        h.ask_open("b.rs", false);
        let read = h.run_works();
        panic_injection::inject(Some(InjectedPanic {
            component: ComponentId::Panes,
            method: ComponentCall::Changed,
            call_number: 0,
            checkpoint: 0,
            times: 2,
        }));
        h.finish(read);
        h.assert_panicked();
        h.settle();
        assert!(!h.exec.should_close());
        let before = h.text("a.rs");
        h.key("z");
        assert_eq!(h.text("a.rs"), before, "клавиши у b.rs");
    });
}

/// Счёт паник общий: `MAX_PANICS` за `PANIC_WINDOW` - выход, чьи бы они ни были.
#[test]
fn third_panic_of_anyone_is_the_exit() {
    for (pause, exits) in [(Duration::ZERO, true), (PANIC_WINDOW / 2, false)] {
        in_both_orders(FILES, |h| {
            text(h);
            for component in [
                ComponentId::Search,
                ComponentId::Hints,
                ComponentId::Servers,
            ] {
                assert!(!h.exec.should_close());
                h.advance_and_wake(pause);
                h.panic_at(component, ComponentCall::OnEvent, 0);
                h.key("Left");
                h.assert_panicked();
            }
            h.settle();
            assert_eq!(h.exec.should_close(), exits);
        });
    }
}

#[test]
fn press_works_after_the_owner_of_the_window_panicked() {
    in_both_orders(FILES, |h| {
        asked(h);
        h.panic_at(ComponentId::Popup, ComponentCall::Paint, 0);
        h.key("Right");
        h.assert_panicked();
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
        h.click_at(h.at(&h.text_area("a.rs"), 0, 2), Button::Left);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().position.column, 2);
    });
}

/// Сброс `Disk` выбросил итог записи, а файл ею уже сменён.
#[test]
fn own_write_lost_with_the_reset_is_not_a_foreign_change() {
    in_both_orders(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let written = h.run_works();
        h.panic_at(ComponentId::Disk, ComponentCall::OnEvent, 0);
        h.key("Down");
        h.assert_panicked();
        h.finish(written);
        h.wait(0);
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.questions(), 0, "спрошено о своей записи");
    });
}
