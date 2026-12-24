//! Сценарии Git: ветка в заголовке, цвета имён по состоянию файлов, авторы строк, окно просмотра
//! ветки, вопрос о программе git.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use pepe_lib::{
    chat,
    vcs::{objects::Objects, user_command::run_for_user},
};
use pepe_ui::{
    draw::{DEFAULT_STYLE, Item, parts::Tone},
    text::{UiText, t},
};

use super::{
    harness::{HEIGHT, Harness, WIDTH, in_both_orders},
    resets::open_and_hold,
};
use crate::{
    claude_chats::msg::ClaudeChatsMsg,
    exec::{
        ComponentId,
        input::{Button, CursorIcon, HitSpot},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    files::view::{PANEL, TREE, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    status::view::Notice,
    system::{Object, Observer, PreparedReview, ReviewTarget, UserResult},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Decorations},
    },
    vcs::{
        msg::VcsMsg,
        view::{AUTHORS_MIN, AUTHORS_WIDTH, DIVIDER_GRAB_WIDTH, STATUS_DELAY},
    },
};

/// Срок команд git в сценариях.
const GIT_LIMIT: Duration = Duration::from_secs(20);

/// Git поддельной системы. Команды исполняет настоящая программа в каталоге сценария, а просмотр
/// веток и запуск окон только записываются.
#[derive(Default)]
pub struct Git {
    /// Исполненные команды по порядку.
    pub calls: Vec<String>,
    /// Команда git, которая отказывает, как при вышедшем сроке; пусто - не отказывает ни одна.
    pub failing: &'static str,
    pub prepared: Option<PreparedReview>,
    /// Запущенные окна: проект, ревизия, от которой смотрят изменения, и подпись.
    pub launches: Vec<(PathBuf, Option<String>, Option<String>)>,
    objects: Objects,
}

impl Git {
    pub fn run(
        &mut self,
        is_missing: bool,
        dir: &Path,
        arguments: &[&str],
        limit: Duration,
    ) -> Result<String, String> {
        self.calls.push(arguments.join(" "));
        if is_missing {
            return Err("git: нет такой программы".into());
        }
        if arguments.contains(&self.failing) {
            return Err("нет ответа".into());
        }

        pepe_lib::vcs::git::run(dir, arguments, limit)
    }

    /// Команда пользователя: настоящая, с автором сценария вместо настроек машины.
    pub fn run_for_user(
        &mut self,
        dir: &Path,
        arguments: &[&str],
        input: Option<&str>,
        observer: &Observer,
    ) -> Result<UserResult, String> {
        self.calls.push(arguments.join(" "));
        if arguments.contains(&self.failing) {
            return Err("нет ответа".into());
        }
        let author = ["-c", "user.name=Мария Котова", "-c", "user.email=m@k"];
        let arguments = [&author[..], arguments].concat();

        run_for_user(dir, &arguments, input, GIT_LIMIT, observer)
    }

    pub fn object(&self, dir: &Path, name: &str) -> Result<Object, String> {
        self.objects.read(dir, name, GIT_LIMIT)
    }

