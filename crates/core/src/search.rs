//! Поиск и замена: текст или регулярное выражение с переключателями ищется в строке, в снимке
//! текста и в тексте файла, а найденное заменяется по шаблону.

use regex::{Regex, RegexBuilder};

use crate::buffer::{Snapshot, TextPosition};

/// Переключатели поиска: учитывать регистр, только целое слово, регулярное выражение.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchFlags {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

/// Ошибка в регулярном выражении: что не так и в каком символе по счёту.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatternError {
    pub at: usize,
    pub problem: PatternErrorKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternErrorKind {
    /// Не закрыта скобка этого вида.
    Unclosed(char),
    /// Закрывающая скобка без открывающей.
    Unopened,
    /// Повтор (`*`, `+`, `?`, `{}`) не к чему применить.
    NothingToRepeat,
    /// Неизвестная или незаконченная экранировка `\`.
    Escape,
    Other,
}

/// Что ищется. Пустое совпадение не считается вхождением.
#[derive(Debug)]
pub struct Query {
    pattern: Regex,
    flags: SearchFlags,
}

impl Query {
    pub fn new(text: &str, flags: SearchFlags) -> Result<Self, PatternError> {
        let pattern_text = match flags.regex {
            true => {
                check_syntax(text)?;
                text.to_owned()
            }
            false => regex::escape(text),
        };
        let build = |pattern_text: &str| {
            RegexBuilder::new(pattern_text)
                .case_insensitive(!flags.case)
                .multi_line(true)
                .crlf(true)
                .build()
        };
        // Границы слова стоят в самом выражении: так из вариантов с общим началом (`get|getName`)
        // выбирается тот, который кончается вместе со словом. Комментарий выражения с `(?x)` скрыл
        // бы скобку, стоящую на его строке.
        let pattern = match flags.word {
            true => build(&format!(
                r"\b{{start-half}}(?:{pattern_text})\b{{end-half}}"
            ))
            .or_else(|_| {
                build(&format!(
                    "\\b{{start-half}}(?:{pattern_text}\n)\\b{{end-half}}"
                ))
            }),
            false => build(&pattern_text),
        }
        .map_err(|_| PatternError {
            at: 0,
            problem: PatternErrorKind::Other,
        })?;

        Ok(Self { pattern, flags })
    }

    pub fn flags(&self) -> SearchFlags {
        self.flags
    }

    /// Подтверждает ли найденное, что текст прочитан в своей кодировке: слово из букв не ASCII в
    /// чужой не нашлось бы. Выражение находит и бессмыслицу.
    pub fn confirms_encoding(&self) -> bool {
        const MIN_WORD_LEN: usize = 3;

        !self.flags.regex
            && (self.pattern.as_str().split(|ch: char| ch.is_ascii()))
                .any(|word| word.chars().count() >= MIN_WORD_LEN)
    }

    /// Может ли что-то найтись в тексте `text` из многих строк. Быстрая проверка, чтобы не искать
    /// по строкам в файле, где вхождений нет.
    pub fn may_be_in(&self, text: &str) -> bool {
        self.pattern.is_match(text)
    }

