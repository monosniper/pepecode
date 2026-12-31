//! Цвета интерфейса: встроенные темы и стили подсветки.

mod builtin;
mod file_kinds;

use file_kinds::FILE_KINDS;

use crate::syntax::{ESCAPE, SCOPES, TEXT};
use crate::text::{UiText, t};

/// Стили подсветки, которые можно выбрать отдельно от темы: имя в настройках и текст из строк `вид
/// = #rrggbb`, первая строка которого - `# Подпись`. Пустой текст оставляет цвета самой темы. Стили
/// из тем Helix собирает `tools/helix-styles.py`.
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

/// Подпись стиля `name` с текстом `style`: первая строка текста, если её не надо переводить.
pub fn label(name: &str, style: &'static str) -> &'static str {
    match name {
        "theme" => return t(UiText::StyleOfTheme),
        "github_dark" => return t(UiText::StyleGithubDark),
        "github_light" => return t(UiText::StyleGithubLight),
        _ => {}
    }

    style
        .lines()
        .next()
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim()
}

/// Цвета видов подсветки встроенной темы, у которой их только восемь: вид получает цвет своего
/// базового класса, а если класса нет - цвет текста.
const fn colors_from_classes(class_colors: [u32; 8], text: u32) -> [u32; SCOPES.len()] {
    let mut colors = [text; SCOPES.len()];
    let mut index = 0;
    while index < SCOPES.len() {
        if SCOPES[index].1 != TEXT {
            colors[index] = class_colors[SCOPES[index].1 as usize];
        }
        index += 1;
    }

    colors
}

/// Значение каждого вида подсветки по правилам `вид = значение`. К виду применяется правило с самым
/// длинным именем, которым он начинается (к `comment.line` - правило `comment`). Если такого нет,
/// берётся `default`.
const fn values_by_rules(rules: &[(&str, u32)], default: u32) -> [u32; SCOPES.len()] {
    let mut values = [default; SCOPES.len()];
    let mut index = 0;
    while index < SCOPES.len() {
        let mut longest_match = 0;
        let mut rule = 0;
        while rule < rules.len() {
            let name = rules[rule].0.as_bytes();
            if name.len() > longest_match && is_scope_prefix(name, SCOPES[index].0.as_bytes()) {
                (longest_match, values[index]) = (name.len(), rules[rule].1);
            }
            rule += 1;
        }
        index += 1;
    }

    values
}

/// Начинается ли имя вида `scope` с `name`, если считать до точки или до конца.
const fn is_scope_prefix(name: &[u8], scope: &[u8]) -> bool {
    if name.len() > scope.len() {
        return false;
    }
    let mut index = 0;
    while index < name.len() {
        if name[index] != scope[index] {
            return false;
        }
        index += 1;
    }

    name.len() == scope.len() || scope[name.len()] == b'.'
}

/// Накладывает цвет 0xRRGGBBAA на непрозрачный `base`. Делается это заранее, потому что холст
/// рисует только непрозрачными цветами.
const fn blend_over(base: u32, color: u32) -> u32 {
    let alpha = color & 0xff;
    let mut mixed_color = 0;
    let mut shift = 0;
    while shift < 24 {
        let bottom = (base >> shift) & 0xff;
        let top = (color >> (shift + 8)) & 0xff;
        mixed_color |= ((bottom * (255 - alpha) + top * alpha + 127) / 255) << shift;
        shift += 8;
    }

    mixed_color
}

/// Смешивает непрозрачные цвета; `share` - доля `top` из 255.
const fn mix(base: u32, top: u32, share: u32) -> u32 {
    blend_over(base, (top << 8) | share)
}

/// Типы файлов, у значков которых свой цвет. Порядок тот же, что в `Theme::files`.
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

/// Начертание вида подсветки: прямое, курсив, полужирное.
pub(crate) const ROMAN: u8 = 0;
pub(crate) const ITALIC: u8 = 1;
pub(crate) const BOLD: u8 = 2;

/// Имена встроенных тем, какими их пишут в настройках.
pub const NAMES: [&str; 5] = ["dark", "light", "midnight", "sand", "forest"];

/// Цвета интерфейса в формате 0x00RRGGBB: всё, чем одна тема отличается от другой. Имена полей -
/// это ключи `color.<имя>` в настройках. Полупрозрачные токены дизайн-системы смешаны с фоном
/// заранее: `shown` и `picked` - с фоном окна, на котором лежит дерево, остальные - с фоном панели.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Фон текста и панелей (`bg-island`).
    pub background: u32,
    /// Фон окна: заголовок, дерево, вкладки, статус (`bg-frame`).
    pub chrome: u32,
    /// Поля ввода, код в подсказке (`bg-inset`).
    pub inset: u32,
    /// Всплывающие окошки и меню (`bg-raised`).
    pub raised: u32,
    pub text: u32,
    /// Вторичный текст: строка статуса, неактивные вкладки (`ink-muted`).
    pub muted: u32,
    /// Третичный текст: номера строк, сочетания, значки (`ink-faint`).
    pub dim: u32,
    pub disabled: u32,
    /// Разделители (`line-hair`).
    pub hair: u32,
    /// Обводка окошек (`line-strong`).
    pub strong: u32,
    /// Рамка полей и кнопок (`line-control`).
    pub control: u32,
    /// Подложка под указателем (`fill-hover`).
    pub hover: u32,
    /// Нажатое и выбранное в переключателе, кнопка под указателем (`fill-active`).
    pub active: u32,
    /// Выбранная строка без фокуса, строка показанного файла (`fill-selected`).
    pub shown: u32,
    /// Фон строки курсора (`line-current`).
    pub current: u32,
    pub cursor: u32,
    /// Номер строки курсора, позиция в статусе (`snout-ink`).
    pub accent: u32,
    /// Выделение текста (`snout-selection`).
    pub selection: u32,
    /// Выбранная строка списка в фокусе (`snout-row`).
    pub picked: u32,
    /// Основная кнопка, она же под указателем и текст на ней.
    pub primary: u32,
    pub primary_hover: u32,
    pub on_primary: u32,
    /// Ползунок полосы прокрутки.
    pub thumb: u32,
    /// Вхождения поиска.
    pub found: u32,
    /// Добавленные и удалённые строки в просмотре ветки.
    pub changed: u32,
    pub removed: u32,
    /// Ошибки, предупреждения, успех, сведения.
    pub error: u32,
    pub warning: u32,
    pub success: u32,
    pub info: u32,
    /// Фон колонки авторов у самого свежего и у самого старого коммита файла. Остальные получают
    /// цвет между ними по давности правки.
    pub blame_new: u32,
    pub blame_old: u32,
    /// Состояния файла в git.
    pub added: u32,
    pub modified: u32,
    pub deleted: u32,
    pub untracked: u32,
    pub conflict: u32,
    /// Имя файла не из проекта: он лежит вне каталога проекта или в чужой библиотеке.
    pub foreign: u32,
    /// Цвета значков типов файлов в порядке `FileKind`: оттенки темы, приглушённые к её `dim`.
    /// Выводятся один раз для встроенной темы: `color.dim` из настроек их не меняет, у значков
    /// свои настройки `color.file.*`.
    pub files: [u32; FILE_KINDS.len()],
    /// Цвета видов подсветки в порядке `syntax::SCOPES`.
    pub syntax: [u32; SCOPES.len()],
    /// Начертания видов подсветки в том же порядке.
    pub font_style: [u8; SCOPES.len()],
}

