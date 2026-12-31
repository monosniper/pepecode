//! Файлы с необычными именами: байты не из UTF-8, переводы строк, знаки направления письма.

use std::{
    fs,
    path::{Path, PathBuf},
};

use pepe_core::{diff::ChangeKind, merge_result::MergeSide};
use pepe_lib::{
    infra::util::write_program,
    platform::os_str,
    vcs::{
        path::RepoPath,
        test_repository::{odd_path, odd_paths, text_of, write_odd_files},
    },
};
use pepe_ui::{
    draw::{
        DEFAULT_STYLE, LineFill,
        parts::{MergeSpot, Tone},
    },
    git_status::{GitStatus, PathStatuses},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::{
    git_diffs::{has, page_words},
    git_merge::{MERGE, click},
    harness::{Harness, in_both_orders},
    vcs::{
        both_repo, git, git_command, git_output, git_refused, head, open_review, press, refresh,
        text_color, words,
    },
};
use crate::{
    changes::view::ChangedFiles,
    diffs::msg::{
        CompareRequest, ComparedFile, ComparedSource, DiffsMsg, HistoryOf, HistoryRequest, StartAt,
    },
    exec::{
        ComponentId,
        input::Button,
        view::{AreaId, AreaKey},
    },
    files::view::{FileDecorations, FileDecorationsView, TREE, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Decorations,
    },
    vcs::view::{OpenedRequest, Repository},
};

const TAB: AreaKey = panel_list_area(ComponentId::Changes);
const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};
const BRANCHES: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::InputLine,
};
const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

/// Каталог с файлами `names`, показанный в дереве.
fn tree_with(h: &mut Harness, names: &[&[u8]]) {
    for name in names {
        fs::write(h.path("").join(os_str(name).unwrap()), "x\n").unwrap();
    }
    h.return_to_window();
    h.settle();
}

/// Имя занимает в дереве одну строку, в которой видно каждый знак.
#[test]
fn tree_shows_every_sign_of_a_name() {
    in_both_orders(&[("a.txt", "")], |h| {
        tree_with(
            h,
            &[b"a\nb", b"back\\slash", b"\xff.txt", "\u{202e}z".as_bytes()],
        );
        let texts = words(h, &TREE);
        for name in [r"a\nb", r"back\slash", r"\xFF.txt", r"\u{202E}z"] {
            let shown = texts.concat();
            assert!(shown.contains(name), "{name}: {texts:?}");
        }
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(text_color(h, &TREE, r"\n"), Some(theme.escape()));
        assert_eq!(text_color(h, &TREE, r"back\slash"), Some(theme.text));
    });
}

/// Исполняет сценарий в репозитории, где в первом коммите лежат все необычные имена.
fn odd_repo(scenario: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::not_started(&[], is_order_reversed);
        write_odd_files(&h.path(""));
        git(&h, &["init", "-q", "-b", "trunk"]);
        git(&h, &["add", "-A"]);
        git(&h, &["commit", "-q", "-m", "начало"]);
        h.begin();
        h.resize(1000.0, 900.0);
        scenario(&mut h);
        h.check();
    }
}

fn append(h: &Harness, path: &RepoPath) {
    let file = path.on_disk(&h.path("")).unwrap();
    let text = [&fs::read(&file).unwrap()[..], b"+\n"].concat();
    fs::write(file, text).unwrap();
}

/// Состояние пути `path`, по которому красится его имя.
fn status_of(h: &Harness, path: &Path) -> Option<GitStatus> {
    match h.see::<FileDecorations>(&ComponentId::Vcs)? {
        FileDecorationsView::Git { statuses, .. } => statuses.of(path),
        FileDecorationsView::Problems(_) => None,
    }
}

#[test]
fn every_name_is_listed_and_coloured_by_its_own_state() {
    odd_repo(|h| {
        odd_paths().iter().for_each(|path| append(h, path));
        refresh(h);
        press(h, "Ctrl+K");
        let files = h.see::<ChangedFiles>(&()).unwrap();
        let listed: Vec<RepoPath> = files.iter().map(|file| file.path.clone()).collect();
        assert_eq!(listed, odd_paths());
        for path in odd_paths() {
            let file = path.on_disk(&h.path("")).unwrap();
            assert_eq!(status_of(h, &file), Some(GitStatus::Modified), "{path:?}");
        }
    });
    // Правка одного из двух файлов, чьи имена выглядят одинаково, другого не красит.
    odd_repo(|h| {
        let (composed, decomposed) = ("\u{e9}.txt", "e\u{301}.txt");
        append(h, &composed.into());
        refresh(h);
        assert_eq!(status_of(h, &h.path(composed)), Some(GitStatus::Modified));
        assert_eq!(status_of(h, &h.path(decomposed)), None);
    });
}

