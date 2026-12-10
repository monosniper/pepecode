//! Нажатие без `KeyEvent` и его сочетание; модификаторы жестов мыши.

use pepe_ui::keys::{KeyName, Mods, Stroke};
use winit::{
    event::KeyEvent,
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey, SmolStr},
};

/// Нажатие клавиши: всё, что о нём нужно раскладке и набору текста.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pressed {
    pub(crate) logical: Key,
    pub(crate) physical: PhysicalKey,
    /// Набранный текст.
    pub(crate) text: Option<SmolStr>,
    /// Автоповтор зажатой клавиши.
    pub(crate) repeat: bool,
    pub(crate) mods: Mods,
}

/// Модификаторы окна как модификаторы сочетания.
pub(crate) fn mods(state: ModifiersState) -> Mods {
    let pairs = [
        (state.control_key(), Mods::CTRL),
        (state.alt_key(), Mods::ALT),
        (state.shift_key(), Mods::SHIFT),
        (state.super_key(), Mods::SUPER),
    ];

    pairs
        .into_iter()
        .filter(|(held, _)| *held)
        .fold(Mods::NONE, |all, (_, mods)| all.with(mods))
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

/// Знаки по месту на раскладке US.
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

impl Pressed {
    pub(crate) fn new(event: &KeyEvent, state: ModifiersState) -> Pressed {
        Pressed {
            logical: event.logical_key.clone(),
            physical: event.physical_key,
            text: event.text.clone(),
            repeat: event.repeat,
            mods: mods(state),
        }
    }

    /// Нажат только модификатор: сочетание ещё не набрано.
    pub(crate) fn is_modifier(&self) -> bool {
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

    /// Сочетание нажатия: именованная клавиша - по имени (цифровой блок без NumLock остаётся
    /// стрелками), латинская буква - по символу (AZERTY, Dvorak), прочее - по месту на
    /// раскладке US (кириллица, цифры, знаки, цифровой блок). Одни модификаторы и неопознанная
    /// клавиша - `None`.
    pub(crate) fn stroke(&self) -> Option<Stroke> {
        let key = match &self.logical {
            Key::Named(named) => NAMED
                .iter()
                .find(|(known, _)| known == named)
                .map(|(_, key)| *key)
                .or_else(|| {
                    let at = FUNCTIONS.iter().position(|function| function == named)?;
                    Some(KeyName::F(at as u8 + 1))
                })?,
            Key::Character(text) if text.len() == 1 && text.as_bytes()[0].is_ascii_alphabetic() => {
                KeyName::Letter(text.as_bytes()[0].to_ascii_uppercase())
            }
            Key::Character(_) => by_place(self.physical)?,
            _ => return None,
        };

        Some(Stroke::new(self.mods, key))
    }
}

/// Клавиша по месту на раскладке US.
fn by_place(physical: PhysicalKey) -> Option<KeyName> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    let at = |places: &[KeyCode]| places.iter().position(|place| *place == code);
    if let Some(at) = at(&LETTERS) {
        return Some(KeyName::Letter(b'A' + at as u8));
    }
    if let Some(at) = at(&DIGITS) {
        return Some(KeyName::Digit(at as u8));
    }
    if let Some(at) = at(&PAD) {
        return Some(KeyName::Num(at as u8));
    }

    SIGNS
        .iter()
        .find(|(place, _)| *place == code)
        .map(|(_, key)| *key)
}

/// Жест мыши с модификатором; не перенастраивается.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Gesture {
    /// Ctrl+щелчок по имени - переход.
    Jump,
    /// Alt+щелчок - ещё один курсор.
    AddCaret,
    /// Shift+щелчок - выделение до места.
    Extend,
    /// Ctrl+колесо - размер кода.
    CodeSize,
    /// Shift+колесо - прокрутка вбок.
    Sideways,
    /// Ctrl+перетаскивание в дереве - копия.
    TreeCopy,
    /// Ctrl+щелчок в дереве - отметка строки.
    TreeMark,
    /// Shift+щелчок в дереве - отметка диапазона.
    TreeRange,
    /// Shift+выбор в списке - в соседней панели.
    Aside,
    /// Зажатый Ctrl - имя под указателем ссылкой.
    Link,
}

impl Gesture {
    pub(crate) const fn mods(self) -> Mods {
        match self {
            Gesture::Jump
            | Gesture::CodeSize
            | Gesture::TreeCopy
            | Gesture::TreeMark
            | Gesture::Link => Mods::CTRL,
            Gesture::AddCaret => Mods::ALT,
            Gesture::Extend | Gesture::Sideways | Gesture::TreeRange | Gesture::Aside => {
                Mods::SHIFT
            }
        }
    }

    /// Зажаты ли модификаторы жеста.
    pub(crate) fn held(self, mods: Mods) -> bool {
        mods.has(self.mods())
    }
}

/// Нажатия для тестов: `pressed("Ctrl+D")` на раскладке US, `pressed_ru("Ctrl+С")` на русской.
#[cfg(test)]
pub(crate) mod press {
    use pepe_ui::keys::{KeyName, Mods, Stroke};
    use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

