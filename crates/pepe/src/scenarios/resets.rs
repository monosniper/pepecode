//! Списки в панели и сбросы владельцев: строка со своим списком и сброс спросившего закрывают
//! список в панели; сброс посреди работы - авторы строк, чтение каталога прежнего проекта,
//! перечитывание настроек, проверка окружения.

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
        view::{WorkIndicator, WorkIndicators},
    },
    files::view::{TREE, panel_list_area},
    requirements::view::Environment,
    search::view::SearchKind,
    texts::view::Decorations,
};

const FILES: &[(&str, &str)] = &[("a.txt", "а\n"), ("b.txt", "б\n")];

/// Сохранённый чат есть; список чатов показан в панели файлов.
fn listed(h: &mut Harness) {
    let home = chat::transcripts_dir().unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
    h.exec.send(ClaudeChatsMsg::List);
    h.settle();
    assert!(
        h.visible(&panel_list_area(ComponentId::ClaudeChats)),
        "список показан"
    );
}

/// Строка со своим списком, открытая поверх списка в панели, закрывает его; после неё - дерево.
#[test]
fn line_with_its_own_list_closes_the_shown_listing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        listed(h);
        h.key("Ctrl+Shift+N");
        h.settle();
        assert!(
            !h.visible(&panel_list_area(ComponentId::ClaudeChats)),
            "список под строкой файла"
        );
        assert_eq!(h.prompt().map(|it| it.kind), Some(SearchKind::File));
        h.key("Esc");
        h.settle();
        assert!(
            !h.visible(&panel_list_area(ComponentId::ClaudeChats)),
            "список вернулся"
        );
        assert!(h.visible(&TREE));
    });
}

/// Сброс `ClaudeChats`, чей список в панели: список закрыт, фокус - у текста.
#[test]
fn reset_of_claude_chats_closes_its_listing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        listed(h);
        h.exec.panic_component(ComponentId::ClaudeChats);
        h.settle();
        assert!(!h.visible(&panel_list_area(ComponentId::ClaudeChats)));
        assert!(h.visible(&TREE));
        h.key("Z");
        assert_eq!(h.text("a.txt"), "Zа\n");
    });
}

/// Подпись строки курсора текста `name`: строка и слова.
fn note(h: &Harness, name: &str) -> Option<(usize, String)> {
    let decor = h.see::<Decorations>(&(ComponentId::Vcs, h.path(name)))?;

    decor.line_end_note.clone()
}

/// `Vcs` запаниковал на ответе об авторах строк показанного текста: авторы спрошены
/// заново, подпись есть.
#[test]
fn panic_on_the_authors_asks_them_again() {
    both_repo(&[("a.txt", "один\nдва\n")], |h| {
        h.ask_open("a.txt", false);
        let mut blame = None;
        for _ in 0..20 {
            let works = h.exec.take_works();
            let (asked, rest): (Vec<_>, Vec<_>) =
                works.into_iter().partition(|it| it.name() == Some("blame"));
            blame = blame.or(asked.into_iter().next());
            let done: Vec<_> = rest.into_iter().map(|it| it.run(&*h.system)).collect();
            let idle = done.is_empty();
            h.finish(done);
            if !h.exec.receive_background() && idle && blame.is_some() {
                break;
            }
        }
        let blame = blame.expect("вопрос об авторах");
        assert_eq!(note(h, "a.txt"), None);
        h.panic_at(ComponentId::Vcs, ComponentCall::Handle, 0);
        let done = blame.run(&*h.system);
        h.exec.work_finished(done);
        while h.exec.receive_background() {}
        h.assert_panicked();
        h.settle();
        assert!(
            note(h, "a.txt").is_some_and(|(line, _)| line == 0),
            "{:?}",
            note(h, "a.txt")
        );
    });
}

