//! Правила "шаблон пути → язык": группа на экране настроек, список языков в строке состояния, файл
//! настроек проекта и открытые файлы, у которых сменился язык.

use std::fs;

use pepe_lib::{
    config::settings::{self, SettingsScope},
    lang::file_languages::{FileRule, RuleEdit},
};
use pepe_ui::{
    draw::parts::{LanguageListSpot, RowPart, SettingsPart, SettingsSpot, Tone},
    text::{Phrase, UiText, t},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    config::{
        msg::ConfigMsg,
        view::{CurrentSettings, Language},
    },
    disk::msg::DiskReply,
    exec::{
        ComponentCall, ComponentId, Reply,
        input::{Button, CursorIcon, HitSpot},
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    settings_screen::view::{SCREEN, SettingsState},
    status::view::STATUS_AREA,
    texts::view::{Decorations, Text},
};

const LIST: AreaKey = AreaKey {
    component: ComponentId::SettingsScreen,
    area: AreaId::FileLanguages,
};
const TOAST: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Toasts,
};
const PROJECT_FILE: &str = ".pepe/settings.conf";

fn languages(h: &Harness, name: &str) -> Vec<Language> {
    let text = h.see::<Text>(&h.path(name)).expect("текст открыт");
    let chain = text.languages.as_ref();

    chain.map_or(Vec::new(), |chain| {
        (0..).map_while(|index| chain.get(index)).collect()
    })
}

/// Шаблоны правил, которые действуют сейчас.
fn patterns(h: &Harness, scope: SettingsScope) -> Vec<String> {
    let current = h.see::<CurrentSettings>(&()).unwrap();
    let rules = match scope {
        SettingsScope::User => &current.settings.file_rules,
        SettingsScope::Project => &current.project.as_ref().unwrap().settings.file_rules,
    };

    rules.iter().map(|rule| rule.pattern.clone()).collect()
}

fn write_project_rules(h: &Harness, rules: &[&str]) {
    fs::create_dir_all(h.path(settings::PROJECT_DIRECTORY)).unwrap();
    let lines = rules.iter().map(|rule| format!("file_language = {rule}\n"));
    fs::write(h.path(PROJECT_FILE), lines.collect::<String>()).unwrap();
}

/// Меняет файл настроек проекта снаружи: об этом сообщает слежка.
fn change_project_rules(h: &mut Harness, rules: &[&str]) {
    write_project_rules(h, rules);
    h.watched(&[PROJECT_FILE]);
    h.work();
}

/// Открывает раздел "Языки" и показывает его конец: там правила.
fn show_rules(h: &mut Harness) {
    h.resize(1440.0, 900.0);
    h.key("Ctrl+Comma");
    h.key("Tab");
    h.key("Tab");
    h.key("End");
    h.wait(1000);
    h.settle();
}

fn shows(h: &Harness, area: &AreaKey, text: &str) -> bool {
    h.rows(area).iter().any(|(_, shown)| shown.contains(text))
}

/// Щёлкает по надписи, в которой есть `text`.
fn click_text(h: &mut Harness, area: &AreaKey, text: &str) {
    let shown = h.rows(area).into_iter().map(|(_, shown)| shown);
    let label = shown.into_iter().find(|shown| shown.contains(text));
    h.click_label(area, &label.expect("надпись на экране"));
    h.settle();
}

fn hovered(h: &Harness) -> Option<HitSpot> {
    let target = h.see::<PointerTarget>(&()).unwrap();

    target.hovered.as_ref().map(|(_, spot)| *spot)
}

/// Точка части `part` правила с шаблоном `pattern`: ищется указателем вдоль его строки.
fn rule_point(h: &mut Harness, pattern: &str, part: RowPart) -> Point {
    let y = h.label(&SCREEN, pattern).y;
    for x in (400..1300).step_by(4) {
        let point = Point {
            x: f64::from(x) + 0.5,
            y,
        };
        h.exec.move_pointer(point);
        if let Some(HitSpot::Settings(SettingsSpot::Spot(SettingsPart::Row(_, Some(it))))) =
            hovered(h)
            && it == part
        {
            return point;
        }
    }

    panic!("у правила {pattern} нет {part:?}")
}

