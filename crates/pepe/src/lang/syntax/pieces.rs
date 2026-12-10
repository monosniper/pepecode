//! Цвета кусков кода вне файла (строки поиска по проекту, списка мест) - из разбора всего
//! файла: место куска в строке файла и поток, разбирающий файлы без вкладки с диска через
//! общий кэш долгих ответов.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
};

use super::{Colors, Grammars, Language, Span, colors};
use crate::infra::{
    answers::{Answers, Key},
    proxy::Proxy,
};

/// Сколько разобранных файлов помнит поток.
const KEPT: usize = 64;

/// Где текст куска лежит в строке файла: байты строки `from..to` стоят в тексте куска
/// с байта `at`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Spot {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) at: usize,
}

impl Spot {
    /// Участки строки файла `line`, попавшие в кусок, - в байтах от начала текста куска.
    pub(crate) fn cut(self, line: &[Span]) -> Vec<Span> {
        let shift = |byte: usize| (byte - self.from + self.at) as u32;

        (line.iter())
            .filter_map(|&(start, end, class)| {
                let start = (start as usize).max(self.from);
                let end = (end as usize).min(self.to);

                (start < end).then(|| (shift(start), shift(end), class))
            })
            .collect()
    }
}

/// Просьба о цветах файла: путь и язык.
pub(crate) type Ask = (PathBuf, Language);

/// Запускает поток цветов файлов без вкладки: последняя просьба о каждом файле, от свежих;
/// ответ - путь и цвета строк файла на диске. Файл, который не читается или больше порога
/// языка, остаётся без ответа.
pub(crate) fn start(proxy: Proxy<(PathBuf, Arc<Colors>)>) -> Sender<Ask> {
    let mut grammars = HashMap::new();
    let mut answers = Answers::new(KEPT);
    let same = |one: &Ask, other: &Ask| one.0 == other.0;

    crate::infra::work_queue::worker(
        "цвета кусков",
        move |all| crate::infra::work_queue::newest_first(all, same),
        move |(path, language): Ask| match file_colors(&mut grammars, &mut answers, &path, language)
        {
            Some(colors) => proxy.send_event((path, colors)),
            None => Ok(()),
        },
    )
}

/// Цвета строк файла `path` на диске: известные для его нынешнего размера и времени правки -
/// из кэша, иначе файл разбирается.
fn file_colors(
    grammars: &mut Grammars,
    answers: &mut Answers<Arc<Colors>>,
    path: &Path,
    language: Language,
) -> Option<Arc<Colors>> {
    let disk = std::fs::metadata(path).ok()?;
    if disk.len() > language.limit() as u64 {
        return None;
    }
    let stamp = (disk.modified().ok(), disk.len());
    let key = Key::file(path.to_owned(), format!("colors {language:?} {stamp:?}"));
    let (known, asking) = answers.ask(key);
    if known.is_some() {
        return known;
    }
    let text = crate::infra::util::read_text(path).ok()?;
    let fresh = Arc::new(colors(grammars, language, text.as_bytes()).ok()?.colors);
    answers.answered(asking, Arc::clone(&fresh));

    Some(fresh)
}

#[cfg(test)]
mod tests {
    use pepe_ui::syntax::SCOPES;

    use super::*;

    /// Участки куска - строки `line` файла `name` с текстом `text` без отступа - с базовыми
    /// видами подсветки.
    fn piece(name: &str, text: &str, line: usize) -> Vec<(String, &'static str)> {
        let dir = crate::infra::util::TempDir::new("pieces");
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        let language = Language::of(&path).unwrap();
        let colors = file_colors(&mut HashMap::new(), &mut Answers::new(1), &path, language);
        let source = text.lines().nth(line).unwrap();
        let from = source.len() - source.trim_start().len();
        let shown = source.trim();
        let spot = Spot {
            from,
            to: from + shown.len(),
            at: 0,
        };

        (spot.cut(&colors.unwrap()[line]).into_iter())
            .map(|(start, end, class)| {
                let (own, base) = SCOPES[class.index()];
                let base = SCOPES.get(usize::from(base)).map_or(own, |(base, _)| base);
                (shown[start as usize..end as usize].to_owned(), base)
            })
            .collect()
    }

    #[test]
    fn piece_inside_a_block_comment_is_a_comment() {
        let php = "<?php\n/*\n * $x = 'a';\n */\n$y = 1;\n";
        assert_eq!(
            piece("a.php", php, 2),
            [("* $x = 'a';".to_owned(), "comment")]
        );
    }

    #[test]
    fn php_line_without_its_own_tag_is_colored_as_php() {
        let php = "<?php\n\nfunction f()\n{\n    $y = 'b';\n}\n";
        let spans = piece("a.php", php, 4);
        assert!(
            spans
                .iter()
                .any(|(text, kind)| text == "$y" && kind.starts_with("variable")),
            "{spans:?}"
        );
        assert!(spans.contains(&("'b'".to_owned(), "string")), "{spans:?}");
    }

    #[test]
    fn piece_inside_a_multiline_string_of_another_language_is_a_string() {
        let rust = "fn f() {\n    let s = \"a\n    b // c\";\n}\n";
        let spans = piece("a.rs", rust, 2);
        assert_eq!(spans[0], ("b // c\"".to_owned(), "string"), "{spans:?}");
    }

    #[test]
    fn cut_keeps_the_part_of_spans_inside_the_piece_from_its_place_in_the_text() {
        let class = pepe_ui::syntax::Class(1);
        let spot = Spot {
            from: 4,
            to: 10,
            at: 3,
        };
        let line = [
            (0, 2, class),
            (3, 6, class),
            (8, 12, class),
            (12, 14, class),
        ];
        assert_eq!(spot.cut(&line), [(3, 5, class), (7, 9, class)]);
    }

    #[test]
    fn file_on_disk_is_parsed_once_until_it_changes() {
        let dir = crate::infra::util::TempDir::new("pieces");
        let path = dir.join("a.php");
        std::fs::write(&path, "<?php\n$a = 1;\n").unwrap();
        let (mut grammars, mut answers) = (HashMap::new(), Answers::new(4));
        let first = file_colors(&mut grammars, &mut answers, &path, Language::Php).unwrap();
        let again = file_colors(&mut grammars, &mut answers, &path, Language::Php).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        std::fs::write(&path, "<?php\n$a = 1;\n$b = 2;\n").unwrap();
        let changed = file_colors(&mut grammars, &mut answers, &path, Language::Php).unwrap();
        assert_eq!(changed.len(), 4);
    }
}
