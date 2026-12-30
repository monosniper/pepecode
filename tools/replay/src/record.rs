//! Разбирает файл записи: начальное состояние и шаги ввода.
//!
//! Строка записи начинается со слова-команды, за ним идут её значения. Строки с отступом в 4
//! пробела - текст этой команды, строка с `#` в начале - примечание. До строки `---` описано
//! начальное состояние:
//!
//! ```text
//! окно 900x500 масштаб 1.5
//! настройки                    текст файла настроек
//!     theme = light
//! файл src/a.txt               текст файла проекта; `повтор N` - текст N раз, {n} - номер;
//!     alpha                    `без-перевода` - без перевода строки в конце; пустые строки
//!                              в конце текста не считаются;
//!                              `данные имя` - текст из `crates/pepe/tests/data/имя`
//! сеанс                        файл прошлого сеанса: вкладки, панели; <проект> - корень
//!     tab <проект>/src/a.txt
//! без-проекта                  окно открыто без проекта, а каталог проекта - в списке недавних
//! точки                        суть записи - пиксели: у кадров сверяются места и отпечаток точек
//! git                          каталог проекта - репозиторий с одним коммитом
//! запрос src/a.txt             открыт запрос на слияние, в котором у файла такой текст; нужен `git`
//!     beta
//! программы git rg             есть только эти программы
//! выпуск 1.0.0-beta.2          редактор установлен, а последней выпущена эта версия; её изменения
//!     Одно                     - по строке. `выпуск нет` - нет связи, `выпуск исходники` -
//!                              редактор собран из исходников
//! буфер "текст"                буфер обмена
//! сервер php                   поддельный сервер языка: метод и его ответ
//!     initialize {"capabilities": {}}
//! ```
//!
//! После `---` идут шаги. К первому из них окно уже в фокусе, а вся начальная работа сделана. После
//! каждого события окна рисуется кадр, поэтому нажатие попадает в то, что нарисовано.
//!
//! Место указателя (ниже - `<место>`) называется тем, что под ним. Точка нужна там, где надписи нет
//! или важны сами пиксели: край окна, полоса прокрутки, пустое место.
//!
//! ```text
//! вкладка "a.txt"              имя вкладки
//! строка "src/b.txt"           строка дерева: путь от корня проекта
//! код "a.txt" 3:5              символ показанного файла: строка и столбец с нуля
//! пункт "Закрыть"              строка открытого меню
//! кнопка "Сохранить"           кнопка или другая надпись окошка либо вопроса
//! надпись "foo" №2             любая надпись кадра; № - которая сверху вниз и слева направо, если
//!                              их несколько
//! значок ChevronLeft №2        значок кадра, № - так же
//! 10 20                        точка в пикселях окна
//! ... сдвиг 3 -1               после любого места: в пикселях от его точки
//! ```
//!
//! ```text
//! клавиша Ctrl+D               сочетание на раскладке US
//! клавиша-ru Ctrl+С            на русской
//! набрать "fo\n"               символы по одному, как с клавиатуры
//! ime "ni" 2                  метод ввода показывает неподтверждённый текст, курсор - перед этим
//!                              символом; `ime "" 0` - набор отменён
//! ime готово "你"              текст подтверждён
//! держать Ctrl                 модификаторы до следующего `держать`; `держать -` - отпустить
//! указатель <место>            движение
//! указатель ушёл               из окна: отпускания кнопки не будет
//! нажать <место> [право] [Ctrl]
//!                              движение, если указатель не там, и нажатие кнопки
//! отпустить <место> [право]
//! щелчок <место> [право] [Ctrl] [дважды|трижды]
//! колесо <место> вниз 3 [Ctrl] щелчки колеса: вниз, вверх, влево, вправо
//! тачпад <место> 0 -15.5       сдвиг пальцев в пикселях; `конец` вместо него - оторваны
//! щипок <место> 0.08           доля жеста масштаба: больше нуля - пальцы разводят;
//!                              `конец` - оторваны
//! размер окна 800x600          окно стало такого размера
//! время 16                     мс; кадр - один, в конце
//!                              плавную прокрутку двигает кадр, и от него считаются её
//!                              конец, полоса и мигание после неё: чтобы их проверить,
//!                              нужны два шага
//! работа                       вся фоновая работа по порядку, пока не кончится
//! работа "чтение файла"        первая такая
//! скачано 6                    загрузка обновления сообщила, сколько мегабайт готово
//! обрыв                        следующая загрузка обновления кончится без связи
//! сервер                       ответы серверов языков доставлены
//! сервер сказал {"method":..}
//! диск записать a.txt          текст - как у `файл`
//! диск удалить a.txt
//! диск перенести a.txt b.txt
//! фокус нет                    `фокус есть`
//! закрыть                      закрыть окно
//! окошко в-корзину             окошко-вопрос с этим именем; прежнее убирает сброс `Popup`, а
//!                              частые сбросы закрывают окно, поэтому между такими
//!                              шагами должно пройти больше 10 с
//! меню места                   меню с данными с этим именем, по тем же правилам
//! упал тексты                  часть редактора запаниковала и сброшена; имена сводят
//!                              помощники сценариев
//! кадр имя                     список нарисованного в итог
//! ```

