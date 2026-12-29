//! Настройки: запись в файл и применение записанного, вкладка файла настроек, перечитывание файла
//! после сброса `Config`.

use std::fs;

use pepe_lib::config::settings;
use pepe_ui::{
    draw::{FONT_SIZE, parts::Tone},
    text::{LanguageChoice, UiLanguage, UiText, t, text_in},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    config::{
        msg::ConfigMsg,
        view::{CurrentSettings, WrapSetting},
    },
    exec::{ComponentCall, ComponentId},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
};

/// Записывает текст `text` в файл настроек сценария.
fn write_settings_file(h: &Harness, text: &str) {
    let file = h.settings_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn settings_text(h: &Harness) -> String {
    fs::read_to_string(h.settings_file()).unwrap_or_default()
}

fn theme_name(h: &Harness) -> String {
    h.see::<CurrentSettings>(&())
        .unwrap()
        .settings
        .theme_name
        .clone()
}

/// Открывает вкладку файла настроек.
fn open_settings_tab(h: &mut Harness) {
    let params = OpenParams {
        show: true,
        ..OpenParams::default()
    };
    let path = h.settings_file();
    h.exec.send(TextsMsg::Open {
        path,
        at: None,
        params,
    });
    h.work();
}

/// Ctrl+0 сразу делает размер кода таким же, как у интерфейса, и записывает его в файл.
#[test]
fn code_size_reset_is_stored_in_the_file() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "theme = forest\n");
        h.configure(|settings| settings.code_size = Some(16.0));
        h.key("Ctrl+0");
        h.settle();
        let code_size = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        assert_eq!(code_size, FONT_SIZE);
        h.work();
        let text = settings_text(h);
        assert!(text.contains("theme = forest"), "{text}");
        assert_eq!(settings::parse(&text).0.code_size, Some(FONT_SIZE));
        assert_eq!(h.indicator(), "");
        // После записи применяется весь файл, поэтому тема - из него.
        assert_eq!(theme_name(h), "forest");
    });
}

/// Колесо с Ctrl увеличивает и размер больше 32, до общего предела.
#[test]
fn ctrl_wheel_grows_a_large_code_size() {
    in_both_orders(&[("a.txt", "один\n")], |h| {
        h.open("a.txt", false);
        h.configure(|settings| settings.code_size = Some(36.0));
        let at = h.at(&h.text_area("a.txt"), 0, 0);
        h.hold("Ctrl");
        h.wheel(at, -1.0);
        h.hold("");
        h.work();
        let code_size = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        assert_eq!(code_size, 37.0);
    });
}

/// Ошибку записи показывает строка статуса, а действующие настройки не меняются.
#[test]
fn refused_write_is_reported() {
    in_both_orders(&[], |h| {
        h.configure(|settings| settings.code_size = Some(16.0));
        h.no_writes(true);
        h.key("Ctrl+0");
        h.work();
        let (text, tone) = h.notice().expect("отказ");
        assert_eq!(tone, Tone::Error, "{text}");
        assert!(!h.exec.has_crashed());
    });
}

/// Правка во вкладке файла настроек применяется, когда её записали или когда вкладка перечитала
/// файл с диска, но не раньше.
#[test]
fn settings_tab_is_applied_when_written_and_reread() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "theme = dark\n");
        open_settings_tab(h);
        assert_eq!(h.see::<WrapSetting>(&()), Some(&false));
        h.type_in("wrap = on");
        h.key("Enter");
        h.settle();
        assert_eq!(
            h.see::<WrapSetting>(&()),
            Some(&false),
            "правка не применяется"
        );
        h.key("Ctrl+S");
        h.work();
        assert_eq!(h.see::<WrapSetting>(&()), Some(&true));
        // Файл изменили на диске: вкладка перечитывает его, и настройки применяются.
        write_settings_file(h, "wrap = off\ntheme = forest\n");
        h.exec
            .send(crate::disk::msg::DiskMsg::Recheck(h.settings_file()));
        h.work();
        assert_eq!(theme_name(h), "forest");
        assert_eq!(h.see::<WrapSetting>(&()), Some(&false));
    });
}

/// Первой же правкой файл настроек опустошили: действуют умолчания, а не прочитанное при запуске.
#[test]
fn emptied_settings_file_returns_the_defaults() {
    in_both_orders(&[], |h| {
        h.configure(|settings| settings.wrap = true);
        write_settings_file(h, "wrap = on\n");
        open_settings_tab(h);
        h.key("Ctrl+A");
        h.key("Backspace");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.see::<WrapSetting>(&()), Some(&false));
    });
}