fn click_part(h: &mut Harness, pattern: &str, part: RowPart) {
    let point = rule_point(h, pattern, part);
    h.click_at(point, Button::Left);
    h.settle();
}

/// Открывает список языков файла `a.tpl`.
fn click_language(h: &mut Harness) {
    let language = h
        .see::<Text>(&h.path("a.tpl"))
        .and_then(|text| text.language());
    let title = language.map_or(t(UiText::PlainText), Language::title);
    click_text(h, &STATUS_AREA, title);
}

/// Правило набирают в настройках: шаблон, затем язык из списка с поиском. Пока языка нет, оно не
/// записано, а записанное сразу меняет язык открытого файла и его подсветку.
#[test]
fn rule_from_the_settings_changes_the_open_file_at_once() {
    in_both_orders(&[("lib/a.inc", "fn a() {}\n"), ("b.inc", "x\n")], |h| {
        h.open("lib/a.inc", false);
        assert_eq!(languages(h, "lib/a.inc"), []);
        show_rules(h);
        assert!(shows(h, &SCREEN, t(UiText::FileRules)));
        h.click_label(&SCREEN, t(UiText::AddRule));
        h.type_in("lib/*.inc");
        h.key("Enter");
        h.work();
        assert!(!h.path(PROJECT_FILE).exists(), "язык ещё не выбран");
        assert!(shows(h, &SCREEN, t(UiText::HasResultLanguage)));
        h.type_in("rus");
        h.key("Enter");
        h.settle();
        assert_eq!(patterns(h, SettingsScope::Project), ["lib/*.inc"]);
        assert_eq!(languages(h, "lib/a.inc"), [Language::Rust]);
        h.work();
        let text = h.on_disk(PROJECT_FILE);
        assert!(
            text.contains("file_language = lib/*.inc -> rust\n"),
            "{text}"
        );
        let colors = (ComponentId::Highlighting, h.path("lib/a.inc"));
        let decorations = h.see::<Decorations>(&colors).expect("подсветка");
        assert!(decorations.syntax_colors.is_some());
        // Файл под шаблон не подошёл.
        h.key("Esc");
        h.open("b.inc", false);
        assert_eq!(languages(h, "b.inc"), []);
    });
}

/// Язык результата выбирают только у языка шаблонов, и он необязателен.
#[test]
fn template_rule_takes_a_result_language() {
    in_both_orders(&[("a.x", "{\"a\": 1}\n")], |h| {
        write_project_rules(h, &["*.x -> erb"]);
        h.watched(&[PROJECT_FILE]);
        h.work();
        h.configure(|settings| settings.languages.fill(true));
        h.open("a.x", false);
        assert_eq!(languages(h, "a.x"), [Language::Erb, Language::Json]);
        show_rules(h);
        click_part(h, "*.x", RowPart::Result);
        assert!(shows(h, &SCREEN, t(UiText::ResultByFile)));
        h.type_in("yaml");
        h.key("Enter");
        h.work();
        assert_eq!(languages(h, "a.x"), [Language::Erb, Language::Yaml]);
        assert!(h.on_disk(PROJECT_FILE).contains("*.x -> erb -> yaml"));
        // У обычного языка результата нет.
        click_part(h, "*.x", RowPart::Language);
        h.type_in("toml");
        h.key("Enter");
        h.work();
        assert_eq!(languages(h, "a.x"), [Language::Toml]);
        assert!(!h.on_disk(PROJECT_FILE).contains("yaml"));
        assert!(!shows(h, &SCREEN, t(UiText::ResultByFile)));
        assert!(!shows(h, &SCREEN, "YAML"));
    });
}

