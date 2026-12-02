/// Цвета интерфейса в формате 0x00RRGGBB: всё, что отличает одну тему от другой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Фон текста.
    pub background: u32,
    /// Фон панели файлов, вкладок и строки статуса.
    pub chrome: u32,
    pub text: u32,
    /// Номера строк, строка статуса, неактивные вкладки.
    pub dim: u32,
    pub cursor: u32,
    /// Выделение текста и выбранная строка списка.
    pub selection: u32,
    /// Строка дерева с показанным файлом.
    pub shown: u32,
    /// Ползунок полосы прокрутки.
    pub thumb: u32,
    /// Вхождения поиска в тексте.
    pub found: u32,
}

impl Theme {
    pub const DARK: Self = Self {
        background: 0x0f1216,
        chrome: 0x0b0d10,
        text: 0xc5cbd3,
        dim: 0x7d8794,
        cursor: 0xffb454,
        selection: 0x26374d,
        shown: 0x1a222c,
        thumb: 0x7d8794,
        found: 0x4d4420,
    };
    const LIGHT: Self = Self {
        background: 0xfbfbfa,
        chrome: 0xeeeeec,
        text: 0x24292f,
        dim: 0x7b8490,
        cursor: 0x0969da,
        selection: 0xb6d6fd,
        shown: 0xdfe3e8,
        thumb: 0x7b8490,
        found: 0xffe58f,
    };
    const MIDNIGHT: Self = Self {
        background: 0x0b1020,
        chrome: 0x070b17,
        text: 0xcdd6f4,
        dim: 0x6c7693,
        cursor: 0x89b4fa,
        selection: 0x28345a,
        shown: 0x161d33,
        thumb: 0x6c7693,
        found: 0x45401f,
    };
    const SAND: Self = Self {
        background: 0xf4ecd8,
        chrome: 0xe9dfc6,
        text: 0x4a3f2f,
        dim: 0x8c7d63,
        cursor: 0xb5651d,
        selection: 0xdcc9a0,
        shown: 0xe3d6b8,
        thumb: 0x8c7d63,
        found: 0xe8c96a,
    };
    const FOREST: Self = Self {
        background: 0x101a14,
        chrome: 0x0b130e,
        text: 0xc8d6c3,
        dim: 0x71836f,
        cursor: 0xa6e3a1,
        selection: 0x24402c,
        shown: 0x18261c,
        thumb: 0x71836f,
        found: 0x3f4a1c,
    };

    /// Встроенная тема по имени, каким её пишут в настройках.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "dark" => Self::DARK,
            "light" => Self::LIGHT,
            "midnight" => Self::MIDNIGHT,
            "sand" => Self::SAND,
            "forest" => Self::FOREST,
            _ => return None,
        })
    }

    /// Цвет по имени поля, для замены одного цвета темы в настройках.
    pub fn color(&mut self, name: &str) -> Option<&mut u32> {
        Some(match name {
            "background" => &mut self.background,
            "chrome" => &mut self.chrome,
            "text" => &mut self.text,
            "dim" => &mut self.dim,
            "cursor" => &mut self.cursor,
            "selection" => &mut self.selection,
            "shown" => &mut self.shown,
            "thumb" => &mut self.thumb,
            "found" => &mut self.found,
            _ => return None,
        })
    }
}
