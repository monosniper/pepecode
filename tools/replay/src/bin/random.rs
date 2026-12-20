//! Случайные прогоны: записи по зёрнам исполняют оба редактора, итоги сравниваются; расхождение
//! ужимается - шаги убираются, пока расходится, - до короткой записи.
//!
//! Запуск из корня репозитория: `cargo run -q -p pepe-replay --bin random -- [первое зерно]
//! [сколько зёрен] [прогонов рядом]`, обычно `-- 1 300 3`; с `PEPE_RANDOM_RELEASE=1` редакторы
//! собираются с оптимизацией. Итоги - в `$TMPDIR/pepe-random`:
//! `итог.txt` - строка на зерно, `ужато/зерно-N.txt` - короткая запись расхождения с рассказом
//! сравнения в примечаниях, `зёрна/зерно-N.txt` - её полная запись. Одну запись не из `replay/`
//! редакторы исполняют так же: `PEPE_REPLAY_RECORDS=<файл или каталог> PEPE_REPLAY=<итоги>`
//! и тест `replay` крейта.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use pepe_replay::{
    Frame, Place, RECORDS, compare,
    random::{self, STAGES, Stage},
};

/// Больше прогонов на ужатие одного расхождения не делается.
const TRIES: usize = 150;
/// Дольше запись не исполняется: редактор завис.
const LONGEST: Duration = Duration::from_secs(120);
/// Задано - редакторы собираются с оптимизацией: прогоны в разы быстрее, сборка дольше.
const RELEASE: &str = "PEPE_RANDOM_RELEASE";

