//! Копирование, вырезание и вставка. Если ничего не выделено, копируются и вырезаются строки
//! курсоров целиком.

use std::path::{Path, PathBuf};

use pepe_core::{Command, Editor, TextPosition};
use pepe_ui::text::{Phrase, UiText};

use super::{Texts, caret_target, msg::TextsMsg, open::ScrollMode};
use crate::{
    exec::Cx,
    settings_screen::view::SettingsState,
    status::msg::StatusMsg,
    system::{ClipboardRead, ClipboardText},
};

/// Место, в которое ляжет вставка. Состояние текста показывает, не правили ли его после просьбы.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PasteTarget {
    path: PathBuf,
    state: u64,
    caret: TextPosition,
    selection: Option<(TextPosition, TextPosition)>,
}

impl PasteTarget {
    fn of(path: &Path, editor: &Editor) -> Self {
        PasteTarget {
            path: path.to_owned(),
            state: editor.state(),
            caret: editor.caret_position(),
            selection: editor.selection(),
        }
    }
}

impl Texts {
    /// Копирует в буфер обмена выделенное, а без выделения - строки курсоров; `is_cut` - ещё и
    /// убирает их из текста. Скопированная строка единственного курсора выделяется. Под экраном
    /// настроек она не выделяется: он не должен двигать курсоры текста.
    pub(super) fn copy(&mut self, path: &PathBuf, is_cut: bool, cx: &mut Cx<Self>) {
        if is_cut && Self::is_read_only(path, cx) {
            return cx.refuse(UiText::CutNotEditable);
        }
        let Some(editor) = self
            .open_texts
            .get(path)
            .map(|open_text| open_text.editor())
        else {
            return;
        };
        let selected_text = editor.selected_text();
        let (is_whole_lines, is_single_caret) =
            (selected_text.is_none(), editor.carets().nth(1).is_none());
        let line = editor.caret_position().line;
        let text = selected_text.unwrap_or_else(|| editor.line_text());
        cx.copy(ClipboardText {
            text,
            whole_lines: is_whole_lines,
        });
        match (is_cut, is_whole_lines) {
            (true, true) => self.run_key_command(path, Command::CutLine, ScrollMode::Reveal, cx),
            (true, false) => {
                let deletion = Command::Insert(String::new());
                self.run_key_command(path, deletion, ScrollMode::Reveal, cx);
            }
            (false, true) if is_single_caret && cx.read::<SettingsState>(&()).is_none() => {
                self.select_line(path, line, cx);
            }
            (false, _) => {}
        }
    }

    /// Просит буфер обмена; вставка ляжет туда, где курсор стоит сейчас.
    pub(super) fn paste(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if Self::is_read_only(path, cx) {
            return cx.refuse(UiText::PasteNotEditable);
        }
        if let Some(open_text) = self.open_texts.get(path) {
            self.pending_pastes
                .push_back(PasteTarget::of(path, open_text.editor()));
            cx.paste(TextsMsg::Pasted);
        }
    }

    /// Вставляет прочитанное, если курсор и текст с тех пор не менялись. Строки, скопированные без
    /// выделения, встают целыми строками над курсором, если и сейчас ничего не выделено.
    pub(super) fn paste_clipboard(&mut self, clipboard: ClipboardRead, cx: &mut Cx<Self>) {
        let Some(requested_target) = self.pending_pastes.pop_front() else {
            return;
        };
        let ClipboardText {
            text,
            whole_lines: is_whole_lines,
        } = match clipboard {
            Ok(Some(clipboard_text)) => clipboard_text,
            Ok(None) => return,
            Err(error) => {
                let error = Phrase::Clipboard(&error).to_string();

                return cx.send(StatusMsg::Fail(error));
            }
        };
        let path = &requested_target.path;
        let current_target = caret_target(&cx.views())
            .filter(|target| target.path == path)
            .and_then(|_| self.paste_target(path));
        if current_target.as_ref() != Some(&requested_target) || Self::is_read_only(path, cx) {
            return cx.refuse(UiText::PasteDropped);
        }
        let command = match requested_target.selection.is_none() && is_whole_lines {
            true => Command::InsertLine(text),
            false => Command::Insert(text),
        };
        self.run_key_command(path, command, ScrollMode::Reveal, cx);
        // Вставки, о которых просили раньше, чем легла эта, лягут после неё.
        if let Some(new_target) = self.paste_target(path) {
            let same_requests = self
                .pending_pastes
                .iter_mut()
                .filter(|pending_target| **pending_target == requested_target);
            same_requests.for_each(|pending_target| *pending_target = new_target.clone());
        }
    }

    fn paste_target(&self, path: &PathBuf) -> Option<PasteTarget> {
        let open_text = self.open_texts.get(path)?;

        Some(PasteTarget::of(path, open_text.editor()))
    }
}