/// Запасные шрифты прогона для эмодзи и широких символов. Код и интерфейс рисуются встроенными
/// шрифтами.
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
    /// Окно открыто с проектом; без него проект - в списке недавних.
    pub has_project: bool,
    /// Суть записи - пиксели: у кадров сверяются места нарисованного и точки.
    pub checks_points: bool,
    pub git: bool,
    /// Файлы открытого запроса на слияние и их тексты в нём; пусто - запрос не открыт.
    pub request_files: Vec<(String, String)>,
    /// `None` - окружение не проверено.
    pub programs: Option<Vec<String>>,
    pub clipboard: Option<String>,
    /// Выпуски, какими их видит редактор; `None` - обновления не настроены.
    pub release: Option<Release>,
    pub servers: Vec<Server>,
    /// Строка записи и шаг, который из неё прочитан.
    pub steps: Vec<(String, Step)>,
}

/// Последний выпуск редактора.
#[derive(Debug, PartialEq)]
pub enum Release {
    /// Номер и изменения.
    Published(String, Vec<String>),
    NoConnection,
    /// Редактор собран из исходников.
    Sources,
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

/// Место указателя: что под ним и сдвиг от точки этого места.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub target: Target,
    pub shift: Point,
}

/// Что под указателем.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Point(Point),
    /// Вкладка с этим именем.
    Tab(String),
    /// Строка дерева: путь от корня проекта.
    TreeRow(String),
    /// Символ показанного файла, строка и столбец с нуля.
    Code {
        file: String,
        line: usize,
        column: usize,
    },
    MenuItem(Label),
    /// Надпись окошка или вопроса.
    Button(Label),
    Label(Label),
    Icon(Label),
}

/// Надпись или имя значка.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    /// Который сверху вниз и слева направо, с единицы; `None` - он в кадре один.
    pub number: Option<usize>,
}

/// Шаг; в `mods` имена модификаторов через плюс (`Ctrl+Shift`), без них строка пустая.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Key {
        shortcut: String,
        russian: bool,
    },
    Type(String),
    /// Неподтверждённый текст метода ввода и место курсора в нём.
    Preedit(String, usize),
    /// Подтверждённый текст метода ввода.
    Compose(String),
    HoldModifiers(String),
    Move(Place),
    Press {
        at: Place,
        button: RecordedButton,
        mods: String,
    },
    Release {
        at: Place,
        button: RecordedButton,
    },
    Click {
        at: Place,
        button: RecordedButton,
        mods: String,
        times: u32,
    },
    /// Щелчки колеса в том виде, в каком их отдаёт окно: больше нуля - содержимое сдвигается вправо
    /// или вниз.
    Wheel {
        at: Place,
        across: f32,
        along: f32,
        mods: String,
    },
    /// Сдвиг пальцев; `None` - оторваны.
    Touchpad {
        at: Place,
        delta: Option<Point>,
        mods: String,
    },
    /// Доля жеста масштаба; `None` - пальцы оторваны.
    Pinch {
        at: Place,
        delta: Option<f64>,
    },
    /// Указатель ушёл из окна.
    Leave,
    Resize(u32, u32),
    Time(u64),
    /// Вся работа или первая с этим именем.
    Work(Option<String>),
    /// Сколько мегабайт обновления скачано.
    Downloaded(usize),
    /// Следующая загрузка обновления оборвётся.
    ConnectionBreaks,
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

