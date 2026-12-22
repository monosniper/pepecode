//! Строка замера и таблица замеров инструмента замеров (`--measure`, feature `measure`):
//! "замер - p50/p99 - порог - итог".

use std::{path::PathBuf, process::ExitCode, time::Instant};

/// Бюджет кадра при 120 Гц, мс.
pub const BUDGET: f64 = 8.3;
/// Включение переноса и смена ширины на 300 тыс. строк, мс: одиночное действие.
pub const WRAP: f64 = 150.0;
/// Ранжирование файлов на букву, мс: идёт в фоновом потоке.
pub const RANK: f64 = 50.0;
/// Загрузка грамматики и первая подсветка, мс: один раз за запуск, в фоновом потоке.
pub const GRAMMAR: f64 = 300.0;
/// Повторов на замер кадра.
pub const FRAMES: usize = 300;

/// Строка файлов замера кадра.
pub const SAMPLE_LINE: &str = "    let value = compute(index, &mut state); // комментарий к строке";
/// Набранное в строке дополнения, по 50 раз.
pub const COMPLETED: [&str; 6] = ["pu", "pub", "publ", "pf", "prf", "re"];
/// Набор по буквам в строке поиска файла; последние два - без совпадений и с опечаткой.
pub const RANKED: [&str; 5] = [
    "AccountService",
    "acsrv",
    "controller.php",
    "qqzzxxw",
    "Acountsrevice",
];

/// Файлы языков с грамматиками замера грамматик: имя у языка, известного настройкам.
pub const LANGUAGES: [&str; 26] = [
    "a.php",
    "a.js",
    "a.ts",
    "a.tsx",
    "a.rs",
    "a.html",
    "a.json",
    "a.css",
    "a.sql",
    "a.md",
    "a.yaml",
    "a.sh",
    "Makefile",
    "a.toml",
    "a.xml",
    "a.py",
    "a.go",
    "a.ini",
    "a.java",
    "a.c",
    "a.cpp",
    "a.lua",
    "a.diff",
    "a.graphql",
    "a.rb",
    "a.twig",
];

