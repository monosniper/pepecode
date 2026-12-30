//! Нажимает назначенные сочетания и образцы прочих в каждом состоянии окна и сравнивает, что оно изменило и какие работы
//! начало, с принятой таблицей `keys_table/<состояние>.txt`. С `PEPE_ACCEPT=1` принимает новые
//! таблицы.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use pepe_lib::keymap::{Bindings, key_press::press::of, parse};
use pepe_ui::keys::{Context, KeyAction, KeyName, Mods, Shortcut};

use super::{
    harness::Harness,
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    config::view::Language,
    diffs::msg::{CompareRequest, ComparedSource, DiffsMsg, HistoryOf, HistoryRequest, StartAt},
    exec::{
        Reply,
        input::{Action, Button, HitSpot},
        view::{Area, EDITOR, Stack},
        work::{Answer, WorkQueue},
    },
    hints::view::SignatureHint,
    panes::view::ShownFiles,
    popup::{
        msg::{PopupAnswer, PopupRequest},
        view::OpenMenu,
    },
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

const TEXT: &str = "alpha beta\nfoo bar foo\n    baz(foo, 2);\n";

/// Образцы сочетаний, которых раскладка не назначает: набор и клавиши без действия.
const UNASSIGNED: [&str; 11] = [
    "A",
    "Shift+A",
    "7",
    "Num5",
    "NumAdd",
    "Shift+Comma",
    "Alt+J",
    "Ctrl+J",
    "Ctrl+Alt+Shift+J",
    "F13",
    "Insert",
];

/// Образцы сочетаний с Super; прочие проверяет `super_only_stops_the_typing`.
const WITH_SUPER: [&str; 4] = ["Super+A", "Super+Enter", "Super+Down", "Ctrl+Super+D"];

/// Сочетания без Super, у которых есть действие хоть в одном контексте раскладки.
pub(super) fn assigned_shortcuts() -> Vec<Shortcut> {
    let bindings = Bindings::default();
    let contexts: Vec<Context> = bindings.table().iter().map(|it| it.context).collect();
    let without_super = (0..Mods::SUPER.0).map(Mods);

    KeyName::all()
        .flat_map(|key| {
            without_super
                .clone()
                .map(move |mods| Shortcut::new(mods, key))
        })
        .filter(|shortcut| bindings.find(*shortcut, &contexts).is_some())
        .collect()
}

/// Назначенные сочетания и образцы прочих.
fn shortcuts() -> Vec<Shortcut> {
    let mut shortcuts = assigned_shortcuts();
    for name in UNASSIGNED.iter().chain(&WITH_SUPER) {
        let sample = parse(name).expect("сочетание")[0];
        if !shortcuts.contains(&sample) {
            shortcuts.push(sample);
        }
    }
    shortcuts.sort_by_key(|shortcut| (shortcut.key, shortcut.mods));

    shortcuts
}

/// Состояния, в проекте которых один файл - `a.php`.
const PHP_STATES: &[&str] = &["дополнение", "перегрузки"];

type Fields = BTreeMap<String, String>;

/// Открывает файл проекта в репозитории, где он правлен после коммита.
fn changed_repository(h: &mut Harness) {
    for arguments in [
        &["init", "-q", "-b", "trunk"][..],
        &["add", "-A"],
        &["commit", "-q", "-m", "начало"],
    ] {
        super::vcs::git(h, arguments);
    }
    std::fs::write(h.path("b.txt"), "правка\n").unwrap();
    h.return_to_window();
    h.settle();
    h.open("a.txt", false);
}

/// Название состояния и функция, которая приводит в него окно.
type State = (&'static str, fn(&mut Harness));

const STATES: [State; 21] = [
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
    ("сообщение коммита", |h| {
        changed_repository(h);
        h.key("Ctrl+K");
        h.type_in("слово");
    }),
    ("изменения", |h| {
        changed_repository(h);
        h.key("Ctrl+K");
        h.key("Esc");
    }),
    ("сравнение", |h| {
        changed_repository(h);
        h.exec.send(DiffsMsg::Compare(CompareRequest {
            source: ComparedSource::WorkingCopy,
            file: None,
            start_at: StartAt::First,
            keeps_focus: false,
        }));
        h.settle();
    }),
    ("история", |h| {
        changed_repository(h);
        h.exec.send(DiffsMsg::ShowHistory(HistoryRequest {
            path: Some(h.path("a.php")),
            of: HistoryOf::File,
        }));
        h.settle();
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
    ("картинка", |h| open_viewer(h, "pic.png", PNG)),
    ("архив", |h| open_viewer(h, "arc.zip", ZIP)),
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

/// Открывает файл, который показывается не текстом.
fn open_viewer(h: &mut Harness, name: &str, bytes: &[u8]) {
    std::fs::write(h.path(name), bytes).unwrap();
    h.open(name, false);
}

/// Меню правой кнопки, когда курсор один и выделения нет.
fn text_menu(h: &mut Harness) {
    editor(h);
    let at = h.at(&h.text_area("a.txt"), 1, 4);
    h.click_at(at, Button::Right);
}

/// Включает сервер PHP, открывает `a.php` и ставит курсор на строку 1, столбец `column`.
fn open_php(h: &mut Harness, column: usize) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
    });
    h.set_initialize_result(Some(serde_json::json!({"result": {"capabilities": {
        "signatureHelpProvider": {"triggerCharacters": ["("]},
        "completionProvider": {},
        "definitionProvider": true,
        "referencesProvider": true,
        "implementationProvider": true,
        "hoverProvider": true,
    }}})));
    h.open("a.php", false);
    let (path, at) = (h.path("a.php"), (1, column).into());
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at,
        cause: JumpCause::NoHistory,
    });
}

