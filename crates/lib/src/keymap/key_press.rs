//! Нажатие клавиши в виде, который не зависит от `KeyEvent`, и определение его сочетания.

use pepe_ui::keys::{KeyName, Mods, Shortcut};
use winit::{
    event::KeyEvent,
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey, SmolStr},
};

/// Нажатие клавиши: всё, что нужно о нём знать раскладке и набору текста.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPress {
    pub(crate) logical: Key,
    pub(crate) physical: PhysicalKey,
    /// Набранный текст.
    pub text: Option<SmolStr>,
    pub repeat: bool,
    pub mods: Mods,
}

/// Переводит модификаторы окна в модификаторы сочетания.
pub fn mods(state: ModifiersState) -> Mods {
    let pairs = [
        (state.control_key(), Mods::CTRL),
        (state.alt_key(), Mods::ALT),
        (state.shift_key(), Mods::SHIFT),
        (state.super_key(), Mods::SUPER),
    ];

    pairs
        .into_iter()
        .filter(|(is_held, _)| *is_held)
        .fold(Mods::NONE, |combined, (_, mods)| combined.with(mods))
}

/// Именованные клавиши, которые бывают в сочетаниях.
const NAMED: [(NamedKey, KeyName); 15] = [
    (NamedKey::Enter, KeyName::Enter),
    (NamedKey::Tab, KeyName::Tab),
    (NamedKey::Escape, KeyName::Esc),
    (NamedKey::Backspace, KeyName::Backspace),
    (NamedKey::Delete, KeyName::Delete),
    (NamedKey::Insert, KeyName::Insert),
    (NamedKey::Home, KeyName::Home),
    (NamedKey::End, KeyName::End),
    (NamedKey::PageUp, KeyName::PageUp),
    (NamedKey::PageDown, KeyName::PageDown),
    (NamedKey::ArrowLeft, KeyName::Left),
    (NamedKey::ArrowRight, KeyName::Right),
    (NamedKey::ArrowUp, KeyName::Up),
    (NamedKey::ArrowDown, KeyName::Down),
    (NamedKey::Space, KeyName::Space),
];

const FUNCTIONS: [NamedKey; 24] = [
    NamedKey::F1,
    NamedKey::F2,
    NamedKey::F3,
    NamedKey::F4,
    NamedKey::F5,
    NamedKey::F6,
    NamedKey::F7,
    NamedKey::F8,
    NamedKey::F9,
    NamedKey::F10,
    NamedKey::F11,
    NamedKey::F12,
    NamedKey::F13,
    NamedKey::F14,
    NamedKey::F15,
    NamedKey::F16,
    NamedKey::F17,
    NamedKey::F18,
    NamedKey::F19,
    NamedKey::F20,
    NamedKey::F21,
    NamedKey::F22,
    NamedKey::F23,
    NamedKey::F24,
];

const LETTERS: [KeyCode; 26] = [
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];

