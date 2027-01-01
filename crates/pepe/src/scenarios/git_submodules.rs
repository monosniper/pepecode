//! Сценарии подмодулей: метки и подсказка в дереве, строка сдвига в "Изменениях", вопрос перед
//! коммитом, состояния файлов из репозитория подмодуля.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_ui::{
    draw::{
        DEFAULT_STYLE, Item,
        parts::{ChangesSpot, CommitGuardButton, TooltipCard},
    },
    git_status::{GitStatus, SubmoduleState},
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

use super::{
    git_changes::choose_in_commit_menu,
    git_diffs::page_words,
    harness::Harness,
    vcs::{git_command, press, refresh, text_color, words, write},
};
use crate::{
    changes::view::ChangedFiles,
    diffs::msg::{CompareRequest, ComparedFile, ComparedSource, DiffsMsg, StartAt},
    exec::{
        ComponentId,
        input::{Button, CursorIcon, HitSpot, TOOLTIP_DELAY, TooltipText},
        view::{AreaId, AreaKey, PointerTarget, Tooltip},
    },
    files::view::{ExpandedFolders, TREE, panel_list_area},
    popup::view::OpenMenu,
    vcs::view::Repository,
};

const TAB: AreaKey = panel_list_area(ComponentId::Changes);
const GUARD: AreaKey = AreaKey {
    component: ComponentId::Changes,
    area: AreaId::CommitGuard,
};

fn git_in(directory: &Path, arguments: &[&str]) -> String {
    let arguments = [&["-c", "protocol.file.allow=always"], arguments].concat();
    let output = git_command(directory, &arguments).output().expect("git");
    assert!(output.status.success(), "{arguments:?}: {output:?}");

    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

/// Каталог рядом с проектом, где лежит репозиторий, который подключён подмодулем.
fn origin(h: &Harness) -> PathBuf {
    let project = h.path("");
    let name = project.file_name().unwrap().to_string_lossy().into_owned();

    project.with_file_name(format!("{name}-подмодуль"))
}

/// Проект с файлом `a.txt` и подмодулем `libs/sub`, у которого два коммита: записан первый.
fn with_submodule(is_order_reversed: bool) -> Harness {
    let mut h = Harness::not_started(&[("a.txt", "а\n")], is_order_reversed);
    let origin = origin(&h);
    std::fs::create_dir_all(origin.join("src")).unwrap();
    std::fs::write(origin.join("in.txt"), "раз\nдва\n").unwrap();
    std::fs::write(origin.join("src/deep.txt"), "г\n").unwrap();
    git_in(&origin, &["init", "-q", "-b", "trunk"]);
    git_in(&origin, &["add", "-A"]);
    git_in(&origin, &["commit", "-q", "-m", "первый"]);
    let project = h.path("");
    git_in(&project, &["init", "-q", "-b", "trunk"]);
    let origin_path = origin.to_string_lossy().into_owned();
    let add = ["submodule", "--quiet", "add", &origin_path, "libs/sub"];
    git_in(&project, &add);
    git_in(&project, &["add", "-A"]);
    git_in(&project, &["commit", "-q", "-m", "начало"]);
    h.begin();
    h.resize(1000.0, 700.0);

    h
}

/// Каталог, который удаляется и после упавшего сценария.
struct Removed(PathBuf);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Исполняет сценарий в проекте с подмодулем при обоих порядках доставки.
fn both(scenario: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = with_submodule(is_order_reversed);
        let _origin = Removed(origin(&h));
        scenario(&mut h);
        h.check();
    }
}

/// Записывает в подмодуле новый коммит: он больше не на записанном.
fn shift(h: &Harness) {
    let submodule = h.path("libs/sub");
    std::fs::write(submodule.join("in.txt"), "раз\n2\n").unwrap();
    git_in(&submodule, &["commit", "-q", "-am", "второй"]);
}

fn short_head(h: &Harness, name: &str) -> String {
    git_in(&h.path(name), &["rev-parse", "HEAD"])[..7].to_owned()
}

fn recorded(h: &Harness) -> String {
    git_in(&h.path(""), &["rev-parse", "HEAD:libs/sub"])[..7].to_owned()
}

