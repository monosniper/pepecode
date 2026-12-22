//! Сравнение двух наборов итогов словами.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io,
    path::Path,
};

use crate::{DrawnEntry, Frame};

/// Больше строк на одно расхождение не печатается.
const MAX_DIFF_LINES: usize = 12;

/// Итог сравнения: рассказ и совпало ли всё.
#[derive(Debug, Default)]
pub struct Comparison {
    pub lines: Vec<String>,
    pub same: bool,
}

/// Сравнивает каталоги итогов: `accepted` - принятые, `actual` - проверяемый.
pub fn compare(accepted: &Path, actual: &Path) -> io::Result<Comparison> {
    let mut verdict = Comparison {
        lines: Vec::new(),
        same: true,
    };
    let mut frames = 0;
    let records = names(accepted, actual)?;
    for (record, sides) in &records {
        if let Some(side) = missing(*sides) {
            verdict.add_failure(format!("{record}: записи нет в {side}"));
            continue;
        }
        let (accepted, actual) = (accepted.join(record), actual.join(record));
        for (file, sides) in names(&accepted, &actual)? {
            let name = file.strip_suffix(".points");
            if let Some(side) = missing(sides) {
                verdict.add_failure(format!("{record}: {file} нет в {side}"));
            } else if let Some(name) = name {
                frames += 1;
                if same_bytes(&accepted, &actual, name)? {
                    continue;
                }
                let read = |dir: &Path| -> io::Result<(String, Vec<DrawnEntry>)> {
                    let fingerprint = fs::read_to_string(dir.join(format!("{name}.points")))?;

                    Ok((fingerprint, Frame::list(dir, name)?))
                };
                verdict.frame(
                    &format!("{record}, кадр {name}"),
                    &read(&accepted)?,
                    &read(&actual)?,
                );
            } else if file.ends_with(".txt") {
                let read = |dir: &Path| fs::read_to_string(dir.join(&file));
                verdict.text(record, &read(&accepted)?, &read(&actual)?);
            }
        }
    }
    let records = records.len();
    if records == 0 {
        verdict.add_failure("записей нет".into());
    }
    let end = match verdict.same {
        true => "СОВПАЛО",
        false => "РАЗОШЛОСЬ",
    };
    let told = format!("{end}: записей {records}, кадров {frames}");
    verdict.lines.push(told);

    Ok(verdict)
}

/// Имена из двух каталогов и в каких они есть.
fn names(accepted: &Path, actual: &Path) -> io::Result<Vec<(String, (bool, bool))>> {
    let list = |dir: &Path| -> io::Result<BTreeSet<String>> {
        fs::read_dir(dir)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    };
    let (accepted, actual) = (list(accepted)?, list(actual)?);

    Ok((accepted.union(&actual))
        .map(|name| {
            (
                name.clone(),
                (accepted.contains(name), actual.contains(name)),
            )
        })
        .collect())
}

/// Файлы кадра `name` одинаковы побайтно: разбирать их незачем.
fn same_bytes(accepted: &Path, actual: &Path, name: &str) -> io::Result<bool> {
    for end in ["points", "list"] {
        let file = format!("{name}.{end}");
        if !actual.join(&file).exists()
            || fs::read(accepted.join(&file))? != fs::read(actual.join(&file))?
        {
            return Ok(false);
        }
    }

    Ok(true)
}

fn missing(sides: (bool, bool)) -> Option<&'static str> {
    match sides {
        (true, true) => None,
        (false, _) => Some("эталоне"),
        (_, false) => Some("проверяемом"),
    }
}

impl Comparison {
    fn add_failure(&mut self, line: String) {
        self.lines.push(line);
        self.same = false;
    }

    /// Кадры: размер и отпечаток точек, список нарисованного.
    fn frame(
        &mut self,
        title: &str,
        accepted: &(String, Vec<DrawnEntry>),
        actual: &(String, Vec<DrawnEntry>),
    ) {
        let size = |fingerprint: &str| {
            fingerprint
                .rsplit_once(' ')
                .map(|(size, _)| size.to_owned())
        };
        let sizes =
            [&accepted.0, &actual.0].map(|fingerprint| size(fingerprint).unwrap_or_default());
        if sizes[0] != sizes[1] {
            return self.add_failure(format!("{title}: размер {} -> {}", sizes[0], sizes[1]));
        }
        let changes = changes(&accepted.1, &actual.1);
        let told: Vec<&str> = changes
            .iter()
            .map(|change| change.description.as_str())
            .collect();
        if accepted.0 != actual.0 {
            self.add_failure(format!("{title}: точки другие"));
            match told.is_empty() {
                true => self.lines.push("    элементы списка одинаковые".into()),
                false => self.lines.extend(first_lines(&told, "    ")),
            }
        } else if !told.is_empty() {
            // Элементы без следа в точках - закрашенное поверх: кадр от них не разошёлся.
            let count = told.len();
            self.lines.push(format!(
                "{title}: список другой, точки те же, элементов {count}"
            ));
            self.lines.extend(first_lines(&told, "    "));
        } else if accepted.1 != actual.1 {
            self.lines
                .push(format!("{title}: порядок рисования другой, точки те же"));
        }
    }

