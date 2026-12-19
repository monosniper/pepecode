//! Каждое сочетание в состояниях окна - против эталона main (`crates/pepe/src/keymap/today.txt`):
//! те же поля, что `App::observed`. Чего у редактора ещё нет - в `LATER` (действие целиком) и
//! `PARTS` (часть итога); у ждущего действия итога нет вовсе.

use std::{collections::BTreeMap, path::PathBuf};

use pepe_lib::keymap::{Bindings, pressed::press::of};
use pepe_ui::keys::{Act as K, Context, KeyName, Mods, Stroke};

use super::{
    harness::Harness,
    probes::{Note, WitnessMsg},
};
use crate::{
    config::view::Language,
    exec::{
        Reply,
        input::{Act, Button, Source},
        view::{Area, EDITOR},
        work::{Answer, Lane},
    },
    files::view::TREE,
    guard::msg::GuardMsg,
    hints::view::Signed,
    list::{LATER, home},
    panes::view::Shown,
    popup::{msg::Picked, view::Listed},
    session::msg::SessionMsg,
    setup::view::Screen,
    texts::{
        msg::{Cause, TextsMsg},
        view::{Caret, Text},
    },
    viewers::view::{Viewed, ViewedView},
};

const TODAY: &str = include_str!("../../../pepe/src/keymap/today.txt");

const TEXT: &str = "alpha beta\nfoo bar foo\n    baz(1, 2);\n";

/// Часть итога, которой ещё нет: состояние (пусто - любое), действия (пусто - любые), поле,
/// задача и чего нет.
const PARTS: &[(&str, &[K], &str, u8, &str)] = &[
    (
        "",
        &[K::FileSave],
        "работа",
        13,
        "неправленый текст не пишется",
    ),
    (
        "настройки",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "",
        &[],
        "авторы",
        18,
        "навсегда: у main это флаг колонки и без git, next публикует колонку только у текста с авторами",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "состояния файлов",
        18,
        "навсегда: main спрашивает git о состояниях и у каталога без репозитория, next - только у репозитория (decisions.md, p18)",
    ),
    (
        "дерево",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "список найденного",
        &[],
        "список",
        14,
        "список - у пробного владельца",
    ),
    (
        "список найденного",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "редактор",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "дополнение",
        &[K::CodeDefinition, K::CodeImplementation, K::CodeUsages],
        "работа",
        17,
        "навсегда: у main в сцене дополнения первый знак работы - проверка окружения, вопрос серверу под ним не виден",
    ),
    (
        "перегрузки",
        &[K::CodeDefinition, K::CodeImplementation, K::CodeUsages],
        "работа",
        17,
        "навсегда: у main в сцене перегрузок первый знак работы - проверка окружения, вопрос серверу под ним не виден",
    ),
    (
        "дополнение",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "перегрузки",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "курсоры",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "поиск в файле",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "поиск по проекту",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "картинка",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "архив",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "выбор файла",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "меню текста",
        &[K::ListAccept, K::ListOpenAside],
        "авторы",
        18,
        "навсегда: у main это флаг колонки и без git, next публикует колонку только у текста с авторами",
    ),
    (
        "меню текста",
        &[K::ListAccept, K::ListOpenAside],
        "статус",
        18,
        "git нет",
    ),
];

/// Страница: эталон снят с main без окна, и она не листается. Её ход - в записях
/// `replay/текст-*`.
const PAGES: &[K] = &[
    K::CaretPageUp,
    K::CaretPageDown,
    K::CaretPageUpSelect,
    K::CaretPageDownSelect,
];

/// Стартовый экран: эталон снят с main без окна, и клавиши экрана в нём молчат (`welcome_key`
/// без листа редактора). Их ход - в `scenarios/session.rs`.
const WELCOME_KEYS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ListAccept,
    K::RecentForget,
];

/// Экран настроек у эталона - без окна: страница в строку, проверка окружения не кончается
/// (раздел без строк). Ход страниц и раздел - в сценариях `scenarios/setup.rs` и записях.
const WINDOWLESS: &[K] = &[K::ListPageUp, K::ListPageDown, K::FocusPrev];