/// Открывает список дополнения из "foo" и "format" после "fo" в `a.php`. Для этого набирает "r",
/// ждёт ответа сервера, стирает букву и снова ждёт: текст остаётся таким же, как в файле.
fn completion(h: &mut Harness) {
    let items = serde_json::json!([{"label": "foo"}, {"label": "format"}]);
    h.answers("textDocument/completion", Ok(items));
    open_php(h, 2);
    h.key("r");
    h.settle();
    h.key("Backspace");
    h.settle();
}

/// По Ctrl+P показывает у курсора подсказку параметров с двумя перегрузками.
fn overloads(h: &mut Harness) {
    let signature = |label: &str| serde_json::json!({"label": label});
    let help = serde_json::json!({"signatures": [signature("baz(a)"), signature("baz(a, b)")]});
    h.answers("textDocument/signatureHelp", Ok(help));
    open_php(h, 4);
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

/// Что видно в окне, для сравнения до и после нажатия. `previous_list` - прежние слова списка
/// строки ввода.
fn observed(h: &Harness, previous_list: &str) -> Fields {
    let shown_files = h.see::<ShownFiles>(&()).expect("панели");
    let active = shown_files.active();
    let tabs = h.exec.rows().concat().into_iter().map(|path| {
        let name = path
            .file_name()
            .expect("имя")
            .to_string_lossy()
            .into_owned();
        let is_dirty = h.see::<Text>(&path).is_some_and(|text| text.is_dirty);
        let marks = [(Some(&path) == active, "*"), (is_dirty, "+")];
        let marks = marks
            .into_iter()
            .filter_map(|(is_set, mark)| is_set.then_some(mark));

        name + &marks.collect::<String>()
    });
    let text = active.and_then(|path| h.see::<Text>(path));
    let text = text.map(|text| format!("{:?}", text.snapshot.text()));
    let position_words = |it: pepe_core::TextPosition| format!("{}:{}", it.line, it.column);
    let carets = active.and_then(|path| h.see::<Caret>(path)).map(|caret| {
        let carets = caret
            .carets
            .iter()
            .map(|range| match range.has_selection() {
                false => position_words(range.position),
                true => format!(
                    "{}-{}",
                    position_words(range.position),
                    position_words(range.anchor)
                ),
            });

        carets.collect::<Vec<_>>().join(" ")
    });

    let popups = h.popups().into_iter().chain(h.prompted(previous_list));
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
        ("работа".into(), h.work_word()),
        (
            "настройки".into(),
            format!("{:?}", h.see::<SettingsState>(&()).map(|it| it.selected)),
        ),
        ("перенос".into(), h.is_wrapped().to_string()),
        ("дерево".into(), h.tree_words()),
        ("панель".into(), h.panel_words()),
        (
            "распаковка".into(),
            format!("{:?}", is_unpacking(h, active)),
        ),
        ("подсказка".into(), h.signature_hint()),
    ]);
    fields.extend(popups);

    fields
}

