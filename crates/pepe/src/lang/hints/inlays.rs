//! Подсказки в коде от языкового сервера (`textDocument/inlayHint`): вопрос о видимых строках
//! обеих панелей с запасом в страницу, ответ на него, подсказки - редактору текста, их
//! выключение.

use std::ops::Range;

use lsp_types::{InlayHint, InlayHintLabel};
use pepe_core::{Cursor, Inlay, Snapshot};

/// Подсказки текста файла и о каких строках какого текста спрошено.
#[derive(Debug, Default)]
pub(crate) struct Inlays {
    /// Подсказки по порядку мест.
    pub(crate) list: Vec<Inlay>,
    /// Номер текста и строки последнего вопроса.
    pub(crate) asked: Option<(u64, Range<usize>)>,
}

/// Подсказка из ответа сервера `hint` о тексте `text`: место в единицах UTF-16 становится
/// местом в символах, подпись из частей - одной строкой.
pub(crate) fn inlay(text: &Snapshot, hint: InlayHint) -> Option<Inlay> {
    let (line, unit) = (
        hint.position.line as usize,
        hint.position.character as usize,
    );
    let label: String = match hint.label {
        InlayHintLabel::String(text) => text,
        InlayHintLabel::LabelParts(parts) => parts.into_iter().map(|part| part.value).collect(),
    };
    let label = label.trim();
    if line >= text.line_count() || label.is_empty() || label.contains(char::is_control) {
        return None;
    }

    Some(Inlay {
        at: Cursor {
            line,
            column: crate::lsp::column(&text.line(line), unit),
        },
        label: label.into(),
    })
}

#[cfg(test)]
mod tests {
    use pepe_core::{Command, Motion};

    use super::*;
    use crate::app::App;
    use crate::lsp::language_servers::PendingRequest;
    use crate::{app::tests::with_tab, editor::texts::msg::ScrollAfter};
    use serde_json::{Value, json};

    fn columns(app: &App) -> Vec<usize> {
        let inlays = app.parts.texts[&app.parts.panes[0]].inlays(1);

        inlays.iter().map(|inlay| inlay.at.column).collect()
    }

    /// Ответ сервера с подсказками `result` на ждущий вопрос о них: номер запуска сервера и
    /// сообщение; вопроса нет - `None`.
    fn reply(app: &App, command: &crate::lsp::Program, result: &Value) -> Option<(u64, Value)> {
        let (server, ids) = crate::lsp::language_servers::tests::asked(app, command, |asked| {
            matches!(asked, PendingRequest::Inlays(..))
        });
        let id = ids.first()?;

        Some((
            server,
            json!({"jsonrpc": "2.0", "id": id, "result": result}),
        ))
    }

    #[test]
    fn inlays_follow_edits_until_the_answer_and_go_with_the_setting() {
        let (mut app, _events) = with_tab("inlays.php", "<?php\nf($a, '😀', $b);\n");
        let abilities = crate::lsp::language_servers::ServerCapabilities {
            inlays: true,
            ..Default::default()
        };
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        crate::app::tests::opened(&mut app, 0);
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
        let place = |column| Command::Place {
            cursor: Cursor { line: 1, column },
            select: false,
        };
        // Курсор сменился - вопрос о видимых строках; ответ о прежнем тексте отброшен.
        app.edit_shown(place(1), ScrollAfter::Stay);
        app.edit_shown(Command::Type(" ".into()), ScrollAfter::Stay);
        let (server, message) = reply(&app, &command, &answer).expect("вопрос о подсказках");
        app.server_replied(server, message);
        assert!(columns(&app).is_empty(), "ответ о прежнем тексте отброшен");
        // Вопрос о новом тексте ждёт, пока сервер его узнает после паузы набора.
        app.edit_shown(Command::Undo, ScrollAfter::Stay);
        assert!(reply(&app, &command, &answer).is_none());
        app.deadlines(std::time::Instant::now() + std::time::Duration::from_secs(1));
        let (server, message) = reply(&app, &command, &answer).expect("вопрос о подсказках");
        app.server_replied(server, message);
        assert_eq!(columns(&app), [2, 6, 11]);
        assert_eq!(&*crate::app::tests::tab(&app, 0).inlays(1)[2].label, "z:");
        // До ответа о новом тексте подсказки едут за правкой, у удалённого символа - пропадают.
        app.edit_shown(place(0), ScrollAfter::Stay);
        app.edit_shown(Command::Type("g(".into()), ScrollAfter::Stay);
        assert_eq!(columns(&app), [4, 8, 13]);
        app.edit_shown(place(8), ScrollAfter::Stay);
        app.edit_shown(Command::Delete(Motion::Right), ScrollAfter::Stay);
        assert_eq!(columns(&app), [4, 12]);
        // Выключены в настройках - у редактора их нет, и ответы не принимаются.
        app.send(crate::config::msg::ConfigMsg::OnDisk(
            "inlay_hints = off\n".into(),
        ));
        assert!(columns(&app).is_empty());
        assert!(reply(&app, &command, &answer).is_none());
        assert!(columns(&app).is_empty());
    }
}
