//! Варианты без языкового сервера: слова и фразы открытого файла и строк вокруг курсора,
//! сокращения по первым буквам слов.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Snapshot, is_word};

use super::Candidate;
use crate::text::{UiText, t};

/// Слова файла ищутся в стольких строках выше и ниже курсора.
const NEARBY_LINES: usize = 2000;
/// Пояснение у фразы кода, развёрнутой из сокращения.
pub const PHRASE: &str = t(UiText::PhraseKind);
/// Сокращение фразы - от двух до стольких букв.
const ABBREVIATION: usize = 6;

/// Для чего найдены фразы: файл, ревизия текста, строка и набранное.
pub(super) type PhraseKey = (PathBuf, u64, usize, String);

/// Фразы строк текста: фраза, отступ строки и сколько раз она так встретилась.
type Table = HashMap<String, HashMap<usize, usize>>;

/// Строки вокруг курсора активной вкладки без строки курсора: файл, строка курсора и число
/// строк файла. Пока набор идёт в одной строке, они не меняются, и их фразы и слова
/// не пересобираются на каждую букву. Правка другой строки без смены их числа и строки курсора
/// (замена всех, правка Claude) оставляет прежние фразы и слова до ухода со строки.
type NearKey = (PathBuf, usize, usize);

/// Кэш фраз дополнения.
#[derive(Default)]
pub struct PhraseCache {
    /// Последние найденные фразы и то, для чего они найдены.
    pub last: Option<(PhraseKey, Vec<Candidate>)>,
    /// Фразы показанных не активными вкладок по пути: для ревизии текста.
    pub(super) tables: HashMap<PathBuf, (u64, Arc<Table>)>,
    /// Фразы строк вокруг курсора активной вкладки.
    pub near: Option<(NearKey, Arc<Table>)>,
    /// Слова строк вокруг курсора активной вкладки, без повторов.
    pub words: Option<(NearKey, Arc<Vec<String>>)>,
}

impl std::fmt::Debug for PhraseCache {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("PhraseCache")
    }
}

/// Фразы кода, которые сокращает набранное (`pf` - `public function`): каждое слово фразы
/// начинается со своего куска сокращения. Фразы - подряд идущие слова из строчных букв в начале
/// строк текстов `texts`; чаще встречающиеся выше, строки с отступом курсора весят втрое. Только
/// в начале строки (`before` - строка до курсора); на тот же текст, строку и набор (`key`) - без
/// пересчёта; фразы текстов кэшируются по номеру, показанного `active` - по строке `line`.
pub fn phrases(
    (texts, active, line): (&[&Snapshot], &Path, usize),
    phrasing: &mut PhraseCache,
    key: PhraseKey,
    before: &str,
) -> Vec<Candidate> {
    if let Some((known, found)) = &phrasing.last
        && *known == key
    {
        return found.clone();
    }
    let prefix = key.3.as_str();
    let indent = before.len() - prefix.len();
    let at_start = before[..indent].chars().all(char::is_whitespace);
    let letters = prefix.chars().all(|sign| sign.is_ascii_lowercase());
    if !at_start || !letters || !(2..=ABBREVIATION).contains(&prefix.len()) {
        return Vec::new();
    }
    let all = tables(texts, (active, line), phrasing);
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

    let found: Vec<Candidate> = (found.into_iter().take(5))
        .map(|(phrase, _)| plain(phrase, true))
        .collect();
    phrasing.last = Some((key.clone(), found.clone()));

    found
}

