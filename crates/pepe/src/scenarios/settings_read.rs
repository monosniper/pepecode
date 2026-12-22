//! Настройки с диска и их вид: подписи сочетаний после своих клавиш в файле, повтор того же
//! текста, вкладка "Клавиши" и окошко записи сочетания; память ответов поиска по проекту.

use std::{fs, path::PathBuf};

use pepe_ui::{
    draw::{
        DEFAULT_STYLE, Icon,
        parts::{KeySpot, SettingsPart, SettingsSpot},
    },
    keys::{Context, Group, KeyAction},
    text::{Phrase, UiText, t},
};

use super::{
    appearance::{self, Mark, Piece},
    harness::{Harness, in_both_orders, window},
};
use crate::{
    disk::msg::DiskMsg,
    exec::{
        ComponentId,
        input::{Button, HitSpot},
        view::{AreaId, AreaKey, Point, PointerTarget},
        work::CacheableAnswer,
    },
    popup::view::OpenMenu,
    search::view::TYPING_DELAY,
    settings_screen::view::SCREEN,
    system::ProjectMatches,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
};

/// Вкладка файла настроек, пустого: перемены файла на диске применяются через неё.
fn settings_tab(h: &mut Harness) {
    let file = h.settings_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "").unwrap();
    let how = OpenParams {
        show: true,
        ..OpenParams::default()
    };
    h.exec.send(TextsMsg::Open {
        path: file,
        at: None,
        how,
    });
    h.settle();
}

/// Файл настроек сценария сменился на диске на `text`; его вкладка перечитана.
fn on_disk(h: &mut Harness, text: &str) {
    let file = h.settings_file();
    fs::write(&file, text).unwrap();
    h.exec.send(DiskMsg::Recheck(file));
    h.work();
}

/// Файл настроек с текстом `text` применён; его вкладка закрыта.
fn applied(h: &mut Harness, text: &str) {
    settings_tab(h);
    on_disk(h, text);
    let file = h.settings_file();
    h.exec.send(TextsMsg::Close { paths: vec![file] });
    h.settle();
}

/// Подпись сочетания действия `act` в опубликованном виде.
fn label(h: &Harness, act: KeyAction) -> String {
    h.exec.views().style().keys.get(act).to_owned()
}

/// Подпись действия `act` при настройках по умолчанию.
fn usual(act: KeyAction) -> String {
    let settings = pepe_lib::config::settings::Settings::default();

    settings.keymap.labels().get(act).to_owned()
}

/// Надписи всего кадра.
fn texts(h: &Harness) -> Vec<String> {
    let frame = appearance::frame(h);

    frame
        .iter()
        .filter_map(Piece::text)
        .map(Into::into)
        .collect()
}

/// Применённые клавиши из файла сразу меняют нарисованные подписи сочетаний; `none` убирает
/// подпись: в пустом редакторе - у поиска файла, на стартовом экране - у открытия проекта.
#[test]
fn applied_keys_relabel_the_interface() {
    let keys = "key.find.file = Ctrl+P\nkey.project.open = none\n";
    in_both_orders(&[("a.txt", "x\n")], |h| {
        assert_eq!(label(h, KeyAction::FindFile), "Ctrl+Shift+N");
        assert!(texts(h).contains(&"Ctrl+Shift+N".into()), "{:?}", texts(h));
        applied(h, keys);
        assert_eq!(label(h, KeyAction::FindFile), "Ctrl+P");
        assert_eq!(label(h, KeyAction::ProjectOpen), "");
        let drawn = texts(h);
        assert!(drawn.contains(&"Ctrl+P".into()), "{drawn:?}");
        assert!(!drawn.contains(&"Ctrl+Shift+N".into()), "{drawn:?}");
    });
    let open = usual(KeyAction::ProjectOpen);
    assert!(!open.is_empty());
    for reversed in [false, true] {
        let dir = Harness::folder(&[]);
        let mut h = Harness::with_root(dir, PathBuf::new(), window(1400.0, 800.0), reversed);
        h.begin();
        let welcome = crate::session::view::WELCOME;
        let words = |h: &Harness| -> Vec<String> {
            let drawn = appearance::drawn(h, &welcome);
            drawn
                .iter()
                .filter_map(Piece::text)
                .map(Into::into)
                .collect()
        };
        assert!(words(&h).contains(&open), "{:?}", words(&h));
        applied(&mut h, keys);
        assert_eq!(label(&h, KeyAction::ProjectOpen), "");
        assert!(!words(&h).contains(&open), "{:?}", words(&h));
        h.check();
    }
}