fn state(h: &Harness) -> Option<SubmoduleState> {
    let submodules = &h.see::<Repository>(&())?.submodules;

    submodules.first().map(|submodule| submodule.state())
}

/// Раскрывает или сворачивает директорию щелчком по её строке.
fn toggle(h: &mut Harness, name: &str) {
    h.click_row(name);
    h.settle();
}

fn has_text(h: &Harness, area: &AreaKey, text: &str) -> bool {
    words(h, area).iter().any(|it| it == text)
}

/// Короткий `git status` проекта.
fn status(h: &Harness) -> Vec<String> {
    let output = git_in(&h.path(""), &["status", "--short"]);

    output.lines().map(str::to_owned).collect()
}

fn tooltip_card(h: &mut Harness, name: &str) -> Option<Arc<TooltipCard>> {
    let at = h.row(name);
    h.exec.move_pointer(at);
    h.advance_and_wake(TOOLTIP_DELAY);

    match &h.see::<Tooltip>(&())?.as_ref()?.text {
        TooltipText::Card(card) => Some(Arc::clone(card)),
        _ => None,
    }
}

fn card_values(card: &TooltipCard) -> Vec<&str> {
    card.lines.iter().map(|line| line.value.as_str()).collect()
}

/// Открывает вкладку "Изменения" с набранным сообщением и клавишами в нём.
fn open_with_message(h: &mut Harness, message: &str) {
    refresh(h);
    press(h, "Ctrl+K");
    h.type_in(message);
    h.settle();
}

#[test]
fn recorded_submodule_is_a_folder_with_its_own_icon() {
    both(|h| {
        toggle(h, "libs");
        assert_eq!(state(h), Some(SubmoduleState::Recorded));
        for label in [UiText::SubmoduleShifted, UiText::SubmoduleMissing] {
            assert!(!has_text(h, &TREE, t(label)));
        }
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(text_color(h, &TREE, "sub"), Some(theme.text));
        let has_icon = |h: &Harness| {
            let items = h.exec.drawn(&TREE).next().unwrap().items();
            let is_git = |item: &Item| matches!(item, Item::Icon { icon, .. } if *icon == pepe_ui::draw::Icon::LogoGit);

            items.iter().any(is_git)
        };
        assert!(has_icon(h));
        let card = tooltip_card(h, "libs/sub").expect("подсказка подмодуля");
        assert_eq!(card.title.1, "libs/sub");
        let recorded = recorded(h);
        let origin = origin(h).to_string_lossy().into_owned();
        assert_eq!(card_values(&card), [&*origin, &recorded, &recorded]);
        assert!(card.note.is_empty());
        assert!(tooltip_card(h, "a.txt").is_none(), "у файла карточки нет");
        // Внутрь заходят как в обычную директорию.
        toggle(h, "libs/sub");
        assert!(
            h.tree().iter().any(|row| row.contains("in.txt")),
            "{:?}",
            h.tree()
        );
    });
}

#[test]
fn shifted_submodule_names_both_commits() {
    both(|h| {
        toggle(h, "libs");
        shift(h);
        refresh(h);
        assert_eq!(state(h), Some(SubmoduleState::Shifted));
        let modified = Some(DEFAULT_STYLE.theme.modified);
        assert_eq!(text_color(h, &TREE, "sub"), modified);
        let label = t(UiText::SubmoduleShifted);
        assert_eq!(text_color(h, &TREE, label), modified);
        assert_eq!(text_color(h, &TREE, "M"), modified);
        let card = tooltip_card(h, "libs/sub").expect("подсказка подмодуля");
        let (old, new) = (recorded(h), short_head(h, "libs/sub"));
        assert_ne!(old, new);
        assert_eq!(card_values(&card)[1..], [&*old, &new]);
        assert_eq!(card.aside, label);
        assert_eq!(card.note, [(false, t(UiText::SubmoduleShiftNote))]);
        let tooltip = AreaKey::new(ComponentId::Layout, AreaId::Tooltip);
        assert!(words(h, &tooltip).contains(&new), "карточка нарисована");
        // Добавленный в индекс сдвиг остаётся сдвигом, пока его не закоммитят.
        git_in(&h.path(""), &["add", "libs/sub"]);
        refresh(h);
        assert_eq!(state(h), Some(SubmoduleState::Shifted));
        git_in(&h.path(""), &["commit", "-q", "-m", "сдвиг"]);
        refresh(h);
        assert_eq!(state(h), Some(SubmoduleState::Recorded));
    });
}