fn main() -> ExitCode {
    let words: Vec<u64> = (std::env::args().skip(1))
        .map(|word| word.parse().expect("числа: первое зерно, сколько, рядом"))
        .collect();
    let (first, count, jobs) = match words[..] {
        [] => (1, 300, 3),
        [first] => (first, 300, 3),
        [first, count] => (first, count, 3),
        [first, count, jobs, ..] => (first, count, jobs.max(1)),
    };
    let out = std::env::temp_dir().join("pepe-random");
    for dir in ["зёрна", "ужато", "прогоны"] {
        fs::create_dir_all(out.join(dir)).expect("каталог итогов");
    }
    let editors = Editors::build();
    let strokes = random::strokes();
    let places: Vec<Vec<(f64, f64)>> = (STAGES.iter())
        .map(|stage| editors.places(stage, &out.join("прогоны/обстановка")))
        .collect();
    let next = AtomicU64::new(first);
    let lines = Mutex::new(Vec::new());
    let kinds = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for job in 0..jobs {
            let (editors, strokes, places, next, lines, out, kinds) =
                (&editors, &strokes, &places, &next, &lines, &out, &kinds);
            scope.spawn(move || {
                let work = Work {
                    dir: out.join(format!("прогоны/{job}")),
                    place: format!("pepe-random-{job}"),
                };
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + count {
                        break;
                    }
                    let at = seed as usize % STAGES.len();
                    let steps = random::steps(seed, &STAGES[at], &places[at], strokes);
                    let line = editors.seed(seed, (&STAGES[at], steps), &work, out, kinds);
                    println!("{line}");
                    lines.lock().expect("итоги").push((seed, line));
                }
            });
        }
    });
    let mut lines = lines.into_inner().expect("итоги");
    lines.sort();
    let mut told: Vec<String> = lines.into_iter().map(|(_, line)| line).collect();
    let differ = told
        .iter()
        .filter(|line| line.contains("РАЗОШЛОСЬ"))
        .count();
    let fell = told
        .iter()
        .filter(|line| line.contains("эталон упал"))
        .count();
    let hung = told.iter().filter(|line| line.contains("завис")).count();
    let kinds = kinds.into_inner().expect("виды");
    told.push(format!("видов расхождений {}:", kinds.len()));
    told.extend(
        kinds
            .into_iter()
            .map(|(kind, seed)| format!("    зерно-{seed}: {kind}")),
    );
    told.push(format!(
        "зёрен {count}: разошлось {differ}, эталон упал {fell}, из них завис {hung}"
    ));
    fs::write(out.join("итог.txt"), told.join("\n") + "\n").expect("итог");
    println!("{}", told.last().expect("итог"));

    match differ {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// Вид расхождения: первое отличие без чисел и имён шагов.
fn kind(told: &[String]) -> String {
    let lines: Vec<&str> = told.iter().flat_map(|line| line.lines()).collect();
    let kind = match lines.iter().position(|line| line.contains("panicked at")) {
        Some(at) if lines[0].starts_with("новый упал") => {
            let place = lines[at].split("panicked at ").nth(1).unwrap_or("");
            let why = lines.get(at + 1).copied().unwrap_or("");
            format!("новый упал: {place} {why}")
        }
        _ => match lines.iter().position(|line| line.contains(", шаг ")) {
            Some(at) => {
                let fields = (lines[at + 1..].iter())
                    .take_while(|line| line.starts_with("    "))
                    .filter_map(|line| line.trim().split(": ").next());
                format!("поля {}", fields.collect::<Vec<_>>().join(", "))
            }
            None => {
                // Первая запись первого разошедшегося прямоугольника.
                let rect = lines
                    .iter()
                    .position(|line| line.contains(": разошлось точек"));
                let after = rect.map_or(&lines[..0], |at| &lines[at..]);
                let change = after.iter().find(|line| line.starts_with("    "));
                format!("кадр: {}", change.map_or("", |line| line.trim()))
            }
        },
    };
    let plain = kind
        .chars()
        .filter(|sign| !sign.is_ascii_digit() && *sign != '.');

    plain.collect::<String>().chars().take(140).collect()
}

/// Тестовые программы обоих редакторов.
struct Editors {
    root: PathBuf,
    main: PathBuf,
    next: PathBuf,
}

/// Каталог прогонов одного потока и его место у редакторов.
struct Work {
    dir: PathBuf,
    place: String,
}

/// Чем кончилась запись.
enum Seen {
    Same,
    /// Эталон не исполнил запись: запись не годится.
    Fell(String),
    Differs(Vec<String>),
}

impl Editors {
    fn build() -> Editors {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = root.canonicalize().expect("корень репозитория");
        let built = |args: &[&str]| {
            let cargo = std::env::var("CARGO").unwrap_or("cargo".into());
            let release = std::env::var_os(RELEASE).map(|_| "--release");
            let done = Command::new(cargo)
                .args(["test", "--no-run", "--message-format=json"])
                .args(release)
                .args(args)
                .current_dir(&root)
                .output()
                .expect("cargo");
            assert!(done.status.success(), "сборка {args:?} не удалась");
            let text = String::from_utf8_lossy(&done.stdout);
            let line = text.lines().rev().find_map(|line| {
                let (_, rest) = line.split_once("\"executable\":\"")?;
                Some(rest.split('"').next()?.to_owned())
            });

            PathBuf::from(line.expect("тестовая программа"))
        };

        Editors {
            main: built(&["-p", "pepe", "--bin", "pepe"]),
            next: built(&["-p", "pepe-next", "--lib"]),
            root,
        }
    }

    /// Исполняет запись `record` одним редактором, итоги - в `out`; ошибка - конец вывода теста.
    fn play(&self, main: bool, record: &Path, out: &Path, place: &str) -> Result<(), String> {
        let (program, test, dir) = match main {
            true => (&self.main, "app::replay::player::replay", "crates/pepe"),
            false => (&self.next, "scenarios::replay::replay", "crates/next"),
        };
        let _ = fs::remove_dir_all(out);
        let told = out.with_extension("log");
        let mut child = Command::new(program)
            .args([test, "--exact", "--test-threads=1", "--nocapture"])
            .env("PEPE_REPLAY", out)
            .env(RECORDS, record)
            .env(Place::OWN, place)
            .current_dir(self.root.join(dir))
            .stdout(fs::File::create(&told).expect("вывод теста"))
            .stderr(
                fs::File::options()
                    .append(true)
                    .open(&told)
                    .expect("вывод теста"),
            )
            .spawn()
            .expect("тестовая программа");
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("тестовая программа") {
                break Some(status);
            }
            if start.elapsed() > LONGEST {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let text = fs::read_to_string(&told).unwrap_or_default();
        match status {
            Some(status) if status.success() => return Ok(()),
            None => {
                let last = text.lines().rev().find(|line| line.contains(", шаг "));
                return Err(format!(
                    "panicked at: завис после {}",
                    last.unwrap_or("начала")
                ));
            }
            Some(_) => {}
        }
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        let panic = lines.iter().position(|line| line.contains("panicked at"));
        let from = panic.map_or(lines.len().saturating_sub(12), |at| at.saturating_sub(2));

        Err(lines[from..(from + 12).min(lines.len())].join("\n"))
    }

    /// Места нажатий обстановки `stage`: по кадру main до первого шага.
    fn places(&self, stage: &Stage, dir: &Path) -> Vec<(f64, f64)> {
        fs::create_dir_all(dir).expect("каталог обстановки");
        let record = dir.join(format!("{}.txt", stage.name));
        let text = random::record("обстановка", stage, &["кадр начало".into()]);
        fs::write(&record, text).expect("запись обстановки");
        let out = dir.join("итог");
        self.play(true, &record, &out, "pepe-random-stage")
            .unwrap_or_else(|error| panic!("обстановка {}: {error}", stage.name));
        let frame = Frame::read(&out.join(stage.name), "начало").expect("кадр обстановки");

        random::places(&frame.list, stage)
    }

    /// Запись `steps` обоими редакторами и сравнение итогов.
    fn check(&self, name: &str, stage: &Stage, steps: &[String], work: &Work) -> Seen {
        fs::create_dir_all(&work.dir).expect("каталог прогона");
        let record = work.dir.join(format!("{name}.txt"));
        fs::write(&record, random::record(name, stage, steps)).expect("запись");
        let [main, next] = ["main", "next"].map(|side| work.dir.join(side));
        if let Err(error) = self.play(true, &record, &main, &work.place) {
            return Seen::Fell(error);
        }
        if let Err(error) = self.play(false, &record, &next, &work.place) {
            return Seen::Differs(vec![format!("новый упал:\n{error}")]);
        }
        let verdict = compare(&main, &next, &[]).expect("итоги прочитаны");
        if verdict.same {
            return Seen::Same;
        }
        let told = verdict
            .lines
            .into_iter()
            .filter(|line| !line.starts_with("ждёт "));

        Seen::Differs(told.collect())
    }

    /// Зерно `seed`: запись, сравнение и ужатие расхождения нового вида (`kinds` - вид и первое
    /// его зерно); строка итога.
    fn seed(
        &self,
        seed: u64,
        (stage, steps): (&Stage, Vec<String>),
        work: &Work,
        out: &Path,
        kinds: &Mutex<BTreeMap<String, u64>>,
    ) -> String {
        let name = format!("зерно-{seed}");
        let told = match self.check(&name, stage, &steps, work) {
            Seen::Same => return format!("{name}: совпало, шагов {}", steps.len()),
            Seen::Fell(error) => {
                let error = error.lines().find(|line| line.contains("panicked"));
                return format!("{name}: эталон упал: {}", error.unwrap_or(""));
            }
            Seen::Differs(told) => told,
        };
        let text = random::record(&name, stage, &steps);
        fs::write(out.join(format!("зёрна/{name}.txt")), text).expect("запись зерна");
        let kind = kind(&told);
        if let Some(first) = kinds.lock().expect("виды").get(&kind) {
            return format!("{name}: РАЗОШЛОСЬ, как зерно-{first}: {kind}");
        }
        kinds.lock().expect("виды").insert(kind, seed);
        let fell = told[0].starts_with("новый упал");
        let (short, told) = self.shrink(&name, stage, steps.clone(), (fell, told), work);
        let mut text = random::record(&name, stage, &short);
        let notes: Vec<String> = (told.iter().flat_map(|line| line.lines()))
            .take(40)
            .map(|line| format!("# {line}\n"))
            .collect();
        text.insert_str(0, &notes.concat());
        fs::write(out.join(format!("ужато/{name}.txt")), text).expect("ужатая запись");
        let first = told
            .first()
            .and_then(|line| line.lines().next())
            .unwrap_or("");

        format!(
            "{name}: РАЗОШЛОСЬ, шагов {} -> {}: {first}",
            steps.len(),
            short.len()
        )
    }

    /// Убирает куски шагов, пока запись расходится так же (`fell` - новый падает).
    fn shrink(
        &self,
        name: &str,
        stage: &Stage,
        mut steps: Vec<String>,
        (fell, mut told): (bool, Vec<String>),
        work: &Work,
    ) -> (Vec<String>, Vec<String>) {
        let (mut parts, mut tries) = (2, 0);
        while steps.len() > 1 && tries < TRIES {
            let size = steps.len().div_ceil(parts);
            let mut cut = false;
            for start in (0..steps.len()).step_by(size) {
                tries += 1;
                let mut fewer = steps.clone();
                fewer.drain(start..(start + size).min(steps.len()));
                if let Seen::Differs(now) = self.check(name, stage, &fewer, work)
                    && now[0].starts_with("новый упал") == fell
                {
                    (steps, told, cut) = (fewer, now, true);
                    parts = (parts - 1).max(2);
                    break;
                }
                if tries >= TRIES {
                    break;
                }
            }
            if !cut {
                if parts >= steps.len() {
                    break;
                }
                parts = (parts * 2).min(steps.len());
            }
        }

        (steps, told)
    }
}
