//! Случайный ввод: по числу-зерну строит запись из 30-200 шагов - сочетания раскладки, набор,
//! нажатия и колесо по нарисованному, время, работа, перемены на диске, ответы сервера - и после
//! каждого шага сверяет окно с правилами: ни один компонент не запаниковал, кадр по частям равен
//! целому (`exec/screen.rs`), а нарисованный ещё раз - прежнему, компоненты согласны
//! (`Harness::check`). Запись с ошибкой ужимается - шаги убираются, пока ошибка та же, - и пишется в
//! `target/random/зерно-N.txt`: готовая запись для `replay/ошибки/`.
//!
//! Идёт отдельной командой, в обычном прогоне его нет:
//! `PEPE_RANDOM="<первое зерно> <сколько>" cargo test -p pepe --lib -- --ignored random_input`.

use std::{
    cell::RefCell,
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use pepe_replay::{RunDir, Step};

use super::{keys_table::assigned_shortcuts, replay::Player};

/// Первое зерно и число записей, если их не назвали.
const DEFAULT_SEEDS: (u64, u64) = (1, 100);

/// Больше стольких прогонов на ужатие одной записи не делается.
const MAX_SHRINK_RUNS: usize = 300;

/// Через сколько шагов начатое доводится до конца и проверяется согласие компонентов.
const CHECK_INTERVAL: usize = 25;

/// Числа по зерну: splitmix64.
struct Rng(u64);

impl Rng {
    fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);

        z ^ (z >> 31)
    }

    /// Число от нуля до `limit`, без него.
    fn number_below(&mut self, limit: usize) -> usize {
        (self.number() % limit.max(1) as u64) as usize
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.number_below(from.len())]
    }

    /// Правда с вероятностью `percent` из ста.
    fn chance(&mut self, percent: usize) -> bool {
        self.number_below(100) < percent
    }
}

/// Начальное состояние случайных записей.
struct Stage {
    /// Строки записи до `---`.
    setup: &'static str,
    /// Файлы, которые меняются на диске; последнего в начальном состоянии нет.
    files: &'static [&'static str],
    has_server: bool,
}