    pub fn checkout(&mut self, root: &Path, name: &str, is_remote: bool) -> Result<(), String> {
        self.calls.push(format!("checkout {name} {is_remote}"));
        let arguments = ["checkout", name, "--"];
        let result = pepe_lib::vcs::user_command::call_for_user(root, &arguments, GIT_LIMIT);

        result.map(drop)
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

/// Исполняет команду git в каталоге проекта с одними и теми же автором и временем.
pub fn git(h: &Harness, arguments: &[&str]) {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(h.path(""))
        // Настройки машины (подпись коммитов, свои хуки) сценарию мешают.
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Мария Котова")
        .env("GIT_AUTHOR_EMAIL", "m@k")
        .env("GIT_COMMITTER_NAME", "Мария Котова")
        .env("GIT_COMMITTER_EMAIL", "m@k")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .output()
        .expect("git");
    assert!(output.status.success(), "{arguments:?}: {output:?}");
}

/// Открывает окно проекта `files`, который лежит в репозитории на ветке `trunk` с одним коммитом.
pub fn repo(files: &[(&str, &str)], reversed: bool) -> Harness {
    let mut h = Harness::not_started(files, reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    h.begin();

    h
}

/// Исполняет сценарий в репозитории при обоих порядках доставки.
pub(super) fn both_repo(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = repo(files, reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Цвет первого текста `text`, нарисованного в области `area`.
fn text_color(h: &Harness, area: &AreaKey, text: &str) -> Option<u32> {
    let draw_list = h.exec.drawn(area).next()?;
    let texts = draw_list.texts();

    texts.iter().find(|it| it.text == text).map(|it| it.color)
}

/// Все тексты, нарисованные в области.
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
        let title_texts = words(h, &WINDOW_BACKGROUND);
        assert!(
            !title_texts.iter().any(|it| it == "trunk"),
            "{title_texts:?}"
        );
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
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.work();
        let theme = &DEFAULT_STYLE.theme;
        let tab_bar = h.tab_bar(0);
        assert_eq!(text_color(h, &tab_bar, "b.txt"), Some(theme.modified));
        assert_eq!(text_color(h, &tab_bar, "c.txt"), Some(theme.untracked));
        assert_ne!(text_color(h, &tab_bar, "a.txt"), Some(theme.modified));
    });
}

#[test]
fn the_cursor_line_is_signed_with_its_author() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let text_area = h.text_area("a.txt");
        let texts = words(h, &text_area);
        let author_note = texts.iter().find(|it| it.starts_with("Мария Котова, "));
        assert!(
            author_note.is_some_and(|it| it.ends_with("· начало")),
            "{texts:?}"
        );
    });
}

/// Подпись в конце строки, на которой стоит курсор: номер строки и текст.
fn line_note(h: &Harness, name: &str) -> Option<(usize, String)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Vcs, h.path(name)))?;

    decorations.line_end_note.clone()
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
        h.return_to_window();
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
        assert!(line_note(h, "a.txt").is_some_and(|(line, _)| line == 0));
        h.key("Enter");
        h.work();
        assert_eq!(
            line_note(h, "a.txt").map(|(line, _)| line),
            Some(1),
            "строка уехала"
        );
        h.key("Up");
        assert_eq!(line_note(h, "a.txt"), None, "у новой строки автора нет");
    });
}

/// Указатель над подписью автора - обычная стрелка, и определяется там сама подпись, а не текст.
/// Правее подписи снова текст.
#[test]
fn note_of_the_line_is_a_spot_of_its_own() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let (_, note_text) = line_note(h, "a.txt").expect("подпись");
        let text_area = h.text_area("a.txt");
        let note_start: String = note_text.chars().take(6).collect();
        let rows = h.rows(&text_area);
        let (rect, _) = rows
            .iter()
            .find(|(_, it)| it.starts_with(&note_start))
            .expect("подпись нарисована");
        let hover_at = |h: &mut Harness, x: f64| {
            h.exec.move_pointer(Point {
                x,
                y: rect.y + rect.height / 2.0,
            });
            let hovered_spot = h
                .see::<PointerTarget>(&())
                .and_then(|target| target.hovered.clone());

            (hovered_spot.map(|(_, spot)| spot), h.exec.cursor_icon())
        };
        let over_note = hover_at(h, rect.x + rect.width / 2.0);
        assert_eq!(
            over_note,
            (Some(HitSpot::LineEndNote(0)), CursorIcon::Default)
        );
        let after_note = hover_at(h, rect.x + rect.width + 20.0);
        assert_eq!(after_note, (Some(HitSpot::Text), CursorIcon::Text));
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
        assert_eq!(line_note(h, "a.txt"), None, "строка не записана в git");
        let tab_bar = h.tab_bar(0);
        assert_eq!(
            text_color(h, &tab_bar, "a.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
    });
}