/// Неразобранное в файле - в строке статуса; тот же текст файла второй раз не применяется и
/// ничего не говорит, другой текст - снова. Тот же текст приходит перечитанной вкладкой после
/// записи значения: записанное уже применено ответом записи.
#[test]
fn same_settings_text_is_applied_once() {
    let text = "theme = нет-такой\n";
    in_both_orders(&[], |h| {
        settings_tab(h);
        on_disk(h, text);
        let told = h.notice().map(|(text, _)| text.to_owned());
        assert!(told.is_some(), "о неизвестной теме");
        h.key("Down");
        assert_eq!(h.notice(), None, "сообщение снято");
        let file = h.settings_file();
        let revision = |h: &Harness| h.see::<Text>(&file).unwrap().revision();
        let before = revision(h);
        h.key("Ctrl+0");
        // Ответ записи применён, вкладка ещё не перечитана.
        for _ in 0..100 {
            if h.notice().map(|(text, _)| text.to_owned()) == told {
                break;
            }
            let done = h.run_works();
            h.finish(done);
            while h.exec.receive_background() {}
        }
        let now = h.notice().map(|(text, _)| text.to_owned());
        assert_eq!(now, told, "ответ записи применён");
        assert_eq!(revision(h), before, "вкладка ещё прежняя");
        h.key("Down");
        assert_eq!(h.notice(), None, "сообщение снято");
        h.settle();
        assert_ne!(revision(h), before, "вкладка перечитана");
        assert!(h.text_of_settings().contains("code_size"));
        assert_eq!(h.notice(), None, "тот же текст");
        on_disk(h, &format!("{text}wrap = on\n"));
        assert!(h.notice().is_some(), "другой текст");
    });
}

impl Harness {
    fn text_of_settings(&self) -> String {
        self.see::<Text>(&self.settings_file())
            .unwrap()
            .snapshot
            .text()
    }
}

fn menu_area() -> AreaKey {
    AreaKey::new(ComponentId::Popup, AreaId::Menu)
}

/// Строки меню текста подписаны сочетаниями из файла настроек, а не умолчаниями.
#[test]
fn rows_of_the_text_menu_take_keys_from_the_settings_file() {
    in_both_orders(&[("a.txt", "one two\n")], |h| {
        applied(h, "key.edit.copy = Ctrl+Alt+K\n");
        h.open("a.txt", false);
        h.key("Ctrl+A");
        let at = h.at(&h.text_area("a.txt"), 0, 1);
        h.click_at(at, Button::Right);
        let copy = pepe_lib::popup::menu_label(KeyAction::EditCopy, false).0;
        let menu = h.see::<OpenMenu>(&()).expect("меню");
        let item = menu.items.iter().find(|item| item.text == copy);
        assert_eq!(
            item.map(|it| it.key),
            Some(Some(KeyAction::EditCopy)),
            "{:?}",
            menu.items
        );
        let drawn = appearance::drawn(h, &menu_area());
        let find = |text: &str| drawn.iter().find(|it| it.text() == Some(text)).cloned();
        let row = find(copy).expect("строка копии");
        let key = find("Ctrl+Alt+K").expect("клавиша из раскладки");
        assert!(
            (key.top - row.top).abs() < row.height && key.left > row.right(),
            "{key:?} {row:?}"
        );
        assert!(find(&usual(KeyAction::EditCopy)).is_none(), "умолчания нет");
        let blame = pepe_lib::popup::menu_label(KeyAction::GitBlame, false).0;
        assert_eq!(
            find(blame).map(|it| it.color),
            Some(DEFAULT_STYLE.theme.text)
        );
    });
}

/// Что под точкой `at` экрана настроек.
fn under(h: &mut Harness, at: Point) -> Option<SettingsSpot> {
    h.exec.move_pointer(at);
    let over = h
        .see::<PointerTarget>(&())
        .and_then(|hovered| hovered.hovered.clone());

    match over {
        Some((_, HitSpot::Settings(spot))) => Some(spot),
        _ => None,
    }
}

