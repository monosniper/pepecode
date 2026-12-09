//! Цвета интерфейса: встроенные темы и стили подсветки.

use crate::syntax::{SCOPES, TEXT};
use crate::text::{Text, t};

/// Стили подсветки поверх темы: имя в настройках и строки `вид = #rrggbb` (первая -
/// `# Подпись`). Пустой - цвета самой темы. Стили из тем Helix сводит `tools/helix-styles.py`.
pub const STYLES: [(&str, &str); 13] = [
    ("theme", ""),
    ("idea", include_str!("../styles/idea.conf")),
    ("darcula", include_str!("../styles/darcula.conf")),
    ("onedark", include_str!("../styles/onedark.conf")),
    ("monokai", include_str!("../styles/monokai.conf")),
    ("dracula", include_str!("../styles/dracula.conf")),
    ("nord", include_str!("../styles/nord.conf")),
    (
        "solarized_dark",
        include_str!("../styles/solarized_dark.conf"),
    ),
    ("gruvbox", include_str!("../styles/gruvbox.conf")),
    (
        "catppuccin_mocha",
        include_str!("../styles/catppuccin_mocha.conf"),
    ),
    ("tokyonight", include_str!("../styles/tokyonight.conf")),
    ("github_dark", include_str!("../styles/github_dark.conf")),
    ("github_light", include_str!("../styles/github_light.conf")),
];

/// Подпись стиля - первая строка его текста; у пустого - `Text::StyleOfTheme`.
pub fn label(style: &str) -> &str {
    if style.is_empty() {
        return t(Text::StyleOfTheme);
    }

    style
        .lines()
        .next()
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim()
}

/// Цвета видов подсветки из восьми цветов встроенной темы: вид берёт цвет своего базового
/// класса, а без него - цвет текста.
const fn spread(base: [u32; 8], text: u32) -> [u32; SCOPES.len()] {
    let mut colors = [text; SCOPES.len()];
    let mut index = 0;
    while index < SCOPES.len() {
        if SCOPES[index].1 != TEXT {
            colors[index] = base[SCOPES[index].1 as usize];
        }
        index += 1;
    }

    colors
}

/// Значение каждого вида подсветки по правилам `вид = значение`: правило самого длинного
/// совпадающего начала имени вида (`comment` - для `comment.line`), без правила - `default`.
const fn table(rules: &[(&str, u32)], default: u32) -> [u32; SCOPES.len()] {
    let mut values = [default; SCOPES.len()];
    let mut index = 0;
    while index < SCOPES.len() {
        let mut longest = 0;
        let mut rule = 0;
        while rule < rules.len() {
            let name = rules[rule].0.as_bytes();
            if name.len() > longest && covers(name, SCOPES[index].0.as_bytes()) {
                (longest, values[index]) = (name.len(), rules[rule].1);
            }
            rule += 1;
        }
        index += 1;
    }

    values
}

/// Начинается ли вид `scope` именем `name` до точки или до конца.
const fn covers(name: &[u8], scope: &[u8]) -> bool {
    if name.len() > scope.len() {
        return false;
    }
    let mut at = 0;
    while at < name.len() {
        if name[at] != scope[at] {
            return false;
        }
        at += 1;
    }

    name.len() == scope.len() || scope[name.len()] == b'.'
}

/// Цвет 0xRRGGBBAA поверх непрозрачного `base`: холст рисует только непрозрачным.
const fn over(base: u32, color: u32) -> u32 {
    let alpha = color & 0xff;
    let mut mixed = 0;
    let mut shift = 0;
    while shift < 24 {
        let under = (base >> shift) & 0xff;
        let top = (color >> (shift + 8)) & 0xff;
        mixed |= ((under * (255 - alpha) + top * alpha + 127) / 255) << shift;
        shift += 8;
    }

    mixed
}

/// Смесь непрозрачных цветов: `share` из 255 - доля `top`.
const fn mix(base: u32, top: u32, share: u32) -> u32 {
    over(base, (top << 8) | share)
}