/// Каталог git у подмодуля пропал: он не выглядит чистым, а карточка говорит, что ответа нет.
#[test]
fn submodule_without_an_answer_is_not_taken_for_a_clean_one() {
    both(|h| {
        toggle(h, "libs");
        let link = h.path("libs/sub/.git");
        let old_link = std::fs::read(&link).unwrap();
        std::fs::write(&link, "gitdir: /нет такого каталога\n").unwrap();
        refresh(h);
        assert_eq!(state(h), Some(SubmoduleState::Unknown));
        let label = t(UiText::SubmoduleUnknown);
        assert!(has_text(h, &TREE, label));
        let card = tooltip_card(h, "libs/sub").expect("подсказка подмодуля");
        assert_eq!(card.aside, label);
        assert_eq!(card.lines[2].value, t(UiText::SubmoduleUnknownCommit));
        assert_eq!(card.note, [(false, t(UiText::SubmoduleUnknownNote))]);
        std::fs::write(&link, old_link).unwrap();
        refresh(h);
        assert_eq!(state(h), Some(SubmoduleState::Recorded));
    });
}

#[test]
fn submodule_that_was_not_fetched_does_not_open() {
    both(|h| {
        git_in(
            &h.path(""),
            &["submodule", "--quiet", "deinit", "-f", "libs/sub"],
        );
        refresh(h);
        toggle(h, "libs");
        assert_eq!(state(h), Some(SubmoduleState::Missing));
        let label = t(UiText::SubmoduleMissing);
        assert!(has_text(h, &TREE, label));
        assert_eq!(text_color(h, &TREE, "sub"), Some(DEFAULT_STYLE.theme.dim));
        let card = tooltip_card(h, "libs/sub").expect("подсказка подмодуля");
        assert_eq!(card.lines[2].value, t(UiText::SubmoduleNoCommit));
        assert!(
            card.note
                .iter()
                .any(|(_, text)| *text == "git submodule update --init")
        );
        let rows = h.tree();
        toggle(h, "libs/sub");
        press(h, "Right");
        assert_eq!(h.tree().len(), rows.len());
        assert!(!h.tree().iter().any(|row| row.contains("in.txt")));
        let expanded = h.see::<ExpandedFolders>(&()).unwrap();
        assert!(!expanded.contains(&h.path("libs/sub")), "{expanded:?}");
        // Скачали в терминале: метка пропадает, директория раскрывается.
        git_in(&h.path(""), &["submodule", "--quiet", "update", "--init"]);
        refresh(h);
        assert_eq!(state(h), Some(SubmoduleState::Recorded));
        assert!(!has_text(h, &TREE, label));
        press(h, "Right");
        assert!(
            h.tree().iter().any(|row| row.contains("in.txt")),
            "{:?}",
            h.tree()
        );
    });
}

/// Правки внутри подмодуля красят только его файлы: ни он сам, ни директории над ним не изменены.
#[test]
fn files_of_a_submodule_have_the_state_of_its_own_repository() {
    both(|h| {
        for name in ["libs", "libs/sub", "libs/sub/src"] {
            toggle(h, name);
        }
        write(h, "libs/sub/src/deep.txt", "д\n");
        write(h, "libs/sub/new.txt", "н\n");
        refresh(h);
        let theme = &DEFAULT_STYLE.theme;
        let color = |name: &str| text_color(h, &TREE, name);
        assert_eq!(color("deep.txt"), Some(theme.modified));
        assert_eq!(color("src"), Some(theme.modified));
        assert_eq!(color("new.txt"), Some(theme.untracked));
        assert_eq!(color("in.txt"), Some(theme.text));
        assert_eq!(color("sub"), Some(theme.text));
        assert_eq!(color("libs"), Some(theme.text));
        assert_eq!(state(h), Some(SubmoduleState::Recorded));
        press(h, "Ctrl+K");
        assert!(!has_text(h, &TAB, "deep.txt"), "{:?}", words(h, &TAB));
    });
}