/// Файл настроек проекта не появляется ни от показа правил, ни от общего правила, ни от пустого
/// нового: только от первого правила проекта.
#[test]
fn project_file_appears_with_the_first_project_rule() {
    in_both_orders(&[("a.inc", "x\n")], |h| {
        h.open("a.inc", false);
        show_rules(h);
        click_text(h, &SCREEN, PROJECT_FILE);
        h.work();
        let message = h.notice().map(|(text, _)| text.to_owned());
        assert_eq!(message.as_deref(), Some(t(UiText::NoProjectSettingsYet)));
        h.click_label(&SCREEN, t(UiText::AddRule));
        h.key("Esc");
        h.click_label(&SCREEN, t(UiText::ForAllProjects));
        h.click_label(&SCREEN, t(UiText::AddRule));
        h.type_in("*.inc");
        h.key("Enter");
        h.type_in("rust");
        h.key("Enter");
        h.work();
        assert_eq!(patterns(h, SettingsScope::User), ["*.inc"]);
        assert_eq!(languages(h, "a.inc"), [Language::Rust]);
        let user_settings = fs::read_to_string(h.settings_file()).unwrap();
        assert!(user_settings.contains("file_language = *.inc -> rust\n"));
        assert!(!h.path(settings::PROJECT_DIRECTORY).exists());
        // Правило проекта проверяется раньше общего.
        h.click_label(&SCREEN, t(UiText::ForThisProject));
        h.click_label(&SCREEN, t(UiText::AddRule));
        h.type_in("a.*");
        h.key("Enter");
        h.type_in("python");
        h.key("Enter");
        h.work();
        assert!(h.path(PROJECT_FILE).exists());
        assert_eq!(languages(h, "a.inc"), [Language::Python]);
    });
}

/// Правило тянут за ручку, которая видна под указателем; порядок решает, какое действует. Esc
/// отменяет перетаскивание.
#[test]
fn dragged_rule_changes_the_order() {
    in_both_orders(&[("a.inc", "x\n")], |h| {
        change_project_rules(h, &["a.* -> python", "*.inc -> rust", "*.md -> json"]);
        h.open("a.inc", false);
        assert_eq!(languages(h, "a.inc"), [Language::Python]);
        show_rules(h);
        let grip = rule_point(h, "a.*", RowPart::Grip);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Grab);
        let below = |h: &Harness, pattern: &str| Point {
            y: h.label(&SCREEN, pattern).y + 8.0,
            ..grip
        };
        let target = below(h, "*.inc");
        h.exec.press(grip, Button::Left);
        h.exec.move_pointer(target);
        h.key("Esc");
        h.exec.release(target, Button::Left);
        h.settle();
        assert_eq!(
            patterns(h, SettingsScope::Project),
            ["a.*", "*.inc", "*.md"]
        );
        assert!(h.see::<SettingsState>(&()).is_some(), "экран открыт");

        h.exec.press(grip, Button::Left);
        h.exec.move_pointer(target);
        h.exec.release(target, Button::Left);
        h.settle();
        assert_eq!(
            patterns(h, SettingsScope::Project),
            ["*.inc", "a.*", "*.md"]
        );
        assert_eq!(languages(h, "a.inc"), [Language::Rust]);
        h.work();
        assert_eq!(
            h.on_disk(PROJECT_FILE),
            "file_language = *.inc -> rust\nfile_language = a.* -> python\n\
             file_language = *.md -> json\n"
        );
        // Обратно - вверх, через два правила.
        let grip = rule_point(h, "*.md", RowPart::Grip);
        let target = Point {
            y: h.label(&SCREEN, "*.inc").y - 8.0,
            ..grip
        };
        h.exec.press(grip, Button::Left);
        h.exec.move_pointer(target);
        h.exec.release(target, Button::Left);
        h.settle();
        assert_eq!(
            patterns(h, SettingsScope::Project),
            ["*.md", "*.inc", "a.*"]
        );
    });
}

/// Неверный шаблон остаётся в списке с причиной под ним и пропускается, остальные действуют. Кнопка
/// под указателем удаляет правило.
#[test]
fn bad_pattern_is_explained_and_skipped() {
    in_both_orders(&[("lib/a.inc", "x\n")], |h| {
        change_project_rules(h, &["lib/[*.inc -> python", "*.inc -> rust"]);
        h.open("lib/a.inc", false);
        assert_eq!(languages(h, "lib/a.inc"), [Language::Rust]);
        show_rules(h);
        let reason = Phrase::RuleSkipped(UiText::UnclosedPatternSet.into()).to_string();
        assert!(shows(h, &SCREEN, &reason));
        // Причина пропадает, как только шаблон исправлен, а действует он, когда правка кончилась.
        h.click_label(&SCREEN, "lib/[*.inc");
        h.key("Ctrl+A");
        h.type_in("lib/*.inc");
        assert!(!shows(h, &SCREEN, &reason));
        h.key("Enter");
        h.work();
        assert_eq!(languages(h, "lib/a.inc"), [Language::Python]);
        click_part(h, "lib/*.inc", RowPart::Delete);
        h.work();
        assert_eq!(patterns(h, SettingsScope::Project), ["*.inc"]);
        assert_eq!(languages(h, "lib/a.inc"), [Language::Rust]);
    });
}

