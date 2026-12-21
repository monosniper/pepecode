//! Нечёткий поиск набранного в строке - один на весь редактор: поиск файла, быстрый
//! поиск в списках, ветки, автодополнение, подсказка об опечатке. Без учёта регистра; набранное
//! с заглавными ставит выше строки с тем же регистром.

pub use pepe_ui::util::byte;

/// Совпадение: очки (больше - лучше) и подсвечиваемые участки, номера символов.
#[derive(Debug, PartialEq)]
pub struct Match {
    pub score: i32,
    pub marks: Vec<(usize, usize)>,
}

impl Match {
    /// Номера совпавших символов: участки `marks` по одному символу.
    pub fn letters(&self) -> Vec<usize> {
        self.marks.iter().flat_map(|&(from, to)| from..to).collect()
    }
}

/// Набранное, подготовленное один раз на запрос: строчными и с признаком заглавных.
#[derive(Debug)]
pub struct FuzzyQuery<'a> {
    typed: &'a str,
    typed_letters: Vec<char>,
    upper: bool,
}

impl<'a> FuzzyQuery<'a> {
    pub fn new(typed: &'a str) -> Self {
        Self {
            typed,
            typed_letters: lower(typed),
            upper: typed.chars().any(char::is_uppercase),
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
        if let Some(found) = self.find(name) {
            return Some(found.score);
        }

        self.find(path).map(|found| found.score - 3000)
    }
}

/// Находит `typed` в `text`. По убыванию: начало строки, подстрока, куски с начал слов
/// (`TOTPServ` - `TOTPSomethingService`, меньше кусков - выше), буквы по порядку. Внутри
/// ступени короче строка - выше. Пустое набранное подходит ко всему.
pub fn find(typed: &str, text: &str) -> Option<Match> {
    FuzzyQuery::new(typed).find(text)
}

fn find_prepared(query: &FuzzyQuery, text: &str) -> Option<Match> {
    let wanted = &query.typed_letters;
    // Дешёвый отсев: буквы набранного должны идти в строке по порядку - иначе ни одна ступень
    // не подойдёт.
    if !subsequence(wanted, text) {
        return None;
    }
    let letters = lower(text);
    let short = -(letters.len() as i32);
    let exact = match query.upper && text.contains(query.typed) {
        true => 500,
        false => 0,
    };
    let found = |score: i32, marks| {
        Some(Match {
            score: score + short + exact,
            marks,
        })
    };
    if wanted.is_empty() {
        return found(0, Vec::new());
    }
    if letters.starts_with(wanted) {
        return found(5000, vec![(0, wanted.len())]);
    }
    if let Some(at) = (letters.windows(wanted.len())).position(|window| window == wanted.as_slice())
    {
        return found(4000, vec![(at, at + wanted.len())]);
    }
    let raw: Vec<char> = text.chars().collect();
    if let Some(pieces) = camel_case_parts(wanted, &raw, &letters) {
        return found(3500 - 10 * pieces.len() as i32, pieces);
    }
    let (letters_score, marks) = in_order(wanted, &letters)?;

    found(3000 + letters_score, marks)
}

/// Идут ли символы `wanted` в `text` строчными по порядку: без выделения памяти.
fn subsequence(wanted: &[char], text: &str) -> bool {
    let mut letters = text.chars().map(lowercase);

    wanted
        .iter()
        .all(|sign| letters.any(|letter| letter == *sign))
}

fn lowercase(sign: char) -> char {
    sign.to_lowercase().next().unwrap_or(sign)
}
/// Сколько правок (вставка, удаление, замена, перестановка соседних символов) отделяет `typed`
/// от начала `name`; `None` - больше допустимого: одна правка на каждые четыре символа, не
/// меньше одной.
pub fn typo_distance(typed: &str, name: &str) -> Option<usize> {
    let (typed, name) = (lower(typed), lower(name));
    let limit = (typed.len() / 4).max(1);
    // Начало имени длиной с набранное плюс-минус допуск: набранное - начало имени.
    let lengths = typed.len().saturating_sub(limit)..=(typed.len() + limit).min(name.len());

    lengths
        .map(|length| distance(&typed, &name[..length]))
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

/// Куски `wanted` (строчными) в строке `raw` (`text` - она же строчными), каждый новый - с начала
/// слова: горб CamelCase, после разделителя или на границе цифр. Кусков как можно меньше;
/// `None` - так не складывается.
fn camel_case_parts(wanted: &[char], raw: &[char], text: &[char]) -> Option<Vec<(usize, usize)>> {
    let start = |at: usize| {
        let Some(&before) = at.checked_sub(1).and_then(|at| raw.get(at)) else {
            return true;
        };
        let sign = raw[at];
        let next_lower = raw.get(at + 1).is_some_and(|next| next.is_lowercase());
        !before.is_alphanumeric()
            || (before.is_numeric() != sign.is_numeric())
            || (sign.is_uppercase() && (before.is_lowercase() || next_lower))
    };
    // best(i, j): меньше всего кусков, чтобы уложить wanted[i..], когда wanted[i] стоит на
    // text[j]; usize::MAX - нельзя. Строка i таблицы - m + 1 клеток.
    let (n, m) = (wanted.len(), text.len());
    let mut best = vec![usize::MAX; n * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    let starts: Vec<bool> = (0..m).map(start).collect();
    // after[k]: лучший новый кусок для wanted[i + 1] с начала слова не раньше k.
    let mut after = vec![usize::MAX; m + 2];
    for i in (0..n).rev() {
        if i + 1 < n {
            for k in (0..m).rev() {
                let here = match starts[k] {
                    true => best[at(i + 1, k)].saturating_add(1),
                    false => usize::MAX,
                };
                after[k] = here.min(after[k + 1]);
            }
        }
        for j in (0..m).rev() {
            if text[j] != wanted[i] {
                continue;
            }
            // Следующий символ - сразу за этим (тот же кусок) или с начала слова дальше.
            best[at(i, j)] = match i + 1 == n {
                true => 0,
                false => best[at(i + 1, j + 1)].min(after[j + 2]),
            };
        }
    }
    let first = (0..m)
        .filter(|&j| starts[j] && best[at(0, j)] != usize::MAX)
        .min_by_key(|&j| best[at(0, j)])?;
    let mut pieces = vec![(first, first + 1)];
    let (mut i, mut j) = (0, first);
    while i + 1 < n {
        let left = best[at(i, j)];
        let next = match best[at(i + 1, j + 1)] {
            cost if cost == left => j + 1,
            _ => {
                ((j + 2)..m).find(|&k| starts[k] && best[at(i + 1, k)].saturating_add(1) == left)?
            }
        };
        match pieces.last_mut() {
            Some(piece) if piece.1 == next => piece.1 += 1,
            _ => pieces.push((next, next + 1)),
        }
        (i, j) = (i + 1, next);
    }

    Some(pieces)
}

/// Символы `wanted` в `text` по порядку (обе строчными): очки за плотность (подряд и с начала
/// слова - выше) и совпавшие участки.
fn in_order(wanted: &[char], text: &[char]) -> Option<(i32, Vec<(usize, usize)>)> {
    let mut next = wanted.iter().peekable();
    let (mut score, mut marks) = (0, Vec::<(usize, usize)>::new());
    for (at, sign) in text.iter().enumerate() {
        if next.peek() != Some(&sign) {
            continue;
        }
        match marks.last_mut() {
            Some(mark) if mark.1 == at => {
                mark.1 += 1;
                score += 5;
            }
            _ => {
                marks.push((at, at + 1));
                score += 1;
            }
        }
        if at == 0 || !text[at - 1].is_alphanumeric() {
            score += 3;
        }
        next.next();
    }

    next.peek().is_none().then_some((score, marks))
}

/// Не больше `limit` имён из `names`, подходящих к набранному `typed`, лучшие первыми; при
/// равных - короче и раньше по алфавиту. Если буквы по порядку не нашлись нигде, а `typos`, -
/// имена файлов, близкие к набранному: возможно, в нём опечатка.
pub fn rank<'a>(names: &'a [String], typed: &str, typos: bool, limit: usize) -> Vec<&'a String> {
    let query = FuzzyQuery::new(typed);
    let scored = names
        .iter()
        .filter_map(|file| Some((query.path(file)?, file)));
    let mut scored: Vec<_> = scored.collect();
    if scored.is_empty() && typed.chars().count() >= 3 && typos {
        let close = names.iter().filter_map(|file| {
            let name = file.rsplit('/').next().unwrap_or(file);
            let distance = typo_distance(typed, name)?;

            Some((-(distance as i32), file))
        });
        scored = close.collect();
    }
    let order = |a: &(i32, &String), b: &(i32, &String)| {
        (b.0.cmp(&a.0))
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    };
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, order);
        scored.truncate(limit);
    }
    scored.sort_by(order);

    scored.into_iter().map(|(_, file)| file).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(typed: &str, path: &str) -> Option<i32> {
        FuzzyQuery::new(typed).path(path)
    }

    #[test]
    fn steps_go_from_prefix_to_scattered_letters() {
        let score = |typed, text| find(typed, text).map(|found| found.score);
        assert!(score("Serv", "ServiceA") > score("Serv", "UserService"));
        assert!(score("serv", "xServiceA") > score("serv", "SomethingEvaluator"));
        // Куски с начал слов: TOTPServ - TOTP и Serv, без Something.
        let found = find("TOTPServ", "TOTPSomethingService.php").unwrap();
        assert_eq!(found.marks, [(0, 4), (13, 17)]);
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
            find("ABC", "abc").map(|found| found.letters()),
            Some(vec![0, 1, 2])
        );
        assert_eq!(score("аб", "аб"), score("ab", "ab"));
    }

    #[test]
    fn file_name_beats_directories() {
        let deep = "app/src/Security/src/Service/MFA/TOTPSecretEncryptor.php";
        assert!(path("TOTP", deep) > path("TOTP", "app/src/tests/output/ping.php"));
        assert!(path("TOTP", deep) > path("TOTP", "app/totp/Service.php"));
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
