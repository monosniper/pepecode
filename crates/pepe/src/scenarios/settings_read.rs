//! Сценарии того, как настройки читаются с диска и показаны: подписи сочетаний, повтор того же
//! текста файла, вкладка "Клавиши" и окошко записи сочетания, а также сохранённые ответы поиска по
//! проекту.

use std::{fs, path::PathBuf};

use pepe_ui::{
    draw::{
        DEFAULT_STYLE, Icon,
        parts::{ChipState, KeySpot, SettingsPart, SettingsSpot},
    },
    keys::{Context, Group, KeyAction},
    text::{Phrase, UiText, t},
};

use super::{
    appearance::{self, Mark, Piece},
    harness::{Harness, in_both_orders, window},
};
use crate::{
    config::view::{CurrentSettings, Language},
    disk::msg::DiskMsg,
    exec::{
        ComponentId,
        input::{Button, HitSpot},
        view::{AreaId, AreaKey, Point, PointerTarget, WindowView},
        work::CacheableAnswer,
    },
    popup::view::OpenMenu,
    search::view::TYPING_DELAY,
    settings_screen::view::{SCREEN, SettingsKeys},
    status::view::NOTICE_LIFETIME,
    system::ProjectMatches,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
};

/// Создаёт пустой файл настроек и открывает его вкладкой: через неё применяются изменения файла на
/// диске.
fn open_settings_tab(h: &mut Harness) {
    let settings_file = h.settings_file();
    fs::create_dir_all(settings_file.parent().unwrap()).unwrap();
    fs::write(&settings_file, "").unwrap();
    let params = OpenParams {
        show: true,
        ..OpenParams::default()
    };
    h.exec.send(TextsMsg::Open {
        path: settings_file,
        at: None,
        params,
    });
    h.settle();
}

/// Меняет файл настроек на диске и ждёт, пока его вкладка перечитана.
fn change_settings_file(h: &mut Harness, text: &str) {
    let settings_file = h.settings_file();
    fs::write(&settings_file, text).unwrap();
    h.exec.send(DiskMsg::Recheck(settings_file));
    h.work();
}

/// Применяет файл настроек с текстом `text`, а его вкладку закрывает.
fn apply_settings(h: &mut Harness, text: &str) {
    open_settings_tab(h);
    change_settings_file(h, text);
    let settings_file = h.settings_file();
    h.exec.send(TextsMsg::Close {
        paths: vec![settings_file],
    });
    h.settle();
}

/// Подпись сочетания действия, опубликованная сейчас.
fn shortcut_label(h: &Harness, action: KeyAction) -> String {
    h.exec.views().style().keys.get(action).to_owned()
}

/// Подпись сочетания действия при настройках по умолчанию.
fn default_shortcut_label(action: KeyAction) -> String {
    let settings = pepe_lib::config::settings::Settings::default();

    settings.keymap.labels().get(action).to_owned()
}

/// Все тексты кадра.
fn frame_texts(h: &Harness) -> Vec<String> {
    let frame = appearance::frame(h);

    frame
        .iter()
        .filter_map(Piece::text)
        .map(Into::into)
        .collect()
}

/// Клавиши из файла настроек сразу меняют нарисованные подписи сочетаний, а `none` убирает подпись.
/// В пустом редакторе видно сочетание поиска файла, на стартовом экране - открытия проекта.
#[test]
fn applied_keys_relabel_the_interface() {
    let settings_text = "key.find.file = Ctrl+P\nkey.project.open = none\n";
    in_both_orders(&[("a.txt", "x\n")], |h| {
        assert_eq!(shortcut_label(h, KeyAction::FindFile), "Ctrl+Shift+N");
        assert!(
            frame_texts(h).contains(&"Ctrl+Shift+N".into()),
            "{:?}",
            frame_texts(h)
        );
        apply_settings(h, settings_text);
        assert_eq!(shortcut_label(h, KeyAction::FindFile), "Ctrl+P");
        assert_eq!(shortcut_label(h, KeyAction::ProjectOpen), "");
        let texts = frame_texts(h);
        assert!(texts.contains(&"Ctrl+P".into()), "{texts:?}");
        assert!(!texts.contains(&"Ctrl+Shift+N".into()), "{texts:?}");
    });
    let default_label = default_shortcut_label(KeyAction::ProjectOpen);
    assert!(!default_label.is_empty());
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(&[]);
        let mut h = Harness::with_root(
            dir,
            PathBuf::new(),
            window(1400.0, 800.0),
            is_order_reversed,
        );
        h.begin();
        let welcome_area = crate::session::view::WELCOME;
        let welcome_texts = |h: &Harness| -> Vec<String> {
            let pieces = appearance::drawn_pieces(h, &welcome_area);
            pieces
                .iter()
                .filter_map(Piece::text)
                .map(Into::into)
                .collect()
        };
        assert!(
            welcome_texts(&h).contains(&default_label),
            "{:?}",
            welcome_texts(&h)
        );
        apply_settings(&mut h, settings_text);
        assert_eq!(shortcut_label(&h, KeyAction::ProjectOpen), "");
        assert!(
            !welcome_texts(&h).contains(&default_label),
            "{:?}",
            welcome_texts(&h)
        );
        h.check();
    }
}