/// Файл настроек проекта изменили снаружи или записали из вкладки: правила действуют сразу. Файл
/// удалили - правил нет.
#[test]
fn project_file_changed_outside_is_applied() {
    in_both_orders(&[("a.inc", "x\n")], |h| {
        h.open("a.inc", false);
        assert_eq!(languages(h, "a.inc"), []);
        change_project_rules(h, &["*.inc -> rust"]);
        assert_eq!(languages(h, "a.inc"), [Language::Rust]);
        h.open(PROJECT_FILE, false);
        h.key("Ctrl+A");
        h.type_in("file_language = *.inc -> python");
        assert_eq!(languages(h, "a.inc"), [Language::Rust], "ещё не записано");
        h.key("Ctrl+S");
        h.work();
        assert_eq!(languages(h, "a.inc"), [Language::Python]);
        h.close(PROJECT_FILE);
        fs::remove_file(h.path(PROJECT_FILE)).unwrap();
        h.watched(&[PROJECT_FILE]);
        h.work();
        assert_eq!(languages(h, "a.inc"), []);
    });
}

/// Общий файл настроек изменили снаружи, хотя вкладки с ним нет.
#[test]
fn user_file_changed_outside_is_applied() {
    in_both_orders(&[("a.inc", "x\n")], |h| {
        h.open("a.inc", false);
        let file = h.settings_file();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            &file,
            "file_language = *.inc -> python\nlanguage.python = on\n",
        )
        .unwrap();
        h.watch_lost();
        h.work();
        assert_eq!(patterns(h, SettingsScope::User), ["*.inc"]);
        assert_eq!(languages(h, "a.inc"), [Language::Python]);
    });
}

/// Язык из списка в строке состояния действует только у этого файла и только до закрытия.
#[test]
fn language_from_the_status_bar_is_for_one_file_until_it_is_closed() {
    in_both_orders(
        &[("a.tpl", "слова\n"), ("b.tpl", "слова\n")],
        |h| {
            h.resize(1440.0, 900.0);
            h.open("b.tpl", false);
            h.open("a.tpl", false);
            click_language(h);
            assert!(shows(
                h,
                &LIST,
                &Phrase::OnlyThisFile("a.tpl".into()).to_string()
            ));
            h.type_in("rust");
            h.key("Enter");
            h.work();
            assert!(!h.is_visible(&LIST));
            assert_eq!(languages(h, "a.tpl"), [Language::Rust]);
            assert_eq!(languages(h, "b.tpl"), []);
            assert!(!h.path(PROJECT_FILE).exists());
            // Переименованный файл остаётся тем же текстом.
            h.rename("a.tpl", "c.tpl");
            h.work();
            assert_eq!(languages(h, "c.tpl"), [Language::Rust]);
            h.close("c.tpl");
            h.open("c.tpl", false);
            assert_eq!(languages(h, "c.tpl"), []);
        },
    );
}

/// "Текст" снимает язык, а повторный щелчок по названию закрывает список без выбора.
#[test]
fn plain_text_takes_the_language_away() {
    in_both_orders(&[("a.rs", "fn a() {}\n")], |h| {
        h.resize(1440.0, 900.0);
        h.open("a.rs", false);
        let title = Language::Rust.title();
        click_text(h, &STATUS_AREA, title);
        assert!(shows(h, &LIST, t(UiText::PlainText)));
        click_text(h, &STATUS_AREA, title);
        h.settle();
        assert!(!h.is_visible(&LIST));
        click_text(h, &STATUS_AREA, title);
        h.click_label(&LIST, t(UiText::PlainText));
        h.work();
        assert_eq!(languages(h, "a.rs"), []);
        let colors = (ComponentId::Highlighting, h.path("a.rs"));
        assert!(h.see::<Decorations>(&colors).is_none());
        assert!(shows(h, &STATUS_AREA, t(UiText::PlainText)));
    });
}

