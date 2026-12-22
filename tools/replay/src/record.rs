//! Запись: начальное состояние и шаги ввода.
//!
//! Строка - одно слово-команда и её значения; строки с отступом в 4 пробела - её текст; `#` в
//! начале строки - примечание. До строки `---` - начальное состояние:
//!
//! ```text
//! окно 900x500 масштаб 1.5
//! настройки                    текст файла настроек
//!     theme = light
//! файл src/a.txt               текст файла проекта; `повтор N` - текст N раз, {n} - номер;
//!     alpha                    `без-перевода` - без перевода строки в конце
//! сеанс                        файл прошлого сеанса: вкладки, панели; <проект> - корень
//!     tab <проект>/src/a.txt
//! git                          каталог проекта - репозиторий с одним коммитом
//! программы git rg             есть только эти программы
//! буфер "текст"                буфер обмена
//! сервер php                   поддельный сервер языка: метод и его ответ
//!     initialize {"capabilities": {}}
//! ```
//!
//! После `---` - шаги. Окно в фокусе, вся начальная работа сделана. Точка - в пикселях окна.
//! После каждого события окна рисуется кадр: нажатие находит то, что нарисовано.
//!
//! ```text
//! клавиша Ctrl+D               сочетание на раскладке US
//! клавиша-ru Ctrl+С            на русской
//! набрать "fo\n"               символы по одному, как с клавиатуры
//! держать Ctrl                 модификаторы до следующего `держать`; `держать -` - отпустить
//! указатель 10 20              движение в точку
//! указатель ушёл               из окна: отпускания кнопки не будет
//! нажать 10 20 [право] [Ctrl]  движение, если указатель не там, и нажатие кнопки
//! отпустить 10 20 [право]
//! щелчок 10 20 [право] [Ctrl] [дважды|трижды]
//! колесо 10 20 вниз 3 [Ctrl]   щелчки колеса: вниз, вверх, влево, вправо
//! тачпад 10 20 0 -15.5         сдвиг пальцев в пикселях; `тачпад 10 20 конец` - оторваны
//! щипок 10 20 0.08             доля жеста масштаба: больше нуля - пальцы разводят;
//!                              `конец` - оторваны
//! размер окна 800x600          окно стало такого размера
//! время 16                     мс; кадр - один, в конце
//!                              плавная прокрутка движется кадром: её конец, полоса и
//!                              мигание после неё считаются от кадра, поэтому до
//!                              проверки их - два шага
//! работа                       вся фоновая работа по порядку, пока не кончится
//! работа "чтение файла"        первая такая
//! упала работа "чтение файла"
//! сервер                       ответы серверов языков доставлены
//! сервер сказал {"method":..}
//! диск записать a.txt          текст - как у `файл`
//! диск удалить a.txt
//! диск перенести a.txt b.txt
//! фокус нет                    `фокус есть`
//! закрыть                      закрыть окно
//! окошко в-корзину             окошко-вопрос с этим именем; прежнее снимает сброс `Popup`,
//!                              а частые сбросы закрывают окно: между шагами - больше 10 с
//! меню места                   меню с данными с этим именем, так же
//! упал тексты                  часть редактора запаниковала и сброшена; имена сводят
//!                              помощники сценариев
//! кадр имя                     точки и список нарисованного в итог
//! ```

/// Запасные шрифты прогона: эмодзи и широкие символы. Код и интерфейс - встроенными.
pub const FONTS: [&str; 2] = [
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
];

#[derive(Debug, PartialEq)]
pub struct Recording {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub settings: String,
    /// Путь от корня и текст.
    pub files: Vec<(String, String)>,
    pub session: String,
    pub git: bool,
    /// `None` - окружение не проверено.
    pub programs: Option<Vec<String>>,
    pub clipboard: Option<String>,
    pub servers: Vec<Server>,
    /// Шаги с их строками в записи.
    pub steps: Vec<(String, Step)>,
}

