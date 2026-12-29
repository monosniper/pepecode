//! Окошки с вопросами и меню, данные для которых взяты из записей `окошки` и `меню-с-данными`.
//! Здесь сверяется вид окошек, а кадры - при воспроизведении записей.

use std::{path::Path, sync::Arc};

use pepe_core::FileEncoding;
use pepe_lib::platform::requirements::{Installable, MissingRequirement, Purpose};
use pepe_ui::{
    draw::parts::{
        ButtonKind,
        ButtonKind::{Danger, Primary, Secondary},
    },
    keys::KeyAction,
    text::UiText,
};

use super::{
    harness::in_both_orders,
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    disk,
    exec::view::{AreaId, Point},
    file_ops,
    popup::{
        msg::{
            Anchor, CodeSnippet, Item, ItemIcon, LocationsHeader, MenuRequest, PopupQuestion,
            PopupRequest,
        },
        view::Dialog,
    },
    requirements, session, settings_screen, unsaved_changes,
};

/// Имя окошка, его ширина, виды кнопок и есть ли предупреждение.
const DIALOG_LOOKS: &[(&str, f32, &[ButtonKind], bool)] = &[
    ("закрыть-файлы", 560.0, &[Danger, Secondary, Primary], false),
    ("закрыть-окно", 560.0, &[Danger, Secondary, Primary], false),
    ("файл-в-корзину", 480.0, &[Secondary, Primary], false),
    ("директорию-в-корзину", 480.0, &[Secondary, Primary], false),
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
    let encoding = FileEncoding::named("windows-1251").expect("кодировка");
    let paths = |names: &[&str]| names.iter().map(|name| root.join(name)).collect::<Vec<_>>();
    let text_path = root.join("a.txt");
    let dialog = |request| match request {
        PopupRequest::Question(question) => question,
        request => panic!("не окошко: {request:?}"),
    };
    let archive_program = || MissingRequirement {
        installable: Installable::Package {
            program: "7z",
            package: "p7zip-full",
        },
        purpose: Purpose::Archive("7z"),
    };
    match name {
        "закрыть-файлы" => {
            let paths = paths(&["a.txt", "директория/b.php"]);
            let asides = ["1 правка", "3 правки"].map(str::to_owned);

            unsaved_changes::question_about(false, paths.into_iter().zip(asides).collect())
        }
        "закрыть-окно" => {
            let rows = vec![(text_path, "5 правок".into())];

            unsaved_changes::question_about(true, rows)
        }
        "файл-в-корзину" => file_ops::questions::trash(&text_path, false),
        "директорию-в-корзину" => {
            file_ops::questions::trash(&root.join("директория"), true)
        }
        "место-занято" => {
            file_ops::questions::collision(&paths(&["a.txt", "b.txt"]), true)
        }
        "одно-место-занято" => {
            file_ops::questions::collision(&paths(&["a.txt"]), false)
        }
        "перечитать" => dialog(disk::questions::reread(&text_path, encoding)),
        "знака-нет" => dialog(disk::questions::unencodable(&text_path, 'й', encoding)),
        "после-сбоя" => session::rescue_question(&["a.txt", "b.php"].map(str::to_owned)),
        "сброс-сочетаний" => settings_screen::reset_question(3),
        "пакет" => requirements::question_about(archive_program(), None),
        "ссылка" => {
            let cargo = MissingRequirement {
                installable: Installable::Rust("cargo"),
                purpose: Purpose::Server("Rust"),
            };

            requirements::question_about(cargo, None)
        }
        "терминал" => {
            let command = "sudo apt install p7zip-full";

            requirements::question_about(archive_program(), Some(command))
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
            match_range: (8, 11),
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
    let header = |title, hidden_kinds| {
        Some(LocationsHeader {
            title,
            name: "имя".into(),
            hidden_kinds,
        })
    };
    match name {
        "проекты" => {
            let recent_item = |name| Item {
                detail: "~/code".into(),
                removable: true,
                ..with_icon(ItemIcon::Folder, text_item(name, None))
            };
            let open_item = text_item("Открыть директорию", Some(KeyAction::ProjectOpen));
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
            let answer_count = h
                .see::<ObserverLog>(&())
                .map_or(0, |log| log.popup_answers.len());
            assert_eq!(answer_count, 0, "{name}: {number}");
        }
    });
}
