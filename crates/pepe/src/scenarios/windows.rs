//! Окошки-вопросы и меню с данными записей: вид сверяется с кадрами записей `окошки` и
//! `меню-с-данными` и здесь.

use std::{path::Path, sync::Arc};

use pepe_core::Encoding;
use pepe_ui::{
    draw::pen::{
        Role,
        Role::{Danger, Primary, Secondary},
    },
    keys::Act as K,
    text::{Phrase, Text, t},
};

use super::{
    harness::both,
    probes::{ObserverRecord, WitnessMsg},
};
use crate::{
    exec::view::{AreaId, Point},
    popup::{
        msg::{
            Anchor, CodeSnippet, DialogWidth, Item, MenuRequest, PlacesHeader, PopupRequest,
            Question, QuestionOption, RowIcon,
        },
        view::Dialog,
    },
};

/// Имя окошка, ширина и вид кнопок, предупреждение.
const LOOKS: &[(&str, f32, &[Role], bool)] = &[
    ("закрыть-файлы", 560.0, &[Danger, Secondary, Primary], false),
    ("закрыть-окно", 560.0, &[Danger, Secondary, Primary], false),
    ("файл-в-корзину", 480.0, &[Secondary, Primary], false),
    ("папку-в-корзину", 480.0, &[Secondary, Primary], false),
    ("место-занято", 520.0, &[Danger, Secondary, Primary], true),
    (
        "одно-место-занято",
        520.0,
        &[Danger, Secondary, Primary],
        true,
    ),
    ("перечитать", 480.0, &[Secondary, Primary], true),
    ("знака-нет", 520.0, &[Secondary, Primary], true),
    ("после-сбоя", 520.0, &[Danger, Primary], true),
    ("сброс-сочетаний", 380.0, &[Danger, Secondary], false),
    ("пакет", 480.0, &[Secondary, Primary], false),
    ("ссылка", 480.0, &[Secondary, Primary], false),
    ("терминал", 480.0, &[Primary], false),
];

/// Окошко `name` о файлах проекта `root`.
pub fn window(name: &str, root: &Path) -> Question {
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let choice = |text| QuestionOption::new(t(text));
    let danger = |text| QuestionOption::danger(t(text));
    let latin = Encoding::named("windows-1251").expect("кодировка").name();
    let unsaved = |exit, title, files: &[&str]| Question {
        title: t(title).into(),
        text: t(Text::UnsavedWillBeLost).into(),
        checks: files.iter().map(|name| (path(name), true)).collect(),
        paths: true,
        options: vec![
            danger(Text::DontSave),
            choice(Text::Cancel),
            QuestionOption::new(""),
        ],
        primary: 2,
        cancel: Some(1),
        save: Some((2, exit)),
        ..Question::default()
    };
    let pair = |title: String, name: &str, text, yes| Question {
        title,
        name: name.into(),
        text: t(text).into(),
        options: vec![choice(Text::Cancel), choice(yes)],
        primary: 1,
        cancel: Some(0),
        ..Question::default()
    };
    let trash = |name, text| pair(t(Text::TrashQuestion).into(), name, text, Text::ToTrash);
    let taken = |text, checks| Question {
        title: t(Text::NameTaken).into(),
        name: "a.txt".into(),
        text: t(text).into(),
        checks,
        options: vec![
            danger(Text::Replace),
            choice(Text::Skip),
            choice(Text::KeepBoth),
        ],
        primary: 2,
        cancel: Some(3),
        warning: true,
        size: DialogWidth::Wide,
        ..Question::default()
    };
    let need = |purpose: String, what: &str, name: &str, text, yes| {
        let title = Phrase::NeedFor {
            purpose: &purpose,
            what: &what,
        };

        pair(title.to_string(), name, text, yes)
    };
    let archive = || Phrase::ForArchives(&"7z").to_string();
    let warned = |question| Question {
        warning: true,
        ..question
    };
    match name {
        "закрыть-файлы" => {
            unsaved(false, Text::SaveBeforeClose, &["a.txt", "папка/b.php"])
        }
        "закрыть-окно" => unsaved(true, Text::SaveBeforeQuit, &["a.txt"]),
        "файл-в-корзину" => trash("a.txt", Text::TrashGoes),
        "папку-в-корзину" => trash("папка", Text::TrashGoesWithContents),
        "место-занято" => {
            let all = Phrase::ForAllTaken(2).to_string();

            taken(Text::TakenWhereCopied, vec![(all, false)])
        }
        "одно-место-занято" => taken(Text::TakenWhereMoved, Vec::new()),
        "перечитать" => {
            let title = Phrase::RereadIn(&latin).to_string();

            warned(pair(title, "a.txt", Text::RereadLosesEdits, Text::Reread))
        }
        "знака-нет" => {
            let title = Phrase::NotInEncoding {
                sign: 'й',
                encoding: &latin,
            };
            let question = pair(
                title.to_string(),
                "a.txt",
                Text::UnencodableHint,
                Text::SaveInUtf8,
            );

            warned(Question {
                size: DialogWidth::Wide,
                ..question
            })
        }
        "после-сбоя" => Question {
            title: Phrase::RescueFound(2).to_string(),
            name: "a.txt, b.php".into(),
            text: t(Text::RestoreHint).into(),
            options: vec![danger(Text::Discard), choice(Text::Restore)],
            primary: 1,
            warning: true,
            size: DialogWidth::Wide,
            ..Question::default()
        },
        "сброс-сочетаний" => Question {
            title: t(Text::ResetAllQuestion).into(),
            name: Phrase::ChangedCount(3).to_string(),
            options: vec![danger(Text::ResetStroke), choice(Text::Cancel)],
            primary: 1,
            cancel: Some(1),
            size: DialogWidth::Small,
            ..Question::default()
        },
        "пакет" => {
            let package = Phrase::AptPackage(&"p7zip-full").to_string();

            need(archive(), "7z", &package, Text::PackageNote, Text::Install)
        }
        "ссылка" => {
            let link = "https://docs.claude.com/en/docs/claude-code/setup";
            let purpose = t(Text::ForChat).into();

            need(
                purpose,
                "Claude Code",
                link,
                Text::ClaudeSetupNote,
                Text::OpenLink,
            )
        }
        "терминал" => {
            let command = "sudo apt install p7zip-full";
            let question = need(archive(), "7z", command, Text::RunInTerminal, Text::Install);

            Question {
                options: vec![choice(Text::Understood)],
                primary: 0,
                ..question
            }
        }
        _ => panic!("окошка `{name}` нет"),
    }
}

