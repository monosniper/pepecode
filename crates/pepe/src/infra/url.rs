//! Ссылки в тексте: адреса `http://`, `https://`, `file://` в строке; открытие ссылки.

use crate::chrome::notice::msg::NoticeMsg;
use crate::text::Phrase;

/// Ссылка `url` - программе по умолчанию, не дожидаясь её: строка статуса - "открывается" или
/// ошибка.
pub(crate) fn open(url: &str) -> NoticeMsg {
    match crate::platform::open(std::ffi::OsStr::new(url)) {
        Ok(()) => NoticeMsg::Show(Phrase::Opening(&url).to_string()),
        Err(error) => NoticeMsg::Fail(error),
    }
}

/// Начала ссылок.
const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

/// Ссылки строки `line`: начало и конец в символах. Ссылка кончается на пробеле, кавычке,
/// угловой скобке или обратной кавычке; хвостовые точка, запятая, двоеточие и подобные знаки,
/// а также закрывающие скобка или кавычка без пары в ссылке в неё не входят.
pub fn urls(line: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let Some(scheme) = SCHEMES.iter().find(|scheme| starts(&chars[at..], scheme)) else {
            at += 1;
            continue;
        };
        let start = at;
        let mut end = at + scheme.chars().count();
        while end < chars.len() && !stops(chars[end]) {
            end += 1;
        }
        end = trim(&chars[start..end]) + start;
        if end > start + scheme.chars().count() {
            found.push((start, end));
        }
        at = end.max(at + 1);
    }

    found
}

/// Ссылка строки `line`, на символе `column` которой стоит указатель.
pub fn url_at(line: &str, column: usize) -> Option<(usize, usize)> {
    urls(line)
        .into_iter()
        .find(|&(start, end)| (start..end).contains(&column))
}

fn starts(chars: &[char], scheme: &str) -> bool {
    let mut chars = chars.iter();
    scheme.chars().all(|sign| {
        chars
            .next()
            .is_some_and(|known| known.eq_ignore_ascii_case(&sign))
    })
}

fn stops(sign: char) -> bool {
    sign.is_whitespace() || matches!(sign, '"' | '\'' | '<' | '>' | '`')
}

/// Длина ссылки `url` без хвостовой пунктуации и закрывающих скобок без пары.
fn trim(url: &[char]) -> usize {
    let mut end = url.len();
    while end > 0 {
        let last = url[end - 1];
        let open = match last {
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => None,
        };
        let cut = match open {
            Some(open) => {
                let count = |sign| url[..end].iter().filter(|&&known| known == sign).count();
                count(last) > count(open)
            }
            None => matches!(last, '.' | ',' | ';' | ':' | '!' | '?'),
        };
        if !cut {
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
        let start = line.chars().position(|sign| sign == 'h').unwrap();
        let end = start + "https://пример.рф/путь".chars().count();
        assert_eq!(url_at(line, start), Some((start, end)));
        assert_eq!(url_at(line, end - 1), Some((start, end)));
        assert_eq!(url_at(line, end), None);
        assert_eq!(url_at(line, 0), None);
    }
}
