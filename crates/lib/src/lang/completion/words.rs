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
const MAX_ABBREVIATION_LETTERS: usize = 6;

/// Для чего найдены фразы: файл, ревизия текста, строка и набранное.
pub(super) type PhraseKey = (PathBuf, u64, usize, String);

/// Фразы строк текста: фраза, отступ строки и сколько раз она так встретилась.
type Table = HashMap<String, HashMap<usize, usize>>;

/// Строки вокруг курсора активной вкладки без строки курсора: файл, строка курсора и число
/// строк файла. Пока набор идёт в одной строке, они не меняются, и их фразы и слова
/// не пересобираются на каждую букву. Правка другой строки без смены их числа и строки курсора
/// (замена всех, правка Claude) оставляет прежние фразы и слова до ухода со строки.
type NearKey = (PathBuf, usize, usize);

/// Кэш фраз и слов дополнения.
#[derive(Default)]
pub struct PhraseCache {
    /// Последние найденные фразы и то, для чего они найдены.
    pub last: Option<(PhraseKey, Vec<Candidate>)>,
    /// Фразы текстов остальных областей по пути файла и ревизия текста, для которой они собраны.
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
/// начинается со своего куска сокращения. Фразой считаются идущие подряд слова из строчных букв
/// в начале строки одного из текстов `texts`. Чаще встречающиеся фразы стоят выше, причём строки
/// с отступом курсора весят втрое. Сокращение разворачивается только в начале строки, поэтому
/// перед ним в `line_before_caret` может быть лишь отступ. Для прежнего ключа `key` возвращается
/// последний ответ. Собранные фразы кэшируются: у активного текста `active_path` - пока курсор
/// стоит на строке `line`, у остальных - пока не сменится ревизия.
pub fn phrases(
    (texts, active_path, line): (&[&Snapshot], &Path, usize),
    cache: &mut PhraseCache,
    key: PhraseKey,
    line_before_caret: &str,
) -> Vec<Candidate> {
    if let Some((cached_key, cached_phrases)) = &cache.last
        && *cached_key == key
    {
        return cached_phrases.clone();
    }
    let prefix = key.3.as_str();
    let indent = line_before_caret.len() - prefix.len();
    let is_line_start = line_before_caret[..indent].chars().all(char::is_whitespace);
    let is_lowercase = prefix.chars().all(|sign| sign.is_ascii_lowercase());
    if !is_line_start || !is_lowercase || !(2..=MAX_ABBREVIATION_LETTERS).contains(&prefix.len()) {
        return Vec::new();
    }
    let phrase_tables = tables(texts, (active_path, line), cache);
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (phrase, indents) in phrase_tables.iter().flat_map(|table| table.iter()) {
        let words: Vec<&str> = phrase.split(' ').collect();
        if !abbreviates(prefix, &words) {
            continue;
        }
        let weight = |(&phrase_indent, &count): (&usize, &usize)| {
            if phrase_indent == indent {
                3 * count
            } else {
                count
            }
        };
        *counts.entry(phrase).or_default() += indents.iter().map(weight).sum::<usize>();
    }
    let mut ranked_phrases: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(phrase, count)| (phrase.to_owned(), count))
        .collect();
    ranked_phrases.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let candidates: Vec<Candidate> = (ranked_phrases.into_iter().take(5))
        .map(|(phrase, _)| local_candidate(phrase, true))
        .collect();
    cache.last = Some((key.clone(), candidates.clone()));

    candidates
}

/// Фразы строк каждого из текстов `texts`; у активного `active_path` берутся только строки вокруг
/// строки курсора `line`.
fn tables(
    texts: &[&Snapshot],
    (active_path, line): (&Path, usize),
    cache: &mut PhraseCache,
) -> Vec<Arc<Table>> {
    let phrases_of_lines =
        |text: &Snapshot, lines: std::ops::Range<usize>, skipped_line: Option<usize>| {
            let mut table = Table::new();
            for line in lines.filter(|&line| Some(line) != skipped_line) {
                count_phrases(&mut table, &text.line(line));
            }

            table
        };
    let cached_tables = &mut cache.tables;
    cached_tables.retain(|path, _| texts.iter().any(|text| text.path() == path));
    let mut tables = Vec::with_capacity(texts.len());
    for text in texts {
        if text.path() == active_path {
            let near_key = near_key(text, line);
            let table = match &cache.near {
                Some((cached_key, table)) if *cached_key == near_key => Arc::clone(table),
                _ => {
                    let caret_line = near_key.1;
                    let lines = caret_line.saturating_sub(NEARBY_LINES)
                        ..(caret_line + NEARBY_LINES).min(near_key.2);
                    let table = Arc::new(phrases_of_lines(text, lines, Some(caret_line)));
                    cache.near = Some((near_key, Arc::clone(&table)));
                    table
                }
            };
            tables.push(table);
            continue;
        }
        let revision = text.revision();
        let cached_revision = cached_tables
            .get(text.path())
            .filter(|(cached_revision, _)| *cached_revision == revision);
        let table = match cached_revision {
            Some((_, table)) => Arc::clone(table),
            None => {
                let table = Arc::new(phrases_of_lines(
                    text,
                    0..NEARBY_LINES.min(text.line_count()),
                    None,
                ));
                cached_tables.insert(text.path().to_owned(), (revision, Arc::clone(&table)));
                table
            }
        };
        tables.push(table);
    }

    tables
}

