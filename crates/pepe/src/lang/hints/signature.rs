//! Подсказка параметров (`textDocument/signatureHelp`): появляется у курсора при наборе знаков
//! вызова сервера, обновляется вслед за курсором и правками, пока видна; перегрузки -
//! стрелками; вручную - Ctrl+P. Ответ о другом месте или тексте отбрасывается.

use std::{ops::Range, path::PathBuf};

use lsp_types::SignatureHelp;
use pepe_core::Cursor;
use pepe_lib::hints::signature::Help;

use crate::text::Phrase;

/// Подсказка параметров для кадра: подпись, текущий параметр в ней, номер перегрузки и точка
/// места, о котором ответ.
pub(crate) type Tip = (String, Option<Range<usize>>, String, (f64, f64));

/// Подсказка параметров у курсора: файл и место, о которых ответ.
#[derive(Debug)]
pub(crate) struct SignatureAnchor {
    pub(crate) file: PathBuf,
    at: Cursor,
    help: Help,
}

impl crate::lang::hints::Hints {
    /// Ответ о параметрах у места `at` файла `file`: подсказка, без вызова - никакой.
    pub(crate) fn show_signature(
        &mut self,
        file: PathBuf,
        at: Cursor,
        result: Option<SignatureHelp>,
    ) {
        self.signature = (result.and_then(Help::of)).map(|help| SignatureAnchor { file, at, help });
    }

    /// Подсказка параметров файла `file` для кадра: подпись, текущий параметр, номер
    /// перегрузки и место, о котором ответ.
    pub(crate) fn signature_tip(
        &self,
        file: &std::path::Path,
    ) -> Option<(String, Option<Range<usize>>, String, Cursor)> {
        let shown = self.signature.as_ref().filter(|shown| shown.file == file)?;
        let (label, active) = shown.help.shown();
        let count = shown.help.list.len();
        let hint = match count > 1 {
            true => Phrase::Overload(shown.help.chosen + 1, count).to_string(),
            false => String::new(),
        };

        Some((label.to_owned(), active, hint, shown.at))
    }

    /// Подсказка параметров гаснет; `true` - была видна.
    pub(crate) fn hide_signature(&mut self) -> bool {
        self.signature.take().is_some()
    }

    /// Видна подсказка параметров.
    pub(crate) fn signature_shown(&self) -> bool {
        self.signature.is_some()
    }

    /// Видна подсказка с несколькими перегрузками.
    pub(crate) fn overloads_shown(&self) -> bool {
        (self.signature.as_ref()).is_some_and(|shown| shown.help.list.len() > 1)
    }

    /// Выбирает перегрузку видимой подсказки на `step` дальше по кругу; `true` - она видна.
    pub(crate) fn turn_signature(&mut self, step: isize) -> bool {
        let Some(shown) = self.signature.as_mut() else {
            return false;
        };
        shown.help.next_overload(step);

        true
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::lsp::language_servers::PendingRequest;
    use pepe_lib::lsp::Call;
    use serde_json::{Value, json};

    #[test]
    fn typed_call_sign_asks_and_only_the_answer_about_the_current_place_shows() {
        use crate::editor::texts::msg::ScrollAfter;
        use crate::frame::derive::signature;
        use crate::lang::hints::msg::HintsMsg;
        let capabilities = json!({"signatureHelpProvider": {"triggerCharacters": ["(", ","]}});
        let files = [("a.php", "<?php f")];
        let (mut h, command) = crate::lsp::language_servers::tests::serving(
            &files,
            capabilities,
            "inlay_hints = off\n",
        );
        h.with_app(|app| {
            let asked = |app: &App| {
                crate::lsp::language_servers::tests::asked(app, &command, |asked| {
                    matches!(asked, PendingRequest::Signature(..))
                })
            };
            let typed = |text: &str| pepe_core::Command::Type(text.into());
            let reply = |(server, ids): (u64, Vec<u64>), result: Value| {
                let message = json!({"jsonrpc": "2.0", "id": ids[0], "result": result});

                (server, message)
            };
            let answer = || json!({"signatures": [{"label": "f($a)"}]});
            app.edit_shown(typed("x"), ScrollAfter::Reveal);
            assert!(asked(app).1.is_empty(), "знак не вызывает подсказку");
            app.edit_shown(typed("("), ScrollAfter::Reveal);
            assert_eq!(asked(app).1.len(), 1);
            // Новый вопрос отменяет прежний.
            app.send(HintsMsg::Signature(Call::Invoked));
            assert_eq!(asked(app).1.len(), 1);
            app.edit_shown(typed("a"), ScrollAfter::Reveal);
            let (server, message) = reply(asked(app), answer());
            app.server_replied(server, message);
            assert!(signature(&app.parts).is_none(), "ответ о другом тексте");
            app.send(HintsMsg::Signature(Call::Invoked));
            let (server, message) = reply(asked(app), answer());
            app.server_replied(server, message);
            assert!(signature(&app.parts).is_some());
            // Вызова у курсора больше нет - подсказка гаснет.
            app.send(HintsMsg::Signature(Call::Invoked));
            let (server, message) = reply(asked(app), Value::Null);
            app.server_replied(server, message);
            assert!(signature(&app.parts).is_none());
        });
    }
}
