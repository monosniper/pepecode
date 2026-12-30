//! Просмотры запросов на слияние в каталоге состояния. Все лежат в одном файле, каждый под строкой
//! `review <ссылка на запрос>`; ниже - строки сеанса. Каталог копии, где запрос смотрели, записан в
//! самом просмотре: в другой копии пути переносятся в неё.

use std::{ops::Range, path::Path};

use crate::platform::bytes;

/// Файл просмотров в каталоге состояния.
pub const REVIEWS_FILE: &str = "reviews";
/// Сколько просмотров помнится.
pub const MAX_REVIEWS: usize = 50;

const HEADER: &[u8] = b"review ";

/// Просмотры по порядку: ссылка и строки сеанса.
fn reviews(content: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut reviews: Vec<(&[u8], &[u8])> = Vec::new();
    let mut start = 0;
    for line in content.split_inclusive(|&byte| byte == b'\n') {
        let end = start + line.len();
        match (line.strip_prefix(HEADER), reviews.last_mut()) {
            (Some(link), _) => {
                reviews.push((link.strip_suffix(b"\n").unwrap_or(link), &content[end..end]));
            }
            (None, Some((_, text))) => *text = &content[end - line.len() - text.len()..end],
            // До первого просмотра строк не бывает.
            (None, None) => {}
        }
        start = end;
    }

    reviews
}

/// Строки сеанса запроса `link` из файла просмотров.
pub fn review<'a>(content: &'a [u8], link: &str) -> Option<&'a [u8]> {
    let mut reviews = reviews(content).into_iter();

    reviews.find_map(|(known_link, text)| (known_link == link.as_bytes()).then_some(text))
}

/// Файл просмотров, где запрос `link` стоит первым, а самые давние забыты.
pub fn with_review(content: &[u8], link: &str, text: &[u8]) -> Vec<u8> {
    let others = reviews(content).into_iter();
    let others = others.filter(|(known_link, _)| *known_link != link.as_bytes());
    let mut new_content = Vec::new();
    for (link, text) in [(link.as_bytes(), text)]
        .into_iter()
        .chain(others)
        .take(MAX_REVIEWS)
    {
        new_content.extend(HEADER);
        new_content.extend(link);
        new_content.push(b'\n');
        new_content.extend(text);
    }

    new_content
}

/// Строки сеанса, пути которых перенесены из каталога `old_root` в `new_root`. Путь стоит в строке
/// последним.
pub fn moved(text: &[u8], old_root: &Path, new_root: &Path) -> Vec<u8> {
    fn without_slash(root: &Path) -> &[u8] {
        let root = bytes(root.as_os_str());

        root.strip_suffix(b"/").unwrap_or(root)
    }

    let (old_root, new_root) = (without_slash(old_root), without_slash(new_root));
    let mut moved_text = Vec::with_capacity(text.len());
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        let place = (0..line.len()).find(|&index| {
            let rest = line[index..].strip_prefix(b" ");
            let rest = rest.and_then(|rest| rest.strip_prefix(old_root));

            rest.is_some_and(|rest| matches!(rest.first(), None | Some(b'/' | b'\n')))
        });
        match place {
            Some(space) => {
                moved_text.extend(&line[..=space]);
                moved_text.extend(new_root);
                moved_text.extend(&line[space + 1 + old_root.len()..]);
            }
            None => moved_text.extend(line),
        }
    }

    moved_text
}

/// Промежутки строк одним словом: `3-10,20-30`; без промежутков - `-`.
pub fn ranges_text(ranges: &[Range<usize>]) -> String {
    let ranges: Vec<String> = (ranges.iter())
        .map(|range| format!("{}-{}", range.start, range.end))
        .collect();

    match ranges.is_empty() {
        true => "-".to_owned(),
        false => ranges.join(","),
    }
}

/// Промежутки из слова, записанного `ranges_text`; испорченные пропускаются.
pub fn parse_ranges(text: &str) -> Vec<Range<usize>> {
    let ranges = text.split(',').filter_map(|range| {
        let (start, end) = range.split_once('-')?;

        Some(start.parse().ok()?..end.parse().ok()?)
    });

    ranges.filter(|range| !range.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviews_are_kept_by_link_and_the_oldest_are_forgotten() {
        let link = |index: usize| format!("https://h/a/-/merge_requests/{index}");
        let mut content = Vec::new();
        for index in 0..MAX_REVIEWS + 3 {
            let text = format!("tab /к/{index}\nhidden\n");
            content = with_review(&content, &link(index), text.as_bytes());
        }
        assert_eq!(review(&content, &link(2)), None);
        assert_eq!(
            review(&content, &link(3)),
            Some("tab /к/3\nhidden\n".as_bytes())
        );
        content = with_review(&content, &link(3), b"");
        assert_eq!(review(&content, &link(3)), Some(&b""[..]));
        assert_eq!(
            review(&content, &link(4)),
            Some("tab /к/4\nhidden\n".as_bytes())
        );
        content = with_review(&content, &link(100), b"new\n");
        assert_eq!(review(&content, &link(4)), None, "самый давний");
        assert!(review(&content, &link(3)).is_some());
        // Номер запроса не путается с началом другого.
        assert_eq!(
            review(&content, &link(10)),
            Some("tab /к/10\nhidden\n".as_bytes())
        );
        assert_eq!(review(&content, "https://h/a/-/merge_requests/1"), None);
    }

    #[test]
    fn paths_move_to_another_copy() {
        let text = "tab /к/view-1/a б\nplace 1.2-1.2;0.0;0;0; /к/view-1/c\ndir /к/view-1\n\
                    pane 1 /к/view-10/d\ntab /другое/view-1/e\nhidden\n";
        let expected = "tab /м/view-2/a б\nplace 1.2-1.2;0.0;0;0; /м/view-2/c\ndir /м/view-2\n\
                        pane 1 /к/view-10/d\ntab /другое/view-1/e\nhidden\n";
        let moved_text = moved(
            text.as_bytes(),
            Path::new("/к/view-1"),
            Path::new("/м/view-2"),
        );
        assert_eq!(String::from_utf8(moved_text).unwrap(), expected);
        let moved_text = moved(
            text.as_bytes(),
            Path::new("/к/view-1/"),
            Path::new("/м/view-2/"),
        );
        assert_eq!(String::from_utf8(moved_text).unwrap(), expected);
    }

    #[test]
    fn ranges_are_read_back() {
        for ranges in [vec![], vec![3..10, 0..2]] {
            assert_eq!(parse_ranges(&ranges_text(&ranges)), ranges);
        }
        assert_eq!(parse_ranges("5-3,x,1-2,4-9"), [1..2, 4..9]);
    }
}