/// Поиск по проекту и файла по имени: у этих состояний эталон снят без проекта.
const PROJECT: &[K] = &[
    K::FindProject,
    K::ReplaceProject,
    K::FindFile,
    K::GitBranches,
    K::GitCheckout,
    K::GitReview,
];

/// Переключатели строки поиска: с Ctrl нажатие не о них.
const SWITCHES: &[K] = &[K::FindCase, K::FindWord, K::FindRegex];

/// Состояния, в которых у эталона не кончилось чтение проекта: под его знаком прочих не видно;
/// так же и у дерева, когда из него зовут поиск.
const READING: &[&str] = &[
    "поиск по проекту",
    "выбор файла",
    "дерево",
    "список найденного",
];

/// Состояния, у которых эталон снят сценой main: проект - один `a.php`.
const SCENES: &[&str] = &["дополнение", "перегрузки"];
/// Действия меню проектов, которые открывают другой проект: у эталона под знаком чтения его
/// корня прочих не видно, а дерево - уже нового.
const SWITCH: &[K] = &[K::ListAccept, K::ListOpenAside];

type Fields = BTreeMap<String, String>;

/// Строит окно в состоянии; что в нём читает нажатие - контексты по порядку.
type State = (
    &'static str,
    fn(&mut Harness),
    &'static [&'static [Context]],
);

const EDITOR_READS: &[&[Context]] = &[&[Context::Editor, Context::Global]];

/// Клавиши у панели файлов.
const TREE_READS: &[&[Context]] = &[&[Context::Tree], &[Context::Editor, Context::Global]];

const STATES: [State; 17] = [
    ("редактор", editor, EDITOR_READS),
    (
        "курсоры",
        |h| {
            editor(h);
            h.key("Ctrl+Alt+Down");
        },
        EDITOR_READS,
    ),
    (
        "поиск в файле",
        |h| {
            editor(h);
            h.key("Ctrl+F");
            h.type_in("foo");
            h.work();
        },
        &[&[Context::Prompt], &[Context::Global]],
    ),
    (
        "поиск по проекту",
        |h| {
            h.open("a.txt", false);
            h.key("Ctrl+Shift+F");
            h.type_in("foo");
        },
        &[&[Context::Prompt], &[Context::Global]],
    ),
    (
        "выбор файла",
        |h| {
            h.open("a.txt", false);
            h.key("Ctrl+Shift+N");
            h.work();
        },
        &[&[Context::Prompt], &[Context::Global]],
    ),
    (
        "окошко",
        |h| {
            editor(h);
            h.key("X");
            let path = h.path("a.txt");
            h.exec.send(GuardMsg::Close(vec![path]));
        },
        &[&[Context::Modal]],
    ),
    (
        "вопрос о файле",
        |h| {
            editor(h);
            h.key("X");
            std::fs::remove_file(h.path("a.txt")).unwrap();
            h.watched(&["a.txt"]);
            h.work();
            assert_eq!(h.questions(), 1);
        },
        &[&[Context::Question], &[Context::Editor, Context::Global]],
    ),
    ("меню текста", text_menu, &[&[Context::Menu]]),
    (
        "настройки",
        |h| {
            editor(h);
            h.key("Ctrl+Comma");
        },
        &[&[Context::Settings], &[Context::Global]],
    ),
    (
        "меню проектов",
        |h| {
            editor(h);
            let recent = ["/r1", "/r2"].map(|root| (PathBuf::from(root), root[1..].to_owned()));
            h.exec
                .send(SessionMsg::Recent(Answer::Fresh(recent.into())));
            h.menu_button();
            h.settle();
        },
        &[&[Context::Menu]],
    ),
    (
        "дерево",
        |h| {
            editor(h);
            h.key("Alt+1");
        },
        TREE_READS,
    ),
    (
        "старт",
        |h| {
            h.exec.project(PathBuf::new());
            let recent = ["/r1", "/r2"].map(|root| (PathBuf::from(root), root[1..].to_owned()));
            h.exec
                .send(SessionMsg::Recent(Answer::Fresh(recent.into())));
            h.settle();
        },
        &[&[Context::Welcome], &[Context::Global]],
    ),
    (
        "список найденного",
        |h| {
            editor(h);
            h.exec
                .send(WitnessMsg::Hits(vec!["a.txt".into(), "b.txt".into()]));
        },
        TREE_READS,
    ),
    (
        "дополнение",
        completion,
        &[&[Context::Completion], &[Context::Editor, Context::Global]],
    ),
    ("картинка", |h| viewing(h, "pic.png", PNG), VIEWER_READS),
    ("архив", |h| viewing(h, "arc.zip", ZIP), VIEWER_READS),
    (
        "перегрузки",
        overloads,
        &[&[Context::Signature, Context::Editor, Context::Global]],
    ),
];

