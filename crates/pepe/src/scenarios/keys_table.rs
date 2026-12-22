//! Каждое сочетание в состояниях окна - против принятой таблицы `keys_table/<состояние>.txt`:
//! что сменило нажатие и какие работы начало. `PEPE_ACCEPT=1` - принять нынешние итоги.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use pepe_lib::keymap::key_press::press::of;
use pepe_ui::keys::{KeyAction, KeyName, Mods, Shortcut};

use super::{
    harness::Harness,
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    config::view::Language,
    exec::{
        Reply,
        input::{Action, Button, HitSpot},
        view::{Area, EDITOR},
        work::{Answer, WorkQueue},
    },
    files::view::TREE,
    hints::view::SignatureHint,
    panes::view::ShownFiles,
    popup::{msg::PopupAnswer, view::OpenMenu},
    registry::default_handler,
    session::msg::SessionMsg,
    settings_screen::view::SettingsState,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text},
    },
    unsaved_changes::msg::UnsavedChangesMsg,
    viewers::view::{ViewerContent, ViewerContentView},
};

const TEXT: &str = "alpha beta\nfoo bar foo\n    baz(1, 2);\n";

/// Состояния сцены языка: проект - один `a.php`.
const PHP_STATES: &[&str] = &["дополнение", "перегрузки"];

type Fields = BTreeMap<String, String>;

/// Строит окно в состоянии.
type State = (&'static str, fn(&mut Harness));

const STATES: [State; 17] = [
    ("редактор", editor),
    ("курсоры", |h| {
        editor(h);
        h.key("Ctrl+Alt+Down");
    }),
    ("поиск в файле", |h| {
        editor(h);
        h.key("Ctrl+F");
        h.type_in("foo");
        h.work();
    }),
    ("поиск по проекту", |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+F");
        h.type_in("foo");
    }),
    ("выбор файла", |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+N");
        h.work();
    }),
    ("окошко", |h| {
        editor(h);
        h.key("X");
        let path = h.path("a.txt");
        h.exec.send(UnsavedChangesMsg::Close(vec![path]));
    }),
    ("вопрос о файле", |h| {
        editor(h);
        h.key("X");
        std::fs::remove_file(h.path("a.txt")).unwrap();
        h.watched(&["a.txt"]);
        h.work();
        assert_eq!(h.questions(), 1);
    }),
    ("меню текста", text_menu),
    ("настройки", |h| {
        editor(h);
        h.key("Ctrl+Comma");
    }),
    ("меню проектов", |h| {
        editor(h);
        let recent = ["/r1", "/r2"].map(|root| (PathBuf::from(root), root[1..].to_owned()));
        h.exec
            .send(SessionMsg::Recent(Answer::Fresh(recent.into())));
        h.menu_button();
        h.settle();
    }),
    ("дерево", |h| {
        editor(h);
        h.key("Alt+1");
    }),
    ("старт", |h| {
        h.exec.set_project(PathBuf::new());
        let recent = ["/r1", "/r2"].map(|root| (PathBuf::from(root), root[1..].to_owned()));
        h.exec
            .send(SessionMsg::Recent(Answer::Fresh(recent.into())));
        h.settle();
    }),
    ("список найденного", |h| {
        editor(h);
        h.exec.send(ObserverProbeMsg::ShowFileList(vec![
            "a.txt".into(),
            "b.txt".into(),
        ]));
    }),
    ("дополнение", completion),
    ("картинка", |h| viewing(h, "pic.png", PNG)),
    ("архив", |h| viewing(h, "arc.zip", ZIP)),
    ("перегрузки", overloads),
];

/// Картинка 1 на 1 и архив из 40 файлов `fN.txt`.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x60, 0x60, 0x00,
    0x00, 0x00, 0x04, 0x00, 0x01, 0xf6, 0x17, 0x38, 0x55, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];
const ZIP: &[u8] = include_bytes!("arc.zip");

/// Файл вида открыт и прочитан.
fn viewing(h: &mut Harness, name: &str, bytes: &[u8]) {
    std::fs::write(h.path(name), bytes).unwrap();
    h.open(name, false);
}

/// Меню правой кнопки у одного курсора без выделения.
fn text_menu(h: &mut Harness) {
    editor(h);
    let at = h.at(&h.text_area("a.txt"), 1, 4);
    h.click_at(at, Button::Right);
}