/// Распаковывается ли архив показанной вкладки; `None` - показан не архив.
fn is_unpacking(h: &Harness, active: Option<&std::path::PathBuf>) -> Option<bool> {
    match h.see::<ViewerContent>(active?)? {
        ViewerContentView::Archive { unpacking, .. } => Some(*unpacking),
        _ => None,
    }
}

/// Нажимает сочетание и возвращает, что изменилось: поля окна и начатые работы, по полю на работу.
/// Разбор текста считается работой, только если `counts_highlighting`.
fn outcome(h: &mut Harness, shortcut: Shortcut, counts_highlighting: bool) -> Fields {
    let old_fields = observed(h, "");
    h.exec.key(&of(shortcut));
    let log = h.see::<ObserverLog>(&());
    if let Some(Reply::Answered(PopupAnswer::RemoveItem(row))) =
        log.and_then(|it| it.popup_answers.last())
    {
        let mut items = h.see::<OpenMenu>(&()).expect("меню").items.to_vec();
        items.remove(*row);
        h.exec.send(ObserverProbeMsg::ReplaceMenuItems(items));
    }
    let new_fields = observed(h, &old_fields["список"]);
    let changed_fields = new_fields
        .into_iter()
        .filter(|(name, value)| old_fields[name] != *value);
    let mut changed_fields: Fields = changed_fields.collect();
    for work in h.exec.take_works() {
        let name = match (work.queue(), work.name()) {
            (WorkQueue::Process(_), _) => continue,
            // Каталога состояния нет: сеанс и список недавних проектов не пишутся.
            (WorkQueue::Writes, Some("kept" | "recent-kept")) => {
                h.exec.work_finished(work.run(&*h.system));
                continue;
            }
            // Разбор PHP в состоянии "дополнение" в таблицу не входит.
            (WorkQueue::Highlight, _) if !counts_highlighting => continue,
            (WorkQueue::Highlight, _) => Some("подсветка"),
            (WorkQueue::Writes, Some("settings")) => Some("запись настроек"),
            (WorkQueue::Writes, _) => Some("запись файлов"),
            (WorkQueue::Rescue, _) => None,
            // Настройки проекта читаются при каждой его смене, а она в таблице и так видна.
            (WorkQueue::Reads, Some("reread project settings")) => None,
            (WorkQueue::Reads, Some("open")) => Some("открытие файла"),
            (WorkQueue::Reads, Some("git page")) => Some("открытие сравнения"),
            (WorkQueue::Git, Some("versions")) => Some("чтение версий"),
            (WorkQueue::Reads, Some("recent requests")) => Some("недавние запросы"),
            (WorkQueue::Reads, Some("dir")) => Some("чтение каталога"),
            (WorkQueue::Programs, Some(name @ ("choose" | "rescue" | "read"))) => {
                super::replay::session_work(name)
            }
            (WorkQueue::Programs, Some("gitlab remote" | "gitlab status" | "github status")) => {
                Some("подключения")
            }
            (WorkQueue::Programs, Some("save dialog")) => Some("окно сохранения"),
            (WorkQueue::Programs, Some("format")) => Some("форматирование"),
            (WorkQueue::Programs, Some("survey")) => Some("проверка окружения"),
            (WorkQueue::Clipboard, _) => Some("чтение буфера"),
            (WorkQueue::FileOps, Some("unpack")) => Some("распаковка"),
            (WorkQueue::Search, Some("find")) => Some("поиск в файле"),
            (WorkQueue::Search, Some("walk")) => Some("индекс файлов"),
            (WorkQueue::Search, Some("rank")) => Some("ранжирование"),
            (WorkQueue::Search, Some("scope-dirs")) => Some("директории проекта"),
            (WorkQueue::Reads, Some("scope-dir")) => Some("проверка директории"),
            (WorkQueue::Git, Some("points")) => None,
            (WorkQueue::Git, Some("known")) => Some("ветки"),
            (WorkQueue::Git, Some("heads")) => Some("текущая ветка"),
            (WorkQueue::Git, Some("push-plan")) => Some("что отправить"),
            (WorkQueue::Git, Some("last-commit")) => Some("последний коммит"),
            (WorkQueue::Git, Some("past-messages")) => Some("прошлые сообщения"),
            (WorkQueue::Git, Some("blame")) => Some("авторы строк"),
            (WorkQueue::GitWrites, _) => Some("запись в git"),
            // Спросить ветки у сервера и прочитать известные локально - для таблицы одна работа.
            (WorkQueue::Git, Some("served")) => None,
            (queue, name) => panic!("{queue:?} {name:?}: работы нет в таблице"),
        };
        if let Some(name) = name {
            changed_fields.insert(name.into(), String::new());
        }
        h.exec.work_finished(work.run(&*h.system));
    }

    changed_fields
}