const DIGITS: [KeyCode; 10] = [
    KeyCode::Digit0,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

const PAD: [KeyCode; 10] = [
    KeyCode::Numpad0,
    KeyCode::Numpad1,
    KeyCode::Numpad2,
    KeyCode::Numpad3,
    KeyCode::Numpad4,
    KeyCode::Numpad5,
    KeyCode::Numpad6,
    KeyCode::Numpad7,
    KeyCode::Numpad8,
    KeyCode::Numpad9,
];

/// Клавиши символов по их месту на раскладке US.
const SIGNS: [(KeyCode, KeyName); 16] = [
    (KeyCode::Comma, KeyName::Comma),
    (KeyCode::Period, KeyName::Period),
    (KeyCode::Slash, KeyName::Slash),
    (KeyCode::Semicolon, KeyName::Semicolon),
    (KeyCode::Quote, KeyName::Quote),
    (KeyCode::BracketLeft, KeyName::BracketLeft),
    (KeyCode::BracketRight, KeyName::BracketRight),
    (KeyCode::Backslash, KeyName::Backslash),
    (KeyCode::Minus, KeyName::Minus),
    (KeyCode::Equal, KeyName::Equal),
    (KeyCode::Backquote, KeyName::Backquote),
    (KeyCode::NumpadAdd, KeyName::NumAdd),
    (KeyCode::NumpadSubtract, KeyName::NumSubtract),
    (KeyCode::NumpadMultiply, KeyName::NumMultiply),
    (KeyCode::NumpadDivide, KeyName::NumDivide),
    (KeyCode::NumpadDecimal, KeyName::NumDecimal),
];

impl KeyPress {
    pub fn new(event: &KeyEvent, mods: Mods) -> KeyPress {
        KeyPress {
            logical: event.logical_key.clone(),
            physical: event.physical_key,
            text: event.text.clone(),
            repeat: event.repeat,
            mods,
        }
    }

    /// Нажат ли только модификатор: сочетание тогда ещё не набрано.
    pub fn is_modifier(&self) -> bool {
        matches!(
            self.logical,
            Key::Named(
                NamedKey::Control
                    | NamedKey::Shift
                    | NamedKey::Alt
                    | NamedKey::AltGraph
                    | NamedKey::Super
                    | NamedKey::Meta
                    | NamedKey::Hyper
            )
        )
    }

    /// Сочетание нажатия. Именованная клавиша определяется по имени (цифровой блок без NumLock
    /// остаётся стрелками), латинская буква - по символу (AZERTY, Dvorak), всё остальное - по месту
    /// на раскладке US (кириллица, цифры, символы, цифровой блок). Знак на месте буквы (запятая
    /// Dvorak) - тоже по символу: иначе его не отличить от самой буквы. Для одних модификаторов и
    /// неопознанной клавиши - `None`.
    pub fn shortcut(&self) -> Option<Shortcut> {
        let key = match &self.logical {
            Key::Named(named) => NAMED
                .iter()
                .find(|(name, _)| name == named)
                .map(|(_, key)| *key)
                .or_else(|| {
                    let index = FUNCTIONS.iter().position(|f_key| f_key == named)?;
                    Some(KeyName::F(index as u8 + 1))
                })?,
            Key::Character(text) if text.len() == 1 && text.as_bytes()[0].is_ascii_alphabetic() => {
                KeyName::Letter(text.as_bytes()[0].to_ascii_uppercase())
            }
            Key::Character(text) => match by_physical_position(self.physical)? {
                KeyName::Letter(letter) => sign(text, letter).unwrap_or(KeyName::Letter(letter)),
                key => key,
            },
            _ => return None,
        };

        Some(Shortcut::new(self.mods, key))
    }
}

/// Клавиша US со знаком `text`, набранным на месте буквы `letter`. Греческая и ивритская раскладки
/// держат на местах Q и W знаки, а буквами считаются их места.
fn sign(text: &str, letter: u8) -> Option<KeyName> {
    if matches!(
        (letter, text),
        (b'Q', ";" | ":" | "/" | "?") | (b'W', "'" | "\"")
    ) {
        return None;
    }

    Some(match text {
        "," | "<" => KeyName::Comma,
        "." | ">" => KeyName::Period,
        "/" | "?" => KeyName::Slash,
        ";" | ":" => KeyName::Semicolon,
        "'" | "\"" => KeyName::Quote,
        "[" | "{" => KeyName::BracketLeft,
        "]" | "}" => KeyName::BracketRight,
        "\\" | "|" => KeyName::Backslash,
        "-" | "_" => KeyName::Minus,
        "=" | "+" => KeyName::Equal,
        "`" | "~" => KeyName::Backquote,
        _ => return None,
    })
}

/// Клавиша по месту на раскладке US.
fn by_physical_position(physical: PhysicalKey) -> Option<KeyName> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    let index_in = |codes: &[KeyCode]| codes.iter().position(|key_code| *key_code == code);
    if let Some(index) = index_in(&LETTERS) {
        return Some(KeyName::Letter(b'A' + index as u8));
    }
    if let Some(index) = index_in(&DIGITS) {
        return Some(KeyName::Digit(index as u8));
    }
    if let Some(index) = index_in(&PAD) {
        return Some(KeyName::Num(index as u8));
    }

    SIGNS
        .iter()
        .find(|(key_code, _)| *key_code == code)
        .map(|(_, key)| *key)
}

