//! Подсказка о том, что под указателем: докблок, сигнатура и выведенный тип от языкового
//! сервера (`textDocument/hover`). Всплывает, когда указатель полсекунды стоит на имени.

use crate::app::LangEvent;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::app::{App, Event};
use crate::text::Phrase;
use crate::{
    lang::syntax::{Language, Span, snippet_colors},
    paint,
};

/// Сколько указатель стоит на имени, прежде чем спросить о нём.
const REST: Duration = Duration::from_millis(500);

/// Предел кэша подсказок в записях: больше - кэш сбрасывается целиком.
const INFOS: usize = 500;

/// Слово показанного файла: строка, начало и конец в символах.
pub(crate) type Word = (usize, usize, usize);

/// Строка подсказки: текст, цвета подсветки (у кода) и код ли это.
#[derive(Clone)]
pub struct InfoLine {
    pub(crate) text: String,
    pub(crate) colors: Vec<Span>,
    pub(crate) code: bool,
}

/// Показанная подсказка: о каком слове какого файла в каком состоянии текста и её строки.
pub struct Info {
    pub(crate) file: PathBuf,
    pub(crate) revision: u64,
    pub(crate) word: Word,
    pub(crate) lines: Arc<[InfoLine]>,
}

impl App {
    /// Слово под указателем в показанном тексте; за концом строки указатель не над словом.
    pub(crate) fn word_under(&self) -> Option<Word> {
        let editor = self.tabs.shown()?;
        let cursor = self.pointed(self.mouse.at().y)?;
        let (start, end) = editor.buffer().word_at(cursor.line, cursor.column)?;

        Some((cursor.line, start, end))
    }

    /// Указатель двинулся: если он встал на другое слово, прежняя подсказка гаснет, а о новом
    /// слове спросят, когда указатель на нём постоит.
    pub(crate) fn linger(&mut self) {
        // Указатель на карточке подсказки: она остаётся, по её ссылкам можно щёлкнуть.
        let over = match self.mouse.hot() {
            paint::Target::Info => true,
            paint::Target::Link(index) => {
                (self.painter.link(index)).is_some_and(|link| link.doc.is_none())
            }
            _ => false,
        };
        if self.lang.hint.info.is_some() && over {
            return;
        }
        let calm = self.pane_free()
            && !self.mouse.dragging()
            && !self.mouse.modifiers().control_key()
            && !self.mouse.hovered();
        let text = self
            .tabs
            .shown()
            .is_some_and(|editor| editor.buffer().is_supported());
        let word = self.word_under().filter(|_| calm && text);
        if word == self.lang.hint.lingering {
            return;
        }
        self.lang.hint.lingering = word;
        (self.lang.hint.linger_id, self.lang.hint.linger_at) = (self.lang.hint.linger_id + 1, None);
        if self.lang.hint.info.take().is_some() {
            self.redraw();
        }
        let Some(word) = word else {
            return;
        };
        // О слове уже спрашивали, и текст с тех пор не правили: подсказка из кэша сразу.
        if let Some(key) = self.info_key(word)
            && let Some(lines) = self.lang.hint.infos.get(&key)
        {
            self.lang.hint.info = Some(Info {
                file: key.0,
                revision: key.1,
                word,
                lines: Arc::clone(lines),
            });
            return self.redraw();
        }
        // Наступит срок - о слове спросит цикл событий.
        self.lang.hint.linger_at = Some(Instant::now() + REST);
    }

    /// Указатель простоял на слове: о нём спрашивается языковой сервер.
    pub(crate) fn lingered(&mut self) {
        if let Some(word) = self.lang.hint.lingering {
            self.ask_info(word);
        }
    }

    /// Ответ сервера о слове `word` файла `file` в состоянии текста `revision`: строки
    /// подсказки готовятся в фоновом потоке.
    pub(crate) fn answered_info(
        &mut self,
        (file, revision, word): (PathBuf, u64, Word),
        result: &Value,
    ) {
        let shown = self
            .tabs
            .get(self.tabs.active())
            .map(|editor| editor.buffer().path());
        if shown != Some(file.as_path()) {
            return;
        }
        let text = markdown(result);
        if text.trim().is_empty() {
            return;
        }
        let (proxy, id) = (self.proxy.clone(), self.lang.hint.linger_id);
        let language = Language::of(&file);
        proxy.spawn(move || {
            let lines = lines(&text, language).into();
            let info = Info {
                file,
                revision,
                word,
                lines,
            };
            Event::Lang(LangEvent::Informed(id, info))
        });
    }

    /// Ключ кэша подсказок: файл показанной вкладки, номер его текста и слово.
    fn info_key(&self, word: Word) -> Option<(PathBuf, u64, Word)> {
        let buffer = self.tabs.shown()?.buffer();

        Some((buffer.path().to_owned(), buffer.revision(), word))
    }

    /// Гасит подсказку: нажата клавиша или текст сдвинулся под указателем.
    pub(crate) fn hide_info(&mut self) {
        (
            self.lang.hint.lingering,
            self.lang.hint.linger_id,
            self.lang.hint.linger_at,
        ) = (None, self.lang.hint.linger_id + 1, None);
        if self.lang.hint.info.take().is_some() {
            self.redraw();
        }
    }
}