/// Типы файлов со своим цветом значка, в порядке `Theme::files`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FileKind {
    Php,
    Script,
    Json,
    Markdown,
    Style,
    Markup,
    Rust,
    Config,
    Sql,
    Image,
    Archive,
    Shell,
}

/// Имена типов файлов в настройках: `color.file.<имя>`, в порядке `FileKind`.
const FILE_KINDS: [&str; 12] = [
    "php", "script", "json", "markdown", "style", "markup", "rust", "config", "sql", "image",
    "archive", "shell",
];

/// Начертание вида подсветки: прямое, курсив, полужирное.
pub(crate) const ROMAN: u8 = 0;
pub(crate) const ITALIC: u8 = 1;
pub(crate) const BOLD: u8 = 2;

/// Имена встроенных тем, какими их пишут в настройках.
pub const NAMES: [&str; 5] = ["dark", "light", "midnight", "sand", "forest"];

/// Цвета интерфейса в формате 0x00RRGGBB: всё, что отличает одну тему от другой. Имена - ключи
/// `color.<имя>` в настройках. Полупрозрачные токены дизайн-системы смешаны заранее: с фоном
/// острова, а `shown` и `picked` - с рамой, на которой лежит дерево.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Фон текста и островов (`bg-island`).
    pub background: u32,
    /// Рама окна: заголовок, дерево, вкладки, статус (`bg-frame`).
    pub chrome: u32,
    /// Поля ввода, код в подсказке (`bg-inset`).
    pub(crate) inset: u32,
    /// Всплывающие окошки и меню (`bg-raised`).
    pub(crate) raised: u32,
    pub text: u32,
    /// Вторичный текст: строка статуса, неактивные вкладки (`ink-muted`).
    pub(crate) muted: u32,
    /// Третичный текст: номера строк, сочетания, значки (`ink-faint`).
    pub dim: u32,
    pub(crate) disabled: u32,
    /// Разделители (`line-hair`).
    pub(crate) hair: u32,
    /// Кольцо окошек (`line-strong`).
    pub(crate) strong: u32,
    /// Рамка полей и кнопок (`line-control`).
    pub(crate) control: u32,
    /// Подложка под указателем (`fill-hover`).
    pub(crate) hover: u32,
    /// Нажатое и выбранное в переключателе, кнопка под указателем (`fill-active`).
    pub(crate) active: u32,
    /// Выбранная строка без фокуса, строка показанного файла (`fill-selected`).
    pub(crate) shown: u32,
    /// Фон строки курсора (`line-current`).
    pub(crate) current: u32,
    pub cursor: u32,
    /// Номер строки курсора, позиция в статусе (`snout-ink`).
    pub(crate) accent: u32,
    /// Выделение текста (`snout-selection`).
    pub(crate) selection: u32,
    /// Выбранная строка списка в фокусе (`snout-row`).
    pub(crate) picked: u32,
    /// Основная кнопка, под указателем и текст на ней.
    pub(crate) primary: u32,
    pub(crate) primary_hover: u32,
    pub(crate) on_primary: u32,
    /// Ползунок полосы прокрутки и он же под указателем.
    pub(crate) thumb: u32,
    pub(crate) thumb_hover: u32,
    /// Вхождения поиска и текущее вхождение.
    pub(crate) found: u32,
    pub(crate) found_current: u32,
    /// Добавленные строки и слова, удалённые строки и слова в просмотре ветки.
    pub(crate) changed: u32,
    pub(crate) changed_word: u32,
    pub(crate) removed: u32,
    pub(crate) removed_word: u32,
    /// Ошибки, предупреждения, успех, сведения и их подложки.
    pub(crate) error: u32,
    pub(crate) error_tint: u32,
    pub(crate) warning: u32,
    pub(crate) warning_tint: u32,
    pub(crate) success: u32,
    pub(crate) info: u32,
    pub(crate) info_tint: u32,
    /// Подложка колонки авторов у самого свежего и самого старого коммита файла: между ними
    /// цвет идёт по давности правки.
    pub(crate) blame_new: u32,
    pub(crate) blame_old: u32,
    /// Состояния файла в git.
    pub(crate) added: u32,
    pub(crate) modified: u32,
    pub(crate) deleted: u32,
    pub(crate) untracked: u32,
    pub(crate) conflict: u32,
    /// Имя вкладки файла не из проекта: вне каталога проекта или в чужой библиотеке.
    pub(crate) foreign: u32,
    /// Значки типов файлов, в порядке `FileKind`: оттенки темы, приглушённые к `dim`.
    pub(crate) files: [u32; FILE_KINDS.len()],
    /// Цвета видов подсветки, в порядке `syntax::SCOPES`.
    pub syntax: [u32; SCOPES.len()],
    /// Начертания видов подсветки, в том же порядке.
    pub(crate) slant: [u8; SCOPES.len()],
}