/// Команда записи и строки её текста.
struct Line<'a> {
    number: usize,
    text: &'a str,
    body: Vec<&'a str>,
}

/// Разбирает запись; ошибка начинается с номера строки.
pub fn parse(text: &str) -> Result<Recording, String> {
    let mut recording = Recording {
        width: 1280,
        height: 800,
        scale: 1.0,
        settings: String::new(),
        files: Vec::new(),
        session: String::new(),
        has_project: true,
        checks_points: false,
        git: false,
        request_files: Vec::new(),
        programs: None,
        clipboard: None,
        release: None,
        servers: Vec::new(),
        steps: Vec::new(),
    };
    let mut is_setup_done = false;
    for line in parse_lines(text)? {
        let with_line_number = |error: String| format!("строка {}: {error}", line.number);
        if line.text == "---" && !is_setup_done {
            is_setup_done = true;
        } else if is_setup_done {
            let step = parse_step(&line).map_err(with_line_number)?;
            if let Step::Frame(name) = &step
                && (recording.steps.iter())
                    .any(|(_, recorded_step)| matches!(recorded_step, Step::Frame(recorded_name) if recorded_name == name))
            {
                return Err(with_line_number(format!("кадр {name} уже есть")));
            }
            recording.steps.push((line.text.to_owned(), step));
        } else {
            parse_setup_line(&mut recording, &line).map_err(with_line_number)?;
        }
    }
    match is_setup_done {
        true if !recording.request_files.is_empty() && !recording.git => {
            Err("для `запрос` нужен `git`".into())
        }
        true => Ok(recording),
        false => Err("нет строки ---: шагов нет".into()),
    }
}

fn parse_lines(text: &str) -> Result<Vec<Line<'_>>, String> {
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

fn parse_setup_line(recording: &mut Recording, line: &Line) -> Result<(), String> {
    let (command, rest) = split_word(line.text);
    let allows_body = matches!(
        command,
        "настройки" | "файл" | "запрос" | "сеанс" | "сервер" | "выпуск"
    );
    if !allows_body && !line.body.is_empty() {
        return Err(format!("у `{command}` нет текста"));
    }
    match command {
        "окно" => {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            let [size, "масштаб", scale] = parts[..] else {
                return Err("надо: окно 900x500 масштаб 1.5".into());
            };
            let (width, height) = size.split_once('x').ok_or("размер - 900x500")?;
            (recording.width, recording.height) = (parse_number(width)?, parse_number(height)?);
            recording.scale = parse_number(scale)?;
        }
        "настройки" => recording.settings = joined_body(line, ""),
        "файл" => recording.files.push(parse_file(line, rest)?),
        "запрос" => recording.request_files.push(parse_file(line, rest)?),
        "сеанс" => recording.session = joined_body(line, ""),
        "без-проекта" => recording.has_project = false,
        "точки" => recording.checks_points = true,
        "git" => recording.git = true,
        "программы" => {
            recording.programs = Some(rest.split_whitespace().map(Into::into).collect());
        }
        "буфер" => recording.clipboard = Some(parse_quoted(rest)?),
        "выпуск" => {
            recording.release = Some(match rest {
                "" => return Err("надо: выпуск 1.0.0, нет или исходники".into()),
                "нет" => Release::NoConnection,
                "исходники" => Release::Sources,
                number => {
                    let changes = line.body.iter().map(|&change| change.into());

                    Release::Published(number.into(), changes.collect())
                }
            });
        }
        "сервер" => {
            let replies = line.body.iter().map(|line| {
                let (method, reply) = split_word(line);
                match reply.is_empty() {
                    true => Err(format!("у метода {method} нет ответа")),
                    false => Ok((method.to_owned(), reply.to_owned())),
                }
            });
            recording.servers.push(Server {
                language: rest.to_owned(),
                replies: replies.collect::<Result<_, _>>()?,
            });
        }
        _ => return Err(format!("в обстановке нет команды `{command}`")),
    }

    Ok(())
}