/// Сервер PHP в `a.php`: курсор - на (1, `column`).
fn php(h: &mut Harness, column: usize) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
    });
    h.set_initialize_result(Some(serde_json::json!({"result": {"capabilities": {
        "signatureHelpProvider": {"triggerCharacters": ["("]},
        "completionProvider": {},
    }}})));
    h.open("a.php", false);
    let (path, at) = (h.path("a.php"), (1, column).into());
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at,
        cause: JumpCause::NoHistory,
    });
}

/// Список дополнения "foo", "format" у набранного "fo" в `a.php`: набор "r" и ответ сервера,
/// затем Backspace и ответ на него - текст снова как в файле.
fn completion(h: &mut Harness) {
    let items = serde_json::json!([{"label": "foo"}, {"label": "format"}]);
    h.answers("textDocument/completion", Ok(items));
    php(h, 2);
    h.key("r");
    h.settle();
    h.key("Backspace");
    h.settle();
}

/// Подсказка параметров с двумя перегрузками у курсора: ответ сервера на Ctrl+P.
fn overloads(h: &mut Harness) {
    let signature = |label: &str| serde_json::json!({"label": label});
    let help = serde_json::json!({"signatures": [signature("baz(a)"), signature("baz(a, b)")]});
    h.answers("textDocument/signatureHelp", Ok(help));
    php(h, 4);
    h.settle();
    h.key("Ctrl+P");
    h.settle();
    assert!(
        h.see::<SignatureHint>(&()).is_some(),
        "подсказка параметров"
    );
}

fn editor(h: &mut Harness) {
    h.open("a.txt", false);
    let (path, at) = (h.path("a.txt"), (1, 4).into());
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at,
        cause: JumpCause::NoHistory,
    });
}

/// Вкладки, текст и курсоры показанного, строка ввода, строка статуса; `was` - прежние слова
/// списка строки.
fn observed(h: &Harness, was: &str) -> Fields {
    let shown = h.see::<ShownFiles>(&()).expect("панели");
    let active = shown.active();
    let tabs = h.exec.rows().concat().into_iter().map(|path| {
        let name = path
            .file_name()
            .expect("имя")
            .to_string_lossy()
            .into_owned();
        let dirty = h.see::<Text>(&path).is_some_and(|text| text.dirty);
        let signs = [(Some(&path) == active, "*"), (dirty, "+")];
        let signs = signs
            .into_iter()
            .filter_map(|(on, sign)| on.then_some(sign));

        name + &signs.collect::<String>()
    });
    let text = active.and_then(|path| h.see::<Text>(path));
    let text = text.map(|text| format!("{:?}", text.snapshot.text()));
    let at = |it: pepe_core::TextPosition| format!("{}:{}", it.line, it.column);
    let carets = active.and_then(|path| h.see::<Caret>(path)).map(|caret| {
        let carets = caret
            .carets
            .iter()
            .map(|range| match range.has_selection() {
                false => at(range.position),
                true => format!("{}-{}", at(range.position), at(range.anchor)),
            });

        carets.collect::<Vec<_>>().join(" ")
    });

    let popups = h.popups().into_iter().chain(h.prompted(was));
    let popups = popups.map(|(name, words)| (name.to_owned(), words));
    let mut fields = Fields::from([
        ("вкладки".into(), tabs.collect::<Vec<_>>().join(" ")),
        ("текст".into(), text.unwrap_or_default()),
        ("курсоры".into(), carets.unwrap_or_default()),
        (
            "статус".into(),
            h.notice()
                .map_or(String::new(), |(text, _)| text.to_owned()),
        ),
        ("работа".into(), h.indicator_word()),
        (
            "настройки".into(),
            format!("{:?}", h.see::<SettingsState>(&()).map(|it| it.selected)),
        ),
        ("перенос".into(), h.wrapped().to_string()),
        ("дерево".into(), h.tree_words()),
        ("панель".into(), h.panel_words()),
        ("распаковка".into(), format!("{:?}", unpacking(h, active))),
        ("подсказка".into(), h.signed()),
    ]);
    fields.extend(popups);

    fields
}

