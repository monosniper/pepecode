//! Сравнивает два набора итогов и рассказывает словами, чем они отличаются.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io,
    path::Path,
};

use crate::{DrawnEntry, Frame};

/// Сколько строк печатается самое большее на одно расхождение.
const MAX_DIFF_LINES: usize = 12;

/// Итог сравнения: рассказ по строкам и признак, что всё совпало.
#[derive(Debug, Default)]
pub struct Comparison {
    pub lines: Vec<String>,
    pub same: bool,
}

/// Сравнивает принятые итоги записей `names` из каталога `accepted` с проверяемыми из каталога
/// `actual`.
pub fn compare(accepted: &Path, actual: &Path, names: &BTreeSet<String>) -> io::Result<Comparison> {
    let mut comparison = Comparison {
        lines: Vec::new(),
        same: true,
    };
    let mut frame_count = 0;
    for recording in names {
        let presence = (
            accepted.join(recording).is_dir(),
            actual.join(recording).is_dir(),
        );
        if let Some(side) = missing_side(presence) {
            comparison.add_failure(format!("{recording}: записи нет в {side}"));
            continue;
        }
        let (accepted, actual) = (accepted.join(recording), actual.join(recording));
        for (file, presence) in file_names(&accepted, &actual)? {
            let name = file.strip_suffix(".list");
            if let Some(side) = missing_side(presence) {
                comparison.add_failure(format!("{recording}: {file} нет в {side}"));
            } else if let Some(name) = name {
                frame_count += 1;
                if are_files_equal(&accepted, &actual, name)? {
                    continue;
                }
                let read_frame = |directory: &Path| -> io::Result<_> {
                    let points = directory.join(format!("{name}.points"));
                    let fingerprint = points
                        .exists()
                        .then(|| fs::read_to_string(points))
                        .transpose()?;

                    Ok((fingerprint, Frame::list(directory, name)?))
                };
                comparison.compare_frames(
                    &format!("{recording}, кадр {name}"),
                    &read_frame(&accepted)?,
                    &read_frame(&actual)?,
                );
            } else if file.ends_with(".txt") {
                let read_text = |directory: &Path| fs::read_to_string(directory.join(&file));
                comparison.compare_texts(recording, &read_text(&accepted)?, &read_text(&actual)?);
            }
        }
    }
    let recording_count = names.len();
    let conclusion = match comparison.same {
        true => "СОВПАЛО",
        false => "РАЗОШЛОСЬ",
    };
    let summary = format!("{conclusion}: записей {recording_count}, кадров {frame_count}");
    comparison.lines.push(summary);

    Ok(comparison)
}

/// Имена файлов из двух каталогов и признаки, что имя есть в первом и во втором.
fn file_names(accepted: &Path, actual: &Path) -> io::Result<Vec<(String, (bool, bool))>> {
    let list_directory = |directory: &Path| -> io::Result<BTreeSet<String>> {
        fs::read_dir(directory)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    };
    let (accepted, actual) = (list_directory(accepted)?, list_directory(actual)?);

    Ok((accepted.union(&actual))
        .map(|name| {
            (
                name.clone(),
                (accepted.contains(name), actual.contains(name)),
            )
        })
        .collect())
}

/// Одинаковы ли побайтно файлы кадра `name`: такие разбирать незачем.
fn are_files_equal(accepted: &Path, actual: &Path, name: &str) -> io::Result<bool> {
    let list = format!("{name}.list");
    let points = format!("{name}.points");
    let read_points = |directory: &Path| fs::read(directory.join(&points)).ok();

    Ok(
        fs::read(accepted.join(&list))? == fs::read(actual.join(&list))?
            && read_points(accepted) == read_points(actual),
    )
}