/// Клавиши у вида вкладки не текста: PARTS и LATER - по контексту текста под ним.
const VIEWER_READS: &[&[Context]] = &[&[Context::Editor, Context::Global]];

/// Картинка 1 на 1 и архив из 40 файлов `fN.txt`, как у эталона.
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
    h.press(at, Button::Right);
}

/// Сервер PHP в `a.php`: курсор - на (1, `column`).
fn php(h: &mut Harness, column: usize) {
    let module = Language::Php.module();
    h.configure(|settings| {
        settings.servers[module].command = "intelephense --stdio".into();
        settings.languages[module] = true;
    });
    h.greeting(Some(serde_json::json!({"result": {"capabilities": {
        "signatureHelpProvider": {"triggerCharacters": ["("]},
        "completionProvider": {},
    }}})));
    h.open("a.php", false);
    let (path, at) = (h.path("a.php"), (1, column).into());
    h.exec.send(TextsMsg::Go {
        path,
        at,
        cause: Cause::Quiet,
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
    assert!(h.see::<Signed>(&()).is_some(), "подсказка параметров");
}

fn editor(h: &mut Harness) {
    h.open("a.txt", false);
    let (path, at) = (h.path("a.txt"), (1, 4).into());
    h.exec.send(TextsMsg::Go {
        path,
        at,
        cause: Cause::Quiet,
    });
}

/// Вкладки, текст и курсоры показанного, строка ввода, строка статуса; `was` - прежние слова
/// списка строки.
fn observed(h: &Harness, was: &str) -> Fields {
    let shown = h.see::<Shown>(&()).expect("панели");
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
    let at = |it: pepe_core::Cursor| format!("{}:{}", it.line, it.column);
    let carets = active.and_then(|path| h.see::<Caret>(path)).map(|caret| {
        let carets = caret.carets.iter().map(|&(from, to)| match from == to {
            true => at(from),
            false => format!("{}-{}", at(from), at(to)),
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
        ("работа".into(), h.sign()),
        (
            "настройки".into(),
            format!("{:?}", h.see::<Screen>(&()).map(|it| it.at)),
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
    match h.see::<Viewed>(active?)? {
        ViewedView::Archive { unpacking, .. } => Some(*unpacking),
        _ => None,
    }
}

/// Что сменило нажатие: поля и начатые работы, работа - своим полем.
/// `highlight` - разбор текста считается потоком "подсветка".
fn outcome(h: &mut Harness, stroke: Stroke, highlight: bool) -> Fields {
    let before = observed(h, "");
    h.exec.key(&of(stroke));
    let note = h.see::<Note>(&());
    if let Some(Reply::Answered(Picked::Forget(row))) = note.and_then(|it| it.chosen.last()) {
        let mut rest = h.see::<Listed>(&()).expect("меню").items.to_vec();
        rest.remove(*row);
        h.exec.send(WitnessMsg::Reload(rest));
    }
    let after = observed(h, &before["список"]);
    let changed = after.into_iter().filter(|(name, now)| before[name] != *now);
    let mut changed: Fields = changed.collect();
    for work in h.exec.take_works() {
        let name = match (work.lane(), work.name()) {
            (Lane::Server(_), _) => continue,
            // У эталона нет каталога состояния: сеанс и недавние не пишутся.
            (Lane::Writes, Some("запись сеанса" | "недавние проекты")) =>
            {
                h.exec.done(work.run(&*h.world));
                continue;
            }
            // Разбор PHP состояния "дополнение": у main его в эталоне нет.
            (Lane::Highlight, _) if !highlight => continue,
            (Lane::Highlight, _) => Some("подсветка"),
            (Lane::Writes, Some("settings")) => Some("запись настроек"),
            (Lane::Writes, _) => Some("запись файлов"),
            (Lane::Reads, Some("dir")) => Some("чтение каталога"),
            (
                Lane::Tools,
                Some(name @ ("фоновая работа" | "поиск спасённого" | "чтение сеанса")),
            ) => Some(name),
            (Lane::Tools, Some("connections")) => Some("подключения"),
            (Lane::Tools, Some("survey")) => Some("проверка окружения"),
            (Lane::Clipboard, _) => Some("чтение буфера"),
            (Lane::Files, Some("unpack")) => Some("распаковка"),
            (Lane::Search, Some("find")) => Some("поиск в файле"),
            (Lane::Search, Some("walk")) => Some("индекс файлов"),
            (Lane::Search, Some("rank")) => Some("ранжирование"),
            (Lane::Git, Some("known")) => Some("ветки"),
            (Lane::Git, Some("heads")) => Some("текущая ветка"),
            // Ветки с сервера у main - та же работа, что известные локально.
            (Lane::Git, Some("served")) => None,
            (lane, name) => panic!("{lane:?} {name:?}: работы нет в эталоне"),
        };
        if let Some(name) = name {
            changed.insert(name.into(), String::new());
        }
        h.exec.done(work.run(&*h.world));
    }

    changed
}

/// Строка эталона по полям; `потоки` - по полю на работу.
fn fields(line: &str) -> Fields {
    let mut fields = Fields::new();
    for field in line.split("; ") {
        match field.split_once(": ") {
            Some(("потоки", names)) => {
                fields.extend(names.split(", ").map(|it| (it.to_owned(), String::new())));
            }
            Some((name, value)) => _ = fields.insert(name.into(), value.into()),
            None => {
                let (name, _) = field.split_once(':').expect("поле эталона");
                fields.insert(name.into(), String::new());
            }
        }
    }

    fields
}

fn later(act: K) -> Option<u8> {
    let later = LATER.iter().find(|(_, acts)| acts.contains(&act));

    later.map(|(task, _)| *task)
}

/// Сочетания состояния `name` - как в main.
fn check(name: &str) {
    let keys = Bindings::default();
    let (mut differ, mut waited) = (Vec::new(), BTreeMap::<u8, usize>::new());
    // Дополнение main строит сценой: в проекте один `a.php`.
    let scene = SCENES.contains(&name);
    let files: &[(&str, &str)] = match scene {
        true => &[("a.php", TEXT)],
        false => &[("a.txt", TEXT), ("b.txt", "b\n")],
    };
    let state = STATES.iter().find(|(of, ..)| *of == name);
    let (_, build, reads) = state.expect("состояние");
    {
        let state = format!("{name} | ");
        let today = TODAY.lines().filter_map(|line| line.strip_prefix(&state));
        let today: BTreeMap<&str, Fields> = today
            .map(|line| line.split_once(" | ").expect("строка эталона"))
            .map(|(stroke, rest)| (stroke, fields(rest)))
            .collect();
        assert!(today.len() > 20, "{name}");
        let strokes = KeyName::all().flat_map(|key| (0..16).map(move |it| (Mods(it), key)));
        for stroke in strokes.map(|(mods, key)| Stroke::new(mods, key)) {
            let dirs: &[&str] = if scene { &[] } else { &["src"] };
            let mut h = Harness::with_dirs(files, dirs, false);
            build(&mut h);
            let mut now = outcome(&mut h, stroke, name != "дополнение");
            let mut was = today.get(&*stroke.file_name()).cloned().unwrap_or_default();
            let ctrl = stroke.mods.has(Mods::CTRL);
            let read = |chain| {
                let act = keys.find(stroke, chain);

                act.filter(|act| !(ctrl && SWITCHES.contains(act)))
            };
            let act = reads.iter().find_map(|chain| read(chain));
            // У main в прочих состояниях проекта нет, а с ним - и дерева.
            let switch = name == "меню проектов" && act.is_some_and(|act| SWITCH.contains(&act));
            let project = *reads == TREE_READS || READING.contains(&name) || switch || scene;
            if !project {
                now.retain(|field, _| !["дерево", "панель"].contains(&field.as_str()));
            }
            if name == "старт" && act.is_some_and(|act| WELCOME_KEYS.contains(&act)) {
                assert_eq!(was, Fields::new());
                continue;
            }
            // У сцены main окно есть, и страница листается.
            if act.is_some_and(|act| PAGES.contains(&act)) && !scene {
                assert_eq!(was, Fields::new());
                continue;
            }
            if name == "настройки" && act.is_some_and(|act| WINDOWLESS.contains(&act)) {
                for field in ["настройки", "работа", "проверка окружения"]
                {
                    now.remove(field);
                    was.remove(field);
                }
            }
            if act.is_some_and(|act| PROJECT.contains(&act)) && !project {
                assert_eq!(was, Fields::new());
                continue;
            }
            if let Some(task) = act.and_then(later) {
                *waited.entry(task).or_default() += 1;
                // Нажатие мимо списка дополнения снимает его и тогда, когда действие ждёт.
                was.retain(|field, _| scene && field == "меню");
            }
            for (at, acts, field, task, _) in PARTS {
                let of = acts.is_empty() || act.is_some_and(|act| acts.contains(&act));
                let here = at.is_empty() || *at == name;
                if here && of && was.remove(*field).is_some() {
                    *waited.entry(*task).or_default() += 1;
                }
            }
            let waits = |field: &str| {
                PARTS.iter().any(|(at, acts, part, ..)| {
                    *part == field
                        && (at.is_empty() || *at == name)
                        && act.is_some_and(|act| acts.contains(&act))
                })
            };
            // Выбор папки зажигает свой знак - под знаком чтения проекта эталона его не видно.
            let under = |act: K| PROJECT.contains(&act) || act == K::ProjectOpen;
            let reading = READING.contains(&name) || switch || project && act.is_some_and(under);
            // У сцены main знак работы занят своим: другие в эталоне не видны.
            let hidden = |field: &str| field == "работа" && (reading || scene);
            let now = now.into_iter();
            let now: Fields = now
                .filter(|(field, _)| !waits(field) && !hidden(field))
                .collect();
            if now != was {
                differ.push(format!(
                    "{name} | {} | {now:?}\n  main: {was:?}",
                    stroke.file_name()
                ));
            }
        }
    }
    println!("ждёт по задачам: {waited:?}");
    assert!(
        differ.is_empty(),
        "расхождений с main {}:\n{}",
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

/// У каждого действия раскладки один хозяин: дом, область или строка в `LATER`.
#[test]
fn every_act_has_one_owner() {
    /// Действия, которые берут окошки, меню, список дополнения и подсказка параметров.
    const POPUP: &[K] = &[
        K::CompletionInsert,
        K::SignaturePrev,
        K::SignatureNext,
        K::ChoicePrev,
        K::ChoiceNext,
        K::FocusNext,
        K::FocusPrev,
        K::ListUp,
        K::ListDown,
        K::ListPageUp,
        K::ListPageDown,
        K::ListFirst,
        K::ListLast,
        K::ListAccept,
        K::ListOpenAside,
        K::RecentForget,
        K::UsagesFilter,
        K::ButtonPress,
    ];
    let mut h = Harness::new(&[("a.txt", "a")], false);
    h.open("a.txt", false);
    let acts = h.see::<Area>(&h.text_area("a.txt")).expect("область").acts;
    let tree = h.see::<Area>(&TREE).expect("дерево").acts;
    for &act in K::ALL {
        let home = home(Act::Key(act), Source::Keyboard, EDITOR).is_some();
        let finds = crate::search::ACTS.iter().any(|acts| acts.contains(&act))
            || crate::viewers::view::ACTS.contains(&act);
        let owned = [acts, tree, POPUP].iter().any(|of| of.contains(&act)) || home || finds;
        assert!(owned != later(act).is_some(), "{act:?}");
    }
}