impl Theme {
    /// Графит: токены дизайн-системы.
    pub const DARK: Self = {
        const BG: u32 = 0x1d1b18;
        const FRAME: u32 = 0x0e0c09;
        Self {
            background: 0x1d1b18,
            chrome: 0x0e0c09,
            inset: 0x181613,
            raised: 0x282523,
            text: 0xece9e5,
            muted: 0xb8b5b1,
            dim: 0x908d89,
            disabled: 0x63605d,
            hair: over(BG, 0xece9e517),
            strong: over(BG, 0xece9e526),
            control: 0x73706d,
            hover: over(BG, 0xece9e50d),
            active: over(BG, 0xece9e529),
            shown: over(FRAME, 0xece9e51c),
            current: over(BG, 0xece9e509),
            cursor: 0xfcaccb,
            accent: 0xfcaccb,
            selection: over(BG, 0xfcaccb3d),
            picked: over(FRAME, 0xfcaccb29),
            primary: 0xb8b5b1,
            primary_hover: 0xece9e5,
            on_primary: 0x0e0c09,
            thumb: over(BG, 0xece9e529),
            thumb_hover: over(BG, 0xece9e547),
            found: over(BG, 0xf5b75b38),
            found_current: over(BG, 0xf5b75b5c),
            changed: over(BG, 0x8dca801f),
            changed_word: over(BG, 0x8dca8047),
            removed: over(BG, 0xf07f771f),
            removed_word: over(BG, 0xf07f7747),
            error: 0xfa706a,
            error_tint: over(BG, 0xfa706a21),
            warning: 0xf5b75b,
            warning_tint: over(BG, 0xf5b75b21),
            success: 0x8dca80,
            info: 0x87bafd,
            info_tint: over(BG, 0x87bafd21),
            blame_new: over(BG, 0x87bafd33),
            blame_old: BG,
            added: 0x8dca80,
            modified: 0x85b4f0,
            deleted: 0xf07f77,
            untracked: 0xcdc072,
            conflict: 0xb48df4,
            foreign: 0xe8825a,
            files: [0; FILE_KINDS.len()],
            syntax: table(
                &[
                    ("keyword", 0xb8b5b1),
                    ("variable.builtin", 0xb8b5b1),
                    ("function", 0xebc88e),
                    ("constructor", 0xebc88e),
                    ("type", 0x91c5ea),
                    ("namespace", 0x95b6ce),
                    ("variable.other.member", 0xdcc8a6),
                    ("constant", 0xc1b3ef),
                    ("string", 0xa6ca93),
                    ("constant.character.escape", 0xd0e37d),
                    ("comment", 0x978f86),
                    ("punctuation", 0x9e9b97),
                    ("operator", 0xbfbcb8),
                    ("tag", 0xebc88e),
                    ("attribute", 0xebc88e),
                    ("label", 0xdcc8a6),
                    ("markup.heading", 0xece9e5),
                    ("markup.heading.marker", 0xebc88e),
                    ("markup.link", 0x91c5ea),
                    ("markup.bold", 0x91c5ea),
                    ("markup.italic", 0x91c5ea),
                    ("markup.raw", 0xa6ca93),
                    ("diff.plus", 0x8dca80),
                    ("diff.minus", 0xf07f77),
                    ("diff.delta", 0x85b4f0),
                ],
                0xece9e5,
            ),
            slant: {
                let slants = table(
                    &[
                        ("comment", ITALIC as u32),
                        ("variable.parameter", ITALIC as u32),
                        ("markup.italic", ITALIC as u32),
                        ("markup.heading", BOLD as u32),
                        ("markup.bold", BOLD as u32),
                    ],
                    ROMAN as u32,
                );
                let mut slant = [ROMAN; SCOPES.len()];
                let mut index = 0;
                while index < SCOPES.len() {
                    slant[index] = slants[index] as u8;
                    index += 1;
                }
                slant
            },
        }
        .with_files()
    };
    const LIGHT: Self = {
        const BG: u32 = 0xfbfbfa;
        Self {
            background: 0xfbfbfa,
            chrome: 0xeeeeec,
            text: 0x24292f,
            dim: 0x7b8490,
            cursor: 0x0969da,
            selection: 0xb6d6fd,
            shown: 0xdfe3e8,
            thumb: over(BG, 0x7b84906e),
            found: 0xffe58f,
            changed: 0xdff5e1,
            inset: 0xefedea,
            raised: 0xfffffb,
            muted: 0x494745,
            disabled: 0x9a9895,
            hair: over(BG, 0x1d1b191a),
            strong: over(BG, 0x1d1b1929),
            control: 0x84827f,
            hover: over(BG, 0x1d1b190d),
            active: over(BG, 0x1d1b192e),
            current: over(BG, 0x1d1b1908),
            accent: 0x0969da,
            picked: 0xb6d6fd,
            primary: 0x1d1b19,
            primary_hover: 0x33312f,
            on_primary: 0xf6f4f1,
            thumb_hover: over(BG, 0x1d1b1957),
            found_current: over(BG, 0x94530080),
            changed_word: over(BG, 0x25720c42),
            removed: over(BG, 0xb631321a),
            removed_word: over(BG, 0xb6313238),
            error: 0xc21725,
            error_tint: over(BG, 0xc2172516),
            warning: 0x945300,
            warning_tint: over(BG, 0x94530016),
            success: 0x25720c,
            info: 0x1863b7,
            info_tint: over(BG, 0x1863b716),
            blame_new: over(BG, 0x1863b724),
            blame_old: BG,
            added: 0x25720c,
            modified: 0x2163b1,
            deleted: 0xb63132,
            untracked: 0x736200,
            conflict: 0x7541b8,
            foreign: 0xb4532a,
            files: [0; FILE_KINDS.len()],
            syntax: spread(
                [
                    0xb3371f, 0x22722f, 0x6a737d, 0x0550ae, 0x8a5a00, 0x7a3fb0, 0x0b6e99, 0x116329,
                ],
                0x24292f,
            ),
            slant: [ROMAN; SCOPES.len()],
        }
        .with_files()
    };
    const MIDNIGHT: Self = {
        const BG: u32 = 0x0b1020;
        Self {
            background: 0x0b1020,
            chrome: 0x070b17,
            text: 0xcdd6f4,
            dim: 0x6c7693,
            cursor: 0x89b4fa,
            selection: 0x28345a,
            shown: 0x161d33,
            thumb: over(BG, 0x6c76936e),
            found: 0x45401f,
            changed: 0x13283a,
            inset: 0x0e0c0b,
            raised: 0x1d1b1a,
            muted: 0xacaaa8,
            disabled: 0x575553,
            hair: over(BG, 0xe7e4e217),
            strong: over(BG, 0xe7e4e226),
            control: 0x6a6765,
            hover: over(BG, 0xe7e4e20d),
            active: over(BG, 0xe7e4e229),
            current: over(BG, 0xe7e4e209),
            accent: 0x89b4fa,
            picked: 0x28345a,
            primary: 0xacaaa8,
            primary_hover: 0xe7e4e2,
            on_primary: 0x000000,
            thumb_hover: over(BG, 0xe7e4e247),
            found_current: over(BG, 0xe1b16e5c),
            changed_word: over(BG, 0x8ebd8447),
            removed: over(BG, 0xd780791f),
            removed_word: over(BG, 0xd7807947),
            error: 0xde756e,
            error_tint: over(BG, 0xde756e21),
            warning: 0xe1b16e,
            warning_tint: over(BG, 0xe1b16e21),
            success: 0x8ebd84,
            info: 0x89b1e4,
            info_tint: over(BG, 0x89b1e421),
            blame_new: over(BG, 0x89b1e433),
            blame_old: BG,
            added: 0x8ebd84,
            modified: 0x87aad8,
            deleted: 0xd78079,
            untracked: 0xbfb67b,
            conflict: 0xa78ad9,
            foreign: 0xe8825a,
            files: [0; FILE_KINDS.len()],
            syntax: spread(
                [
                    0xf5a97f, 0xa6da95, 0x6c7693, 0x8aadf4, 0xeed49f, 0xc6a0f6, 0x91d7e3, 0xed8796,
                ],
                0xcdd6f4,
            ),
            slant: [ROMAN; SCOPES.len()],
        }
        .with_files()
    };
    const SAND: Self = {
        const BG: u32 = 0xf4ecd8;
        Self {
            background: 0xf4ecd8,
            chrome: 0xe9dfc6,
            text: 0x4a3f2f,
            dim: 0x8c7d63,
            cursor: 0xb5651d,
            selection: 0xdcc9a0,
            shown: 0xe3d6b8,
            thumb: over(BG, 0x8c7d636e),
            found: 0xe8c96a,
            changed: 0xdfe8c0,
            inset: 0xece4d7,
            raised: 0xfff9eb,
            muted: 0x4b4439,
            disabled: 0x958e82,
            hair: over(BG, 0x231d131a),
            strong: over(BG, 0x231d1329),
            control: 0x867f73,
            hover: over(BG, 0x231d130d),
            active: over(BG, 0x231d132e),
            current: over(BG, 0x231d1308),
            accent: 0xb5651d,
            picked: 0xdcc9a0,
            primary: 0x231d13,
            primary_hover: 0x393329,
            on_primary: 0xf4ecde,
            thumb_hover: over(BG, 0x231d1357),
            found_current: over(BG, 0x964e0080),
            changed_word: over(BG, 0x14710042),
            removed: over(BG, 0xb61b251a),
            removed_word: over(BG, 0xb61b2538),
            error: 0xc20011,
            error_tint: over(BG, 0xc2001116),
            warning: 0x964e00,
            warning_tint: over(BG, 0x964e0016),
            success: 0x147100,
            info: 0x005fbc,
            info_tint: over(BG, 0x005fbc16),
            blame_new: over(BG, 0x005fbc24),
            blame_old: BG,
            added: 0x147100,
            modified: 0x1060b6,
            deleted: 0xb61b25,
            untracked: 0x726000,
            conflict: 0x7234ba,
            foreign: 0xa4502a,
            files: [0; FILE_KINDS.len()],
            syntax: spread(
                [
                    0xa3421c, 0x4f6b1f, 0x8c7d63, 0x1f5d8a, 0x8a5a00, 0x7b3f8a, 0x2a6f6f, 0x9c2f1c,
                ],
                0x4a3f2f,
            ),
            slant: [ROMAN; SCOPES.len()],
        }
        .with_files()
    };
    const FOREST: Self = {
        const BG: u32 = 0x101a14;
        Self {
            background: 0x101a14,
            chrome: 0x0b130e,
            text: 0xc8d6c3,
            dim: 0x71836f,
            cursor: 0xa6e3a1,
            selection: 0x24402c,
            shown: 0x18261c,
            thumb: over(BG, 0x71836f6e),
            found: 0x3f4a1c,
            changed: 0x1c3324,
            inset: 0x121a15,
            raised: 0x212925,
            muted: 0xb0bab4,
            disabled: 0x5d6660,
            hair: over(BG, 0xe0ebe517),
            strong: over(BG, 0xe0ebe526),
            control: 0x6a746e,
            hover: over(BG, 0xe0ebe50d),
            active: over(BG, 0xe0ebe529),
            current: over(BG, 0xe0ebe509),
            accent: 0xa6e3a1,
            picked: 0x24402c,
            primary: 0xb0bab4,
            primary_hover: 0xe0ebe5,
            on_primary: 0x0a110d,
            thumb_hover: over(BG, 0xe0ebe547),
            found_current: over(BG, 0xf8bd675c),
            changed_word: over(BG, 0x94ce8847),
            removed: over(BG, 0xf1867e1f),
            removed_word: over(BG, 0xf1867e47),
            error: 0xfb7871,
            error_tint: over(BG, 0xfb787121),
            warning: 0xf8bd67,
            warning_tint: over(BG, 0xf8bd6721),
            success: 0x94ce88,
            info: 0x8ebfff,
            info_tint: over(BG, 0x8ebfff21),
            blame_new: over(BG, 0x8ebfff33),
            blame_old: BG,
            added: 0x94ce88,
            modified: 0x8cb9f2,
            deleted: 0xf1867e,
            untracked: 0xd1c47b,
            conflict: 0xb793f5,
            foreign: 0xe8825a,
            files: [0; FILE_KINDS.len()],
            syntax: spread(
                [
                    0xe6b673, 0xa6e3a1, 0x5f7560, 0x7fc8d8, 0xe3d38a, 0xd8a6e3, 0x9fd8c8, 0xe69a8a,
                ],
                0xc8d6c3,
            ),
            slant: [ROMAN; SCOPES.len()],
        }
        .with_files()
    };