/// Вариант без сервера: слово файла или фраза кода (`is_phrase`, после неё - пробел).
fn local_candidate(text: String, is_phrase: bool) -> Candidate {
    Candidate {
        label: text.clone(),
        hint: String::new(),
        filter: text.clone(),
        text,
        caret: None,
        from: None,
        keyword: is_phrase,
        phrase: is_phrase,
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

/// Делится ли `abbreviation` на непустые куски, с которых по порядку начинаются все слова `words`.
pub(super) fn abbreviates(abbreviation: &str, words: &[&str]) -> bool {
    let Some((word, rest)) = words.split_first() else {
        return abbreviation.is_empty();
    };
    (1..=abbreviation.len().min(word.len()))
        .filter(|&length| word.starts_with(&abbreviation[..length]))
        .any(|length| abbreviates(&abbreviation[length..], rest))
}

/// Строки вокруг строки `line` текста `text`.
fn near_key(text: &Snapshot, line: usize) -> NearKey {
    (text.path().to_owned(), line, text.line_count())
}

/// Варианты без языкового сервера: слова текста `text` рядом со строкой курсора `line`,
/// начинающиеся с набранного. Слова строк вокруг строки курсора берутся из кэша, строки курсора -
/// заново.
pub fn words(
    text: &Snapshot,
    line: usize,
    prefix: &str,
    phrase_cache: &mut PhraseCache,
) -> Vec<Candidate> {
    let phrase_cache = &mut phrase_cache.words;
    if prefix.chars().count() < 2 {
        return Vec::new();
    }
    let key = near_key(text, line);
    let near_words = match phrase_cache {
        Some((cached_key, near_words)) if *cached_key == key => Arc::clone(near_words),
        _ => {
            let lines = line.saturating_sub(NEARBY_LINES)..(line + NEARBY_LINES).min(key.2);
            let mut unique_words = HashSet::new();
            for index in lines.filter(|&index| index != line) {
                let text = text.line(index);
                for word in text.split(|sign: char| !is_word(sign)) {
                    if !word.is_empty() && !unique_words.contains(word) {
                        unique_words.insert(word.to_owned());
                    }
                }
            }
            let near_words = Arc::new(unique_words.into_iter().collect::<Vec<_>>());
            *phrase_cache = Some((key, Arc::clone(&near_words)));
            near_words
        }
    };
    let prefix_letters: Vec<char> = prefix.chars().flat_map(char::to_lowercase).collect();
    // Регистр не важен; буквы сравниваются по одной, чтобы не заводить строку на каждое слово.
    let has_prefix = |word: &str| {
        let mut letters = word.chars().flat_map(char::to_lowercase);
        prefix_letters
            .iter()
            .all(|sign| letters.next() == Some(*sign))
    };
    let caret_words = text.line(line);
    let caret_words = caret_words.split(|sign: char| !is_word(sign));
    let mut listed_words = HashSet::new();
    let mut matched_words = Vec::new();
    for word in (near_words.iter().map(String::as_str)).chain(caret_words) {
        if word.len() > prefix.len() && has_prefix(word) && listed_words.insert(word) {
            matched_words.push(word.to_owned());
        }
    }
    // Сначала совпавшие с регистром набранного, затем короткие.
    let rank = |word: &String| (!word.starts_with(prefix), word.len());
    matched_words.sort_by(|left, right| rank(left).cmp(&rank(right)).then_with(|| left.cmp(right)));

    matched_words
        .into_iter()
        .map(|word| local_candidate(word, false))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_of_other_tabs_are_counted_once_per_text() {
        let directory = crate::infra::util::TempDir::new("phrases");
        let (first_path, second_path) = (directory.join("a.php"), directory.join("b.php"));
        std::fs::write(&first_path, "\n    public function a\n").unwrap();
        std::fs::write(
            &second_path,
            "public function b\nprivate function c\nprivate function d\n",
        )
        .unwrap();
        let open_snapshot = |path| pepe_core::Buffer::open(path).unwrap().snapshot();
        let texts = [open_snapshot(&first_path), open_snapshot(&second_path)];
        let texts = [&texts[0], &texts[1]];
        let mut cache = PhraseCache::default();
        // Другой номер текста в ключе: фразы ищутся заново, а не берутся последние.
        let labels = |cache: &mut _, revision| {
            let key = (first_path.clone(), revision, 0, "pf".to_owned());
            let candidates = phrases((&texts, &first_path, 0), cache, key, "    pf");
            candidates
                .into_iter()
                .map(|item| item.label)
                .collect::<Vec<_>>()
        };
        // Строка с отступом курсора весит втрое: "public function" (3 + 1) выше "private" (2).
        assert_eq!(
            labels(&mut cache, 1),
            ["public function", "private function"]
        );
        let other_table = Arc::clone(&cache.tables[&second_path].1);
        let near_table = Arc::clone(&cache.near.as_ref().unwrap().1);
        labels(&mut cache, 2);
        assert!(Arc::ptr_eq(&other_table, &cache.tables[&second_path].1));
        assert!(Arc::ptr_eq(&near_table, &cache.near.as_ref().unwrap().1));
        assert!(!cache.tables.contains_key(&first_path));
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