fn parse_step(line: &Line) -> Result<Step, String> {
    let (command, rest) = split_word(line.text);
    let allows_body = line.text.starts_with("диск записать ");
    if !allows_body && !line.body.is_empty() {
        return Err(format!("у `{command}` нет текста"));
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    let step = match command {
        "клавиша" | "клавиша-ru" if !rest.is_empty() => Step::Key {
            shortcut: rest.to_owned(),
            russian: command == "клавиша-ru",
        },
        "набрать" => Step::Type(parse_quoted(rest)?),
        "ime" => match rest.strip_prefix("готово ") {
            Some(text) => Step::Compose(parse_quoted(text)?),
            None => {
                let (text, caret) = take_quoted(rest)?;

                Step::Preedit(text, parse_number(caret)?)
            }
        },
        "держать" if rest == "-" => Step::HoldModifiers(String::new()),
        "держать" => {
            Step::HoldModifiers(parse_modifiers(rest).ok_or("надо: держать Ctrl+Shift или -")?)
        }
        "указатель" if rest == "ушёл" => Step::Leave,
        "размер" => {
            let size = rest
                .strip_prefix("окна ")
                .ok_or("надо: размер окна 800x600")?;
            let (width, height) = size.split_once('x').ok_or("размер - 800x600")?;

            Step::Resize(parse_number(width)?, parse_number(height)?)
        }
        "указатель" | "нажать" | "отпустить" | "щелчок" | "колесо" | "тачпад" | "щипок" =>
        {
            return parse_pointer_step(command, rest);
        }
        "время" => Step::Time(parse_number(rest)?),
        "работа" if rest.is_empty() => Step::Work(None),
        "работа" => Step::Work(Some(parse_quoted(rest)?)),
        "скачано" => Step::Downloaded(parse_number(rest)?),
        "обрыв" if rest.is_empty() => Step::ConnectionBreaks,
        "сервер" if rest.is_empty() => Step::DeliverReplies,
        "сервер" => Step::ServerMessage(
            rest.strip_prefix("сказал ")
                .ok_or("надо: сервер сказал {..}")?
                .to_owned(),
        ),
        "диск" => match words[..] {
            ["записать", ..] => {
                let (path, text) = parse_file(line, split_word(rest).1)?;
                Step::Write { path, text }
            }
            ["удалить", path] => Step::Remove(path.to_owned()),
            ["перенести", old_path, new_path] => {
                Step::Rename(old_path.to_owned(), new_path.to_owned())
            }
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

/// Место в начале `text` и то, что идёт за ним.
fn parse_place(text: &str) -> Result<(Place, &str), String> {
    let (word, rest) = split_word(text);
    let (target, rest) = match word {
        "вкладка" => {
            let (name, rest) = take_quoted(rest)?;

            (Target::Tab(name), rest)
        }
        "строка" => {
            let (path, rest) = take_quoted(rest)?;

            (Target::TreeRow(path), rest)
        }
        "код" => {
            let (file, rest) = take_quoted(rest)?;
            let (position, rest) = split_word(rest);
            let (line, column) = position.split_once(':').ok_or("код - \"a.txt\" 3:5")?;
            let (line, column) = (parse_number(line)?, parse_number(column)?);

            (Target::Code { file, line, column }, rest)
        }
        "пункт" | "кнопка" | "надпись" => {
            let (text, rest) = take_quoted(rest)?;
            let (number, rest) = take_number(rest)?;
            let label = Label { text, number };
            let target = match word {
                "пункт" => Target::MenuItem(label),
                "кнопка" => Target::Button(label),
                _ => Target::Label(label),
            };

            (target, rest)
        }
        "значок" => {
            let (name, rest) = split_word(rest);
            if name.is_empty() || name.starts_with('№') {
                return Err("значок - какой".into());
            }
            let (number, rest) = take_number(rest)?;
            let text = name.to_owned();

            (Target::Icon(Label { text, number }), rest)
        }
        x => {
            let (y, rest) = split_word(rest);

            (Target::Point((parse_number(x)?, parse_number(y)?)), rest)
        }
    };
    let (shift, rest) = match split_word(rest) {
        ("сдвиг", shift) => {
            let (x, rest) = split_word(shift);
            let (y, rest) = split_word(rest);

            ((parse_number(x)?, parse_number(y)?), rest)
        }
        _ => ((0.0, 0.0), rest),
    };

    Ok((Place { target, shift }, rest))
}

/// Номер `№2` в начале `text`, если он есть, и то, что идёт за ним.
fn take_number(text: &str) -> Result<(Option<usize>, &str), String> {
    let (word, rest) = split_word(text);
    match word.strip_prefix('№') {
        Some(number) => Ok((Some(parse_number(number)?), rest)),
        None => Ok((None, text)),
    }
}

fn parse_pointer_step(command: &str, rest: &str) -> Result<Step, String> {
    let of_command = |error: String| format!("{command}: {error}");
    let (place, rest) = parse_place(rest).map_err(of_command)?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    if command == "щипок" {
        let delta = match words[..] {
            ["конец"] => None,
            [delta] => Some(parse_number(delta).map_err(of_command)?),
            _ => return Err("надо: щипок <место> 0.08 или конец".into()),
        };

        return Ok(Step::Pinch { at: place, delta });
    }
    let (delta, rest) = match (command, &words[..]) {
        ("колесо", [direction, count, rest @ ..]) => {
            let count: f64 = parse_number(count).map_err(of_command)?;
            if count <= 0.0 {
                return Err("колесо: число щелчков больше нуля".into());
            }
            let delta = match *direction {
                "вниз" => (0.0, -count),
                "вверх" => (0.0, count),
                "вправо" => (-count, 0.0),
                "влево" => (count, 0.0),
                _ => return Err("колесо: вниз, вверх, влево, вправо".into()),
            };
            (Some(delta), rest)
        }
        ("тачпад", ["конец", rest @ ..]) => (None, rest),
        ("тачпад", [x, y, rest @ ..]) => {
            let parse = |word| parse_number(word).map_err(of_command);

            (Some((parse(x)?, parse(y)?)), rest)
        }
        ("колесо" | "тачпад", _) => return Err(format!("{command}: на сколько")),
        (_, words) => (None, words),
    };
    let options = PointerOptions::parse(command, rest).map_err(of_command)?;
    let button = options.button.unwrap_or(RecordedButton::Left);
    let modifiers = options.modifiers.unwrap_or_default();
    let click_count = options.click_count.unwrap_or(1);

    Ok(match command {
        "указатель" => Step::Move(place),
        "нажать" => Step::Press {
            at: place,
            button,
            mods: modifiers,
        },
        "отпустить" => Step::Release { at: place, button },
        "щелчок" => Step::Click {
            at: place,
            button,
            mods: modifiers,
            times: click_count,
        },
        "колесо" => {
            let (across, along) = delta.unwrap_or_default();
            Step::Wheel {
                at: place,
                across: across as f32,
                along: along as f32,
                mods: modifiers,
            }
        }
        "тачпад" => Step::Touchpad {
            at: place,
            delta,
            mods: modifiers,
        },
        _ => return Err(format!("нет такого шага: {command}")),
    })
}

/// Что стоит в шаге мыши за местом и сдвигом: каждое не больше одного раза.
#[derive(Default)]
struct PointerOptions {
    button: Option<RecordedButton>,
    click_count: Option<u32>,
    modifiers: Option<String>,
}

impl PointerOptions {
    /// Разбирает слова `words` шага `command`. Ошибка - слово, которое этот шаг не берёт: молча
    /// пропущенное закрепило бы в итоге не тот сценарий.
    fn parse(command: &str, words: &[&str]) -> Result<Self, String> {
        let (takes_button, takes_count, takes_modifiers) = match command {
            "щелчок" => (true, true, true),
            "нажать" => (true, false, true),
            "отпустить" => (true, false, false),
            "колесо" | "тачпад" => (false, false, true),
            _ => (false, false, false),
        };
        let mut options = Self::default();
        for &word in words {
            let button = match word {
                "лево" => Some(RecordedButton::Left),
                "право" => Some(RecordedButton::Right),
                "середина" => Some(RecordedButton::Middle),
                "назад" => Some(RecordedButton::Back),
                "вперёд" => Some(RecordedButton::Forward),
                _ => None,
            };
            let click_count = match word {
                "дважды" => Some(2),
                "трижды" => Some(3),
                _ => None,
            };
            let modifiers = parse_modifiers(word);
            let is_taken = match () {
                _ if button.is_some() => {
                    takes_button && std::mem::replace(&mut options.button, button).is_none()
                }
                _ if click_count.is_some() => {
                    takes_count
                        && std::mem::replace(&mut options.click_count, click_count).is_none()
                }
                _ if modifiers.is_some() => {
                    takes_modifiers
                        && std::mem::replace(&mut options.modifiers, modifiers).is_none()
                }
                _ => false,
            };
            if !is_taken {
                return Err(format!("лишнее: {word}"));
            }
        }

        Ok(options)
    }
}

/// Путь и текст файла из команды с хвостом `путь [повтор N] [без-перевода]` или
/// `путь данные <файл>`.
fn parse_file(line: &Line, rest: &str) -> Result<(String, String), String> {
    let mut words = rest.split_whitespace();
    let path = words.next().ok_or("нет пути файла")?;
    let (mut repeat_count, mut ending, mut data) = (None, "\n", None);
    while let Some(option) = words.next() {
        let is_repeated = match option {
            "повтор" => {
                let count: usize = parse_number(words.next().ok_or("повтор - сколько")?)?;
                if count == 0 {
                    return Err("повтор - хотя бы один".into());
                }
                repeat_count.replace(count).is_some()
            }
            "без-перевода" => std::mem::take(&mut ending).is_empty(),
            "данные" => {
                let text = read_data(words.next().ok_or("данные - какой файл")?)?;
                data.replace(text).is_some()
            }
            _ => return Err(format!("лишнее после пути: {option}")),
        };
        if is_repeated {
            return Err(format!("дважды после пути: {option}"));
        }
    }
    if let Some(text) = data {
        if repeat_count.is_some() || ending.is_empty() || !line.body.is_empty() {
            return Err(
                "данные - уже весь текст файла: повтор, без-перевода и строки лишние".into(),
            );
        }

        return Ok((path.to_owned(), text));
    }
    let text = match repeat_count {
        Some(repeat_count) => (1..=repeat_count)
            .map(|number| joined_body(line, "\n").replace("{n}", &number.to_string()))
            .collect::<String>(),
        None => joined_body(line, ""),
    };

    Ok((
        path.to_owned(),
        text.trim_end_matches('\n').to_owned() + ending,
    ))
}

/// Текст файла из данных тестов редактора.
fn read_data(name: &str) -> Result<String, String> {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/pepe/tests/data");

    let path = std::path::Path::new(name);
    let is_inside = (path.components()).all(|it| matches!(it, std::path::Component::Normal(_)));
    if !is_inside {
        return Err(format!("{name}: файл лежит не в данных тестов"));
    }

    std::fs::read_to_string(std::path::Path::new(directory).join(path))
        .map_err(|error| format!("{name}: {error}"))
}

fn joined_body(line: &Line, ending: &str) -> String {
    line.body.join("\n") + ending
}

fn split_word(line: &str) -> (&str, &str) {
    let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));

    (word, rest.trim())
}

/// Число цифрами: `NaN` и `inf` - не числа.
fn parse_number<T: std::str::FromStr>(word: &str) -> Result<T, String> {
    let number = word.parse().ok();

    number
        .filter(|_| !word.contains(char::is_alphabetic))
        .ok_or_else(|| format!("не число: {word}"))
}

/// `Ctrl+Shift`, если все части - модификаторы и ни один не повторён.
fn parse_modifiers(word: &str) -> Option<String> {
    let mut names = vec!["Ctrl", "Alt", "Shift", "Super"];
    let is_new_modifier = |part| {
        let index = names.iter().position(|name| *name == part);

        index.map(|index| names.remove(index)).is_some()
    };

    (word.split('+').all(is_new_modifier)).then(|| word.to_owned())
}

/// Текст в прямых кавычках с `\n`, `\t`, `\"`, `\\`.
fn parse_quoted(word: &str) -> Result<String, String> {
    match take_quoted(word)? {
        (text, "") => Ok(text),
        (_, rest) => Err(format!("лишнее после кавычек: {rest}")),
    }
}

/// Текст в кавычках в начале `text` и то, что идёт за ним.
fn take_quoted(text: &str) -> Result<(String, &str), String> {
    let not_quoted = || format!("надо в кавычках: {text}");
    let mut signs = text.strip_prefix('"').ok_or_else(not_quoted)?.chars();
    let mut content = String::new();
    while let Some(sign) = signs.next() {
        content.push(match sign {
            '"' => {
                let rest = signs.as_str();
                if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                    return Err(format!("нужен пробел после кавычек: {rest}"));
                }

                return Ok((content, rest.trim_start()));
            }
            '\\' => match signs.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(sign @ ('"' | '\\')) => sign,
                _ => return Err(format!("нет такого знака после \\: {text}")),
            },
            sign => sign,
        });
    }

    Err(not_quoted())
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
нажать вкладка "a b.txt" сдвиг 3 -1.5 право
щелчок надпись "a \"б\"" №2 Ctrl
колесо код "src/a.txt" 3:5 вниз 2
отпустить значок X №3
указатель строка "src"
щелчок пункт "Закрыть прочие"
щелчок кнопка "Не сохранять" дважды
"#;

    #[test]
    fn record_is_read() {
        let recording = parse(RECORD).unwrap();
        assert_eq!(
            (recording.width, recording.height, recording.scale),
            (900, 500, 1.5)
        );
        assert_eq!(recording.settings, "theme = light");
        let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
        let files = [
            file("a.txt", "один\n\n  два\n"),
            file("b.txt", "строка 1\nстрока 2"),
        ];
        assert_eq!(recording.files, files);
        assert_eq!(recording.servers[0].replies[0].0, "initialize");
        let steps: Vec<Step> = recording.steps.into_iter().map(|(_, step)| step).collect();
        assert_eq!(steps[1], Step::Type("a\n\"б".into()));
        let point = |x, y| Place {
            target: Target::Point((x, y)),
            shift: (0.0, 0.0),
        };
        let click = Step::Click {
            at: point(10.0, 20.5),
            button: RecordedButton::Right,
            mods: "Ctrl+Shift".into(),
            times: 2,
        };
        assert_eq!(steps[2], click);
        assert!(matches!(steps[3], Step::Wheel { along: -3.0, .. }));
        assert!(matches!(steps[4], Step::Touchpad { delta: None, .. }));
        let (path, text) = file("c.txt", "три\n");
        let pinch = |delta| Step::Pinch {
            at: point(1.0, 2.0),
            delta,
        };
        assert_eq!(steps[5..7], [pinch(Some(-0.08)), pinch(None)]);
        assert_eq!(steps[7..9], [Step::Leave, Step::Resize(800, 600)]);
        assert_eq!(steps[9], Step::Write { path, text });
        assert_eq!(steps[10], Step::Work(Some("чтение файла".into())));
    }

    #[test]
    fn places_are_named_by_what_is_drawn() {
        let label = |text: &str, number| Label {
            text: text.into(),
            number,
        };
        let code = Target::Code {
            file: "src/a.txt".into(),
            line: 3,
            column: 5,
        };
        let expected = [
            (Target::Tab("a b.txt".into()), (3.0, -1.5), "право"),
            (Target::Label(label("a \"б\"", Some(2))), (0.0, 0.0), "Ctrl"),
            (code, (0.0, 0.0), "вниз 2"),
            (Target::Icon(label("X", Some(3))), (0.0, 0.0), ""),
            (Target::TreeRow("src".into()), (0.0, 0.0), ""),
            (
                Target::MenuItem(label("Закрыть прочие", None)),
                (0.0, 0.0),
                "",
            ),
            (
                Target::Button(label("Не сохранять", None)),
                (0.0, 0.0),
                "дважды",
            ),
        ];
        let (_, steps) = RECORD.split_once("кадр первый\n").unwrap();
        assert_eq!(steps.lines().count(), expected.len());
        for (step, (target, shift, expected_rest)) in steps.lines().zip(expected) {
            let (place, rest) = parse_place(split_word(step).1).unwrap();
            assert_eq!((place, rest), (Place { target, shift }, expected_rest));
        }
    }

    #[test]
    fn mistakes_are_reported_with_the_line() {
        for (text, error) in [
            ("окно 900\n---\n", "строка 1: надо"),
            ("---\nнажать 1\n", "строка 2: нажать: не число"),
            ("---\nщелчок 1 2 Ctr\n", "строка 2: щелчок: лишнее: Ctr"),
            (
                "---\nщелчок надпись \"a\n",
                "строка 2: щелчок: надо в кавычках",
            ),
            (
                "---\nщелчок код \"a\" 3\n",
                "строка 2: щелчок: код - \"a.txt\" 3:5",
            ),
            (
                "---\nщелчок надпись \"a\"№2\n",
                "строка 2: щелчок: нужен пробел",
            ),
            (
                "---\nнажать значок №2\n",
                "строка 2: нажать: значок - какой",
            ),
            ("---\nнажать значок\n", "строка 2: нажать: значок - какой"),
            ("---\nкадр а\nкадр а\n", "строка 3: кадр а уже есть"),
            (
                "---\nклавиша A\n    текст\n",
                "строка 2: у `клавиша` нет текста",
            ),
            ("клавиша A\n", "строка 1: в обстановке нет"),
            ("---\nразмер окна 800\n", "строка 2: размер - 800x600"),
            ("git\n", "нет строки ---"),
            ("запрос a.txt\n    б\n---\n", "для `запрос` нужен `git`"),
        ] {
            let message = parse(text).unwrap_err();
            assert!(message.starts_with(error), "{message}");
        }
    }

    #[test]
    fn input_method_and_test_data_are_read() {
        let text =
            "файл a.txt данные символы.txt\n---\nime \"ni\" 2\nime \"\" 0\nime готово \"你\"\n";
        let recording = parse(text).unwrap();
        let (path, data) = &recording.files[0];
        assert_eq!(path, "a.txt");
        assert!(
            data.contains("你好，世界！") && data.ends_with("}\n"),
            "{data}"
        );
        let steps: Vec<&Step> = recording.steps.iter().map(|(_, step)| step).collect();
        let expected = [
            &Step::Preedit("ni".into(), 2),
            &Step::Preedit(String::new(), 0),
            &Step::Compose("你".into()),
        ];
        assert_eq!(steps, expected);
        assert!(parse("---\nime \"ni\"\n").is_err(), "нет места курсора");
        assert!(parse("файл a.txt данные нет-такого.txt\n---\n").is_err());
    }

    /// Слово, которого шаг не берёт, не пропадает молча.
    #[test]
    fn extra_words_of_a_step_are_refused() {
        let is_read = |step: &str| {
            let record = format!("окно 900x500 масштаб 1\n---\n{step}\n");

            parse(&record).is_ok()
        };
        for step in [
            "нажать 10 20 право Ctrl",
            "отпустить 10 20 право",
            "щелчок 10 20 Ctrl+Shift трижды",
            "колесо 10 20 вниз 1 Shift",
            "тачпад 10 20 1 2 Ctrl",
            "щелчок\t10 20",
        ] {
            assert!(is_read(step), "{step}");
        }
        for step in [
            "нажать 10 20 дважды",
            "отпустить 10 20 Ctrl",
            "колесо 10 20 вниз 1 право",
            "тачпад 10 20 конец дважды",
            "указатель 10 20 Ctrl",
            "щелчок 10 20 Ctrl Shift",
            "щелчок 10 20 право лево",
            "щелчок 10 20 Ctrl+Ctrl",
            "щелчок NaN 20",
            "колесо 10 20 вниз inf",
            "колесо 10 20 вниз -3",
            "колесо 10 20 вниз 0",
            "упала работа \"чтение файла\"",
        ] {
            assert!(!is_read(step), "{step}");
        }
    }

    #[test]
    fn options_of_a_file_are_not_repeated() {
        let read = |options: &str| {
            parse(&format!(
                "окно 900x500 масштаб 1\nфайл a {options}\n    x\n---\n"
            ))
        };
        assert!(read("повтор 1 без-перевода").is_ok());
        for options in ["повтор 2 повтор 3", "без-перевода без-перевода", "повтор 0"]
        {
            assert!(read(options).is_err(), "{options}");
        }
    }

    #[test]
    fn data_of_a_file_is_not_mixed_with_other_text() {
        let read = |file: &str| parse(&format!("окно 900x500 масштаб 1\n{file}\n---\n"));
        let data = std::fs::read_dir(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/pepe/tests/data"
        ));
        let is_text = |path: &std::path::PathBuf| std::fs::read_to_string(path).is_ok();
        let path = (data.unwrap().flatten().map(|entry| entry.path()))
            .find(is_text)
            .unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(read(&format!("файл a данные {name}")).is_ok());
        for tail in [" повтор 2", " без-перевода", "\n    строка"] {
            let result = read(&format!("файл a данные {name}{tail}"));
            assert!(result.unwrap_err().contains("данные"), "{tail}");
        }
    }
}