/// Чтение каталога прежнего проекта кончилось после смены проекта: строки отброшены, новое
/// дерево - только своего корня.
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
        let read = h.run_works();
        assert!(!read.is_empty(), "чтений нет");
        h.exec.set_project(h.path("src/in"));
        h.finish(read);
        h.settle();
        assert_eq!(h.tree(), ["d.txt"]);
        assert_eq!(h.indicator(), "");
    });
}

/// То же, прежний корень - внутри нового: его строки не встают под свёрнутый каталог.
#[test]
fn listing_of_the_former_inner_root_is_dropped() {
    let files = &[("a.txt", "а"), ("src/c.txt", "в")];
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let dir = Harness::folder(files);
        let window = super::harness::window(super::harness::WIDTH, super::harness::HEIGHT);
        let mut h = Harness::with_root(dir.clone(), dir.join("src"), window, reversed);
        h.begin();
        assert_eq!(h.tree(), ["c.txt"]);
        fs::write(h.path("src/e.txt"), "д").unwrap();
        h.watched(&["src/e.txt"]);
        while h.exec.receive_background() {}
        let read = h.run_works();
        assert!(!read.is_empty(), "чтений нет");
        h.exec.set_project(dir.clone());
        h.finish(read);
        h.settle();
        assert_eq!(h.tree(), ["src>", "a.txt"]);
        assert_eq!(h.indicator(), "");
        h.check();
    }
}

fn written(h: &Harness, text: &str) {
    let file = h.settings_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn theme(h: &Harness) -> String {
    h.see::<CurrentSettings>(&())
        .unwrap()
        .settings
        .theme_name
        .clone()
}

/// После сброса `Config` перечитывание файла обогнала запись новой темы: прочитанное устарело,
/// тема - записанная.
#[test]
fn reread_overtaken_by_a_write_is_dropped() {
    in_both_orders(&[], |h| {
        written(h, "theme = forest\n");
        h.configure(|settings| settings.theme_name = "forest".into());
        h.panic_at(ComponentId::Config, ComponentCall::Handle, 0);
        h.key("Ctrl+Comma");
        h.key("Right");
        h.assert_panicked();
        let read = h.run_works();
        assert!(!read.is_empty(), "перечитывания нет");
        h.key("Right");
        h.work();
        let chosen = theme(h);
        assert_ne!(chosen, "forest");
        assert!(
            fs::read_to_string(h.settings_file())
                .unwrap()
                .contains(&chosen)
        );
        h.finish(read);
        h.settle();
        assert_eq!(theme(h), chosen);
    });
}

fn signs(h: &Harness) -> Vec<WorkIndicator> {
    let indicators = h.see::<WorkIndicators>(&()).unwrap();

    indicators.iter().map(|(indicator, _)| *indicator).collect()
}

/// `Requirements` запаниковал, пока шла проверка окружения: её значок работы исчез, поздний итог отброшен,
/// вторая проверка не начата.
#[test]
fn survey_answered_after_the_reset_of_requirements_is_dropped() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        h.settle();
        let before = h.see::<Environment>(&()).cloned();
        assert!(
            before.as_ref().is_some_and(Option::is_some),
            "окружение проверено"
        );
        let surveys = h.surveys();
        h.set_missing_programs(&["git"]);
        h.key("Enter");
        assert!(signs(h).contains(&WorkIndicator::CheckingEnvironment));
        let going = h.run_works();
        assert_eq!(h.surveys(), surveys + 1, "проверка начата");
        h.panic_at(ComponentId::Requirements, ComponentCall::Handle, 0);
        h.key("Enter");
        h.assert_panicked();
        h.settle();
        assert!(
            !signs(h).contains(&WorkIndicator::CheckingEnvironment),
            "знак горит"
        );
        h.finish(going);
        h.settle();
        assert_eq!(
            h.see::<Environment>(&()).cloned(),
            before,
            "поздний итог принят"
        );
        assert_eq!(h.surveys(), surveys + 1);
        h.set_missing_programs(&[]);
    });
}
