//! Git: ветка в заголовке, цвет имён по состояниям, авторы строк, вопрос о программе git.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use pepe_ui::{
    draw::{DEFAULT_STYLE, Item},
    text::{UiText, t},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::{Button, CursorIcon, HitSpot},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    files::view::TREE,
    layout::view::WINDOW_BACKGROUND,
    panes::view::tab_bar_area,
    status::view::Notice,
    system::{PreparedReview, ReviewTarget},
    texts::view::{Caret, Decorations},
    vcs::{
        msg::VcsMsg,
        view::{AUTHORS_MIN, AUTHORS_WIDTH, DIVIDER_GRAB_WIDTH, STATUS_DELAY},
    },
};

/// Поддельной git: настоящая программа в каталоге сценария, просмотр и окна - записью.
#[derive(Default)]
pub struct Git {
    /// Команды по порядку.
    pub calls: Vec<String>,
    pub prepared: Option<PreparedReview>,
    /// Запущенные окна: проект, ревизия, подпись.
    pub launches: Vec<(PathBuf, Option<String>, Option<String>)>,
}

impl Git {
    pub fn run(
        &mut self,
        absent: bool,
        dir: &Path,
        arguments: &[&str],
        limit: Duration,
    ) -> Result<String, String> {
        self.calls.push(arguments.join(" "));
        if absent {
            return Err("git: нет такой программы".into());
        }

        pepe_lib::vcs::git::run(dir, arguments, limit)
    }

    pub fn checkout(&mut self, root: &Path, name: &str, remote: bool) -> Result<(), String> {
        self.calls.push(format!("checkout {name} {remote}"));
        let run = pepe_lib::vcs::git::run(root, &["checkout", name], Duration::from_secs(20));

        run.map(drop)
    }

    pub fn prepare(&mut self, target: &ReviewTarget) -> PreparedReview {
        self.calls.push(format!("prepare {target:?}"));

        self.prepared.clone().unwrap_or(Err("просмотра нет".into()))
    }

    pub fn launch(
        &mut self,
        root: &Path,
        base: Option<&str>,
        label: Option<&str>,
    ) -> Result<(), String> {
        let launch = (root.to_owned(), base.map(Into::into), label.map(Into::into));
        self.launches.push(launch);

        Ok(())
    }
}

/// Команда git в каталоге проекта с постоянными автором и временем.
pub fn git(h: &Harness, arguments: &[&str]) {
    let done = Command::new("git")
        .args(arguments)
        .current_dir(h.path(""))
        .env("GIT_AUTHOR_NAME", "Мария Котова")
        .env("GIT_AUTHOR_EMAIL", "m@k")
        .env("GIT_COMMITTER_NAME", "Мария Котова")
        .env("GIT_COMMITTER_EMAIL", "m@k")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .output()
        .expect("git");
    assert!(done.status.success(), "{arguments:?}: {done:?}");
}

/// Проект `files` - репозиторий на ветке `trunk` с одним коммитом всех файлов; окно открыто.
pub fn repo(files: &[(&str, &str)], reversed: bool) -> Harness {
    let mut h = Harness::not_started(files, reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    h.begin();

    h
}

/// Сценарий на репозитории в двух порядках.
pub(super) fn both_repo(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = repo(files, reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Цвет первой надписи `text` в области `area`.
fn color(h: &Harness, area: &AreaKey, text: &str) -> Option<u32> {
    let drawn = h.exec.drawn(area).next()?;
    let texts = drawn.texts();

    texts.iter().find(|it| it.text == text).map(|it| it.color)
}

/// Надписи области.
pub(super) fn words(h: &Harness, area: &AreaKey) -> Vec<String> {
    h.rows(area).into_iter().map(|(_, text)| text).collect()
}

const FILES: &[(&str, &str)] = &[("a.txt", "один\nдва\n"), ("b.txt", "б\n")];

#[test]
fn the_title_shows_the_branch_of_the_project() {
    both_repo(FILES, |h| {
        assert!(
            words(h, &WINDOW_BACKGROUND).contains(&"trunk".into()),
            "{:?}",
            words(h, &WINDOW_BACKGROUND)
        );
    });
}

#[test]
fn without_git_the_title_has_no_branch() {
    in_both_orders(FILES, |h| {
        let words = words(h, &WINDOW_BACKGROUND);
        assert!(!words.iter().any(|it| it == "trunk"), "{words:?}");
    });
}

#[test]
fn names_of_tabs_take_the_colour_of_their_state() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("c.txt"), "новый\n").unwrap();
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            h.open(name, false);
        }
        h.focus_window(true);
        h.advance_and_wake(STATUS_DELAY);
        h.work();
        let theme = &DEFAULT_STYLE.theme;
        let tabs = tab_bar_area(false);
        assert_eq!(color(h, &tabs, "b.txt"), Some(theme.modified));
        assert_eq!(color(h, &tabs, "c.txt"), Some(theme.untracked));
        assert_ne!(color(h, &tabs, "a.txt"), Some(theme.modified));
    });
}