/// Путь подмодуля берётся из индекса: записанный в `.gitmodules` бывает прежним, а чужой репозиторий
/// может записать там и путь за своим корнем.
#[test]
fn submodule_is_found_where_the_index_says() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(&[("a.txt", "а\n")], is_order_reversed);
        let project = h.path("");
        let run = |directory: &Path, arguments: &[&str]| {
            let output = git_command(directory, arguments).output().unwrap();
            assert!(output.status.success(), "{arguments:?}: {output:?}");
        };
        git(&h, &["init", "-q", "-b", "trunk"]);
        let odd_name = os_str(b"sub mod\xff").unwrap();
        for submodule in [project.join(odd_name), project.join("sub")] {
            fs::create_dir(&submodule).unwrap();
            fs::write(submodule.join("in.txt"), "1\n").unwrap();
            run(&submodule, &["init", "-q"]);
            run(&submodule, &["add", "-A"]);
            run(&submodule, &["commit", "-q", "-m", "внутри"]);
        }
        let settings = "[submodule \"a.b\"]\n path = sub/\n url = b\n\
                        [submodule \"out\"]\n path = ../x\n url = o\n";
        fs::write(h.path(".gitmodules"), settings).unwrap();
        git(&h, &["add", "-A"]);
        git(&h, &["commit", "-q", "-m", "начало"]);
        h.begin();
        fs::write(project.join(odd_name).join("in.txt"), "2\n").unwrap();
        refresh(&mut h);
        let repository = h.see::<Repository>(&()).unwrap();
        let known: Vec<_> = (repository.submodules.iter())
            .map(|it| (it.path.clone(), it.root.clone(), &*it.url))
            .collect();
        let odd_path = odd_path(b"sub mod\xff");
        assert_eq!(
            known,
            [
                ("sub".into(), project.join("sub"), "b"),
                (odd_path, project.join(odd_name), ""),
            ]
        );
        let inner_file = project.join(odd_name).join("in.txt");
        assert_eq!(status_of(&h, &inner_file), Some(GitStatus::Modified));
        h.check();
    }
}

/// Пути, которые лежат в индексе не такими, как в последнем коммите.
fn staged(h: &Harness) -> Vec<RepoPath> {
    let diff = ["diff", "--cached", "--name-only", "--no-renames", "-z"];
    let output = git_command(&h.path(""), &diff).output().unwrap();
    let names = output.stdout.split(|&byte| byte == 0);

    names
        .filter(|name| !name.is_empty())
        .map(odd_path)
        .collect()
}

/// Ставит выбор вкладки "Изменения" на файл `path`, когда все изменённые - в одной группе.
fn select_change(h: &mut Harness, path: &RepoPath) {
    let index = odd_paths().iter().position(|it| it == path).unwrap();
    press(h, "Home");
    for _ in 0..index {
        h.key("Down");
    }
}

#[test]
fn index_and_revert_touch_only_the_selected_name() {
    odd_repo(|h| {
        odd_paths().iter().for_each(|path| append(h, path));
        refresh(h);
        press(h, "Ctrl+K");
        press(h, "Esc");
        for name in [
            &b"*.rs"[..],
            b"[ab].txt",
            b"-n",
            b"a\nb.txt",
            b"\xff\xfe/\xd1\x84.txt",
        ] {
            let path = odd_path(name);
            select_change(h, &path);
            press(h, "Space");
            assert_eq!(staged(h), [path], "Space");
            git(h, &["reset", "-q"]);
            refresh(h);
        }
        let path = odd_path(b"a\nb.txt");
        let file = path.on_disk(&h.path("")).unwrap();
        // Запись перевода строки - отдельная надпись, и первая такая стоит в имени этого файла.
        let row = h.label(&TAB, r"\n");
        h.click_at(row, Button::Right);
        h.settle();
        h.click_label(&MENU, KeyAction::GitRevertFile.name());
        h.settle();
        h.click_label(&MODAL, t(UiText::RevertFileButton));
        h.settle();
        assert_eq!(fs::read(file).unwrap(), text_of(b"a\nb.txt"));
        let files = h.see::<ChangedFiles>(&()).unwrap();
        assert_eq!(files.len(), odd_paths().len() - 1, "остальные правлены");
    });
}