/// Нажатия для тестов и замеров: `pressed("Ctrl+D")` на раскладке US, `pressed_ru("Ctrl+С")` на
/// русской.
#[cfg(any(feature = "tests", feature = "measure"))]
pub mod press {
    use pepe_ui::keys::{KeyName, Mods, Shortcut};
    use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

    use super::{DIGITS, FUNCTIONS, KeyPress, LETTERS, NAMED, PAD, SIGNS};

    /// Нажата сама клавиша Shift.
    pub fn shift() -> KeyPress {
        KeyPress {
            logical: Key::Named(NamedKey::Shift),
            physical: PhysicalKey::Code(KeyCode::ShiftLeft),
            text: None,
            repeat: false,
            mods: Mods::NONE,
        }
    }

    /// Коды клавиш F1-F24.
    const F_PLACES: [KeyCode; 24] = [
        KeyCode::F1,
        KeyCode::F2,
        KeyCode::F3,
        KeyCode::F4,
        KeyCode::F5,
        KeyCode::F6,
        KeyCode::F7,
        KeyCode::F8,
        KeyCode::F9,
        KeyCode::F10,
        KeyCode::F11,
        KeyCode::F12,
        KeyCode::F13,
        KeyCode::F14,
        KeyCode::F15,
        KeyCode::F16,
        KeyCode::F17,
        KeyCode::F18,
        KeyCode::F19,
        KeyCode::F20,
        KeyCode::F21,
        KeyCode::F22,
        KeyCode::F23,
        KeyCode::F24,
    ];

    /// Цифры под Shift на раскладке US, от 0 до 9.
    const SHIFTED_DIGITS: &str = ")!@#$%^&*(";

    /// Символы клавиш на раскладке US без Shift и с Shift.
    const SIGN_SYMBOLS: [(KeyName, char, char); 16] = [
        (KeyName::Comma, ',', '<'),
        (KeyName::Period, '.', '>'),
        (KeyName::Slash, '/', '?'),
        (KeyName::Semicolon, ';', ':'),
        (KeyName::Quote, '\'', '"'),
        (KeyName::BracketLeft, '[', '{'),
        (KeyName::BracketRight, ']', '}'),
        (KeyName::Backslash, '\\', '|'),
        (KeyName::Minus, '-', '_'),
        (KeyName::Equal, '=', '+'),
        (KeyName::Backquote, '`', '~'),
        (KeyName::NumAdd, '+', '+'),
        (KeyName::NumSubtract, '-', '-'),
        (KeyName::NumMultiply, '*', '*'),
        (KeyName::NumDivide, '/', '/'),
        (KeyName::NumDecimal, '.', '.'),
    ];

    /// Русские буквы на клавишах A-Z.
    const RUSSIAN_LETTERS: [char; 26] = [
        'ф', 'и', 'с', 'в', 'у', 'а', 'п', 'р', 'ш', 'о', 'л', 'д', 'ь', 'т', 'щ', 'з', 'й', 'к',
        'ы', 'е', 'г', 'м', 'ц', 'ч', 'н', 'я',
    ];

    /// Клавиши символов, на которых в русской раскладке стоят буквы и точка.
    const RUSSIAN_SIGNS: [(char, KeyCode); 8] = [
        ('б', KeyCode::Comma),
        ('ю', KeyCode::Period),
        ('.', KeyCode::Slash),
        ('ж', KeyCode::Semicolon),
        ('э', KeyCode::Quote),
        ('х', KeyCode::BracketLeft),
        ('ъ', KeyCode::BracketRight),
        ('ё', KeyCode::Backquote),
    ];