/// Полоса изменений файла подмодуля считается от его последнего коммита, а не от основного
/// репозитория.
#[test]
fn changed_lines_of_a_submodule_file_come_from_its_repository() {
    both(|h| {
        write(h, "libs/sub/in.txt", "раз\nправка\n");
        h.open("libs/sub/in.txt", false);
        h.settle();
        assert_eq!(h.changed_lines("libs/sub/in.txt"), [1]);
        git_in(&h.path("libs/sub"), &["commit", "-q", "-am", "второй"]);
        refresh(h);
        assert!(h.changed_lines("libs/sub/in.txt").is_empty());
        h.open("a.txt", false);
        h.settle();
        h.type_in("!");
        h.settle();
        assert_eq!(h.changed_lines("a.txt"), [0], "файл основного репозитория");
    });
}

/// Файл подмодуля сравнивается с коммитом своего репозитория.
#[test]
fn submodule_file_is_compared_with_its_own_commit() {
    both(|h| {
        write(h, "libs/sub/in.txt", "раз\nправка\n");
        h.open("libs/sub/in.txt", false);
        h.settle();
        h.exec.send(DiffsMsg::Compare(CompareRequest {
            source: ComparedSource::WorkingCopy,
            file: Some(ComparedFile {
                path: "libs/sub/in.txt".into(),
                original: None,
                status: GitStatus::Modified,
            }),
            start_at: StartAt::First,
            keeps_focus: false,
        }));
        h.settle();
        let words = page_words(h).join(" ");
        assert!(words.contains("правка") && words.contains("два"), "{words}");
    });
}

/// У переименованного в подмодуле файла прежняя версия - под прежним именем.
#[test]
fn renamed_submodule_file_is_compared_with_its_old_version() {
    both(|h| {
        git_in(&h.path("libs/sub"), &["mv", "in.txt", "moved.txt"]);
        refresh(h);
        h.exec.send(DiffsMsg::Compare(CompareRequest {
            source: ComparedSource::WorkingCopy,
            file: Some(ComparedFile {
                path: "libs/sub/moved.txt".into(),
                original: None,
                status: GitStatus::Modified,
            }),
            start_at: StartAt::First,
            keeps_focus: false,
        }));
        h.settle();
        let words = page_words(h).join(" ");
        assert!(words.contains(t(UiText::NothingToCompare)), "{words}");
    });
}

/// О переходе подмодуля на другой коммит говорит слежка за его каталогом git.
#[test]
fn checkout_inside_a_submodule_is_noticed() {
    both(|h| {
        let git_dir = h.path(".git/modules/libs/sub");
        assert!(
            h.watched_dirs().contains(&git_dir),
            "{:?}",
            h.watched_dirs()
        );
        toggle(h, "libs");
        shift(h);
        h.watched(&[".git/modules/libs/sub/HEAD"]);
        h.settle();
        h.advance_and_wake(crate::vcs::view::STATUS_DELAY);
        h.settle();
        assert_eq!(state(h), Some(SubmoduleState::Shifted));
    });
}

