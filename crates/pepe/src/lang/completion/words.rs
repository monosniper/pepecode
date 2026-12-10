//! Варианты без языкового сервера: слова и фразы открытого файла и строк вокруг курсора,
//! сокращения по первым буквам слов.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use pepe_core::{Editor, is_word};

use super::Item;
use crate::text::{Text, t};

/// Слова файла ищутся в стольких строках выше и ниже курсора.
const NEAR: usize = 2000;
/// Пояснение у фразы кода, развёрнутой из сокращения.
pub(super) const PHRASE: &str = t(Text::PhraseKind);
/// Сокращение фразы - от двух до стольких букв.
const ABBREVIATION: usize = 6;

/// Для чего найдены фразы: файл, ревизия текста, строка и набранное.
type PhraseKey = (PathBuf, u64, usize, String);

/// Фразы строк текста: фраза, отступ строки и сколько раз она так встретилась.
type Table = HashMap<String, HashMap<usize, usize>>;

/// Строки вокруг курсора активной вкладки без строки курсора: файл, строка курсора и число
/// строк файла. Пока набор идёт в одной строке, они не меняются, и их фразы и слова
/// не пересобираются на каждую букву. Правка другой строки без смены их числа и строки курсора
/// (замена всех, правка Claude) оставляет прежние фразы и слова до ухода со строки.
type NearKey = (PathBuf, usize, usize);

/// Кэш фраз дополнения.
#[derive(Default)]
pub(crate) struct PhraseCache {
    /// Последние найденные фразы и то, для чего они найдены.
    pub(super) last: Option<(PhraseKey, Vec<Item>)>,
    /// Фразы показанных не активными вкладок по пути: для ревизии текста.
    pub(super) tables: HashMap<PathBuf, (u64, Arc<Table>)>,
    /// Фразы строк вокруг курсора активной вкладки.
    pub(super) near: Option<(NearKey, Arc<Table>)>,
    /// Слова строк вокруг курсора активной вкладки, без повторов.
    pub(super) words: Option<(NearKey, Arc<Vec<String>>)>,
}

/// Фразы кода, которые сокращает набранное `prefix` (`pf` - `public function`, `prf` -
/// `private function` и `protected function`): каждое слово фразы начинается со своего куска
/// сокращения. Фразы - подряд идущие слова из строчных букв в начале строк открытых файлов;
/// чаще встречающиеся идут выше, строки с тем же отступом, что у курсора, весят втрое.
/// Только в начале строки: `before` - текст строки до курсора. Фразы неактивных вкладок
/// берутся из `phrasing` и считаются заново, только когда их текст изменился, фразы активной -
/// когда курсор ушёл на другую строку или число строк изменилось.
pub(super) fn phrases(
    tabs: &[Editor],
    active: usize,
    phrasing: &mut PhraseCache,
    before: &str,
    prefix: &str,
) -> Vec<Item> {
    let indent = before.len() - prefix.len();
    let at_start = before[..indent].chars().all(char::is_whitespace);
    let letters = prefix.chars().all(|sign| sign.is_ascii_lowercase());
    if !at_start || !letters || !(2..=ABBREVIATION).contains(&prefix.len()) {
        return Vec::new();
    }
    let table = |editor: &Editor, lines: std::ops::Range<usize>, skip: Option<usize>| {
        let buffer = editor.buffer();
        let mut table = Table::new();
        for line in lines.filter(|&line| Some(line) != skip) {
            tally(&mut table, &buffer.line(line, 0..buffer.line_len(line)));
        }

        table
    };
    let tables = &mut phrasing.tables;
    tables.retain(|path, _| tabs.iter().any(|editor| editor.buffer().path() == path));
    let mut all = Vec::with_capacity(tabs.len());
    for (index, editor) in tabs.iter().enumerate() {
        let buffer = editor.buffer();
        if index == active {
            let key = near(editor);
            let found = match &phrasing.near {
                Some((known, found)) if *known == key => Arc::clone(found),
                _ => {
                    let middle = key.1;
                    let lines = middle.saturating_sub(NEAR)..(middle + NEAR).min(key.2);
                    let found = Arc::new(table(editor, lines, Some(middle)));
                    phrasing.near = Some((key, Arc::clone(&found)));
                    found
                }
            };
            all.push(found);
            continue;
        }
        let revision = buffer.revision();
        let known = tables
            .get(buffer.path())
            .filter(|(known, _)| *known == revision);
        let found = match known {
            Some((_, found)) => Arc::clone(found),
            None => {
                let found = Arc::new(table(editor, 0..NEAR.min(buffer.line_count()), None));
                tables.insert(buffer.path().to_owned(), (revision, Arc::clone(&found)));
                found
            }
        };
        all.push(found);
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (phrase, indents) in all.iter().flat_map(|table| table.iter()) {
        let words: Vec<&str> = phrase.split(' ').collect();
        if !abbreviates(prefix, &words) {
            continue;
        }
        let weight = |(&at, &count): (&usize, &usize)| if at == indent { 3 * count } else { count };
        *counts.entry(phrase).or_default() += indents.iter().map(weight).sum::<usize>();
    }
    let mut found: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(phrase, count)| (phrase.to_owned(), count))
        .collect();
    found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    found
        .into_iter()
        .take(5)
        .map(|(phrase, _)| Item {
            label: phrase.clone(),
            hint: String::new(),
            filter: phrase.clone(),
            text: phrase,
            caret: None,
            from: None,
            keyword: true,
            phrase: true,
            kind: None,
            edits: Vec::new(),
        })
        .collect()
}