    /// Код именованной клавиши и текст, который даёт её нажатие.
    fn named(key: NamedKey) -> (KeyCode, Option<&'static str>) {
        match key {
            NamedKey::Enter => (KeyCode::Enter, Some("\r")),
            NamedKey::Tab => (KeyCode::Tab, Some("\t")),
            NamedKey::Escape => (KeyCode::Escape, Some("\u{1b}")),
            NamedKey::Backspace => (KeyCode::Backspace, Some("\u{8}")),
            NamedKey::Delete => (KeyCode::Delete, Some("\u{7f}")),
            NamedKey::Insert => (KeyCode::Insert, None),
            NamedKey::Home => (KeyCode::Home, None),
            NamedKey::End => (KeyCode::End, None),
            NamedKey::PageUp => (KeyCode::PageUp, None),
            NamedKey::PageDown => (KeyCode::PageDown, None),
            NamedKey::ArrowLeft => (KeyCode::ArrowLeft, None),
            NamedKey::ArrowRight => (KeyCode::ArrowRight, None),
            NamedKey::ArrowUp => (KeyCode::ArrowUp, None),
            NamedKey::ArrowDown => (KeyCode::ArrowDown, None),
            NamedKey::Space => (KeyCode::Space, Some(" ")),
            other => panic!("{other:?} не в таблице нажатий"),
        }
    }

    /// Нажатие клавиши `code`, которая даёт символ `symbol`. Shift в символе уже учтён, а с Ctrl
    /// буква даёт управляющий символ, как в xkb.
    fn char_press(symbol: char, code: KeyCode, mods: Mods) -> KeyPress {
        let text = match symbol.is_ascii_alphabetic() && mods.has(Mods::CTRL) {
            true => char::from(symbol.to_ascii_uppercase() as u8 & 0x1f).to_string(),
            false => symbol.to_string(),
        };
        KeyPress {
            logical: Key::Character(symbol.to_string().into()),
            physical: PhysicalKey::Code(code),
            text: Some(text.into()),
            repeat: false,
            mods,
        }
    }

    /// Знак `symbol`, набранный клавишей, которой нет на раскладке US: сочетания у неё нет.
    pub fn unnamed(symbol: char) -> KeyPress {
        char_press(symbol, KeyCode::IntlRo, Mods::NONE)
    }

    /// Нажатие сочетания `shortcut` на раскладке US (цифровой блок - с NumLock).
    pub fn of(shortcut: Shortcut) -> KeyPress {
        let mods = shortcut.mods;
        let shift = mods.has(Mods::SHIFT);
        let letter_char = |letter: u8| match shift {
            true => char::from(letter),
            false => char::from(letter.to_ascii_lowercase()),
        };
        match shortcut.key {
            KeyName::Letter(letter) => char_press(
                letter_char(letter),
                LETTERS[usize::from(letter - b'A')],
                mods,
            ),
            KeyName::Digit(digit) => {
                let symbol = match shift {
                    true => SHIFTED_DIGITS.as_bytes()[usize::from(digit)].into(),
                    false => char::from(b'0' + digit),
                };
                char_press(symbol, DIGITS[usize::from(digit)], mods)
            }
            KeyName::Num(digit) => {
                char_press(char::from(b'0' + digit), PAD[usize::from(digit)], mods)
            }
            KeyName::F(number) => KeyPress {
                logical: Key::Named(FUNCTIONS[usize::from(number - 1)]),
                physical: PhysicalKey::Code(F_PLACES[usize::from(number - 1)]),
                text: None,
                repeat: false,
                mods,
            },
            key => {
                if let Some((name, _)) = NAMED.iter().find(|(_, name)| *name == key) {
                    let (code, text) = named(*name);
                    return KeyPress {
                        logical: Key::Named(*name),
                        physical: PhysicalKey::Code(code),
                        text: text.map(Into::into),
                        repeat: false,
                        mods,
                    };
                }
                let (_, unshifted_symbol, shifted_symbol) = SIGN_SYMBOLS
                    .into_iter()
                    .find(|(key_name, _, _)| *key_name == key)
                    .expect("знак есть в таблице");
                let (code, _) = SIGNS.iter().find(|(_, key_name)| *key_name == key).unwrap();
                char_press(
                    if shift {
                        shifted_symbol
                    } else {
                        unshifted_symbol
                    },
                    *code,
                    mods,
                )
            }
        }
    }