#[test]
fn a_change_inside_git_asks_the_states_again() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        h.open("b.txt", false);
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let tab_bar = h.tab_bar(0);
        assert_eq!(
            text_color(h, &tab_bar, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        git(h, &["commit", "-q", "-am", "второй"]);
        h.watched(&[".git/index"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert_ne!(
            text_color(h, &tab_bar, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
    });
}

#[test]
fn folders_with_changes_inside_are_painted_in_the_tree() {
    let files = &[("src/x.txt", "x\n"), ("a.txt", "a\n")];
    both_repo(files, |h| {
        std::fs::write(h.path("src/x.txt"), "y\n").unwrap();
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(text_color(h, &TREE, "src"), Some(theme.modified));
        assert_eq!(text_color(h, &TREE, "a.txt"), Some(theme.text));
        let settings = pepe_lib::config::settings::Settings {
            changed_folders: false,
            ..Default::default()
        };
        h.exec
            .send(crate::config::msg::ConfigMsg::Settings(Box::new(settings)));
        h.settle();
        assert_eq!(
            text_color(h, &TREE, "src"),
            Some(theme.text),
            "настройка выключена"
        );
    });
}

/// Окно просмотра проекта `files`: изменения - файлы `changed` из второго коммита, показанные
/// относительно первого.
fn review_window(files: &[(&str, &str)], changed: &[(&str, &str)], reversed: bool) -> Harness {
    let mut h = Harness::not_started(files, reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    let base_output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(h.path(""))
        .output()
        .expect("git");
    let base_output = String::from_utf8_lossy(&base_output.stdout)
        .trim()
        .to_owned();
    for (name, text) in changed {
        std::fs::write(h.path(name), text).unwrap();
    }
    git(&h, &["commit", "-q", "--allow-empty", "-am", "ветка"]);
    h.begin();
    let label = Some("ветка".into());
    h.exec.send(VcsMsg::ReviewWindow {
        base: base_output,
        label,
    });
    h.settle();

    h
}

fn both_reviews(changed: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    let files = &[("a.txt", "1\n2\n3\n4\n5\n6\n"), ("b.txt", "б\n")];
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = review_window(files, changed, reversed);
        scenario(&mut h);
        h.check();
    }
}

fn caret_line(h: &Harness, name: &str) -> usize {
    h.see::<Caret>(&h.path(name))
        .map_or(0, |caret| caret.position.line)
}

#[test]
fn the_review_window_shows_what_it_reviews_and_paints_changed_files() {
    both_reviews(&[("b.txt", "в\n")], |h| {
        assert!(
            words(h, &WINDOW_BACKGROUND).contains(&"ветка".into()),
            "{:?}",
            words(h, &WINDOW_BACKGROUND)
        );
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.work();
        let tab_bar = h.tab_bar(0);
        assert_eq!(
            text_color(h, &tab_bar, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        assert_ne!(
            text_color(h, &tab_bar, "a.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        h.click_label(&WINDOW_BACKGROUND, "ветка");
        h.work();
        let input_line = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::InputLine,
        };
        assert!(
            words(h, &input_line).is_empty(),
            "ветку окна просмотра не сменить"
        );
    });
}

/// Файл перечитали с диска, пока git отвечал об изменённых строках: их спрашивают заново. Строка без
/// коммита тоже изменённая.
#[test]
fn changes_are_asked_again_when_the_file_was_reread_meanwhile() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        let diff_work = open_and_hold(h, "diff");
        h.change_on_disk("a.txt", "1\n2\nтри\n4\n5\n6\n7\n");
        let finished_diff = diff_work.run(&*h.system);
        h.exec.work_finished(finished_diff);
        h.settle();
        assert_eq!(h.text("a.txt"), "1\n2\nтри\n4\n5\n6\n7\n");
        let decorations = h.see::<Decorations>(&(ComponentId::Vcs, h.path("a.txt")));
        assert_eq!(decorations.unwrap().changed_lines[..], [2, 6]);
    });
}

#[test]
fn a_reviewed_text_opens_on_its_first_change_and_f7_walks_the_changes() {
    both_reviews(
        &[("a.txt", "1\nдва\n3\nчетыре\n5\nшесть\n")],
        |h| {
            h.open("a.txt", false);
            h.work();
            assert_eq!(caret_line(h, "a.txt"), 1, "первое изменённое место");
            h.key("F7");
            assert_eq!(caret_line(h, "a.txt"), 3);
            h.key("F7");
            assert_eq!(caret_line(h, "a.txt"), 5);
            h.key("F7");
            assert_eq!(caret_line(h, "a.txt"), 1, "по кругу");
            h.key("Shift+F7");
            assert_eq!(caret_line(h, "a.txt"), 5);
        },
    );
}

#[test]
fn f7_without_changes_says_so() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        h.key("F7");
        assert_eq!(caret_line(h, "a.txt"), 0);
        let message = h.see::<Notice>(&()).cloned().flatten().map(|it| it.text);
        assert_eq!(message.as_deref(), Some(t(UiText::NoChangedLines)));
    });
}