/// Добавляет в `table` фразы строки `text`: подряд идущие слова из строчных букв в её начале,
/// от двух слов.
fn tally(table: &mut Table, text: &str) {
    let body = text.trim_start();
    let indent = text.len() - body.len();
    let mut phrase = String::new();
    let words = body
        .split(' ')
        .take_while(|word| !word.is_empty() && word.chars().all(|sign| sign.is_ascii_lowercase()));
    for (index, word) in words.enumerate() {
        if index > 0 {
            phrase.push(' ');
        }
        phrase.push_str(word);
        if index > 0 {
            *table
                .entry(phrase.clone())
                .or_default()
                .entry(indent)
                .or_default() += 1;
        }
    }
}

/// Делится ли `abbreviation` на непустые куски, с которых по порядку начинаются все `words`.
pub(super) fn abbreviates(abbreviation: &str, words: &[&str]) -> bool {
    let Some((word, rest)) = words.split_first() else {
        return abbreviation.is_empty();
    };
    (1..=abbreviation.len().min(word.len()))
        .filter(|&take| word.starts_with(&abbreviation[..take]))
        .any(|take| abbreviates(&abbreviation[take..], rest))
}

/// Строки вокруг курсора вкладки `editor`.
fn near(editor: &Editor) -> NearKey {
    let buffer = editor.buffer();

    (
        buffer.path().to_owned(),
        editor.cursor().line,
        buffer.line_count(),
    )
}

