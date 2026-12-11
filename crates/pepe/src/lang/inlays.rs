//! Подсказки в коде от языкового сервера (`textDocument/inlayHint`): вопрос о видимых строках
//! с запасом в страницу, ответ на него, подсказки у редактора вкладки и их выключение.

use std::ops::Range;

use lsp_types::{InlayHint, InlayHintLabel};
use pepe_core::{Cursor, Inlay};

/// Строк на страницу без окна.
pub(crate) const PAGE: usize = 50;

/// Подсказки текста файла и о каких строках какого текста спрошено.
#[derive(Debug, Default)]
pub(crate) struct Inlays {
    /// Подсказки по порядку мест.
    pub(crate) list: Vec<Inlay>,
    /// Номер текста и строки последнего вопроса.
    pub(crate) asked: Option<(u64, Range<usize>)>,
}

/// Подсказка из ответа сервера `hint` о тексте `buffer`: место в единицах UTF-16 становится
/// местом в символах, подпись из частей - одной строкой.
pub(crate) fn inlay(buffer: &pepe_core::Buffer, hint: InlayHint) -> Option<Inlay> {
    let (line, unit) = (
        hint.position.line as usize,
        hint.position.character as usize,
    );
    let label: String = match hint.label {
        InlayHintLabel::String(text) => text,
        InlayHintLabel::LabelParts(parts) => parts.into_iter().map(|part| part.value).collect(),
    };
    let label = label.trim();
    if line >= buffer.line_count() || label.is_empty() || label.contains(char::is_control) {
        return None;
    }
    let text = buffer.line(line, 0..buffer.line_len(line));
    let mut units = 0;
    let column = (text.chars())
        .take_while(|sign| {
            let before = units < unit;
            units += sign.len_utf16();

            before
        })
        .count();

    Some(Inlay {
        at: Cursor { line, column },
        label: label.into(),
    })
}

#[cfg(test)]
mod tests {
    use pepe_core::{Command, Motion};

    use super::*;
    use crate::app::App;
    use crate::{app::tests::with_tab, editor::commands::ScrollAfter};
    use lsp_types::request::InlayHintRequest;
    use serde_json::{Value, json};

    fn columns(app: &App) -> Vec<usize> {
        let inlays = app.parts.texts[&app.parts.panes[0]].inlays(1);

        inlays.iter().map(|inlay| inlay.at.column).collect()
    }

    #[test]
    fn inlays_follow_edits_until_the_answer_and_go_with_the_setting() {
        let (mut app, _events) = with_tab("inlays.php", "<?php\nf($a, '😀', $b);\n");
        crate::app::tests::opened(&mut app, 0);
        let file = app.parts.panes[0].to_owned();
        let revision = app.parts.texts[&app.parts.panes[0]].buffer().revision();
        let hint = |character: usize, label: Value| json!({"position": {"line": 1, "character": character}, "label": label, "kind": 2});
        // "$b" - двенадцатая единица UTF-16: смайлик занимает две.
        // Подпись - строка или части `InlayHintLabelPart`.
        let answer = json!([
            hint(2, json!("x:")),
            hint(6, json!("y:")),
            hint(
                12,
                json!([{"value": "z", "tooltip": "имя"}, {"value": ":"}])
            ),
        ]);
        let answer = || {
            let hints = crate::lsp::parse::<InlayHintRequest>(answer.clone()).flatten();

            hints.unwrap()
        };
        app.inlays_arrived((file.clone(), revision + 1, 0..3), answer());
        assert!(columns(&app).is_empty(), "ответ о прежнем тексте отброшен");
        app.inlays_arrived((file.clone(), revision, 0..3), answer());
        assert_eq!(columns(&app), [2, 6, 11]);
        assert_eq!(&*crate::app::tests::tab(&app, 0).inlays(1)[2].label, "z:");
        // До ответа о новом тексте подсказки едут за правкой, у удалённого символа - пропадают.
        let place = |column| Command::Place {
            cursor: Cursor { line: 1, column },
            select: false,
        };
        app.apply_silently(place(0), ScrollAfter::Stay);
        app.apply_silently(Command::Type("g(".into()), ScrollAfter::Stay);
        assert_eq!(columns(&app), [4, 8, 13]);
        app.apply_silently(place(8), ScrollAfter::Stay);
        app.apply_silently(Command::Delete(Motion::Right), ScrollAfter::Stay);
        assert_eq!(columns(&app), [4, 12]);
        // Выключены в настройках - у редактора их нет, и ответы не принимаются.
        app.send(crate::config::msg::ConfigMsg::OnDisk(
            "inlay_hints = off\n".into(),
        ));
        assert!(columns(&app).is_empty());
        let revision = app.parts.texts[&app.parts.panes[0]].buffer().revision();
        app.inlays_arrived((file, revision, 0..3), answer());
        assert!(columns(&app).is_empty());
    }
}
