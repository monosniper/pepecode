//! Сценарии сбросов: что закрывает список в панели файлов и что остаётся от работ, начатых до
//! сброса или смены проекта: авторов строк, чтения каталога, перечитывания настроек, проверки
//! окружения.

use std::fs;

use pepe_lib::chat;

use super::{
    harness::{Harness, in_both_orders},
    vcs::both_repo,
};
use crate::{
    claude_chats::msg::ClaudeChatsMsg,
    config::view::CurrentSettings,
    exec::{
        ComponentCall, ComponentId,
        panic_injection::{self, InjectedPanic},
        view::{WorkIndicator, WorkIndicators},
        work::RunnableWork,
    },
    files::view::{TREE, panel_list_area},
    requirements::view::Environment,
    search::view::SearchKind,
    texts::view::Decorations,
};

const FILES: &[(&str, &str)] = &[("a.txt", "а\n"), ("b.txt", "б\n")];

/// Сохраняет один чат и показывает список чатов в панели файлов.
fn show_chat_list(h: &mut Harness) {
    let chats_dir = chat::transcripts_dir().unwrap();
    fs::create_dir_all(&chats_dir).unwrap();
    fs::write(chats_dir.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
    h.exec.send(ClaudeChatsMsg::List);
    h.settle();
    assert!(
        h.is_visible(&panel_list_area(ComponentId::ClaudeChats)),
        "список показан"
    );
}

/// Строка поиска со своим списком закрывает список в панели, а после себя оставляет дерево.
#[test]
fn line_with_its_own_list_closes_the_shown_listing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        show_chat_list(h);
        h.key("Ctrl+Shift+N");
        h.settle();
        assert!(
            !h.is_visible(&panel_list_area(ComponentId::ClaudeChats)),
            "список под строкой файла"
        );
        assert_eq!(h.prompt().map(|it| it.kind), Some(SearchKind::File));
        h.key("Esc");
        h.settle();
        assert!(
            !h.is_visible(&panel_list_area(ComponentId::ClaudeChats)),
            "список вернулся"
        );
        assert!(h.is_visible(&TREE));
    });
}

/// Сброс `ClaudeChats` закрывает его список в панели и возвращает фокус тексту.
#[test]
fn reset_of_claude_chats_closes_its_listing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        show_chat_list(h);
        h.exec.panic_component(ComponentId::ClaudeChats);
        h.settle();
        assert!(!h.is_visible(&panel_list_area(ComponentId::ClaudeChats)));
        assert!(h.is_visible(&TREE));
        h.key("Z");
        assert_eq!(h.text("a.txt"), "Zа\n");
    });
}

/// Подпись в конце строки, на которой стоит курсор: номер строки и текст.
fn caret_line_note(h: &Harness, name: &str) -> Option<(usize, String)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Vcs, h.path(name)))?;

    decorations.line_end_note.clone()
}

/// Открывает `a.txt` и возвращает работу `name`, которую это начало; прочие кончены.
pub(super) fn open_and_hold(h: &mut Harness, name: &str) -> RunnableWork {
    h.ask_open("a.txt", false);
    let mut held_work = None;
    for _ in 0..20 {
        let works = h.exec.take_works();
        let (held_works, other_works): (Vec<_>, Vec<_>) =
            works.into_iter().partition(|it| it.name() == Some(name));
        held_work = held_work.or(held_works.into_iter().next());
        let finished_works: Vec<_> = other_works
            .into_iter()
            .map(|it| it.run(&*h.system))
            .collect();
        let is_idle = finished_works.is_empty();
        h.finish(finished_works);
        if !h.exec.receive_background() && is_idle && held_work.is_some() {
            break;
        }
    }
    held_work.expect("работа начата")
}

/// Файл перечитали с диска, пока git отвечал об авторах строк: их спрашивают заново.
#[test]
fn authors_are_asked_again_when_the_file_was_reread_meanwhile() {
    both_repo(&[("a.txt", "один\nдва\n")], |h| {
        let blame_work = open_and_hold(h, "blame");
        h.change_on_disk("a.txt", "один\nдва\nтри\n");
        let finished_blame = blame_work.run(&*h.system);
        h.exec.work_finished(finished_blame);
        h.settle();
        assert_eq!(h.text("a.txt"), "один\nдва\nтри\n");
        let note = caret_line_note(h, "a.txt");
        assert!(note.is_some_and(|(line, _)| line == 0), "авторов нет");
    });
}

/// `Vcs` запаниковал на ответе об авторах строк показанного текста: авторов спрашивают заново, и
/// подпись появляется.
#[test]
fn panic_on_the_authors_asks_them_again() {
    both_repo(&[("a.txt", "один\nдва\n")], |h| {
        let blame_work = open_and_hold(h, "blame");
        assert_eq!(caret_line_note(h, "a.txt"), None);
        h.panic_at(ComponentId::Vcs, ComponentCall::Handle, 0);
        let finished_blame = blame_work.run(&*h.system);
        h.exec.work_finished(finished_blame);
        while h.exec.receive_background() {}
        h.assert_panicked();
        h.settle();
        assert!(
            caret_line_note(h, "a.txt").is_some_and(|(line, _)| line == 0),
            "{:?}",
            caret_line_note(h, "a.txt")
        );
    });
}