#[test]
fn shift_is_a_row_of_the_changes_and_goes_to_the_index_like_a_file() {
    both(|h| {
        shift(h);
        write(h, "a.txt", "б\n");
        refresh(h);
        press(h, "Ctrl+K");
        press(h, "Esc");
        let (old, new) = (recorded(h), short_head(h, "libs/sub"));
        let note = Phrase::SubmoduleShift {
            old: shown(old),
            new: shown(new),
        }
        .to_string();
        assert!(has_text(h, &TAB, &note), "{:?}", words(h, &TAB));
        assert_eq!(
            text_color(h, &TAB, "sub"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        let compared = h.see::<ChangedFiles>(&()).unwrap();
        let compared: Vec<_> = compared.iter().map(|file| file.path.shown().text).collect();
        assert_eq!(compared, ["a.txt"], "сравнение листает только файлы");
        let tabs = h.tabs();
        h.click_label(&TAB, "sub");
        h.settle();
        assert_eq!(h.tabs(), tabs, "сравнивать в подмодуле нечего");
        press(h, "Enter");
        assert_eq!(
            h.notice().map(|it| it.0),
            Some(t(UiText::SubmoduleHasNoText))
        );
        press(h, "Space");
        assert_eq!(status(h), [" M a.txt", "M  libs/sub"]);
        assert!(has_text(h, &TAB, &note), "в индексе та же строка");
        h.click_label(&TAB, "sub");
        press(h, "Space");
        assert_eq!(status(h), [" M a.txt", " M libs/sub"]);
    });
}

#[test]
fn menu_of_a_shift_has_nothing_to_open_or_revert() {
    both(|h| {
        shift(h);
        refresh(h);
        press(h, "Ctrl+K");
        let at = h.label(&TAB, "sub");
        h.click_at(at, Button::Right);
        let menu = h.see::<OpenMenu>(&()).expect("меню строки");
        let actions: Vec<&str> = menu.items.iter().map(|item| item.text.as_str()).collect();
        assert_eq!(actions.len(), 4, "{actions:?}");
        press(h, "Esc");
        assert_eq!(status(h), [" M libs/sub"]);
    });
}

fn guard_is_open(h: &Harness) -> bool {
    h.is_visible(&GUARD)
}

fn head_subject(h: &Harness) -> String {
    git_in(&h.path(""), &["log", "-1", "--format=%s"])
}

/// Готовит коммит, в котором рядом с файлом лежит сдвиг подмодуля, и нажимает "Закоммитить".
fn start_commit(h: &mut Harness) {
    shift(h);
    write(h, "a.txt", "б\n");
    git_in(&h.path(""), &["add", "-A"]);
    open_with_message(h, "правка");
    press(h, "Ctrl+Enter");
    assert!(guard_is_open(h));
    assert_eq!(head_subject(h), "начало", "коммита ещё нет");
}

#[test]
fn enter_unstages_the_shift_and_makes_no_commit() {
    both(|h| {
        start_commit(h);
        let texts = words(h, &GUARD);
        for text in [
            t(UiText::SubmoduleGuardTitle),
            "libs/sub",
            t(UiText::CommitWithShift),
        ] {
            assert!(texts.iter().any(|it| it == text), "{text}: {texts:?}");
        }
        press(h, "Enter");
        assert!(!guard_is_open(h));
        assert_eq!(status(h), ["M  a.txt", " M libs/sub"]);
        assert_eq!(head_subject(h), "начало");
        assert_eq!(
            h.notice().map(|it| it.0),
            Some(t(UiText::SubmoduleUnstaged))
        );
        assert_eq!(h.focus(), TAB);
        // Сдвига в индексе больше нет: второй раз не спрашивают, а сообщение осталось.
        press(h, "Ctrl+Enter");
        assert!(!guard_is_open(h));
        assert_eq!(head_subject(h), "правка");
        assert_eq!(status(h), [" M libs/sub"]);
    });
}

#[test]
fn shift_is_committed_when_it_is_meant() {
    both(|h| {
        start_commit(h);
        h.click_label(&GUARD, t(UiText::CommitWithShift));
        h.settle();
        assert!(!guard_is_open(h));
        assert_eq!(head_subject(h), "правка");
        assert!(status(h).is_empty());
        assert_eq!(recorded(h), short_head(h, "libs/sub"));
    });
}

#[test]
fn canceled_question_changes_nothing() {
    both(|h| {
        start_commit(h);
        let staged = ["M  a.txt", "M  libs/sub"];
        press(h, "Esc");
        assert!(!guard_is_open(h));
        assert_eq!(status(h), staged);
        press(h, "Ctrl+Enter");
        // Кнопки обходят стрелками и Tab: за последней идёт первая.
        press(h, "Tab");
        press(h, "Enter");
        assert!(!guard_is_open(h));
        assert_eq!(status(h), staged);
        press(h, "Ctrl+Enter");
        let at = h.label(&GUARD, t(UiText::Dismiss));
        h.exec.move_pointer(at);
        let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        let cancel = HitSpot::CommitGuard(CommitGuardButton::Cancel);
        assert_eq!(hovered, Some((GUARD, cancel)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(at, Button::Left);
        h.settle();
        assert!(!guard_is_open(h));
        assert_eq!(head_subject(h), "начало");
        assert!(
            words(h, &TAB).iter().any(|it| it == "правка"),
            "сообщение цело"
        );
    });
}

/// Сдвиг убрали из индекса в терминале, пока вопрос открыт: спрашивать больше не о чем.
#[test]
fn question_closes_when_the_shift_leaves_the_index() {
    both(|h| {
        start_commit(h);
        git_in(&h.path(""), &["reset", "-q", "--", "libs/sub"]);
        refresh(h);
        assert!(!guard_is_open(h));
        assert_eq!(head_subject(h), "начало");
    });
}

#[test]
fn amending_with_a_shift_asks_too() {
    both(|h| {
        shift(h);
        write(h, "a.txt", "б\n");
        git_in(&h.path(""), &["add", "-A"]);
        refresh(h);
        press(h, "Ctrl+K");
        choose_in_commit_menu(h, KeyAction::GitAmend.name());
        assert!(guard_is_open(h));
        press(h, "Enter");
        assert!(!guard_is_open(h));
        // Сдвиг убран из индекса, а коммит ждёт новой просьбы.
        assert_eq!(status(h), ["M  a.txt", " M libs/sub"]);
        let committed = |h: &Harness| git_in(&h.path(""), &["show", "HEAD:a.txt"]);
        assert_ne!(committed(h), "б");
        choose_in_commit_menu(h, KeyAction::GitAmend.name());
        h.settle();
        assert_eq!(status(h), [" M libs/sub"]);
        assert_eq!(committed(h), "б");
    });
}

/// Новый подмодуль - не сдвиг: о нём не спрашивают.
#[test]
fn new_submodule_is_committed_without_a_question() {
    both(|h| {
        let origin = origin(h).to_string_lossy().into_owned();
        let add = ["submodule", "--quiet", "add", &origin, "other"];
        git_in(&h.path(""), &add);
        open_with_message(h, "второй подмодуль");
        let note = Phrase::SubmoduleCommit(shown(short_head(h, "other"))).to_string();
        assert!(has_text(h, &TAB, &note), "{:?}", words(h, &TAB));
        press(h, "Ctrl+Enter");
        assert!(!guard_is_open(h));
        assert_eq!(head_subject(h), "второй подмодуль");
    });
}

/// Подмодули находятся и внутри подмодуля, а состояния файлов - из самого глубокого.
#[test]
fn nested_submodules_have_their_own_states() {
    both(|h| {
        let origin = origin(h).to_string_lossy().into_owned();
        let sub = h.path("libs/sub");
        git_in(&sub, &["submodule", "--quiet", "add", &origin, "inner"]);
        git_in(&sub, &["commit", "-q", "-am", "вложенный"]);
        git_in(&h.path(""), &["add", "-A"]);
        git_in(&h.path(""), &["commit", "-q", "-m", "сдвиг"]);
        write(h, "libs/sub/inner/in.txt", "раз\nтри\n");
        refresh(h);
        for name in ["libs", "libs/sub", "libs/sub/inner"] {
            toggle(h, name);
        }
        let submodules = &h.see::<Repository>(&()).unwrap().submodules;
        let paths: Vec<_> = submodules.iter().map(|it| it.path.shown().text).collect();
        assert_eq!(paths, ["libs/sub", "inner"]);
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(text_color(h, &TREE, "in.txt"), Some(theme.modified));
        assert_eq!(text_color(h, &TREE, "inner"), Some(theme.text));
        h.open("libs/sub/inner/in.txt", false);
        h.settle();
        assert_eq!(h.changed_lines("libs/sub/inner/in.txt"), [1]);
    });
}

/// Кнопка строки сдвига нажимается и переносит сдвиг в индекс.
#[test]
fn button_of_a_shift_row_moves_it_to_the_index() {
    both(|h| {
        shift(h);
        refresh(h);
        press(h, "Ctrl+K");
        let row = h.label(&TAB, "sub");
        let place = crate::exec::place_of(&h.exec, &TAB).unwrap();
        let mut button = None;
        for step in 1..place.width as i32 {
            let at = crate::exec::view::Point {
                x: place.x + place.width - f64::from(step),
                y: row.y + 6.0,
            };
            h.exec.move_pointer(at);
            let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
            if let Some((_, HitSpot::Changes(ChangesSpot::RowButton(_)))) = hovered {
                button = Some(at);
                break;
            }
        }
        h.click_at(button.expect("кнопка строки"), Button::Left);
        h.settle();
        assert_eq!(status(h), ["M  libs/sub"]);
    });
}