/// Файлы замера кадра: в 300 тыс. строк, строки шире окна и длинные строки с токенами.
pub fn frame_files() -> [(&'static str, String); 3] {
    [
        ("обычные строки", format!("{SAMPLE_LINE}\n").repeat(300_000)),
        (
            "строки шире окна",
            format!("{}\n", SAMPLE_LINE.repeat(30)).repeat(10_000),
        ),
        // Токены по всей длине: наложение не должно идти по всей строке.
        (
            "длинные строки с токенами",
            format!("{}\n", SAMPLE_LINE.repeat(3_000)).repeat(300),
        ),
    ]
}

/// Файл замера переноса: 300 тыс. строк, каждая десятая - длинная.
pub fn wrap_text() -> String {
    let mut text = String::new();
    for index in 0..300_000 {
        match index % 10 {
            0 => text.push_str(&"    $value = call($argument, 'строка', 42); ".repeat(5)),
            _ => text.push_str("    $short = line($index);"),
        }
        text.push('\n');
    }

    text
}

/// Класс PHP в `lines` строк: методы с телами.
pub fn php_class(lines: usize) -> String {
    let mut text = String::from("<?php\n\nclass Service\n{\n");
    for index in 0..lines / 6 {
        text.push_str(&format!(
            "    public function call{index}($argument)\n    {{\n        \
             return $this->repository->find($argument, {index});\n    }}\n\n"
        ));
    }
    text.push_str("}\n");

    text
}

/// По какому значению замер сравнивается с порогом.
#[derive(Clone, Copy)]
pub enum Percentile {
    /// Медиана: одиночные кадры (страница, прыжок, правка).
    P50,
    /// 99-й процентиль: кадры подряд (прокрутка), в бюджет должен попасть почти каждый.
    P99,
}

/// Строка замера: время в мс, порог и по какому значению судят.
pub struct Measure {
    pub name: String,
    pub p50: f64,
    pub p99: f64,
    pub limit: f64,
    pub by: Percentile,
}

impl Measure {
    /// Замер по временам `times` в мс.
    pub fn of(name: String, mut times: Vec<f64>, limit: f64, by: Percentile) -> Self {
        times.sort_by(f64::total_cmp);
        let count = times.len();
        let (p50, p99) = (times[count / 2], times[count * 99 / 100]);

        Self {
            name,
            p50,
            p99,
            limit,
            by,
        }
    }

    /// Время, по которому судят, меньше порога, умноженного на `slack`.
    pub fn fits(&self, slack: f64) -> bool {
        let judged = match self.by {
            Percentile::P50 => self.p50,
            Percentile::P99 => self.p99,
        };

        judged < self.limit * slack
    }
}

/// Время `work` в мс.
pub fn time(work: impl FnOnce()) -> f64 {
    let started = Instant::now();
    work();

    started.elapsed().as_secs_f64() * 1e3
}

/// Группа замеров: имя для `PEPE_MEASURE` и замеры.
pub type Group = (&'static str, fn() -> Vec<Measure>);

/// Множитель порогов из `PEPE_MEASURE_SLACK`, по умолчанию 1: на общей машине CI время скачет в
/// разы, и порог с запасом ловит только провалы на порядок.
fn slack() -> f64 {
    let Ok(text) = std::env::var("PEPE_MEASURE_SLACK") else {
        return 1.0;
    };
    let slack = text.parse().ok().filter(|slack| *slack >= 1.0);

    slack.expect("PEPE_MEASURE_SLACK - число не меньше 1")
}

/// Таблица групп `groups`, только названных в `PEPE_MEASURE=frames,live`, если он есть; код
/// выхода 1 - есть превышение порога.
pub fn run(groups: &[Group]) -> ExitCode {
    header();
    let only = std::env::var("PEPE_MEASURE").ok();
    let wanted =
        |name: &str| (only.as_deref()).is_none_or(|only| only.split(',').any(|it| it == name));
    let slack = slack();
    let mut fits = true;
    for (_, rows) in groups.iter().filter(|(name, _)| wanted(name)) {
        fits &= print(rows(), slack);
    }

    if fits {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Шапка таблицы.
fn header() {
    println!(
        "{:<52} {:>9} {:>9} {:>11}  итог",
        "замер", "p50, мс", "p99, мс", "порог, мс"
    );
}

/// Строки замеров `rows` в таблицу; `true` - все в пороге, умноженном на `slack`.
fn print(rows: Vec<Measure>, slack: f64) -> bool {
    let mut fits = true;
    for row in rows {
        let (by, fit) = (
            if matches!(row.by, Percentile::P50) {
                "p50"
            } else {
                "p99"
            },
            row.fits(slack),
        );
        let verdict = if fit { "ок" } else { "превышение" };
        let limit = format!("{by} < {:.2}", row.limit * slack);
        println!(
            "{:<52} {:>9.2} {:>9.2} {limit:>11}  {verdict}",
            row.name, row.p50, row.p99
        );
        fits &= fit;
    }

    fits
}

/// Запуск до первого кадра с текстом, мс: порог - p99 замера (`pepe --measure`, окно без дисплея)
/// с запасом 10%.
pub const LAUNCH: f64 = 50.3;
/// Кадр прокрутки колесом с плавной прокруткой, мс: так же.
pub const SCROLL: f64 = 7.45;
/// Нажатие буквы и кадр, мс: так же.
pub const TYPING: f64 = 24.85;

/// Движение указателя с экраном настроек за шапку и кадр, мс, окно 1920x1013: худший p99 разделов
/// с запасом 10%.
pub const SETTINGS_DRAG: f64 = 6.46;
/// То же в окне 3840x2026 при масштабе 2.
pub const SETTINGS_DRAG_X2: f64 = 20.1;

/// Начальное состояние замера окном без дисплея: проект во временном каталоге, файл, окно,
/// точка над текстом и клавиши до середины текста.
pub struct Sample {
    pub root: PathBuf,
    /// Каталог состояния: свой, не пользователя.
    pub state: PathBuf,
    pub file: PathBuf,
    /// Окно, точки.
    pub size: (usize, usize),
    /// Точка над текстом.
    pub over: (f64, f64),
    /// Клавиши от начала текста до места набора.
    pub setup_keys: &'static [&'static str],
    limit: f64,
}

impl Sample {
    /// Проект `name` с файлом `file` с текстом `text`; порог - `limit`.
    fn new(name: &str, file: &str, text: &str, limit: f64) -> Self {
        let (root, state) = create_project(name, &[(file, text)]);
        let file = root.join(file);

        Sample {
            root,
            state,
            file,
            size: (1920, 1013),
            over: (1100.0, 500.0),
            setup_keys: &["PageDown"; 10],
            limit,
        }
    }

    /// Строка замера сценария по временам `times`.
    pub fn measure(&self, name: &str, times: Vec<f64>, by: Percentile) -> Measure {
        Measure::of(name.into(), times, self.limit, by)
    }
}

/// Каталог замера `name` во временном каталоге с файлами `files` (имя, текст): проект и
/// каталог состояния.
pub fn create_project(name: &str, files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let place = std::env::temp_dir().join(format!("pepe-measure-{}", std::process::id()));
    let (root, state) = (place.join(name), place.join(format!("{name}-state")));
    std::fs::create_dir_all(&root).expect("каталог замера");
    std::fs::create_dir_all(&state).expect("каталог замера");
    let root = root.canonicalize().expect("каталог замера");
    for (file, text) in files {
        std::fs::write(root.join(file), text).expect("файл замера");
    }

    (root, state)
}

/// Текст замеров на Rust: разбор строк кода `pepe-lib`.
pub const RUST: &str = include_str!("../../lib/src/lang/syntax/mod.rs");

/// Запуск: файл Rust в 900 строк.
pub fn launch() -> Sample {
    Sample::new("launch", "main.rs", RUST, LAUNCH)
}

/// Дополнение: класс PHP в 50 тыс. строк (`PEPE_COMPLETE_FILE` - свой файл), порог - кадр.
pub fn completion() -> Sample {
    let text = match std::env::var("PEPE_COMPLETE_FILE") {
        Ok(file) => std::fs::read_to_string(file).expect("PEPE_COMPLETE_FILE"),
        Err(_) => php_class(50_000),
    };

    Sample::new("completion", "complete.php", &text, BUDGET)
}

/// Клавиши перед каждым набранным в строке дополнения: с новой строки за нынешней.
pub const NEW_LINE: [&str; 3] = ["Esc", "End", "Enter"];

/// Прокрутка и набор: файл Rust в 21 тыс. строк, под порогом подсветки.
pub fn scroll(typing: bool) -> Sample {
    let limit = if typing { TYPING } else { SCROLL };

    Sample::new("scroll", "long.rs", &RUST.repeat(25), limit)
}
