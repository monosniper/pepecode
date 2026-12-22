//! Окошки-вопросы и меню с данными записей: вид сверяется с кадрами записей `окошки` и
//! `меню-с-данными` и здесь.

use std::{path::Path, sync::Arc};

use pepe_core::FileEncoding;
use pepe_ui::{
    draw::parts::{
        ButtonKind,
        ButtonKind::{Danger, Primary, Secondary},
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::{
    harness::in_both_orders,
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    exec::view::{AreaId, Point},
    popup::{
        msg::{
            Anchor, CodeSnippet, DialogWidth, Item, ItemIcon, LocationsHeader, MenuRequest,
            PopupQuestion, PopupRequest, QuestionOption,
        },
        view::Dialog,
    },
};

/// Имя окошка, ширина и вид кнопок, предупреждение.
const LOOKS: &[(&str, f32, &[ButtonKind], bool)] = &[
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
pub fn window(name: &str, root: &Path) -> PopupQuestion {
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let choice = |text| QuestionOption::new(t(text));
    let danger = |text| QuestionOption::danger(t(text));
    let latin = FileEncoding::named("windows-1251")
        .expect("кодировка")
        .name();
    let unsaved = |exit, title, files: &[&str]| PopupQuestion {
        title: t(title).into(),
        text: t(UiText::UnsavedWillBeLost).into(),
        checks: files.iter().map(|name| (path(name), true)).collect(),
        paths: true,
        options: vec![
            danger(UiText::DontSave),
            choice(UiText::Cancel),
            QuestionOption::new(""),
        ],
        primary: 2,
        cancel: Some(1),
        save: Some((2, exit)),
        ..PopupQuestion::default()
    };
    let pair = |title: String, name: &str, text, yes| PopupQuestion {
        title,
        name: name.into(),
        text: t(text).into(),
        options: vec![choice(UiText::Cancel), choice(yes)],
        primary: 1,
        cancel: Some(0),
        ..PopupQuestion::default()
    };
    let trash = |name, text| pair(t(UiText::TrashQuestion).into(), name, text, UiText::ToTrash);
    let taken = |text, checks| PopupQuestion {
        title: t(UiText::NameTaken).into(),
        name: "a.txt".into(),
        text: t(text).into(),
        checks,
        options: vec![
            danger(UiText::Replace),
            choice(UiText::Skip),
            choice(UiText::KeepBoth),
        ],
        primary: 2,
        cancel: Some(3),
        warning: true,
        size: DialogWidth::Wide,
        ..PopupQuestion::default()
    };
    let requirement_question = |purpose: String, what: &str, name: &str, text, yes| {
        let title = Phrase::NeedFor {
            purpose: &purpose,
            what: &what,
        };

        pair(title.to_string(), name, text, yes)
    };
    let archive = || Phrase::ForArchives(&"7z").to_string();
    let warned = |question| PopupQuestion {
        warning: true,
        ..question
    };
    match name {
        "закрыть-файлы" => {
            unsaved(false, UiText::SaveBeforeClose, &["a.txt", "папка/b.php"])
        }
        "закрыть-окно" => unsaved(true, UiText::SaveBeforeQuit, &["a.txt"]),
        "файл-в-корзину" => trash("a.txt", UiText::TrashGoes),
        "папку-в-корзину" => trash("папка", UiText::TrashGoesWithContents),
        "место-занято" => {
            let all = Phrase::ForAllTaken(2).to_string();

            taken(UiText::TakenWhereCopied, vec![(all, false)])
        }
        "одно-место-занято" => taken(UiText::TakenWhereMoved, Vec::new()),
        "перечитать" => {
            let title = Phrase::RereadIn(&latin).to_string();

            warned(pair(
                title,
                "a.txt",
                UiText::RereadLosesEdits,
                UiText::Reread,
            ))
        }
        "знака-нет" => {
            let title = Phrase::NotInEncoding {
                sign: 'й',
                encoding: &latin,
            };
            let question = pair(
                title.to_string(),
                "a.txt",
                UiText::UnencodableHint,
                UiText::SaveInUtf8,
            );

            warned(PopupQuestion {
                size: DialogWidth::Wide,
                ..question
            })
        }
        "после-сбоя" => PopupQuestion {
            title: Phrase::RescueFound(2).to_string(),
            name: "a.txt, b.php".into(),
            text: t(UiText::RestoreHint).into(),
            options: vec![danger(UiText::Discard), choice(UiText::Restore)],
            primary: 1,
            warning: true,
            size: DialogWidth::Wide,
            ..PopupQuestion::default()
        },
        "сброс-сочетаний" => PopupQuestion {
            title: t(UiText::ResetAllQuestion).into(),
            name: Phrase::ChangedCount(3).to_string(),
            options: vec![danger(UiText::ResetShortcut), choice(UiText::Cancel)],
            primary: 1,
            cancel: Some(1),
            size: DialogWidth::Small,
            ..PopupQuestion::default()
        },
        "пакет" => {
            let package = Phrase::AptPackage(&"p7zip-full").to_string();

            requirement_question(
                archive(),
                "7z",
                &package,
                UiText::PackageNote,
                UiText::Install,
            )
        }
        "ссылка" => {
            let link = "https://docs.claude.com/en/docs/claude-code/setup";
            let purpose = t(UiText::ForChat).into();

            requirement_question(
                purpose,
                "Claude Code",
                link,
                UiText::ClaudeSetupNote,
                UiText::OpenLink,
            )
        }
        "терминал" => {
            let command = "sudo apt install p7zip-full";
            let question = requirement_question(
                archive(),
                "7z",
                command,
                UiText::RunInTerminal,
                UiText::Install,
            );

            PopupQuestion {
                options: vec![choice(UiText::Understood)],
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
        location: Some((root.join("b.rs"), line)),
        ..plain("    let имя = открыть(имя);", None)
    };
    let of = |anchor, items| MenuRequest {
        cause: None,
        anchor,
        items,
        two_line_rows: false,
        locations_header: None,
    };
    let window = |x, y| Anchor::Point(Point { x, y });
    let under = || Anchor::Text(root.join("a.txt"), (1, 2));
    let places = |title, hidden| {
        Some(LocationsHeader {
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
                ..signed(ItemIcon::Folder, plain(name, None))
            };
            let open = plain("Открыть папку", Some(KeyAction::ProjectOpen));
            let open = signed(ItemIcon::FolderOpen, open);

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
                plain("Закрыть", Some(KeyAction::TabsClose)),
                plain("Найти в файле", Some(KeyAction::FindInFile)),
                plain("Без сочетания", None),
            ];

            of(window(890.0, 490.0), items)
        }
        "кодировки" => {
            let item = |at| plain(&format!("Кодировка {at}"), None);
            let mut items: Vec<_> = (0..40).map(item).collect();
            items[30].icon = Some(ItemIcon::Check);

            of(window(300.0, 100.0), items)
        }
        "исправления" => {
            let fix = |text| signed(ItemIcon::Fix, plain(text, None));

            of(
                under(),
                vec![fix("Добавить точку с запятой"), fix("Убрать")],
            )
        }
        "определения" => MenuRequest {
            locations_header: places(UiText::Definitions, None),
            ..of(under(), vec![usage(1, 0), usage(7, 0)])
        },
        "использования" => {
            let items = vec![usage(1, 1 << 6), usage(7, 1 << 5), usage(9, 1 | 1 << 5)];

            MenuRequest {
                locations_header: places(UiText::Usages, Some(1 << 6)),
                ..of(under(), items)
            }
        }
        _ => panic!("меню `{name}` нет"),
    }
}

/// Ширина, значок, вид кнопок - по данным вопроса; прежнее окошко того же спросившего отменено.
#[test]
fn window_looks_follow_from_the_question() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        for (number, (name, width, roles, warning)) in LOOKS.iter().enumerate() {
            let question = window(name, &h.path(""));
            h.exec.send(ObserverProbeMsg::AskPopup(Box::new(
                PopupRequest::Question(question),
            )));
            let view = h.see::<Dialog>(&AreaId::Modal).expect("окошко");
            let shown: Vec<ButtonKind> = view.buttons.iter().map(|(_, role)| *role).collect();
            assert_eq!((view.width, &shown[..]), (*width, *roles), "{name}");
            assert_eq!((view.close, view.warning), (true, *warning), "{name}");
            let answers = h
                .see::<ObserverLog>(&())
                .map_or(0, |note| note.chosen.len());
            assert_eq!(answers, 0, "{name}: {number}");
        }
    });
}
