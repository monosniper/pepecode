//! Каждое сочетание в состояниях окна - против эталона main (`crates/pepe/src/keymap/today.txt`):
//! те же поля, что `App::observed`. Чего у редактора ещё нет - в `LATER` (действие целиком) и
//! `PARTS` (часть итога); у ждущего действия итога нет вовсе.

use std::collections::BTreeMap;

use pepe_lib::keymap::{Bindings, pressed::press::of};
use pepe_ui::{
    keys::{Act as K, Context, KeyName, Mods, Stroke},
    text::{Text as Label, t},
};

use super::{
    harness::Harness,
    probes::{Note, WitnessMsg},
};
use crate::{
    config::view::Language,
    exec::{
        Reply,
        input::{Act, Button, Source},
        view::{Area, EDITOR, Point},
        work::Lane,
    },
    files::view::TREE,
    guard::msg::GuardMsg,
    hints::view::Signed,
    list::{LATER, home},
    panes::view::Shown,
    popup::{
        msg::{Anchor, Ask, Item, Listing, Picked},
        view::Listed,
    },
    texts::{
        msg::{Cause, TextsMsg},
        view::{Caret, Text},
    },
};

const TODAY: &str = include_str!("../../../pepe/src/keymap/today.txt");

const TEXT: &str = "alpha beta\nfoo bar foo\n    baz(1, 2);\n";