/// О неразобранном в файле настроек сказано в строке статуса. Тот же текст второй раз не
/// применяется, и сообщения нет, а изменённый применяется снова. Здесь тот же текст приходит со
/// вкладкой, перечитанной после записи значения: он уже применён, когда пришёл ответ записи.
#[test]
fn same_settings_text_is_applied_once() {
    let settings_text = "theme = нет-такой\n";
    in_both_orders(&[], |h| {
        open_settings_tab(h);
        change_settings_file(h, settings_text);
        let message = h
            .notice()
            .map(|(settings_text, _)| settings_text.to_owned());
        assert!(message.is_some(), "о неизвестной теме");
        h.advance_and_wake(NOTICE_LIFETIME);
        assert_eq!(h.notice(), None, "сообщение погасло");
        let settings_file = h.settings_file();
        let revision = |h: &Harness| h.see::<Text>(&settings_file).unwrap().revision();
        let initial_revision = revision(h);
        h.key("Ctrl+0");
        // Ждёт, пока ответ записи применён, а вкладка ещё не перечитана.
        for _ in 0..100 {
            if h.notice()
                .map(|(settings_text, _)| settings_text.to_owned())
                == message
            {
                break;
            }
            let finished_works = h.run_works();
            h.finish(finished_works);
            h.receive_all();
        }
        let new_message = h
            .notice()
            .map(|(settings_text, _)| settings_text.to_owned());
        assert_eq!(new_message, message, "ответ записи применён");
        assert_eq!(revision(h), initial_revision, "вкладка ещё прежняя");
        h.advance_and_wake(NOTICE_LIFETIME);
        assert_eq!(h.notice(), None, "сообщение погасло");
        h.settle();
        assert_ne!(revision(h), initial_revision, "вкладка перечитана");
        assert!(h.text_of_settings().contains("code_size"));
        assert_eq!(h.notice(), None, "тот же текст");
        change_settings_file(h, &format!("{settings_text}wrap = on\n"));
        assert!(h.notice().is_some(), "другой текст");
    });
}

/// Ключ, которого эта версия не знает, пишет другая: он не мешает остальным, остаётся в файле, и
/// сообщения о нём нет.
#[test]
fn unknown_settings_key_is_not_reported() {
    in_both_orders(&[], |h| {
        open_settings_tab(h);
        change_settings_file(h, "speed.of.light = 1\ntheme = forest\n");
        assert_eq!(h.notice(), None);
        h.key("Ctrl+0");
        h.settle();
        assert_eq!(
            h.see::<CurrentSettings>(&()).unwrap().settings.theme_name,
            "forest"
        );
        let text = h.text_of_settings();
        assert!(
            text.contains("speed.of.light = 1") && text.contains("code_size"),
            "{text}"
        );
        change_settings_file(h, "speed.of.light = 1\ntheme = neon\n");
        let (notice, _) = h.notice().expect("о неизвестной теме");
        assert!(notice.contains("neon"), "{notice}");
    });
}