fn middle(piece: &Piece) -> Point {
    Point {
        x: piece.left + piece.width / 2.0,
        y: piece.top + piece.height / 2.0,
    }
}

fn keys_spot(spot: KeySpot) -> SettingsSpot {
    SettingsSpot::Spot(SettingsPart::Keys(spot))
}

/// Надпись `text` экрана настроек.
fn on_screen(h: &Harness, text: &str) -> Option<Piece> {
    let drawn = appearance::drawn(h, &SCREEN);

    drawn.into_iter().find(|it| it.text() == Some(text))
}

/// Поле поиска вкладки "Клавиши" - пустое, затем набрано `text`.
fn search(h: &mut Harness, text: &str) {
    h.key("Ctrl+A");
    h.key("Backspace");
    h.type_in(text);
    h.work();
}

/// Вкладка "Клавиши" со своими сочетаниями в файле: имя группы, число изменённых и "Сбросить
/// все"; имя изменённого действия - цветом акцента, прочих - цветом текста; плашка своего
/// сочетания в строке действия, прежнего умолчания нет; умолчание, отданное другому действию, -
/// приглушённая плашка со значком предупреждения; поиск без совпадений - надпись пустого списка.
#[test]
fn keys_tab_shows_groups_changed_names_and_taken_chips() {
    in_both_orders(&[], |h| {
        h.resize(1400.0, 900.0);
        applied(h, "key.find.file = Ctrl+P\nkey.code.signature = Ctrl+B\n");
        h.key("Ctrl+Comma");
        h.key("Tab");
        h.work();
        assert!(on_screen(h, Group::General.name()).is_some());
        assert!(on_screen(h, &Phrase::ChangedActs(2).to_string()).is_some());
        assert!(on_screen(h, t(UiText::ResetAll)).is_some());
        let theme = &DEFAULT_STYLE.theme;
        let find = on_screen(h, KeyAction::FindFile.name()).expect("строка поиска файла");
        assert_eq!(find.color, theme.accent, "изменённое");
        let save = on_screen(h, KeyAction::FileSave.name()).expect("строка записи");
        assert_eq!(save.color, theme.text);
        assert!(
            on_screen(h, "Ctrl+Shift+N").is_none(),
            "прежнего умолчания нет"
        );
        let chip = on_screen(h, "Ctrl+P").expect("плашка");
        assert!(
            (chip.top - find.top).abs() < find.height,
            "в строке действия"
        );
        assert!(
            matches!(under(h, middle(&chip)), Some(spot) if matches!(spot, SettingsSpot::Spot(SettingsPart::Keys(KeySpot::Chip(_, 0))))),
            "{:?}",
            under(h, middle(&chip))
        );
        search(h, KeyAction::CodeDefinition.name());
        let taken = on_screen(h, "Ctrl+B").expect("плашка умолчания");
        assert_eq!(taken.color, theme.dim, "приглушена");
        let drawn = appearance::drawn(h, &SCREEN);
        let beside = |it: &&Piece| {
            let gap = (it.left - taken.right()).max(taken.left - it.right());
            let y = taken.top + taken.height / 2.0;

            gap < 40.0 && it.top <= y && y <= it.bottom()
        };
        let warning = (drawn.iter())
            .filter(|it| it.mark == Mark::Icon(Icon::Warning))
            .find(beside);
        assert!(warning.is_some(), "знак предупреждения у плашки");
        search(h, "zzzz");
        assert!(on_screen(h, t(UiText::NothingFound)).is_some());
    });
}