impl Theme {
    /// Выводит цвета значков типов файлов из цветов темы, приглушая их к третичному тексту.
    const fn with_file_colors(mut self) -> Self {
        let base_colors = [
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
        while index < base_colors.len() {
            self.files[index] = mix(self.dim, base_colors[index], 0xa0);
            index += 1;
        }

        self
    }

    /// Цвет записей знаков, которых в имени файла не видно: такой же, как у экранирования в коде.
    pub fn escape(&self) -> u32 {
        self.syntax[ESCAPE]
    }

    /// Фон слов, которые добавлены и удалены внутри изменённых строк.
    pub fn changed_words(&self) -> (u32, u32) {
        let word_background = |color| mix(self.background, color, 0x47);

        (word_background(self.added), word_background(self.deleted))
    }

    /// Подкраска сведений и предупреждения на фоне текста.
    pub fn tints(&self) -> (u32, u32) {
        (self.tint(self.info), self.tint(self.warning))
    }

    /// Подкраска цветом состояния `color` на фоне текста (`success-tint`, `error-tint`).
    pub fn tint(&self, color: u32) -> u32 {
        mix(self.background, color, 0x21)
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

    /// Заменяет цвет темы `name`; `false` - такого нет. Цвет вида подсветки получают и виды внутри
    /// него: `keyword` красит и `keyword.control`.
    pub fn set_color(&mut self, name: &str, color: u32) -> bool {
        let Some(target) = self.color(name) else {
            return false;
        };
        *target = color;
        let is_scope = SCOPES.iter().any(|(scope, _)| *scope == name);
        let nested = SCOPES
            .iter()
            .zip(&mut self.syntax)
            .filter(|((scope, _), _)| {
                let rest = scope.strip_prefix(name);

                is_scope && rest.is_some_and(|rest| rest.starts_with('.'))
            });
        for (_, nested_color) in nested {
            *nested_color = color;
        }

        true
    }

    /// Полное имя цвета `name`: `property` - короткое имя вида подсветки.
    pub fn full_color_name(name: &str) -> &str {
        match name {
            "property" => SCOPES[crate::syntax::HighlightKind::Property.index()].0,
            _ => name,
        }
    }

    /// Цвет темы по имени поля: через него настройки заменяют отдельный цвет.
    pub fn color(&mut self, name: &str) -> Option<&mut u32> {
        Some(match Self::full_color_name(name) {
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
            "found" => &mut self.found,
            "changed" => &mut self.changed,
            "removed" => &mut self.removed,
            "error" => &mut self.error,
            "warning" => &mut self.warning,
            "success" => &mut self.success,
            "info" => &mut self.info,
            "blame_new" => &mut self.blame_new,
            "blame_old" => &mut self.blame_old,
            "added" => &mut self.added,
            "modified" => &mut self.modified,
            "deleted" => &mut self.deleted,
            "untracked" => &mut self.untracked,
            "conflict" => &mut self.conflict,
            "foreign" => &mut self.foreign,
            _ if let Some(kind) = name.strip_prefix("file.") => {
                &mut self.files[FILE_KINDS.iter().position(|file_kind| *file_kind == kind)?]
            }
            // Остальные имена - это виды подсветки: `keyword.control`, `variable` и другие.
            name => &mut self.syntax[SCOPES.iter().position(|(scope, _)| *scope == name)?],
        })
    }

    /// Тема с цветами стиля подсветки `style` (текст из `STYLES`). Вид получает цвет самого
    /// длинного начала своего имени, которое есть в стиле (`keyword.control` - цвет `keyword`), а
    /// если ничего не нашлось - цвет текста. Начертание у всех видов прямое. Пустой стиль оставляет
    /// цвета и начертания темы.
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
        self.font_style = [ROMAN; SCOPES.len()];
        for (index, (scope, _)) in SCOPES.iter().enumerate() {
            let mut name = *scope;
            self.syntax[index] = loop {
                if let Some((_, color)) = colors
                    .iter()
                    .find(|(styled_scope, _)| *styled_scope == name)
                {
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
    use crate::syntax::HighlightKind;

    #[test]
    fn names_of_file_kinds_stand_in_their_order() {
        assert_eq!(FileKind::Shell as usize + 1, FILE_KINDS.len());
        for (kind, name) in [
            (FileKind::Php, "php"),
            (FileKind::Script, "script"),
            (FileKind::Json, "json"),
            (FileKind::Markdown, "markdown"),
            (FileKind::Style, "style"),
            (FileKind::Markup, "markup"),
            (FileKind::Rust, "rust"),
            (FileKind::Config, "config"),
            (FileKind::Sql, "sql"),
            (FileKind::Image, "image"),
            (FileKind::Archive, "archive"),
            (FileKind::Shell, "shell"),
        ] {
            assert_eq!(FILE_KINDS[kind as usize], name);
        }
    }

    #[test]
    fn style_colors_scopes_by_their_longest_known_prefix() {
        let idea_style = STYLES.iter().find(|(name, _)| *name == "idea").unwrap().1;
        let theme = Theme::DARK.styled(idea_style);
        let scope_color = |scope| theme.syntax[HighlightKind::of(scope).unwrap().index()];
        assert_eq!(scope_color("variable"), 0x9876aa);
        assert_eq!(scope_color("keyword.control.return"), 0xcc7832);
        assert_eq!(scope_color("punctuation.bracket"), 0xa9b7c6);
        // Вид, которого в стиле нет, получает цвет текста.
        assert_eq!(scope_color("special"), Theme::DARK.text);
        assert_eq!(label("idea", idea_style), "IDEA Darcula");
        assert_eq!(theme.font_style, [ROMAN; SCOPES.len()]);
        // Во встроенной теме вид берёт цвет ближайшего вида выше по точкам, а если его нет - цвет
        // текста.
        assert_eq!(
            Theme::DARK.syntax[HighlightKind::of("keyword.control").unwrap().index()],
            Theme::DARK.syntax[0]
        );
        assert_eq!(
            Theme::DARK.syntax[HighlightKind::of("variable").unwrap().index()],
            Theme::DARK.text
        );
    }

    #[test]
    fn graphite_scopes_get_their_own_colors_and_slants() {
        let dark = Theme::DARK;
        let scope_index = |scope| HighlightKind::of(scope).unwrap().index();
        assert_eq!(dark.syntax[scope_index("namespace")], 0x95b6ce);
        assert_eq!(dark.syntax[scope_index("punctuation.bracket")], 0x9e9b97);
        assert_eq!(
            dark.syntax[scope_index("constant.character.escape")],
            0xd0e37d
        );
        assert_eq!(dark.syntax[scope_index("constant.numeric")], 0xc1b3ef);
        assert_eq!(
            dark.font_style[scope_index("comment.block.documentation")],
            ITALIC
        );
        assert_eq!(dark.font_style[scope_index("variable.parameter")], ITALIC);
        assert_eq!(dark.font_style[scope_index("markup.heading")], BOLD);
        assert_eq!(dark.font_style[scope_index("variable")], ROMAN);
    }

    #[test]
    fn translucent_color_is_mixed_with_its_base() {
        assert_eq!(blend_over(0x1d1b18, 0xfcaccb3d), 0x523e43);
        assert_eq!(blend_over(0x123456, 0xffffff00), 0x123456);
        assert_eq!(blend_over(0x123456, 0xabcdefff), 0xabcdef);
    }
}
