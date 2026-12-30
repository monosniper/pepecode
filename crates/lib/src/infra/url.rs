//! Поиск ссылок `http://` и `https://` в строке текста.

/// Схемы, с которых начинаются ссылки: только те, что редактор открывает.
const SCHEMES: [&str; 2] = ["https://", "http://"];

/// Находит ссылки в строке `line`: начало и конец каждой в символах. Ссылка кончается на пробеле,
/// кавычке, угловой скобке или обратной кавычке. Точка, запятая, двоеточие и подобные знаки в
/// конце, а также закрывающая скобка без пары в неё не входят.
pub fn urls(line: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut ranges = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let Some(scheme) = SCHEMES
            .iter()
            .find(|scheme| starts_with_scheme(&chars[index..], scheme))
        else {
            index += 1;
            continue;
        };
        let start = index;
        let mut end = index + scheme.chars().count();
        while end < chars.len() && !stops(chars[end]) {
            end += 1;
        }
        end = trim(&chars[start..end]) + start;
        if end > start + scheme.chars().count() {
            ranges.push((start, end));
        }
        index = end.max(index + 1);
    }

    ranges
}

/// Ссылка в строке `line`, на которой стоит указатель (символ `column`).
pub fn url_at(line: &str, column: usize) -> Option<(usize, usize)> {
    urls(line)
        .into_iter()
        .find(|&(start, end)| (start..end).contains(&column))
}

/// Скобки, которые в ссылке идут парами.
const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

fn starts_with_scheme(chars: &[char], scheme: &str) -> bool {
    let mut chars = chars.iter();
    scheme.chars().all(|scheme_char| {
        chars
            .next()
            .is_some_and(|char| char.eq_ignore_ascii_case(&scheme_char))
    })
}

fn stops(char: char) -> bool {
    char.is_whitespace() || matches!(char, '"' | '\'' | '<' | '>' | '`')
}

/// Длина ссылки `url` без хвостовой пунктуации и закрывающих скобок без пары.
fn trim(url: &[char]) -> usize {
    let mut end = url.len();
    // Разность чисел закрывающих и открывающих скобок каждого вида в `url[..end]`.
    let mut excess = BRACKETS.map(|(opening, closing)| {
        let count = |bracket| url.iter().filter(|&&char| char == bracket).count() as isize;

        count(closing) - count(opening)
    });
    while end > 0 {
        let last_char = url[end - 1];
        let excess = (BRACKETS.iter().zip(&mut excess))
            .find(|((_, closing), _)| *closing == last_char)
            .map(|(_, excess)| excess);
        let is_trailing = match excess {
            Some(excess) => {
                *excess -= 1;

                *excess >= 0
            }
            None => matches!(last_char, '.' | ',' | ';' | ':' | '!' | '?'),
        };
        if !is_trailing {
            break;
        }
        end -= 1;
    }

    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found_urls(line: &str) -> Vec<String> {
        let chars: Vec<char> = line.chars().collect();

        (urls(line).into_iter())
            .map(|(start, end)| chars[start..end].iter().collect())
            .collect()
    }

    #[test]
    fn links_are_found_without_trailing_punctuation() {
        assert_eq!(
            found_urls("см. https://example.com/a?b=1."),
            ["https://example.com/a?b=1"]
        );
        assert_eq!(
            found_urls("// (https://wiki.ru/Foo_(bar)), дальше"),
            ["https://wiki.ru/Foo_(bar)"]
        );
        assert_eq!(
            found_urls("$url = 'http://localhost:8080/api';"),
            ["http://localhost:8080/api"]
        );
        assert_eq!(
            found_urls("[ADR](https://git.example.ru/adr/14)"),
            ["https://git.example.ru/adr/14"]
        );
        assert_eq!(found_urls("<a href=\"HTTPS://x.io/\">"), ["HTTPS://x.io/"]);
        // Такой адрес система по щелчку не откроет.
        assert!(found_urls("file:///home/u/план.md, и всё").is_empty());
        assert_eq!(
            found_urls("две: http://a.b http://c.d!"),
            ["http://a.b", "http://c.d"]
        );
        assert_eq!(
            found_urls("[a](http://a.b/(c)[1]))]}."),
            ["http://a.b/(c)[1]"]
        );
        let brackets = ")".repeat(100_000);
        assert_eq!(found_urls(&format!("http://a.b{brackets}")), ["http://a.b"]);
        // Одна схема без адреса и слово "http" ссылками не считаются.
        assert!(found_urls("http:// и https и ftp://x").is_empty());
    }

    #[test]
    fn link_under_the_pointer_is_found_by_character() {
        let line = "кириллица https://пример.рф/путь конец";
        let start = line.chars().position(|char| char == 'h').unwrap();
        let end = start + "https://пример.рф/путь".chars().count();
        assert_eq!(url_at(line, start), Some((start, end)));
        assert_eq!(url_at(line, end - 1), Some((start, end)));
        assert_eq!(url_at(line, end), None);
        assert_eq!(url_at(line, 0), None);
    }
}