    /// Вхождения в строку без перевода строки: границы в байтах, по порядку, без перекрытий. При
    /// поиске целого слова вхождение не должно соседствовать с символами слова.
    fn spans<'a>(&'a self, line: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        let mut search_start = 0;
        std::iter::from_fn(move || {
            while search_start <= line.len() {
                let candidate = self.pattern.find_at(line, search_start)?;
                let (start, end) = (candidate.start(), candidate.end());
                if start < end && (!self.flags.word || is_whole_word(line, start, end)) {
                    search_start = end;
                    return Some((start, end));
                }
                search_start = start + line[start..].chars().next().map_or(1, char::len_utf8);
            }

            None
        })
    }

    /// Первое вхождение в строку без перевода строки: столбцы начала и конца в символах.
    pub fn first(&self, line: &str) -> Option<(usize, usize)> {
        let (start, end) = self.spans(line).next()?;
        let start_column = line[..start].chars().count();

        Some((
            start_column,
            start_column + line[start..end].chars().count(),
        ))
    }

    /// Все вхождения в строку без перевода строки: столбцы начала и конца в символах.
    pub fn all(&self, line: &str) -> Vec<(usize, usize)> {
        self.replaced_matches(line, None)
            .into_iter()
            .map(|(start, end, _)| (start, end))
            .collect()
    }

    /// Вхождения в строку без перевода строки и их замены по шаблону `template`: столбцы в
    /// символах. В регулярном выражении `$1`, `${1}`, `${имя}` - группы, `$$` - символ `$`; без
    /// него шаблон вставляется как есть.
    pub fn replacements(&self, line: &str, template: &str) -> Vec<(usize, usize, String)> {
        self.replaced_matches(line, Some(template))
    }

    fn replaced_matches(&self, line: &str, template: Option<&str>) -> Vec<(usize, usize, String)> {
        let (mut matches, mut byte, mut column) = (Vec::new(), 0, 0);
        for (start, end) in self.spans(line) {
            column += line[byte..start].chars().count();
            let start_column = column;
            column += line[start..end].chars().count();
            byte = end;
            let replacement = match template {
                None => String::new(),
                Some(template) => self.expand(line, start, template),
            };
            matches.push((start_column, column, replacement));
        }

        matches
    }

    /// Замена вхождения с байта `start` строки `line` по шаблону `template`.
    fn expand(&self, line: &str, start: usize, template: &str) -> String {
        let mut replacement = String::new();
        match (self.flags.regex, self.pattern.captures_at(line, start)) {
            (true, Some(groups)) => groups.expand(template, &mut replacement),
            _ => replacement.push_str(template),
        }

        replacement
    }

    /// Замена вхождения с символа `start` строки `line` по шаблону `template`. Нужна, чтобы
    /// показать её в строке найденного.
    pub fn replacement_at(&self, line: &str, start: usize, template: &str) -> String {
        let byte = line
            .char_indices()
            .nth(start)
            .map_or(line.len(), |(byte, _)| byte);

        self.expand(line, byte, template)
    }

    /// Заменяет в тексте `text` все вхождения по шаблону `template`; возвращает новый текст и число
    /// замен. Строки делятся как в редакторе: переводы `\n`, `\r\n` и одиночный `\r` остаются на
    /// местах.
    pub fn replace_text(&self, text: &str, template: &str) -> (String, usize) {
        let (mut out, mut count, mut rest) = (String::with_capacity(text.len()), 0, text);
        while !rest.is_empty() {
            let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
            let (line, after_line) = rest.split_at(end);
            let line_break_len = match after_line.as_bytes() {
                [b'\r', b'\n', ..] => 2,
                [] => 0,
                _ => 1,
            };
            let mut copied_end = 0;
            for (start, end) in self.spans(line) {
                out.push_str(&line[copied_end..start]);
                out.push_str(&self.expand(line, start, template));
                (copied_end, count) = (end, count + 1);
            }
            out.push_str(&line[copied_end..]);
            out.push_str(&after_line[..line_break_len]);
            rest = &after_line[line_break_len..];
        }

        (out, count)
    }
}

fn is_whole_word(line: &str, start: usize, end: usize) -> bool {
    let previous_char = line[..start].chars().next_back();
    let next_char = line[end..].chars().next();

    !previous_char.is_some_and(crate::is_word) && !next_char.is_some_and(crate::is_word)
}

/// Проверяет регулярное выражение `text` и называет место и вид ошибки в нём.
fn check_syntax(text: &str) -> Result<(), PatternError> {
    use regex_syntax::ast::ErrorKind;

    let Err(error) = regex_syntax::Parser::new().parse(text) else {
        return Ok(());
    };
    let (offset, problem) = match &error {
        regex_syntax::Error::Parse(error) => {
            let problem = match error.kind() {
                ErrorKind::GroupUnclosed => PatternErrorKind::Unclosed('('),
                ErrorKind::ClassUnclosed => PatternErrorKind::Unclosed('['),
                ErrorKind::RepetitionCountUnclosed => PatternErrorKind::Unclosed('{'),
                ErrorKind::GroupUnopened => PatternErrorKind::Unopened,
                ErrorKind::RepetitionMissing => PatternErrorKind::NothingToRepeat,
                ErrorKind::EscapeUnexpectedEof | ErrorKind::EscapeUnrecognized => {
                    PatternErrorKind::Escape
                }
                _ => PatternErrorKind::Other,
            };
            (error.span().start.offset, problem)
        }
        regex_syntax::Error::Translate(error) => {
            (error.span().start.offset, PatternErrorKind::Other)
        }
        _ => (0, PatternErrorKind::Other),
    };
    let column = text
        .get(..offset)
        .map_or(0, |before_error| before_error.chars().count());

    Err(PatternError {
        at: column,
        problem,
    })
}