/// Фразы строк текстов `texts`: у показанного `active` - строк вокруг строки курсора `line`.
fn tables(
    texts: &[&Snapshot],
    (active, line): (&Path, usize),
    phrasing: &mut PhraseCache,
) -> Vec<Arc<Table>> {
    let table = |text: &Snapshot, lines: std::ops::Range<usize>, skip: Option<usize>| {
        let mut table = Table::new();
        for line in lines.filter(|&line| Some(line) != skip) {
            count_phrases(&mut table, &text.line(line));
        }

        table
    };
    let tables = &mut phrasing.tables;
    tables.retain(|path, _| texts.iter().any(|text| text.path() == path));
    let mut all = Vec::with_capacity(texts.len());
    for text in texts {
        if text.path() == active {
            let key = near(text, line);
            let found = match &phrasing.near {
                Some((known, found)) if *known == key => Arc::clone(found),
                _ => {
                    let middle = key.1;
                    let lines =
                        middle.saturating_sub(NEARBY_LINES)..(middle + NEARBY_LINES).min(key.2);
                    let found = Arc::new(table(text, lines, Some(middle)));
                    phrasing.near = Some((key, Arc::clone(&found)));
                    found
                }
            };
            all.push(found);
            continue;
        }
        let revision = text.revision();
        let known = tables
            .get(text.path())
            .filter(|(known, _)| *known == revision);
        let found = match known {
            Some((_, found)) => Arc::clone(found),
            None => {
                let found = Arc::new(table(text, 0..NEARBY_LINES.min(text.line_count()), None));
                tables.insert(text.path().to_owned(), (revision, Arc::clone(&found)));
                found
            }
        };
        all.push(found);
    }

    all
}

/// Вариант без сервера: слово файла или фраза кода (`phrase`, после неё - пробел).
fn plain(text: String, phrase: bool) -> Candidate {
    Candidate {
        label: text.clone(),
        hint: String::new(),
        filter: text.clone(),
        text,
        caret: None,
        from: None,
        keyword: phrase,
        phrase,
        kind: None,
        edits: Vec::new(),
    }
}

/// Добавляет в `table` фразы строки `text`: подряд идущие слова из строчных букв в её начале,
/// от двух слов.
fn count_phrases(table: &mut Table, text: &str) {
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

/// Строки вокруг строки `line` текста `text`.
fn near(text: &Snapshot, line: usize) -> NearKey {
    (text.path().to_owned(), line, text.line_count())
}

/// Варианты без языкового сервера: слова текста `text` рядом со строкой курсора `line`,
/// начинающиеся с набранного. Слова строк вокруг строки курсора берутся из кэша, строки курсора -
/// заново.
pub fn words(
    text: &Snapshot,
    line: usize,
    prefix: &str,
    cache: &mut PhraseCache,
) -> Vec<Candidate> {
    let cache = &mut cache.words;
    if prefix.chars().count() < 2 {
        return Vec::new();
    }
    let key = near(text, line);
    let around = match cache {
        Some((known, around)) if *known == key => Arc::clone(around),
        _ => {
            let lines = line.saturating_sub(NEARBY_LINES)..(line + NEARBY_LINES).min(key.2);
            let mut seen = HashSet::new();
            for index in lines.filter(|&index| index != line) {
                let text = text.line(index);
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
    let own = text.line(line);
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

    found.into_iter().map(|word| plain(word, false)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let open = |path| pepe_core::Buffer::open(path).unwrap().snapshot();
        let texts = [open(&one), open(&two)];
        let texts = [&texts[0], &texts[1]];
        let mut phrasing = PhraseCache::default();
        // Другой номер текста в ключе: фразы ищутся заново, а не берутся последние.
        let labels = |phrasing: &mut _, revision| {
            let key = (one.clone(), revision, 0, "pf".to_owned());
            let found = phrases((&texts, &one, 0), phrasing, key, "    pf");
            found.into_iter().map(|item| item.label).collect::<Vec<_>>()
        };
        // Строка с отступом курсора весит втрое: "public function" (3 + 1) выше "private" (2).
        assert_eq!(
            labels(&mut phrasing, 1),
            ["public function", "private function"]
        );
        let cached = Arc::clone(&phrasing.tables[&two].1);
        let near = Arc::clone(&phrasing.near.as_ref().unwrap().1);
        labels(&mut phrasing, 2);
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