/// Проверка перед коммитом ищет файлы своим шаблоном, как в терминале.
#[test]
fn hook_with_a_mask_finds_its_files() {
    odd_repo(|h| {
        let hook = "test -n \"$(git diff --cached --name-only -- '*.rs')\"";
        write_program(&h.path(".git/hooks/pre-commit"), hook);
        append(h, &odd_path(b"*.rs"));
        refresh(h);
        press(h, "Ctrl+K");
        press(h, "Esc");
        press(h, "Home");
        press(h, "Space");
        press(h, "Ctrl+K");
        h.type_in("правка");
        press(h, "Ctrl+Enter");
        assert_eq!(git_output(h, &["log", "-1", "--format=%s"]), "правка");
    });
}

/// Имена, на которых текст файла из истории легко спутать с соседним или не найти.
const READ_NAMES: [&[u8]; 4] = [b"a\nb.txt", b"\xff\xfe/\xd1\x84.txt", b"-n", b"f\r"];

/// Коммитит в файлы `READ_NAMES` тексты, которые различаются первой строкой.
fn commit_texts(h: &mut Harness) {
    for (index, name) in READ_NAMES.iter().enumerate() {
        let file = odd_path(name).on_disk(&h.path("")).unwrap();
        fs::write(file, format!("файл {index}\nтекст\n")).unwrap();
    }
    git(h, &["commit", "-q", "-a", "-m", "тексты"]);
    refresh(h);
}

/// Открывает файл `path` и отдаёт его путь на диске.
fn open(h: &mut Harness, path: &RepoPath) -> PathBuf {
    let file = path.on_disk(&h.path("")).unwrap();
    let params = OpenParams {
        show: true,
        ..OpenParams::default()
    };
    h.exec.send(TextsMsg::Open {
        path: file.clone(),
        at: None,
        params,
    });
    h.settle();

    file
}

/// С прошлым коммитом сравнивается сам файл, а не сосед с похожим именем.
#[test]
fn text_is_compared_and_signed_by_its_own_history() {
    odd_repo(|h| {
        h.resize(1200.0, 900.0);
        commit_texts(h);
        press(h, "Ctrl+Alt+A");
        for name in READ_NAMES {
            let path = odd_path(name);
            append(h, &path);
            let file = open(h, &path);
            refresh(h);
            let decorations = h.see::<Decorations>(&(ComponentId::Changes, file.clone()));
            let changes = (decorations.unwrap().line_changes.iter())
                .map(|change| (change.kind(), change.new.clone()));
            let expected = (ChangeKind::Added, 2..3);
            assert_eq!(changes.collect::<Vec<_>>(), [expected], "{path:?}");
            let authors = AreaKey {
                component: ComponentId::Vcs,
                area: AreaId::Blame(file),
            };
            let authors = words(h, &authors).concat();
            assert!(authors.contains("М. Котова"), "{path:?}: {authors}");
        }
    });
}

#[test]
fn comparison_and_history_find_the_file() {
    odd_repo(|h| {
        h.resize(1200.0, 900.0);
        commit_texts(h);
        for name in READ_NAMES {
            append(h, &odd_path(name));
        }
        refresh(h);
        for name in READ_NAMES {
            let path = odd_path(name);
            h.exec.send(DiffsMsg::Compare(CompareRequest {
                source: ComparedSource::WorkingCopy,
                file: Some(ComparedFile {
                    path: path.clone(),
                    original: None,
                    status: GitStatus::Modified,
                }),
                start_at: StartAt::First,
                keeps_focus: false,
            }));
            h.settle();
            for expected in ["+1", "текст"] {
                assert!(has(h, expected), "{path:?}: {:?}", page_words(h));
            }
            let file = open(h, &path);
            for of in [HistoryOf::File, HistoryOf::Line(0)] {
                let request = HistoryRequest {
                    path: Some(file.clone()),
                    of,
                };
                h.exec.send(DiffsMsg::ShowHistory(request));
                h.settle();
                assert!(has(h, "тексты"), "{path:?}, {of:?}: {:?}", page_words(h));
            }
        }
    });
}