    /// Цвета значков типов файлов из оттенков темы, приглушённых к третичному тексту.
    const fn with_files(mut self) -> Self {
        let hues = [
            self.conflict,
            self.warning,
            self.untracked,
            self.info,
            self.accent,
            self.deleted,
            mix(self.error, self.warning, 0x80),
            mix(self.success, self.info, 0x80),
            mix(self.info, self.conflict, 0x80),
            mix(self.success, self.warning, 0x80),
            mix(self.conflict, self.deleted, 0x80),
            self.success,
        ];
        let mut index = 0;
        while index < hues.len() {
            self.files[index] = mix(self.dim, hues[index], 0xa0);
            index += 1;
        }

        self
    }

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
            "inset" => &mut self.inset,
            "raised" => &mut self.raised,
            "text" => &mut self.text,
            "muted" => &mut self.muted,
            "dim" => &mut self.dim,
            "disabled" => &mut self.disabled,
            "hair" => &mut self.hair,
            "strong" => &mut self.strong,
            "control" => &mut self.control,
            "hover" => &mut self.hover,
            "active" => &mut self.active,
            "shown" => &mut self.shown,
            "current" => &mut self.current,
            "cursor" => &mut self.cursor,
            "accent" => &mut self.accent,
            "selection" => &mut self.selection,
            "picked" => &mut self.picked,
            "primary" => &mut self.primary,
            "primary_hover" => &mut self.primary_hover,
            "on_primary" => &mut self.on_primary,
            "thumb" => &mut self.thumb,
            "thumb_hover" => &mut self.thumb_hover,
            "found" => &mut self.found,
            "found_current" => &mut self.found_current,
            "changed" => &mut self.changed,
            "changed_word" => &mut self.changed_word,
            "removed" => &mut self.removed,
            "removed_word" => &mut self.removed_word,
            "error" => &mut self.error,
            "error_tint" => &mut self.error_tint,
            "warning" => &mut self.warning,
            "warning_tint" => &mut self.warning_tint,
            "success" => &mut self.success,
            "info" => &mut self.info,
            "info_tint" => &mut self.info_tint,
            "blame_new" => &mut self.blame_new,
            "blame_old" => &mut self.blame_old,
            "added" => &mut self.added,
            "modified" => &mut self.modified,
            "deleted" => &mut self.deleted,
            "untracked" => &mut self.untracked,
            "conflict" => &mut self.conflict,
            "foreign" => &mut self.foreign,
            "property" => &mut self.syntax[crate::syntax::Class::Property.index()],
            _ if let Some(kind) = name.strip_prefix("file.") => {
                &mut self.files[FILE_KINDS.iter().position(|known| *known == kind)?]
            }
            // Любой вид подсветки по имени: `keyword.control`, `variable`...
            _ => &mut self.syntax[SCOPES.iter().position(|(scope, _)| *scope == name)?],
        })
    }

    /// Тема со стилем подсветки `style` (текст из `STYLES`): вид получает цвет самого
    /// длинного совпадающего начала своего имени (`keyword.control` - `keyword`), а если стиль
    /// о нём молчит - цвет текста; начертание у всех видов прямое. Пустой стиль оставляет цвета
    /// и начертания темы.
    pub fn styled(mut self, style: &str) -> Self {
        let colors: Vec<(&str, u32)> = (style.lines())
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .filter_map(|(scope, color)| {
                let hex = color.trim().strip_prefix('#')?;
                Some((scope.trim(), u32::from_str_radix(hex, 16).ok()?))
            })
            .collect();
        if colors.is_empty() {
            return self;
        }
        self.slant = [ROMAN; SCOPES.len()];
        for (index, (scope, _)) in SCOPES.iter().enumerate() {
            let mut name = *scope;
            self.syntax[index] = loop {
                if let Some((_, color)) = colors.iter().find(|(known, _)| *known == name) {
                    break *color;
                }
                match name.rfind('.') {
                    Some(dot) => name = &name[..dot],
                    None => break self.text,
                }
            };
        }

        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Class;

    #[test]
    fn style_colors_scopes_by_their_longest_known_prefix() {
        let idea = STYLES.iter().find(|(name, _)| *name == "idea").unwrap().1;
        let theme = Theme::DARK.styled(idea);
        let color = |scope| theme.syntax[Class::of(scope).unwrap().index()];
        assert_eq!(color("variable"), 0x9876aa);
        assert_eq!(color("keyword.control.return"), 0xcc7832);
        assert_eq!(color("punctuation.bracket"), 0xa9b7c6);
        // Вид, о котором стиль молчит, - цвет текста.
        assert_eq!(color("special"), Theme::DARK.text);
        assert_eq!(label(idea), "IDEA Darcula");
        assert_eq!(theme.slant, [ROMAN; SCOPES.len()]);
        // Встроенная тема: вид берёт цвет ближайшего вида выше по точкам, без него - текста.
        assert_eq!(
            Theme::DARK.syntax[Class::of("keyword.control").unwrap().index()],
            Theme::DARK.syntax[0]
        );
        assert_eq!(
            Theme::DARK.syntax[Class::of("variable").unwrap().index()],
            Theme::DARK.text
        );
    }

    #[test]
    fn graphite_scopes_get_their_own_colors_and_slants() {
        let dark = Theme::DARK;
        let at = |scope| Class::of(scope).unwrap().index();
        assert_eq!(dark.syntax[at("namespace")], 0x95b6ce);
        assert_eq!(dark.syntax[at("punctuation.bracket")], 0x9e9b97);
        assert_eq!(dark.syntax[at("constant.character.escape")], 0xd0e37d);
        assert_eq!(dark.syntax[at("constant.numeric")], 0xc1b3ef);
        assert_eq!(dark.slant[at("comment.block.documentation")], ITALIC);
        assert_eq!(dark.slant[at("variable.parameter")], ITALIC);
        assert_eq!(dark.slant[at("markup.heading")], BOLD);
        assert_eq!(dark.slant[at("variable")], ROMAN);
    }

    #[test]
    fn translucent_color_is_mixed_with_its_base() {
        assert_eq!(over(0x1d1b18, 0xfcaccb3d), 0x523e43);
        assert_eq!(over(0x123456, 0xffffff00), 0x123456);
        assert_eq!(over(0x123456, 0xabcdefff), 0xabcdef);
    }
}