    fn text(&mut self, record: &str, accepted: &str, actual: &str) {
        let (accepted, actual) = (states(accepted), states(actual));
        let none = BTreeMap::new();
        let mut before = (&none, &none);
        for at in 0..accepted.len().max(actual.len()) {
            let (Some((step, accepted)), Some((other, actual))) =
                (accepted.get(at), actual.get(at))
            else {
                return self.add_failure(format!(
                    "{record}: шагов {} и {}",
                    accepted.len(),
                    actual.len()
                ));
            };
            if step != other {
                return self.add_failure(format!("{record}: другой шаг {at}: {step} -> {other}"));
            }
            let names: BTreeSet<&str> = accepted.keys().chain(actual.keys()).copied().collect();
            let of = |(accepted, actual): (&State, &State), name: &str| {
                [accepted, actual].map(|fields| fields.get(name).cloned().unwrap_or("нет".into()))
            };
            let told: Vec<String> = (names.into_iter())
                .filter(|name| of((accepted, actual), name) != of(before, name))
                .map(|name| (name, of((accepted, actual), name)))
                .filter(|(_, [accepted, actual])| accepted != actual)
                .map(|(name, [accepted, actual])| {
                    let (accepted, actual) = difference_excerpts(&accepted, &actual);
                    format!("{name}: {accepted} -> {actual}")
                })
                .collect();
            before = (accepted, actual);
            if !told.is_empty() {
                self.add_failure(format!("{record}, шаг {at} `{step}`:"));
                let told: Vec<&str> = told.iter().map(String::as_str).collect();
                self.lines.extend(first_lines(&told, "    "));
            }
        }
    }
}

/// Наблюдаемое: имя и значение.
type State<'a> = BTreeMap<&'a str, String>;

/// Наблюдаемое после каждого шага `итог.txt`.
fn states<'a>(text: &'a str) -> Vec<(&'a str, State<'a>)> {
    let mut all = State::new();
    // Работы - по местам: какая раньше в списке, снаружи не видно, как и то, сколькими потоками
    // читаются каталоги.
    let shown = |all: &State<'a>| -> State<'a> {
        let mut state = all.clone();
        if let Some(jobs) = state.get_mut("работы") {
            let mut sorted: Vec<&str> = jobs.split(", ").collect();
            sorted.sort();
            sorted.dedup_by(|a, b| a == b && *a == "чтение каталога");
            *jobs = sorted.join(", ");
        }

        state
    };

    (steps(text).into_iter())
        .map(|(step, fields)| {
            for (name, value) in fields {
                match value {
                    Some(value) => _ = all.insert(name, value.to_owned()),
                    None => _ = all.remove(name),
                }
            }

            (step, shown(&all))
        })
        .collect()
}

/// Сменившееся: имя и значение; пропало - `None`.
type Fields<'a> = Vec<(&'a str, Option<&'a str>)>;

/// Шаги `итог.txt` и сменившееся в них: имя и значение.
fn steps(text: &str) -> Vec<(&str, Fields<'_>)> {
    let mut steps: Vec<(&str, Fields)> = Vec::new();
    for line in text.lines() {
        if let Some(step) = line.strip_prefix("== ") {
            steps.push((step, Vec::new()));
        } else if let Some((_, fields)) = steps.last_mut() {
            let line = line.trim_start();
            let gone = line.strip_suffix(" - нет").map(|name| (name, None));
            let (name, value) = line.split_once(": ").unwrap_or((line, ""));
            fields.push(gone.unwrap_or((name, Some(value))));
        }
    }

    steps
}

/// Первые `LINES` строк с отступом и сколько ещё.
fn first_lines(lines: &[&str], indent: &str) -> Vec<String> {
    let mut out: Vec<String> = (lines.iter().take(MAX_DIFF_LINES))
        .map(|line| format!("{indent}{line}"))
        .collect();
    if lines.len() > MAX_DIFF_LINES {
        out.push(format!("{indent}и ещё {}", lines.len() - MAX_DIFF_LINES));
    }

    out
}