#[test]
fn the_cursor_line_is_signed_with_its_author() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let area = h.text_area("a.txt");
        let words = words(h, &area);
        let note = words.iter().find(|it| it.starts_with("Мария Котова, "));
        assert!(note.is_some_and(|it| it.ends_with("· начало")), "{words:?}");
    });
}

/// Подпись строки курсора текста `name`: строка и слова.
fn note(h: &Harness, name: &str) -> Option<(usize, String)> {
    let decor = h.see::<Decorations>(&(ComponentId::Vcs, h.path(name)))?;

    decor.line_end_note.clone()
}

#[test]
fn missing_git_is_asked_about_once_per_project() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(FILES, reversed);
        git(&h, &["init", "-q", "-b", "trunk"]);
        h.set_missing_programs(&["git"]);
        h.begin();
        assert!(
            h.title().is_some_and(|it| it.contains("git")),
            "{:?}",
            h.title()
        );
        h.key("Esc");
        h.focus_window(true);
        h.settle();
        assert_eq!(h.title(), None, "второй раз не спрашивают");
        h.check();
    }
}

#[test]
fn authors_follow_the_lines_of_an_edited_text() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        assert!(note(h, "a.txt").is_some_and(|(line, _)| line == 0));
        h.key("Enter");
        h.work();
        assert_eq!(
            note(h, "a.txt").map(|(line, _)| line),
            Some(1),
            "строка уехала"
        );
        h.key("Up");
        assert_eq!(note(h, "a.txt"), None, "у новой строки автора нет");
    });
}

/// Подпись авторов - своё место: над ней указатель обычный, ведёт строку подсказкой; правее её
/// конца - снова текст.
#[test]
fn note_of_the_line_is_a_spot_of_its_own() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let (_, words) = note(h, "a.txt").expect("подпись");
        let area = h.text_area("a.txt");
        let start: String = words.chars().take(6).collect();
        let rows = h.rows(&area);
        let (rect, _) = rows
            .iter()
            .find(|(_, it)| it.starts_with(&start))
            .expect("подпись нарисована");
        let under = |h: &mut Harness, x: f64| {
            h.exec.move_pointer(Point {
                x,
                y: rect.y + rect.height / 2.0,
            });
            let hovered = h
                .see::<PointerTarget>(&())
                .and_then(|hovered_spot| hovered_spot.hovered.clone());

            (hovered.map(|(_, spot)| spot), h.exec.cursor_icon())
        };
        let on = under(h, rect.x + rect.width / 2.0);
        assert_eq!(on, (Some(HitSpot::LineEndNote(0)), CursorIcon::Default));
        let past = under(h, rect.x + rect.width + 20.0);
        assert_eq!(past, (Some(HitSpot::Text), CursorIcon::Text));
    });
}

#[test]
fn a_saved_text_asks_git_again() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert_eq!(note(h, "a.txt"), None, "строка не записана в git");
        let tabs = tab_bar_area(false);
        assert_eq!(color(h, &tabs, "a.txt"), Some(DEFAULT_STYLE.theme.modified));
    });
}

#[test]
fn a_change_inside_git_asks_the_states_again() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        h.open("b.txt", false);
        h.focus_window(true);
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let tabs = tab_bar_area(false);
        assert_eq!(color(h, &tabs, "b.txt"), Some(DEFAULT_STYLE.theme.modified));
        git(h, &["commit", "-q", "-am", "второй"]);
        h.watched(&[".git/index"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert_ne!(color(h, &tabs, "b.txt"), Some(DEFAULT_STYLE.theme.modified));
    });
}