/// Идёт ли распаковка архива показанной вкладки; не архив - `None`.
fn unpacking(h: &Harness, active: Option<&std::path::PathBuf>) -> Option<bool> {
    match h.see::<ViewerContent>(active?)? {
        ViewerContentView::Archive { unpacking, .. } => Some(*unpacking),
        _ => None,
    }
}

/// Что сменило нажатие: поля и начатые работы, работа - своим полем.
/// `highlight` - разбор текста считается потоком "подсветка".
fn outcome(h: &mut Harness, shortcut: Shortcut, highlight: bool) -> Fields {
    let before = observed(h, "");
    h.exec.key(&of(shortcut));
    let note = h.see::<ObserverLog>(&());
    if let Some(Reply::Answered(PopupAnswer::RemoveItem(row))) =
        note.and_then(|it| it.chosen.last())
    {
        let mut rest = h.see::<OpenMenu>(&()).expect("меню").items.to_vec();
        rest.remove(*row);
        h.exec.send(ObserverProbeMsg::ReplaceMenuItems(rest));
    }
    let after = observed(h, &before["список"]);
    let changed = after.into_iter().filter(|(name, now)| before[name] != *now);
    let mut changed: Fields = changed.collect();
    for work in h.exec.take_works() {
        let name = match (work.queue(), work.name()) {
            (WorkQueue::Process(_), _) => continue,
            // Каталога состояния нет: сеанс и недавние не пишутся.
            (WorkQueue::Writes, Some("kept" | "recent-kept")) => {
                h.exec.work_finished(work.run(&*h.system));
                continue;
            }
            // Разбор PHP состояния "дополнение" в таблицу не входит.
            (WorkQueue::Highlight, _) if !highlight => continue,
            (WorkQueue::Highlight, _) => Some("подсветка"),
            (WorkQueue::Writes, Some("settings")) => Some("запись настроек"),
            (WorkQueue::Writes, _) => Some("запись файлов"),
            (WorkQueue::Reads, Some("dir")) => Some("чтение каталога"),
            (WorkQueue::Programs, Some(name @ ("choose" | "rescue" | "read"))) => {
                super::replay::session_work(name)
            }
            (WorkQueue::Programs, Some("connections")) => Some("подключения"),
            (WorkQueue::Programs, Some("survey")) => Some("проверка окружения"),
            (WorkQueue::Clipboard, _) => Some("чтение буфера"),
            (WorkQueue::FileOps, Some("unpack")) => Some("распаковка"),
            (WorkQueue::Search, Some("find")) => Some("поиск в файле"),
            (WorkQueue::Search, Some("walk")) => Some("индекс файлов"),
            (WorkQueue::Search, Some("rank")) => Some("ранжирование"),
            (WorkQueue::Git, Some("known")) => Some("ветки"),
            (WorkQueue::Git, Some("heads")) => Some("текущая ветка"),
            // Ветки с сервера - та же работа, что известные локально.
            (WorkQueue::Git, Some("served")) => None,
            (queue, name) => panic!("{queue:?} {name:?}: работы нет в таблице"),
        };
        if let Some(name) = name {
            changed.insert(name.into(), String::new());
        }
        h.exec.work_finished(work.run(&*h.system));
    }

    changed
}

/// Строка таблицы: поля через `; `, у начатой работы значения нет.
fn line(fields: &Fields) -> String {
    let fields = fields.iter().map(|(name, value)| match value.is_empty() {
        true => format!("{name}:"),
        false => format!("{name}: {value}"),
    });

    fields.collect::<Vec<_>>().join("; ")
}