/// "Всегда открывать такие файлы как…": шаблон из меню, место хранения, язык в том же списке.
/// Правило встаёт в конец, а уведомление ведёт к нему.
#[test]
fn rule_from_the_status_bar_goes_last_and_is_told_about() {
    in_both_orders(
        &[("x/y/a.tpl", "слова\n"), ("b.tpl", "слова\n")],
        |h| {
            change_project_rules(h, &["*.md -> json"]);
            h.resize(1440.0, 900.0);
            h.open("b.tpl", false);
            h.open("x/y/a.tpl", false);
            h.click_label(&STATUS_AREA, t(UiText::PlainText));
            h.click_label(&LIST, t(UiText::AlwaysOpenAs));
            h.settle();
            for text in ["*.tpl", "x/y/*.tpl", t(UiText::WhereToStoreRule)] {
                assert!(shows(h, &LIST, text), "{text}");
            }
            h.click_label(&LIST, "x/y/*.tpl");
            h.settle();
            assert!(shows(
                h,
                &LIST,
                &Phrase::AlwaysOpen("x/y/*.tpl".into()).to_string()
            ));
            assert!(!shows(h, &LIST, t(UiText::PlainText)));
            h.type_in("rust");
            h.key("Enter");
            h.settle();
            assert_eq!(languages(h, "x/y/a.tpl"), [Language::Rust]);
            assert_eq!(languages(h, "b.tpl"), []);
            h.work();
            assert_eq!(patterns(h, SettingsScope::Project), ["*.md", "x/y/*.tpl"]);
            assert!(shows(h, &TOAST, t(UiText::RuleAdded)));
            h.click_label(&TOAST, t(UiText::OpenRules));
            h.wait(1000);
            assert!(shows(h, &SCREEN, "x/y/*.tpl") && !h.is_visible(&TOAST));
        },
    );
}

/// То же клавишами и для всех проектов. Уведомление стоит, пока его не закроют, а следующее его
/// заменяет: о правиле, которое заслонено прежним, оно говорит.
#[test]
fn rule_for_all_projects_is_made_by_keys() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        h.resize(1440.0, 900.0);
        h.open("a.tpl", false);
        let add_rule = |h: &mut Harness, language: &str| {
            click_language(h);
            h.key("End");
            h.type_in("нет такого");
            h.key("Down");
            h.key("Enter");
            h.key("Tab");
            h.key("Enter");
            h.type_in(language);
            h.key("Enter");
            h.work();
        };
        add_rule(h, "python");
        assert_eq!(patterns(h, SettingsScope::User), ["*.tpl"]);
        assert!(!h.path(PROJECT_FILE).exists());
        assert_eq!(languages(h, "a.tpl"), [Language::Python]);
        assert!(h.is_visible(&TOAST));
        h.wait(60_000);
        assert!(
            h.is_visible(&TOAST),
            "действие ждёт, пока уведомление не закроют"
        );
        add_rule(h, "rust");
        assert_eq!(patterns(h, SettingsScope::User), ["*.tpl", "*.tpl"]);
        assert_eq!(languages(h, "a.tpl"), [Language::Python]);
        assert!(shows(h, &TOAST, "*.tpl"));
        let note: Vec<String> = h.rows(&TOAST).into_iter().map(|(_, text)| text).collect();
        assert!(note.join(" ").contains("действует оно"), "{note:?}");
        assert!(
            !shows(h, &TOAST, "→ Python"),
            "прежнее уведомление заменено"
        );
    });
}