#[test]
fn authors_of_an_earlier_revision_are_moved_to_the_text() {
    both_repo(FILES, |h| {
        h.ask_open("a.txt", false);
        // Текст прочитан и показан, а вопрос об авторах ещё ждёт.
        let finished_reads = h.run_works();
        h.finish(finished_reads);
        h.key("Enter");
        h.work();
        assert_eq!(line_note(h, "a.txt").map(|(line, _)| line), Some(1));
        h.key("Up");
        assert_eq!(line_note(h, "a.txt"), None, "новая строка - без автора");
    });
}

#[test]
fn only_the_shown_text_of_the_active_pane_is_signed() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.work();
        assert_eq!(line_note(h, "a.txt"), None);
        assert!(line_note(h, "b.txt").is_some());
    });
}

#[test]
fn the_authors_column_moves_the_text_and_signs_committed_lines() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let text_area = h.text_area("a.txt");
        let text_left = |h: &Harness| place_of(&h.exec, &text_area).map(|it| it.x);
        let initial_left = text_left(h).unwrap();
        h.key("Ctrl+Alt+A");
        h.work();
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            f64::from(AUTHORS_WIDTH),
            "текст подвинут колонкой"
        );
        let authors_column = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.txt")),
        };
        assert_eq!(
            words(h, &authors_column).len(),
            4,
            "автор и дата у каждой строки"
        );
        let items = h.exec.drawn(&authors_column).flat_map(|it| it.items());
        let clip_rights: Vec<usize> = items
            .filter_map(|it| match it {
                Item::BeginClip(area) => Some(area.left + area.width),
                _ => None,
            })
            .collect();
        let text_start = text_left(h).unwrap() as usize;
        assert!(
            !clip_rights.is_empty()
                && clip_rights
                    .iter()
                    .all(|&clip_right| clip_right <= text_start),
            "над текстом колонка не рисуется: {clip_rights:?} {text_start}"
        );
        let column_place = place_of(&h.exec, &authors_column).unwrap();
        // За границу колонки можно взяться и над текстом: место для этого заходит на
        // `DIVIDER_GRAB_WIDTH` правее края.
        let divider_point = Point {
            x: text_left(h).unwrap() + 2.0,
            y: column_place.y + 10.0,
        };
        h.exec.press(divider_point, Button::Left);
        let drag_end = Point {
            x: divider_point.x + 50.0,
            ..divider_point
        };
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        let expected_width = f64::from(AUTHORS_WIDTH) + 52.0;
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            expected_width,
            "колонку дотянули"
        );
        let text_point = Point {
            x: text_left(h).unwrap() + f64::from(DIVIDER_GRAB_WIDTH) + 1.0,
            ..divider_point
        };
        h.exec.press(text_point, Button::Left);
        h.exec.move_pointer(Point {
            x: text_point.x + 50.0,
            ..text_point
        });
        h.exec.release(text_point, Button::Left);
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            expected_width,
            "дальше места перетаскивания - текст"
        );
        let new_divider_point = Point {
            x: text_left(h).unwrap() - f64::from(DIVIDER_GRAB_WIDTH),
            ..divider_point
        };
        h.exec.press(new_divider_point, Button::Left);
        let drag_end = Point {
            x: column_place.x,
            ..new_divider_point
        };
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            f64::from(AUTHORS_MIN),
            "не уже предела"
        );
        h.key("Ctrl+Alt+A");
        assert_eq!(text_left(h).unwrap(), initial_left, "колонки нет");
        assert!(words(h, &authors_column).is_empty());
    });
}
/// Колесо над шапкой и подвалом панели прокручивает показанный в ней список.
#[test]
fn the_wheel_over_the_panel_head_and_foot_scrolls_the_list() {
    let names: Vec<String> = (0..40).map(|number| format!("f{number:02}.txt")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "б\n")).collect();
    let changed: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "в\n")).collect();
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let h = &mut review_window(&files, &changed, reversed);
        h.key("Ctrl+Shift+M");
        h.work();
        let changes_list = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        let first_row = |h: &Harness| words(h, &changes_list).first().cloned();
        let initial_row = first_row(h);
        assert!(initial_row.is_some());
        let panel_place = place_of(&h.exec, &crate::files::view::PANEL).unwrap();
        let head_point = Point {
            x: panel_place.x + 100.0,
            y: panel_place.y + 5.0,
        };
        h.wheel(head_point, 3.0);
        h.wait(1000);
        assert_ne!(first_row(h), initial_row, "над шапкой");
        let scrolled_row = first_row(h);
        let foot_point = Point {
            x: panel_place.x + 100.0,
            y: panel_place.y + panel_place.height - 5.0,
        };
        h.wheel(foot_point, -3.0);
        h.wait(1000);
        assert_ne!(first_row(h), scrolled_row, "над подвалом");
        h.check();
    }
}

