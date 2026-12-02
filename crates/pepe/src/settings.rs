use std::{env, path::PathBuf};

use crate::theme::Theme;

/// Размер шрифта, при котором интерфейс рисуется в своём исходном масштабе.
const FONT_SIZE: f32 = 14.0;
const FONT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=40.0;

/// Файл настроек, который редактор создаёт при первом открытии настроек.
pub const TEMPLATE: &str = "\
# Настройки PepeCode. Строка - `ключ = значение`, решётка начинает комментарий.
# Настройки применяются при сохранении этого файла.

# Тема: dark, light, midnight, sand, forest.
theme = dark

# Размер шрифта в пикселях, от 8 до 40. Вместе с ним масштабируется весь интерфейс.
font_size = 14

# Отдельный цвет поверх темы, в виде #rrggbb:
# background, chrome, text, dim, cursor, selection, shown, thumb.
# color.cursor = #ffb454
";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    /// Во сколько раз интерфейс крупнее исходного: размер шрифта, делённый на 14.
    pub zoom: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::DARK,
            zoom: 1.0,
        }
    }
}

/// Файл настроек: `$XDG_CONFIG_HOME/pepe/settings.conf`, по умолчанию в `~/.config`.
pub fn path() -> Option<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;

    Some(config.join("pepe/settings.conf"))
}

/// Разбирает текст файла настроек. Строка, которую не удалось понять, пропускается и попадает
/// во второй элемент ответа с номером и причиной.
pub fn parse(text: &str) -> (Settings, Vec<String>) {
    let mut settings = Settings::default();
    let mut colors = Vec::new();
    let mut problems = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Комментарий после значения начинается с решётки после пробела; решётка в начале
        // значения - запись цвета.
        let pair = line.split_once('=').map(|(key, value)| {
            let value = value.trim();

            (
                key.trim(),
                value.find(" #").map_or(value, |at| value[..at].trim()),
            )
        });
        let problem = match pair {
            Some(("theme", name)) => match Theme::named(name) {
                Some(theme) => {
                    settings.theme = theme;
                    None
                }
                None => Some(format!("нет темы \"{name}\"")),
            },
            Some(("font_size", size)) => match size.parse::<f32>() {
                Ok(size) if FONT_SIZES.contains(&size) => {
                    settings.zoom = size / FONT_SIZE;
                    None
                }
                _ => Some(format!("размер шрифта \"{size}\" не число от 8 до 40")),
            },
            Some((key, value)) if key.starts_with("color.") => {
                colors.push((number, key["color.".len()..].to_owned(), value.to_owned()));
                None
            }
            Some((key, _)) => Some(format!("нет настройки \"{key}\"")),
            None => Some("нет знака равенства".into()),
        };
        problems
            .extend(problem.map(|problem| format!("настройки, строка {}: {problem}", number + 1)));
    }
    // Отдельные цвета ложатся поверх темы, где бы в файле она ни была выбрана.
    for (number, name, value) in colors {
        let color = value.strip_prefix('#').filter(|hex| hex.len() == 6);
        let color = color.and_then(|hex| u32::from_str_radix(hex, 16).ok());
        match (settings.theme.color(&name), color) {
            (Some(place), Some(color)) => *place = color,
            (None, _) => problems.push(format!(
                "настройки, строка {}: нет цвета \"{name}\"",
                number + 1
            )),
            (_, None) => problems.push(format!(
                "настройки, строка {}: цвет \"{value}\" не в виде #rrggbb",
                number + 1
            )),
        }
    }

    (settings, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_is_the_default_settings() {
        assert_eq!(parse(TEMPLATE), (Settings::default(), Vec::new()));
        assert_eq!(parse(""), (Settings::default(), Vec::new()));
    }

    #[test]
    fn theme_font_size_and_single_colors_are_read() {
        let (settings, problems) =
            parse("color.cursor = #ff0000  # красный\ntheme=light\n  font_size = 21 # крупнее\n");

        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(settings.zoom, 1.5);
        assert_eq!(settings.theme.cursor, 0xff0000);
        assert_eq!(
            settings.theme.background,
            Theme::named("light").unwrap().background
        );
    }

    #[test]
    fn lines_that_make_no_sense_are_reported_and_skipped() {
        let (settings, problems) = parse(
            "theme = neon\nfont_size = 99\nwat = 1\nпросто слова\ncolor.nose = #000000\ncolor.text = red\nfont_size = 16\n",
        );

        assert_eq!(settings.theme, Theme::DARK);
        assert_eq!(settings.zoom, 16.0 / 14.0);
        assert_eq!(
            problems,
            [
                "настройки, строка 1: нет темы \"neon\"",
                "настройки, строка 2: размер шрифта \"99\" не число от 8 до 40",
                "настройки, строка 3: нет настройки \"wat\"",
                "настройки, строка 4: нет знака равенства",
                "настройки, строка 5: нет цвета \"nose\"",
                "настройки, строка 6: цвет \"red\" не в виде #rrggbb",
            ]
        );
    }
}