/// Каталог прежнего проекта дочитан уже после смены проекта: его строки отброшены, в дереве только
/// новый корень.
#[test]
fn listing_of_the_former_project_is_dropped() {
    let files = &[("a.txt", "а"), ("src/c.txt", "в"), ("src/in/d.txt", "г")];
    in_both_orders(files, |h| {
        h.click_row("src");
        assert_eq!(h.tree(), ["src<*", " in>", " c.txt", "a.txt"]);
        fs::write(h.path("src/e.txt"), "д").unwrap();
        fs::write(h.path("f.txt"), "е").unwrap();
        h.watched(&["src/e.txt", "f.txt"]);
        while h.exec.receive_background() {}
        let finished_reads = h.run_works();
        assert!(!finished_reads.is_empty(), "чтений нет");
        h.exec.set_project(h.path("src/in"));
        h.finish(finished_reads);
        h.settle();
        assert_eq!(h.tree(), ["d.txt"]);
        assert_eq!(h.indicator(), "");
    });
}

/// То же, когда прежний корень лежит внутри нового: его строки не попадают под свёрнутый каталог.
#[test]
fn listing_of_the_former_inner_root_is_dropped() {
    let files = &[("a.txt", "а"), ("src/c.txt", "в")];
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let dir = Harness::folder(files);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut h = Harness::with_root(dir.clone(), dir.join("src"), window, is_order_reversed);
        h.begin();
        assert_eq!(h.tree(), ["c.txt"]);
        fs::write(h.path("src/e.txt"), "д").unwrap();
        h.watched(&["src/e.txt"]);
        while h.exec.receive_background() {}
        let finished_reads = h.run_works();
        assert!(!finished_reads.is_empty(), "чтений нет");
        h.exec.set_project(dir.clone());
        h.finish(finished_reads);
        h.settle();
        assert_eq!(h.tree(), ["src>", "a.txt"]);
        assert_eq!(h.indicator(), "");
        h.check();
    }
}

fn write_settings(h: &Harness, text: &str) {
    let file = h.settings_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn theme_name(h: &Harness) -> String {
    h.see::<CurrentSettings>(&())
        .unwrap()
        .settings
        .theme_name
        .clone()
}

/// После сброса `Config` файл настроек перечитывался, а тем временем записалась новая тема:
/// прочитанное устарело, и остаётся записанная тема.
#[test]
fn reread_overtaken_by_a_write_is_dropped() {
    in_both_orders(&[], |h| {
        write_settings(h, "theme = forest\n");
        h.configure(|settings| settings.theme_name = "forest".into());
        h.panic_at(ComponentId::Config, ComponentCall::Handle, 0);
        h.key("Ctrl+Comma");
        h.key("Right");
        h.assert_panicked();
        let finished_reads = h.run_works();
        assert!(!finished_reads.is_empty(), "перечитывания нет");
        h.key("Right");
        h.work();
        let chosen_theme = theme_name(h);
        assert_ne!(chosen_theme, "forest");
        assert!(
            fs::read_to_string(h.settings_file())
                .unwrap()
                .contains(&chosen_theme)
        );
        h.finish(finished_reads);
        h.settle();
        assert_eq!(theme_name(h), chosen_theme);
    });
}

fn work_indicators(h: &Harness) -> Vec<WorkIndicator> {
    let indicators = h.see::<WorkIndicators>(&()).unwrap();

    indicators.iter().map(|(indicator, _)| *indicator).collect()
}

/// `Requirements` запаниковал во время проверки окружения: её значок работы исчез, поздний итог
/// отброшен, вторая проверка не начата.
#[test]
fn survey_answered_after_the_reset_of_requirements_is_dropped() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        h.key("Shift+Tab");
        h.settle();
        let initial_environment = h.see::<Environment>(&()).cloned();
        assert!(
            initial_environment.as_ref().is_some_and(Option::is_some),
            "окружение проверено"
        );
        let surveys = h.surveys();
        h.set_missing_programs(&["git"]);
        h.key("Enter");
        assert!(work_indicators(h).contains(&WorkIndicator::CheckingEnvironment));
        let finished_checks = h.run_works();
        assert_eq!(h.surveys(), surveys + 1, "проверка начата");
        h.panic_at(ComponentId::Requirements, ComponentCall::Handle, 0);
        h.key("Enter");
        h.assert_panicked();
        h.settle();
        assert!(
            !work_indicators(h).contains(&WorkIndicator::CheckingEnvironment),
            "знак горит"
        );
        h.finish(finished_checks);
        h.settle();
        assert_eq!(
            h.see::<Environment>(&()).cloned(),
            initial_environment,
            "поздний итог принят"
        );
        assert_eq!(h.surveys(), surveys + 1);
        h.set_missing_programs(&[]);
    });
}

/// Компонент паникует при рисовании первой из своих областей: остальные в этом кадре не рисуются, и
/// вторая паника случается только в следующем.
#[test]
fn component_panics_in_painting_once_per_frame() {
    in_both_orders(&[("a.txt", "а\n")], |h| {
        h.open("a.txt", false);
        let frames_before = h.exec.frame_count();
        panic_injection::inject(Some(InjectedPanic {
            component: ComponentId::Layout,
            method: ComponentCall::Paint,
            call_number: 0,
            checkpoint: 0,
            times: 2,
        }));
        h.exec.repaint();
        assert_eq!(h.exec.recent_panic_count(), 2);
        assert_eq!(h.exec.frame_count(), frames_before + 3);
    });
}