    use super::{DIGITS, FUNCTIONS, LETTERS, NAMED, PAD, Pressed, SIGNS};

    /// Клавиши F1-F24 по месту.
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

    /// Знаки раскладки US: без Shift и с Shift.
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

    /// Русская раскладка: буквы по местам A-Z.
    const RUSSIAN_LETTERS: [char; 26] = [
        'ф', 'и', 'с', 'в', 'у', 'а', 'п', 'р', 'ш', 'о', 'л', 'д', 'ь', 'т', 'щ', 'з', 'й', 'к',
        'ы', 'е', 'г', 'м', 'ц', 'ч', 'н', 'я',
    ];

    /// Русская раскладка: знаковые клавиши с буквами и точкой.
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

    /// Именованные клавиши по месту и текст, который даёт нажатие.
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

    /// Нажатие символа `symbol` на месте `code`: Shift уже учтён в символе, с Ctrl буква даёт
    /// управляющий знак, как в xkb.
    fn typed(symbol: char, code: KeyCode, mods: Mods) -> Pressed {
        let text = match symbol.is_ascii_alphabetic() && mods.has(Mods::CTRL) {
            true => char::from(symbol.to_ascii_uppercase() as u8 & 0x1f).to_string(),
            false => symbol.to_string(),
        };
        Pressed {
            logical: Key::Character(symbol.to_string().into()),
            physical: PhysicalKey::Code(code),
            text: Some(text.into()),
            repeat: false,
            mods,
        }
    }

    /// Нажатие сочетания `stroke` на раскладке US (цифровой блок - с NumLock).
    pub(crate) fn of(stroke: Stroke) -> Pressed {
        let mods = stroke.mods;
        let shift = mods.has(Mods::SHIFT);
        let case = |letter: u8| match shift {
            true => char::from(letter),
            false => char::from(letter.to_ascii_lowercase()),
        };
        match stroke.key {
            KeyName::Letter(letter) => {
                typed(case(letter), LETTERS[usize::from(letter - b'A')], mods)
            }
            KeyName::Digit(digit) => {
                let symbol = match shift {
                    true => SHIFTED_DIGITS.as_bytes()[usize::from(digit)].into(),
                    false => char::from(b'0' + digit),
                };
                typed(symbol, DIGITS[usize::from(digit)], mods)
            }
            KeyName::Num(digit) => typed(char::from(b'0' + digit), PAD[usize::from(digit)], mods),
            KeyName::F(number) => Pressed {
                logical: Key::Named(FUNCTIONS[usize::from(number - 1)]),
                physical: PhysicalKey::Code(F_PLACES[usize::from(number - 1)]),
                text: None,
                repeat: false,
                mods,
            },
            key => {
                if let Some((name, _)) = NAMED.iter().find(|(_, name)| *name == key) {
                    let (code, text) = named(*name);
                    return Pressed {
                        logical: Key::Named(*name),
                        physical: PhysicalKey::Code(code),
                        text: text.map(Into::into),
                        repeat: false,
                        mods,
                    };
                }
                let (_, plain, shifted) = SIGN_SYMBOLS
                    .into_iter()
                    .find(|(sign, _, _)| *sign == key)
                    .expect("знак есть в таблице");
                let (code, _) = SIGNS.iter().find(|(_, sign)| *sign == key).unwrap();
                typed(if shift { shifted } else { plain }, *code, mods)
            }
        }
    }

    /// Нажатие по записи сочетания на раскладке US: `"Ctrl+D"`, `"Shift+Enter"`, `"F3"`.
    pub(crate) fn pressed(stroke: &str) -> Pressed {
        let strokes =
            crate::keymap::parse(stroke).unwrap_or_else(|piece| panic!("не сочетание: {piece}"));

        of(strokes[0])
    }

    /// Нажатие на русской раскладке: модификаторы по имени, последним - символ клавиши
    /// (`"Ctrl+С"`, `"Alt+О"`, `"Ctrl+Б"`). Регистр символа задаёт Shift в записи, а не он сам.
    pub(crate) fn pressed_ru(stroke: &str) -> Pressed {
        let (head, sign) = stroke.rsplit_once('+').unwrap_or(("", stroke));
        let mut mods = Mods::NONE;
        for part in head.split('+').filter(|part| !part.is_empty()) {
            let (named, _) = (Mods::NAMES.iter())
                .find(|(_, name)| name.eq_ignore_ascii_case(part))
                .unwrap_or_else(|| panic!("не модификатор: {part}"));
            mods = mods.with(*named);
        }
        let sign = sign.to_lowercase().chars().next().expect("символ клавиши");
        let code = match RUSSIAN_LETTERS.iter().position(|letter| *letter == sign) {
            Some(at) => LETTERS[at],
            None => RUSSIAN_SIGNS
                .iter()
                .find(|(letter, _)| *letter == sign)
                .map(|(_, code)| *code)
                .unwrap_or_else(|| panic!("нет на русской раскладке: {sign}")),
        };
        let symbol = match mods.has(Mods::SHIFT) {
            true => sign.to_uppercase().next().unwrap(),
            false => sign,
        };
        let mut pressed = typed(symbol, code, mods);
        // Управляющий знак xkb даёт только латиница.
        pressed.text = Some(symbol.to_string().into());

        pressed
    }