/// Строка таблицы: поля через `; `. У начатой работы значения нет.
fn table_line(fields: &Fields) -> String {
    let fields = fields.iter().map(|(name, value)| match value.is_empty() {
        true => format!("{name}:"),
        false => format!("{name}: {value}"),
    });

    fields.collect::<Vec<_>>().join("; ")
}

/// Новое окно в состоянии `name`.
fn window_in_state(name: &str) -> Harness {
    let is_php = PHP_STATES.contains(&name);
    let files: &[(&str, &str)] = match is_php {
        true => &[("a.php", TEXT)],
        false => &[("a.txt", TEXT), ("b.txt", "b\n")],
    };
    let dirs: &[&str] = if is_php { &[] } else { &["src"] };
    let state = STATES.iter().find(|(state_name, _)| *state_name == name);
    let (_, build) = state.expect("состояние");
    let mut h = Harness::with_dirs(files, dirs, false);
    build(&mut h);

    h
}

/// Что изменило сочетание, нажатое в состоянии `name` нового окна.
fn press_in_state(name: &str, shortcut: Shortcut) -> Fields {
    outcome(&mut window_in_state(name), shortcut, name != "дополнение")
}

/// Проверяет сочетания в состоянии `name`.
fn check(name: &str) {
    let mut table = String::new();
    for shortcut in shortcuts() {
        let changed_fields = press_in_state(name, shortcut);
        if !changed_fields.is_empty() {
            table += &format!(
                "{} | {}\n",
                shortcut.file_name(),
                table_line(&changed_fields)
            );
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/scenarios/keys_table");
    let path = path.join(format!("{name}.txt"));
    assert!(table.lines().count() > 20, "{name}: в таблице мало строк");
    let parse_rows = |text: &str| -> BTreeMap<String, String> {
        let rows = text.lines().map(|line| {
            let row = line.split_once(" | ");

            row.unwrap_or_else(|| panic!("{name}: в строке {line:?} нет \" | \""))
        });

        let mut outcomes = BTreeMap::new();
        for (shortcut, outcome) in rows {
            let former_outcome = outcomes.insert(shortcut.to_owned(), outcome.to_owned());
            assert_eq!(former_outcome, None, "{name}: {shortcut} записано дважды");
        }

        outcomes
    };
    if super::harness::accepts_outcomes() {
        // Повтор сочетания виден до того, как таблица принята.
        parse_rows(&table);
        fs::create_dir_all(path.parent().expect("каталог таблиц")).expect("каталог таблиц");
        fs::write(&path, &table).expect("таблица принята");
        return;
    }
    let accepted_text = match fs::read_to_string(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            panic!("{name}: таблицы нет, PEPE_ACCEPT=1 - принять")
        }
        text => text.expect("таблица читается"),
    };
    let (new_rows, accepted_rows) = (parse_rows(&table), parse_rows(&accepted_text));
    let shortcuts: std::collections::BTreeSet<&String> =
        new_rows.keys().chain(accepted_rows.keys()).collect();
    let nothing = String::from("ничего");
    let differences: Vec<String> = (shortcuts.into_iter())
        .filter(|shortcut| new_rows.get(*shortcut) != accepted_rows.get(*shortcut))
        .map(|shortcut| {
            let (new_outcome, accepted_outcome) =
                (new_rows.get(shortcut), accepted_rows.get(shortcut));
            let (new_outcome, accepted_outcome) = (
                new_outcome.unwrap_or(&nothing),
                accepted_outcome.unwrap_or(&nothing),
            );

            format!("{name} | {shortcut} | {new_outcome}\n  принято: {accepted_outcome}")
        })
        .collect();
    assert!(
        differences.is_empty(),
        "расхождений с таблицей {}:\n{}",
        differences.len(),
        differences.join("\n")
    );
}

macro_rules! states {
    ($($(#[$attribute:meta])* $test:ident = $name:literal;)*) => {
        $(#[test]
        $(#[$attribute])*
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
    message_today = "сообщение коммита";
    changes_today = "изменения";
    comparison_today = "сравнение";
    history_today = "история";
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

/// Super сочетаниям не мешает, а набору мешает везде, кроме меню: буква не набирается, и список
/// дополнения от такого нажатия закрывается.
#[test]
fn super_only_stops_the_typing() {
    let typing_shortcuts = ["A", "Shift+A", "7", "Comma"];
    let actions = [
        "Enter",
        "Esc",
        "Tab",
        "Backspace",
        "Down",
        "Shift+End",
        "Ctrl+D",
        "Ctrl+Shift+F",
        "Alt+1",
        "F3",
    ];
    let closed_list = Fields::from([("меню".to_owned(), String::new())]);
    // Что меняет клавиша набора с Super; `None` - то же, что и без него.
    for (state, typed_with_super) in [
        ("редактор", Some(Fields::new())),
        ("дополнение", Some(closed_list)),
        ("поиск в файле", Some(Fields::new())),
        ("выбор файла", Some(Fields::new())),
        ("меню текста", None),
        ("окошко", Some(Fields::new())),
    ] {
        for name in typing_shortcuts.iter().chain(&actions) {
            let plain = parse(name).expect("сочетание")[0];
            let with_super = Shortcut::new(plain.mods.with(Mods::SUPER), plain.key);
            let typed_with_super = typed_with_super
                .clone()
                .filter(|_| typing_shortcuts.contains(name));
            let expected = typed_with_super.unwrap_or_else(|| press_in_state(state, plain));
            assert_eq!(
                press_in_state(state, with_super),
                expected,
                "{state}: {name}"
            );
        }
    }
}

/// У каждого действия раскладки есть исполнитель: обработчик по умолчанию или область, которая видна
/// хоть в одном состоянии окна. Окон поиска по проекту и просмотрщиков среди состояний нет: их действия
/// взяты из таблиц их областей.
#[test]
fn every_action_has_an_owner() {
    let mut owned_actions: Vec<KeyAction> =
        (crate::search::ACTS.iter().copied().flatten().copied()).collect();
    owned_actions.extend(crate::viewers::view::ACTS);
    for (state, _) in STATES {
        let mut h = window_in_state(state);
        h.settle();
        let views = h.exec.views();
        let areas = &h.see::<Stack>(&()).expect("области").order;
        let shown_views = areas.iter().filter_map(|area| views.read::<Area>(area));
        owned_actions.extend(shown_views.flat_map(|view| view.actions));
    }
    // Отбор видов использований есть только у меню с ними.
    let mut h = window_in_state("редактор");
    let usages = super::windows::listing("использования", &h.path(""));
    let request = Box::new(PopupRequest::Menu(usages));
    h.exec.send(ObserverProbeMsg::AskPopup(request));
    h.key("1");
    let answers = &h.see::<ObserverLog>(&()).expect("ответы").popup_answers;
    assert!(
        matches!(answers[..], [Reply::Answered(PopupAnswer::Filter(_))]),
        "{answers:?}"
    );
    owned_actions.push(KeyAction::UsagesFilter);
    for &action in KeyAction::ALL {
        let has_default_handler =
            default_handler(Action::Key(action), HitSpot::Keyboard, EDITOR).is_some();
        assert!(
            has_default_handler || owned_actions.contains(&action),
            "{action:?}"
        );
    }
}
