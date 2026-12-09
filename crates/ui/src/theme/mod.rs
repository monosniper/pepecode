//! Цвета интерфейса: встроенные темы и стили подсветки.

mod builtin;

use crate::syntax::{SCOPES, TEXT};
use crate::text::{Text, t};

/// Стили подсветки поверх темы: имя в настройках и строки `вид = #rrggbb` (первая -
/// `# Подпись`). Пустой - цвета самой темы. Стили из тем Helix сводит `tools/helix-styles.py`.
pub const STYLES: [(&str, &str); 13] = [
    ("theme", ""),
    ("idea", include_str!("../../styles/idea.conf")),
    ("darcula", include_str!("../../styles/darcula.conf")),
    ("onedark", include_str!("../../styles/onedark.conf")),
    ("monokai", include_str!("../../styles/monokai.conf")),
    ("dracula", include_str!("../../styles/dracula.conf")),
    ("nord", include_str!("../../styles/nord.conf")),
    (
        "solarized_dark",
        include_str!("../../styles/solarized_dark.conf"),
    ),
    ("gruvbox", include_str!("../../styles/gruvbox.conf")),
    (
        "catppuccin_mocha",
        include_str!("../../styles/catppuccin_mocha.conf"),
    ),
    ("tokyonight", include_str!("../../styles/tokyonight.conf")),
    ("github_dark", include_str!("../../styles/github_dark.conf")),
    (
        "github_light",
        include_str!("../../styles/github_light.conf"),
    ),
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