/// Часть итога, которой ещё нет: состояние (пусто - любое), действия (пусто - любые), поле,
/// задача и чего нет.
const PARTS: &[(&str, &[K], &str, u8, &str)] = &[
    (
        "",
        &[K::CodeSizeReset],
        "работа",
        21,
        "файл настроек не пишется",
    ),
    (
        "",
        &[K::FileSave],
        "работа",
        13,
        "неправленый текст не пишется",
    ),
    ("", &[], "авторы", 18, "git нет"),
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
    ("", &[], "запись настроек", 21, "файл настроек не пишется"),
    (
        "редактор",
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
        "выбор файла",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    ("", &[K::CodeFixes], "меню", 15, "исправления - упрощённые"),
    (
        "вопрос о файле",
        &[K::ListAccept],
        "меню",
        15,
        "исправления - упрощённые",
    ),
    (
        "меню текста",
        &[K::ListAccept, K::ListOpenAside],
        "авторы",
        18,
        "git нет",
    ),
    (
        "меню текста",
        &[K::ListAccept, K::ListOpenAside],
        "статус",
        18,
        "git нет",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "вкладки",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "текст",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "курсоры",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "дерево",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "чтение каталога",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "поиск спасённого",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "чтение сеанса",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "текущая ветка",
        23,
        "проект не меняется",
    ),
    (
        "меню проектов",
        &[K::ListAccept, K::ListOpenAside],
        "состояния файлов",
        23,
        "проект не меняется",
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

/// Поиск по проекту и файла по имени: у этих состояний эталон снят без проекта.
const PROJECT: &[K] = &[K::FindProject, K::ReplaceProject, K::FindFile];

/// Переключатели строки поиска: с Ctrl нажатие не о них.
const SWITCHES: &[K] = &[K::FindCase, K::FindWord, K::FindRegex];

/// Состояния, у которых эталон снят сценой main: проект - один `a.php`.
const SCENES: &[&str] = &["перегрузки"];

/// Состояния, в которых у эталона не кончилось чтение проекта: под его знаком прочих не видно;
/// так же и у дерева, когда из него зовут поиск.
const READING: &[&str] = &["поиск по проекту", "выбор файла"];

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

const STATES: [State; 12] = [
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
        "меню проектов",
        |h| {
            let open = Item {
                key: Some(K::ProjectOpen),
                text: t(Label::OpenFolder).into(),
                ..Item::default()
            };
            h.exec.send(WitnessMsg::Pop(Box::new(Ask::Menu(Listing {
                origin: None,
                anchor: Anchor::Point(Point::default()),
                items: vec![project("r1"), project("r2"), open],
                tall: true,
                places: None,
            }))));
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
        "список найденного",
        |h| {
            editor(h);
            h.exec
                .send(WitnessMsg::Hits(vec!["a.txt".into(), "b.txt".into()]));
        },
        TREE_READS,
    ),
    (
        "перегрузки",
        overloads,
        &[&[Context::Signature, Context::Editor, Context::Global]],
    ),
];

fn project(name: &str) -> Item {
    Item {
        text: name.into(),
        forget: true,
        ..Item::default()
    }
}

/// Меню правой кнопки у одного курсора без выделения.
fn text_menu(h: &mut Harness) {
    editor(h);
    let at = h.at(&h.text_area("a.txt"), 1, 4);
    h.press(at, Button::Right);
}

/// Сервер PHP в `a.php`: курсор - на (1, 4).
fn php(h: &mut Harness) {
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
    let (path, at) = (h.path("a.php"), (1, 4).into());
    h.exec.send(TextsMsg::Go {
        path,
        at,
        cause: Cause::Quiet,
    });
}

/// Подсказка параметров с двумя перегрузками у курсора: ответ сервера на Ctrl+P.
fn overloads(h: &mut Harness) {
    let signature = |label: &str| serde_json::json!({"label": label});
    let help = serde_json::json!({"signatures": [signature("baz(a)"), signature("baz(a, b)")]});
    h.answers("textDocument/signatureHelp", Ok(help));
    php(h);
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
        ("перенос".into(), h.wrapped().to_string()),
        ("дерево".into(), h.tree_words()),
        ("панель".into(), h.panel_words()),
        ("подсказка".into(), h.signed()),
    ]);
    fields.extend(popups);

    fields
}

/// Что сменило нажатие: поля и начатые работы, работа - своим полем.
fn outcome(h: &mut Harness, stroke: Stroke) -> Fields {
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
        let name = match work.lane() {
            Lane::Writes => "запись файлов",
            Lane::Clipboard => "чтение буфера",
            Lane::Server(_) => continue,
            Lane::Highlight => "подсветка",
            Lane::Search => match work.name() {
                Some("find") => "поиск в файле",
                Some("walk") => "индекс файлов",
                Some("rank") => "ранжирование",
                name => panic!("{name:?}: работы нет в эталоне"),
            },
            lane => panic!("{lane:?}: работы нет в эталоне"),
        };
        changed.insert(name.into(), String::new());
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
        assert!(today.len() > 90, "{name}");
        let strokes = KeyName::all().flat_map(|key| (0..16).map(move |it| (Mods(it), key)));
        for stroke in strokes.map(|(mods, key)| Stroke::new(mods, key)) {
            let dirs: &[&str] = if scene { &[] } else { &["src"] };
            let mut h = Harness::with_dirs(files, dirs, false);
            build(&mut h);
            let mut now = outcome(&mut h, stroke);
            // У main в прочих состояниях проекта нет, а с ним - и дерева.
            let project = *reads == TREE_READS || READING.contains(&name) || scene;
            if !project {
                now.retain(|field, _| !["дерево", "панель"].contains(&field.as_str()));
            }
            let mut was = today.get(&*stroke.file_name()).cloned().unwrap_or_default();
            let ctrl = stroke.mods.has(Mods::CTRL);
            let read = |chain| {
                let act = keys.find(stroke, chain);

                act.filter(|act| !(ctrl && SWITCHES.contains(act)))
            };
            let act = reads.iter().find_map(|chain| read(chain));
            // У сцены main окно есть, и страница листается.
            if act.is_some_and(|act| PAGES.contains(&act)) && !scene {
                assert_eq!(was, Fields::new());
                continue;
            }
            if act.is_some_and(|act| PROJECT.contains(&act)) && !project {
                assert_eq!(was, Fields::new());
                continue;
            }
            if let Some(task) = act.and_then(later) {
                *waited.entry(task).or_default() += 1;
                was.clear();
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
            let reading =
                READING.contains(&name) || project && act.is_some_and(|act| PROJECT.contains(&act));
            let hidden = |field: &str| field == "работа" && reading;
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
    ($($test:ident = $name:literal;)*) => {
        $(#[test]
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
    projects_menu_today = "меню проектов";
    tree_today = "дерево";
    listing_today = "список найденного";
    overloads_today = "перегрузки";
}

/// У каждого действия раскладки один хозяин: дом, область или строка в `LATER`.
#[test]
fn every_act_has_one_owner() {
    /// Действия, которые берут окошки, меню и подсказка параметров.
    const POPUP: &[K] = &[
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
        let finds = crate::search::ACTS.iter().any(|acts| acts.contains(&act));
        let owned = [acts, tree, POPUP].iter().any(|of| of.contains(&act)) || home || finds;
        assert!(owned != later(act).is_some(), "{act:?}");
    }
}
