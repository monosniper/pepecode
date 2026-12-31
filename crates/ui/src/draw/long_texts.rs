//! Перебор длинными текстами: каждая рисующая часть с длинными подстановками, фразами и подписями на
//! обоих языках, в разных масштабах и окнах. Надписи обязаны остаться в своих рамках и не лечь друг
//! на друга.

mod surfaces;

use std::{
    collections::BTreeMap,
    mem::discriminant,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use surfaces::{Stage, Surface};

use super::{
    DEFAULT_STYLE, Fonts, Scale, UiStyle,
    fonts::code_font::tests::{TALL, fonts_with},
    label_check::LabelFault,
    layout::{MIN_PANE_HEIGHT, MIN_PANE_WIDTH},
    parts::STATUS_BAR_HEIGHT,
    title::title_height,
};
use crate::{
    keys::{KeyAction, KeyName, Mods, Shortcut, ShortcutLabels},
    text::{
        UiLanguage, UiText,
        samples::{long_name, long_samples, phrases},
        set_language, t,
    },
};

/// Масштабы окна: целые и дробный, у которого края рамок не попадают в пиксели.
const SCALES: [f32; 3] = [1.0, 1.25, 2.0];

/// Размеры окна при масштабе `scale`: наименьшее, в которое входит одна панель, узкое во всю высоту
/// и обычное.
fn windows(scale: Scale) -> [(usize, usize); 3] {
    let min_height =
        title_height(scale.ui) + scale.size(STATUS_BAR_HEIGHT) + scale.size(MIN_PANE_HEIGHT);
    let (min_width, height) = (scale.size(MIN_PANE_WIDTH), scale.size(800.0));

    [
        (min_width, min_height),
        (min_width, height),
        (scale.size(1280.0), height),
    ]
}

/// Стиль окна в масштабе `ui` со строкой кода высотой `code_line`, в котором у каждого действия есть
/// длинное сочетание.
fn style(ui: f32, code_line: f32) -> UiStyle {
    let shortcut = Shortcut::new(Mods::CTRL.with(Mods::SHIFT), KeyName::Backslash);

    UiStyle {
        scale: Scale {
            ui,
            code_line,
            ..DEFAULT_STYLE.scale
        },
        keys: ShortcutLabels::new(KeyAction::ALL.iter().map(|action| (*action, shortcut))),
        ..DEFAULT_STYLE.clone()
    }
}

/// Рисует части `surfaces` с каждым текстом из `texts` на обоих языках, во всех масштабах и окнах.
/// Отказы - по одному на часть и вид отказа, с числом таких же.
fn faults(surfaces: &[Surface], texts: fn() -> Vec<String>, new_fonts: fn() -> Fonts) -> String {
    let next_surface = AtomicUsize::new(0);
    let sweep = || {
        let mut fonts = new_fonts();
        let mut found = Vec::new();
        while let Some(surface) = surfaces.get(next_surface.fetch_add(1, Ordering::Relaxed)) {
            for language in [UiLanguage::Russian, UiLanguage::English] {
                set_language(language);
                let texts = texts();
                for style in SCALES.map(|ui| style(ui, fonts.code_line())) {
                    for text in &texts {
                        for window in windows(style.scale) {
                            let mut stage = Stage::new((&style, &fonts), window);
                            surface.draw(&mut stage, text);
                            let place = (*surface, window, style.scale.ui);
                            found.extend(stage.faults.into_iter().map(|fault| (place, fault)));
                        }
                        // Раскладки прежнего текста больше не нужны.
                        fonts.next_frame();
                    }
                }
            }
        }

        found
    };
    let found: Vec<_> = thread::scope(|scope| {
        let threads = thread::available_parallelism().map_or(1, usize::from);
        let sweeps: Vec<_> = (0..threads).map(|_| scope.spawn(sweep)).collect();

        sweeps
            .into_iter()
            .flat_map(|sweep| sweep.join().unwrap())
            .collect()
    });
    let mut kinds: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for ((surface, window, scale), fault) in found {
        let kind = format!("{surface:?} {:?}", discriminant::<LabelFault>(&fault));
        let entry = kinds.entry(kind);
        let known = entry.or_insert_with(|| (0, format!("{window:?} x{scale}: {fault:?}")));
        known.0 += 1;
    }

    kinds
        .into_iter()
        .map(|(kind, (count, example))| format!("{kind}, {count}: {example}\n"))
        .collect()
}

#[test]
fn every_surface_holds_long_substitutions() {
    let faults = faults(Surface::ALL, long_samples, Fonts::new);
    assert!(faults.is_empty(), "{faults}");
}

/// Код внутри текста остаётся в его строке, даже если строка у шрифта кода выше.
#[test]
fn code_in_a_tall_font_fits_the_row_of_its_text() {
    let faults = faults(Surface::OF_CODE_IN_TEXT, long_samples, || {
        fonts_with(TALL, false)
    });
    assert!(faults.is_empty(), "{faults}");
}

/// Фразы стоят в сообщениях: в строке состояния, уведомлениях, окошках и карточках.
#[test]
fn every_phrase_fits_the_messages() {
    let texts = || {
        let phrases = phrases(&long_name()).into_iter();

        phrases.map(|phrase| phrase.to_string()).collect()
    };
    let faults = faults(Surface::OF_MESSAGES, texts, Fonts::new);
    assert!(faults.is_empty(), "{faults}");
}

/// Подписи без подстановок стоят в тесных местах: в меню, на кнопках, вкладках и в настройках.
#[test]
fn every_text_fits_the_tight_places() {
    let texts = || UiText::ALL.iter().map(|text| t(*text).to_owned()).collect();
    let faults = faults(Surface::OF_TEXTS, texts, Fonts::new);
    assert!(faults.is_empty(), "{faults}");
}