/// Окошко записи для занятого сочетания: обе кнопки на местах, отмена левее, в ней клавиша
/// отмены; итог "работает здесь" перенесён по словам; плашка-кандидат приглушена; окошко -
/// под плашкой. Неопознанная клавиша - итог цветом ошибки.
#[test]
fn record_surface_shows_the_candidate_the_verdict_and_both_buttons() {
    in_both_orders(&[], |h| {
        h.resize(1400.0, 900.0);
        h.key("Ctrl+Comma");
        h.key("Tab");
        search(h, KeyAction::EditDuplicate.name());
        let usual = usual(KeyAction::EditDuplicate);
        let chip = on_screen(h, &usual).expect("плашка строки");
        let spot = under(h, middle(&chip));
        assert!(
            matches!(
                spot,
                Some(SettingsSpot::Spot(SettingsPart::Keys(KeySpot::Chip(_, 0))))
            ),
            "{spot:?}"
        );
        h.click_at(middle(&chip), Button::Left);
        h.settle();
        h.key("Ctrl+W");
        h.work();
        let theme = &DEFAULT_STYLE.theme;
        let candidate = on_screen(h, "Ctrl+W").expect("плашка записи");
        assert_eq!(candidate.color, theme.dim);
        let why = Phrase::WorksHere {
            context: &Context::Editor.name(),
            act: &KeyAction::TabsClose.name(),
        }
        .to_string();
        let drawn = appearance::drawn(h, &SCREEN);
        let texts: Vec<&str> = drawn.iter().filter_map(Piece::text).collect();
        let start = (texts.iter())
            .rposition(|text| !text.is_empty() && why.starts_with(text))
            .unwrap_or_else(|| panic!("первая строка итога: {why} {texts:?}"));
        let mut joined = String::new();
        for text in &texts[start..] {
            if joined.len() >= why.len() {
                break;
            }
            joined.push_str(text);
        }
        assert_eq!(joined, why, "{texts:?}");
        assert_ne!(texts[start], why, "итог перенесён");
        let assign = on_screen(h, t(UiText::Assign)).expect("основная кнопка");
        let cancel = on_screen(h, t(UiText::Cancel)).expect("кнопка отмены");
        let esc = on_screen(h, &label(h, KeyAction::CommonCancel)).expect("клавиша отмены");
        assert!(cancel.right() <= assign.left, "отмена левее");
        assert!(assign.top > chip.bottom(), "поверхность под плашкой");
        assert_eq!(under(h, middle(&assign)), Some(keys_spot(KeySpot::Confirm)));
        assert_eq!(under(h, middle(&cancel)), Some(keys_spot(KeySpot::Cancel)));
        assert_eq!(under(h, middle(&esc)), Some(keys_spot(KeySpot::Cancel)));
        h.exec.key(&pepe_lib::keymap::key_press::press::unknown());
        h.work();
        let unknown = on_screen(h, t(UiText::UnknownKey)).map(|it| it.color);
        assert_eq!(unknown, Some(theme.error), "неопознанная клавиша");
        assert!(
            on_screen(h, t(UiText::Assign)).is_some(),
            "запись продолжается"
        );
    });
}

/// Найденное по проекту помнится для ограниченного числа искомых: лишнее вытесняет то, что
/// дольше всех не искали.
#[test]
fn answers_over_the_limit_push_out_the_longest_unused() {
    const LIMIT: usize = ProjectMatches::CACHE_LIMIT;
    let names: Vec<String> = (0..=LIMIT).map(|at| format!("f{at}.txt")).collect();
    let texts: Vec<String> = (0..=LIMIT)
        .map(|at| format!("q{at}z\n").repeat(at + 1))
        .collect();
    let mut files: Vec<(&str, &str)> = names
        .iter()
        .map(String::as_str)
        .zip(texts.iter().map(String::as_str))
        .collect();
    files.push(("shown.rs", "x\n"));
    in_both_orders(&files, |h| {
        h.open("shown.rs", false);
        let count = |h: &Harness| h.prompt().and_then(|it| it.rows).map(|it| it.count);
        // Искомое набрано, пауза прошла, найденного свежим поиском ещё нет.
        let typed = |h: &mut Harness, at: usize| {
            h.key("Ctrl+A");
            h.type_in(&format!("q{at}z"));
            h.advance_and_wake(TYPING_DELAY);
            count(h)
        };
        let mut found = Vec::new();
        for at in 0..LIMIT {
            h.grep(&format!("q{at}z"));
            h.work();
            found.push(count(h).expect("найдено"));
        }
        assert!(found.windows(2).all(|it| it[0] != it[1]), "{found:?}");
        assert_eq!(typed(h, 0), Some(found[0]), "помнится");
        h.work();
        h.grep(&format!("q{LIMIT}z"));
        h.work();
        assert_ne!(typed(h, 1), Some(found[1]), "вытеснено");
        h.work();
        assert_eq!(count(h), Some(found[1]), "найдено заново");
        assert_eq!(typed(h, 0), Some(found[0]), "недавнее помнится");
        h.work();
    });
}
