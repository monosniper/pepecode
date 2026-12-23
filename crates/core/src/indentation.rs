//! Отступ файла: чем отступают строки, на сколько и какой ширины таб. Отступ складывается из слоёв,
//! последний из которых - угаданный по самому тексту.

use crate::{
    buffer::Snapshot,
    cells::{TAB_WIDTH, advance},
};

/// Пределы шага отступа и ширины таба в ячейках.
pub const INDENT_SIZES: std::ops::RangeInclusive<usize> = 1..=16;
const DEFAULT_SIZE: usize = 4;
/// Сколько первых строк и символов текста читается, чтобы угадать отступ.
const MAX_DETECTED_LINES: usize = 10_000;
const MAX_DETECTED_LEN: usize = 1 << 20;
/// Самый большой шаг, который угадывается: разница больше него - выравнивание, а не отступ.
const MAX_DETECTED_SIZE: usize = 8;
const SPACES: &str = "                ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentStyle {
    Tabs,
    Spaces,
}

/// Отступ файла. `size` - шаг отступа пробелами.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indentation {
    pub style: IndentStyle,
    pub size: usize,
    pub tab_width: usize,
}

impl Default for Indentation {
    fn default() -> Self {
        IndentationLayer::default().resolve()
    }
}

impl Indentation {
    /// Текст одного шага отступа.
    pub fn unit(&self) -> &'static str {
        match self.style {
            IndentStyle::Tabs => "\t",
            IndentStyle::Spaces => &SPACES[..self.size.min(SPACES.len())],
        }
    }

    /// Ширина одного шага отступа в ячейках.
    pub fn unit_width(&self) -> usize {
        advance(self.unit(), 0, self.tab_width)
    }
}

/// Что об отступе говорит один источник; о чём он молчит, решает следующий.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndentationLayer {
    pub style: Option<IndentStyle>,
    pub size: Option<usize>,
    pub tab_width: Option<usize>,
}

impl IndentationLayer {
    /// Этот слой поверх слоя `lower`.
    pub fn or(self, lower: IndentationLayer) -> IndentationLayer {
        IndentationLayer {
            style: self.style.or(lower.style),
            size: self.size.or(lower.size),
            tab_width: self.tab_width.or(lower.tab_width),
        }
    }

    pub fn resolve(self) -> Indentation {
        Indentation {
            style: self.style.unwrap_or(IndentStyle::Spaces),
            size: self.size.unwrap_or(DEFAULT_SIZE),
            tab_width: self.tab_width.unwrap_or(TAB_WIDTH),
        }
    }

    /// Угадывает отступ по тексту: берёт то, чем отступлено больше строк, а шаг пробелов - самая
    /// частая разница отступов соседних строк. Один пробел отступом не считается: им выровнены
    /// строки комментариев ` * `.
    pub fn detect(text: &Snapshot) -> IndentationLayer {
        let (mut tab_lines, mut space_lines, mut previous_indent) = (0, 0, 0);
        let mut size_counts = [0; MAX_DETECTED_SIZE + 1];
        let first_lines = text.text_of_lines(0..MAX_DETECTED_LINES, MAX_DETECTED_LEN, false);
        for content in first_lines.split(['\n', '\r']) {
            if content.trim().is_empty() {
                continue;
            }
            if content.starts_with('\t') {
                tab_lines += 1;
                continue;
            }
            let indent = content.bytes().take_while(|&byte| byte == b' ').count();
            space_lines += usize::from(indent > 1);
            let step = indent.abs_diff(previous_indent);
            if (2..=MAX_DETECTED_SIZE).contains(&step) {
                size_counts[step] += 1;
            }
            previous_indent = indent;
        }
        let (style, size) = match (tab_lines, space_lines) {
            (0, 0) => (None, None),
            _ if tab_lines > space_lines => (Some(IndentStyle::Tabs), None),
            _ => {
                let most_frequent = (2..=MAX_DETECTED_SIZE)
                    .rev()
                    .max_by_key(|&step| size_counts[step])
                    .filter(|&step| size_counts[step] > 0);

                (Some(IndentStyle::Spaces), most_frequent)
            }
        };

        IndentationLayer {
            style,
            size,
            tab_width: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Buffer;

    fn detect(name: &str, text: &str) -> (Option<IndentStyle>, Option<usize>) {
        let path = std::env::temp_dir().join(format!("pepe-indent-{name}-{}", std::process::id()));
        std::fs::write(&path, text).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let layer = IndentationLayer::detect(&buffer.snapshot());

        (layer.style, layer.size)
    }

    #[test]
    fn indentation_is_guessed_by_the_lines_of_the_file() {
        let (tabs, spaces) = (Some(IndentStyle::Tabs), Some(IndentStyle::Spaces));

        assert_eq!(detect("tabs", "a {\n\tb {\n\t\tc\n\t}\n}\n"), (tabs, None));
        assert_eq!(
            detect("two", "a {\n  b {\n    c\n  }\n}\n"),
            (spaces, Some(2))
        );
        assert_eq!(
            detect("four", "a {\n    b {\n\n        c\n    }\n}\n"),
            (spaces, Some(4))
        );
        assert_eq!(detect("none", "a\nb\n"), (None, None));
        assert_eq!(detect("comment", "/*\n * a\n * b\n */\nc\n"), (None, None));
    }

    #[test]
    fn prevailing_indentation_wins_in_a_mixed_file() {
        let (tabs, spaces) = (Some(IndentStyle::Tabs), Some(IndentStyle::Spaces));

        assert_eq!(
            detect("more-tabs", "a\n\tb\n\tc\n\td\ne\n  f\n"),
            (tabs, None)
        );
        assert_eq!(
            detect("more-spaces", "a\n  b\n  c\nd\n  e\nf\n\tg\n"),
            (spaces, Some(2))
        );
        // Выровненное продолжение и отступ в четыре пробела реже, чем в два.
        assert_eq!(
            detect("steps", "a\n  b\nc\n  d\ne\n    f\ng\n       h\n"),
            (spaces, Some(2))
        );
    }

    #[test]
    fn upper_layer_decides_and_leaves_the_rest_to_the_lower() {
        let upper = IndentationLayer {
            size: Some(8),
            ..IndentationLayer::default()
        };
        let lower = IndentationLayer {
            style: Some(IndentStyle::Spaces),
            size: Some(2),
            tab_width: Some(3),
        };
        let indentation = upper.or(lower).resolve();
        assert_eq!((indentation.size, indentation.tab_width), (8, 3));
        assert_eq!(indentation.unit(), "        ");
        assert_eq!(Indentation::default().unit(), "    ");
        let tabs = IndentationLayer {
            style: Some(IndentStyle::Tabs),
            ..IndentationLayer::default()
        };
        assert_eq!(tabs.or(lower).resolve().unit(), "\t");
    }
}