#[test]
fn folders_with_changes_inside_are_painted_in_the_tree() {
    let files = &[("src/x.txt", "x\n"), ("a.txt", "a\n")];
    both_repo(files, |h| {
        std::fs::write(h.path("src/x.txt"), "y\n").unwrap();
        h.focus_window(true);
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(color(h, &TREE, "src"), Some(theme.modified));
        assert_eq!(color(h, &TREE, "a.txt"), Some(theme.text));
        let settings = pepe_lib::config::settings::Settings {
            changed_folders: false,
            ..Default::default()
        };
        h.exec
            .send(crate::config::msg::ConfigMsg::Settings(Box::new(settings)));
        h.settle();
        assert_eq!(
            color(h, &TREE, "src"),
            Some(theme.text),
            "настройка выключена"
        );
    });
}

/// Окно просмотра: проект `files` с коммитом `changed` поверх первого, изменения - от первого.
fn reviewing(files: &[(&str, &str)], changed: &[(&str, &str)], reversed: bool) -> Harness {
    let mut h = Harness::not_started(files, reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    let base = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(h.path(""))
        .output()
        .expect("git");
    let base = String::from_utf8_lossy(&base.stdout).trim().to_owned();
    for (name, text) in changed {
        std::fs::write(h.path(name), text).unwrap();
    }
    git(&h, &["commit", "-q", "--allow-empty", "-am", "ветка"]);
    h.begin();
    let label = Some("ветка".into());
    h.exec.send(VcsMsg::ReviewWindow { base, label });
    h.settle();

    h
}

fn both_reviewing(changed: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    let files = &[("a.txt", "1\n2\n3\n4\n5\n6\n"), ("b.txt", "б\n")];
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = reviewing(files, changed, reversed);
        scenario(&mut h);
        h.check();
    }
}

fn line(h: &Harness, name: &str) -> usize {
    h.see::<Caret>(&h.path(name))
        .map_or(0, |caret| caret.position.line)
}

#[test]
fn the_review_window_shows_what_it_reviews_and_paints_changed_files() {
    both_reviewing(&[("b.txt", "в\n")], |h| {
        assert!(
            words(h, &WINDOW_BACKGROUND).contains(&"ветка".into()),
            "{:?}",
            words(h, &WINDOW_BACKGROUND)
        );
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.work();
        let tabs = tab_bar_area(false);
        assert_eq!(color(h, &tabs, "b.txt"), Some(DEFAULT_STYLE.theme.modified));
        assert_ne!(color(h, &tabs, "a.txt"), Some(DEFAULT_STYLE.theme.modified));
        h.click_label(&WINDOW_BACKGROUND, "ветка");
        h.work();
        let line = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::InputLine,
        };
        assert!(
            words(h, &line).is_empty(),
            "ветку окна просмотра не сменить"
        );
    });
}

#[test]
fn a_reviewed_text_opens_on_its_first_change_and_f7_walks_the_changes() {
    both_reviewing(
        &[("a.txt", "1\nдва\n3\nчетыре\n5\nшесть\n")],
        |h| {
            h.open("a.txt", false);
            h.work();
            assert_eq!(line(h, "a.txt"), 1, "первое изменённое место");
            h.key("F7");
            assert_eq!(line(h, "a.txt"), 3);
            h.key("F7");
            assert_eq!(line(h, "a.txt"), 5);
            h.key("F7");
            assert_eq!(line(h, "a.txt"), 1, "по кругу");
            h.key("Shift+F7");
            assert_eq!(line(h, "a.txt"), 5);
        },
    );
}

#[test]
fn f7_without_changes_says_so() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        h.key("F7");
        assert_eq!(line(h, "a.txt"), 0);
        let said = h.see::<Notice>(&()).cloned().flatten().map(|it| it.text);
        assert_eq!(said.as_deref(), Some(t(UiText::NoChangedLines)));
    });
}

#[test]
fn authors_of_an_earlier_revision_are_moved_to_the_text() {
    both_repo(FILES, |h| {
        h.ask_open("a.txt", false);
        // Прочитан и показан, вопрос об авторах ещё стоит.
        let read = h.run_works();
        h.finish(read);
        h.key("Enter");
        h.work();
        assert_eq!(note(h, "a.txt").map(|(line, _)| line), Some(1));
        h.key("Up");
        assert_eq!(note(h, "a.txt"), None, "новая строка - без автора");
    });
}

