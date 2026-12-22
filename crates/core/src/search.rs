//! Искомое: текст или регулярное выражение с переключателями, его вхождения в строку, в снимок
//! текста и в текст файла, замена найденного по шаблону.

use regex::{Regex, RegexBuilder};

use crate::buffer::{Snapshot, TextPosition};

/// Переключатели поиска: учитывать регистр, только целое слово, регулярное выражение.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchFlags {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

/// Ошибка в регулярном выражении: номер символа, у которого она, и что не так.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatternError {
    pub at: usize,
    pub problem: PatternErrorKind,
}

/// Что не так в регулярном выражении.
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

/// Искомое. Пустое совпадение не находится нигде.
#[derive(Debug)]
pub struct Query {
    pattern: Regex,
    flags: SearchFlags,
}

impl Query {
    pub fn new(text: &str, flags: SearchFlags) -> Result<Self, PatternError> {
        let source = match flags.regex {
            true => {
                check(text)?;
                text.to_owned()
            }
            false => regex::escape(text),
        };
        let pattern = RegexBuilder::new(&source)
            .case_insensitive(!flags.case)
            .multi_line(true)
            .crlf(true)
            .build()
            .map_err(|_| PatternError {
                at: 0,
                problem: PatternErrorKind::Other,
            })?;

        Ok(Self { pattern, flags })
    }

    pub fn flags(&self) -> SearchFlags {
        self.flags
    }

    /// Может ли быть вхождение в тексте `text` из многих строк: быстрая отсечка файла перед
    /// поиском по строкам.
    pub fn may_be_in(&self, text: &str) -> bool {
        self.pattern.is_match(text)
    }