#[test]
fn the_review_window_lists_its_changed_files_in_the_panel() {
    both_reviews(&[("b.txt", "в\n")], |h| {
        h.key("Ctrl+Shift+M");
        h.work();
        let changes_list = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        assert_eq!(words(h, &changes_list), ["M  b.txt"]);
        // Показанный сегмент шапки ярче другого.
        let is_segment_on = |h: &Harness, label| {
            let theme = h.exec.views().style().theme;
            let draw_list = h.exec.drawn(&PANEL).next().unwrap();
            let texts = draw_list.texts();
            let label = texts.iter().find(|it| it.text == t(label)).unwrap();
            assert!([theme.text, theme.muted].contains(&label.color));

            label.color == theme.text
        };
        let segments = [UiText::Files, UiText::Changes];
        assert_eq!(segments.map(|label| is_segment_on(h, label)), [false, true]);
        h.key("Esc");
        assert!(words(h, &changes_list).is_empty(), "Esc убирает список");
        assert_eq!(segments.map(|label| is_segment_on(h, label)), [true, false]);
        let active_file = |h: &Harness| {
            let shown_files = h.see::<crate::panes::view::ShownFiles>(&());

            shown_files.and_then(|it| it.active().cloned())
        };
        h.key("Ctrl+Shift+M");
        h.work();
        h.key("Enter");
        h.work();
        assert_eq!(active_file(h), Some(h.path("b.txt")));
        h.close("b.txt");
        h.click_label(&changes_list, "M  b.txt");
        h.work();
        assert_eq!(active_file(h), Some(h.path("b.txt")), "нажатие открывает");
    });
}