#[derive(Debug, PartialEq)]
pub struct Server {
    pub language: String,
    /// Метод и ответ JSON.
    pub replies: Vec<(String, String)>,
}

/// Кнопка указателя.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RecordedButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

pub type Point = (f64, f64);

/// Шаг; `mods` - имена модификаторов с плюсом: `Ctrl+Shift`, без них - пусто.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Key {
        shortcut: String,
        russian: bool,
    },
    Type(String),
    HoldModifiers(String),
    Move(Point),
    Press {
        at: Point,
        button: RecordedButton,
        mods: String,
    },
    Release {
        at: Point,
        button: RecordedButton,
    },
    Click {
        at: Point,
        button: RecordedButton,
        mods: String,
        times: u32,
    },
    /// Щелчки колеса, как их отдаёт окно: вправо и вверх - больше нуля у сдвига содержимого.
    Wheel {
        at: Point,
        across: f32,
        along: f32,
        mods: String,
    },
    /// Сдвиг пальцев; `None` - оторваны.
    Touchpad {
        at: Point,
        delta: Option<Point>,
        mods: String,
    },
    /// Доля жеста масштаба; `None` - пальцы оторваны.
    Pinch {
        at: Point,
        delta: Option<f64>,
    },
    /// Указатель ушёл из окна.
    Leave,
    Resize(u32, u32),
    Time(u64),
    /// Вся работа или первая с этим именем.
    Work(Option<String>),
    /// Работа запаниковала.
    WorkPanics(String),
    DeliverReplies,
    ServerMessage(String),
    Write {
        path: String,
        text: String,
    },
    Remove(String),
    Rename(String, String),
    Focus(bool),
    Close,
    ComponentPanics(String),
    Question(String),
    Menu(String),
    Frame(String),
}

/// Строка записи с её текстом.
struct Line<'a> {
    number: usize,
    text: &'a str,
    body: Vec<&'a str>,
}

/// Разбор записи; ошибка - с номером строки.
pub fn parse(text: &str) -> Result<Recording, String> {
    let mut record = Recording {
        width: 1280,
        height: 800,
        scale: 1.0,
        settings: String::new(),
        files: Vec::new(),
        session: String::new(),
        git: false,
        programs: None,
        clipboard: None,
        servers: Vec::new(),
        steps: Vec::new(),
    };
    let mut staged = false;
    for line in lines(text)? {
        let at = |error: String| format!("строка {}: {error}", line.number);
        if line.text == "---" && !staged {
            staged = true;
        } else if staged {
            let step = parse_step(&line).map_err(at)?;
            if let Step::Frame(name) = &step
                && (record.steps.iter())
                    .any(|(_, known)| matches!(known, Step::Frame(other) if other == name))
            {
                return Err(at(format!("кадр {name} уже есть")));
            }
            record.steps.push((line.text.to_owned(), step));
        } else {
            parse_setup_line(&mut record, &line).map_err(at)?;
        }
    }
    match staged {
        true => Ok(record),
        false => Err("нет строки ---: шагов нет".into()),
    }
}

fn lines(text: &str) -> Result<Vec<Line<'_>>, String> {
    let mut lines: Vec<Line> = Vec::new();
    for (index, text) in text.lines().enumerate() {
        match (text.strip_prefix("    "), lines.last_mut()) {
            (Some(body), Some(line)) => line.body.push(body),
            (Some(_), None) => return Err(format!("строка {}: текст без команды", index + 1)),
            (None, Some(line)) if text.trim().is_empty() => line.body.push(""),
            (None, None) if text.trim().is_empty() => {}
            _ if text.starts_with('#') => {}
            _ => lines.push(Line {
                number: index + 1,
                text: text.trim_end(),
                body: Vec::new(),
            }),
        }
    }
    // Пустые строки после текста отделяют команды, а не входят в него.
    for line in &mut lines {
        while line.body.last() == Some(&"") {
            line.body.pop();
        }
    }

    Ok(lines)
}

