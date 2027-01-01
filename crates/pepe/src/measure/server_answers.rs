//! Замеры набора в файле на Rust предельного для сервера размера, о котором сервер уже прислал
//! токены и структуру: нажатие с кадром и приход свежего ответа. Ответы составлены по тексту, и
//! сам сервер не нужен.

use std::{path::PathBuf, sync::Arc};

use lsp_types::SymbolKind;
use pepe_core::{Command, Snapshot, TextPosition};
use pepe_lib::{
    config::settings,
    hints::breadcrumbs::Symbol,
    lang::{
        semantic_tokens::Token,
        syntax::{HighlightKind, Language},
    },
    nav::hierarchy::Type,
};
use pepe_ui::measure::{self, BUDGET, Measure, Percentile};

use super::{MeasuredWindow, NO_SERVER};
use crate::{
    config::msg::ConfigMsg,
    exec::{ComponentId, work::Answer},
    servers::msg::ServersMsg,
    system::{FileStructure, ServerAnswer, ServerReply},
    texts::view::{Decorations, Text, Viewport},
};

const SIZE: (usize, usize) = (3840, 2160);
const SCALE: f64 = 2.0;
/// Сколько букв набирается и сколько раз приходит ответ.
const KEYS: usize = 200;
const ANSWERS: usize = 30;
/// Столько строк в мегабайте образца с запасом: текст обрезается до предела по целым строкам.
const LINES_PER_MEGABYTE: usize = 40_000;

pub(super) fn rows() -> Vec<Measure> {
    let limit = Language::Rust.served_limit();
    let mut text = measure::rust_source((limit >> 20) * LINES_PER_MEGABYTE);
    // Место для набранных букв: файл не должен вырасти за предел.
    let cut = text[..text.floor_char_boundary(limit - (1 << 10))].rfind('\n');
    text.truncate(cut.map_or(0, |end| end + 1));
    let (root, state) = measure::create_project("server-answers", &[("a.rs", &text)]);
    drop(text);
    let path = root.join("a.rs");
    let mut window = MeasuredWindow::with_scale(&root, &state, SIZE, SCALE);
    let (settings, _) = settings::parse(NO_SERVER);
    (window.headless.exec).send(ConfigMsg::Settings(Box::new(settings)));
    window.open(&path);
    if !window.run_until(|window| window.is_shown(&path)) {
        super::report_incomplete(format_args!("ответы сервера: файл не показан"));
        return Vec::new();
    }
    window.run_until_idle();
    let line_count = (window.headless.exec.read::<Viewport>(&path)).map_or(0, |view| view.total);
    let caret_position = TextPosition {
        line: line_count / 2,
        column: 0,
    };
    window.edit(&path, Command::Scroll(caret_position.line as f64));
    window.edit(
        &path,
        Command::SetCaret {
            caret_position,
            select: false,
        },
    );
    window.run_until_idle();

    let mut answer_times = Vec::new();
    for _ in 0..ANSWERS {
        window.type_text("x");
        window.run_until_idle();
        let Some(answers) = server_answers(&window, &path) else {
            super::report_incomplete(format_args!("ответы сервера: текст закрыт"));
            return Vec::new();
        };
        window.frame();
        for answer in answers {
            answer_times.push(window.timed(|window| window.headless.exec.send(answer)));
            window.run_until_idle();
        }
    }
    let decorations = (window.headless.exec).read::<Decorations>(&(ComponentId::Servers, path));
    if decorations.is_none_or(|it| it.tokens.is_none()) {
        super::report_incomplete(format_args!("ответы сервера: токены не приняты"));
        return Vec::new();
    }
    let mut key_times = Vec::new();
    for index in 0..KEYS {
        key_times.push(window.timed(|window| match index % 10 {
            9 => window.key("Enter"),
            _ => window.type_text("x"),
        }));
        window.run_until_idle();
    }
    let name = |case| format!("файл с ответами сервера, {} МБ: {case}", limit >> 20);

    vec![
        Measure::of(name("буква и кадр"), key_times, BUDGET, Percentile::P99),
        Measure::of(name("приход ответа"), answer_times, BUDGET, Percentile::P99),
    ]
}

/// Токены и структура нынешнего текста `path` такими, какими их отдаёт разбор ответа.
fn server_answers(window: &MeasuredWindow, path: &PathBuf) -> Option<[ServersMsg; 2]> {
    let text = window.headless.exec.read::<Text>(path)?;
    let answers = [
        ServerAnswer::Tokens(Arc::new(tokens(&text.snapshot).collect())),
        ServerAnswer::Outline(Some(structure(&text.snapshot))),
    ];
    let revision = text.revision();

    Some(answers.map(|answer| ServersMsg::TextInfoReceived {
        path: path.clone(),
        revision,
        answer: Answer::Fresh(ServerReply(Ok(Arc::new(answer)))),
    }))
}

/// Токен на каждое слово текста.
fn tokens(text: &Snapshot) -> impl Iterator<Item = Token> {
    let is_letter = |char: char| char.is_ascii_alphanumeric() || char == '_';

    (0..text.line_count()).flat_map(move |line| {
        let mut tokens = Vec::new();
        let mut column = 0;
        for word in text.line(line).split_inclusive(|char| !is_letter(char)) {
            let length = word.chars().filter(|&char| is_letter(char)).count();
            if length > 0 {
                tokens.push(Token {
                    line,
                    start: column,
                    length,
                    class: HighlightKind::Type,
                });
            }
            column += word.encode_utf16().count();
        }

        tokens
    })
}

/// Структура текста: по части и по типу с методом на каждое объявление функции.
fn structure(text: &Snapshot) -> FileStructure {
    let (mut symbols, mut types) = (Vec::new(), Vec::new());
    for line in 0..text.line_count() {
        let content = text.line(line);
        let Some(column) = content.find("fn ") else {
            continue;
        };
        let position = |line, column| TextPosition { line, column };
        let name = content.trim().to_owned();
        let (start, end) = (position(line, 0), position(line + 5, 0));
        symbols.push(Symbol {
            name: name.clone(),
            kind: SymbolKind::METHOD,
            start,
            end,
            name_start: position(line, column),
            depth: 0,
        });
        types.push(Type {
            name: name.clone(),
            class: true,
            range: (start, end),
            at: position(line, column),
            methods: vec![(name, position(line, column))],
        });
    }

    FileStructure {
        symbols: Arc::new(symbols),
        types: Arc::new(types),
    }
}