/// Файл настроек, где выключен язык без сервера, читается без сообщения, а язык остаётся
/// включённым; язык с сервером выключается.
#[test]
fn switching_off_a_language_without_a_server_is_ignored() {
    in_both_orders(&[("a.go", "package a\n"), ("b.rs", "b\n")], |h| {
        open_settings_tab(h);
        change_settings_file(h, "language.go = off\nlanguage.rust = off\n");
        assert_eq!(h.notice(), None);
        h.open("a.go", false);
        h.open("b.rs", false);
        let language = |h: &Harness, name| h.see::<Text>(&h.path(name)).unwrap().language();
        assert_eq!(language(h, "a.go"), Some(Language::Go));
        assert_eq!(language(h, "b.rs"), None);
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

/// В меню текста показаны сочетания из файла настроек, а не умолчания.
#[test]
fn rows_of_the_text_menu_take_keys_from_the_settings_file() {
    in_both_orders(&[("a.txt", "one two\n")], |h| {
        apply_settings(h, "key.edit.copy = Ctrl+Alt+K\n");
        h.open("a.txt", false);
        h.key("Ctrl+A");
        let text_point = h.at(&h.text_area("a.txt"), 0, 1);
        h.click_at(text_point, Button::Right);
        let copy_label = pepe_lib::popup::menu_label(KeyAction::EditCopy, false).0;
        let menu = h.see::<OpenMenu>(&()).expect("меню");
        let item = menu.items.iter().find(|item| item.text == copy_label);
        assert_eq!(
            item.map(|it| it.key),
            Some(Some(KeyAction::EditCopy)),
            "{:?}",
            menu.items
        );
        let pieces = appearance::drawn_pieces(h, &menu_area());
        let find_piece = |text: &str| pieces.iter().find(|it| it.text() == Some(text)).cloned();
        let label_piece = find_piece(copy_label).expect("строка копии");
        let shortcut_piece = find_piece("Ctrl+Alt+K").expect("клавиша из раскладки");
        assert!(
            (shortcut_piece.top - label_piece.top).abs() < label_piece.height
                && shortcut_piece.left > label_piece.right(),
            "{shortcut_piece:?} {label_piece:?}"
        );
        assert!(
            find_piece(&default_shortcut_label(KeyAction::EditCopy)).is_none(),
            "умолчания нет"
        );
        let blame_label = pepe_lib::popup::menu_label(KeyAction::GitBlame, false).0;
        assert_eq!(
            find_piece(blame_label).map(|it| it.color),
            Some(DEFAULT_STYLE.theme.text)
        );
    });
}

/// Наводит указатель на точку экрана настроек и возвращает то, что под ним.
fn settings_spot_at(h: &mut Harness, point: Point) -> Option<SettingsSpot> {
    h.exec.move_pointer(point);
    let hovered_spot = h
        .see::<PointerTarget>(&())
        .and_then(|target| target.hovered.clone());

    match hovered_spot {
        Some((_, HitSpot::Settings(spot))) => Some(spot),
        _ => None,
    }
}

fn piece_center(piece: &Piece) -> Point {
    Point {
        x: piece.left + piece.width / 2.0,
        y: piece.top + piece.height / 2.0,
    }
}

fn keys_tab_spot(spot: KeySpot) -> SettingsSpot {
    SettingsSpot::Spot(SettingsPart::Keys(spot))
}

/// Первая надпись `text` на экране настроек.
fn screen_piece(h: &Harness, text: &str) -> Option<Piece> {
    let pieces = appearance::drawn_pieces(h, &SCREEN);

    pieces.into_iter().find(|it| it.text() == Some(text))
}

/// Ищет `text` во вкладке "Клавиши" вместо прежнего.
fn search_keys(h: &mut Harness, text: &str) {
    h.key("Ctrl+A");
    h.key("Backspace");
    h.type_in(text);
    h.work();
}

/// Во вкладке "Клавиши" показаны имена групп, число изменённых сочетаний и кнопка "Сбросить все".
/// Имя изменённого действия нарисовано цветом акцента, а в его строке стоит только новое сочетание.
/// Умолчание, которое теперь занято другим действием, приглушено, и рядом с ним знак
/// предупреждения. Когда ничего не найдено, об этом сказано.
#[test]
fn keys_tab_shows_groups_changed_names_and_taken_chips() {
    in_both_orders(&[], |h| {
        h.resize(1400.0, 900.0);
        apply_settings(h, "key.find.file = Ctrl+P\nkey.code.signature = Ctrl+B\n");
        h.key("Ctrl+Comma");
        h.key("Tab");
        h.work();
        assert!(screen_piece(h, Group::General.name()).is_some());
        assert!(screen_piece(h, &Phrase::ChangedActs(2).to_string()).is_some());
        assert!(screen_piece(h, t(UiText::ResetAll)).is_some());
        let theme = &DEFAULT_STYLE.theme;
        let find_name = screen_piece(h, KeyAction::FindFile.name()).expect("строка поиска файла");
        assert_eq!(find_name.color, theme.accent, "изменённое");
        let save_name = screen_piece(h, KeyAction::FileSave.name()).expect("строка записи");
        assert_eq!(save_name.color, theme.text);
        assert!(
            screen_piece(h, "Ctrl+Shift+N").is_none(),
            "прежнего умолчания нет"
        );
        let chip = screen_piece(h, "Ctrl+P").expect("плашка");
        assert!(
            (chip.top - find_name.top).abs() < find_name.height,
            "в строке действия"
        );
        assert!(
            matches!(settings_spot_at(h, piece_center(&chip)), Some(spot) if matches!(spot, SettingsSpot::Spot(SettingsPart::Keys(KeySpot::Chip(_, 0))))),
            "{:?}",
            settings_spot_at(h, piece_center(&chip))
        );
        search_keys(h, KeyAction::CodeDefinition.name());
        let taken_chip = screen_piece(h, "Ctrl+B").expect("плашка умолчания");
        assert_eq!(taken_chip.color, theme.dim, "приглушена");
        let pieces = appearance::drawn_pieces(h, &SCREEN);
        let is_near_chip = |piece: &&Piece| {
            let gap = (piece.left - taken_chip.right()).max(taken_chip.left - piece.right());
            let y = taken_chip.top + taken_chip.height / 2.0;

            gap < 40.0 && piece.top <= y && y <= piece.bottom()
        };
        let warning = (pieces.iter())
            .filter(|it| it.mark == Mark::Icon(Icon::Warning))
            .find(is_near_chip);
        assert!(warning.is_some(), "знак предупреждения у плашки");
        search_keys(h, "zzzz");
        assert!(screen_piece(h, t(UiText::NothingFound)).is_some());
    });
}

/// Окошко записи занятого сочетания стоит под плашкой. В нём видны обе кнопки, причём отмена левее
/// и с клавишей, приглушённое новое сочетание и перенесённый по словам итог о том, где оно
/// работает. О неопознанной клавише сказано цветом ошибки.
#[test]
fn record_surface_shows_the_candidate_the_verdict_and_both_buttons() {
    in_both_orders(&[], |h| {
        h.resize(1400.0, 900.0);
        h.key("Ctrl+Comma");
        h.key("Tab");
        search_keys(h, KeyAction::EditDuplicate.name());
        let default_label = default_shortcut_label(KeyAction::EditDuplicate);
        let chip = screen_piece(h, &default_label).expect("плашка строки");
        let hovered_spot = settings_spot_at(h, piece_center(&chip));
        assert!(
            matches!(
                hovered_spot,
                Some(SettingsSpot::Spot(SettingsPart::Keys(KeySpot::Chip(_, 0))))
            ),
            "{hovered_spot:?}"
        );
        h.click_at(piece_center(&chip), Button::Left);
        h.settle();
        h.key("Ctrl+W");
        h.work();
        let theme = &DEFAULT_STYLE.theme;
        let new_chip = screen_piece(h, "Ctrl+W").expect("плашка записи");
        assert_eq!(new_chip.color, theme.dim);
        let verdict = Phrase::WorksHere {
            context: Context::Editor,
            act: KeyAction::TabsClose,
        }
        .to_string();
        let pieces = appearance::drawn_pieces(h, &SCREEN);
        let texts: Vec<&str> = pieces.iter().filter_map(Piece::text).collect();
        let first_line = (texts.iter())
            .rposition(|text| !text.is_empty() && verdict.starts_with(text))
            .unwrap_or_else(|| panic!("первая строка итога: {verdict} {texts:?}"));
        let mut shown_verdict = String::new();
        for text in &texts[first_line..] {
            if shown_verdict.len() >= verdict.len() {
                break;
            }
            // Пробел на стыке строк не рисуется.
            if !shown_verdict.is_empty() {
                shown_verdict.push(' ');
            }
            shown_verdict.push_str(text);
        }
        assert_eq!(shown_verdict, verdict, "{texts:?}");
        assert_ne!(texts[first_line], verdict, "итог перенесён");
        let confirm_piece = screen_piece(h, t(UiText::Assign)).expect("основная кнопка");
        let cancel_piece = screen_piece(h, t(UiText::Cancel)).expect("кнопка отмены");
        let cancel_key =
            screen_piece(h, &shortcut_label(h, KeyAction::CommonCancel)).expect("клавиша отмены");
        assert!(cancel_piece.right() <= confirm_piece.left, "отмена левее");
        assert!(confirm_piece.top > chip.bottom(), "поверхность под плашкой");
        assert_eq!(
            settings_spot_at(h, piece_center(&confirm_piece)),
            Some(keys_tab_spot(KeySpot::Confirm))
        );
        assert_eq!(
            settings_spot_at(h, piece_center(&cancel_piece)),
            Some(keys_tab_spot(KeySpot::Cancel))
        );
        assert_eq!(
            settings_spot_at(h, piece_center(&cancel_key)),
            Some(keys_tab_spot(KeySpot::Cancel))
        );
        h.exec.key(&pepe_lib::keymap::key_press::press::unknown());
        h.work();
        let error_color = screen_piece(h, t(UiText::UnknownKey)).map(|it| it.color);
        assert_eq!(error_color, Some(theme.error), "неопознанная клавиша");
        assert!(
            screen_piece(h, t(UiText::Assign)).is_some(),
            "запись продолжается"
        );
    });
}

/// Найденное по проекту хранится для ограниченного числа запросов. Новый запрос сверх предела
/// вытесняет тот, который дольше всех не искали.
#[test]
fn answers_over_the_limit_push_out_the_longest_unused() {
    const LIMIT: usize = ProjectMatches::CACHE_LIMIT;
    let names: Vec<String> = (0..=LIMIT).map(|number| format!("f{number}.txt")).collect();
    let texts: Vec<String> = (0..=LIMIT)
        .map(|number| format!("q{number}z\n").repeat(number + 1))
        .collect();
    let mut files: Vec<(&str, &str)> = names
        .iter()
        .map(String::as_str)
        .zip(texts.iter().map(String::as_str))
        .collect();
    files.push(("shown.rs", "x\n"));
    in_both_orders(&files, |h| {
        h.open("shown.rs", false);
        let match_count = |h: &Harness| h.prompt().and_then(|it| it.rows).map(|it| it.count);
        // Набирает запрос и ждёт паузы: показано может быть только сохранённое, потому что новый
        // поиск ещё не выполнен.
        let cached_count = |h: &mut Harness, number: usize| {
            h.key("Ctrl+A");
            h.type_in(&format!("q{number}z"));
            h.advance_and_wake(TYPING_DELAY);
            match_count(h)
        };
        let mut match_counts = Vec::new();
        for number in 0..LIMIT {
            h.grep(&format!("q{number}z"));
            h.work();
            match_counts.push(match_count(h).expect("найдено"));
        }
        assert!(
            match_counts.windows(2).all(|it| it[0] != it[1]),
            "{match_counts:?}"
        );
        assert_eq!(cached_count(h, 0), Some(match_counts[0]), "помнится");
        h.work();
        h.grep(&format!("q{LIMIT}z"));
        h.work();
        assert_ne!(cached_count(h, 1), Some(match_counts[1]), "вытеснено");
        h.work();
        assert_eq!(match_count(h), Some(match_counts[1]), "найдено заново");
        assert_eq!(
            cached_count(h, 0),
            Some(match_counts[0]),
            "недавнее помнится"
        );
        h.work();
    });
}

/// Плашка записи есть в окошке, пока сочетание записывают.
fn is_recording(h: &Harness) -> bool {
    let keys = h.see::<SettingsKeys>(&()).cloned().flatten();
    let popup = keys.as_deref().and_then(|keys| keys.popup.as_ref());

    popup.is_some_and(|popup| {
        (popup.chips.iter()).any(|chip| matches!(chip.state, ChipState::Recording))
    })
}

#[test]
fn losing_the_focus_stops_the_recording() {
    in_both_orders(&[], |h| {
        let focus = |h: &mut Harness, focused: bool| {
            h.exec.window(WindowView {
                focused,
                ..window(1400.0, 900.0)
            });
        };
        focus(h, true);
        h.key("Ctrl+Comma");
        h.key("Tab");
        search_keys(h, KeyAction::EditDuplicate.name());
        let default_label = default_shortcut_label(KeyAction::EditDuplicate);
        let chip = screen_piece(h, &default_label).expect("плашка строки");
        h.click_at(piece_center(&chip), Button::Left);
        h.settle();
        assert!(is_recording(h));
        focus(h, false);
        assert!(!is_recording(h));
    });
}