/// Варианты без языкового сервера: слова файла рядом с курсором, начинающиеся с набранного.
/// Слова строк вокруг строки курсора берутся из `cache`, строки курсора - заново.
pub(super) fn words(
    editor: &Editor,
    prefix: &str,
    cache: &mut Option<(NearKey, Arc<Vec<String>>)>,
) -> Vec<Item> {
    if prefix.chars().count() < 2 {
        return Vec::new();
    }
    let buffer = editor.buffer();
    let key = near(editor);
    let line = key.1;
    let around = match cache {
        Some((known, around)) if *known == key => Arc::clone(around),
        _ => {
            let lines = line.saturating_sub(NEAR)..(line + NEAR).min(key.2);
            let mut seen = HashSet::new();
            for index in lines.filter(|&index| index != line) {
                let text = buffer.line(index, 0..buffer.line_len(index));
                for word in text.split(|sign: char| !is_word(sign)) {
                    if !word.is_empty() && !seen.contains(word) {
                        seen.insert(word.to_owned());
                    }
                }
            }
            let around = Arc::new(seen.into_iter().collect::<Vec<_>>());
            *cache = Some((key, Arc::clone(&around)));
            around
        }
    };
    let wanted: Vec<char> = prefix.chars().flat_map(char::to_lowercase).collect();
    // Начинается ли слово с набранного без учёта регистра - без строк на каждое слово.
    let starts = |word: &str| {
        let mut letters = word.chars().flat_map(char::to_lowercase);
        wanted.iter().all(|sign| letters.next() == Some(*sign))
    };
    let own = buffer.line(line, 0..buffer.line_len(line));
    let own = own.split(|sign: char| !is_word(sign));
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for word in (around.iter().map(String::as_str)).chain(own) {
        if word.len() > prefix.len() && starts(word) && seen.insert(word) {
            found.push(word.to_owned());
        }
    }
    // Сначала совпавшие с регистром набранного, затем короткие.
    let rank = |word: &String| (!word.starts_with(prefix), word.len());
    found.sort_by(|one, other| rank(one).cmp(&rank(other)).then_with(|| one.cmp(other)));

    found
        .into_iter()
        .map(|word| Item {
            label: word.clone(),
            hint: String::new(),
            filter: word.clone(),
            text: word,
            caret: None,
            from: None,
            keyword: false,
            phrase: false,
            kind: None,
            edits: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::Cursor;

    /// Время фраз и слов на букву в UI-потоке:
    /// `PEPE_COMPLETE_FILE=<файл> cargo test --release -- --ignored --nocapture phrase_`.
    #[test]
    #[ignore = "нужен файл на диске"]
    fn phrase_and_word_time_per_letter() {
        let Ok(file) = std::env::var("PEPE_COMPLETE_FILE") else {
            return;
        };
        let mut editor = Editor::new(pepe_core::Buffer::open(std::path::Path::new(&file)).unwrap());
        let middle = editor.buffer().line_count() / 2;
        let cursor = Cursor {
            line: middle,
            column: 0,
        };
        editor.apply(pepe_core::Command::Place {
            cursor,
            select: false,
        });
        let tabs = [editor];
        let measure = |name: &str, work: &dyn Fn(&str)| {
            let mut times: Vec<f64> = ["pu", "pub", "publ", "pf", "prf", "re"]
                .iter()
                .flat_map(|prefix| std::iter::repeat_n(prefix, 50))
                .map(|prefix| {
                    let started = std::time::Instant::now();
                    work(prefix);
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let (median, p99) = (times[times.len() / 2], times[times.len() * 99 / 100]);
            println!("{name}: медиана {median:.3} мс, p99 {p99:.3} мс");
        };
        let phrase = |phrasing: &mut PhraseCache, prefix: &str| {
            let before = format!("    {prefix}");
            std::hint::black_box(phrases(&tabs, 0, phrasing, &before, prefix));
        };
        measure(
            "фразы, первая буква в строке",
            &|prefix| {
                phrase(&mut PhraseCache::default(), prefix);
            },
        );
        let warm = std::cell::RefCell::new(PhraseCache::default());
        phrase(&mut warm.borrow_mut(), "pu");
        measure("фразы, следующие буквы", &|prefix| {
            phrase(&mut warm.borrow_mut(), prefix);
        });
        measure(
            "слова, первая буква в строке",
            &|prefix| {
                std::hint::black_box(words(&tabs[0], prefix, &mut None));
            },
        );
        let warm = std::cell::RefCell::new(None);
        words(&tabs[0], "pu", &mut warm.borrow_mut());
        measure("слова, следующие буквы", &|prefix| {
            std::hint::black_box(words(&tabs[0], prefix, &mut warm.borrow_mut()));
        });
    }

    #[test]
    fn phrases_of_other_tabs_are_counted_once_per_text() {
        let place = crate::infra::util::TempDir::new("phrases");
        let (one, two) = (place.join("a.php"), place.join("b.php"));
        std::fs::write(&one, "\n    public function a\n").unwrap();
        std::fs::write(
            &two,
            "public function b\nprivate function c\nprivate function d\n",
        )
        .unwrap();
        let open = |path| Editor::new(pepe_core::Buffer::open(path).unwrap());
        let tabs = [open(&one), open(&two)];
        let mut phrasing = PhraseCache::default();
        let labels = |phrasing: &mut _| {
            let found = phrases(&tabs, 0, phrasing, "    pf", "pf");
            found.into_iter().map(|item| item.label).collect::<Vec<_>>()
        };
        // Строка с отступом курсора весит втрое: "public function" (3 + 1) выше "private" (2).
        assert_eq!(
            labels(&mut phrasing),
            ["public function", "private function"]
        );
        let cached = Arc::clone(&phrasing.tables[&two].1);
        let near = Arc::clone(&phrasing.near.as_ref().unwrap().1);
        labels(&mut phrasing);
        assert!(Arc::ptr_eq(&cached, &phrasing.tables[&two].1));
        assert!(Arc::ptr_eq(&near, &phrasing.near.as_ref().unwrap().1));
        assert!(!phrasing.tables.contains_key(&one));
    }

    #[test]
    fn abbreviation_takes_a_piece_of_every_word() {
        assert!(abbreviates("pf", &["public", "function"]));
        assert!(abbreviates("prf", &["private", "function"]));
        assert!(abbreviates("prf", &["protected", "function"]));
        assert!(abbreviates("psf", &["public", "static", "function"]));
        assert!(!abbreviates("pf", &["public", "static", "function"]));
        assert!(!abbreviates("pfx", &["public", "function"]));
    }
}