    /// Набор строки `text` одним нажатием, как при вводе через метод ввода.
    pub fn text(text: &str) -> KeyPress {
        KeyPress {
            logical: Key::Character(text.into()),
            physical: PhysicalKey::Code(KeyCode::KeyA),
            text: Some(text.into()),
            repeat: false,
            mods: Mods::NONE,
        }
    }

    /// Нажатие неопознанной клавиши, у которой нет сочетания.
    pub fn unknown() -> KeyPress {
        KeyPress {
            logical: Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
            physical: PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
            text: None,
            repeat: false,
            mods: Mods::NONE,
        }
    }

    /// Нажат один Ctrl.
    pub fn modifier() -> KeyPress {
        KeyPress {
            logical: Key::Named(NamedKey::Control),
            physical: PhysicalKey::Code(KeyCode::ControlLeft),
            text: None,
            repeat: false,
            mods: Mods::NONE,
        }
    }

    /// Нажатие по записи сочетания на раскладке US, например `"Ctrl+D"`, `"Shift+Enter"`, `"F3"`.
    pub fn pressed(shortcut: &str) -> KeyPress {
        let shortcuts =
            crate::keymap::parse(shortcut).unwrap_or_else(|piece| panic!("не сочетание: {piece}"));

        of(shortcuts[0])
    }