    mod tests {
        use super::*;

        #[test]
        fn presses_give_their_strokes_on_both_layouts() {
            for key in KeyName::all() {
                for mods in [Mods::NONE, Mods::CTRL.with(Mods::SHIFT), Mods::ALT] {
                    let stroke = Stroke::new(mods, key);
                    assert_eq!(of(stroke).stroke(), Some(stroke), "{stroke}");
                }
            }
            assert_eq!(pressed_ru("Ctrl+С").stroke(), pressed("Ctrl+C").stroke());
            assert_eq!(
                pressed_ru("Ctrl+Б").stroke(),
                pressed("Ctrl+Comma").stroke()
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

    fn pressed(logical: Key, code: KeyCode, mods: Mods) -> Pressed {
        Pressed {
            logical,
            physical: PhysicalKey::Code(code),
            text: None,
            repeat: false,
            mods,
        }
    }

    fn stroke(text: &str, code: KeyCode) -> Option<Stroke> {
        pressed(Key::Character(text.into()), code, Mods::CTRL).stroke()
    }

    fn ctrl(key: KeyName) -> Option<Stroke> {
        Some(Stroke::new(Mods::CTRL, key))
    }

    #[test]
    fn strokes_follow_latin_layouts_and_fall_back_to_the_key_place() {
        assert_eq!(stroke("s", KeyCode::KeyS), ctrl(KeyName::Letter(b'S')));
        assert_eq!(stroke("Z", KeyCode::KeyZ), ctrl(KeyName::Letter(b'Z')));
        // AZERTY: буква Z на месте W, цифры под Shift.
        assert_eq!(stroke("z", KeyCode::KeyW), ctrl(KeyName::Letter(b'Z')));
        assert_eq!(stroke("&", KeyCode::Digit1), ctrl(KeyName::Digit(1)));
        // Вся русская раскладка: каждая буква - по месту своей клавиши.
        let russian = "фисвуапршолдьтщзйкыегмцчня";
        for (at, sign) in russian.chars().enumerate() {
            assert_eq!(
                stroke(&sign.to_string(), LETTERS[at]),
                ctrl(KeyName::Letter(b'A' + at as u8)),
                "{sign}"
            );
        }
        // Русская "б" на месте запятой - Ctrl+,; немецкая "ö" на месте ";" - Ctrl+;.
        assert_eq!(stroke("б", KeyCode::Comma), ctrl(KeyName::Comma));
        assert_eq!(stroke("ö", KeyCode::Semicolon), ctrl(KeyName::Semicolon));
        // Dvorak: знаки по месту QWERTY; клавиша с запятой стоит на месте W - это Ctrl+W.
        assert_eq!(stroke(",", KeyCode::KeyW), ctrl(KeyName::Letter(b'W')));
        assert_eq!(stroke(";", KeyCode::KeyZ), ctrl(KeyName::Letter(b'Z')));
        // Цифровой блок с NumLock - его клавиши, без NumLock - стрелки; Enter блока - Enter.
        assert_eq!(stroke("1", KeyCode::Numpad1), ctrl(KeyName::Num(1)));
        assert_eq!(stroke("+", KeyCode::NumpadAdd), ctrl(KeyName::NumAdd));
        let left = Key::Named(NamedKey::ArrowLeft);
        assert_eq!(
            pressed(left, KeyCode::Numpad4, Mods::NONE).stroke(),
            Some(Stroke::new(Mods::NONE, KeyName::Left))
        );
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(
            pressed(enter, KeyCode::NumpadEnter, Mods::CTRL).stroke(),
            ctrl(KeyName::Enter)
        );
        let f12 = Key::Named(NamedKey::F12);
        assert_eq!(
            pressed(f12, KeyCode::F12, Mods::SHIFT).stroke(),
            Some(Stroke::new(Mods::SHIFT, KeyName::F(12)))
        );
        // Одни модификаторы, неопознанная клавиша и клавиша вне таблицы - не сочетание.
        let shift = Key::Named(NamedKey::Shift);
        assert_eq!(
            pressed(shift, KeyCode::ShiftLeft, Mods::SHIFT).stroke(),
            None
        );
        let unknown = Key::Unidentified(winit::keyboard::NativeKey::Unidentified);
        assert_eq!(pressed(unknown, KeyCode::KeyA, Mods::CTRL).stroke(), None);
        assert_eq!(
            stroke("x", KeyCode::IntlBackslash),
            ctrl(KeyName::Letter(b'X'))
        );
        assert_eq!(stroke("<", KeyCode::IntlBackslash), None);
    }

    #[test]
    fn window_modifiers_become_stroke_modifiers() {
        let state = ModifiersState::CONTROL | ModifiersState::SHIFT;
        assert_eq!(mods(state), Mods::CTRL.with(Mods::SHIFT));
        assert!(Gesture::Jump.held(mods(state)));
        assert!(!Gesture::AddCaret.held(mods(state)));
    }
}
