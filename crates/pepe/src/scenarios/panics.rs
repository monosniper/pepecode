//! Паника в каждой точке каждого вызова кода компонента: редактор после неё работает, а текст,
//! вопросы и слежка за диском не теряются.

use pepe_ui::{draw::parts::Tone, text::UiText};
use std::{collections::BTreeMap, time::Duration};

use pepe_core::{FileEncoding, TextPosition};
use pepe_lib::{config::settings::Check, diag::checks::EDIT_PAUSE};

use super::{
    completion, file_outline, formatting,
    harness::{CLOSE, Harness, editor_components, in_both_orders},
    hover,
    probes::{ObserverLog, ObserverProbeMsg, TextPresence},
    symbol_rename, updates,
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    diffs::msg::{CompareRequest, ComparedSource, DiffsMsg, StartAt},
    exec::{
        ComponentCall, ComponentId, PANIC_WINDOW,
        input::Button,
        panic_injection::{self, InjectedPanic},
        view::{AreaId, Place, Point, Project},
    },
    layout::msg::LayoutMsg,
    requirements::msg::RequirementsMsg,
    search::view::{INPUT_LINE, Prompt},
    servers::{msg::QuestionKind, view::TYPING_DELAY},
    session::view::SAVE_INTERVAL,
    status::{
        msg::{Notice, Origin, StatusMsg},
        view::NOTICE_LIFETIME,
    },
    texts::{
        msg::{SavedTabs, TextsMsg},
        view::{Caret, Text, Viewport},
    },
    vcs::view::STATUS_DELAY,
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

/// Опубликованные виды согласованы с текстом `expected_text`, правка и отмена работают.
fn assert_consistent(h: &mut Harness, expected_text: &str) {
    let path = h.path("a.rs");
    assert_eq!(h.text("a.rs"), expected_text);
    let caret_line = h.see::<Caret>(&path).unwrap().position.line;
    assert!(caret_line < h.see::<Text>(&path).unwrap().snapshot.line_count());
    assert!(!h.see::<Viewport>(&path).unwrap().rows.is_empty());
    assert_eq!(h.focus(), h.text_area("a.rs"));
    // Щелчок завершает набор, и отмена убирает только следующую букву.
    h.click(&h.text_area("a.rs"), 0, 0);
    h.key("z");
    assert_ne!(h.text("a.rs"), expected_text);
    h.key("Ctrl+Z");
    assert_eq!(h.text("a.rs"), expected_text);
    let area = h.text_area("a.rs");
    assert_eq!(h.rows(&area)[0].1, expected_text.lines().next().unwrap());
}

/// Действия до подстроенной паники и действия, во время которых она случается.
pub type PanicCase = (fn(&mut Harness), fn(&mut Harness));

fn do_nothing(_: &mut Harness) {}

fn open_text(h: &mut Harness) {
    h.open("a.rs", false);
}

fn edit_text(h: &mut Harness) {
    open_text(h);
    h.key("x");
}

fn type_letter(h: &mut Harness) {
    h.key("x");
    h.settle();
}

/// Включает свою проверку файлов `.rs` и открывает `a.rs`.
fn open_with_check(h: &mut Harness) {
    h.configure(|settings| {
        settings.checks.push(Check {
            name: "lint".into(),
            command: "true".into(),
            extensions: vec!["rs".into()],
            enabled: true,
        });
    });
    open_text(h);
}

/// Набирает букву и ждёт паузы, после которой начинаются проверки.
fn type_and_pause(h: &mut Harness) {
    type_letter(h);
    h.advance_and_wake(EDIT_PAUSE);
}

fn ask_fixes(h: &mut Harness) {
    h.key("Alt+Enter");
    h.settle();
}

fn open_file(h: &mut Harness) {
    h.ask_open("a.rs", false);
    h.settle();
}

fn hover_title(h: &mut Harness) {
    for x in [5.0, 400.0] {
        h.exec.move_pointer(Point {
            x,
            y: super::harness::TITLE_BUTTON_Y,
        });
    }
}

fn resize_window(h: &mut Harness) {
    h.resize(600.0, 300.0);
}

fn use_search(h: &mut Harness) {
    for key in ["Ctrl+F", "a", "Backspace", "F3", "Ctrl+Shift+N", "b"] {
        h.key(key);
        h.work();
    }
    h.key("Esc");
    search_project(h);
    h.key("Esc");
}

fn search_project(h: &mut Harness) {
    h.grep("beta");
    h.work();
}

fn open_search_line(h: &mut Harness) {
    open_text(h);
    h.key("Ctrl+F");
}

/// Ставит указатель на строку поиска.
fn hover_search_line(h: &mut Harness) {
    h.exec.move_pointer(Point { x: 400.0, y: 106.0 });
}

fn cancel_quit(h: &mut Harness) {
    for key in [CLOSE, "Right", "Left", "Esc"] {
        h.act(key);
    }
}

fn quit_during_save(h: &mut Harness) {
    for key in ["Ctrl+S", CLOSE, "Down"] {
        h.act(key);
    }
}

fn ask_on_quit(h: &mut Harness) {
    edit_text(h);
    h.quit();
}

/// Ставит указатель на окошко посередине окна.
fn hover_modal(h: &mut Harness) {
    h.exec.move_pointer(Point { x: 400.0, y: 201.0 });
}

fn save_file(h: &mut Harness) {
    h.key("Ctrl+S");
    h.settle();
}

fn change_file(h: &mut Harness) {
    h.change_on_disk("a.rs", "с диска\n");
}

fn open_disk_question(h: &mut Harness) {
    edit_text(h);
    change_file(h);
}

fn press_enter(h: &mut Harness) {
    h.key("Enter");
    h.settle();
}

fn hover_word(h: &mut Harness) {
    h.point("a.rs", 0, 0);
    h.settle();
}

/// Нажимает Ctrl+B там, где определения нет: у курсора появляется подсказка.
fn find_no_definition(h: &mut Harness) {
    h.key("Ctrl+B");
    h.settle();
}

/// Ждёт, пока подсказка о переходе исчезнет по сроку.
fn wait_out_nav_hint(h: &mut Harness) {
    find_no_definition(h);
    h.wait(2000);
}

fn open_with_hint(h: &mut Harness) {
    open_text(h);
    hover_word(h);
}

/// Уводит указатель со слова на подсказку под ним.
fn hover_hint(h: &mut Harness) {
    let word_start = h.at(&h.text_area("a.rs"), 0, 0);
    h.exec.move_pointer(Point {
        y: word_start.y + super::harness::ROW_HEIGHT,
        ..word_start
    });
    h.settle();
}

fn wait_typing_pause(h: &mut Harness) {
    h.advance_and_wake(TYPING_DELAY);
    h.settle();
}

fn toggle_language_twice(h: &mut Harness) {
    for _ in 0..2 {
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        h.settle();
    }
}

/// Сбрасывает `Disk` паникой: проверка файлов на диске ждёт своего срока.
fn reset_disk(h: &mut Harness) {
    open_text(h);
    h.panic_at(ComponentId::Disk, ComponentCall::OnEvent, 0);
    h.key("Down");
    h.assert_panicked();
}

fn switch_project(h: &mut Harness) {
    let root = h.path("другой");
    std::fs::create_dir_all(&root).unwrap();
    h.exec.set_project(root);
}

/// Делает из проекта репозиторий git, о котором редактор ещё не знает.
fn init_repository(h: &mut Harness) {
    open_text(h);
    for arguments in [
        &["init", "-q", "-b", "trunk"][..],
        &["add", "-A"],
        &["commit", "-qm", "н"],
    ] {
        super::vcs::git(h, arguments);
    }
}

/// Возвращается в окно: редактор находит репозиторий.
/// Правит файл репозитория и открывает вкладку "Изменения".
fn open_changes(h: &mut Harness) {
    std::fs::write(h.path("a.rs"), "// правка\n").unwrap();
    h.return_to_window();
    h.advance_and_wake(STATUS_DELAY);
    h.settle();
    h.key("Ctrl+K");
    h.settle();
}

/// Открывает вкладку "Сравнение".
fn open_comparison(h: &mut Harness) {
    open_changes(h);
    h.key("Ctrl+K");
    h.exec.send(DiffsMsg::Compare(CompareRequest {
        source: ComparedSource::WorkingCopy,
        file: None,
        start_at: StartAt::First,
        keeps_focus: false,
    }));
    h.settle();
}

/// Начинает слияние с конфликтом и открывает окно "Слияние".
fn open_merge(h: &mut Harness) {
    let commit = |h: &Harness, text: &str| {
        std::fs::write(h.path("a.rs"), text).unwrap();
        super::vcs::git(h, &["commit", "-qam", "к"]);
    };
    super::vcs::git(h, &["checkout", "-q", "-b", "их"]);
    commit(h, "// их\n");
    super::vcs::git(h, &["checkout", "-q", "trunk"]);
    commit(h, "// своё\n");
    super::vcs::git_refused(h, &["merge", "-q", "их"]);
    h.return_to_window();
    h.advance_and_wake(STATUS_DELAY);
    h.settle();
    h.exec.send(DiffsMsg::Merge(None));
    h.settle();
}

/// Открывает окошко изменения.
fn open_change_card(h: &mut Harness) {
    open_changes(h);
    h.key("Ctrl+K");
    h.open("a.rs", false);
    h.key("F7");
    h.settle();
}

fn focus_window(h: &mut Harness) {
    h.return_to_window();
    h.settle();
}

fn open_repository(h: &mut Harness) {
    init_repository(h);
    focus_window(h);
}

fn open_two_panes(h: &mut Harness) {
    h.open("a.rs", false);
    h.open("b.rs", true);
}

fn focus_left_pane(h: &mut Harness) {
    h.click(&h.text_area("a.rs"), 0, 0);
}

fn toggle_panel(h: &mut Harness) {
    for msg in [LayoutMsg::TogglePanel, LayoutMsg::ExpandPanel] {
        h.exec.send(msg);
    }
}

fn go_back_and_forward(h: &mut Harness) {
    for key in ["Alt+Left", "Alt+Right"] {
        h.key(key);
    }
}

/// Перетаскивает вкладку правой панели в левую.
fn drag_tab(h: &mut Harness) {
    focus_left_pane(h);
    let (from, to) = (h.tab("b.rs"), h.tab("a.rs"));
    h.exec.press(from, Button::Left);
    h.exec.move_pointer(to);
    h.exec.release(to, Button::Left);
}

fn open_and_drag_tab(h: &mut Harness) {
    open_two_panes(h);
    drag_tab(h);
}

fn close_saving(h: &mut Harness) {
    for key in ["Ctrl+W", "Enter"] {
        h.key(key);
        h.settle();
    }
}

/// Закрывает вкладку без сохранения.
fn close_discarding(h: &mut Harness) {
    for key in ["Ctrl+W", "Right", "Enter"] {
        h.key(key);
    }
    h.settle();
}

/// Запись отказала, и в строке статуса стоит другое сообщение.
fn fail_write(h: &mut Harness) {
    edit_text(h);
    h.no_writes(true);
    h.key("Ctrl+S");
    h.settle();
    h.no_writes(false);
    h.tell(Tone::Plain, "сказано");
}

fn show_error(h: &mut Harness) {
    h.tell(Tone::Error, "отказ");
}

/// Показывает сообщение, которое гаснет само.
fn tell_something(h: &mut Harness) {
    let origin = Origin::new(ComponentId::Status, UiText::Settings);
    let notice = Notice::new(origin, Tone::Plain, UiText::NothingToUndo);
    h.exec.send(StatusMsg::Notify(notice));
}

/// Двигает указатель в строку статуса и нажимает в ней.
fn click_status(h: &mut Harness) {
    let point = Point {
        x: 20.0,
        y: super::harness::HEIGHT - 10.0,
    };
    h.exec.move_pointer(point);
    h.click_at(point, Button::Left);
}

/// Проверяет окружение заново, когда одной программы не хватает.
fn recheck_environment(h: &mut Harness) {
    h.set_missing_programs(&["ffmpeg"]);
    h.exec.send(RequirementsMsg::Recheck);
    h.settle();
}

/// Меняет в настройках имя сервера: окружение проверяется для новых команд.
fn rename_server(h: &mut Harness) {
    h.configure(|settings| settings.servers[Language::Python.module()].name = "свой".into());
}

/// Отдаёт фокус дереву и возвращает его тексту.
fn visit_tree(h: &mut Harness) {
    for key in ["Alt+1", "Down", "Esc"] {
        h.key(key);
    }
    h.settle();
}

/// Переименовывает открытый `b.rs` в дереве.
fn rename_in_tree(h: &mut Harness) {
    h.key("Alt+1");
    let row_point = h.row("b.rs");
    h.exec.move_pointer(row_point);
    h.exec.press(row_point, Button::Right);
    for key in ["Esc", "Shift+F6", "d", "Enter"] {
        h.key(key);
        h.settle();
    }
}

/// Открывает поле имени и нажимает в нём.
fn open_name_field(h: &mut Harness) {
    h.key("Alt+1");
    let row_point = h.row("b.rs");
    h.exec.move_pointer(row_point);
    h.exec.press(row_point, Button::Right);
    for key in ["Esc", "Shift+F6"] {
        h.key(key);
    }
    h.click_at(row_point, Button::Left);
}

fn create_folder(h: &mut Harness) {
    open_text(h);
    std::fs::create_dir_all(h.path("директория")).unwrap();
    h.watched(&["директория"]);
    h.settle();
}

/// Держит файл над свёрнутой директорией, пока она не раскроется, и отпускает в неё.
fn drag_into_folder(h: &mut Harness) {
    let folder_point = h.row("директория");
    h.exec.press(h.row("c.rs"), Button::Left);
    h.exec.move_pointer(folder_point);
    h.wait(700);
    h.settle();
    h.exec.release(folder_point, Button::Left);
    h.settle();
}

/// Открывает картинку.
fn open_picture(h: &mut Harness) {
    std::fs::write(h.path("a.png"), super::viewers::PNG).unwrap();
    h.open("a.png", false);
    h.settle();
}

/// Открывает видео, кадр которого даёт поддельный ffmpeg.
fn open_video(h: &mut Harness) {
    std::fs::write(h.path("clip.mp4"), "кадр").unwrap();
    h.open("clip.mp4", false);
    h.settle();
}

/// Открывает Markdown и ждёт разбора для предпросмотра.
fn open_markdown(h: &mut Harness) {
    std::fs::write(h.path("a.md"), "# Заголовок\n\nтекст\n").unwrap();
    h.open("a.md", false);
    h.settle();
}

/// Нажимает в текст предпросмотра.
fn click_preview(h: &mut Harness) {
    let area = crate::preview::view::preview_area(h.path("a.md"));
    let heading_point = h.label(&area, "Заголовок");
    h.click_at(heading_point, Button::Left);
    h.settle();
}

/// Действия, которые доводят компонент до вызова `call`, либо причина, по которой такого вызова не
/// бывает.
fn panic_case(component: ComponentId, call: ComponentCall) -> Result<PanicCase, &'static str> {
    const NO_AREA: &str = "областей нет";
    const NO_DEADLINE: &str = "по сроку делать нечего: своего нет или он только кадр";
    const NO_WATCH: &str = "ни за чем не следит";

    Ok(match (component, call) {
        // Событие получают все компоненты, и о сроке спрашивают каждого.
        (_, ComponentCall::OnEvent) => (edit_text, save_file),
        (_, ComponentCall::NextDeadline) => (open_text, type_letter),

        (
            ComponentId::Updates,
            ComponentCall::Handle | ComponentCall::ComputeView | ComponentCall::Subscribed,
        ) => (open_text, updates::start_and_update),
        (ComponentId::Updates, ComponentCall::Changed) => (
            updates::start_with_a_new_version,
            updates::switch_own_checks_twice,
        ),
        (ComponentId::Updates, ComponentCall::Deadline) => {
            (updates::start_with_a_new_version, updates::wait_a_day)
        }
        (ComponentId::Updates, ComponentCall::Input | ComponentCall::HitTest) => (
            updates::start_with_a_new_version,
            updates::postpone_and_show,
        ),
        (ComponentId::Updates, ComponentCall::Paint) => {
            (open_text, updates::start_with_a_new_version)
        }
        (ComponentId::Layout, ComponentCall::Handle) => (open_text, toggle_panel),
        (
            ComponentId::Files | ComponentId::FileOps,
            ComponentCall::Handle | ComponentCall::Input,
        ) => (open_two_panes, rename_in_tree),
        (ComponentId::FileOps, ComponentCall::ComputeView | ComponentCall::Paint) => {
            (open_two_panes, rename_in_tree)
        }
        (ComponentId::FileOps, ComponentCall::HitTest) => (open_text, open_name_field),
        (ComponentId::Files, ComponentCall::HitTest) => (open_two_panes, rename_in_tree),
        (
            ComponentId::Files,
            ComponentCall::Changed | ComponentCall::ComputeView | ComponentCall::Paint,
        ) => (open_text, visit_tree),
        (ComponentId::Files, ComponentCall::Deadline) => (create_folder, drag_into_folder),
        (ComponentId::History, ComponentCall::Handle) => (open_two_panes, go_back_and_forward),
        (ComponentId::Config, ComponentCall::Handle) => (open_text, toggle_language_twice),
        (ComponentId::Panes | ComponentId::Texts, ComponentCall::Handle) => (do_nothing, open_file),
        (ComponentId::Disk, ComponentCall::Handle) => (edit_text, save_file),
        (ComponentId::Highlighting, ComponentCall::Handle) => (open_text, type_letter),
        (ComponentId::Requirements, ComponentCall::Handle) => (do_nothing, recheck_environment),
        (ComponentId::Servers | ComponentId::Hints, ComponentCall::Handle) => {
            (edit_text, hover_word)
        }
        (ComponentId::Search, ComponentCall::Handle) => (open_text, use_search),
        (ComponentId::Popup, ComponentCall::Handle) => (edit_text, cancel_quit),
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
        (ComponentId::Formatting, ComponentCall::Handle) => (open_text, formatting::format_shown),
        (ComponentId::Formatting, ComponentCall::Changed) => (do_nothing, open_file),
        (
            ComponentId::Formatting,
            ComponentCall::ComputeView
            | ComponentCall::Paint
            | ComponentCall::HitTest
            | ComponentCall::Input,
        ) => return Err(NO_AREA),
        (ComponentId::Formatting, ComponentCall::Deadline) => (
            formatting::save_with_silent_server,
            formatting::wait_for_the_save,
        ),
        (ComponentId::UnsavedChanges, ComponentCall::Handle) => (edit_text, close_saving),
        (ComponentId::Status, ComponentCall::Handle) => (fail_write, show_error),
        (
            ComponentId::Viewers,
            ComponentCall::Handle | ComponentCall::Changed | ComponentCall::ComputeView,
        ) => (do_nothing, open_video),
        (ComponentId::Viewers, ComponentCall::Input | ComponentCall::Paint) => {
            (open_picture, |h| h.key("Equal"))
        }
        (ComponentId::Viewers, ComponentCall::HitTest) => (open_picture, |h| {
            h.exec.move_pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (ComponentId::Preview, ComponentCall::Handle) => (open_markdown, |h| h.key("Ctrl+Shift+V")),
        (
            ComponentId::Preview,
            ComponentCall::Changed | ComponentCall::ComputeView | ComponentCall::Paint,
        ) => (open_markdown, type_letter),
        (ComponentId::Preview, ComponentCall::Input) => (open_markdown, click_preview),
        (ComponentId::Preview, ComponentCall::HitTest) => (open_markdown, |h| {
            let area = crate::preview::view::preview_area(h.path("a.md"));
            let point = h.label(&area, "текст");
            h.exec.move_pointer(point);
            h.settle();
        }),
        (ComponentId::Viewers, ComponentCall::Deadline) => {
            return Err("срок кадра и плавной прокрутки - только кадры, доставки у него нет");
        }
        (
            ComponentId::Vcs,
            ComponentCall::Handle | ComponentCall::ComputeView | ComponentCall::Subscribed,
        ) => (init_repository, focus_window),
        (ComponentId::Vcs, ComponentCall::Changed) => (do_nothing, open_file),
        (ComponentId::Vcs, ComponentCall::Deadline) => (open_repository, |h| {
            h.return_to_window();
            h.advance_and_wake(STATUS_DELAY);
        }),
        (ComponentId::Vcs, ComponentCall::Paint) => (open_repository, |h| {
            h.open("a.rs", false);
            h.key("Ctrl+Alt+A");
            h.settle();
        }),
        (ComponentId::Vcs, ComponentCall::Input | ComponentCall::HitTest) => {
            return Err("колонка авторов ввода не берёт");
        }
        (ComponentId::Changes, ComponentCall::Handle | ComponentCall::ComputeView) => {
            (open_repository, open_changes)
        }
        (ComponentId::Changes, ComponentCall::Paint) => (open_repository, open_change_card),
        (ComponentId::Changes, ComponentCall::Changed) => (init_repository, focus_window),
        (ComponentId::Changes, ComponentCall::Input) => (
            |h| {
                open_repository(h);
                open_changes(h);
            },
            |h| h.type_in("правка"),
        ),
        (ComponentId::Changes, ComponentCall::HitTest) => (
            |h| {
                open_repository(h);
                open_changes(h);
            },
            |h| {
                let tab = crate::files::view::panel_list_area(ComponentId::Changes);
                let point = h.label(&tab, "a.rs");
                h.exec.move_pointer(point);
                h.settle();
            },
        ),
        (ComponentId::Diffs, ComponentCall::Handle | ComponentCall::Paint) => {
            (open_repository, open_comparison)
        }
        (ComponentId::Diffs, ComponentCall::ComputeView) => (open_repository, open_merge),
        (ComponentId::Diffs, ComponentCall::Changed) => (open_repository, open_changes),
        (ComponentId::Diffs, ComponentCall::Input) => (
            |h| {
                open_repository(h);
                open_comparison(h);
            },
            |h| h.key("F7"),
        ),
        (ComponentId::Diffs, ComponentCall::HitTest) => (
            |h| {
                open_repository(h);
                open_comparison(h);
            },
            |h| h.exec.move_pointer(Point { x: 500.0, y: 200.0 }),
        ),
        (ComponentId::Diag, ComponentCall::Handle) => (open_text, ask_fixes),
        (ComponentId::Nav, ComponentCall::Handle) => (open_text, find_no_definition),
        (ComponentId::Nav, ComponentCall::Changed) => (do_nothing, open_file),
        (ComponentId::Nav, ComponentCall::Input | ComponentCall::HitTest) => {
            return Err("подсказка о переходе указателя не берёт");
        }
        (ComponentId::Nav, ComponentCall::Deadline) => (open_text, wait_out_nav_hint),
        (ComponentId::Nav, ComponentCall::ComputeView | ComponentCall::Paint) => {
            (open_text, find_no_definition)
        }
        (ComponentId::Layout | ComponentId::FileOps, ComponentCall::Changed) => {
            return Err(NO_WATCH);
        }
        (ComponentId::UnsavedChanges, ComponentCall::Changed) => (edit_text, close_saving),
        (ComponentId::Search, ComponentCall::Changed) => (open_text, use_search),
        (
            ComponentId::Config
            | ComponentId::Panes
            | ComponentId::Texts
            | ComponentId::Servers
            | ComponentId::Highlighting
            | ComponentId::Status
            | ComponentId::Diag,
            ComponentCall::Changed,
        ) => (do_nothing, open_file),
        (ComponentId::Requirements, ComponentCall::Changed) => (open_text, rename_server),
        (ComponentId::Disk, ComponentCall::Changed) => (open_disk_question, close_discarding),
        (ComponentId::History, ComponentCall::Changed) => (open_two_panes, switch_project),
        (ComponentId::Hints, ComponentCall::Changed) => (open_with_hint, type_letter),
        (ComponentId::Popup, ComponentCall::Changed) => (edit_text, change_file),

        (
            ComponentId::Config
            | ComponentId::Requirements
            | ComponentId::Servers
            | ComponentId::UnsavedChanges
            | ComponentId::Highlighting
            | ComponentId::History
            | ComponentId::Diag
            | ComponentId::FileOutline,
            ComponentCall::Input,
        ) => {
            return Err(NO_AREA);
        }
        (ComponentId::Layout, ComponentCall::Input) => (open_text, hover_title),
        (ComponentId::Status, ComponentCall::Input | ComponentCall::HitTest) => {
            (fail_write, click_status)
        }
        (ComponentId::Status, ComponentCall::ComputeView | ComponentCall::Paint) => {
            (fail_write, show_error)
        }
        (ComponentId::Panes, ComponentCall::Input) => (open_two_panes, drag_tab),
        (ComponentId::Texts, ComponentCall::Input) => (open_text, type_letter),
        (ComponentId::Disk, ComponentCall::Input) => (open_disk_question, press_enter),
        (ComponentId::Hints, ComponentCall::Input) => (open_with_hint, hover_hint),
        (ComponentId::Search, ComponentCall::Input) => (open_text, use_search),
        (ComponentId::Popup, ComponentCall::Input) => (edit_text, cancel_quit),

        (ComponentId::Disk, ComponentCall::Deadline) => (reset_disk, wait_typing_pause),
        (ComponentId::Session, ComponentCall::Deadline) => (open_text, |h| {
            h.key("x");
            h.advance_and_wake(SAVE_INTERVAL);
        }),
        (ComponentId::Servers, ComponentCall::Deadline) => (edit_text, wait_typing_pause),
        (ComponentId::Diag, ComponentCall::Deadline) => (open_with_check, type_and_pause),
        (ComponentId::Search, ComponentCall::Deadline) => (open_text, search_project),
        (ComponentId::Hints, ComponentCall::Deadline) => (
            hover::answer_empty_once,
            hover::wait_for_the_repeated_question,
        ),
        (ComponentId::Panes, ComponentCall::Deadline) => (open_and_drag_tab, |h| h.wait(1000)),
        (ComponentId::Texts, ComponentCall::Deadline) => {
            return Err("срок доезда - только кадры: он всегда впереди, доставки у него нет");
        }
        (ComponentId::Status, ComponentCall::Deadline) => {
            (tell_something, |h| h.advance_and_wake(NOTICE_LIFETIME))
        }
        (
            ComponentId::Changes
            | ComponentId::Completion
            | ComponentId::Config
            | ComponentId::Diffs
            | ComponentId::FileOps
            | ComponentId::FileOutline
            | ComponentId::Highlighting
            | ComponentId::History
            | ComponentId::Layout
            | ComponentId::Popup
            | ComponentId::Preview
            | ComponentId::Requirements
            | ComponentId::SettingsScreen
            | ComponentId::SymbolRename
            | ComponentId::UnsavedChanges,
            ComponentCall::Deadline,
        ) => return Err(NO_DEADLINE),

        (ComponentId::History, ComponentCall::ComputeView) => return Err("видов нет"),
        (ComponentId::UnsavedChanges, ComponentCall::ComputeView) => (edit_text, quit_during_save),
        (ComponentId::Config, ComponentCall::ComputeView) => (open_text, toggle_language_twice),
        (ComponentId::Layout, ComponentCall::ComputeView) => (open_text, resize_window),
        (
            ComponentId::Panes
            | ComponentId::Texts
            | ComponentId::Servers
            | ComponentId::Highlighting
            | ComponentId::Diag,
            ComponentCall::ComputeView,
        ) => (do_nothing, open_file),
        (ComponentId::Disk, ComponentCall::ComputeView) => (edit_text, change_file),
        (ComponentId::Requirements, ComponentCall::ComputeView) => {
            (do_nothing, recheck_environment)
        }
        (ComponentId::Hints, ComponentCall::ComputeView) => (open_text, hover_word),
        (ComponentId::Search, ComponentCall::ComputeView) => (open_text, use_search),
        (ComponentId::Popup, ComponentCall::ComputeView) => (edit_text, cancel_quit),

        (
            ComponentId::Config
            | ComponentId::Disk
            | ComponentId::Requirements
            | ComponentId::Servers
            | ComponentId::UnsavedChanges
            | ComponentId::Highlighting
            | ComponentId::History
            | ComponentId::Diag
            | ComponentId::FileOutline,
            ComponentCall::HitTest | ComponentCall::Paint,
        ) => {
            return Err(NO_AREA);
        }
        (ComponentId::Layout, ComponentCall::HitTest) => (open_text, hover_title),
        (ComponentId::Panes, ComponentCall::HitTest) => (do_nothing, |h| {
            h.exec.move_pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (ComponentId::Texts, ComponentCall::HitTest) => (open_text, hover_word),
        (ComponentId::Hints, ComponentCall::HitTest) => (open_with_hint, hover_hint),
        (ComponentId::Search, ComponentCall::HitTest) => (open_search_line, hover_search_line),
        (ComponentId::Popup, ComponentCall::HitTest) => (ask_on_quit, hover_modal),
        (ComponentId::Layout | ComponentId::Panes | ComponentId::Texts, ComponentCall::Paint) => {
            (open_text, type_letter)
        }
        (ComponentId::Hints, ComponentCall::Paint) => (open_text, hover_word),
        (ComponentId::Search, ComponentCall::Paint) => (open_text, use_search),
        (ComponentId::Popup, ComponentCall::Paint) => (edit_text, cancel_quit),
        (ComponentId::Disk, ComponentCall::Subscribed) => (open_text, switch_project),
        (ComponentId::Servers, ComponentCall::Subscribed) => (do_nothing, open_file),
        (
            ComponentId::Changes
            | ComponentId::Completion
            | ComponentId::Config
            | ComponentId::Diag
            | ComponentId::Diffs
            | ComponentId::FileOps
            | ComponentId::FileOutline
            | ComponentId::Files
            | ComponentId::Formatting
            | ComponentId::Highlighting
            | ComponentId::Hints
            | ComponentId::History
            | ComponentId::Layout
            | ComponentId::Nav
            | ComponentId::Panes
            | ComponentId::Popup
            | ComponentId::Preview
            | ComponentId::Requirements
            | ComponentId::Search
            | ComponentId::Session
            | ComponentId::SettingsScreen
            | ComponentId::Status
            | ComponentId::SymbolRename
            | ComponentId::Texts
            | ComponentId::UnsavedChanges
            | ComponentId::Viewers,
            ComponentCall::Subscribed,
        ) => return Err("подписок нет"),
        (ComponentId::Session, ComponentCall::Handle) => (open_text, |h| {
            let root = h.path("другой");
            std::fs::create_dir_all(&root).unwrap();
            h.exec.send(crate::session::msg::SessionMsg::Open(root));
            h.settle();
        }),
        (ComponentId::Session, ComponentCall::Changed) => (open_two_panes, switch_project),
        (
            ComponentId::Session,
            ComponentCall::Input | ComponentCall::HitTest | ComponentCall::Paint,
        ) => {
            return Err("область - стартовый экран без проекта: его паники - в session.rs");
        }
        (ComponentId::Session, ComponentCall::ComputeView) => (open_text, |h| {
            h.key("End");
            h.close("a.rs");
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::Handle) => (open_text, open_settings),
        (ComponentId::SettingsScreen, ComponentCall::Changed) => (open_settings, |h| {
            h.resize(700.0, 380.0);
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::Input) => (open_settings, |h| {
            h.key("Down");
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::ComputeView) => (open_settings, |h| {
            h.key("Tab");
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::HitTest) => (open_settings, |h| {
            h.exec.move_pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (ComponentId::SettingsScreen, ComponentCall::Paint) => (open_settings, |h| {
            h.key("Down");
            h.settle();
        }),
        (
            ComponentId::SymbolRename,
            ComponentCall::Handle
            | ComponentCall::Input
            | ComponentCall::Changed
            | ComponentCall::ComputeView,
        ) => (symbol_rename::prepare_server, symbol_rename::type_name),
        (ComponentId::SymbolRename, ComponentCall::HitTest | ComponentCall::Paint) => {
            (symbol_rename::prepare_server, symbol_rename::hover_field)
        }
        (
            ComponentId::FileOutline,
            ComponentCall::Handle | ComponentCall::Changed | ComponentCall::ComputeView,
        ) => (do_nothing, |h| {
            open_text(h);
            file_outline::use_outline(h);
        }),
        (ComponentId::EchoProbe | ComponentId::ObserverProbe, _) => return Err("пробный"),
    })
}

/// Открывает экран настроек поверх текста.
fn open_settings(h: &mut Harness) {
    open_text(h);
    h.key("Ctrl+Comma");
    h.settle();
}

/// Редактор работает: виды согласованы, файл открывается, клавиши доходят до текста.
pub(super) fn check_editor_works(h: &mut Harness, case_name: &str) {
    h.settle();
    h.advance_and_wake(PANIC_WINDOW);
    h.check();
    assert!(!h.exec.should_close(), "{case_name}");
    for _ in 0..3 {
        h.key("Esc");
    }
    if h.questions() > 0 {
        h.open("a.rs", false);
        h.key("Enter");
        h.settle();
        assert_eq!(h.questions(), 0, "{case_name}");
    }
    h.open("a.rs", false);
    h.click(&h.text_area("a.rs"), 0, 0);
    assert_eq!(h.focus(), h.text_area("a.rs"), "{case_name}");
    let initial_text = h.text("a.rs");
    h.key("z");
    assert_eq!(h.text("a.rs"), format!("z{initial_text}"), "{case_name}");
    h.key("Ctrl+Z");
    assert_eq!(h.text("a.rs"), initial_text, "{case_name}");
    h.check();
}

/// Вызывает панику в каждой точке каждого вызова `call`, до которого доводит `panic_case`, и
/// проверяет редактор `check`. Возвращает, сколько паник случилось. Получатели и итоги работ идут
/// только в прямом порядке: точек много, а порядок проверяют сценарии с одной паникой.
pub fn panic_at_every_point(
    component: ComponentId,
    call: ComponentCall,
    panic_case: PanicCase,
    check: impl Fn(&mut Harness, &str),
) -> usize {
    panic_at_every_point_in(FILES, (component, call), panic_case, check)
}

/// То же в проекте из файлов `files`.
pub fn panic_at_every_point_in(
    files: &[(&str, &str)],
    (component, call): (ComponentId, ComponentCall),
    (setup, act): PanicCase,
    check: impl Fn(&mut Harness, &str),
) -> usize {
    let mut panic_count = 0;
    for call_number in 0.. {
        let mut checkpoint = 0;
        loop {
            pepe_core::local_revisions(1);
            let mut h = Harness::new(files, false);
            setup(&mut h);
            panic_injection::inject(Some(InjectedPanic {
                component,
                method: call,
                call_number,
                checkpoint,
                times: 1,
            }));
            act(&mut h);
            if panic_injection::pending().is_some() {
                panic_injection::inject(None);
                break;
            }
            check(
                &mut h,
                &format!("{component:?}.{call:?} вызов {call_number} точка {checkpoint}"),
            );
            (panic_count, checkpoint) = (panic_count + 1, checkpoint + 1);
        }
        if checkpoint == 0 {
            break;
        }
    }

    panic_count
}

/// Опубликованное, которое паника не вправе потерять: корень проекта, открытые тексты с их
/// кодировкой, переносом и отступом, места просмотра и предпросмотра.
fn kept_state(h: &Harness) -> BTreeMap<String, String> {
    let views = h.exec.views();
    let mut kept_entries = BTreeMap::from([(
        "корень".to_owned(),
        format!("{:?}", views.read::<Project>(&())),
    )]);
    for path in views.ids::<Text>() {
        let text = views.read::<Text>(path).expect("текст");
        let words = format!(
            "{:?} {:?} {:?} {}",
            text.snapshot.encoding(),
            text.wraps,
            text.indentation,
            text.temporary
        );
        kept_entries.insert(format!("текст {}", path.display()), words);
    }
    for id in views.ids::<Place>() {
        let is_side_place = matches!(id.area.area, AreaId::Viewer(_) | AreaId::Preview(_));
        if let Some(place) = views.read::<Place>(id).filter(|_| is_side_place) {
            kept_entries.insert(
                format!("место {:?}", id.area.area),
                format!("{:?}", place.rect),
            );
        }
    }

    kept_entries
}

/// Корень проекта без косой черты в конце.
fn root_text(h: &Harness) -> String {
    let path = h.path("");

    path.display().to_string().trim_end_matches('/').to_owned()
}

/// Опубликованное до действия и после него, если паники нет.
struct Expected {
    before: BTreeMap<String, String>,
    after: BTreeMap<String, String>,
    /// Каталог проекта: у каждого сценария он свой, и в сравнении его имя заменяется.
    root: String,
}

impl Expected {
    fn new((setup, act): PanicCase) -> Expected {
        pepe_core::local_revisions(1);
        let mut h = Harness::new(FILES, false);
        setup(&mut h);
        let before = kept_state(&h);
        act(&mut h);
        h.settle();

        Expected {
            before,
            after: kept_state(&h),
            root: root_text(&h),
        }
    }

    /// Каждое значение - либо как до действия, либо как после него. Лишнее не проверяется: без
    /// сброшенного поля или окошка остаток действия достаётся тому, что под ним.
    fn check(&self, h: &mut Harness, case_name: &str) {
        h.settle();
        let root = root_text(h);
        let kept_entries = kept_state(h).into_iter();
        let kept_entries: BTreeMap<String, String> = kept_entries
            .map(|(name, value)| {
                (
                    name.replace(&root, &self.root),
                    value.replace(&root, &self.root),
                )
            })
            .collect();
        let names = self.before.keys().chain(self.after.keys());
        for name in names {
            let value = kept_entries.get(name);
            assert!(
                value == self.before.get(name) || value == self.after.get(name),
                "{case_name}: {name}: {value:?}, было {:?}, без паники {:?}",
                self.before.get(name),
                self.after.get(name)
            );
        }
    }
}

fn every_owner_survives(call: ComponentCall) {
    for component in editor_components() {
        match panic_case(component, call) {
            Ok(case) => {
                let expected = Expected::new(case);
                let panic_count = panic_at_every_point(component, call, case, |h, case_name| {
                    expected.check(h, case_name);
                    check_editor_works(h, case_name);
                });
                println!("{component:?}.{call:?}: {panic_count}");
                assert!(
                    panic_count > 0,
                    "{component:?}.{call:?}: паника не случилась"
                );
            }
            Err(reason) => {
                for other_component in editor_components() {
                    let Ok((setup, act)) = panic_case(other_component, call) else {
                        continue;
                    };
                    let mut h = Harness::new(FILES, false);
                    setup(&mut h);
                    h.panic_at(component, call, 0);
                    act(&mut h);
                    assert!(
                        panic_injection::pending().is_some(),
                        "{component:?}.{call:?} бывает, а сказано: {reason}"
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
    let panic_count = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Input,
        (open_text, type_letter),
        |h, case_name| {
            let current_text = h.text("a.rs");
            assert!(
                ["alpha\n", "xalpha\n"].contains(&&*current_text),
                "{case_name}"
            );
            assert_consistent(h, &current_text);
            // Правка из прерванной доставки попала в историю отмены.
            h.key("Ctrl+Z");
            assert_eq!(
                (h.text("a.rs"), h.is_dirty("a.rs")),
                ("alpha\n".into(), false)
            );
        },
    );
    assert!(panic_count > 2, "{panic_count}");
}

/// Если паника случилась при построении вида, до сброса остаются прежние виды, и другие компоненты
/// не замечают, что вид исчезал.
#[test]
fn panic_in_a_view_keeps_the_former_until_the_reset_and_then_agrees() {
    fn watch_presence(h: &mut Harness) {
        open_text(h);
        h.key("Ctrl+F");
        h.focus_text_below("a.rs");
        h.exec
            .send(ObserverProbeMsg::WatchTextPresence(h.path("a.rs")));
        PRESENCE_VERSION.set(presence_version(h));
    }
    thread_local! {
        static PRESENCE_VERSION: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    }
    fn presence_version(h: &Harness) -> Option<u64> {
        h.exec.views().version::<TextPresence>(&h.path("a.rs"))
    }
    let mut h = Harness::new(FILES, false);
    watch_presence(&mut h);
    let initial_version = h.exec.views().version::<Text>(&h.path("a.rs"));
    h.key("x");
    assert_ne!(
        h.exec.views().version::<Text>(&h.path("a.rs")),
        initial_version
    );
    let panic_count = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::ComputeView,
        (watch_presence, |h| h.key("x")),
        |h, case_name| {
            assert_eq!(presence_version(h), PRESENCE_VERSION.get(), "{case_name}");
            assert!(h.see::<Prompt>(&()).is_some(), "остальные целы");
            h.key("Esc");
            assert_consistent(h, "xalpha\n");
        },
    );
    assert!(panic_count > 2, "{panic_count}");
}

#[test]
fn panic_in_hit_test_cancels_this_press_only() {
    in_both_orders(FILES, |h| {
        open_text(h);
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
        open_text(h);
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
        assert!(!h.is_visible(&INPUT_LINE));
        assert_consistent(h, "xalpha\n");
    });
}

/// Паника в рисовании не меняет опубликованного, но следующий кадр всё равно рисуется целиком.
#[test]
fn panic_in_paint_without_news_gives_a_whole_frame() {
    use crate::layout::view::{PANE_CORNERS, RESIZE_BORDER, TOOLTIP, WINDOW_BACKGROUND};
    in_both_orders(FILES, |h| {
        open_text(h);
        let draw_counts = |h: &Harness| {
            [WINDOW_BACKGROUND, RESIZE_BORDER, TOOLTIP, PANE_CORNERS]
                .map(|area| h.exec.drawn(&area).count())
        };
        let initial_counts = draw_counts(h);
        assert_ne!(initial_counts, [0; 4]);
        h.panic_at(ComponentId::Layout, ComponentCall::Paint, 0);
        h.key("Right");
        h.assert_panicked();
        assert_eq!(draw_counts(h), initial_counts);
        // Сообщение о панике уже показано, а клавиша не двигает указатель, поэтому вторая паника не
        // публикует ничего нового.
        h.panic_at(ComponentId::Layout, ComponentCall::Paint, 0);
        let tab = h.tab("a.rs");
        h.exec.move_pointer(tab);
        h.assert_panicked();
        assert_eq!(draw_counts(h), initial_counts);
    });
}

#[test]
fn panic_of_the_popup_is_a_refusal_for_the_asker() {
    let panic_count = panic_at_every_point(
        ComponentId::Popup,
        ComponentCall::Handle,
        (edit_text, |h| h.quit()),
        |h, case_name| {
            h.settle();
            assert!(
                !h.popup(AreaId::Modal) && !h.exec.should_close(),
                "{case_name}"
            );
            assert_consistent(h, "xalpha\n");
            h.quit();
            assert!(h.popup(AreaId::Modal), "следующее окошко открывается");
        },
    );
    assert!(panic_count > 0);
}

/// Компонент задал вопрос и запаниковал, пока строил вид после того же сообщения: вопрос ещё не
/// доставлен и до окошка не доходит.
#[test]
fn question_of_the_panicked_asker_does_not_reach_the_service() {
    in_both_orders(FILES, |h| {
        open_text(h);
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
        ask_on_quit(h);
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
        assert!(h.is_visible(&h.question("a.rs")));
        h.panic_at(ComponentId::Popup, ComponentCall::Input, 0);
        h.key("Left");
        h.assert_panicked();
        assert_eq!(h.questions(), 3);
        assert!(h.is_visible(&h.question("a.rs")));
        h.key("Left");
        press_enter(h);
        assert_eq!((h.questions(), h.text("a.rs")), (2, "с диска 2".into()));
    });
}

#[test]
fn watch_survives_the_reset_and_lost_changes_are_checked() {
    let change: fn(&mut Harness) = |h| h.change_on_disk("a.rs", "один\n");
    let panic_count = panic_at_every_point(
        ComponentId::Disk,
        ComponentCall::Handle,
        (open_text, change),
        |h, case_name| {
            // Паника прервала и начатую проверку файлов, поэтому полная проверка идёт по сроку.
            h.wait(0);
            h.settle();
            assert_eq!(h.text("a.rs"), "один\n", "{case_name}");
            h.change_on_disk("a.rs", "два\n");
            assert_eq!(h.text("a.rs"), "два\n", "{case_name}");
        },
    );
    assert!(panic_count > 0);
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

/// Каталоги, за которыми следят в только что открытом окне: проект и его настройки.
const WATCHED_DIR_COUNT: usize = 2;

/// Паника случилась, когда слежка за каталогом начата, но ещё не записана в поле `Disk`: система о
/// такой слежке не узнаёт.
#[test]
fn watch_ordered_and_not_retained_is_never_opened() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        h.panic_at(ComponentId::Disk, ComponentCall::Subscribed, 0);
        h.exec.start();
        h.assert_panicked();
        h.settle();
        h.check();
        assert_eq!(h.watches_opened_total(), WATCHED_DIR_COUNT);
    }
}

/// Паника прерывает доставку, которая начинает слежку, до, во время и после записи в поле: слежка
/// за каждым каталогом открывается ровно одна.
#[test]
fn watch_ordered_by_a_panicked_delivery_is_opened_once() {
    for is_order_reversed in [false, true] {
        let mut checkpoint = 0;
        loop {
            let mut h = Harness::not_started(FILES, is_order_reversed);
            h.panic_at(ComponentId::Disk, ComponentCall::Changed, checkpoint);
            h.exec.start();
            if panic_injection::pending().is_some() {
                panic_injection::inject(None);
                break;
            }
            h.settle();
            h.check();
            open_text(&mut h);
            h.change_on_disk("a.rs", "один\n");
            assert_eq!(h.text("a.rs"), "один\n", "точка {checkpoint}");
            assert_eq!(
                h.watches_opened_total(),
                WATCHED_DIR_COUNT,
                "край не знал о заказанной и брошенной"
            );
            checkpoint += 1;
        }
        assert!(checkpoint > 3, "{checkpoint}");
    }
}

/// `check_editor_works` проверяет, что слежка ровно одна и идёт за нынешним корнем.
#[test]
fn changed_root_moves_the_watch_wherever_disk_panics() {
    assert!(
        panic_at_every_point(
            ComponentId::Disk,
            ComponentCall::Changed,
            (open_text, switch_project),
            check_editor_works
        ) > 3
    );
}

#[test]
fn tabs_follow_the_texts_wherever_panes_panics() {
    for call in [ComponentCall::Handle, ComponentCall::Changed] {
        let close: fn(&mut Harness) = |h| {
            h.close("b.rs");
            h.settle();
        };
        for panic_case in [
            (
                do_nothing as fn(&mut Harness),
                open_file as fn(&mut Harness),
            ),
            (open_two_panes, close),
        ] {
            let panic_count =
                panic_at_every_point(ComponentId::Panes, call, panic_case, |h, case_name| {
                    h.check();
                    check_editor_works(h, case_name);
                });
            assert!(panic_count > 0 || call == ComponentCall::Handle);
        }
    }
}

/// Закрыты сразу два текста, о файлах которых есть вопросы: паника на первом не теряет закрытие
/// второго.
#[test]
fn question_of_a_closed_file_does_not_return_with_it() {
    fn open_two_questions(h: &mut Harness) {
        for name in ["b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
            h.change_on_disk(name, "с диска\n");
        }
        assert_eq!(h.questions(), 2);
    }
    let close_both: fn(&mut Harness) = |h| {
        let paths = ["a.rs", "b.rs"].map(|name| h.path(name)).into();
        h.exec.send(TextsMsg::CloseDiscarding { paths });
    };
    let panic_count = panic_at_every_point(
        ComponentId::Disk,
        ComponentCall::Changed,
        (open_two_questions, close_both),
        |h, case_name| {
            h.settle();
            h.wait(1000);
            h.settle();
            for name in ["a.rs", "b.rs"] {
                h.open(name, false);
                assert_eq!((h.questions(), h.is_dirty(name)), (0, false), "{case_name}");
            }
        },
    );
    assert!(panic_count > 4, "{panic_count}");
}

fn take_from_disk(h: &mut Harness) {
    h.key("Left");
    press_enter(h);
}

/// На вопрос ответили, но паника прервала перечитывание: файл либо перечитан, либо вопрос задан
/// снова.
#[test]
fn file_taken_from_disk_is_taken_or_asked_about_again() {
    let panic_count = panic_at_every_point(
        ComponentId::Disk,
        ComponentCall::Handle,
        (open_disk_question, take_from_disk),
        |h, case_name| {
            h.settle();
            h.wait(0);
            h.settle();
            let is_taken = h.text("a.rs") == "с диска\n";
            assert_eq!(h.questions(), usize::from(!is_taken), "{case_name}");
        },
    );
    assert!(panic_count > 1, "{panic_count}");
}

/// `Servers` паникует, когда отправляет текст, когда передаёт вопрос и между ними: спросивший
/// получает один ответ, а процесс сервера остаётся один.
#[test]
fn question_to_the_panicked_servers_is_refused_and_the_process_is_one() {
    fn ask_on_edit(h: &mut Harness) {
        open_text(h);
        h.exec.send(ObserverProbeMsg::AskOnEdit(QuestionKind::Hover(
            TextPosition { line: 0, column: 0 },
        )));
    }
    let panic_count = panic_at_every_point(
        ComponentId::Servers,
        ComponentCall::Handle,
        (ask_on_edit, type_letter),
        |h, case_name| {
            h.settle();
            assert_eq!(
                h.see::<ObserverLog>(&()).unwrap().answers.len(),
                1,
                "{case_name}"
            );
            assert_eq!(h.servers(), [Language::Rust], "{case_name}");
            h.point("a.rs", 0, 0);
            h.settle();
            assert!(h.hint().unwrap().starts_with("xalpha"), "{case_name}");
        },
    );
    assert!(panic_count > 1, "{panic_count}");
}

/// Паника случилась, когда текст уже отмечен читаемым, а чтение не началось: файл можно открыть
/// снова.
#[test]
fn file_is_opened_again_after_the_panicked_opening() {
    let start_opening: fn(&mut Harness) = |h| h.ask_open("a.rs", false);
    let panic_count = panic_at_every_point(
        ComponentId::Texts,
        ComponentCall::Handle,
        (do_nothing, start_opening),
        |h, case_name| {
            h.settle();
            h.ask_open("a.rs", false);
            h.settle();
            assert_eq!(h.text("a.rs"), "alpha\n", "{case_name}");
        },
    );
    assert!(panic_count > 0, "{panic_count}");
}

/// После сброса компонент получает прерванную доставку ещё раз и снова паникует на ней.
#[test]
fn second_panic_in_a_row_is_survived() {
    in_both_orders(FILES, |h| {
        open_text(h);
        h.ask_open("b.rs", false);
        let finished_works = h.run_works();
        panic_injection::inject(Some(InjectedPanic {
            component: ComponentId::Panes,
            method: ComponentCall::Changed,
            call_number: 0,
            checkpoint: 0,
            times: 2,
        }));
        h.finish(finished_works);
        h.assert_panicked();
        h.settle();
        assert!(!h.exec.should_close());
        let initial_text = h.text("a.rs");
        h.key("z");
        assert_eq!(h.text("a.rs"), initial_text, "клавиши у b.rs");
    });
}

/// Паники всех компонентов считаются вместе: `MAX_PANICS` за `PANIC_WINDOW` закрывают редактор.
#[test]
fn third_panic_of_anyone_is_the_exit() {
    for (interval, is_closed) in [(Duration::ZERO, true), (PANIC_WINDOW / 2, false)] {
        in_both_orders(FILES, |h| {
            open_text(h);
            for component in [
                ComponentId::Search,
                ComponentId::Hints,
                ComponentId::Servers,
            ] {
                assert!(!h.exec.should_close());
                h.advance_and_wake(interval);
                h.panic_at(component, ComponentCall::OnEvent, 0);
                h.key("Left");
                h.assert_panicked();
            }
            h.settle();
            assert_eq!(h.exec.should_close(), is_closed);
        });
    }
}

#[test]
fn press_works_after_the_owner_of_the_window_panicked() {
    in_both_orders(FILES, |h| {
        ask_on_quit(h);
        h.panic_at(ComponentId::Popup, ComponentCall::Paint, 0);
        h.key("Right");
        h.assert_panicked();
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
        h.click_at(h.at(&h.text_area("a.rs"), 0, 2), Button::Left);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().position.column, 2);
    });
}

/// Сброс `Disk` потерял итог записи, но файл уже записан: это не считается изменением снаружи.
#[test]
fn own_write_lost_with_the_reset_is_not_a_foreign_change() {
    in_both_orders(FILES, |h| {
        edit_text(h);
        h.key("Ctrl+S");
        let write_results = h.run_works();
        h.panic_at(ComponentId::Disk, ComponentCall::OnEvent, 0);
        h.key("Down");
        h.assert_panicked();
        h.finish(write_results);
        h.wait(0);
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.questions(), 0, "спрошено о своей записи");
    });
}

/// После паники `Texts` вкладки и дальше стоят на своих местах, файл сеанса читается в прежней
/// кодировке, а паника при смене проекта не мешает закрыть тексты прежнего.
#[test]
fn texts_keep_places_encodings_and_the_root_after_a_panic() {
    let files = &[("a.md", "# раз\n"), ("b.txt", "")];
    in_both_orders(files, |h| {
        std::fs::write(h.path("a.png"), super::viewers::PNG).unwrap();
        // По самим байтам догадались бы о другой кодировке.
        let encoding = FileEncoding::named("KOI8-R").unwrap();
        std::fs::write(h.path("b.txt"), [0xef, 0xf0, 0xe8]).unwrap();
        h.exec.send(TextsMsg::RestoreTabs(SavedTabs {
            encodings: [(h.path("b.txt"), encoding)].into(),
            ..SavedTabs::default()
        }));
        for name in ["a.md", "a.png"] {
            h.open(name, false);
            let kept_entries = kept_state(h);
            assert!(
                kept_entries.keys().any(|name| name.starts_with("место")),
                "{kept_entries:?}"
            );
            h.panic_at(ComponentId::Texts, ComponentCall::OnEvent, 0);
            h.key("Shift+F11");
            h.assert_panicked();
            h.settle();
            assert_eq!(kept_state(h), kept_entries, "{name}");
            h.advance_and_wake(PANIC_WINDOW);
        }
        h.open("b.txt", false);
        assert_eq!(h.text("b.txt"), "ОПХ");
        let root = h.path("другой");
        std::fs::create_dir_all(&root).unwrap();
        h.panic_at(ComponentId::Texts, ComponentCall::Changed, 0);
        h.exec.set_project(root);
        h.assert_panicked();
        h.settle();
        assert_eq!(h.tabs(), "!|");
    });
}