/// Правило прежнего проекта дописалось, когда открыт уже другой: к нынешнему оно не относится.
#[test]
fn late_write_of_the_former_project_is_not_applied() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        change_project_rules(h, &["*.inc -> python"]);
        let reply = DiskReply::Settings(Ok("file_language = *.zz -> rust\n".into()));
        let stored = |file| ConfigMsg::Stored {
            scope: SettingsScope::Project,
            file,
            reply: Reply::Answered(reply.clone()),
        };
        h.exec.send(stored("/прежний/.pepe/settings.conf".into()));
        assert_eq!(patterns(h, SettingsScope::Project), ["*.inc"]);
        h.exec.send(stored(h.path(PROJECT_FILE)));
        assert_eq!(patterns(h, SettingsScope::Project), ["*.zz"]);
    });
}

/// Пока правило пользователя писалось, открыли другой проект: о записанном правиле всё равно
/// сказано.
#[test]
fn rule_of_the_user_outlives_the_change_of_the_project() {
    in_both_orders(
        &[("a.tpl", "слова\n"), ("другой/b.txt", "")],
        |h| {
            h.resize(1440.0, 900.0);
            h.open("a.tpl", false);
            click_language(h);
            h.click_label(&LIST, t(UiText::AlwaysOpenAs));
            h.settle();
            h.key("Tab");
            h.click_label(&LIST, "*.tpl");
            h.type_in("rust");
            h.key("Enter");
            let written = h.run_works();
            h.exec.set_project(h.path("другой"));
            h.finish(written);
            h.settle();
            assert_eq!(patterns(h, SettingsScope::User), ["*.tpl"]);
            assert!(shows(h, &TOAST, t(UiText::RuleAdded)));
        },
    );
}

/// Правила не записались: об этом сказано, прежние возвращаются, а уведомления нет.
#[test]
fn refused_rule_is_taken_back() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        h.resize(1440.0, 900.0);
        change_project_rules(h, &["*.inc -> python"]);
        h.open("a.tpl", false);
        h.no_writes(true);
        click_language(h);
        h.click_label(&LIST, t(UiText::AlwaysOpenAs));
        h.click_label(&LIST, "/*.tpl");
        h.type_in("rust");
        h.key("Enter");
        h.work();
        assert_eq!(h.notice().map(|(_, tone)| tone), Some(Tone::Error));
        assert_eq!(patterns(h, SettingsScope::Project), ["*.inc"]);
        assert_eq!(languages(h, "a.tpl"), []);
        assert!(!h.is_visible(&TOAST));
    });
}

/// Язык, выбранный для файла, уступает правилу, а если правило не записалось, действует снова.
#[test]
fn chosen_language_returns_when_the_rule_is_refused() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        h.resize(1440.0, 900.0);
        h.open("a.tpl", false);
        click_language(h);
        h.type_in("json");
        h.key("Enter");
        h.settle();
        assert_eq!(languages(h, "a.tpl"), [Language::Json]);
        h.no_writes(true);
        click_language(h);
        h.click_label(&LIST, t(UiText::AlwaysOpenAs));
        h.click_label(&LIST, "/*.tpl");
        h.type_in("rust");
        h.key("Enter");
        assert_eq!(languages(h, "a.tpl"), [Language::Rust]);
        h.work();
        assert_eq!(patterns(h, SettingsScope::Project), Vec::<String>::new());
        assert_eq!(languages(h, "a.tpl"), [Language::Json]);
    });
}

/// Файл настроек есть, но не читается: редактор не говорит, что его нет, а открывает его, и отказ
/// называет файл.
#[test]
fn unread_project_file_is_not_called_missing() {
    in_both_orders(&[("a.inc", "x\n")], |h| {
        write_project_rules(h, &["*.md -> json"]);
        h.no_reads(true);
        h.watched(&[PROJECT_FILE]);
        h.work();
        show_rules(h);
        click_text(h, &SCREEN, PROJECT_FILE);
        h.work();
        let (text, tone) = h.notice().unwrap();
        assert_ne!(text, t(UiText::NoProjectSettingsYet));
        assert_eq!(tone, Tone::Error);
        assert!(text.contains("settings.conf"), "{text}");
    });
}

