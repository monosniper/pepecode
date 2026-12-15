//! Каждое сочетание в состояниях окна - против эталона main (`crates/pepe/src/keymap/today.txt`):
//! те же поля, что `App::observed`. Чего у редактора ещё нет - в `LATER` (действие целиком) и
//! `PARTS` (часть итога); у ждущего действия итога нет вовсе.

use std::collections::BTreeMap;

use pepe_lib::keymap::{Bindings, pressed::press::of};
use pepe_ui::keys::{Act as K, Context, KeyName, Mods, Stroke};

use super::harness::Harness;
use crate::{
    exec::{
        input::{Act, Source},
        view::{Area, EDITOR, Sign, Working},
        work::Lane,
    },
    list::{LATER, home},
    panes::view::Shown,
    texts::{
        msg::TextsMsg,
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
    (
        "поиск в файле",
        &[],
        "работа",
        14,
        "строка поиска - упрощённая",
    ),
    ("", &[], "строка", 14, "строка поиска - упрощённая"),
    (
        "",
        &[],
        "поиск в файле",
        14,
        "список найденного не строится",
    ),
    ("", &[], "запись настроек", 21, "файл настроек не пишется"),
    (
        "",
        &[K::FileSave],
        "запись файлов",
        13,
        "неправленый текст не пишется",
    ),
    (
        "поиск в файле",
        &[
            K::FindNext,
            K::FindPrev,
            K::ListUp,
            K::ListDown,
            K::ListAccept,
            K::ListOpenAside,
        ],
        "курсоры",
        14,
        "найденное не выделяется",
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

/// Переключатели строки поиска: с Ctrl нажатие не о них.
const SWITCHES: &[K] = &[K::FindCase, K::FindWord, K::FindRegex];

type Fields = BTreeMap<String, String>;

/// Строит окно в состоянии; что в нём читает нажатие - контексты по порядку.
type State = (
    &'static str,
    fn(&mut Harness),
    &'static [&'static [Context]],
);

const EDITOR_READS: &[&[Context]] = &[&[Context::Editor, Context::Global]];

const STATES: [State; 3] = [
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
            for key in ["Ctrl+F", "f", "o", "o"] {
                h.key(key);
            }
        },
        &[&[Context::Prompt], &[Context::Global]],
    ),
];

fn editor(h: &mut Harness) {
    h.open("a.txt", false);
    let (path, at) = (h.path("a.txt"), (1, 4));
    h.exec.send(TextsMsg::Go { path, at });
}

/// Горящие знаки работ.
fn signs(h: &Harness) -> Vec<Sign> {
    let working = h.see::<Working>(&()).expect("знаки").iter();

    working.map(|(sign, _)| *sign).collect()
}

/// Вкладки, текст и курсоры показанного, строка статуса.
fn observed(h: &Harness) -> Fields {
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

    Fields::from([
        ("вкладки".into(), tabs.collect::<Vec<_>>().join(" ")),
        ("текст".into(), text.unwrap_or_default()),
        ("курсоры".into(), carets.unwrap_or_default()),
        (
            "статус".into(),
            h.notice()
                .map_or(String::new(), |(text, _)| text.to_owned()),
        ),
        ("работа".into(), format!("{:?}", signs(h))),
    ])
}

/// Что сменило нажатие: поля и начатые работы, работа - своим полем.
fn outcome(h: &mut Harness, stroke: Stroke) -> Fields {
    let before = observed(h);
    h.exec.key(&of(stroke));
    let after = observed(h);
    let changed = after.into_iter().filter(|(name, now)| before[name] != *now);
    let mut changed: Fields = changed.collect();
    for work in h.exec.take_works() {
        let name = match work.lane() {
            Lane::Writes => "запись файлов",
            Lane::Server(_) => continue,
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

#[test]
fn keys_today() {
    let keys = Bindings::default();
    let (mut differ, mut waited) = (Vec::new(), BTreeMap::<u8, usize>::new());
    let files = [("a.txt", TEXT)];
    for (name, build, reads) in STATES {
        let state = format!("{name} | ");
        let today = TODAY.lines().filter_map(|line| line.strip_prefix(&state));
        let today: BTreeMap<&str, Fields> = today
            .map(|line| line.split_once(" | ").expect("строка эталона"))
            .map(|(stroke, rest)| (stroke, fields(rest)))
            .collect();
        assert!(today.len() > 200, "{name}");
        let strokes = KeyName::all().flat_map(|key| (0..16).map(move |it| (Mods(it), key)));
        for stroke in strokes.map(|(mods, key)| Stroke::new(mods, key)) {
            let mut h = Harness::new(&files, false);
            build(&mut h);
            let now = outcome(&mut h, stroke);
            let mut was = today.get(&*stroke.file_name()).cloned().unwrap_or_default();
            let ctrl = stroke.mods.has(Mods::CTRL);
            let read = |chain| {
                let act = keys.find(stroke, chain);

                act.filter(|act| !(ctrl && SWITCHES.contains(act)))
            };
            let act = reads.iter().find_map(|chain| read(chain));
            if act.is_some_and(|act| PAGES.contains(&act)) {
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
                    *part == field && *at == name && act.is_some_and(|act| acts.contains(&act))
                })
            };
            let now: Fields = now.into_iter().filter(|(field, _)| !waits(field)).collect();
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
        differ[..differ.len().min(20)].join("\n")
    );
}

/// У каждого действия раскладки один хозяин: дом, область или строка в `LATER`.
#[test]
fn every_act_has_one_owner() {
    /// Действия, которые берут окошки и меню.
    const POPUP: &[K] = &[
        K::ChoicePrev,
        K::ChoiceNext,
        K::FocusNext,
        K::FocusPrev,
        K::ListUp,
        K::ListDown,
        K::ListAccept,
        K::ButtonPress,
    ];
    let mut h = Harness::new(&[("a.txt", "a")], false);
    h.open("a.txt", false);
    let acts = h.see::<Area>(&h.text_area("a.txt")).expect("область").acts;
    for &act in K::ALL {
        let home = home(Act::Key(act), Source::Keyboard, EDITOR).is_some();
        let owned = acts.contains(&act) || POPUP.contains(&act) || home;
        assert!(owned != later(act).is_some(), "{act:?}");
    }
}
