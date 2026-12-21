//! Обмен текста с буфером обмена: копия, вырезание, вставка; без выделения - строк курсоров.

use std::path::{Path, PathBuf};

use pepe_core::{Command, Cursor, Editor};
use pepe_ui::text::{Phrase, Text as Label};

use super::{Texts, msg::TextsMsg, open::Follow, typed};
use crate::{
    exec::Cx,
    setup::view::SettingsState,
    status::msg::StatusMsg,
    system::{ClipboardRead, ClipboardText},
};

/// Место, в которое ляжет вставка: текст, его состояние, курсор и выделение.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spot {
    path: PathBuf,
    state: u64,
    caret: Cursor,
    selection: Option<(Cursor, Cursor)>,
}

impl Spot {
    fn of(path: &Path, editor: &Editor) -> Self {
        Spot {
            path: path.to_owned(),
            state: editor.state(),
            caret: editor.cursor(),
            selection: editor.selection(),
        }
    }
}

impl Texts {
    /// Выделенное или строки курсоров - в буфер обмена; `cut` - и из текста. Скопированная строка
    /// единственного курсора выделяется, кроме как под экраном настроек: там текст курсоров не
    /// двигает.
    pub(super) fn copy(&mut self, path: &PathBuf, cut: bool, cx: &mut Cx<Self>) {
        if cut && Self::held(path, cx) {
            return cx.refuse(Label::CutNotEditable);
        }
        let Some(editor) = self.open.get(path).map(|open| open.editor()) else {
            return;
        };
        let selected = editor.selected_text();
        let (lines, lone) = (selected.is_none(), editor.carets().nth(1).is_none());
        let line = editor.cursor().line;
        let text = selected.unwrap_or_else(|| editor.line_text());
        cx.copy(ClipboardText {
            text,
            whole_lines: lines,
        });
        match (cut, lines) {
            (true, true) => self.typed(path, Command::CutLine, Follow::Reveal, cx),
            (true, false) => {
                let nothing = Command::Insert(String::new());
                self.typed(path, nothing, Follow::Reveal, cx);
            }
            (false, true) if lone && cx.read::<SettingsState>(&()).is_none() => {
                self.select_line(path, line, cx);
            }
            (false, _) => {}
        }
    }

    /// Просьба вставить: ляжет в нынешнее место.
    pub(super) fn paste(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if Self::held(path, cx) {
            return cx.refuse(Label::PasteNotEditable);
        }
        if let Some(open) = self.open.get(path) {
            self.pasting.push_back(Spot::of(path, open.editor()));
            cx.paste(TextsMsg::Pasted);
        }
    }

    /// Прочитанное - в место просьбы, если оно то же; строки, скопированные без выделения, -
    /// целыми строками над курсором без выделения.
    pub(super) fn pasted(&mut self, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        let Some(spot) = self.pasting.pop_front() else {
            return;
        };
        let ClipboardText {
            text,
            whole_lines: lines,
        } = match pasted {
            Ok(Some(clip)) => clip,
            Ok(None) => return,
            Err(error) => {
                let error = Phrase::Clipboard(&error).to_string();

                return cx.send(StatusMsg::Fail(error));
            }
        };
        let path = &spot.path;
        let here = typed(&cx.views()).filter(|typed| typed.path == path);
        let here = here.and_then(|_| self.spot(path));
        if here.as_ref() != Some(&spot) || Self::held(path, cx) {
            return cx.refuse(Label::PasteDropped);
        }
        let command = match spot.selection.is_none() && lines {
            true => Command::InsertLine(text),
            false => Command::Insert(text),
        };
        self.typed(path, command, Follow::Reveal, cx);
        // Просьбы, сделанные до этой вставки, - о месте после неё.
        if let Some(after) = self.spot(path) {
            let same = self.pasting.iter_mut().filter(|next| **next == spot);
            same.for_each(|next| *next = after.clone());
        }
    }

    fn spot(&self, path: &PathBuf) -> Option<Spot> {
        let open = self.open.get(path)?;

        Some(Spot::of(path, open.editor()))
    }
}
