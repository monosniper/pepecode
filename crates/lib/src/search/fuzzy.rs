//! Нечёткий поиск набранного в строке. Он один на весь редактор: им ищут файлы, ветки и строки
//! списков, сужают автодополнение и находят опечатки. Регистр не учитывается, но если в набранном
//! есть заглавные, строки с тем же регистром стоят выше.

pub use pepe_ui::util::byte;

/// Совпадение: очки (больше - лучше) и подсвечиваемые участки, номера символов.
#[derive(Debug, PartialEq)]
pub struct Match {
    pub score: i32,
    pub marks: Vec<(usize, usize)>,
}

impl Match {
    /// Номера совпавших символов.
    pub fn letters(&self) -> Vec<usize> {
        self.marks
            .iter()
            .flat_map(|&(start, end)| start..end)
            .collect()
    }
}

/// Набранное, подготовленное один раз на весь запрос; `upper` - в нём есть заглавные.
#[derive(Debug)]
pub struct FuzzyQuery<'a> {
    typed_text: &'a str,
    typed_letters: Vec<char>,
    upper: bool,
}

impl<'a> FuzzyQuery<'a> {
    pub fn new(typed_text: &'a str) -> Self {
        Self {
            typed_text,
            typed_letters: lower(typed_text),
            upper: typed_text.chars().any(char::is_uppercase),
        }
    }

    /// Находит набранное в `text`: см. `find`.
    pub fn find(&self, text: &str) -> Option<Match> {
        find_prepared(self, text)
    }

    /// Находит набранное в пути файла: совпадение в имени файла всегда выше совпадения
    /// в каталогах.
    pub fn path(&self, path: &str) -> Option<i32> {
        let name = path.rsplit('/').next().unwrap_or(path);
        if let Some(fuzzy_match) = self.find(name) {
            return Some(fuzzy_match.score);
        }

        self.find(path).map(|fuzzy_match| fuzzy_match.score - 3000)
    }
}

/// Находит `typed_text` в `text`. Выше всего ценится совпадение с начала строки, затем подстрока,
/// затем куски с начал слов (`TOTPServ` - `TOTPSomethingService`; чем меньше кусков, тем выше),
/// ниже всего - буквы, идущие по порядку. При совпадении одного вида выше короткая строка. Пустое
/// набранное подходит ко всему.
pub fn find(typed_text: &str, text: &str) -> Option<Match> {
    FuzzyQuery::new(typed_text).find(text)
}

fn find_prepared(query: &FuzzyQuery, text: &str) -> Option<Match> {
    let query_letters = &query.typed_letters;
    // Дешёвый отсев: если буквы набранного не идут в строке по порядку, не подойдёт ни один вид
    // совпадения.
    if !is_subsequence(query_letters.iter().copied(), text, false) {
        return None;
    }
    let text_letters = lower(text);
    let length_penalty = -(text_letters.len() as i32);
    let case_bonus = match query.upper && text.contains(query.typed_text) {
        true => 500,
        false => 0,
    };
    let match_with = |score: i32, marks| {
        Some(Match {
            score: score + length_penalty + case_bonus,
            marks,
        })
    };
    if query_letters.is_empty() {
        return match_with(0, Vec::new());
    }
    if text_letters.starts_with(query_letters) {
        return match_with(5000, vec![(0, query_letters.len())]);
    }
    if let Some(start) = (text_letters.windows(query_letters.len()))
        .position(|window| window == query_letters.as_slice())
    {
        return match_with(4000, vec![(start, start + query_letters.len())]);
    }
    let original: Vec<char> = text.chars().collect();
    if let Some(pieces) = camel_case_parts(query_letters, &original, &text_letters) {
        return match_with(3500 - 10 * pieces.len() as i32, pieces);
    }
    let (letters_score, marks) = match_in_order(query_letters, &text_letters)?;

    match_with(3000 + letters_score, marks)
}

/// Идут ли буквы `typed_text` по порядку в `text`, а при `from_start` - с первой его буквы. Регистр
/// не учитывается.
pub fn is_in_order(typed_text: &str, text: &str, from_start: bool) -> bool {
    is_subsequence(typed_text.chars().map(lowercase), text, from_start)
}

