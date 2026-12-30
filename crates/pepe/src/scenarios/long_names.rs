//! Длинные имена в настоящем окне: проект, директории, файлы, ветка и удалённый с именами, которым
//! нигде не хватает места. В каждом состоянии нажимаются все назначенные сочетания; надписи каждого кадра
//! сверяет экран прогона.

use std::fs;

use pepe_lib::{infra::util::write_program, keymap::key_press::press::of, lsp};
use pepe_ui::text::{UiText, t};
use serde_json::json;

use super::{
    harness::{Harness, default_capabilities, window},
    keys_table::assigned_shortcuts,
    vcs::{git, press},
};
use crate::{
    exec::{
        ComponentId,
        view::{AreaId, AreaKey},
    },
    texts::msg::{JumpCause, TextsMsg},
};

/// Окно, в котором тесно всем: панель файлов, редактор и строка состояния делят его.
const WIDTH: f64 = 640.0;
const HEIGHT: f64 = 420.0;

const DIRECTORY: &str = "директория_с_очень_длинным_именем/и_ещё_одна_внутри_неё/и_третья";
const NAME: &str = "файл_с_именем_без_единого_пробела_которое_не_помещается_ни_во_вкладку.rs";
const BRANCH: &str = "feature/PROJ-12345-very-long-branch-name-that-does-not-fit-the-window-title";
const REMOTE: &str = "corporate-gitlab-with-a-very-long-remote-name";

fn long_path() -> String {
    format!("{DIRECTORY}/{NAME}")
}

/// Проект на ветке `BRANCH`, которая есть на сервере, с правкой после коммита.
fn long_window() -> Harness {
    let line = "alpha(очень_длинный_аргумент, и_ещё_один, и_третий); ".repeat(4);
    let text = format!("fn alpha() {{}}\n{line}\n{line}\n");
    let (first, second) = (long_path(), format!("{DIRECTORY}/второй_{NAME}"));
    let files = [(&*first, &*text), (&*second, &*text), ("b.txt", "б\n")];
    let short_folder = Harness::folder(&files);
    let mut folder_name = short_folder.file_name().unwrap().to_owned();
    folder_name.push("_проект_с_очень_длинным_именем_которое_стоит_в_заголовке");
    let folder = short_folder.with_file_name(folder_name);
    fs::rename(&short_folder, &folder).unwrap();
    let mut h = Harness::with_project(folder, window(WIDTH, HEIGHT), false);
    for arguments in [
        &["init", "-q", "-b", BRANCH][..],
        &["add", "-A"],
        &["commit", "-q", "-m", "начало"],
        &["init", "-q", "--bare", "-b", BRANCH, ".git/server"],
    ] {
        git(&h, arguments);
    }
    let server = h.path(".git/server").display().to_string();
    git(&h, &["remote", "add", REMOTE, &server]);
    git(&h, &["push", "-q", "-u", REMOTE, BRANCH]);
    fs::write(h.path("b.txt"), "правка\n").unwrap();
    let mut initialize_result = default_capabilities();
    initialize_result["result"]["capabilities"]["renameProvider"] =
        json!({"prepareProvider": true});
    h.set_initialize_result(Some(initialize_result));
    h.begin();

    h
}

fn open_text(h: &mut Harness) {
    let path = long_path();
    h.open(&path, false);
    h.exec.send(TextsMsg::MoveCaret {
        path: h.path(&path),
        at: (0, 4).into(),
        cause: JumpCause::NoHistory,
    });
    h.settle();
}

/// Сколько сочетаний нажимается в одном окне: каждому своё стоило бы слишком долгого прогона.
const SHORTCUTS_PER_WINDOW: usize = 16;

/// Нажимает все назначенные сочетания в окнах, приведённых в состояние `state`. После каждого
/// раскрытое закрывается, а фокус возвращается тексту.
fn press_everything(state: impl Fn(&mut Harness)) {
    for shortcuts in assigned_shortcuts().chunks(SHORTCUTS_PER_WINDOW) {
        let mut h = long_window();
        state(&mut h);
        for shortcut in shortcuts {
            h.exec.key(&of(*shortcut));
            h.settle();
            for _ in 0..2 {
                h.key("Esc");
                h.settle();
            }
            if h.exec.should_close() {
                break;
            }
            open_text(&mut h);
        }
    }
}

#[test]
fn editor_holds_long_names() {
    press_everything(open_text);
}

#[test]
fn changes_hold_long_names() {
    press_everything(|h| {
        open_text(h);
        press(h, "Ctrl+K");
    });
}

/// Сервер отказал: уведомление называет ветку, а вывод git - длинный.
#[test]
fn refused_push_holds_long_names() {
    press_everything(|h| {
        let refusal = "echo отказ сервера с очень длинным объяснением без переносов ".repeat(4);
        write_program(
            &h.path(".git/server/hooks/pre-receive"),
            &format!("{refusal}\nexit 1"),
        );
        open_text(h);
        git(
            h,
            &["commit", "-q", "-am", &"длинная тема коммита ".repeat(6)],
        );
        press(h, "Ctrl+Shift+K");
        press(h, "Enter");
        let toasts = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Toasts,
        };
        assert!(h.is_visible(&toasts), "уведомление об отказе");
        h.click_label(&toasts, t(UiText::GitOutputButton));
        h.settle();
    });
}

/// Поле переименования стоит на месте имени, а предпросмотр называет файлы.
#[test]
fn symbol_rename_holds_long_names() {
    press_everything(|h| {
        let range = |line: usize, start: usize| {
            json!({"start": {"line": line, "character": start},
                   "end": {"line": line, "character": start + 5}})
        };
        h.answers("textDocument/prepareRename", Ok(range(0, 3)));
        let edits = json!([
            {"range": range(0, 3), "newText": "beta"},
            {"range": range(1, 0), "newText": "beta"},
        ]);
        let mut changes = serde_json::Map::new();
        for name in [long_path(), format!("{DIRECTORY}/второй_{NAME}")] {
            let uri = lsp::uri(&h.path(&name));
            changes.insert(uri.as_str().to_owned(), edits.clone());
        }
        h.answers("textDocument/rename", Ok(json!({"changes": changes})));
        open_text(h);
        h.key("Shift+F6");
        h.settle();
        h.type_in("новое_имя_символа_которое_длиннее_самого_окна_редактора");
        h.key("Enter");
        h.settle();
        let preview = AreaKey {
            component: ComponentId::SymbolRename,
            area: AreaId::RenamePreview,
        };
        assert!(h.is_visible(&preview), "предпросмотр переименования");
    });
}