#[test]
fn only_the_shown_text_of_the_active_pane_is_signed() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.work();
        assert_eq!(note(h, "a.txt"), None);
        assert!(note(h, "b.txt").is_some());
    });
}

#[test]
fn the_authors_column_moves_the_text_and_signs_committed_lines() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let text = h.text_area("a.txt");
        let left = |h: &Harness| place_of(&h.exec, &text).map(|it| it.x);
        let before = left(h).unwrap();
        h.key("Ctrl+Alt+A");
        h.work();
        assert_eq!(
            left(h).unwrap() - before,
            f64::from(AUTHORS_WIDTH),
            "текст подвинут колонкой"
        );
        let column = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.txt")),
        };
        assert_eq!(words(h, &column).len(), 4, "автор и дата у каждой строки");
        let parts = h.exec.drawn(&column).flat_map(|it| it.items());
        let rights: Vec<usize> = parts
            .filter_map(|it| match it {
                Item::BeginClip(area) => Some(area.left + area.width),
                _ => None,
            })
            .collect();
        let text_left = left(h).unwrap() as usize;
        assert!(
            !rights.is_empty() && rights.iter().all(|&right| right <= text_left),
            "над текстом колонка не рисуется: {rights:?} {text_left}"
        );
        let edge = place_of(&h.exec, &column).unwrap();
        // Место перетаскивания - и над текстом, на `DIVIDER_GRAB_WIDTH` правее края колонки.
        let divider = Point {
            x: left(h).unwrap() + 2.0,
            y: edge.y + 10.0,
        };
        h.exec.press(divider, Button::Left);
        let to = Point {
            x: divider.x + 50.0,
            ..divider
        };
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        let wide = f64::from(AUTHORS_WIDTH) + 52.0;
        assert_eq!(left(h).unwrap() - before, wide, "колонку дотянули");
        let outside = Point {
            x: left(h).unwrap() + f64::from(DIVIDER_GRAB_WIDTH) + 1.0,
            ..divider
        };
        h.exec.press(outside, Button::Left);
        h.exec.move_pointer(Point {
            x: outside.x + 50.0,
            ..outside
        });
        h.exec.release(outside, Button::Left);
        assert_eq!(
            left(h).unwrap() - before,
            wide,
            "дальше места перетаскивания - текст"
        );
        let divider = Point {
            x: left(h).unwrap() - f64::from(DIVIDER_GRAB_WIDTH),
            ..divider
        };
        h.exec.press(divider, Button::Left);
        let to = Point {
            x: edge.x,
            ..divider
        };
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        assert_eq!(
            left(h).unwrap() - before,
            f64::from(AUTHORS_MIN),
            "не уже предела"
        );
        h.key("Ctrl+Alt+A");
        assert_eq!(left(h).unwrap(), before, "колонки нет");
        assert!(words(h, &column).is_empty());
    });
}
/// Колесо над шапкой и подвалом панели листает показанный в ней список, как над ним самим.
#[test]
fn the_wheel_over_the_panel_head_and_foot_scrolls_the_list() {
    let names: Vec<String> = (0..40).map(|i| format!("f{i:02}.txt")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "б\n")).collect();
    let changed: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "в\n")).collect();
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let h = &mut reviewing(&files, &changed, reversed);
        h.key("Ctrl+Shift+M");
        h.work();
        let listed = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        let first = |h: &Harness| words(h, &listed).first().cloned();
        let top = first(h);
        assert!(top.is_some());
        let panel = place_of(&h.exec, &crate::files::view::PANEL).unwrap();
        let head = Point {
            x: panel.x + 100.0,
            y: panel.y + 5.0,
        };
        h.wheel(head, 3.0);
        h.wait(1000);
        assert_ne!(first(h), top, "над шапкой");
        let moved = first(h);
        let foot = Point {
            x: panel.x + 100.0,
            y: panel.y + panel.height - 5.0,
        };
        h.wheel(foot, -3.0);
        h.wait(1000);
        assert_ne!(first(h), moved, "над подвалом");
        h.check();
    }
}