/// Меню `name` с данными; текст - `a.txt` проекта `root`.
pub fn listing(name: &str, root: &Path) -> MenuRequest {
    let plain = |text: &str, key| Item {
        text: text.into(),
        key,
        ..Item::default()
    };
    let signed = |sign, item| Item {
        icon: Some(sign),
        ..item
    };
    let usage = |line: usize, kinds| Item {
        detail: format!("b.rs:{}", line + 1),
        code: Some(CodeSnippet {
            spans: Arc::new([]),
            found: (8, 11),
        }),
        usage_kinds: kinds,
        place: Some((root.join("b.rs"), line)),
        ..plain("    let имя = открыть(имя);", None)
    };
    let of = |anchor, items| MenuRequest {
        origin: None,
        anchor,
        items,
        two_line_rows: false,
        places: None,
    };
    let window = |x, y| Anchor::Point(Point { x, y });
    let under = || Anchor::Text(root.join("a.txt"), (1, 2));
    let places = |title, hidden| {
        Some(PlacesHeader {
            title,
            name: "имя".into(),
            hidden,
        })
    };
    match name {
        "проекты" => {
            let recent = |name| Item {
                detail: "~/code".into(),
                removable: true,
                ..signed(RowIcon::Folder, plain(name, None))
            };
            let open = plain("Открыть папку", Some(K::ProjectOpen));
            let open = signed(RowIcon::FolderOpen, open);

            MenuRequest {
                two_line_rows: true,
                ..of(
                    window(60.0, 38.0),
                    vec![recent("alpha"), recent("beta"), open],
                )
            }
        }
        "вкладка" => {
            let items = vec![
                plain("Закрыть", Some(K::TabsClose)),
                plain("Найти в файле", Some(K::FindInFile)),
                plain("Без сочетания", None),
            ];

            of(window(890.0, 490.0), items)
        }
        "кодировки" => {
            let item = |at| plain(&format!("Кодировка {at}"), None);
            let mut items: Vec<_> = (0..40).map(item).collect();
            items[30].icon = Some(RowIcon::Check);

            of(window(300.0, 100.0), items)
        }
        "исправления" => {
            let fix = |text| signed(RowIcon::Fix, plain(text, None));

            of(
                under(),
                vec![fix("Добавить точку с запятой"), fix("Убрать")],
            )
        }
        "определения" => MenuRequest {
            places: places(Text::Definitions, None),
            ..of(under(), vec![usage(1, 0), usage(7, 0)])
        },
        "использования" => {
            let items = vec![usage(1, 1 << 6), usage(7, 1 << 5), usage(9, 1 | 1 << 5)];

            MenuRequest {
                places: places(Text::Usages, Some(1 << 6)),
                ..of(under(), items)
            }
        }
        _ => panic!("меню `{name}` нет"),
    }
}

/// Ширина, значок, вид кнопок - по данным вопроса; прежнее окошко того же спросившего снято.
#[test]
fn window_looks_follow_from_the_question() {
    both(&[("a.txt", "один\n")], |h| {
        for (number, (name, width, roles, warning)) in LOOKS.iter().enumerate() {
            let question = window(name, &h.path(""));
            h.exec
                .send(WitnessMsg::Pop(Box::new(PopupRequest::Question(question))));
            let view = h.see::<Dialog>(&AreaId::Modal).expect("окошко");
            let shown: Vec<Role> = view.buttons.iter().map(|(_, role)| *role).collect();
            assert_eq!((view.width, &shown[..]), (*width, *roles), "{name}");
            assert_eq!((view.close, view.warning), (true, *warning), "{name}");
            let answers = h
                .see::<ObserverRecord>(&())
                .map_or(0, |note| note.chosen.len());
            assert_eq!(answers, 0, "{name}: {number}");
        }
    });
}