/// Два значения у места первого отличия: длинные тексты целиком не печатаются.
fn difference_excerpts(accepted: &str, actual: &str) -> (String, String) {
    let same = (accepted.chars().zip(actual.chars()))
        .take_while(|(accepted, actual)| accepted == actual)
        .count();
    let from = if same > 30 { same - 20 } else { 0 };
    let cut = |text: &str| {
        let part: String = text.chars().skip(from).take(80).collect();
        let before = if from > 0 { ".." } else { "" };
        let after = match text.chars().count() > from + 80 {
            true => "..",
            false => "",
        };
        format!("{before}{part}{after}")
    };

    (cut(accepted), cut(actual))
}

/// Отличие списков нарисованного словами.
struct Change {
    description: String,
}

fn changes(accepted: &[DrawnEntry], actual: &[DrawnEntry]) -> Vec<Change> {
    let mut spare: HashMap<String, usize> = HashMap::new();
    for entry in actual {
        *spare.entry(entry.to_string()).or_default() += 1;
    }
    let mut lost = Vec::new();
    for entry in accepted {
        match spare.get_mut(&entry.to_string()) {
            Some(count) if *count > 0 => *count -= 1,
            _ => lost.push(entry),
        }
    }
    let mut extra = Vec::new();
    for entry in actual.iter().rev() {
        if let Some(count) = spare.get_mut(&entry.to_string())
            && *count > 0
        {
            *count -= 1;
            extra.push(entry);
        }
    }
    extra.reverse();
    let mut changes = Vec::new();
    for entry in lost {
        let away = |other: &DrawnEntry| -> f32 {
            (entry.place.iter().zip(other.place))
                .map(|(accepted, actual)| (accepted - actual).abs())
                .sum()
        };
        let near = (extra.iter().enumerate())
            .filter(|(_, other)| other.what == entry.what)
            .min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))
            .map(|(at, _)| at);
        let other = near.map(|at| extra.remove(at));
        changes.push(Change {
            description: describe_difference(entry, other),
        });
    }
    changes.extend(extra.into_iter().map(|entry| Change {
        description: format!("лишнее: {}", describe_entry(entry)),
    }));

    changes
}

/// Что стало с элементом `accepted`: пара `actual` - тот же элемент в проверяемом.
fn describe_difference(accepted: &DrawnEntry, actual: Option<&DrawnEntry>) -> String {
    let Some(actual) = actual else {
        return format!("пропало: {}", describe_entry(accepted));
    };
    let mut out = shorten(&accepted.what);
    if accepted.place != actual.place {
        let by: [f32; 4] = std::array::from_fn(|side| actual.place[side] - accepted.place[side]);
        out += &match by[0] == by[2] && by[1] == by[3] {
            true => format!(
                " у {}: сдвиг на {} {}",
                describe_place(accepted),
                by[0],
                by[1]
            ),
            false => format!(
                ": место {} -> {}",
                describe_place(accepted),
                describe_place(actual)
            ),
        };
    }
    if accepted.color != actual.color {
        out += &format!(
            " у {}: цвет {:06x} -> {:06x}",
            describe_place(accepted),
            accepted.color,
            actual.color
        );
    }

    out
}

fn describe_entry(entry: &DrawnEntry) -> String {
    format!(
        "{} у {} цвет {:06x}",
        shorten(&entry.what),
        describe_place(entry),
        entry.color
    )
}

/// Место элемента: левый верхний угол и размер.
fn describe_place(entry: &DrawnEntry) -> String {
    let [left, top, right, bottom] = entry.place;

    format!("{left} {top} {}x{}", right - left, bottom - top)
}