impl Snapshot {
    /// Обходит строки текста без переводов строки по порядку. Каждые 1024 строки спрашивает
    /// `is_wanted`; если строки больше не нужны, прекращает обход и возвращает `None`.
    fn each_line(
        &self,
        is_wanted: impl Fn() -> bool,
        mut visit: impl FnMut(usize, &str),
    ) -> Option<()> {
        let mut text = String::new();
        for (index, line) in self.text.lines().enumerate() {
            if index % 1024 == 0 && !is_wanted() {
                return None;
            }
            text.clear();
            line.chunks().for_each(|chunk| text.push_str(chunk));
            visit(index, text.trim_end_matches(['\n', '\r']));
        }

        Some(())
    }

    /// Все вхождения в текст по порядку: строка, столбцы начала и конца. Возвращает `None`, если
    /// `is_wanted` перестаёт их ждать.
    pub fn find(
        &self,
        query: &Query,
        is_wanted: impl Fn() -> bool,
    ) -> Option<Vec<(usize, usize, usize)>> {
        let mut matches = Vec::new();
        self.each_line(is_wanted, |index, line| {
            let line_matches = query.all(line).into_iter();
            matches.extend(line_matches.map(|(start, end)| (index, start, end)));
        })?;

        Some(matches)
    }

    /// Замены всех вхождений по шаблону `template`: места и тексты для `Command::Replace`, с конца
    /// текста к началу. Возвращает `None`, если `is_wanted` перестаёт их ждать.
    pub fn replacements(
        &self,
        query: &Query,
        template: &str,
        is_wanted: impl Fn() -> bool,
    ) -> Option<Vec<(TextPosition, TextPosition, String)>> {
        let mut replacements = Vec::new();
        self.each_line(is_wanted, |line, text| {
            let position = |column| TextPosition { line, column };
            let line_replacements = query.replacements(text, template).into_iter();
            replacements
                .extend(line_replacements.map(|(start, end, replacement)| {
                    (position(start), position(end), replacement)
                }));
        })?;
        replacements.reverse();

        Some(replacements)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, buffer::tests::buffer, editor::Editor};

    fn query(text: &str, case: bool, word: bool, regex: bool) -> Query {
        Query::new(text, SearchFlags { case, word, regex }).unwrap()
    }

    #[test]
    fn case_switch_decides_whether_case_matters() {
        let any_case = query("аб", false, false, false);
        assert_eq!(any_case.all("АБ аб Аб"), [(0, 2), (3, 5), (6, 8)]);
        let exact_case = query("Аб", true, false, false);
        assert_eq!(exact_case.all("АБ аб Аб"), [(6, 8)]);
        assert_eq!(
            query("aa", false, false, false).all("aaaaa"),
            [(0, 2), (2, 4)]
        );
        assert_eq!(query("", false, false, false).all("текст"), []);
        assert_eq!(query("aa", true, false, false).first("baaaa"), Some((1, 3)));
        assert_eq!(query("x", true, false, false).first("baaaa"), None);
        // Символы выражений в простом тексте - просто символы.
        assert_eq!(query("a.b", true, false, false).all("axb a.b"), [(4, 7)]);
    }

    #[test]
    fn word_switch_finds_only_whole_words() {
        let whole_word = query("id", true, true, false);
        assert_eq!(
            whole_word.all("id idx _id id_ $id(id)"),
            [(0, 2), (16, 18), (19, 21)]
        );
        // Первое вхождение не словом не прячет следующее в той же строке.
        assert_eq!(whole_word.first("idx id"), Some((4, 6)));
        let pattern = query(r"\w+", true, true, true);
        assert_eq!(pattern.all("ab, вг"), [(0, 2), (4, 6)]);
        assert_eq!(query("$a", true, true, false).all("$a $ab"), [(0, 2)]);
        // Вариант, который кончается посреди слова, не прячет следующий.
        let names = query("get|getName", true, true, true);
        assert_eq!(names.all("getName get getNames"), [(0, 7), (8, 11)]);
        assert_eq!(names.replace_text("getName", "x"), ("x".to_owned(), 1));
        let groups = query(r"(a)|(ab)", true, true, true);
        assert_eq!(groups.replace_text("ab a", "<$1$2>").0, "<ab> <a>");
        let with_comment = query("(?x) a | ab # имя", true, true, true);
        assert_eq!(with_comment.all("ab abc a"), [(0, 2), (7, 8)]);
    }

