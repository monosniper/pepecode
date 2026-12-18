//! Подсказка о том, что под указателем: докблок, сигнатура и выведенный тип от языкового
//! сервера (`textDocument/hover`). Всплывает, когда указатель полсекунды стоит на имени.

use std::time::Instant;

use pepe_lib::hints::hover::REST;

use crate::{lang::hints::msg::Info, lsp::msg::WordSpan, paint};

impl crate::lang::hints::Hints {
    /// Указатель встал на слово `word` (`None` - не на слове) к `now`: прежняя подсказка гаснет,
    /// о новом слове спросят по сроку. `true` - погасла видимая подсказка.
    pub(crate) fn hover_moved(&mut self, word: Option<WordSpan>, now: Instant) -> bool {
        if word == self.hint.hovered_word {
            return false;
        }
        let hint = &mut self.hint;
        (hint.hovered_word, hint.hover_request) = (word, hint.hover_request + 1);
        hint.hover_deadline = word.map(|_| now + REST);

        hint.info.take().is_some()
    }

    /// Гасит подсказку и забывает слово; `true` - она была видна.
    pub(crate) fn hide_hover(&mut self) -> bool {
        let hint = &mut self.hint;
        (hint.hovered_word, hint.hover_request, hint.hover_deadline) =
            (None, hint.hover_request + 1, None);

        hint.info.take().is_some()
    }

    /// Строки подсказки готовы: она показывается, если указатель всё ещё на том слове и строки
    /// есть. `true` - показывается.
    pub(crate) fn hover_ready(&mut self, id: u64, info: Info) -> bool {
        let shown = id == self.hint.hover_request
            && self.hint.hovered_word == Some(info.word)
            && !info.lines.is_empty();
        if shown {
            self.hint.info = Some(info);
        }

        shown
    }
}

/// Подсказка у слова под указателем: когда показать и что показано.
#[derive(Debug, Default)]
pub(crate) struct HoverState {
    /// Слово, на котором стоит указатель, номер ожидания и показанная подсказка о слове.
    pub(crate) hovered_word: Option<WordSpan>,
    pub(crate) hover_request: u64,
    /// Срок, когда спросить о слове под указателем.
    pub(crate) hover_deadline: Option<Instant>,
    pub(crate) info: Option<Info>,
}

/// Слой подсказки о слове `info` у места `at` и замечаний `tip` под указателем: ошибка сразу
/// в том же окошке и на том же месте, где к ней добавится подсказка.
pub(crate) fn paint_info(
    painter: &mut paint::Painter,
    pane: &mut paint::Canvas,
    scale: f32,
    (info, tip): (Option<&Info>, Option<&crate::lang::diag::problems::Tip>),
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
