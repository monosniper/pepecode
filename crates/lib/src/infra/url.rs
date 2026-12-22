//! Поиск ссылок `http://`, `https://` и `file://` в строке текста.

/// Схемы, с которых начинаются ссылки.
const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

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
            .find(|scheme| starts(&chars[index..], scheme))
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

fn starts(chars: &[char], scheme: &str) -> bool {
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
    while end > 0 {
        let last_char = url[end - 1];
        let opening = match last_char {
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => None,
        };
        let is_trailing = match opening {
            Some(opening) => {
                let count = |char| url[..end].iter().filter(|&&other| other == char).count();
                count(last_char) > count(opening)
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

    fn found(line: &str) -> Vec<String> {
        let chars: Vec<char> = line.chars().collect();

        (urls(line).into_iter())
            .map(|(start, end)| chars[start..end].iter().collect())
            .collect()
    }

    #[test]
    fn links_are_found_without_trailing_punctuation() {
        assert_eq!(
            found("см. https://example.com/a?b=1."),
            ["https://example.com/a?b=1"]
        );
        assert_eq!(
            found("// (https://wiki.ru/Foo_(bar)), дальше"),
            ["https://wiki.ru/Foo_(bar)"]
        );
        assert_eq!(
            found("$url = 'http://localhost:8080/api';"),
            ["http://localhost:8080/api"]
        );
        assert_eq!(
            found("[ADR](https://git.example.ru/adr/14)"),
            ["https://git.example.ru/adr/14"]
        );
        assert_eq!(found("<a href=\"HTTPS://x.io/\">"), ["HTTPS://x.io/"]);
        assert_eq!(
            found("file:///home/u/план.md, и всё"),
            ["file:///home/u/план.md"]
        );
        assert_eq!(
            found("две: http://a.b http://c.d!"),
            ["http://a.b", "http://c.d"]
        );
        // Одна схема без адреса и слово "http" ссылками не считаются.
        assert!(found("http:// и https и ftp://x").is_empty());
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