/// Идут ли строчные символы `query_letters` по порядку в `text`, приведённом к строчным, а при
/// `from_start` - с первого. Памяти не выделяет.
fn is_subsequence(
    mut query_letters: impl Iterator<Item = char>,
    text: &str,
    from_start: bool,
) -> bool {
    let mut text_letters = text.chars().map(lowercase);
    if from_start
        && let Some(first) = query_letters.next()
        && text_letters.next() != Some(first)
    {
        return false;
    }

    query_letters.all(|sign| text_letters.any(|letter| letter == sign))
}

fn lowercase(sign: char) -> char {
    sign.to_lowercase().next().unwrap_or(sign)
}

/// Сколько правок (вставка, удаление, замена, перестановка соседних символов) отделяет `typed_text`
/// от начала `name`. `None` - правок больше, чем допустимо: по одной на каждые четыре символа, но
/// не меньше одной.
pub fn typo_distance(typed_text: &str, name: &str) -> Option<usize> {
    let (typed_text, name) = (lower(typed_text), lower(name));
    let limit = (typed_text.len() / 4).max(1);
    // Набранное сравнивается с началом имени, длина которого отличается не больше чем на допуск.
    let lengths =
        typed_text.len().saturating_sub(limit)..=(typed_text.len() + limit).min(name.len());

    lengths
        .map(|length| distance(&typed_text, &name[..length]))
        .min()
        .filter(|&distance| distance <= limit)
}

/// Расстояние Дамерау - Левенштейна между `a` и `b`.
pub fn distance(a: &[char], b: &[char]) -> usize {
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }

    rows[a.len()][b.len()]
}

/// Символы строки строчными, по одному на символ: номера символов совпадают с исходной строкой.
pub fn lower(text: &str) -> Vec<char> {
    text.chars().map(lowercase).collect()
}

/// Раскладывает `query` на куски, которые стоят в строке `original` с начал слов: с горба
/// CamelCase, после разделителя или на границе цифр. Кусков берётся как можно меньше; `None` - так
/// не раскладывается. `query` и `text` (та же строка) - строчными.
fn camel_case_parts(
    query: &[char],
    original: &[char],
    text: &[char],
) -> Option<Vec<(usize, usize)>> {
    let is_word_start = |index: usize| {
        let Some(&previous) = index.checked_sub(1).and_then(|index| original.get(index)) else {
            return true;
        };
        let current = original[index];
        let is_next_lowercase = original
            .get(index + 1)
            .is_some_and(|next| next.is_lowercase());
        !previous.is_alphanumeric()
            || (previous.is_numeric() != current.is_numeric())
            || (current.is_uppercase() && (previous.is_lowercase() || is_next_lowercase))
    };
    // `fewest_pieces[cell(i, j)]` - сколько ещё кусков нужно начать, чтобы уложить `query[i..]`,
    // когда `query[i]` стоит на `text[j]`; `usize::MAX` - уложить нельзя.
    let (query_length, text_length) = (query.len(), text.len());
    let mut fewest_pieces = vec![usize::MAX; query_length * (text_length + 1)];
    let cell = |query_index: usize, text_index: usize| query_index * (text_length + 1) + text_index;
    let word_starts: Vec<bool> = (0..text_length).map(is_word_start).collect();
    // `fewest_in_rest[k]` - то же для следующего символа `query`, если он начинает новый кусок на
    // `text[k]` или дальше.
    let mut fewest_in_rest = vec![usize::MAX; text_length + 2];
    for query_index in (0..query_length).rev() {
        if query_index + 1 < query_length {
            for start_index in (0..text_length).rev() {
                let from_here = match word_starts[start_index] {
                    true => fewest_pieces[cell(query_index + 1, start_index)].saturating_add(1),
                    false => usize::MAX,
                };
                fewest_in_rest[start_index] = from_here.min(fewest_in_rest[start_index + 1]);
            }
        }
        for text_index in (0..text_length).rev() {
            if text[text_index] != query[query_index] {
                continue;
            }
            // Следующий символ стоит либо сразу за этим, в том же куске, либо дальше, в начале
            // слова.
            fewest_pieces[cell(query_index, text_index)] = match query_index + 1 == query_length {
                true => 0,
                false => fewest_pieces[cell(query_index + 1, text_index + 1)]
                    .min(fewest_in_rest[text_index + 2]),
            };
        }
    }
    let first_index = (0..text_length)
        .filter(|&text_index| {
            word_starts[text_index] && fewest_pieces[cell(0, text_index)] != usize::MAX
        })
        .min_by_key(|&text_index| fewest_pieces[cell(0, text_index)])?;
    let mut pieces = vec![(first_index, first_index + 1)];
    let (mut query_index, mut text_index) = (0, first_index);
    while query_index + 1 < query_length {
        let pieces_left = fewest_pieces[cell(query_index, text_index)];
        let next_index = match fewest_pieces[cell(query_index + 1, text_index + 1)] {
            cost if cost == pieces_left => text_index + 1,
            _ => ((text_index + 2)..text_length).find(|&start_index| {
                word_starts[start_index]
                    && fewest_pieces[cell(query_index + 1, start_index)].saturating_add(1)
                        == pieces_left
            })?,
        };
        match pieces.last_mut() {
            Some(piece) if piece.1 == next_index => piece.1 += 1,
            _ => pieces.push((next_index, next_index + 1)),
        }
        (query_index, text_index) = (query_index + 1, next_index);
    }

    Some(pieces)
}

