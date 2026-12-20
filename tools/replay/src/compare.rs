//! Сравнение двух наборов итогов словами.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt::{self, Display, Formatter},
    fs, io,
    path::Path,
};

use crate::{Entry, Frame};

/// Сторона клетки, по которым разошедшиеся точки собираются в прямоугольники.
const CELL: usize = 8;
/// Больше строк на одно расхождение не печатается.
const LINES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

impl Display for Rect {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Rect {
            left,
            top,
            width,
            height,
        } = self;

        write!(f, "{left} {top} {width}x{height}")
    }
}

impl Rect {
    fn meets(&self, [left, top, right, bottom]: [f32; 4]) -> bool {
        left < (self.left + self.width) as f32
            && right > self.left as f32
            && top < (self.top + self.height) as f32
            && bottom > self.top as f32
    }
}

/// Итог сравнения: рассказ и совпало ли всё.
#[derive(Debug, Default)]
pub struct Verdict {
    pub lines: Vec<String>,
    pub same: bool,
}

/// Сравнивает каталоги итогов: `ours` - эталон, `theirs` - проверяемый.
pub fn compare(ours: &Path, theirs: &Path) -> io::Result<Verdict> {
    let mut verdict = Verdict {
        lines: Vec::new(),
        same: true,
    };
    let mut frames = 0;
    let records = names(ours, theirs)?;
    for (record, sides) in &records {
        if let Some(side) = missing(*sides) {
            verdict.fails(format!("{record}: записи нет в {side}"));
            continue;
        }
        let (ours, theirs) = (ours.join(record), theirs.join(record));
        for (file, sides) in names(&ours, &theirs)? {
            let name = file.strip_suffix(".points");
            if let Some(side) = missing(sides) {
                verdict.fails(format!("{record}: {file} нет в {side}"));
            } else if let Some(name) = name {
                frames += 1;
                if same_bytes(&ours, &theirs, name)? {
                    continue;
                }
                let pair = (Frame::read(&ours, name)?, Frame::read(&theirs, name)?);
                verdict.frame(&format!("{record}, кадр {name}"), &pair);
            } else if file.ends_with(".txt") {
                let read = |dir: &Path| fs::read_to_string(dir.join(&file));
                verdict.text(record, &read(&ours)?, &read(&theirs)?);
            }
        }
    }
    let records = records.len();
    if records == 0 {
        verdict.fails("записей нет".into());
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
fn names(ours: &Path, theirs: &Path) -> io::Result<Vec<(String, (bool, bool))>> {
    let list = |dir: &Path| -> io::Result<BTreeSet<String>> {
        fs::read_dir(dir)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    };
    let (ours, theirs) = (list(ours)?, list(theirs)?);

    Ok((ours.union(&theirs))
        .map(|name| (name.clone(), (ours.contains(name), theirs.contains(name))))
        .collect())
}

/// Файлы кадра `name` одинаковы побайтно: разбирать их незачем.
fn same_bytes(ours: &Path, theirs: &Path, name: &str) -> io::Result<bool> {
    for end in ["points", "list"] {
        let file = format!("{name}.{end}");
        if !theirs.join(&file).exists()
            || fs::read(ours.join(&file))? != fs::read(theirs.join(&file))?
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

impl Verdict {
    fn fails(&mut self, line: String) {
        self.lines.push(line);
        self.same = false;
    }

    fn frame(&mut self, title: &str, (ours, theirs): &(Frame, Frame)) {
        let sizes = [ours, theirs].map(|frame| format!("{}x{}", frame.width, frame.height));
        if sizes[0] != sizes[1] {
            return self.fails(format!("{title}: размер {} -> {}", sizes[0], sizes[1]));
        }
        let (count, rects) = regions(ours, theirs);
        let changes = changes(&ours.list, &theirs.list);
        if count > 0 {
            self.lines.push(format!(
                "{title}: разошлось точек {count}, прямоугольников {}",
                rects.len()
            ));
        }
        for rect in &rects {
            self.fails(format!("  {rect}"));
            let told: Vec<&str> = (changes.iter())
                .filter(|change| change.places().any(|place| rect.meets(place)))
                .map(|change| change.told.as_str())
                .collect();
            self.lines.extend(some(&told, "    "));
            if told.is_empty() {
                let top = (ours.list.iter().rev()).find(|entry| rect.meets(entry.place));
                let top = top.map_or("ничего".into(), |entry| shown(&entry.what));
                let line = format!("    записи списка одинаковые, сверху: {top}");
                self.lines.push(line);
            }
        }
        // Записи без следа в точках - закрашенное поверх: кадр от них не разошёлся.
        let silent: Vec<&str> = (changes.iter())
            .filter(|change| {
                !(rects.iter()).any(|rect| change.places().any(|place| rect.meets(place)))
            })
            .map(|change| change.told.as_str())
            .collect();
        if !silent.is_empty() {
            let count = silent.len();
            self.lines.push(format!(
                "{title}: список другой, точки те же, записей {count}"
            ));
            self.lines.extend(some(&silent, "    "));
        }
        if count == 0 && changes.is_empty() && ours.list != theirs.list {
            self.lines
                .push(format!("{title}: порядок рисования другой, точки те же"));
        }
    }

    fn text(&mut self, record: &str, ours: &str, theirs: &str) {
        let (ours, theirs) = (states(ours), states(theirs));
        let none = BTreeMap::new();
        let mut before = (&none, &none);
        for at in 0..ours.len().max(theirs.len()) {
            let (Some((step, ours)), Some((other, theirs))) = (ours.get(at), theirs.get(at)) else {
                return self.fails(format!("{record}: шагов {} и {}", ours.len(), theirs.len()));
            };
            if step != other {
                return self.fails(format!("{record}: другой шаг {at}: {step} -> {other}"));
            }
            let names: BTreeSet<&str> = ours.keys().chain(theirs.keys()).copied().collect();
            let of = |(ours, theirs): (&State, &State), name: &str| {
                [ours, theirs].map(|fields| fields.get(name).cloned().unwrap_or("нет".into()))
            };
            let told: Vec<String> = (names.into_iter())
                .filter(|name| of((ours, theirs), name) != of(before, name))
                .map(|name| (name, of((ours, theirs), name)))
                .filter(|(_, [ours, theirs])| ours != theirs)
                .map(|(name, [ours, theirs])| {
                    let (ours, theirs) = around(&ours, &theirs);
                    format!("{name}: {ours} -> {theirs}")
                })
                .collect();
            before = (ours, theirs);
            if !told.is_empty() {
                self.fails(format!("{record}, шаг {at} `{step}`:"));
                let told: Vec<&str> = told.iter().map(String::as_str).collect();
                self.lines.extend(some(&told, "    "));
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
fn some(lines: &[&str], indent: &str) -> Vec<String> {
    let mut out: Vec<String> = (lines.iter().take(LINES))
        .map(|line| format!("{indent}{line}"))
        .collect();
    if lines.len() > LINES {
        out.push(format!("{indent}и ещё {}", lines.len() - LINES));
    }

    out
}

/// Два значения у места первого отличия: длинные тексты целиком не печатаются.
fn around(ours: &str, theirs: &str) -> (String, String) {
    let same = (ours.chars().zip(theirs.chars()))
        .take_while(|(ours, theirs)| ours == theirs)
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

    (cut(ours), cut(theirs))
}

/// Сколько точек разошлось и прямоугольники вокруг них: точки соседних клеток - вместе.
fn regions(ours: &Frame, theirs: &Frame) -> (usize, Vec<Rect>) {
    let (columns, rows) = (ours.width.div_ceil(CELL), ours.height.div_ceil(CELL));
    // Клетка: левый, верхний, правый и нижний край разошедшихся точек в ней, края - внутри.
    let mut cells: Vec<Option<[usize; 4]>> = vec![None; columns * rows];
    let mut count = 0;
    for (at, (ours_point, theirs_point)) in ours.points.iter().zip(&theirs.points).enumerate() {
        if ours_point == theirs_point {
            continue;
        }
        count += 1;
        let (x, y) = (at % ours.width, at / ours.width);
        grow(&mut cells[y / CELL * columns + x / CELL], [x, y, x, y]);
    }
    let mut rects = Vec::new();
    for at in 0..cells.len() {
        let (mut bounds, mut next) = (None, vec![at]);
        while let Some(at) = next.pop() {
            let Some(cell) = cells[at].take() else {
                continue;
            };
            grow(&mut bounds, cell);
            let (column, row) = (at % columns, at / columns);
            for row in row.saturating_sub(1)..(row + 2).min(rows) {
                for column in column.saturating_sub(1)..(column + 2).min(columns) {
                    next.push(row * columns + column);
                }
            }
        }
        rects.extend(bounds.map(|[left, top, right, bottom]| Rect {
            left,
            top,
            width: right - left + 1,
            height: bottom - top + 1,
        }));
    }

    (count, rects)
}

fn grow(bounds: &mut Option<[usize; 4]>, by: [usize; 4]) {
    let [left, top, right, bottom] = bounds.unwrap_or(by);
    *bounds = Some([
        left.min(by[0]),
        top.min(by[1]),
        right.max(by[2]),
        bottom.max(by[3]),
    ]);
}

/// Отличие списков нарисованного словами и его места: в эталоне и в проверяемом.
struct Change {
    told: String,
    ours: Option<[f32; 4]>,
    theirs: Option<[f32; 4]>,
}

impl Change {
    fn places(&self) -> impl Iterator<Item = [f32; 4]> {
        self.ours.into_iter().chain(self.theirs)
    }
}

fn changes(ours: &[Entry], theirs: &[Entry]) -> Vec<Change> {
    let mut spare: HashMap<String, usize> = HashMap::new();
    for entry in theirs {
        *spare.entry(entry.to_string()).or_default() += 1;
    }
    let mut lost = Vec::new();
    for entry in ours {
        match spare.get_mut(&entry.to_string()) {
            Some(count) if *count > 0 => *count -= 1,
            _ => lost.push(entry),
        }
    }
    let mut extra = Vec::new();
    for entry in theirs.iter().rev() {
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
        let away = |other: &Entry| -> f32 {
            (entry.place.iter().zip(other.place))
                .map(|(ours, theirs)| (ours - theirs).abs())
                .sum()
        };
        let near = (extra.iter().enumerate())
            .filter(|(_, other)| other.what == entry.what)
            .min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))
            .map(|(at, _)| at);
        let other = near.map(|at| extra.remove(at));
        changes.push(Change {
            told: told(entry, other),
            ours: Some(entry.place),
            theirs: other.map(|other| other.place),
        });
    }
    changes.extend(extra.into_iter().map(|entry| Change {
        told: format!("лишнее: {}", full(entry)),
        ours: None,
        theirs: Some(entry.place),
    }));

    changes
}

/// Что стало с записью `ours`: пара `theirs` - та же запись в проверяемом.
fn told(ours: &Entry, theirs: Option<&Entry>) -> String {
    let Some(theirs) = theirs else {
        return format!("пропало: {}", full(ours));
    };
    let mut out = shown(&ours.what);
    if ours.place != theirs.place {
        let by: [f32; 4] = std::array::from_fn(|side| theirs.place[side] - ours.place[side]);
        out += &match by[0] == by[2] && by[1] == by[3] {
            true => format!(" у {}: сдвиг на {} {}", spot(ours), by[0], by[1]),
            false => format!(": место {} -> {}", spot(ours), spot(theirs)),
        };
    }
    if ours.color != theirs.color {
        out += &format!(
            " у {}: цвет {:06x} -> {:06x}",
            spot(ours),
            ours.color,
            theirs.color
        );
    }

    out
}

fn full(entry: &Entry) -> String {
    format!(
        "{} у {} цвет {:06x}",
        shown(&entry.what),
        spot(entry),
        entry.color
    )
}

/// Место записи: левый верхний угол и размер.
fn spot(entry: &Entry) -> String {
    let [left, top, right, bottom] = entry.place;

    format!("{left} {top} {}x{}", right - left, bottom - top)
}

fn shown(what: &str) -> String {
    match what.chars().count() > 70 {
        true => what.chars().take(70).collect::<String>() + "..",
        false => what.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Outcome, Place};

    /// Кадр 64x40: серый фон, значок 8x8 и строка.
    fn frame() -> Frame {
        let entry = |what: &str, place, color| Entry {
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

    /// Точки - по списку: каждая запись закрашивает своё место.
    fn painted(list: Vec<Entry>) -> Frame {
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
    fn verdict(ours: &Frame, theirs: &Frame) -> (String, bool) {
        let place = Place::take("pepe-replay-compare");
        let dirs = ["ours", "theirs"].map(|side| place.dir.join(side));
        for (dir, frame) in dirs.iter().zip([ours, theirs]) {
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
    fn same_frames_are_told_the_same() {
        let (told, same) = verdict(&frame(), &frame());
        assert_eq!(
            (told.as_str(), same),
            ("СОВПАЛО: записей 1, кадров 1", true)
        );
    }

    #[test]
    fn shift_by_a_point_is_told() {
        let mut list = frame().list;
        list[2].place = [31.0, 20.0, 51.0, 30.0];
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("проба, кадр один: разошлось точек 20, прямоугольников 2"));
        assert!(told.contains("  30 20 1x10\n    текст \"abc\" у 30 20 20x10: сдвиг на 1 0"));
        assert!(told.ends_with("РАЗОШЛОСЬ: записей 1, кадров 1"), "{told}");
    }

    #[test]
    fn another_color_is_told() {
        let mut list = frame().list;
        list[2].color = 0xfffffe;
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("разошлось точек 200, прямоугольников 1\n  30 20 20x10\n"));
        assert!(told.contains("текст \"abc\" у 30 20 20x10: цвет ffffff -> fffffe"));
    }

    #[test]
    fn missing_icon_is_told() {
        let mut list = frame().list;
        list.remove(1);
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("  4 4 8x8\n    пропало: значок Folder у 4 4 8x8 цвет ffcc00"));
    }

    #[test]
    fn extra_entry_is_told_and_fails_only_by_points() {
        let mut list = frame().list;
        list.push(list[1].clone());
        // Значок поверх себя же: точки те же.
        let (told, same) = verdict(&frame(), &painted(list.clone()));
        assert!(same);
        assert!(told.contains("список другой, точки те же, записей 1\n    лишнее: значок Folder"));
        list[3].place = [4.0, 30.0, 12.0, 38.0];
        let (told, same) = verdict(&frame(), &painted(list));
        assert!(!same);
        assert!(told.contains("  4 30 8x8\n    лишнее: значок Folder у 4 30 8x8"));
    }

    #[test]
    fn point_without_an_entry_is_told() {
        let mut theirs = frame();
        theirs.points[64 * 25 + 40] = 1;
        let (told, same) = verdict(&frame(), &theirs);
        assert!(!same);
        assert!(told.contains("  40 25 1x1\n    записи списка одинаковые, сверху: текст \"abc\""));
    }

    fn told(ours: &str, theirs: &str) -> Verdict {
        let mut verdict = Verdict {
            lines: Vec::new(),
            same: true,
        };
        verdict.text("проба", ours, theirs);

        verdict
    }

    #[test]
    fn seen_is_compared_by_steps() {
        let ours = "== начало\n  текст a.txt: \"один\"\n  меню: м\n== работа\n  меню - нет\n";
        let theirs = "== начало\n  текст a.txt: \"одно\"\n  меню: м\n== работа\n  статус: ой\n";
        let verdict = told(ours, theirs);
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
        let ours = "== начало\n  работы: чтение каталога, сверка с диском\n";
        let theirs = "== начало\n  работы: сверка с диском, чтение каталога\n";
        assert!(told(ours, theirs).same);
        let fewer = "== начало\n  работы: сверка с диском\n";
        assert!(!told(ours, fewer).same);
    }
}