fn parse_setup_line(record: &mut Recording, line: &Line) -> Result<(), String> {
    let (word, rest) = split(line.text);
    let bodied = matches!(word, "настройки" | "файл" | "сеанс" | "сервер");
    if !bodied && !line.body.is_empty() {
        return Err(format!("у `{word}` нет текста"));
    }
    match word {
        "окно" => {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            let [size, "масштаб", scale] = parts[..] else {
                return Err("надо: окно 900x500 масштаб 1.5".into());
            };
            let (width, height) = size.split_once('x').ok_or("размер - 900x500")?;
            (record.width, record.height) = (number(width)?, number(height)?);
            record.scale = number(scale)?;
        }
        "настройки" => record.settings = body(line, ""),
        "файл" => record.files.push(file(line, rest)?),
        "сеанс" => record.session = body(line, ""),
        "git" => record.git = true,
        "программы" => {
            record.programs = Some(rest.split_whitespace().map(Into::into).collect());
        }
        "буфер" => record.clipboard = Some(quoted(rest)?),
        "сервер" => {
            let replies = line.body.iter().map(|line| {
                let (method, reply) = split(line);
                match reply.is_empty() {
                    true => Err(format!("у метода {method} нет ответа")),
                    false => Ok((method.to_owned(), reply.to_owned())),
                }
            });
            record.servers.push(Server {
                language: rest.to_owned(),
                replies: replies.collect::<Result<_, _>>()?,
            });
        }
        _ => return Err(format!("в обстановке нет команды `{word}`")),
    }

    Ok(())
}