    /// Вхождения в строку без перевода строки: границы в байтах, по порядку, без перекрытий.
    /// У целого слова соседние символы - не символы слова.
    fn spans<'a>(&'a self, line: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        let mut at = 0;
        std::iter::from_fn(move || {
            while at <= line.len() {
                let found = self.pattern.find_at(line, at)?;
                let (start, end) = (found.start(), found.end());
                if start < end && (!self.flags.word || is_whole_word(line, start, end)) {
                    at = end;
                    return Some((start, end));
                }
                at = start + line[start..].chars().next().map_or(1, char::len_utf8);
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

    /// Вхождения в строку без перевода строки и их замены по шаблону `with`: столбцы в
    /// символах. В регулярном выражении `$1`, `${1}`, `${имя}` - группы, `$$` - символ `$`;
    /// простой текст заменяется шаблоном как есть.
    pub fn replacements(&self, line: &str, with: &str) -> Vec<(usize, usize, String)> {
        self.replaced_matches(line, Some(with))
    }

    fn replaced_matches(&self, line: &str, with: Option<&str>) -> Vec<(usize, usize, String)> {
        let (mut found, mut byte, mut column) = (Vec::new(), 0, 0);
        for (start, end) in self.spans(line) {
            column += line[byte..start].chars().count();
            let start_column = column;
            column += line[start..end].chars().count();
            byte = end;
            let swap = match with {
                None => String::new(),
                Some(with) => self.expand(line, start, with),
            };
            found.push((start_column, column, swap));
        }

        found
    }

    /// Замена вхождения с байта `start` строки `line` по шаблону `with`.
    fn expand(&self, line: &str, start: usize, with: &str) -> String {
        let mut swap = String::new();
        match (self.flags.regex, self.pattern.captures_at(line, start)) {
            (true, Some(groups)) => groups.expand(with, &mut swap),
            _ => swap.push_str(with),
        }

        swap
    }

    /// Замена вхождения с символа `start` строки `line` по шаблону `with`: для показа замены
    /// в строке найденного.
    pub fn replacement_at(&self, line: &str, start: usize, with: &str) -> String {
        let byte = line
            .char_indices()
            .nth(start)
            .map_or(line.len(), |(at, _)| at);

        self.expand(line, byte, with)
    }

    /// Текст `text` с заменой всех вхождений по шаблону `with` и число замен. Строки - как
    /// у редактора: переводы строки `\n`, `\r\n` и одиночный `\r` остаются на местах.
    pub fn replace_text(&self, text: &str, with: &str) -> (String, usize) {
        let (mut out, mut count, mut rest) = (String::with_capacity(text.len()), 0, text);
        while !rest.is_empty() {
            let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
            let (line, tail) = rest.split_at(end);
            let ending = match tail.as_bytes() {
                [b'\r', b'\n', ..] => 2,
                [] => 0,
                _ => 1,
            };
            let mut kept = 0;
            for (start, end) in self.spans(line) {
                out.push_str(&line[kept..start]);
                out.push_str(&self.expand(line, start, with));
                (kept, count) = (end, count + 1);
            }
            out.push_str(&line[kept..]);
            out.push_str(&tail[..ending]);
            rest = &tail[ending..];
        }

        (out, count)
    }
}

/// Вхождение с байта `start` по `end` стоит целым словом: соседние символы - не символы слова.
fn is_whole_word(line: &str, start: usize, end: usize) -> bool {
    let before = line[..start].chars().next_back();
    let after = line[end..].chars().next();

    !before.is_some_and(crate::is_word) && !after.is_some_and(crate::is_word)
}

/// Разбор регулярного выражения `text`: ошибка - номером символа и видом.
fn check(text: &str) -> Result<(), PatternError> {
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
    let at = text.get(..offset).map_or(0, |head| head.chars().count());

    Err(PatternError { at, problem })
}

impl Snapshot {
    /// Строки текста без переводов строки по порядку; `wanted` спрашивается раз на 1024 строки,
    /// и с `false` обход бросается с `None`.
    fn each_line(
        &self,
        wanted: impl Fn() -> bool,
        mut visit: impl FnMut(usize, &str),
    ) -> Option<()> {
        let mut text = String::new();
        for (index, line) in self.text.lines().enumerate() {
            if index % 1024 == 0 && !wanted() {
                return None;
            }
            text.clear();
            line.chunks().for_each(|chunk| text.push_str(chunk));
            visit(index, text.trim_end_matches(['\n', '\r']));
        }

        Some(())
    }

    /// Все вхождения в текст: строка и столбцы начала и конца, по порядку. Поиск бросается
    /// с `None`, как только `wanted` перестаёт его ждать.
    pub fn find(
        &self,
        query: &Query,
        wanted: impl Fn() -> bool,
    ) -> Option<Vec<(usize, usize, usize)>> {
        let mut found = Vec::new();
        self.each_line(wanted, |index, line| {
            let all = query.all(line).into_iter();
            found.extend(all.map(|(start, end)| (index, start, end)));
        })?;

        Some(found)
    }

    /// Замены всех вхождений по шаблону `with` - места и тексты для `Command::Replace`, с конца
    /// текста к началу. Бросается с `None`, как только `wanted` перестаёт их ждать.
    pub fn replacements(
        &self,
        query: &Query,
        with: &str,
        wanted: impl Fn() -> bool,
    ) -> Option<Vec<(TextPosition, TextPosition, String)>> {
        let mut replacements = Vec::new();
        self.each_line(wanted, |line, text| {
            let at = |column| TextPosition { line, column };
            let all = query.replacements(text, with).into_iter();
            replacements.extend(all.map(|(start, end, swap)| (at(start), at(end), swap)));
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
        let plain = query("аб", false, false, false);
        assert_eq!(plain.all("АБ аб Аб"), [(0, 2), (3, 5), (6, 8)]);
        let exact = query("Аб", true, false, false);
        assert_eq!(exact.all("АБ аб Аб"), [(6, 8)]);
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
        let word = query("id", true, true, false);
        assert_eq!(
            word.all("id idx _id id_ $id(id)"),
            [(0, 2), (16, 18), (19, 21)]
        );
        // Первое вхождение не словом не прячет следующее в той же строке.
        assert_eq!(word.first("idx id"), Some((4, 6)));
        let pattern = query(r"\w+", true, true, true);
        assert_eq!(pattern.all("ab, вг"), [(0, 2), (4, 6)]);
        assert_eq!(query("$a", true, true, false).all("$a $ab"), [(0, 2)]);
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
        let plain = query("a", true, false, false);
        assert_eq!(plain.replacements("ba", "$1"), [(1, 2, "$1".to_owned())]);
        assert_eq!(pattern.replacement_at("x бв=22", 2, "$2"), "22");
        assert_eq!(query("(?i)Q", true, false, true).all("q"), [(0, 1)]);
        // Отсечка файла видит начало и конец каждой строки, в том числе после одиночного `\r`.
        let anchored = query("^b$", true, false, true);
        assert!(anchored.may_be_in("a\nb\nc") && anchored.may_be_in("a\rb\r\nc"));
        assert!(!anchored.may_be_in("ab\nc"));
    }

    #[test]
    fn bad_pattern_tells_where_and_what() {
        let bad = |text: &str| {
            Query::new(
                text,
                SearchFlags {
                    regex: true,
                    ..SearchFlags::default()
                },
            )
            .err()
        };
        let at = |at, problem| Some(PatternError { at, problem });
        assert_eq!(bad("аб(в"), at(2, PatternErrorKind::Unclosed('(')));
        assert_eq!(bad("а[б"), at(1, PatternErrorKind::Unclosed('[')));
        assert_eq!(bad("а)"), at(1, PatternErrorKind::Unopened));
        assert_eq!(bad("*а"), at(0, PatternErrorKind::NothingToRepeat));
        assert_eq!(bad(r"а\"), at(1, PatternErrorKind::Escape));
        assert_eq!(bad("а(б)"), None);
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
        let a = query("a", true, false, false);
        let found = editor.take_snapshot().find(&a, || true);

        assert_eq!(found.unwrap(), [(0, 4, 5), (2, 8, 9)]);
        let across = query("a;\nlet", true, false, false);
        assert_eq!(editor.take_snapshot().find(&across, || true).unwrap(), []);
        // Поиск, которого больше не ждут, бросается.
        assert_eq!(editor.take_snapshot().find(&a, || false), None);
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
