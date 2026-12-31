//! Просмотры запросов на слияние в каталоге состояния. Все лежат в одном файле, каждый под строкой
//! `review <ссылка на запрос>`; ниже - строки сеанса. Каталог копии, где запрос смотрели, записан в
//! самом просмотре: в другой копии пути переносятся в неё.

use std::{ops::Range, path::Path};

use super::{path_bytes, projects::MAX_RECENT_PROJECTS};

/// Файл просмотров в каталоге состояния.
pub const REVIEWS_FILE: &str = "reviews";
/// Сколько просмотров помнится.
pub const MAX_REVIEWS: usize = 50;

/// Файл каталога состояния о запросах, открытых вместо своих проектов: на строке ссылка на запрос и
/// корень проекта.
pub const OPEN_REVIEWS_FILE: &str = "open-reviews";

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

/// Ссылка и корень проекта в каждой строке файла открытых запросов.
fn open_reviews(content: &[u8]) -> impl Iterator<Item = (&str, &[u8])> {
    content.split(|&byte| byte == b'\n').filter_map(|line| {
        let space = line.iter().position(|&byte| byte == b' ')?;

        Some((
            std::str::from_utf8(&line[..space]).ok()?,
            &line[space + 1..],
        ))
    })
}

/// Ссылка на запрос, открытый вместо проекта `root`.
pub fn open_review<'a>(content: &'a [u8], root: &Path) -> Option<&'a str> {
    let root = path_bytes(root);

    open_reviews(content).find_map(|(link, project)| (project == root).then_some(link))
}

/// Файл открытых запросов, где вместо проекта `root` открыт запрос `link`; `None` - открыт сам
/// проект.
pub fn with_open_review(content: &[u8], root: &Path, link: Option<&str>) -> Vec<u8> {
    let root = &*path_bytes(root);
    let others = open_reviews(content).filter(|(_, project)| *project != root);
    let lines = link.map(|link| (link, root)).into_iter().chain(others);

    lines
        .take(MAX_RECENT_PROJECTS)
        .flat_map(|(link, project)| [link.as_bytes(), b" ", project, b"\n"].concat())
        .collect()
}

/// Строки сеанса, пути которых перенесены из каталога `old_root` в `new_root`. Путь стоит в строке
/// последним.
pub fn moved(text: &[u8], old_root: &Path, new_root: &Path) -> Vec<u8> {
    let (old_root, new_root) = (path_bytes(old_root), path_bytes(new_root));
    let without_slash = |root| <[u8]>::strip_suffix(root, b"/").unwrap_or(root);
    let (old_root, new_root) = (without_slash(&old_root), without_slash(&new_root));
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
    fn every_project_has_its_own_open_request() {
        let (first, second) = (Path::new("/дом/а б"), Path::new("/дом/а"));
        let content = with_open_review(b"", first, Some("https://h/1"));
        let content = with_open_review(&content, second, Some("https://h/2"));
        assert_eq!(open_review(&content, first), Some("https://h/1"));
        assert_eq!(open_review(&content, second), Some("https://h/2"));
        let content = with_open_review(&content, first, Some("https://h/3"));
        assert_eq!(open_review(&content, first), Some("https://h/3"));
        let content = with_open_review(&content, first, None);
        assert_eq!(open_review(&content, first), None);
        assert_eq!(open_review(&content, second), Some("https://h/2"));
        let split = Path::new("/дом\n/а");
        let content = with_open_review(&content, split, Some("л"));
        assert_eq!(open_review(&content, split), Some("л"));
        assert_eq!(open_review(&content, second), Some("https://h/2"));
        let mut content = Vec::new();
        for index in 0..=MAX_RECENT_PROJECTS {
            let root = format!("/{index}");
            content = with_open_review(&content, Path::new(&root), Some("л"));
        }
        assert_eq!(open_review(&content, Path::new("/0")), None, "давний");
        assert_eq!(open_review(&content, Path::new("/1")), Some("л"));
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
    fn paths_with_line_breaks_move_too() {
        let (old_root, new_root) = (Path::new("/к\n1"), Path::new("/м\n2"));
        let text = crate::session::file_view_states::entry("tab", &old_root.join("a\nb"));
        let expected = crate::session::file_view_states::entry("tab", &new_root.join("a\nb"));
        assert_eq!(moved(&text, old_root, new_root), expected);
    }

    #[test]
    fn ranges_are_read_back() {
        for ranges in [vec![], vec![3..10, 0..2]] {
            assert_eq!(parse_ranges(&ranges_text(&ranges)), ranges);
        }
        assert_eq!(parse_ranges("5-3,x,1-2,4-9"), [1..2, 4..9]);
    }
}