fn parse_step(line: &Line) -> Result<Step, String> {
    let (word, rest) = split(line.text);
    let writes = line.text.starts_with("диск записать ");
    if !writes && !line.body.is_empty() {
        return Err(format!("у `{word}` нет текста"));
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    let step = match word {
        "клавиша" | "клавиша-ru" if !rest.is_empty() => Step::Key {
            shortcut: rest.to_owned(),
            russian: word == "клавиша-ru",
        },
        "набрать" => Step::Type(quoted(rest)?),
        "держать" if rest == "-" => Step::HoldModifiers(String::new()),
        "держать" => {
            Step::HoldModifiers(mods(rest).ok_or("надо: держать Ctrl+Shift или -")?)
        }
        "указатель" if rest == "ушёл" => Step::Leave,
        "размер" => {
            let size = rest
                .strip_prefix("окна ")
                .ok_or("надо: размер окна 800x600")?;
            let (width, height) = size.split_once('x').ok_or("размер - 800x600")?;

            Step::Resize(number(width)?, number(height)?)
        }
        "щипок" => match words[..] {
            [x, y, by] => Step::Pinch {
                at: (number(x)?, number(y)?),
                delta: match by {
                    "конец" => None,
                    by => Some(number(by)?),
                },
            },
            _ => return Err("надо: щипок 10 20 0.08".into()),
        },
        "указатель" | "нажать" | "отпустить" | "щелчок" | "колесо" | "тачпад" =>
        {
            return pointer(word, &words);
        }
        "время" => Step::Time(number(rest)?),
        "работа" if rest.is_empty() => Step::Work(None),
        "работа" => Step::Work(Some(quoted(rest)?)),
        "упала" => Step::WorkPanics(quoted(
            rest.strip_prefix("работа ")
                .ok_or("надо: упала работа \"..\"")?,
        )?),
        "сервер" if rest.is_empty() => Step::DeliverReplies,
        "сервер" => Step::ServerMessage(
            rest.strip_prefix("сказал ")
                .ok_or("надо: сервер сказал {..}")?
                .to_owned(),
        ),
        "диск" => match words[..] {
            ["записать", ..] => {
                let (path, text) = file(line, split(rest).1)?;
                Step::Write { path, text }
            }
            ["удалить", path] => Step::Remove(path.to_owned()),
            ["перенести", from, to] => Step::Rename(from.to_owned(), to.to_owned()),
            _ => return Err("надо: диск записать, удалить или перенести".into()),
        },
        "фокус" if rest == "есть" => Step::Focus(true),
        "фокус" if rest == "нет" => Step::Focus(false),
        "закрыть" if rest.is_empty() => Step::Close,
        "окошко" if !rest.is_empty() => Step::Question(rest.to_owned()),
        "меню" if !rest.is_empty() => Step::Menu(rest.to_owned()),
        "упал" if !rest.is_empty() => Step::ComponentPanics(rest.to_owned()),
        "кадр" if !rest.is_empty() && !rest.contains(['/', ' ', '.']) => {
            Step::Frame(rest.to_owned())
        }
        _ => return Err(format!("нет такого шага: {}", line.text)),
    };

    Ok(step)
}

fn pointer(word: &str, words: &[&str]) -> Result<Step, String> {
    let [x, y, rest @ ..] = words else {
        return Err(format!("надо: {word} x y"));
    };
    let at = (number(x)?, number(y)?);
    let (by, rest) = match (word, rest) {
        ("колесо", [side, count, rest @ ..]) => {
            let count: f64 = number(count)?;
            let by = match *side {
                "вниз" => (0.0, -count),
                "вверх" => (0.0, count),
                "вправо" => (-count, 0.0),
                "влево" => (count, 0.0),
                _ => return Err("колесо: вниз, вверх, влево, вправо".into()),
            };
            (Some(by), rest)
        }
        ("тачпад", ["конец", rest @ ..]) => (None, rest),
        ("тачпад", [x, y, rest @ ..]) => (Some((number(x)?, number(y)?)), rest),
        ("колесо" | "тачпад", _) => return Err(format!("{word}: на сколько")),
        _ => (None, rest),
    };
    let (mut button, mut held, mut times) = (RecordedButton::Left, String::new(), 1);
    for word in rest {
        match *word {
            "лево" => button = RecordedButton::Left,
            "право" => button = RecordedButton::Right,
            "середина" => button = RecordedButton::Middle,
            "назад" => button = RecordedButton::Back,
            "вперёд" => button = RecordedButton::Forward,
            "дважды" => times = 2,
            "трижды" => times = 3,
            word => held = mods(word).ok_or_else(|| format!("лишнее: {word}"))?,
        }
    }

    Ok(match word {
        "указатель" if rest.is_empty() => Step::Move(at),
        "нажать" => Step::Press {
            at,
            button,
            mods: held,
        },
        "отпустить" => Step::Release { at, button },
        "щелчок" => Step::Click {
            at,
            button,
            mods: held,
            times,
        },
        "колесо" => {
            let (across, along) = by.unwrap_or_default();
            Step::Wheel {
                at,
                across: across as f32,
                along: along as f32,
                mods: held,
            }
        }
        "тачпад" => Step::Touchpad {
            at,
            delta: by,
            mods: held,
        },
        _ => return Err(format!("{word}: лишнее после точки")),
    })
}

/// `путь [повтор N] [без-перевода]` и текст строки.
fn file(line: &Line, rest: &str) -> Result<(String, String), String> {
    let mut words = rest.split_whitespace();
    let path = words.next().ok_or("нет пути файла")?;
    let (mut times, mut end) = (None, "\n");
    while let Some(word) = words.next() {
        match word {
            "повтор" => {
                times = Some(number::<usize>(words.next().ok_or("повтор - сколько")?)?)
            }
            "без-перевода" => end = "",
            _ => return Err(format!("лишнее после пути: {word}")),
        }
    }
    let text = match times {
        Some(times) => (1..=times)
            .map(|at| body(line, "\n").replace("{n}", &at.to_string()))
            .collect::<String>()
            .trim_end_matches('\n')
            .to_owned(),
        None => body(line, ""),
    };

    Ok((
        path.to_owned(),
        text.trim_end_matches('\n').to_owned() + end,
    ))
}

fn body(line: &Line, end: &str) -> String {
    line.body.join("\n") + end
}

fn split(line: &str) -> (&str, &str) {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));

    (word, rest.trim())
}