fn shorten(what: &str) -> String {
    match what.chars().count() > 70 {
        true => what.chars().take(70).collect::<String>() + "..",
        false => what.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Outcome, RunDir};

    /// Кадр 64x40: серый фон, значок 8x8 и строка.
    fn frame() -> Frame {
        let entry = |what: &str, place, color| DrawnEntry {
            what: what.into(),
            place,
            color,
        };

        painted(vec![
            entry("прямоугольник", [0.0, 0.0, 64.0, 40.0], 0x202020),
            entry("значок Folder", [4.0, 4.0, 12.0, 12.0], 0xffcc00),
            entry("текст \"abc\"", [30.0, 20.0, 50.0, 30.0], 0xffffff),
        ])
    }

    /// Точки - по списку: каждый элемент закрашивает своё место.
    fn painted(list: Vec<DrawnEntry>) -> Frame {
        let (width, height) = (64, 40);
        let mut points = vec![0; width * height];
        for entry in &list {
            let [left, top, right, bottom] = entry.place.map(|side| side as usize);
            for row in top..bottom {
                points[row * width + left..row * width + right].fill(entry.color);
            }
        }

        Frame {
            width,
            height,
            points,
            list,
        }
    }

    /// Рассказ о паре кадров и принята ли она.
    fn verdict(accepted: &Frame, actual: &Frame) -> (String, bool) {
        let place = RunDir::lock("pepe-replay-compare");
        let dirs = ["accepted", "actual"].map(|side| place.dir.join(side));
        for (dir, frame) in dirs.iter().zip([accepted, actual]) {
            let _ = fs::remove_dir_all(dir);
            let mut out = Outcome::new(&dir.join("проба")).unwrap();
            out.step("начало", vec![("текст a.txt".into(), "\"a\"".into())]);
            out.frame("один", frame).unwrap();
            out.finish().unwrap();
        }
        let verdict = compare(&dirs[0], &dirs[1]).unwrap();

        (verdict.lines.join("\n"), verdict.same)
    }

    #[test]
    fn same_frames_are_reported_the_same() {
        let (told, same) = verdict(&frame(), &frame());
        assert_eq!(
            (told.as_str(), same),
            ("СОВПАЛО: записей 1, кадров 1", true)
        );
    }

    #[test]
    fn shift_by_a_point_is_reported() {
        let mut list = frame().list;
        list[2].place = [31.0, 20.0, 51.0, 30.0];
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("проба, кадр один: точки другие"));
        assert!(told.contains("\n    текст \"abc\" у 30 20 20x10: сдвиг на 1 0"));
        assert!(told.ends_with("РАЗОШЛОСЬ: записей 1, кадров 1"), "{told}");
    }

    #[test]
    fn another_color_is_reported() {
        let mut list = frame().list;
        list[2].color = 0xfffffe;
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("текст \"abc\" у 30 20 20x10: цвет ffffff -> fffffe"));
    }

    #[test]
    fn missing_icon_is_reported() {
        let mut list = frame().list;
        list.remove(1);
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("    пропало: значок Folder у 4 4 8x8 цвет ffcc00"));
    }

    #[test]
    fn extra_entry_is_reported_and_fails_only_by_points() {
        let mut list = frame().list;
        list.push(list[1].clone());
        // Значок поверх себя же: точки те же.
        let (told, same) = verdict(&frame(), &painted(list.clone()));
        assert!(same);
        assert!(
            told.contains("список другой, точки те же, элементов 1\n    лишнее: значок Folder")
        );
        list[3].place = [4.0, 30.0, 12.0, 38.0];
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("    лишнее: значок Folder у 4 30 8x8"));
    }

    #[test]
    fn point_without_an_entry_is_reported() {
        let mut actual = frame();
        actual.points[64 * 25 + 40] = 1;
        let (told, same) = verdict(&frame(), &actual);
        assert!(!same);
        assert!(told.contains("точки другие\n    элементы списка одинаковые"));
    }

    fn compare_texts(accepted: &str, actual: &str) -> Comparison {
        let mut verdict = Comparison {
            lines: Vec::new(),
            same: true,
        };
        verdict.text("проба", accepted, actual);

        verdict
    }

    #[test]
    fn seen_is_compared_by_steps() {
        let accepted = "== начало\n  текст a.txt: \"один\"\n  меню: м\n== работа\n  меню - нет\n";
        let actual = "== начало\n  текст a.txt: \"одно\"\n  меню: м\n== работа\n  статус: ой\n";
        let verdict = compare_texts(accepted, actual);
        let lines = [
            "проба, шаг 0 `начало`:",
            "    текст a.txt: \"один\" -> \"одно\"",
            "проба, шаг 1 `работа`:",
            "    меню: нет -> м",
            "    статус: нет -> ой",
        ];
        assert_eq!(verdict.lines, lines);
        assert!(!verdict.same);
    }

    /// Порядок работ не сравнивается, их состав - сравнивается.
    #[test]
    fn jobs_are_compared_without_order() {
        let accepted = "== начало\n  работы: чтение каталога, сверка с диском\n";
        let actual = "== начало\n  работы: сверка с диском, чтение каталога\n";
        assert!(compare_texts(accepted, actual).same);
        let fewer = "== начало\n  работы: сверка с диском\n";
        assert!(!compare_texts(accepted, fewer).same);
    }
}