/// Когда в файл записано значение, открытая вкладка его перечитывает и остаётся без правок.
#[test]
fn stored_value_rereads_the_open_tab() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "theme = forest\n");
        open_settings_tab(h);
        h.configure(|settings| settings.code_size = Some(16.0));
        h.key("Ctrl+0");
        h.work();
        let file = h.settings_file();
        let text = h.see::<Text>(&file).unwrap();
        assert!(!text.is_dirty);
        assert!(
            text.snapshot.text().contains("code_size = 13"),
            "{:?}",
            text.snapshot.text()
        );
    });
}

/// Если файла настроек нет, он создаётся по образцу на языке интерфейса и открывается во вкладке.
#[test]
fn missing_settings_file_opens_from_the_template() {
    for language in [UiLanguage::Russian, UiLanguage::English] {
        in_both_orders(&[], |h| {
            h.configure(|settings| settings.ui_language = LanguageChoice::Fixed(language));
            h.exec.send(crate::config::msg::ConfigMsg::OpenFile);
            h.work();
            let file = h.settings_file();
            let template = text_in(language, UiText::SettingsTemplate);
            assert_eq!(settings_text(h), template);
            assert_eq!(h.see::<Text>(&file).unwrap().snapshot.text(), template);
        });
    }
}

/// После сброса `Config` настройки остаются, а файл читается и применяется заново.
#[test]
fn reset_after_panic_config_rereads_the_file() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "theme = forest\n");
        h.configure(|settings| settings.code_size = Some(16.0));
        h.panic_at(ComponentId::Config, ComponentCall::Handle, 0);
        h.key("Ctrl+0");
        h.settle();
        h.assert_panicked();
        h.work();
        assert_eq!(theme_name(h), "forest");
    });
}

/// Открытие вкладки файла настроек само по себе ничего не применяет.
#[test]
fn opened_settings_tab_is_not_applied() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "theme = forest\n");
        open_settings_tab(h);
        assert_eq!(theme_name(h), settings::Settings::default().theme_name);
    });
}

/// Второе Ctrl+= нажато, пока первое ещё пишется: ответ на первое размер не откатывает.
#[test]
fn answer_to_the_first_write_does_not_undo_the_second() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "code_size = 13\n");
        h.configure(|settings| settings.code_size = Some(13.0));
        for _ in 0..2 {
            h.exec.send(ConfigMsg::CodeSize { step: Some(1) });
        }
        let code_size = |h: &Harness| h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        let chosen_size = code_size(h);
        assert_eq!(chosen_size, 15.0);
        for _ in 0..2 {
            let finished_works = h.run_works();
            h.finish(finished_works);
            assert_eq!(code_size(h), chosen_size);
        }
        h.settle();
        assert_eq!(code_size(h), chosen_size);
        let written_size = settings::parse(&settings_text(h)).0.code_size;
        assert_eq!(written_size, Some(chosen_size));
    });
}

/// После сброса файл настроек не прочитался: об этом сказано.
#[test]
fn unreadable_file_after_the_reset_is_told_about() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "theme = forest\n");
        h.no_reads(true);
        h.exec.panic_component(ComponentId::Config);
        h.key("F9");
        h.settle();
        let (notice, tone) = h.notice().expect("отказ чтения");
        assert!(notice.contains("settings.conf"), "{notice}");
        assert_eq!(tone, Tone::Error);
    });
}

/// Без каталога настроек проверку не добавить, и кнопка говорит почему.
#[test]
fn check_without_a_settings_folder_is_refused_with_a_reason() {
    in_both_orders(&[], |h| {
        h.exec.send(ConfigMsg::SettingsPath {
            display_path: String::new(),
            file: None,
            home: None,
        });
        h.exec.send(ConfigMsg::AddCheck);
        h.settle();
        assert_eq!(h.notice(), Some((t(UiText::NoSettingsDir), Tone::Error)));
    });
}

/// После сброса файл настроек читается так же, как при запуске: файл не в UTF-8 - отказ, а не догадка
/// о кодировке.
#[test]
fn file_in_another_encoding_is_refused_after_the_reset() {
    in_both_orders(&[], |h| {
        write_settings_file(h, "theme = forest\n");
        h.exec.panic_component(ComponentId::Config);
        h.settle();
        assert_eq!(theme_name(h), "forest");
        let in_cp1251 = b"theme = night\n# \xcf\xf0\xe8\xe2\xe5\xf2, \xec\xe8\xf0\n";
        fs::write(h.settings_file(), in_cp1251).unwrap();
        h.exec.panic_component(ComponentId::Config);
        h.settle();
        assert_eq!(theme_name(h), "forest");
        let (notice, tone) = h.notice().expect("отказ чтения");
        assert!(notice.contains("settings.conf"), "{notice}");
        assert_eq!(tone, Tone::Error);
    });
}