fn number<T: std::str::FromStr>(word: &str) -> Result<T, String> {
    word.parse().map_err(|_| format!("не число: {word}"))
}

/// `Ctrl+Shift`, если все части - модификаторы.
fn mods(word: &str) -> Option<String> {
    let known = |part| ["Ctrl", "Alt", "Shift", "Super"].contains(&part);

    word.split('+').all(known).then(|| word.to_owned())
}

/// Текст в прямых кавычках с `\n`, `\t`, `\"`, `\\`.
fn quoted(word: &str) -> Result<String, String> {
    let inner = (word.strip_prefix('"'))
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or_else(|| format!("надо в кавычках: {word}"))?;
    let (mut out, mut signs) = (String::new(), inner.chars());
    while let Some(sign) = signs.next() {
        out.push(match sign {
            '\\' => match signs.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(sign @ ('"' | '\\')) => sign,
                _ => return Err(format!("нет такого знака после \\: {word}")),
            },
            sign => sign,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &str = r#"# примечание
окно 900x500 масштаб 1.5
настройки
    theme = light

файл a.txt
    один

      два

файл b.txt повтор 2 без-перевода
    строка {n}
сервер php
    initialize {"capabilities": {}}
---
клавиша Ctrl+D
набрать "a\n\"б"
щелчок 10 20.5 право Ctrl+Shift дважды
колесо 1 2 вниз 3
тачпад 1 2 конец
щипок 1 2 -0.08
щипок 1 2 конец
указатель ушёл
размер окна 800x600
диск записать c.txt
    три
работа "чтение файла"
кадр первый
"#;

    #[test]
    fn record_is_read() {
        let record = parse(RECORD).unwrap();
        assert_eq!((record.width, record.height, record.scale), (900, 500, 1.5));
        assert_eq!(record.settings, "theme = light");
        let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
        let files = [
            file("a.txt", "один\n\n  два\n"),
            file("b.txt", "строка 1\nстрока 2"),
        ];
        assert_eq!(record.files, files);
        assert_eq!(record.servers[0].replies[0].0, "initialize");
        let steps: Vec<Step> = record.steps.into_iter().map(|(_, step)| step).collect();
        assert_eq!(steps[1], Step::Type("a\n\"б".into()));
        let click = Step::Click {
            at: (10.0, 20.5),
            button: RecordedButton::Right,
            mods: "Ctrl+Shift".into(),
            times: 2,
        };
        assert_eq!(steps[2], click);
        assert!(matches!(steps[3], Step::Wheel { along: -3.0, .. }));
        assert!(matches!(steps[4], Step::Touchpad { delta: None, .. }));
        let (path, text) = file("c.txt", "три\n");
        let pinch = |by| Step::Pinch {
            at: (1.0, 2.0),
            delta: by,
        };
        assert_eq!(steps[5..7], [pinch(Some(-0.08)), pinch(None)]);
        assert_eq!(steps[7..9], [Step::Leave, Step::Resize(800, 600)]);
        assert_eq!(steps[9], Step::Write { path, text });
        assert_eq!(steps[10], Step::Work(Some("чтение файла".into())));
    }

    #[test]
    fn mistakes_are_reported_with_the_line() {
        for (text, error) in [
            ("окно 900\n---\n", "строка 1: надо"),
            ("---\nнажать 1\n", "строка 2: надо: нажать x y"),
            ("---\nщелчок 1 2 Ctr\n", "строка 2: лишнее: Ctr"),
            ("---\nкадр а\nкадр а\n", "строка 3: кадр а уже есть"),
            (
                "---\nклавиша A\n    текст\n",
                "строка 2: у `клавиша` нет текста",
            ),
            ("клавиша A\n", "строка 1: в обстановке нет"),
            ("---\nразмер окна 800\n", "строка 2: размер - 800x600"),
            ("git\n", "нет строки ---"),
        ] {
            let told = parse(text).unwrap_err();
            assert!(told.starts_with(error), "{told}");
        }
    }
}
