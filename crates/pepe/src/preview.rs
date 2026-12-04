//! Разбор текста для предпросмотра справа в фоновом потоке: Markdown - в блоки документа,
//! CSV и TSV - в разметку таблицы. Отрисовка берёт готовое.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Sender},
    },
    thread,
};

use pepe_core::Snapshot;
use winit::event_loop::EventLoopProxy;

use crate::{
    app::Event,
    markdown::{self, Block},
};

/// Готовое для предпросмотра.
#[derive(Clone)]
pub enum Preview {
    Markdown(Arc<Vec<Block>>),
    Table(Arc<Shape>),
}

/// Есть ли у файла предпросмотр справа: Markdown или таблица.
pub fn has(path: &Path) -> bool {
    crate::syntax::Language::of(path) == Some(crate::syntax::Language::Markdown) || is_table(path)
}

/// Поток разбора: просьба - снимок текста файла, ответ - событие `Event::Preview`. Из
/// накопившихся просьб о файле разбирается последняя.
pub fn worker(proxy: EventLoopProxy<Event>) -> Sender<Snapshot> {
    let (asks, queue) = mpsc::channel::<Snapshot>();
    thread::spawn(move || {
        while let Ok(first) = queue.recv() {
            let latest: HashMap<PathBuf, Snapshot> = (std::iter::once(first)
                .chain(queue.try_iter()))
            .map(|text| (text.path().to_owned(), text))
            .collect();
            for (path, text) in latest {
                let mut bytes = Vec::new();
                // Запись в память не отказывает.
                let _ = text.write_to(&mut bytes);
                let text = String::from_utf8_lossy(&bytes);
                let ready = match is_table(&path) {
                    true => Preview::Table(Arc::new(measure(&text))),
                    false => Preview::Markdown(Arc::new(markdown::blocks(&text))),
                };
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy.send_event(Event::Preview(path, ready)).is_err() {
                    return;
                }
            }
        }
    });

    asks
}

/// По скольким первым строкам считаются ширины колонок.
const SAMPLE: usize = 2000;
/// Ширина колонки в знаках: не уже и не шире.
pub const NARROW: usize = 3;
const WIDE: usize = 40;

/// Разметка таблицы: разделитель и ширины колонок в знаках. Считается в фоне по тексту
/// файла (`measure`), отрисовка берёт готовую.
#[derive(Debug, Default, PartialEq)]
pub struct Shape {
    pub separator: char,
    pub widths: Vec<usize>,
}

/// Разметка таблицы по тексту `text`: разделитель - по первой строке, ширины - по первым
/// `SAMPLE` строкам. Вызывать не из UI-потока.
pub fn measure(text: &str) -> Shape {
    let mut lines = (crate::syntax::lines(text.as_bytes()))
        .map(|range| &text[range])
        .peekable();
    let separator = separator(lines.peek().copied().unwrap_or_default());
    let mut widths: Vec<usize> = Vec::new();
    for line in lines.by_ref().take(SAMPLE) {
        for (column, cell) in cells(line, separator).iter().enumerate() {
            let size = cell.chars().count().clamp(NARROW, WIDE);
            match widths.get_mut(column) {
                Some(width) => *width = (*width).max(size),
                None => widths.push(size),
            }
        }
    }

    Shape { separator, widths }
}

/// Таблица ли файл: CSV или TSV по расширению.
pub fn is_table(path: &Path) -> bool {
    (path.extension().and_then(|extension| extension.to_str()))
        .is_some_and(|extension| ["csv", "tsv"].contains(&extension.to_ascii_lowercase().as_str()))
}

/// Разделитель колонок: самый частый вне кавычек знак из `,`, `;`, табуляции и `|` в строке.
fn separator(line: &str) -> char {
    let count = |sign: char| {
        let mut quoted = false;
        line.chars()
            .filter(|&other| {
                quoted ^= other == '"';
                !quoted && other == sign
            })
            .count()
    };

    [',', ';', '\t', '|']
        .into_iter()
        .max_by_key(|&sign| count(sign))
        .filter(|&sign| count(sign) > 0)
        .unwrap_or(',')
}

/// Ячейки строки: кавычки вокруг ячейки снимаются, `""` внутри - одна кавычка.
// ponytail: строка файла - строка таблицы; ячейка в кавычках с переводом строки разорвётся.
pub fn cells(line: &str, separator: char) -> Vec<String> {
    let mut cells = vec![String::new()];
    let (mut quoted, mut signs) = (false, line.chars().peekable());
    while let Some(sign) = signs.next() {
        let cell = cells.last_mut().expect("ячеек всегда хотя бы одна");
        match sign {
            '"' if quoted && signs.peek() == Some(&'"') => {
                cell.push('"');
                signs.next();
            }
            '"' => quoted = !quoted,
            _ if sign == separator && !quoted => cells.push(String::new()),
            '\r' if signs.peek().is_none() => {}
            _ => cell.push(sign),
        }
    }

    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_respect_quotes_and_separator_is_guessed() {
        assert_eq!(
            cells("a,\"b,c\",\"d \"\"e\"\"\"", ','),
            ["a", "b,c", "d \"e\""]
        );
        assert_eq!(cells("a;b\r", ';'), ["a", "b"]);
        assert_eq!(separator("id;name;\"x,y\""), ';');
        assert_eq!(separator("a\tb\tc"), '\t');
        assert_eq!(separator("одно"), ',');
    }

    #[test]
    fn lone_carriage_return_ends_a_row() {
        let shape = measure("a,b\rcccccccc,dddddddd");
        assert_eq!(shape.widths, [8, 8]);
    }
}