/// Сочетания состояния `name` - как в принятой таблице.
fn check(name: &str) {
    let scene = PHP_STATES.contains(&name);
    let files: &[(&str, &str)] = match scene {
        true => &[("a.php", TEXT)],
        false => &[("a.txt", TEXT), ("b.txt", "b\n")],
    };
    let state = STATES.iter().find(|(of, _)| *of == name);
    let (_, build) = state.expect("состояние");
    let mut now = String::new();
    let shortcuts = KeyName::all().flat_map(|key| (0..16).map(move |it| (Mods(it), key)));
    for shortcut in shortcuts.map(|(mods, key)| Shortcut::new(mods, key)) {
        let dirs: &[&str] = if scene { &[] } else { &["src"] };
        let mut h = Harness::with_dirs(files, dirs, false);
        build(&mut h);
        let changed = outcome(&mut h, shortcut, name != "дополнение");
        if !changed.is_empty() {
            now += &format!("{} | {}\n", shortcut.file_name(), line(&changed));
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/scenarios/keys_table");
    let path = path.join(format!("{name}.txt"));
    if std::env::var_os("PEPE_ACCEPT").is_some() {
        fs::create_dir_all(path.parent().expect("каталог таблиц")).expect("каталог таблиц");
        fs::write(&path, &now).expect("таблица принята");
        return;
    }
    let accepted = fs::read_to_string(&path).unwrap_or_default();
    let split = |text: &str| -> BTreeMap<String, String> {
        let lines = text.lines().filter_map(|line| line.split_once(" | "));

        lines.map(|(a, b)| (a.to_owned(), b.to_owned())).collect()
    };
    let (now, accepted) = (split(&now), split(&accepted));
    assert!(
        accepted.len() > 20,
        "{name}: таблицы нет, PEPE_ACCEPT=1 - принять"
    );
    let shortcuts: std::collections::BTreeSet<&String> =
        now.keys().chain(accepted.keys()).collect();
    let none = String::from("ничего");
    let differ: Vec<String> = (shortcuts.into_iter())
        .filter(|shortcut| now.get(*shortcut) != accepted.get(*shortcut))
        .map(|shortcut| {
            let (now, was) = (now.get(shortcut), accepted.get(shortcut));
            let (now, was) = (now.unwrap_or(&none), was.unwrap_or(&none));

            format!("{name} | {shortcut} | {now}\n  принято: {was}")
        })
        .collect();
    assert!(
        differ.is_empty(),
        "расхождений с таблицей {}:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

macro_rules! states {
    ($($(#[$on:meta])* $test:ident = $name:literal;)*) => {
        $(#[test]
        $(#[$on])*
        fn $test() {
            check($name);
        })*

        #[test]
        fn every_state_is_checked() {
            let names = STATES.map(|(name, ..)| name);
            assert_eq!(names, [$($name),*]);
        }
    };
}

states! {
    editor_today = "редактор";
    carets_today = "курсоры";
    find_today = "поиск в файле";
    grep_today = "поиск по проекту";
    files_today = "выбор файла";
    window_today = "окошко";
    question_today = "вопрос о файле";
    text_menu_today = "меню текста";
    settings_today = "настройки";
    projects_menu_today = "меню проектов";
    tree_today = "дерево";
    welcome_today = "старт";
    listing_today = "список найденного";
    completion_today = "дополнение";
    picture_today = "картинка";
    archive_today = "архив";
    overloads_today = "перегрузки";
}

/// У каждого действия раскладки есть владелец: обработчик по умолчанию или область.
#[test]
fn every_action_has_an_owner() {
    /// Действия, которые берут окошки, меню, список дополнения и подсказка параметров.
    const POPUP: &[KeyAction] = &[
        KeyAction::CompletionInsert,
        KeyAction::SignaturePrev,
        KeyAction::SignatureNext,
        KeyAction::ChoicePrev,
        KeyAction::ChoiceNext,
        KeyAction::FocusNext,
        KeyAction::FocusPrev,
        KeyAction::ListUp,
        KeyAction::ListDown,
        KeyAction::ListPageUp,
        KeyAction::ListPageDown,
        KeyAction::ListFirst,
        KeyAction::ListLast,
        KeyAction::ListAccept,
        KeyAction::ListOpenAside,
        KeyAction::RecentForget,
        KeyAction::UsagesFilter,
        KeyAction::ButtonPress,
    ];
    let mut h = Harness::new(&[("a.txt", "a")], false);
    h.open("a.txt", false);
    let acts = h
        .see::<Area>(&h.text_area("a.txt"))
        .expect("область")
        .actions;
    let tree = h.see::<Area>(&TREE).expect("дерево").actions;
    for &act in KeyAction::ALL {
        let home = default_handler(Action::Key(act), HitSpot::Keyboard, EDITOR).is_some();
        let finds = crate::search::ACTS.iter().any(|acts| acts.contains(&act))
            || crate::viewers::view::ACTS.contains(&act);
        let owned = [acts, tree, POPUP].iter().any(|of| of.contains(&act)) || home || finds;
        assert!(owned, "{act:?}");
    }
}
