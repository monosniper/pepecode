//! Подсказки в коде от языкового сервера (`textDocument/inlayHint`): вопрос о видимых строках
//! с запасом в страницу, ответ на него, подсказки у редактора вкладки и их выключение.

use std::{ops::Range, path::PathBuf};

use lsp_types::{
    InlayHint, InlayHintLabel, InlayHintParams, Position, TextDocumentIdentifier,
    WorkDoneProgressParams, request::InlayHintRequest,
};
use pepe_core::{Command, Cursor, Inlay};

use crate::{app::App, lsp, lsp::language_servers::PendingRequest, paint};

/// Строк на страницу без окна.
const PAGE: usize = 50;

/// Подсказки текста файла и о каких строках какого текста спрошено.
#[derive(Default)]
pub(crate) struct Inlays {
    /// Подсказки по порядку мест.
    pub(crate) list: Vec<Inlay>,
    /// Номер текста и строки последнего вопроса.
    asked: Option<(u64, Range<usize>)>,
}

impl App {
    /// Спрашивает у сервера подсказки видимых строк вкладки `index` с запасом в страницу, если
    /// о них для нынешнего текста ещё не спрошено. Текст, которого сервер ещё не знает,
    /// спрашивается, когда он уйдёт серверу после паузы набора.
    pub(crate) fn ask_inlays(&mut self, index: usize) {
        if !self.chrome.settings().inlays || index >= self.tabs.len() {
            return;
        }
        let Some(language) = self.language(index) else {
            return;
        };
        let page = (self.sheet(index)).map_or(PAGE, |(area, scale)| {
            area.height / paint::line_height(scale) + 1
        });
        let editor = &self.tabs[index];
        let buffer = editor.buffer();
        let (file, revision) = (buffer.path(), buffer.revision());
        let top = editor.top() as usize;
        let seen = editor.line_at(top)..editor.line_at((top + page).min(editor.rows() - 1)) + 1;
        let known = self.lang.text_facts.entry(file.to_owned()).or_default();
        let covered = (known.inlays.asked.as_ref()).is_some_and(|(at, lines)| {
            *at == revision && lines.start <= seen.start && seen.end <= lines.end
        });
        let service = self.lsp.ready(language, false);
        let Some(service) = service.filter(|service| service.abilities.inlays && !covered) else {
            return;
        };
        if service.opened.get(file).map(|&(known, _)| known) != Some(revision) {
            return;
        }
        let lines = seen.start.saturating_sub(page)..(seen.end + page).min(buffer.line_count());
        known.inlays.asked = Some((revision, lines.clone()));
        service.cancel(|asked| matches!(asked, PendingRequest::Inlays(known, ..) if known == file));
        let edge = |line: usize| Position::new(line as u32, 0);
        let params = InlayHintParams {
            work_done_progress_params: WorkDoneProgressParams::default(),
            text_document: TextDocumentIdentifier::new(lsp::uri(file)),
            range: lsp_types::Range::new(edge(lines.start), edge(lines.end)),
        };
        let id = service.server.request::<InlayHintRequest>(params);
        (service.asked).insert(id, PendingRequest::Inlays(file.to_owned(), revision, lines));
    }

    /// Подсказки `result` строк `lines` текста `revision` файла `file` от сервера; ответ
    /// о прежнем тексте отбрасывается.
    pub(crate) fn inlays_arrived(
        &mut self,
        (file, revision, lines): (PathBuf, u64, Range<usize>),
        hints: Vec<InlayHint>,
    ) {
        let Some(index) = self.tabs.index_of(&file) else {
            return;
        };
        if self.tabs[index].buffer().revision() != revision || !self.chrome.settings().inlays {
            return;
        }
        // Отметки строк догоняют нынешний текст: новые подсказки - о нём.
        self.follow_text(index);
        let buffer = self.tabs[index].buffer();
        let fresh = (hints.into_iter()).filter_map(|hint| inlay(buffer, hint));
        let list = &mut self.lang.text_facts.entry(file).or_default().inlays.list;
        list.retain(|inlay| !lines.contains(&inlay.at.line));
        list.extend(fresh.filter(|inlay| lines.contains(&inlay.at.line)));
        list.sort_by_key(|inlay| inlay.at);
        if self.show_inlays(index) {
            self.redraw();
        }
    }

    /// Подсказки файла вкладки `index` - её редактору, выключенные в настройках - никаких.
    /// Возвращает, сменились ли они у редактора.
    pub(crate) fn show_inlays(&mut self, index: usize) -> bool {
        let path = self.tabs[index].buffer().path();
        let known = (self.lang.text_facts(path)).filter(|_| self.chrome.settings().inlays);
        let list = known.map(|known| known.inlays.list.clone());

        self.tabs[index].apply(Command::Inlays(list.unwrap_or_default()))
    }

    /// Подсказки включены или выключены в настройках: известные забываются, видимые строки
    /// спрашиваются заново.
    pub(crate) fn inlays_switched(&mut self) {
        for known in self.lang.text_facts.values_mut() {
            known.inlays = Inlays::default();
        }
        for index in 0..self.tabs.len() {
            self.show_inlays(index);
        }
        self.redraw();
    }
}

/// Подсказка из ответа сервера `hint` о тексте `buffer`: место в единицах UTF-16 становится
/// местом в символах, подпись из частей - одной строкой.
fn inlay(buffer: &pepe_core::Buffer, hint: InlayHint) -> Option<Inlay> {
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
    use crate::{app::tests::with_tab, editor::commands::ScrollAfter};
    use serde_json::{Value, json};

    fn columns(app: &App) -> Vec<usize> {
        let inlays = app.tabs[0].inlays(1);

        inlays.iter().map(|inlay| inlay.at.column).collect()
    }

    #[test]
    fn inlays_follow_edits_until_the_answer_and_go_with_the_setting() {
        let (mut app, _events) = with_tab("inlays.php", "<?php\nf($a, '😀', $b);\n");
        let file = app.tabs[0].buffer().path().to_owned();
        let revision = app.tabs[0].buffer().revision();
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
        assert_eq!(&*app.tabs[0].inlays(1)[2].label, "z:");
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
        let mut settings = app.chrome.settings().clone();
        settings.inlays = false;
        app.apply_settings(settings, Vec::new());
        assert!(columns(&app).is_empty());
        let revision = app.tabs[0].buffer().revision();
        app.inlays_arrived((file, revision, 0..3), answer());
        assert!(columns(&app).is_empty());
    }
}