/// Пока у правила раскрыт список языков, файл изменили снаружи: язык достаётся тому же правилу под
/// его новым номером, а если правила больше нет, список закрывается.
#[test]
fn open_list_follows_its_rule() {
    in_both_orders(&[("a.inc", "x\n")], |h| {
        change_project_rules(h, &["a.* -> python", "*.inc -> rust"]);
        show_rules(h);
        click_part(h, "a.*", RowPart::Language);
        change_project_rules(h, &["*.md -> json", "a.* -> python", "*.inc -> rust"]);
        h.type_in("toml");
        h.key("Enter");
        h.work();
        assert_eq!(
            h.on_disk(PROJECT_FILE),
            "file_language = *.md -> json\nfile_language = a.* -> toml\n\
             file_language = *.inc -> rust\n"
        );
        click_part(h, "a.*", RowPart::Language);
        h.type_in("ruby");
        assert!(shows(h, &SCREEN, "Ruby"));
        change_project_rules(h, &["*.md -> json", "*.inc -> rust"]);
        assert!(!shows(h, &SCREEN, "Ruby"), "список закрыт");
        h.key("Enter");
        h.work();
        assert_eq!(
            h.on_disk(PROJECT_FILE),
            "file_language = *.md -> json\nfile_language = *.inc -> rust\n"
        );
    });
}

/// Пока правило тянут, файл изменили снаружи: под прежними номерами уже другие правила.
#[test]
fn drag_ends_when_the_rules_change() {
    in_both_orders(&[("a.inc", "x\n")], |h| {
        change_project_rules(h, &["a.* -> python", "*.inc -> rust"]);
        show_rules(h);
        let grip = rule_point(h, "a.*", RowPart::Grip);
        let target = Point {
            y: h.label(&SCREEN, "*.inc").y + 8.0,
            ..grip
        };
        h.exec.press(grip, Button::Left);
        h.exec.move_pointer(target);
        change_project_rules(h, &["*.md -> json", "a.* -> python", "*.inc -> rust"]);
        h.exec.release(target, Button::Left);
        h.settle();
        assert_eq!(
            patterns(h, SettingsScope::Project),
            ["*.md", "a.*", "*.inc"]
        );
    });
}

/// Меню, открытое щелчком, дальше слушается клавиш, как открытое клавишей.
#[test]
fn menu_opened_by_a_click_takes_the_keys() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        h.resize(1440.0, 900.0);
        h.open("a.tpl", false);
        click_language(h);
        h.click_label(&LIST, t(UiText::AlwaysOpenAs));
        assert!(shows(h, &LIST, "/*.tpl"));
        h.key("Esc");
        assert!(h.is_visible(&LIST), "закрыто только меню");
        assert!(!shows(h, &LIST, "/*.tpl"));
        h.click_label(&LIST, t(UiText::AlwaysOpenAs));
        h.key("Down");
        h.key("Enter");
        h.type_in("rust");
        h.key("Enter");
        h.work();
        assert_eq!(patterns(h, SettingsScope::Project), ["/*.tpl"]);
    });
}

/// Страница вверх от пункта "Всегда открывать…" ведёт в список языков, и Enter выбирает язык.
#[test]
fn page_keys_leave_the_item_under_the_list() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        h.resize(1440.0, 900.0);
        h.configure(|settings| settings.languages.fill(true));
        h.open("a.tpl", false);
        click_language(h);
        h.type_in("j");
        for _ in 0..20 {
            h.key("Down");
        }
        let item = h.label(&LIST, t(UiText::AlwaysOpenAs));
        assert!(h.is_row_lit(&LIST, item), "выбран пункт под списком");
        h.key("PageDown");
        h.key("PageUp");
        h.key("Enter");
        h.settle();
        assert!(!h.is_visible(&LIST), "язык выбран, и список закрыт");
        assert_eq!(languages(h, "a.tpl"), [Language::Javascript]);
    });
}

/// Правило не приняли: набранное остаётся в полях.
#[test]
fn typed_rule_stays_when_it_is_refused() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        write_project_rules(h, &["*.md -> json"]);
        h.no_reads(true);
        h.exec.panic_component(ComponentId::Config);
        h.settle();
        h.work();
        show_rules(h);
        h.click_label(&SCREEN, t(UiText::AddRule));
        h.type_in("*.tpl");
        h.key("Enter");
        h.work();
        h.type_in("rus");
        h.key("Enter");
        h.work();
        assert_eq!(h.notice().map(|(_, tone)| tone), Some(Tone::Error));
        assert!(shows(h, &SCREEN, "*.tpl") && shows(h, &SCREEN, "Rust"));
        assert_eq!(h.on_disk(PROJECT_FILE), "file_language = *.md -> json\n");
        h.no_reads(false);
    });
}