#[test]
fn the_changes_segment_with_its_count_is_always_in_the_review_panel() {
    both_reviews(&[("b.txt", "в\n")], |h| {
        let panel_texts = |h: &Harness| words(h, &crate::files::view::PANEL);
        // Число изменений нарисовано приглушённым цветом, поэтому `words` его не возвращает.
        let draw_list = h.exec.drawn(&crate::files::view::PANEL).next().unwrap();
        let texts: Vec<String> = draw_list
            .texts()
            .iter()
            .map(|it| it.text.to_owned())
            .collect();
        let label_index = texts.iter().position(|it| it == t(UiText::Changes));
        let count = label_index.and_then(|label_index| texts.get(label_index + 1));
        assert_eq!(count.map(String::as_str), Some("1"), "{texts:?}");
        let changes_list = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        assert!(words(h, &changes_list).is_empty(), "список - по просьбе");
        h.click_label(&crate::files::view::PANEL, t(UiText::Changes));
        h.work();
        assert_eq!(
            words(h, &changes_list),
            ["M  b.txt"],
            "сегмент открывает список"
        );
        h.click_label(&crate::files::view::PANEL, t(UiText::Files));
        assert!(
            words(h, &changes_list).is_empty(),
            "сегмент \"Файлы\" - снова дерево"
        );
        assert!(
            panel_texts(h).contains(&t(UiText::Changes).to_owned()),
            "сегмент остался"
        );
    });
}

/// Список изменений открывается и поверх списка чатов, а сегмент "Файлы" закрывает оба.
#[test]
fn files_segment_closes_the_lists_opened_over_each_other() {
    both_reviews(&[("b.txt", "в\n")], |h| {
        let changes = panel_list_area(ComponentId::Vcs);
        let chats = panel_list_area(ComponentId::ClaudeChats);
        let chats_dir = chat::transcripts_dir().unwrap();
        std::fs::create_dir_all(&chats_dir).unwrap();
        std::fs::write(chats_dir.join("чат.md"), "# Claude: /p\n\n> раз\n").unwrap();
        h.exec.send(ClaudeChatsMsg::List);
        h.settle();
        assert!(h.visible(&chats));
        h.key("Ctrl+Shift+M");
        h.work();
        assert!(h.visible(&changes) && !h.visible(&chats));
        h.click_label(&PANEL, t(UiText::Files));
        assert!(h.visible(&TREE));
        assert!(!h.visible(&changes) && !h.visible(&chats));
    });
}

#[test]
fn a_project_window_has_no_changes_segment() {
    both_repo(FILES, |h| {
        let panel_texts = words(h, &crate::files::view::PANEL);
        assert!(
            !panel_texts.contains(&t(UiText::Changes).to_owned()),
            "{panel_texts:?}"
        );
    });
}

#[test]
fn a_review_without_changes_says_so() {
    both_reviews(&[], |h| {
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
    both_reviews(&[("b.txt", "в\n")], |h| {
        h.key("Ctrl+Shift+M");
        h.work();
        let changes_list = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        assert!(!words(h, &changes_list).is_empty());
        std::fs::create_dir(h.path("другой")).unwrap();
        h.exec.set_project(h.path("другой"));
        h.settle();
        assert!(words(h, &changes_list).is_empty());
        assert!(
            h.see::<crate::files::view::PanelList>(&ComponentId::Vcs)
                .is_none()
        );
    });
}

#[test]
fn a_moved_cursor_stays_when_the_changes_come() {
    both_reviews(&[("a.txt", "1\nдва\n3\n4\n5\n6\n")], |h| {
        h.ask_open("a.txt", false);
        let finished_reads = h.run_works();
        h.finish(finished_reads);
        h.key("Down");
        h.key("Down");
        h.work();
        assert_eq!(caret_line(h, "a.txt"), 2, "курсор уже двигали");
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
        let tab_bar = h.tab_bar(0);
        assert_eq!(
            text_color(&h, &tab_bar, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        h.check();
    }
}

/// Изменённые строки не получены от сервера: об этом сказано, а следующая правка спрашивает снова.
#[test]
fn changes_not_received_are_told_about_and_asked_again() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        h.git(|git| git.failing = "diff");
        h.open("a.txt", false);
        let (notice, tone) = h.notice().expect("отказ git");
        assert!(notice.contains("a.txt"), "{notice}");
        assert_eq!(tone, Tone::Error);
        h.git(|git| git.failing = "");
        h.key("Ctrl+End");
        h.key("x");
        h.settle();
        let decorations = h.see::<Decorations>(&(ComponentId::Vcs, h.path("a.txt")));
        assert_eq!(decorations.unwrap().changed_lines[..], [2]);
    });
}

/// Список изменённых файлов не получен: вместо пустого списка сказано о причине.
#[test]
fn list_of_changes_not_received_is_told_about() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        h.git(|git| git.failing = "diff");
        h.exec.send(VcsMsg::OpenReview);
        h.settle();
        assert_eq!(h.notice().unwrap().0, t(UiText::ChangedFilesUnknown));
        assert!(!h.visible(&panel_list_area(ComponentId::Vcs)));
    });
}