#[test]
fn conflict_is_solved_in_the_file_with_that_name() {
    odd_repo(|h| {
        commit_texts(h);
        let paths = [&b"-n"[..], b"\xff\xfe/\xd1\x84.txt"].map(odd_path);
        let commit = |h: &Harness, text: &str| {
            for path in &paths {
                fs::write(path.on_disk(&h.path("")).unwrap(), text).unwrap();
            }
            git(h, &["commit", "-q", "-a", "-m", text]);
        };
        git(h, &["checkout", "-q", "-b", "их"]);
        commit(h, "их\n");
        git(h, &["checkout", "-q", "trunk"]);
        commit(h, "свои\n");
        git_refused(h, &["merge", "-q", "их"]);
        h.resize(1300.0, 800.0);
        refresh(h);
        h.exec.send(DiffsMsg::Merge(Some(paths[0].clone())));
        h.settle();
        for path in &paths {
            assert!(h.is_visible(&MERGE), "{path:?}: {:?}", words(h, &MERGE));
            click(h, MergeSpot::TakeAll(MergeSide::Theirs));
            click(h, MergeSpot::Done);
            let text = fs::read(path.on_disk(&h.path("")).unwrap()).unwrap();
            assert_eq!(text, "их\n".as_bytes(), "{path:?}");
        }
        assert_eq!(git_output(h, &["ls-files", "-u"]), "");
        assert!(!h.is_visible(&MERGE));
        assert_eq!(staged(h), paths);
    });
}

/// Ветку с именем не в UTF-8 видно в заголовке. Уйти с неё можно, а отправить её редактор не берётся.
#[test]
fn branch_not_in_utf8_is_shown_and_left() {
    both_repo(&[("a.txt", "а\n")], |h| {
        let head = [b"ref: refs/heads/x", &b"\xff"[..], b"\n"].concat();
        fs::write(h.path(".git/HEAD"), head).unwrap();
        git(h, &["update-ref", "HEAD", "refs/heads/trunk"]);
        refresh(h);
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(title.contains(&r"x\xFF".into()), "{title:?}");
        press(h, "Ctrl+Shift+K");
        assert_eq!(h.notice(), Some((t(UiText::BranchNotUtf8), Tone::Plain)));
        press(h, "Ctrl+Shift+B");
        assert!(!words(h, &BRANCHES).concat().contains("xFF"));
        h.type_in("trunk");
        press(h, "Enter");
        assert_eq!(git_output(h, &["branch", "--show-current"]), "trunk");
        assert!(words(h, &WINDOW_BACKGROUND).contains(&"trunk".into()));
    });
}

/// Ветка сервера с именем на `-` видна и сливается, а своей такую git завести не даёт.
#[test]
fn branch_named_like_an_option_is_merged() {
    both_repo(&[("a.txt", "а\n")], |h| {
        git(h, &["checkout", "-q", "-b", "next"]);
        fs::write(h.path("a.txt"), "новая\n").unwrap();
        git(h, &["commit", "-q", "-am", "следующий"]);
        git(h, &["checkout", "-q", "trunk"]);
        git(h, &["remote", "add", "origin", "/нет"]);
        git(h, &["update-ref", "refs/remotes/origin/-x", "next"]);
        refresh(h);
        let choose = |h: &mut Harness, item: &str| {
            press(h, "Ctrl+Shift+B");
            h.type_in("-x");
            press(h, "Right");
            h.click_label(&MENU, item);
            h.settle();
        };
        choose(h, &Phrase::MergeInto("-x".into()).to_string());
        assert_eq!(h.on_disk("a.txt"), "новая\n");
        choose(h, t(UiText::SwitchItem));
        let refusal = Phrase::BadBranchName("-x".into()).to_string();
        assert_eq!(h.notice(), Some((&*refusal, Tone::Plain)));
        assert_eq!(git_output(h, &["branch", "--show-current"]), "trunk");
    });
}

/// Запрос на слияние, в котором меняются все необычные имена: каждый файл назван и открывается
/// вместе со своей прежней версией.
#[test]
fn every_file_of_a_request_is_listed_and_opened() {
    odd_repo(|h| {
        commit_texts(h);
        let base = head(h);
        odd_paths().iter().for_each(|path| append(h, path));
        git(h, &["commit", "-q", "-a", "-m", "ветка"]);
        open_review(h, &base);
        let request = h.see::<OpenedRequest>(&()).unwrap();
        let files = request.files.iter().map(|it| it.file.path.clone());
        assert_eq!(files.collect::<Vec<_>>(), odd_paths());
        for name in READ_NAMES {
            let path = odd_path(name);
            let file = open(h, &path);
            let decorations = h.see::<Decorations>(&(ComponentId::Changes, file));
            let added_lines = decorations.map(|it| it.line_fills.to_vec());
            let expected = vec![(2..3, LineFill::Added)];
            assert_eq!(added_lines, Some(expected), "{path:?}");
        }
    });
}
