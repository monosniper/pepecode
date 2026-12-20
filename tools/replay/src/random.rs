//! Случайные записи по числу-зерну: обстановка из готовых и 30-200 шагов - сочетания таблицы
//! клавиш main, набор, нажатия и колесо по местам кадра, время, работа, перемены на диске и
//! задержанные ответы сервера языка. Исполняет и ужимает их программа `random`. Шаг - строка
//! записи или несколько: ужатие убирает шаг целиком.

use crate::Entry;

/// Сочетания таблицы `keymap/today.txt` main.
pub const TABLE: &str = include_str!("../../../crates/pepe/src/keymap/today.txt");

/// Числа по зерну: splitmix64.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x005e_ed0f_5eed)
    }

    pub fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);

        z ^ (z >> 31)
    }

    /// Число от `0` до `below`, без `below`.
    pub fn below(&mut self, below: usize) -> usize {
        (self.number() % below.max(1) as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }

    /// Правда с вероятностью `percent` из ста.
    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// Обстановка случайных записей.
pub struct Stage {
    pub name: &'static str,
    /// Строки записи до `---`.
    pub setup: &'static str,
    /// Файлы проекта, которые меняются на диске; последний - не из обстановки.
    pub files: &'static [&'static str],
    /// Есть сервер языка: его ответы ждут шага `сервер`.
    pub server: bool,
    pub size: (u32, u32),
}

pub const STAGES: [Stage; 3] = [
    Stage {
        name: "тексты",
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
        server: false,
        size: (1000, 600),
    },
    Stage {
        name: "сервер",
        setup: "окно 900x500 масштаб 1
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
        server: true,
        size: (900, 500),
    },
    Stage {
        name: "панели",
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
        server: false,
        size: (1100, 600),
    },
];

/// Сочетания таблицы клавиш main по порядку первой встречи.
pub fn strokes() -> Vec<&'static str> {
    let mut seen = Vec::new();
    for line in TABLE.lines() {
        if let Some(stroke) = line.split(" | ").nth(1)
            && !seen.contains(&stroke)
        {
            seen.push(stroke);
        }
    }

    seen
}

/// Места для нажатий: середины нарисованного кадра обстановки `stage` в окне, кроме больших
/// заливок.
pub fn places(list: &[Entry], stage: &Stage) -> Vec<(f64, f64)> {
    let (width, height) = (f64::from(stage.size.0), f64::from(stage.size.1));
    let mut places: Vec<(f64, f64)> = Vec::new();
    for entry in list {
        let [left, top, right, bottom] = entry.place.map(f64::from);
        if right - left > 400.0 || bottom - top > 200.0 || right <= left || bottom <= top {
            continue;
        }
        let place = (
            ((left + right) / 2.0).floor(),
            ((top + bottom) / 2.0).floor(),
        );
        let inside = place.0 < width && place.1 < height;
        if inside && !places.contains(&place) {
            places.push(place);
        }
    }

    places
}

const TYPED: [&str; 12] = [
    "foo", "a", " ", "\\n", "Ж", "x.", "()", "{", "\\t", "word", "🙂", "漢",
];
const TIMES: [u64; 6] = [16, 16, 50, 100, 300, 1000];
const WHEEL: [&str; 4] = ["вниз", "вверх", "влево", "вправо"];

/// Шаги записи по зерну: строка шага с её текстом; кадры - каждые 25 шагов и в конце.
pub fn steps(seed: u64, stage: &Stage, places: &[(f64, f64)], strokes: &[&str]) -> Vec<String> {
    let mut rng = Rng::new(seed);
    let length = 30 + rng.below(171);
    let mut steps = Vec::new();
    let (width, height) = stage.size;
    let mut absent = vec![false; stage.files.len()];
    absent[stage.files.len() - 1] = true;
    let point = |rng: &mut Rng| match rng.chance(85) && !places.is_empty() {
        true => *rng.pick(places),
        false => (
            rng.below(width as usize) as f64,
            rng.below(height as usize) as f64,
        ),
    };
    for at in 0..length {
        if at > 0 && at % 25 == 0 {
            steps.push(frame(&format!("к{}", at / 25)));
        }
        let roll = rng.below(100);
        let step = match roll {
            0..30 => format!("клавиша {}", rng.pick(strokes)),
            30..40 => format!("набрать \"{}\"", rng.pick(&TYPED)),
            40..55 => {
                let (x, y) = point(&mut rng);
                let button = match rng.chance(12) {
                    true => " право",
                    false => "",
                };
                let times = *rng.pick(&["", "", "", " дважды", " трижды"]);
                format!("щелчок {x} {y}{button}{times}")
            }
            55..60 => {
                let ((x, y), (to, down)) = (point(&mut rng), point(&mut rng));
                format!("нажать {x} {y}\nуказатель {to} {down}\nотпустить {to} {down}")
            }
            60..68 => {
                let (x, y) = point(&mut rng);
                let way = rng.pick(&WHEEL);
                let mods = *rng.pick(&["", "", "", " Ctrl", " Shift"]);
                format!("колесо {x} {y} {way} {}{mods}", 1 + rng.below(3))
            }
            68..73 => {
                let (x, y) = point(&mut rng);
                format!("указатель {x} {y}")
            }
            73..81 => time(*rng.pick(&TIMES)),
            81..91 => "работа".into(),
            91..96 => {
                let index = rng.below(stage.files.len());
                let file = stage.files[index];
                let remove = !absent[index] && rng.below(3) == 0;
                absent[index] = remove;
                match remove {
                    true => format!("диск удалить {file}"),
                    false => format!("диск записать {file}\n    снаружи {seed} {at}"),
                }
            }
            _ if stage.server => "сервер".into(),
            _ => "работа".into(),
        };
        steps.push(step);
    }
    steps.push("работа".into());
    steps.push(frame("конец"));

    steps
}

/// Время шагами по 16 мс: main ведёт доезды и протяжки кадрами, а в окне кадр - каждые 16 мс.
fn time(millis: u64) -> String {
    vec!["время 16"; (millis / 16).max(1) as usize].join("\n")
}

/// Кадр, когда доезды и протяжки кончились: main ведёт их кадрами, и шаг без времени (работа,
/// диск) у него - ещё кадр доезда, а у нового - нет.
fn frame(name: &str) -> String {
    format!("{}\nкадр {name}", time(400))
}

/// Запись: обстановка и шаги.
pub fn record(title: &str, stage: &Stage, steps: &[String]) -> String {
    let mut text = format!("# {title}\n{}---\n", stage.setup);
    for step in steps {
        text += step;
        text.push('\n');
    }

    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn records_parse_and_repeat_by_seed() {
        let strokes = strokes();
        assert!(strokes.len() > 1000, "{}", strokes.len());
        let places = [(10.0, 20.0), (300.0, 40.0)];
        for seed in 0..50 {
            let stage = &STAGES[seed as usize % STAGES.len()];
            let steps = steps(seed, stage, &places, &strokes);
            assert_eq!(steps, super::steps(seed, stage, &places, &strokes));
            let record = parse(&record("проба", stage, &steps)).expect("запись разобрана");
            assert!(record.steps.len() >= 30);
        }
        assert_ne!(
            steps(1, &STAGES[0], &places, &strokes),
            steps(2, &STAGES[0], &places, &strokes)
        );
    }
}