    /// Нажатие на русской раскладке: имена модификаторов, а последним - символ клавиши (`"Ctrl+С"`,
    /// `"Alt+О"`, `"Ctrl+Б"`). Регистр результата зависит от Shift в записи, а не от регистра
    /// символа.
    pub fn pressed_ru(shortcut: &str) -> KeyPress {
        let (modifier_names, char) = shortcut.rsplit_once('+').unwrap_or(("", shortcut));
        let mut mods = Mods::NONE;
        for part in modifier_names.split('+').filter(|part| !part.is_empty()) {
            let (modifier, _) = (Mods::NAMES.iter())
                .find(|(_, name)| name.eq_ignore_ascii_case(part))
                .unwrap_or_else(|| panic!("не модификатор: {part}"));
            mods = mods.with(*modifier);
        }
        let char = char.to_lowercase().chars().next().expect("символ клавиши");
        let code = match RUSSIAN_LETTERS.iter().position(|letter| *letter == char) {
            Some(index) => LETTERS[index],
            None => RUSSIAN_SIGNS
                .iter()
                .find(|(letter, _)| *letter == char)
                .map(|(_, code)| *code)
                .unwrap_or_else(|| panic!("нет на русской раскладке: {char}")),
        };
        let symbol = match mods.has(Mods::SHIFT) {
            true => char.to_uppercase().next().unwrap(),
            false => char,
        };
        let mut pressed = char_press(symbol, code, mods);
        // Управляющий символ xkb даёт только латиница.
        pressed.text = Some(symbol.to_string().into());

        pressed
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn presses_give_their_strokes_on_both_layouts() {
            for key in KeyName::all() {
                for mods in [Mods::NONE, Mods::CTRL.with(Mods::SHIFT), Mods::ALT] {
                    let shortcut = Shortcut::new(mods, key);
                    assert_eq!(of(shortcut).shortcut(), Some(shortcut), "{shortcut}");
                }
            }
            assert_eq!(
                pressed_ru("Ctrl+С").shortcut(),
                pressed("Ctrl+C").shortcut()
            );
            assert_eq!(
                pressed_ru("Ctrl+Б").shortcut(),
                pressed("Ctrl+Comma").shortcut()
            );
            assert_eq!(
                pressed_ru("Alt+Shift+о").logical,
                Key::Character("О".into())
            );
            assert_eq!(pressed("Ctrl+D").text.as_deref(), Some("\u{4}"));
            assert_eq!(pressed("Shift+2").logical, Key::Character("@".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(logical: Key, code: KeyCode, mods: Mods) -> KeyPress {
        KeyPress {
            logical,
            physical: PhysicalKey::Code(code),
            text: None,
            repeat: false,
            mods,
        }
    }

    fn shortcut(text: &str, code: KeyCode) -> Option<Shortcut> {
        pressed(Key::Character(text.into()), code, Mods::CTRL).shortcut()
    }

    fn ctrl(key: KeyName) -> Option<Shortcut> {
        Some(Shortcut::new(Mods::CTRL, key))
    }

    #[test]
    fn strokes_follow_latin_layouts_and_fall_back_to_the_key_place() {
        assert_eq!(shortcut("s", KeyCode::KeyS), ctrl(KeyName::Letter(b'S')));
        assert_eq!(shortcut("Z", KeyCode::KeyZ), ctrl(KeyName::Letter(b'Z')));
        // На AZERTY буква Z стоит на месте W, а цифры набираются с Shift.
        assert_eq!(shortcut("z", KeyCode::KeyW), ctrl(KeyName::Letter(b'Z')));
        assert_eq!(shortcut("&", KeyCode::Digit1), ctrl(KeyName::Digit(1)));
        // Каждая русская буква даёт сочетание по месту своей клавиши.
        let russian = "фисвуапршолдьтщзйкыегмцчня";
        for (index, char) in russian.chars().enumerate() {
            assert_eq!(
                shortcut(&char.to_string(), LETTERS[index]),
                ctrl(KeyName::Letter(b'A' + index as u8)),
                "{char}"
            );
        }
        // Русская "б" стоит на месте запятой и даёт Ctrl+,; немецкая "ö" - на месте ";" и даёт
        // Ctrl+;.
        assert_eq!(shortcut("б", KeyCode::Comma), ctrl(KeyName::Comma));
        assert_eq!(shortcut("ö", KeyCode::Semicolon), ctrl(KeyName::Semicolon));
        // На Dvorak клавиша с запятой стоит на месте W: это Ctrl+запятая, а не Ctrl+W.
        assert_eq!(shortcut(",", KeyCode::KeyW), ctrl(KeyName::Comma));
        assert_eq!(shortcut(";", KeyCode::KeyZ), ctrl(KeyName::Semicolon));
        // Знаки русской раскладки стоят на местах знаков и означают их: точка - Ctrl+/.
        assert_eq!(shortcut(".", KeyCode::Slash), ctrl(KeyName::Slash));
        // Цифровой блок с NumLock даёт свои клавиши, без NumLock - стрелки; его Enter - обычный
        // Enter.
        assert_eq!(shortcut("1", KeyCode::Numpad1), ctrl(KeyName::Num(1)));
        assert_eq!(shortcut("+", KeyCode::NumpadAdd), ctrl(KeyName::NumAdd));
        let left = Key::Named(NamedKey::ArrowLeft);
        assert_eq!(
            pressed(left, KeyCode::Numpad4, Mods::NONE).shortcut(),
            Some(Shortcut::new(Mods::NONE, KeyName::Left))
        );
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(
            pressed(enter, KeyCode::NumpadEnter, Mods::CTRL).shortcut(),
            ctrl(KeyName::Enter)
        );
        let f12 = Key::Named(NamedKey::F12);
        assert_eq!(
            pressed(f12, KeyCode::F12, Mods::SHIFT).shortcut(),
            Some(Shortcut::new(Mods::SHIFT, KeyName::F(12)))
        );
        // У одних модификаторов, неопознанной клавиши и клавиши вне таблицы сочетания нет.
        let shift = Key::Named(NamedKey::Shift);
        assert_eq!(
            pressed(shift, KeyCode::ShiftLeft, Mods::SHIFT).shortcut(),
            None
        );
        let unknown = Key::Unidentified(winit::keyboard::NativeKey::Unidentified);
        assert_eq!(pressed(unknown, KeyCode::KeyA, Mods::CTRL).shortcut(), None);
        assert_eq!(
            shortcut("x", KeyCode::IntlBackslash),
            ctrl(KeyName::Letter(b'X'))
        );
        assert_eq!(shortcut("<", KeyCode::IntlBackslash), None);
    }
}