/// О файле вне рабочего каталога просмотра git не спрашивают: отказ ничего не значил бы.
#[test]
fn file_outside_the_review_is_not_asked_about() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        let outside = h.state_file("чужой.txt");
        std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
        std::fs::write(&outside, "чужой\n").unwrap();
        h.exec.send(TextsMsg::Open {
            path: outside,
            at: None,
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
        h.settle();
        assert_eq!(h.notice(), None);
    });
}

/// Правка записана, но без коммита: отметки стоят у строк самого файла, а не последнего коммита.
#[test]
fn changes_of_a_review_follow_the_saved_file() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        std::fs::write(h.path("a.txt"), "ноль\n1\n2\nтри\n4\n5\n6\n").unwrap();
        h.open("a.txt", false);
        let decorations = h.see::<Decorations>(&(ComponentId::Vcs, h.path("a.txt")));
        assert_eq!(decorations.unwrap().changed_lines[..], [0, 3]);
    });
}

/// Git не ответил о состояниях файлов: имена остаются раскрашенными.
#[test]
fn colours_stay_when_git_does_not_answer() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let modified = Some(DEFAULT_STYLE.theme.modified);
        assert_eq!(text_color(h, &TREE, "b.txt"), modified);
        h.git(|git| git.failing = "status");
        h.watched(&[".git/index"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert_eq!(text_color(h, &TREE, "b.txt"), modified);
    });
}

/// У проекта из подкаталога и у рабочей копии `git worktree` слежка идёт за каталогом, где git
/// хранит их HEAD и индекс.
#[test]
fn real_git_directories_are_watched() {
    for (project, watched) in [
        ("src", &[".git"][..]),
        ("копия", &[".git/worktrees/копия", ".git"]),
    ] {
        for reversed in [false, true] {
            let dir = Harness::folder(&[("src/x.txt", "x\n"), (".gitignore", "копия\n")]);
            let window = super::harness::window(WIDTH, HEIGHT);
            let mut h = Harness::with_root(dir.clone(), dir.join(project), window, reversed);
            git(&h, &["init", "-q", "-b", "trunk"]);
            git(&h, &["add", "-A"]);
            git(&h, &["commit", "-q", "-m", "начало"]);
            if project == "копия" {
                git(&h, &["worktree", "add", "-q", "-b", "side", "копия"]);
            }
            h.begin();
            let dirs: Vec<PathBuf> = h.watched_dirs();
            for name in watched {
                assert!(dirs.contains(&dir.join(name)), "{name}: {dirs:?}");
            }
            let changed = dir.join(project).join(if project == "src" {
                "x.txt"
            } else {
                "src/x.txt"
            });
            std::fs::write(changed, "y\n").unwrap();
            h.watched(&[&format!("{}/index", watched[0])]);
            h.settle();
            h.advance_and_wake(STATUS_DELAY);
            h.settle();
            let name = if project == "src" { "x.txt" } else { "src" };
            let modified = Some(DEFAULT_STYLE.theme.modified);
            assert_eq!(text_color(&h, &TREE, name), modified, "{project}");
        }
    }
}
