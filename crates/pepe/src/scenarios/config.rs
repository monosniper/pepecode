//! Настройки: запись значений в файл, применение ответа, вкладка файла настроек - записанная,
//! перечитанная, с правками, по образцу; сброс `Config` перечитывает файл.

use std::fs;

use pepe_lib::config::settings;
use pepe_ui::draw::{FONT_SIZE, parts::Tone};

use super::harness::{Harness, in_both_orders};
use crate::{
    config::view::{CurrentSettings, WrapSetting},
    exec::{ComponentCall, ComponentId},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
};

/// Файл настроек сценария с текстом `text`.
fn written(h: &Harness, text: &str) {
    let file = h.settings_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn on_file(h: &Harness) -> String {
    fs::read_to_string(h.settings_file()).unwrap_or_default()
}

fn theme(h: &Harness) -> String {
    h.see::<CurrentSettings>(&())
        .unwrap()
        .settings
        .theme_name
        .clone()
}

/// Вкладка файла настроек.
fn open_file(h: &mut Harness) {
    let how = OpenParams {
        show: true,
        ..OpenParams::default()
    };
    let path = h.settings_file();
    h.exec.send(TextsMsg::Open {
        path,
        at: None,
        how,
    });
    h.work();
}

/// Ctrl+0: размер кода как у интерфейса - сразу, затем строкой в файле.
#[test]
fn code_size_reset_is_stored_in_the_file() {
    in_both_orders(&[], |h| {
        written(h, "theme = forest\n");
        h.configure(|settings| settings.code_size = Some(16.0));
        h.key("Ctrl+0");
        h.settle();
        let now = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        assert_eq!(now, FONT_SIZE);
        h.work();
        let text = on_file(h);
        assert!(text.contains("theme = forest"), "{text}");
        assert_eq!(settings::parse(&text).0.code_size, Some(FONT_SIZE));
        assert_eq!(h.indicator(), "");
        // Ответ записи применён: тема из файла.
        assert_eq!(theme(h), "forest");
    });
}

/// Размер больше 32 из настроек колесо с Ctrl увеличивает дальше, до общего предела.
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
        let now = h.see::<CurrentSettings>(&()).unwrap().settings.code_size();
        assert_eq!(now, 37.0);
    });
}

/// Отказ записи - в строке статуса; действующие настройки прежние.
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

/// Вкладка файла настроек: правка не применяется, записанная - применяется; перечитанная с
/// диска - тоже.
#[test]
fn settings_tab_is_applied_when_written_and_reread() {
    in_both_orders(&[], |h| {
        written(h, "theme = dark\n");
        open_file(h);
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
        // Перемена на диске перечитывает вкладку и применяется.
        written(h, "wrap = off\ntheme = forest\n");
        h.exec
            .send(crate::disk::msg::DiskMsg::Recheck(h.settings_file()));
        h.work();
        assert_eq!(theme(h), "forest");
        assert_eq!(h.see::<WrapSetting>(&()), Some(&false));
    });
}

/// Записанное значение перечитывает открытую вкладку файла: она без правок, текст - с диска.
#[test]
fn stored_value_rereads_the_open_tab() {
    in_both_orders(&[], |h| {
        written(h, "theme = forest\n");
        open_file(h);
        h.configure(|settings| settings.code_size = Some(16.0));
        h.key("Ctrl+0");
        h.work();
        let file = h.settings_file();
        let text = h.see::<Text>(&file).unwrap();
        assert!(!text.dirty);
        assert!(
            text.snapshot.text().contains("code_size = 13"),
            "{:?}",
            text.snapshot.text()
        );
    });
}

/// Файла настроек нет: вкладка - по образцу, файл создан.
#[test]
fn missing_settings_file_opens_from_the_template() {
    in_both_orders(&[], |h| {
        h.exec.send(crate::config::msg::ConfigMsg::OpenFile);
        h.work();
        let file = h.settings_file();
        assert_eq!(on_file(h), settings::TEMPLATE);
        assert_eq!(
            h.see::<Text>(&file).unwrap().snapshot.text(),
            settings::TEMPLATE
        );
    });
}

/// Сброс `Config`: настройки остаются, файл перечитывается и применяется заново.
#[test]
fn reset_after_panic_config_rereads_the_file() {
    in_both_orders(&[], |h| {
        written(h, "theme = forest\n");
        h.configure(|settings| settings.code_size = Some(16.0));
        h.panic_at(ComponentId::Config, ComponentCall::Handle, 0);
        h.key("Ctrl+0");
        h.settle();
        h.assert_panicked();
        h.work();
        assert_eq!(theme(h), "forest");
    });
}

/// Только что открытая вкладка файла настроек не применяет его текст.
#[test]
fn opened_settings_tab_is_not_applied() {
    in_both_orders(&[], |h| {
        written(h, "theme = forest\n");
        open_file(h);
        assert_eq!(theme(h), settings::Settings::default().theme_name);
    });
}