    #[test]
    fn regex_switch_searches_by_pattern_and_replaces_with_groups() {
        let pattern = query(r"(\w+)=(\d+)", true, false, true);
        assert_eq!(pattern.all("a=1, бв=22"), [(0, 3), (5, 10)]);
        assert_eq!(
            pattern.replacements("a=1, бв=22", "$2=${1}$$"),
            [(0, 3, "1=a$".to_owned()), (5, 10, "22=бв$".to_owned())]
        );
        // Пустые совпадения не находятся, начало строки - начало строки текста.
        assert_eq!(query("x*", true, false, true).all("axxb"), [(1, 3)]);
        assert_eq!(query("^a", true, false, true).all("aaa"), [(0, 1)]);
        // Без переключателя регулярки `$1` - просто текст.
        let plain_text = query("a", true, false, false);
        assert_eq!(
            plain_text.replacements("ba", "$1"),
            [(1, 2, "$1".to_owned())]
        );
        assert_eq!(pattern.replacement_at("x бв=22", 2, "$2"), "22");
        assert_eq!(query("(?i)Q", true, false, true).all("q"), [(0, 1)]);
        // `may_be_in` видит начало и конец каждой строки, в том числе после одиночного `\r`.
        let anchored = query("^b$", true, false, true);
        assert!(anchored.may_be_in("a\nb\nc") && anchored.may_be_in("a\rb\r\nc"));
        assert!(!anchored.may_be_in("ab\nc"));
    }

    #[test]
    fn bad_pattern_tells_where_and_what() {
        let pattern_error = |text: &str| {
            Query::new(
                text,
                SearchFlags {
                    regex: true,
                    ..SearchFlags::default()
                },
            )
            .err()
        };
        let error_at = |column, problem| {
            Some(PatternError {
                at: column,
                problem,
            })
        };
        assert_eq!(
            pattern_error("аб(в"),
            error_at(2, PatternErrorKind::Unclosed('('))
        );
        assert_eq!(
            pattern_error("а[б"),
            error_at(1, PatternErrorKind::Unclosed('['))
        );
        assert_eq!(pattern_error("а)"), error_at(1, PatternErrorKind::Unopened));
        assert_eq!(
            pattern_error("*а"),
            error_at(0, PatternErrorKind::NothingToRepeat)
        );
        assert_eq!(pattern_error(r"а\"), error_at(1, PatternErrorKind::Escape));
        assert_eq!(pattern_error("а(б)"), None);
        // Без переключателя регулярки это обычный текст.
        assert!(Query::new("аб(в", SearchFlags::default()).is_ok());
    }

    #[test]
    fn file_text_is_replaced_line_by_line_keeping_line_breaks() {
        let pattern = query(r"(\d)", true, false, true);
        let (text, count) = pattern.replace_text("a1\r\nb2\rc3\n\n4", "<$1>");
        assert_eq!(text, "a<1>\r\nb<2>\rc<3>\n\n<4>");
        assert_eq!(count, 4);
        let (text, count) = query("^", true, false, true).replace_text("a\nb", "x");
        assert_eq!((text.as_str(), count), ("a\nb", 0));
    }

    #[test]
    fn snapshot_is_searched_line_by_line() {
        let mut editor = Editor::new(buffer("find", "let a = 1;\r\nпусто\nlet b = a;"));
        let single_line = query("a", true, false, false);
        let matches = editor.take_snapshot().find(&single_line, || true);

        assert_eq!(matches.unwrap(), [(0, 4, 5), (2, 8, 9)]);
        let across_lines = query("a;\nlet", true, false, false);
        assert_eq!(
            editor.take_snapshot().find(&across_lines, || true).unwrap(),
            []
        );
        // Поиск, которого больше не ждут, бросается.
        assert_eq!(editor.take_snapshot().find(&single_line, || false), None);
    }

    #[test]
    fn all_swaps_of_a_snapshot_are_one_undo_step() {
        let mut editor = Editor::new(buffer("swap", "a1 a2\nb\na3\n"));
        let pattern = query(r"a(\d)", true, false, true);
        let replacements = editor
            .take_snapshot()
            .replacements(&pattern, "<$1>", || true)
            .unwrap();
        assert_eq!(replacements.len(), 3);
        assert!(editor.apply(Command::Replace(replacements)));
        assert_eq!(editor.buffer().snapshot().text(), "<1> <2>\nb\n<3>\n");
        assert!(editor.apply(Command::Undo));
        assert_eq!(editor.buffer().snapshot().text(), "a1 a2\nb\na3\n");
    }
}