fn missing_side(presence: (bool, bool)) -> Option<&'static str> {
    match presence {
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

    /// Сравнивает два кадра; у каждого - размер с отпечатком точек, если их сверяют, и список
    /// нарисованного.
    fn compare_frames(
        &mut self,
        title: &str,
        accepted: &(Option<String>, Vec<DrawnEntry>),
        actual: &(Option<String>, Vec<DrawnEntry>),
    ) {
        let size_of = |fingerprint: &Option<String>| {
            let size_and_hash = fingerprint.as_deref()?.rsplit_once(' ');

            size_and_hash.map(|(size, _)| size.to_owned())
        };
        let sizes =
            [&accepted.0, &actual.0].map(|fingerprint| size_of(fingerprint).unwrap_or_default());
        if sizes[0] != sizes[1] {
            return self.add_failure(format!("{title}: размер {} -> {}", sizes[0], sizes[1]));
        }
        let changes = find_changes(&accepted.1, &actual.1);
        let descriptions: Vec<&str> = changes
            .iter()
            .map(|change| change.description.as_str())
            .collect();
        if accepted.0.is_none() && actual.0.is_none() {
            self.add_failure(format!("{title}: список другой"));
            match descriptions.is_empty() {
                true => self.lines.push("    порядок рисования другой".into()),
                false => self.lines.extend(first_lines(&descriptions, "    ")),
            }
        } else if accepted.0 != actual.0 {
            self.add_failure(format!("{title}: точки другие"));
            match descriptions.is_empty() {
                true => self.lines.push("    элементы списка одинаковые".into()),
                false => self.lines.extend(first_lines(&descriptions, "    ")),
            }
        } else if !descriptions.is_empty() {
            // Элементы, от которых точки не изменились, закрашены другими: кадр от них не
            // разошёлся.
            let count = descriptions.len();
            self.lines.push(format!(
                "{title}: список другой, точки те же, элементов {count}"
            ));
            self.lines.extend(first_lines(&descriptions, "    "));
        } else if accepted.1 != actual.1 {
            self.lines
                .push(format!("{title}: порядок рисования другой, точки те же"));
        }
    }

    fn compare_texts(&mut self, recording: &str, accepted: &str, actual: &str) {
        let (accepted, actual) = (parse_states(accepted), parse_states(actual));
        let empty_state = BTreeMap::new();
        let mut previous_states = (&empty_state, &empty_state);
        for step_index in 0..accepted.len().max(actual.len()) {
            let (Some((accepted_step, accepted)), Some((actual_step, actual))) =
                (accepted.get(step_index), actual.get(step_index))
            else {
                return self.add_failure(format!(
                    "{recording}: шагов {} и {}",
                    accepted.len(),
                    actual.len()
                ));
            };
            if accepted_step != actual_step {
                return self.add_failure(format!(
                    "{recording}: другой шаг {step_index}: {accepted_step} -> {actual_step}"
                ));
            }
            let names: BTreeSet<&str> = accepted.keys().chain(actual.keys()).copied().collect();
            let values_of = |(accepted, actual): (&State, &State), name: &str| {
                [accepted, actual].map(|fields| fields.get(name).cloned().unwrap_or("нет".into()))
            };
            let differences: Vec<String> = (names.into_iter())
                .filter(|name| {
                    values_of((accepted, actual), name) != values_of(previous_states, name)
                })
                .map(|name| (name, values_of((accepted, actual), name)))
                .filter(|(_, [accepted, actual])| accepted != actual)
                .map(|(name, [accepted, actual])| {
                    let (accepted, actual) = difference_excerpts(&accepted, &actual);
                    format!("{name}: {accepted} -> {actual}")
                })
                .collect();
            previous_states = (accepted, actual);
            if !differences.is_empty() {
                self.add_failure(format!("{recording}, шаг {step_index} `{accepted_step}`:"));
                let differences: Vec<&str> = differences.iter().map(String::as_str).collect();
                self.lines.extend(first_lines(&differences, "    "));
            }
        }
    }
}

/// Имя наблюдаемого со списком идущих работ и имя работы, которая читает директорию: по ним
/// работы приводятся к одному порядку.
pub const JOBS_FIELD: &str = "работы";
pub const DIRECTORY_READING: &str = "чтение каталога";

/// Значения наблюдаемого по именам.
type State<'a> = BTreeMap<&'a str, String>;

/// Наблюдаемое после каждого шага `итог.txt`.
fn parse_states<'a>(text: &'a str) -> Vec<(&'a str, State<'a>)> {
    let mut state = State::new();
    // Снаружи не видно ни порядка работ, ни числа потоков, которые читают каталоги, поэтому работы
    // сортируются, а повторы чтения каталога убираются.
    let with_sorted_jobs = |state: &State<'a>| -> State<'a> {
        let mut sorted_state = state.clone();
        if let Some(jobs) = sorted_state.get_mut(JOBS_FIELD) {
            let mut job_names: Vec<&str> = jobs.split(", ").collect();
            job_names.sort();
            job_names.dedup_by(|a, b| a == b && *a == DIRECTORY_READING);
            *jobs = job_names.join(", ");
        }

        sorted_state
    };

    (parse_steps(text).into_iter())
        .map(|(step, fields)| {
            for (name, value) in fields {
                match value {
                    Some(value) => _ = state.insert(name, value.to_owned()),
                    None => _ = state.remove(name),
                }
            }

            (step, with_sorted_jobs(&state))
        })
        .collect()
}