impl crate::lang::Lang {
    /// Строки подсказки готовы: она показывается, если указатель всё ещё на том слове.
    /// `true` - показывается.
    pub(crate) fn informed(&mut self, id: u64, info: Info) -> bool {
        // Разросшийся кэш сбрасывается целиком.
        if self.hint.infos.len() > INFOS {
            self.hint.infos.clear();
        }
        let key = (info.file.clone(), info.revision, info.word);
        self.hint.infos.insert(key, Arc::clone(&info.lines));
        let shown = id == self.hint.linger_id && self.hint.lingering == Some(info.word);
        if shown {
            self.hint.info = Some(info);
        }

        shown
    }
}

/// Текст ответа на `textDocument/hover`: разметка, строка или список строк.
fn markdown(result: &Value) -> String {
    let contents = result.get("contents").unwrap_or(&Value::Null);
    let part = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => (other.get("value").and_then(Value::as_str))
            .unwrap_or_default()
            .to_owned(),
    };

    match contents {
        Value::Array(parts) => parts.iter().map(part).collect::<Vec<_>>().join("\n\n"),
        other => part(other),
    }
}

/// Строки подсказки из разметки: код из блоков ``` раскрашен по языку файла, текст остаётся
/// разметкой Markdown. Подряд идущие пустые строки схлопнуты.
fn lines(text: &str, language: Option<Language>) -> Vec<InfoLine> {
    let mut lines: Vec<InfoLine> = Vec::new();
    let mut code: Option<Vec<String>> = None;
    for raw in text.lines() {
        if raw.trim_start().starts_with("```") {
            match code.take() {
                Some(block) => lines.extend(colored(&block, language)),
                None => code = Some(Vec::new()),
            }
            continue;
        }
        if let Some(block) = &mut code {
            // Открывающий тег PHP в подсказке ничего не говорит.
            if raw.trim() != "<?php" {
                block.push(raw.to_owned());
            }
            continue;
        }
        // Разметку описания разбирает отрисовка.
        let plain = raw.to_owned();
        // Эмодзи (PHPantom ставит 📦 перед пакетом) в шрифте редактора нет.
        let plain: String = plain.chars().filter(|sign| !is_emoji(*sign)).collect();
        let plain = match raw.contains('\u{1F4E6}') {
            true => Phrase::Package(&plain.trim()).to_string(),
            false => plain,
        };
        let plain = plain.trim_end();
        if plain.is_empty() {
            if lines.last().is_some_and(|line| !line.text.is_empty()) {
                lines.push(InfoLine {
                    text: String::new(),
                    colors: Vec::new(),
                    code: false,
                });
            }
            continue;
        }
        // Текст переносит отрисовка по измеренной ширине.
        lines.push(InfoLine {
            text: plain.to_owned(),
            colors: Vec::new(),
            code: false,
        });
    }
    if let Some(block) = code {
        lines.extend(colored(&block, language));
    }
    while lines.last().is_some_and(|line| line.text.is_empty()) {
        lines.pop();
    }

    lines
}

/// Строки кода с цветами: блок разбирается целиком (у PHP - с открывающим тегом), а
/// показывается без обёртки, которую сервер дописывает ради разбора: `namespace`, заголовка
/// класса и закрывающей скобки. Отступ оставшихся строк убран.
fn colored(block: &[String], language: Option<Language>) -> Vec<InfoLine> {
    let php = language == Some(Language::Php);
    let typed: Vec<String> = match php {
        true => block.iter().map(|line| typed_const(line)).collect(),
        false => block.to_vec(),
    };
    let block = &typed[..];
    let colors = language.map(|language| snippet_colors(language, &block.join("\n")));
    let wrapper = |text: &str| {
        let text = text.trim();
        text.starts_with("namespace ") || text.ends_with('{') || text == "}"
    };
    let kept = block.iter().filter(|text| !wrapper(text)).count();

    block
        .iter()
        .enumerate()
        // Без обёртки не остаётся ничего - блок показывается как есть.
        .filter(|(_, text)| kept == 0 || !wrapper(text))
        .map(|(index, text)| {
            let indent = text.len() - text.trim_start().len();
            let spans = (colors.as_ref()).and_then(|colors| colors.get(index));
            let spans = spans
                .into_iter()
                .flat_map(|spans| spans.iter())
                .filter(|&&(start, ..)| start as usize >= indent);
            let shift = indent as u32;

            InfoLine {
                text: text.trim_start().to_owned(),
                colors: spans
                    .map(|&(start, end, class)| (start - shift, end - shift, class))
                    .collect(),
                code: true,
            }
        })
        .collect()
}