#[test]
fn the_review_window_lists_its_changed_files_in_the_panel() {
    both_reviewing(&[("b.txt", "в\n")], |h| {
        h.key("Ctrl+Shift+M");
        h.work();
        let listed = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        assert_eq!(words(h, &listed), ["M  b.txt"]);
        assert!(words(h, &crate::files::view::PANEL).contains(&t(UiText::Changes).to_owned()));
        h.key("Esc");
        assert!(words(h, &listed).is_empty(), "Esc убирает список");
        let shown = |h: &Harness| {
            let shown = h.see::<crate::panes::view::ShownFiles>(&());

            shown.and_then(|it| it.active().cloned())
        };
        h.key("Ctrl+Shift+M");
        h.work();
        h.key("Enter");
        h.work();
        assert_eq!(shown(h), Some(h.path("b.txt")));
        h.close("b.txt");
        h.click_label(&listed, "M  b.txt");
        h.work();
        assert_eq!(shown(h), Some(h.path("b.txt")), "нажатие открывает");
    });
}

#[test]
fn the_changes_segment_with_its_count_is_always_in_the_review_panel() {
    both_reviewing(&[("b.txt", "в\n")], |h| {
        let panel = |h: &Harness| words(h, &crate::files::view::PANEL);
        // Счёт - цифрами приглушённым цветом: `words` их не видит.
        let drawn = h.exec.drawn(&crate::files::view::PANEL).next().unwrap();
        let shown: Vec<String> = drawn.texts().iter().map(|it| it.text.to_owned()).collect();
        let at = shown.iter().position(|it| it == t(UiText::Changes));
        let count = at.and_then(|at| shown.get(at + 1));
        assert_eq!(count.map(String::as_str), Some("1"), "{shown:?}");
        let listed = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        assert!(words(h, &listed).is_empty(), "список - по просьбе");
        h.click_label(&crate::files::view::PANEL, t(UiText::Changes));
        h.work();
        assert_eq!(words(h, &listed), ["M  b.txt"], "сегмент открывает список");
        h.click_label(&crate::files::view::PANEL, t(UiText::Files));
        assert!(
            words(h, &listed).is_empty(),
            "сегмент \"Файлы\" - снова дерево"
        );
        assert!(
            panel(h).contains(&t(UiText::Changes).to_owned()),
            "сегмент остался"
        );
    });
}

#[test]
fn a_project_window_has_no_changes_segment() {
    both_repo(FILES, |h| {
        let shown = words(h, &crate::files::view::PANEL);
        assert!(!shown.contains(&t(UiText::Changes).to_owned()), "{shown:?}");
    });
}

#[test]
fn a_review_without_changes_says_so() {
    both_reviewing(&[], |h| {
        h.key("Ctrl+Shift+M");
        h.work();
        assert_eq!(
            h.notice().map(|it| it.0),
            Some(t(UiText::NoChangesFromBase))
        );
    });
}

#[test]
fn the_list_of_changes_goes_with_its_project() {
    both_reviewing(&[("b.txt", "в\n")], |h| {
        h.key("Ctrl+Shift+M");
        h.work();
        let listed = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        assert!(!words(h, &listed).is_empty());
        std::fs::create_dir(h.path("другой")).unwrap();
        h.exec.set_project(h.path("другой"));
        h.settle();
        assert!(words(h, &listed).is_empty());
        assert!(
            h.see::<crate::files::view::PanelList>(&ComponentId::Vcs)
                .is_none()
        );
    });
}

#[test]
fn a_moved_cursor_stays_when_the_changes_come() {
    both_reviewing(&[("a.txt", "1\nдва\n3\n4\n5\n6\n")], |h| {
        h.ask_open("a.txt", false);
        let read = h.run_works();
        h.finish(read);
        h.key("Down");
        h.key("Down");
        h.work();
        assert_eq!(line(h, "a.txt"), 2, "курсор уже двигали");
    });
}

#[test]
fn a_found_repository_paints_states_at_once() {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::not_started(FILES, reversed);
        git(&h, &["init", "-q", "-b", "trunk"]);
        git(&h, &["add", "-A"]);
        git(&h, &["commit", "-q", "-m", "начало"]);
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        h.begin();
        h.open("b.txt", false);
        h.work();
        let tabs = tab_bar_area(false);
        assert_eq!(
            color(&h, &tabs, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        h.check();
    }
}
