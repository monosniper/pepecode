//! Замеры скорости для `--measure` (фича `measure`): исходные данные, пороги и таблица с временем,
//! порогом и итогом каждого замера.

use std::{path::PathBuf, process::ExitCode, time::Instant};

/// Время на кадр при 120 Гц, мс. Порог всего, что идёт в кадр: набора, прокрутки, перетаскивания,
/// наведения, мигания, поиска, дополнения - при любом размере файла и окна.
pub const BUDGET: f64 = 8.3;
/// Порог запуска, мс: окно с текстом появляется за три кадра экрана 60 Гц, и ожидания не видно.
pub const LAUNCH: f64 = 50.0;
/// Порог смены шрифта кода, мс: окно рисуется заново целиком, и это один кадр экрана 60 Гц.
pub const CODE_FONT: f64 = 16.7;
/// Порог включения переноса в тексте из 300 тыс. строк, мс: ответ на нажатие кажется мгновенным.
pub const WRAP: f64 = 100.0;
/// Порог упорядочивания файлов в фоне, мс: список готов раньше следующей буквы быстрого набора.
pub const RANK: f64 = 50.0;
/// Порог загрузки грамматики и первой подсветки в фоне, мс: цвета ждут один раз за запуск, а текст
/// уже можно читать.
pub const GRAMMAR: f64 = 300.0;
/// Порог от нажатия буквы до свежей подсветки большого файла в фоне, мс: слово перекрашивается,
/// пока его набирают.
pub const FRESH_COLORS: f64 = 150.0;
/// Сколько раз повторяется замер кадра.
pub const FRAMES: usize = 300;

/// Строка, из которой состоят файлы замера кадра.
pub const SAMPLE_LINE: &str = "    let value = compute(index, &mut state); // комментарий к строке";
/// Что набрано в строке в замере дополнения; каждое по 50 раз.
pub const COMPLETED: [&str; 6] = ["pu", "pub", "publ", "pf", "prf", "re"];
/// Что набирается по буквам в замере поиска файла. Для последних двух совпадений нет или в них
/// опечатка.
pub const RANKED: [&str; 5] = [
    "AccountService",
    "acsrv",
    "controller.php",
    "qqzzxxw",
    "Acountsrevice",
];

/// По файлу каждого языка в замере грамматик: у языка должно быть имя, известное настройкам.
pub const LANGUAGES: [&str; 31] = [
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
    "a.pp",
    "a.erb",
    "a.epp",
    "a.gotmpl",
    "a.nginx",
];

/// Файлы замера кадра: 300 тыс. обычных строк, строки шире окна, длинные строки с токенами.
pub fn frame_files() -> [(&'static str, String); 3] {
    [
        ("обычные строки", format!("{SAMPLE_LINE}\n").repeat(300_000)),
        (
            "строки шире окна",
            format!("{}\n", SAMPLE_LINE.repeat(30)).repeat(10_000),
        ),
        // Токены стоят по всей длине строки: наложение цветов не должно проходить её целиком.
        (
            "длинные строки с токенами",
            format!("{}\n", SAMPLE_LINE.repeat(3_000)).repeat(300),
        ),
    ]
}

/// Файлы замера подсветки: код на Rust почти в 1 МБ и в 300 тыс. строк.
pub fn highlighted_files() -> [(&'static str, String); 2] {
    let repeats_for = |count: usize, size: usize| count / size;

    [
        ("1 МБ", RUST.repeat(repeats_for(1 << 20, RUST.len()))),
        (
            "300 тыс. строк",
            RUST.repeat(repeats_for(300_000, RUST.lines().count())),
        ),
    ]
}

/// Код на Rust не меньше чем в `lines` строк: типы с документацией, методы, сопоставления и тесты,
/// имена не повторяются. Кончается целым объявлением.
pub fn rust_source(lines: usize) -> String {
    let mut text = String::from(
        "//! Учёт заказов: приём, проверка и расчёт.\n\n\
         use std::{collections::HashMap, fmt, sync::Arc};\n",
    );
    let block_lines = RUST_BLOCK.lines().count();
    for index in 0..(lines / block_lines + 1) {
        text.push_str(&RUST_BLOCK.replace("NN", &index.to_string()));
    }

    text
}

/// Повторяемая часть `rust_source`; вместо `NN` стоит номер.
const RUST_BLOCK: &str = r#"
/// Заказ вида NN: что куплено и в каком он состоянии.
#[derive(Clone, Debug, PartialEq)]
pub struct OrderNN<'a> {
    pub id: u64,
    pub customer: &'a str,
    items: Vec<(String, f64)>,
    state: StateNN,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateNN {
    Draft,
    Paid { at: u64 },
    Cancelled(&'static str),
}

impl<'a> OrderNN<'a> {
    const LIMIT: usize = 1_000 + NN;

    pub fn new(id: u64, customer: &'a str) -> Self {
        Self {
            id,
            customer,
            items: Vec::with_capacity(Self::LIMIT.min(16)),
            state: StateNN::Draft,
        }
    }

    /// Добавляет товар; цена не бывает отрицательной.
    pub fn add(&mut self, name: impl Into<String>, price: f64) -> Result<usize, String> {
        if price < 0.0 || self.items.len() >= Self::LIMIT {
            return Err(format!("заказ {}: товар не принят, цена {price:.2}", self.id));
        }
        self.items.push((name.into(), price)); // порядок важен для чека

        Ok(self.items.len())
    }

    pub fn total(&self, rates: &HashMap<String, f64>) -> f64 {
        let discounted = |(name, price): &(String, f64)| {
            let rate = rates.get(name).copied().unwrap_or(1.0);
            price * rate
        };

        match self.state {
            StateNN::Cancelled(_) => 0.0,
            StateNN::Draft | StateNN::Paid { .. } => self.items.iter().map(discounted).sum(),
        }
    }
}

impl fmt::Display for OrderNN<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (name, price)) in self.items.iter().enumerate() {
            writeln!(f, "{index:>3}. {name}\t{price}")?;
        }
        write!(f, "{} <{}>", self.id, self.customer)
    }
}

