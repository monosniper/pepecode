//! Подсказка о том, что под указателем: докблок, сигнатура и выведенный тип от языкового
//! сервера (`textDocument/hover`). Всплывает, когда указатель полсекунды стоит на имени.

use std::{
    collections::HashMap,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use pepe_core::Cursor;
use serde_json::Value;

use super::{App, Event};
use crate::syntax::{Language, Span, preview_colors};

/// Сколько указатель стоит на имени, прежде чем спросить о нём.
const REST: Duration = Duration::from_millis(500);
/// Ширина подсказки в символах: длиннее строки текста переносятся.
const WIDTH: usize = 90;

/// Слово показанного файла: строка, начало и конец в символах.
pub(super) type Word = (usize, usize, usize);

/// Строка подсказки: текст, цвета подсветки (у кода) и код ли это.
#[derive(Clone)]
pub struct InfoLine {
    pub(super) text: String,
    pub(super) colors: Vec<Span>,
    pub(super) code: bool,
}

/// Показанная подсказка: о каком слове какого файла и её строки.
pub struct Info {
    pub(super) file: PathBuf,
    pub(super) word: Word,
    pub(super) lines: Vec<InfoLine>,
}

impl App {
    /// Слово под указателем в показанном тексте; за концом строки указатель не над словом.
    pub(super) fn word_under(&self) -> Option<Word> {
        let editor = self.tabs.get(self.active)?;
        let cursor = self.pointed(self.mouse.at.y)?;
        let signs: Vec<char> = editor.buffer().line_chars(cursor.line).collect();
        if cursor.column >= signs.len() {
            return None;
        }
        let part = |sign: &char| sign.is_alphanumeric() || *sign == '_';
        let start = signs[..cursor.column]
            .iter()
            .rev()
            .take_while(|sign| part(sign))
            .count();
        let end = signs[cursor.column..]
            .iter()
            .take_while(|sign| part(sign))
            .count();

        (end > 0).then_some((cursor.line, cursor.column - start, cursor.column + end))
    }

    /// Указатель двинулся: если он встал на другое слово, прежняя подсказка гаснет, а о новом
    /// слове спросят, когда указатель на нём постоит.
    pub(super) fn linger(&mut self) {
        let calm = self.pane_free()
            && !self.mouse.dragging
            && !self.mouse.modifiers.control_key()
            && !self.mouse.hovered;
        let text =
            (self.tabs.get(self.active)).is_some_and(|editor| editor.buffer().is_supported());
        let word = self.word_under().filter(|_| calm && text);
        if word == self.hint.lingering {
            return;
        }
        self.hint.lingering = word;
        (self.hint.linger_id, self.hint.linger_at) = (self.hint.linger_id + 1, None);
        if self.hint.info.take().is_some() {
            self.redraw();
        }
        let Some(word) = word else {
            return;
        };
        // О слове уже спрашивали, и текст с тех пор не правили: подсказка из кэша сразу.
        if let Some(key) = self.info_key(word)
            && let Some(lines) = self.hint.infos.get(&key)
        {
            self.hint.info = Some(Info {
                file: key.0,
                word,
                lines: lines.clone(),
            });
            return self.redraw();
        }
        // Наступит срок - о слове спросит цикл событий.
        self.hint.linger_at = Some(std::time::Instant::now() + REST);
    }

    /// Указатель простоял на слове: о нём спрашивается языковой сервер.
    pub(super) fn lingered(&mut self) {
        if let Some((line, start, _)) = self.hint.lingering {
            self.ask_info(Cursor {
                line,
                column: start,
            });
        }
    }

    /// Ответ сервера о слове файла `file`: строки подсказки готовятся в фоновом потоке.
    pub(super) fn answered_info(&mut self, file: PathBuf, result: &Value) {
        let Some(word) = self.hint.lingering else {
            return;
        };
        let shown = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path());
        if shown != Some(file.as_path()) {
            return;
        }
        let text = markdown(result);
        if text.trim().is_empty() {
            return;
        }
        let (proxy, id) = (self.proxy.clone(), self.hint.linger_id);
        let language = Language::of(&file);
        thread::spawn(move || {
            let lines = lines(&text, language);
            let info = Info { file, word, lines };
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Informed(id, info));
        });
    }

    /// Строки подсказки готовы: она показывается, если указатель всё ещё на том слове.
    pub(super) fn informed(&mut self, id: u64, info: Info) {
        if let Some(key) = self.info_key(info.word) {
            // ponytail: кэш просто сбрасывается, когда разросся.
            if self.hint.infos.len() > 500 {
                self.hint.infos.clear();
            }
            self.hint.infos.insert(key, info.lines.clone());
        }
        if id == self.hint.linger_id && self.hint.lingering == Some(info.word) {
            self.hint.info = Some(info);
            self.redraw();
        }
    }

    /// Ключ кэша подсказок: файл показанной вкладки, номер его текста и слово.
    fn info_key(&self, word: Word) -> Option<(PathBuf, u64, Word)> {
        let buffer = self.tabs.get(self.active)?.buffer();

        Some((buffer.path().to_owned(), buffer.revision(), word))
    }

    /// Гасит подсказку: нажата клавиша или текст сдвинулся под указателем.
    pub(super) fn hide_info(&mut self) {
        (
            self.hint.lingering,
            self.hint.linger_id,
            self.hint.linger_at,
        ) = (None, self.hint.linger_id + 1, None);
        if self.hint.info.take().is_some() {
            self.redraw();
        }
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

/// Строки подсказки из разметки: код из блоков ``` раскрашен по языку файла, у текста убраны
/// знаки разметки и длинные строки перенесены. Подряд идущие пустые строки схлопнуты.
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
        let plain = raw.replace("**", "").replace('`', "");
        // Эмодзи (PHPantom ставит 📦 перед пакетом) в шрифте редактора нет.
        let plain: String = plain.chars().filter(|sign| !is_emoji(*sign)).collect();
        let plain = match raw.contains('\u{1F4E6}') {
            true => format!("пакет: {}", plain.trim()),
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
        lines.extend(wrap(plain, WIDTH).into_iter().map(|text| InfoLine {
            text,
            colors: Vec::new(),
            code: false,
        }));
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
    let source = format!("{}{}", if php { "<?php\n" } else { "" }, block.join("\n"));
    let colors = language.and_then(|language| preview_colors(language, source.as_bytes()));
    let skip = usize::from(php);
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
            let spans = (colors.as_ref()).and_then(|colors| colors.get(index + skip));
            let spans = spans
                .into_iter()
                .flatten()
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

/// Переносит строку по словам на куски не длиннее `width` символов; отступ продолжения - как
/// у первой строки.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let indent: String = text
        .chars()
        .take_while(|sign| sign.is_whitespace())
        .collect();
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let room = line.chars().count() + word.chars().count() + 1;
        if !line.is_empty() && room > width {
            lines.push(std::mem::take(&mut line));
        }
        if line.is_empty() {
            line.push_str(&indent);
        } else {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }

    lines
}

/// Подсказка у слова под указателем: когда показать, что показано и кэш ответов.
#[derive(Default)]
pub(super) struct Hint {
    /// Слово, на котором стоит указатель, номер ожидания и показанная подсказка о слове.
    pub(super) lingering: Option<Word>,
    pub(super) linger_id: u64,
    /// Срок, когда спросить о слове под указателем.
    pub(super) linger_at: Option<Instant>,
    pub(super) info: Option<Info>,
    /// Подсказки, уже полученные от сервера: файл, номер текста и слово.
    pub(super) infos: HashMap<(PathBuf, u64, Word), Vec<InfoLine>>,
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
                ("Находит сущность.", false),
                ("", false),
                ("$id int", false),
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

    #[test]
    fn long_text_wraps_by_words() {
        assert_eq!(wrap("раз два три", 7), ["раз два", "три"]);
        assert_eq!(wrap("  a b", 3), ["  a", "  b"]);
    }
}