/// Файл проекта ещё не прочитан: правило не добавляется, иначе запись стёрла бы то, что в нём есть.
#[test]
fn unread_project_file_is_not_overwritten() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        write_project_rules(h, &["*.md -> json"]);
        h.no_reads(true);
        h.exec.panic_component(ComponentId::Config);
        h.settle();
        h.work();
        let add = |h: &mut Harness| {
            let rule = FileRule::new("*.tpl", Language::Rust, None);
            let edit = RuleEdit::Add(rule);
            h.exec
                .send(ConfigMsg::EditFileRules(SettingsScope::Project, edit));
            h.work();
        };
        add(h);
        assert_eq!(h.notice().map(|(_, tone)| tone), Some(Tone::Error));
        assert_eq!(h.on_disk(PROJECT_FILE), "file_language = *.md -> json\n");
        h.no_reads(false);
        h.watched(&[PROJECT_FILE]);
        h.work();
        add(h);
        assert_eq!(patterns(h, SettingsScope::Project), ["*.md", "*.tpl"]);
        assert!(h.on_disk(PROJECT_FILE).contains("*.md -> json"));
    });
}

/// Сервер языка узнаёт о смене: у прежнего текст закрыт, у нового открыт.
#[test]
fn language_server_follows_the_rule() {
    in_both_orders(&[("a.tpl", "x = 1\n")], |h| {
        h.open("a.tpl", false);
        h.work();
        assert_eq!(h.server_text("a.tpl"), None);
        change_project_rules(h, &["*.tpl -> python"]);
        h.work();
        assert_eq!(h.server_text("a.tpl").as_deref(), Some("x = 1\n"));
        h.take_notices();
        change_project_rules(h, &["*.tpl -> rust"]);
        h.settle();
        let notices: Vec<String> = (h.take_notices().into_iter())
            .filter(|notice| notice.ends_with("a.tpl"))
            .collect();
        assert_eq!(notices, ["close a.tpl", "open a.tpl"]);
        assert_eq!(h.server_text("a.tpl").as_deref(), Some("x = 1\n"));
        change_project_rules(h, &[]);
        assert_eq!(h.server_text("a.tpl"), None);
    });
}

/// После паники `Config` правила и выбранный язык остаются.
#[test]
fn panicked_config_keeps_the_rules() {
    in_both_orders(&[("a.tpl", "слова\n"), ("b.inc", "x\n")], |h| {
        change_project_rules(h, &["*.inc -> python"]);
        h.resize(1440.0, 900.0);
        h.open("b.inc", false);
        h.open("a.tpl", false);
        click_language(h);
        h.type_in("rust");
        h.key("Enter");
        h.panic_at(ComponentId::Config, ComponentCall::Handle, 0);
        h.key("Ctrl+0");
        h.settle();
        h.assert_panicked();
        h.work();
        assert_eq!(languages(h, "a.tpl"), [Language::Rust]);
        assert_eq!(languages(h, "b.inc"), [Language::Python]);
    });
}

/// Место под указателем в списке: язык нажимают, заголовок - нет.
#[test]
fn heading_of_the_list_is_not_clickable() {
    in_both_orders(&[("a.tpl", "слова\n")], |h| {
        h.resize(1440.0, 900.0);
        h.open("a.tpl", false);
        click_language(h);
        let heading = h.label(&LIST, &Phrase::OnlyThisFile("a.tpl".into()).to_string());
        h.exec.move_pointer(heading);
        let inside = HitSpot::LanguageList(LanguageListSpot::Inside);
        assert_eq!(hovered(h), Some(inside));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let row = h.label(&LIST, t(UiText::PlainText));
        h.exec.move_pointer(row);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(heading, Button::Left);
        assert!(h.is_visible(&LIST));
    });
}