#[test]
fn order_NN_counts_its_total() {
    let mut order = OrderNN::new(NN, "Анна");
    assert_eq!(order.add("книга", 10.5), Ok(1));
    let shared = Arc::new(order);
    assert!(shared.total(&HashMap::new()) > 10.0, "{shared}");
}
"#;

/// Файл замера письма справа налево: строка в `length` символов из арабского, иврита, латиницы и
/// цифр между короткими.
pub fn right_to_left_text(length: usize) -> String {
    let words = "שלום עולם hello world 12345 مرحبا بالعالم (test) = value; ";
    let line: String = words.chars().cycle().take(length).collect();

    format!("начало\n{line}\nконец\n")
}

/// Файл замера переноса: 300 тыс. строк, каждая десятая длинная.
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

/// Класс PHP примерно в `lines` строк: методы с телами.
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

/// Какое из времён замера сравнивается с порогом.
#[derive(Clone, Copy)]
pub enum Percentile {
    /// Медиана: для разовых действий, которые повторяются в замере несколько раз.
    P50,
    /// 99-й процентиль: для кадров, где в порог должен попасть почти каждый.
    P99,
}

/// Итог замера: время в мс, порог и какое из времён с ним сравнивается.
pub struct Measure {
    pub name: String,
    pub p50: f64,
    pub p99: f64,
    pub limit: f64,
    pub by: Percentile,
}

impl Measure {
    /// Собирает замер из времён `times` в мс.
    pub fn of(name: String, mut times: Vec<f64>, limit: f64, by: Percentile) -> Self {
        assert!(!times.is_empty(), "{name}: ничего не замерено");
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

    /// Укладывается ли время в порог, умноженный на `slack`.
    pub fn fits(&self, slack: f64) -> bool {
        let compared = match self.by {
            Percentile::P50 => self.p50,
            Percentile::P99 => self.p99,
        };

        compared < self.limit * slack
    }
}

/// Сколько длится `work`, в мс.
pub fn time(work: impl FnOnce()) -> f64 {
    let started_at = Instant::now();
    work();

    started_at.elapsed().as_secs_f64() * 1e3
}

/// Группа замеров: имя для `PEPE_MEASURE` и функция, которая их проводит.
pub type Group = (&'static str, fn() -> Vec<Measure>);

/// Множитель порогов из `PEPE_MEASURE_SLACK`, по умолчанию 1. На общей машине CI время меняется в
/// разы, поэтому там порог берут с запасом: он ловит только грубое замедление.
fn slack() -> f64 {
    let Ok(text) = std::env::var("PEPE_MEASURE_SLACK") else {
        return 1.0;
    };
    let slack = text.parse().ok().filter(|slack| *slack >= 1.0);

    slack.expect("PEPE_MEASURE_SLACK - число не меньше 1")
}

/// Проводит замеры групп `groups` и печатает таблицу. Если задана `PEPE_MEASURE=frames,live`,
/// берутся только названные в ней группы. Код выхода 1 означает, что какой-то порог превышен,
/// названной группы нет или группа ничего не замерила. Файлы замеров после них удаляются.
pub fn run(groups: &[Group]) -> ExitCode {
    let chosen_names = std::env::var("PEPE_MEASURE").ok();
    let unknown_names = unknown_groups(chosen_names.as_deref(), groups);
    if !unknown_names.is_empty() {
        let names: Vec<&str> = groups.iter().map(|(name, _)| *name).collect();
        eprintln!(
            "PEPE_MEASURE: нет группы {}; есть {}",
            unknown_names.join(", "),
            names.join(", ")
        );

        return ExitCode::FAILURE;
    }
    print_header();
    let is_chosen = |name: &str| {
        (chosen_names.as_deref())
            .is_none_or(|chosen_names| chosen_names.split(',').any(|chosen| chosen == name))
    };
    let slack = slack();
    let mut is_within_limits = true;
    for (name, run_measures) in groups.iter().filter(|(name, _)| is_chosen(name)) {
        let rows = run_measures();
        if rows.is_empty() {
            println!("{name}: замеров нет");
            is_within_limits = false;
        }
        is_within_limits &= print_within_limits(rows, slack);
    }

    // Замерам без файлов удалять нечего.
    _ = std::fs::remove_dir_all(temp_root());

    if is_within_limits {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Имена из `chosen_names`, которых нет среди групп.
fn unknown_groups<'a>(chosen_names: Option<&'a str>, groups: &[Group]) -> Vec<&'a str> {
    let is_unknown = |name: &&str| groups.iter().all(|(group, _)| group != name);

    (chosen_names.into_iter())
        .flat_map(|names| names.split(','))
        .filter(is_unknown)
        .collect()
}

fn print_header() {
    println!(
        "{:<52} {:>9} {:>9} {:>11}  итог",
        "замер", "p50, мс", "p99, мс", "порог, мс"
    );
}

/// Печатает строки замеров `rows` и возвращает, уложились ли все в порог, умноженный на `slack`.
fn print_within_limits(rows: Vec<Measure>, slack: f64) -> bool {
    let mut is_within_limits = true;
    for row in rows {
        let (percentile, fits) = (
            if matches!(row.by, Percentile::P50) {
                "p50"
            } else {
                "p99"
            },
            row.fits(slack),
        );
        let verdict = if fits { "ок" } else { "превышение" };
        let limit = format!("{percentile} < {:.2}", row.limit * slack);
        println!(
            "{:<52} {:>9.2} {:>9.2} {limit:>11}  {verdict}",
            row.name, row.p50, row.p99
        );
        is_within_limits &= fits;
    }

    is_within_limits
}

/// Исходное состояние замера окном без дисплея: проект во временном каталоге, файл, окно, точка над
/// текстом и клавиши, которые приводят к середине текста.
pub struct Sample {
    pub root: PathBuf,
    /// Каталог состояния: свой у замера, а не каталог пользователя.
    pub state: PathBuf,
    pub file: PathBuf,
    /// Размер окна в точках.
    pub size: (usize, usize),
    /// Точка над текстом.
    pub over: (f64, f64),
    /// Клавиши от начала текста до места набора.
    pub setup_keys: &'static [&'static str],
    limit: f64,
}

impl Sample {
    /// Готовит проект `name` с файлом `file`, в котором текст `text`. `limit` - порог замера.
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

