//! Окошки с вопросами и меню, данные для которых взяты из записей `окошки` и `меню-с-данными`.
//! Здесь сверяется вид окошек, а кадры - при воспроизведении записей.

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

/// Имя окошка, его ширина, виды кнопок и есть ли предупреждение.
const DIALOG_LOOKS: &[(&str, f32, &[ButtonKind], bool)] = &[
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

/// Вопрос окошка `name`; файлы в нём принадлежат проекту `root`.
pub fn window(name: &str, root: &Path) -> PopupQuestion {
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let choice = |text| QuestionOption::new(t(text));
    let danger = |text| QuestionOption::danger(t(text));
    let encoding_name = FileEncoding::named("windows-1251")
        .expect("кодировка")
        .name();
    let unsaved_question = |is_exit, title, files: &[&str]| PopupQuestion {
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
        save: Some((2, is_exit)),
        ..PopupQuestion::default()
    };
    let two_button_question = |title: String, name: &str, text, confirm_label| PopupQuestion {
        title,
        name: name.into(),
        text: t(text).into(),
        options: vec![choice(UiText::Cancel), choice(confirm_label)],
        primary: 1,
        cancel: Some(0),
        ..PopupQuestion::default()
    };
    let trash_question = |name, text| {
        two_button_question(t(UiText::TrashQuestion).into(), name, text, UiText::ToTrash)
    };
    let name_taken_question = |text, checks| PopupQuestion {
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
    let requirement_question = |purpose: String, program: &str, name: &str, text, confirm_label| {
        let title = Phrase::NeedFor {
            purpose: &purpose,
            what: &program,
        };

        two_button_question(title.to_string(), name, text, confirm_label)
    };
    let archive_purpose = || Phrase::ForArchives(&"7z").to_string();
    let with_warning = |question| PopupQuestion {
        warning: true,
        ..question
    };
    match name {
        "закрыть-файлы" => {
            unsaved_question(false, UiText::SaveBeforeClose, &["a.txt", "папка/b.php"])
        }
        "закрыть-окно" => unsaved_question(true, UiText::SaveBeforeQuit, &["a.txt"]),
        "файл-в-корзину" => trash_question("a.txt", UiText::TrashGoes),
        "папку-в-корзину" => trash_question("папка", UiText::TrashGoesWithContents),
        "место-занято" => {
            let for_all_label = Phrase::ForAllTaken(2).to_string();

            name_taken_question(UiText::TakenWhereCopied, vec![(for_all_label, false)])
        }
        "одно-место-занято" => {
            name_taken_question(UiText::TakenWhereMoved, Vec::new())
        }
        "перечитать" => {
            let title = Phrase::RereadIn(&encoding_name).to_string();

            with_warning(two_button_question(
                title,
                "a.txt",
                UiText::RereadLosesEdits,
                UiText::Reread,
            ))
        }
        "знака-нет" => {
            let title = Phrase::NotInEncoding {
                sign: 'й',
                encoding: &encoding_name,
            };
            let question = two_button_question(
                title.to_string(),
                "a.txt",
                UiText::UnencodableHint,
                UiText::SaveInUtf8,
            );

            with_warning(PopupQuestion {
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
            let package_label = Phrase::AptPackage(&"p7zip-full").to_string();

            requirement_question(
                archive_purpose(),
                "7z",
                &package_label,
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
                archive_purpose(),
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

/// Меню `name`, для которого нужны данные. Текст под ним - `a.txt` проекта `root`.
pub fn listing(name: &str, root: &Path) -> MenuRequest {
    let text_item = |text: &str, key| Item {
        text: text.into(),
        key,
        ..Item::default()
    };
    let with_icon = |icon, item| Item {
        icon: Some(icon),
        ..item
    };
    let usage_item = |line: usize, kinds| Item {
        detail: format!("b.rs:{}", line + 1),
        code: Some(CodeSnippet {
            spans: Arc::new([]),
            found: (8, 11),
        }),
        usage_kinds: kinds,
        location: Some((root.join("b.rs"), line)),
        ..text_item("    let имя = открыть(имя);", None)
    };
    let menu_of = |anchor, items| MenuRequest {
        cause: None,
        anchor,
        items,
        two_line_rows: false,
        locations_header: None,
    };
    let window_anchor = |x, y| Anchor::Point(Point { x, y });
    let text_anchor = || Anchor::Text(root.join("a.txt"), (1, 2));
    let header = |title, hidden| {
        Some(LocationsHeader {
            title,
            name: "имя".into(),
            hidden,
        })
    };
    match name {
        "проекты" => {
            let recent_item = |name| Item {
                detail: "~/code".into(),
                removable: true,
                ..with_icon(ItemIcon::Folder, text_item(name, None))
            };
            let open_item = text_item("Открыть папку", Some(KeyAction::ProjectOpen));
            let open_item = with_icon(ItemIcon::FolderOpen, open_item);

            MenuRequest {
                two_line_rows: true,
                ..menu_of(
                    window_anchor(60.0, 38.0),
                    vec![recent_item("alpha"), recent_item("beta"), open_item],
                )
            }
        }
        "вкладка" => {
            let items = vec![
                text_item("Закрыть", Some(KeyAction::TabsClose)),
                text_item("Найти в файле", Some(KeyAction::FindInFile)),
                text_item("Без сочетания", None),
            ];

            menu_of(window_anchor(890.0, 490.0), items)
        }
        "кодировки" => {
            let encoding_item = |number| text_item(&format!("Кодировка {number}"), None);
            let mut items: Vec<_> = (0..40).map(encoding_item).collect();
            items[30].icon = Some(ItemIcon::Check);

            menu_of(window_anchor(300.0, 100.0), items)
        }
        "исправления" => {
            let fix_item = |text| with_icon(ItemIcon::Fix, text_item(text, None));

            menu_of(
                text_anchor(),
                vec![fix_item("Добавить точку с запятой"), fix_item("Убрать")],
            )
        }
        "определения" => MenuRequest {
            locations_header: header(UiText::Definitions, None),
            ..menu_of(text_anchor(), vec![usage_item(1, 0), usage_item(7, 0)])
        },
        "использования" => {
            let items = vec![
                usage_item(1, 1 << 6),
                usage_item(7, 1 << 5),
                usage_item(9, 1 | 1 << 5),
            ];

            MenuRequest {
                locations_header: header(UiText::Usages, Some(1 << 6)),
                ..menu_of(text_anchor(), items)
            }
        }
        _ => panic!("меню `{name}` нет"),
    }
}

/// Ширина, предупреждение и виды кнопок окошка берутся из данных вопроса. Новый вопрос того же
/// компонента заменяет прежний, и ответа на него нет.
#[test]
fn window_looks_follow_from_the_question() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        for (number, (name, width, button_kinds, warning)) in DIALOG_LOOKS.iter().enumerate() {
            let question = window(name, &h.path(""));
            h.exec.send(ObserverProbeMsg::AskPopup(Box::new(
                PopupRequest::Question(question),
            )));
            let dialog = h.see::<Dialog>(&AreaId::Modal).expect("окошко");
            let shown_kinds: Vec<ButtonKind> =
                dialog.buttons.iter().map(|(_, kind)| *kind).collect();
            assert_eq!(
                (dialog.width, &shown_kinds[..]),
                (*width, *button_kinds),
                "{name}"
            );
            assert_eq!((dialog.close, dialog.warning), (true, *warning), "{name}");
            let answer_count = h.see::<ObserverLog>(&()).map_or(0, |log| log.chosen.len());
            assert_eq!(answer_count, 0, "{name}: {number}");
        }
    });
}
