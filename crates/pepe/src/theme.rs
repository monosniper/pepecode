/// Имена встроенных тем, какими их пишут в настройках.
pub const NAMES: [&str; 5] = ["dark", "light", "midnight", "sand", "forest"];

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
    /// Фон строк, изменённых в просматриваемой ветке или запросе на слияние.
    pub changed: u32,
    /// Цвета подсветки синтаксиса по классам, в порядке `Class`.
    pub syntax: [u32; 8],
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
        changed: 0x14291c,
        syntax: [
            0xff8f6b, 0xa5d17a, 0x5f6b7a, 0x6cb6ff, 0xe5c07b, 0xd4a8ff, 0x8fd0e8, 0xe06c75,
        ],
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
        changed: 0xdff5e1,
        syntax: [
            0xb3371f, 0x22722f, 0x6a737d, 0x0550ae, 0x8a5a00, 0x7a3fb0, 0x0b6e99, 0x116329,
        ],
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
        changed: 0x13283a,
        syntax: [
            0xf5a97f, 0xa6da95, 0x6c7693, 0x8aadf4, 0xeed49f, 0xc6a0f6, 0x91d7e3, 0xed8796,
        ],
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
        changed: 0xdfe8c0,
        syntax: [
            0xa3421c, 0x4f6b1f, 0x8c7d63, 0x1f5d8a, 0x8a5a00, 0x7b3f8a, 0x2a6f6f, 0x9c2f1c,
        ],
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
        changed: 0x1c3324,
        syntax: [
            0xe6b673, 0xa6e3a1, 0x5f7560, 0x7fc8d8, 0xe3d38a, 0xd8a6e3, 0x9fd8c8, 0xe69a8a,
        ],
    };

    /// Встроенная тема по имени из `NAMES`.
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
            "changed" => &mut self.changed,
            "keyword" => &mut self.syntax[0],
            "string" => &mut self.syntax[1],
            "comment" => &mut self.syntax[2],
            "function" => &mut self.syntax[3],
            "type" => &mut self.syntax[4],
            "constant" => &mut self.syntax[5],
            "property" => &mut self.syntax[6],
            "tag" => &mut self.syntax[7],
            _ => return None,
        })
    }
}