    /// Собирает замер сценария из времён `times`.
    pub fn measure(&self, name: &str, times: Vec<f64>, by: Percentile) -> Measure {
        Measure::of(name.into(), times, self.limit, by)
    }
}

/// Каталог всех файлов замеров этого процесса.
fn temp_root() -> PathBuf {
    std::env::temp_dir().join(format!("pepe-measure-{}", std::process::id()))
}

/// Создаёт во временном каталоге проект `name` с файлами `files` (имя, текст) и каталог состояния.
/// Возвращает пути обоих.
pub fn create_project(name: &str, files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let temp_root = temp_root();
    let (root, state) = (
        temp_root.join(name),
        temp_root.join(format!("{name}-state")),
    );
    std::fs::create_dir_all(&root).expect("каталог замера");
    std::fs::create_dir_all(&state).expect("каталог замера");
    let root = root.canonicalize().expect("каталог замера");
    for (file, text) in files {
        std::fs::write(root.join(file), text).expect("файл замера");
    }

    (root, state)
}

/// Текст на Rust для замеров: разбор строк кода из `pepe-lib`.
pub const RUST: &str = include_str!("../../lib/src/lang/syntax/mod.rs");

/// Замер запуска: файл Rust в 900 строк.
pub fn launch() -> Sample {
    Sample::new("launch", "main.rs", RUST, LAUNCH)
}

/// Замер дополнения: класс PHP в 50 тыс. строк или свой файл из `PEPE_COMPLETE_FILE`.
pub fn completion() -> Sample {
    let text = match std::env::var_os("PEPE_COMPLETE_FILE") {
        Some(file) => std::fs::read_to_string(file).expect("PEPE_COMPLETE_FILE"),
        None => php_class(50_000),
    };

    Sample::new("completion", "complete.php", &text, BUDGET)
}

/// Клавиши перед каждым набором в замере дополнения: они открывают новую строку за нынешней.
pub const NEW_LINE: [&str; 3] = ["Esc", "End", "Enter"];

/// Замер прокрутки и набора: файл Rust в 21 тыс. строк.
pub fn long_file() -> Sample {
    Sample::new("scroll", "long.rs", &rust_source(21_000), BUDGET)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_without_measures_is_a_failure() {
        let code = |groups: &[Group]| format!("{:?}", run(groups));
        assert_eq!(code(&[]), format!("{:?}", ExitCode::SUCCESS));
        let empty: Group = ("work", Vec::new);
        assert_eq!(code(&[empty]), format!("{:?}", ExitCode::FAILURE));
    }

    #[test]
    fn unknown_group_is_an_error() {
        let groups: [Group; 2] = [("frames", Vec::new), ("live", Vec::new)];
        assert!(unknown_groups(None, &groups).is_empty());
        assert!(unknown_groups(Some("live,frames"), &groups).is_empty());
        assert_eq!(unknown_groups(Some("live,frame,"), &groups), ["frame", ""]);
    }
}