/// Находит символы `query_letters` по порядку в `text_letters` (обе строчными). Возвращает
/// совпавшие участки и очки: больше даётся символам, идущим подряд и стоящим в начале слова.
fn match_in_order(
    query_letters: &[char],
    text_letters: &[char],
) -> Option<(i32, Vec<(usize, usize)>)> {
    let mut remaining_letters = query_letters.iter().peekable();
    let (mut score, mut marks) = (0, Vec::<(usize, usize)>::new());
    for (index, sign) in text_letters.iter().enumerate() {
        if remaining_letters.peek() != Some(&sign) {
            continue;
        }
        match marks.last_mut() {
            Some(mark) if mark.1 == index => {
                mark.1 += 1;
                score += 5;
            }
            _ => {
                marks.push((index, index + 1));
                score += 1;
            }
        }
        if index == 0 || !text_letters[index - 1].is_alphanumeric() {
            score += 3;
        }
        remaining_letters.next();
    }

    remaining_letters.peek().is_none().then_some((score, marks))
}

/// Не больше `limit` имён из `names`, подходящих к набранному `typed_text`: лучшие первыми, при
/// равных очках выше короткое и раннее по алфавиту. Если не подошло ни одно, а `allow_typos`
/// включён, возвращает имена файлов, близкие к набранному: возможно, в нём опечатка. Как только
/// `is_stale` скажет, что ответ не нужен, перебор прекращается, и список пуст.
pub fn rank<'a>(
    names: &'a [String],
    typed_text: &str,
    allow_typos: bool,
    limit: usize,
    is_stale: &dyn Fn() -> bool,
) -> Vec<&'a String> {
    /// Через сколько имён проверяется, нужен ли ещё ответ.
    const NAMES_PER_CHECK: usize = 1024;
    let query = FuzzyQuery::new(typed_text);
    let fresh_names = || {
        let names = names.iter().enumerate();
        names
            .take_while(|(index, _)| index % NAMES_PER_CHECK != 0 || !is_stale())
            .map(|(_, file)| file)
    };
    let scored_names = fresh_names().filter_map(|file| Some((query.path(file)?, file)));
    let mut scored_names: Vec<_> = scored_names.collect();
    if scored_names.is_empty() && typed_text.chars().count() >= 3 && allow_typos {
        let similar_names = fresh_names().filter_map(|file| {
            let name = file.rsplit('/').next().unwrap_or(file);
            let distance = typo_distance(typed_text, name)?;

            Some((-(distance as i32), file))
        });
        scored_names = similar_names.collect();
    }
    if is_stale() {
        return Vec::new();
    }
    let by_score = |a: &(i32, &String), b: &(i32, &String)| {
        (b.0.cmp(&a.0))
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    };
    if scored_names.len() > limit {
        scored_names.select_nth_unstable_by(limit, by_score);
        scored_names.truncate(limit);
    }
    scored_names.sort_by(by_score);

    scored_names.into_iter().map(|(_, file)| file).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(typed_text: &str, path: &str) -> Option<i32> {
        FuzzyQuery::new(typed_text).path(path)
    }

    #[test]
    fn unneeded_ranking_stops_halfway() {
        let names: Vec<String> = (0..10_000).map(|index| format!("a{index}")).collect();
        let checks = std::cell::Cell::new(0);
        let is_stale = || {
            checks.set(checks.get() + 1);

            checks.get() > 2
        };
        assert!(rank(&names, "нет такого", true, 5, &is_stale).is_empty());
        assert!(checks.get() < 6, "проверок: {}", checks.get());
        assert_eq!(rank(&names, "a77", true, 1, &|| false), ["a77"]);
    }

    #[test]
    fn steps_go_from_prefix_to_scattered_letters() {
        let score = |typed_text, text| find(typed_text, text).map(|fuzzy_match| fuzzy_match.score);
        assert!(score("Serv", "ServiceA") > score("Serv", "UserService"));
        assert!(score("serv", "xServiceA") > score("serv", "SomethingEvaluator"));
        // Куски с начал слов: TOTPServ - TOTP и Serv, без Something.
        let fuzzy_match = find("TOTPServ", "TOTPSomethingService.php").unwrap();
        assert_eq!(fuzzy_match.marks, [(0, 4), (13, 17)]);
        assert_eq!(find("ab", "xaxb").unwrap().letters(), [1, 3]);
        assert!(score("TOTPServ", "TOTPSomethingService") > score("TOTPServ", "TOTPxSxexrxv"));
        assert!(score("TOTPServ", "TOTPService.php") > score("TOTPServ", "TOTPSomethingService"));
        // Буквы по порядку - последняя ступень, с участками.
        assert_eq!(find("ab", "xaxb").unwrap().marks, [(1, 2), (3, 4)]);
        assert_eq!(find("xyz", "abc"), None);
        // Заглавными набрано - точный регистр выше; строчными - регистр не важен.
        assert!(score("TOTP", "TOTPService") > score("TOTP", "TotpService"));
        assert_eq!(score("totp", "TOTPService"), score("totp", "TotpService"));
        assert_eq!(
            find("ABC", "abc").map(|fuzzy_match| fuzzy_match.letters()),
            Some(vec![0, 1, 2])
        );
        assert_eq!(score("аб", "аб"), score("ab", "ab"));
    }

    #[test]
    fn file_name_beats_directories() {
        let deep_path = "app/src/Security/src/Service/MFA/TOTPSecretEncryptor.php";
        assert!(path("TOTP", deep_path) > path("TOTP", "app/src/tests/output/ping.php"));
        assert!(path("TOTP", deep_path) > path("TOTP", "app/totp/Service.php"));
        assert!(path("app", "src/app.rs") > path("app", "assets/pepe.desktop"));
        assert!(path("paint", "src/paint.rs") > path("paint", "src/paint/chrome.rs"));
        assert!(path("отчёт", "доки/отчёт.md") > path("отчёт", "о/т/ч/ё/т.md"));
        assert_eq!(path("xyz", "src/app.rs"), None);
    }

    #[test]
    fn name_with_a_typo_is_still_found() {
        assert_eq!(
            typo_distance("Brodcast", "BroadcastingService.php"),
            Some(1)
        );
        assert_eq!(typo_distance("servcie", "ServiceProvider.php"), Some(1));
        assert_eq!(typo_distance("bcast", "BroadcastingService.php"), None);
        assert_eq!(typo_distance("xyzzy", "BroadcastingService.php"), None);
    }
}