/// Объявление константы PHP без типа с типом, выведенным из значения-литерала
/// (`const A = 'x';` - `const string A = 'x';`), как его показывает IDEA. Значение-выражение
/// (`self::B`, вызов) и константа с типом остаются как есть.
fn typed_const(line: &str) -> String {
    let Some(at) = line.find("const ") else {
        return line.to_owned();
    };
    let (head, rest) = line.split_at(at + "const ".len());
    let modifiers = ["public", "protected", "private", "final"];
    let before_ok = head[..at]
        .split_whitespace()
        .all(|word| modifiers.contains(&word));
    let Some((name, value)) = rest.split_once('=') else {
        return line.to_owned();
    };
    // Между `const` и `=` - одно имя: типа нет.
    let mut words = name.split_whitespace();
    let (Some(_), None) = (words.next(), words.next()) else {
        return line.to_owned();
    };
    let value = value.trim().trim_end_matches(';').trim();
    let lower = value.to_ascii_lowercase();
    let number = value.trim_start_matches('-');
    let kind = match () {
        _ if value.starts_with(['\'', '"']) => "string",
        _ if lower == "true" || lower == "false" => "bool",
        _ if lower == "null" => "null",
        _ if value.starts_with('[') || lower.starts_with("array(") => "array",
        _ if !number.is_empty()
            && number
                .chars()
                .all(|sign| sign.is_ascii_digit() || sign == '_') =>
        {
            "int"
        }
        _ if number.parse::<f64>().is_ok() => "float",
        _ => return line.to_owned(),
    };
    if !before_ok {
        return line.to_owned();
    }

    format!("{head}{kind} {}", rest.trim_start())
}

/// Знак эмодзи или пиктограммы: их нет в шрифте редактора.
fn is_emoji(sign: char) -> bool {
    matches!(sign as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F)
}

/// Подсказка у слова под указателем: когда показать, что показано и кэш ответов.
#[derive(Default)]
pub(crate) struct Hint {
    /// Слово, на котором стоит указатель, номер ожидания и показанная подсказка о слове.
    pub(crate) lingering: Option<Word>,
    pub(crate) linger_id: u64,
    /// Срок, когда спросить о слове под указателем.
    pub(crate) linger_at: Option<Instant>,
    pub(crate) info: Option<Info>,
    /// Подсказки, уже полученные от сервера: файл, номер текста и слово.
    pub(crate) infos: HashMap<(PathBuf, u64, Word), Arc<[InfoLine]>>,
}

/// Слой подсказки о слове `info` у места `at` и замечаний `tip` под указателем: ошибка сразу
/// в том же окошке и на том же месте, где к ней добавится подсказка.
pub(crate) fn paint_info(
    painter: &mut paint::Painter,
    pane: &mut paint::Canvas,
    scale: f32,
    (info, tip): (Option<&Info>, Option<&crate::lang::problems::Tip>),
    at: Option<(f64, f64)>,
) {
    let error = tip.map(|tip| (tip.text.as_str(), tip.error));
    if let (Some(info), Some(at)) = (info, at) {
        let rows: Vec<_> = (info.lines.iter())
            .map(|line| paint::InfoRow {
                text: &line.text,
                colors: &line.colors,
                code: line.code,
            })
            .collect();
        painter.info(pane, scale, at, &rows, error);
    } else if let Some(tip) = tip {
        painter.info(pane, scale, at.unwrap_or(tip.at), &[], error);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn hover_markdown_becomes_text_and_code() {
        let answer = json!({"contents": {"kind": "markdown", "value":
            "Находит **сущность**.\n\n\n**$id** `int`\n\n```php\n<?php\nfunction find(int $id): ?Model;\n```"}});
        let lines = lines(&markdown(&answer), None);
        let texts: Vec<_> = lines
            .iter()
            .map(|line| (line.text.as_str(), line.code))
            .collect();
        assert_eq!(
            texts,
            [
                ("Находит **сущность**.", false),
                ("", false),
                ("**$id** `int`", false),
                ("", false),
                ("function find(int $id): ?Model;", true),
            ]
        );
    }

    #[test]
    fn server_wrapper_around_a_member_is_dropped() {
        let block = [
            "namespace App;".to_owned(),
            "class Limits {".to_owned(),
            "    public const MAX = 10;".to_owned(),
            "}".to_owned(),
        ];
        let lines = colored(&block, None);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["public const MAX = 10;"]);
    }

    #[test]
    fn package_mark_is_spelled_out() {
        let package = lines_of("\u{1F4E6} symfony/validator");
        assert_eq!(package, ["пакет: symfony/validator"]);
    }

    fn lines_of(text: &str) -> Vec<String> {
        lines(text, None)
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    #[test]
    fn constant_gets_its_type_from_the_literal() {
        let typed = |line: &str| typed_const(line);
        assert_eq!(
            typed("    public const A = '30fb';"),
            "    public const string A = '30fb';"
        );
        assert_eq!(typed("const N = -42;"), "const int N = -42;");
        assert_eq!(typed("const F = 1.5;"), "const float F = 1.5;");
        assert_eq!(typed("const L = [1, 2];"), "const array L = [1, 2];");
        assert_eq!(typed("const B = FALSE;"), "const bool B = FALSE;");
        // Тип уже есть, значение - выражение, не объявление константы.
        assert_eq!(typed("const string A = 'x';"), "const string A = 'x';");
        assert_eq!(typed("const A = self::B;"), "const A = self::B;");
        assert_eq!(typed("$a = 1;"), "$a = 1;");
    }
}