/// Наблюдаемое после последнего шага `итог.txt`.
pub fn last_state(text: &str) -> BTreeMap<String, String> {
    let state = parse_states(text).pop().map(|(_, state)| state);
    let fields = state.unwrap_or_default().into_iter();

    fields
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// Изменения наблюдаемого: имя и новое значение; `None` - пропало.
type Fields<'a> = Vec<(&'a str, Option<&'a str>)>;

/// Шаги из `итог.txt` и изменения в каждом.
fn parse_steps(text: &str) -> Vec<(&str, Fields<'_>)> {
    let mut steps: Vec<(&str, Fields)> = Vec::new();
    for line in text.lines() {
        if let Some(step) = line.strip_prefix("== ") {
            steps.push((step, Vec::new()));
        } else if let Some((_, fields)) = steps.last_mut() {
            let line = line.trim_start();
            let removal = line.strip_suffix(" - нет").map(|name| (name, None));
            let (name, value) = line.split_once(": ").unwrap_or((line, ""));
            fields.push(removal.unwrap_or((name, Some(value))));
        }
    }

    steps
}

/// Первые `MAX_DIFF_LINES` строк с отступом и строка о том, сколько ещё осталось.
fn first_lines(lines: &[&str], indent: &str) -> Vec<String> {
    let mut out: Vec<String> = (lines.iter().take(MAX_DIFF_LINES))
        .map(|line| format!("{indent}{line}"))
        .collect();
    if lines.len() > MAX_DIFF_LINES {
        out.push(format!("{indent}и ещё {}", lines.len() - MAX_DIFF_LINES));
    }

    out
}

/// Куски двух значений вокруг первого отличия: длинные тексты целиком не печатаются.
fn difference_excerpts(accepted: &str, actual: &str) -> (String, String) {
    let common_length = (accepted.chars().zip(actual.chars()))
        .take_while(|(accepted, actual)| accepted == actual)
        .count();
    let start = if common_length > 30 {
        common_length - 20
    } else {
        0
    };
    let excerpt = |text: &str| {
        let middle: String = text.chars().skip(start).take(80).collect();
        let prefix = if start > 0 { ".." } else { "" };
        let suffix = match text.chars().count() > start + 80 {
            true => "..",
            false => "",
        };
        format!("{prefix}{middle}{suffix}")
    };

    (excerpt(accepted), excerpt(actual))
}

/// Отличие списков нарисованного, описанное словами.
struct Change {
    description: String,
}

fn find_changes(accepted: &[DrawnEntry], actual: &[DrawnEntry]) -> Vec<Change> {
    let mut unmatched_counts: HashMap<String, usize> = HashMap::new();
    for entry in actual {
        *unmatched_counts.entry(entry.to_string()).or_default() += 1;
    }
    let mut missing_entries = Vec::new();
    for entry in accepted {
        match unmatched_counts.get_mut(&entry.to_string()) {
            Some(count) if *count > 0 => *count -= 1,
            _ => missing_entries.push(entry),
        }
    }
    let mut extra_entries = Vec::new();
    for entry in actual.iter().rev() {
        if let Some(count) = unmatched_counts.get_mut(&entry.to_string())
            && *count > 0
        {
            *count -= 1;
            extra_entries.push(entry);
        }
    }
    extra_entries.reverse();
    let mut changes = Vec::new();
    for entry in missing_entries {
        let distance_to = |candidate: &DrawnEntry| -> f32 {
            let sides = entry.place.iter().flatten();

            (sides.zip(candidate.place.iter().flatten()))
                .map(|(accepted, actual)| (accepted - actual).abs())
                .sum()
        };
        let nearest_index = (extra_entries.iter().enumerate())
            .filter(|(_, candidate)| candidate.what == entry.what)
            .min_by(|(_, a), (_, b)| distance_to(a).total_cmp(&distance_to(b)))
            .map(|(index, _)| index);
        let nearest_entry = nearest_index.map(|index| extra_entries.remove(index));
        changes.push(Change {
            description: describe_difference(entry, nearest_entry),
        });
    }
    changes.extend(extra_entries.into_iter().map(|entry| Change {
        description: format!("лишнее: {}", describe_entry(entry)),
    }));

    changes
}

/// Описывает, что стало с элементом `accepted`; `actual` - тот же элемент в проверяемом кадре.
fn describe_difference(accepted: &DrawnEntry, actual: Option<&DrawnEntry>) -> String {
    let Some(actual) = actual else {
        return format!("пропало: {}", describe_entry(accepted));
    };
    let mut out = shorten(&accepted.what);
    if let (Some(old_place), Some(new_place)) = (accepted.place, actual.place)
        && old_place != new_place
    {
        let shift: [f32; 4] = std::array::from_fn(|side| new_place[side] - old_place[side]);
        out += &match shift[0] == shift[2] && shift[1] == shift[3] {
            true => format!(
                "{}: сдвиг на {} {}",
                describe_place(accepted),
                shift[0],
                shift[1]
            ),
            false => format!(
                ": место{} ->{}",
                describe_place(accepted).trim_start_matches(" у"),
                describe_place(actual).trim_start_matches(" у")
            ),
        };
    }
    if accepted.color != actual.color {
        out += &format!(
            "{}: цвет {:06x} -> {:06x}",
            describe_place(accepted),
            accepted.color,
            actual.color
        );
    }

    out
}

fn describe_entry(entry: &DrawnEntry) -> String {
    format!(
        "{}{} цвет {:06x}",
        shorten(&entry.what),
        describe_place(entry),
        entry.color
    )
}

/// Место элемента, если оно известно: левый верхний угол и размер.
fn describe_place(entry: &DrawnEntry) -> String {
    let describe = |[left, top, right, bottom]: [f32; 4]| {
        format!(" у {left} {top} {}x{}", right - left, bottom - top)
    };

    entry.place.map_or(String::new(), describe)
}

fn shorten(description: &str) -> String {
    match description.chars().count() > 70 {
        true => description.chars().take(70).collect::<String>() + "..",
        false => description.to_owned(),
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
            place: Some(place),
            color,
        };

        painted(vec![
            entry("прямоугольник", [0.0, 0.0, 64.0, 40.0], 0x202020),
            entry("значок Folder", [4.0, 4.0, 12.0, 12.0], 0xffcc00),
            entry("текст \"abc\"", [30.0, 20.0, 50.0, 30.0], 0xffffff),
        ])
    }

    /// Кадр, точки которого закрашены по списку: каждый элемент красит своё место.
    fn painted(entries: Vec<DrawnEntry>) -> Frame {
        let (width, height) = (64, 40);
        let mut points = vec![0; width * height];
        for entry in &entries {
            let [left, top, right, bottom] = entry.place.unwrap().map(|side| side as usize);
            for row in top..bottom {
                points[row * width + left..row * width + right].fill(entry.color);
            }
        }

        Frame {
            width,
            height,
            points,
            list: entries,
        }
    }

    /// Сравнивает пару кадров с точками: рассказ и признак, что они совпали.
    fn compare_frames(accepted: &Frame, actual: &Frame) -> (String, bool) {
        compare_written(accepted, actual, true)
    }

    fn compare_written(accepted: &Frame, actual: &Frame, checks_points: bool) -> (String, bool) {
        let run_directory = RunDir::lock("pepe-replay-compare");
        let directories = ["accepted", "actual"].map(|side| run_directory.dir.join(side));
        for (directory, frame) in directories.iter().zip([accepted, actual]) {
            let _ = fs::remove_dir_all(directory);
            let mut outcome = Outcome::new(&directory.join("проба"), checks_points).unwrap();
            outcome.step("начало", vec![("текст a.txt".into(), "\"a\"".into())]);
            outcome.frame("один", frame).unwrap();
            outcome.finish().unwrap();
        }
        let comparison = compare(
            &directories[0],
            &directories[1],
            &["проба".to_owned()].into(),
        )
        .unwrap();

        (comparison.lines.join("\n"), comparison.same)
    }

    #[test]
    fn same_frames_are_reported_the_same() {
        let (report, is_same) = compare_frames(&frame(), &frame());
        assert_eq!(
            (report.as_str(), is_same),
            ("СОВПАЛО: записей 1, кадров 1", true)
        );
    }

    #[test]
    fn shift_by_a_point_is_reported() {
        let mut entries = frame().list;
        entries[2].place = Some([31.0, 20.0, 51.0, 30.0]);
        let (report, is_same) = compare_frames(&frame(), &painted(entries));
        assert!(!is_same);
        assert!(report.contains("проба, кадр один: точки другие"));
        assert!(report.contains("\n    текст \"abc\" у 30 20 20x10: сдвиг на 1 0"));
        assert!(
            report.ends_with("РАЗОШЛОСЬ: записей 1, кадров 1"),
            "{report}"
        );
    }

    #[test]
    fn another_color_is_reported() {
        let mut entries = frame().list;
        entries[2].color = 0xfffffe;
        let (report, is_same) = compare_frames(&frame(), &painted(entries));
        assert!(!is_same);
        assert!(report.contains("текст \"abc\" у 30 20 20x10: цвет ffffff -> fffffe"));
    }

    #[test]
    fn missing_icon_is_reported() {
        let mut entries = frame().list;
        entries.remove(1);
        let (report, is_same) = compare_frames(&frame(), &painted(entries));
        assert!(!is_same);
        assert!(report.contains("    пропало: значок Folder у 4 4 8x8 цвет ffcc00"));
    }

    #[test]
    fn extra_entry_is_reported_and_fails_only_by_points() {
        let mut entries = frame().list;
        entries.push(entries[1].clone());
        // Значок поверх себя же: точки те же.
        let (report, is_same) = compare_frames(&frame(), &painted(entries.clone()));
        assert!(is_same);
        assert!(
            report.contains("список другой, точки те же, элементов 1\n    лишнее: значок Folder")
        );
        entries[3].place = Some([4.0, 30.0, 12.0, 38.0]);
        let (report, is_same) = compare_frames(&frame(), &painted(entries));
        assert!(!is_same);
        assert!(report.contains("    лишнее: значок Folder у 4 30 8x8"));
    }

    #[test]
    fn point_without_an_entry_is_reported() {
        let mut actual = frame();
        actual.points[64 * 25 + 40] = 1;
        let (report, is_same) = compare_frames(&frame(), &actual);
        assert!(!is_same);
        assert!(report.contains("точки другие\n    элементы списка одинаковые"));
    }

    /// Без точек сдвиг не виден, а надпись, цвет и порядок - видны.
    #[test]
    fn frames_without_points_are_compared_by_what_is_drawn() {
        let changed = |change: fn(&mut Vec<DrawnEntry>)| {
            let mut entries = frame().list;
            change(&mut entries);

            compare_written(&frame(), &painted(entries), false)
        };
        let (report, is_same) = changed(|list| list[2].place = Some([31.0, 20.0, 51.0, 30.0]));
        assert!(is_same, "{report}");
        let (report, is_same) = changed(|list| list[2].color = 0xfffffe);
        assert!(!is_same);
        assert!(report.contains("список другой\n    текст \"abc\": цвет ffffff -> fffffe"));
        let (report, is_same) = changed(|list| list.swap(1, 2));
        assert!(!is_same);
        assert!(report.contains("порядок рисования другой"), "{report}");
        let (report, is_same) = changed(|list| _ = list.pop());
        assert!(!is_same);
        assert!(
            report.contains("пропало: текст \"abc\" цвет ffffff"),
            "{report}"
        );
    }

    fn compare_texts(accepted: &str, actual: &str) -> Comparison {
        let mut comparison = Comparison {
            lines: Vec::new(),
            same: true,
        };
        comparison.compare_texts("проба", accepted, actual);

        comparison
    }

    #[test]
    fn seen_is_compared_by_steps() {
        let accepted = "== начало\n  текст a.txt: \"один\"\n  меню: м\n== работа\n  меню - нет\n";
        let actual = "== начало\n  текст a.txt: \"одно\"\n  меню: м\n== работа\n  статус: ой\n";
        let comparison = compare_texts(accepted, actual);
        let lines = [
            "проба, шаг 0 `начало`:",
            "    текст a.txt: \"один\" -> \"одно\"",
            "проба, шаг 1 `работа`:",
            "    меню: нет -> м",
            "    статус: нет -> ой",
        ];
        assert_eq!(comparison.lines, lines);
        assert!(!comparison.same);
    }

    /// Порядок работ не сравнивается, их состав - сравнивается.
    #[test]
    fn jobs_are_compared_without_order() {
        let accepted = "== начало\n  работы: чтение каталога, сверка с диском\n";
        let actual = "== начало\n  работы: сверка с диском, чтение каталога\n";
        assert!(compare_texts(accepted, actual).same);
        let with_missing_job = "== начало\n  работы: сверка с диском\n";
        assert!(!compare_texts(accepted, with_missing_job).same);
    }
}