const STAGES: [Stage; 4] = [
    Stage {
        setup: "окно 1000x600 масштаб 1
настройки
    theme = dark
    inlay_hints = off
программы git
git
файл a.txt
    alpha beta
    foo bar foo
        baz(1, 2);
файл src/b.rs повтор 40
    fn f{n}(x: u32) -> u32 { x + {n} } // строка {n}
файл src/c.md
    # Заголовок
    Текст с **жирным** и `кодом`.
файл d/e.txt
    один
    два
сеанс
    tab <проект>/a.txt
    tab <проект>/src/b.rs
    tab <проект>/src/c.md
    shown <проект>/a.txt
",
        files: &["a.txt", "src/b.rs", "src/c.md", "d/e.txt", "d/new.txt"],
        has_server: false,
    },
    Stage {
        setup: "окно 900x500 масштаб 1.25
настройки
    theme = light
    inlay_hints = off
    server.typescript = tsls --stdio
программы git curl
файл a.ts
    const word = \"abc\";
    word
    import { Shape } from \"./shape\";
файл shape.ts
    export class Shape { static count(n: number) { return n; } }
сеанс
    tab <проект>/a.ts
    tab <проект>/shape.ts
    shown <проект>/a.ts
сервер typescript
    initialize {\"capabilities\": {\"completionProvider\": {\"triggerCharacters\": [\".\"]}, \"hoverProvider\": true, \"textDocumentSync\": 2}}
    textDocument/completion [{\"label\": \"length\", \"kind\": 10, \"detail\": \"number\"}, {\"label\": \"slice\", \"kind\": 2}]
    textDocument/hover {\"contents\": {\"kind\": \"markdown\", \"value\": \"const word: string\"}}
",
        files: &["a.ts", "shape.ts", "other.ts"],
        has_server: true,
    },
    Stage {
        setup: "окно 1100x600 масштаб 1
настройки
    theme = light
    inlay_hints = off
    wrap = on
программы git
файл a.txt повтор 30
    строка {n}: alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi
файл b.txt
    второй
файл c.txt
    третий
файл d/e.txt
    четвёртый
сеанс
    tab <проект>/a.txt
    tab <проект>/b.txt
    tab <проект>/c.txt
    shown <проект>/a.txt
",
        files: &["a.txt", "b.txt", "c.txt", "d/e.txt", "f.txt"],
        has_server: false,
    },
    Stage {
        setup: "окно 900x700 масштаб 1.5
настройки
    theme = dark
    inlay_hints = off
программы git
файл символы.txt данные символы.txt
файл абзац.txt повтор 5
    שלום עולם, זה עורך טקסט PepeCode {n} (כמו כאן) שמציג שורות מימין לשמאל
    \tlatin مرحبا بالعالم {n} 漢字 [x] 👨\u{200d}👩\u{200d}👧
файл b.txt
    второй
сеанс
    tab <проект>/символы.txt
    tab <проект>/абзац.txt
    shown <проект>/абзац.txt
",
        files: &["символы.txt", "абзац.txt", "b.txt", "שלום.txt"],
        has_server: false,
    },
];

const TYPED: [&str; 15] = [
    "foo", "a", " ", "\\n", "Ж", "x.", "()", "{", "\\t", "word", "🙂", "漢", "שלום", "e\u{301}",
    "\u{200b}",
];
/// Набор через метод ввода: неподтверждённый текст меняется, подтверждается или отменяется.
const COMPOSED: [&str; 6] = [
    "ime \"ni\" 2",
    "ime \"你好\" 1",
    "ime \"בד\" 1",
    "ime \"\" 0",
    "ime готово \"你好\"",
    "ime готово \"한\"",
];
const TIMES: [u64; 6] = [16, 16, 50, 100, 300, 1000];
const WHEEL_DIRECTIONS: [&str; 4] = ["вниз", "вверх", "влево", "вправо"];

/// Выбирает шаги по зерну и по нарисованному в нынешнем кадре.
struct Generator<'a> {
    rng: Rng,
    stage: &'a Stage,
    shortcuts: &'a [String],
    seed: u64,
    /// Каких файлов сейчас нет на диске.
    missing_files: Vec<bool>,
}

impl<'a> Generator<'a> {
    fn new(seed: u64, stage: &'a Stage, shortcuts: &'a [String]) -> Self {
        let mut missing_files = vec![false; stage.files.len()];
        missing_files[stage.files.len() - 1] = true;

        Generator {
            rng: Rng(seed ^ 0x005e_ed0f_5eed),
            stage,
            shortcuts,
            seed,
            missing_files,
        }
    }

    /// Точка: чаще - середина нарисованного, кроме больших заливок, иначе - любая.
    fn point(&mut self, player: &mut Player) -> String {
        let frame = player.picture();
        let (width, height) = (frame.width, frame.height);
        let is_small =
            |[left, top, right, bottom]: &[f32; 4]| right - left <= 400.0 && bottom - top <= 200.0;
        let places = frame.list.iter().filter_map(|entry| entry.place);
        let places: Vec<[f32; 4]> = places.filter(is_small).collect();
        let (x, y) = match self.rng.chance(85) && !places.is_empty() {
            true => {
                let [left, top, right, bottom] = *self.rng.pick(&places);

                (
                    ((left + right) / 2.0) as usize,
                    ((top + bottom) / 2.0) as usize,
                )
            }
            false => (self.rng.number_below(width), self.rng.number_below(height)),
        };

        format!("{} {}", x.min(width - 1), y.min(height - 1))
    }

    /// Строки шага с номером `number`.
    fn step(&mut self, number: usize, player: &mut Player) -> String {
        match self.rng.number_below(100) {
            0..30 => format!("клавиша {}", self.rng.pick(self.shortcuts)),
            30..35 => (*self.rng.pick(&COMPOSED)).into(),
            35..42 => format!("набрать \"{}\"", self.rng.pick(&TYPED)),
            42..55 => {
                let point = self.point(player);
                let button = if self.rng.chance(12) {
                    " право"
                } else {
                    ""
                };
                let times = self.rng.pick(&["", "", "", " дважды", " трижды"]);

                format!("щелчок {point}{button}{times}")
            }
            55..60 => {
                let (from, to) = (self.point(player), self.point(player));

                format!("нажать {from}\nуказатель {to}\nотпустить {to}")
            }
            60..68 => {
                let (point, direction) = (self.point(player), self.rng.pick(&WHEEL_DIRECTIONS));
                let modifiers = self.rng.pick(&["", "", "", " Ctrl", " Shift"]);

                format!(
                    "колесо {point} {direction} {}{modifiers}",
                    1 + self.rng.number_below(3)
                )
            }
            68..73 => format!("указатель {}", self.point(player)),
            73..81 => format!("время {}", self.rng.pick(&TIMES)),
            81..90 => "работа".into(),
            90..95 => self.disk_change(number),
            95 => "размер окна 700x420".into(),
            96 => "фокус нет\nфокус есть".into(),
            _ if self.stage.has_server => "сервер".into(),
            _ => "работа".into(),
        }
    }

    fn disk_change(&mut self, number: usize) -> String {
        let index = self.rng.number_below(self.stage.files.len());
        let file = self.stage.files[index];
        let is_removal = !self.missing_files[index] && self.rng.chance(33);
        self.missing_files[index] = is_removal;
        match is_removal {
            true => format!("диск удалить {file}"),
            false => format!("диск записать {file}\n    снаружи {} {number}", self.seed),
        }
    }
}

thread_local! {
    /// Последняя паника потока: слова и место.
    static LAST_PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Исполняет шаги, которые даёт `next_step`, пока они есть, и проверяет окно после каждого.
/// Возвращает исполненные шаги и ошибку, если она случилась.
fn run(
    setup: &str,
    run_dir: &Path,
    mut next_step: impl FnMut(usize, &mut Player) -> Option<String>,
) -> (Vec<String>, Option<String>) {
    let _ = fs::remove_dir_all(run_dir);
    pepe_core::local_revisions(1);
    let parse = |steps: &str| pepe_replay::parse(&format!("{setup}---\n{steps}\n"));
    let mut steps = Vec::new();
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut player = Player::new(&parse("").expect("начальное состояние"), run_dir);
        while let Some(text) = next_step(steps.len(), &mut player) {
            steps.push(text);
            let recording = parse(&steps[steps.len() - 1]).expect("шаг разобран");
            for (_, step) in &recording.steps {
                // Шаг ужатой записи может остаться без своего файла.
                let is_impossible = matches!(step, Step::Remove(path) if !player.has_file(path));
                if is_impossible {
                    continue;
                }
                player.step(step);
                if player.has_panicked() {
                    let reason = LAST_PANIC.take();
                    panic!("паника компонента: {reason}");
                }
                if player.is_closed() {
                    return;
                }
                player.check_frame();
            }
            if steps.len().is_multiple_of(CHECK_INTERVAL) {
                player.settle_and_check();
            }
        }
        player.settle_and_check();
    }));

    (steps, result.err().map(|_| LAST_PANIC.take()))
}

/// Вид ошибки: слова и место паники без чисел.
fn kind(error: &str) -> String {
    error
        .chars()
        .filter(|sign| !sign.is_ascii_digit())
        .take(160)
        .collect()
}

/// Убирает из записи шаги - кусками, потом по одному, - пока ошибка того же вида.
fn shrink(setup: &str, run_dir: &Path, mut steps: Vec<String>, error: &str) -> Vec<String> {
    let (mut run_count, mut length) = (0, steps.len().div_ceil(2));
    while length > 0 && run_count < MAX_SHRINK_RUNS {
        let (mut start, initial_count) = (0, steps.len());
        while start < steps.len() && run_count < MAX_SHRINK_RUNS {
            let mut shorter = steps.clone();
            shorter.drain(start..(start + length).min(steps.len()));
            let (_, new_error) = run(setup, run_dir, |number, _| shorter.get(number).cloned());
            run_count += 1;
            match new_error.is_some_and(|new_error| kind(&new_error) == kind(error)) {
                true => steps = shorter,
                false => start += length,
            }
        }
        if length > 1 || steps.len() == initial_count {
            length /= 2;
        }
    }

    steps
}

#[test]
#[ignore = "случайный ввод: отдельной командой"]
fn random_input() {
    let words = std::env::var("PEPE_RANDOM").unwrap_or_default();
    let numbers: Vec<u64> = (words.split_whitespace())
        .map(|word| word.parse().expect("PEPE_RANDOM - первое зерно и сколько"))
        .collect();
    let (first_seed, count) = match numbers[..] {
        [] => DEFAULT_SEEDS,
        [seed] => (seed, 1),
        [seed, count, ..] => (seed, count),
    };
    let shortcuts: Vec<String> = (assigned_shortcuts().into_iter())
        .map(|shortcut| shortcut.file_name())
        .collect();
    let outcomes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/random");
    fs::create_dir_all(&outcomes).expect("каталог итогов");
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| {
        LAST_PANIC.set(info.to_string());
    }));
    let (next_seed, failures) = (AtomicU64::new(first_seed), Mutex::new(Vec::new()));
    let play_seeds = |thread: usize| {
        let run_dir = RunDir::lock(&format!("pepe-random-{thread}"));
        loop {
            let seed = next_seed.fetch_add(1, Ordering::Relaxed);
            if seed >= first_seed + count {
                return;
            }
            let stage = &STAGES[seed as usize % STAGES.len()];
            let mut generator = Generator::new(seed, stage, &shortcuts);
            let length = 30 + generator.rng.number_below(171);
            let (steps, error) = run(stage.setup, &run_dir.dir, |number, player| {
                (number < length).then(|| generator.step(number, player))
            });
            let Some(error) = error else {
                println!("зерно {seed}: {} шагов", steps.len());
                continue;
            };
            let steps = shrink(stage.setup, &run_dir.dir, steps, &error);
            println!("зерно {seed}: ОШИБКА, {} шагов: {error}", steps.len());
            let file = outcomes.join(format!("зерно-{seed}.txt"));
            let comment = error.replace('\n', "\n# ");
            let text = format!(
                "# Случайный ввод, зерно {seed}.\n# {comment}\n{}---\n{}\n",
                stage.setup,
                steps.join("\n")
            );
            fs::write(&file, text).expect("запись ошибки");
            failures.lock().expect("ошибки").push((kind(&error), seed));
        }
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        std::thread::scope(|scope| {
            for thread in 0..std::thread::available_parallelism().map_or(1, usize::from) {
                scope.spawn(move || play_seeds(thread));
            }
        });
    }));
    // Обработчик у процесса один: прежний возвращается, даже если сам прогон запаниковал.
    std::panic::set_hook(default_hook);
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
    let mut failures = failures.into_inner().expect("ошибки");
    failures.sort();
    let seeds: Vec<u64> = failures.iter().map(|(_, seed)| *seed).collect();
    failures.dedup_by(|next, previous| next.0 == previous.0);
    assert!(
        failures.is_empty(),
        "записи - в target/random, зёрна {seeds:?}, видов ошибок {}: {failures:#?}",
        failures.len()
    );
}
