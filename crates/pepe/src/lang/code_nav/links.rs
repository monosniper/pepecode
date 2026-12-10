//! Ссылки под указателем с Ctrl: адрес, путь файла или имя кода, переход по ним.

use pepe_core::Cursor;

use super::{LinkTarget, NOTHING, namespace_at, namespace_dir};
use crate::lang::syntax::Language;
use crate::text::Phrase;
use crate::{
    app::App,
    lsp::language_servers::{Kind, PendingRequest, Places, Question, send},
};

impl App {
    /// Спрашивает у языкового сервера место определения, реализации или использования того,
    /// что стоит под курсором; ответ приходит событием `Reply`. Новый вопрос отменяет прежний,
    /// на который ответа ещё нет. Список нескольких мест встаёт у точки `at`, без неё - у курсора.
    /// Ctrl+B и Ctrl+щелчок: ссылка под курсором открывается браузером, иначе - переход
    /// к определению.
    /// Часть пространства имён PHP под курсором открывает в дереве свой каталог.
    pub(crate) fn follow_link(&mut self) {
        let Some(editor) = self.tabs.get(self.tabs.active()) else {
            return;
        };
        let cursor = editor.cursor();
        if let Some((_, address)) = link_at(editor, cursor) {
            return self.open_url(&address);
        }
        let (buffer, file) = (editor.buffer(), editor.buffer().path());
        let namespace = (Language::of(file) == Some(Language::Php))
            .then(|| buffer.line(cursor.line, 0..buffer.line_len(cursor.line)))
            .and_then(|line| namespace_at(&line, cursor.column));
        let Some(namespace) = namespace else {
            return self.define(Places::Definition, None);
        };
        match namespace_dir(self.files.tree().root(), file, &namespace) {
            Some(dir) => self.show_in_tree(dir),
            None => self.nav_tip(NOTHING),
        }
    }

    /// Ctrl зажат, указатель двинулся или клавиша сменилась: слово под указателем проверяется
    /// у языкового сервера, и если у него есть определение, рисуется ссылкой.
    pub(crate) fn point_link(&mut self) {
        let held = self.mouse.modifiers().control_key()
            && self.mouse.hovered_target() == crate::paint::Target::Text
            && !self.mouse.dragging()
            && !self.find.grepping();
        let editor = self
            .tabs
            .get(self.tabs.active())
            .filter(|_| held && !self.chrome.setup_shown());
        // Ссылка в тексте важнее перехода к определению: её место - на строке под указателем.
        let url = editor.and_then(|editor| {
            let cursor = self.pointed(self.mouse.at().y)?;
            let ((start, end), address) = link_at(editor, cursor)?;

            Some((
                (editor.buffer().path().to_owned(), (cursor.line, start, end)),
                address,
            ))
        });
        if let Some((place, address)) = url {
            self.lang.defs.hovering = None;
            self.lsp
                .cancel(|asked| matches!(asked, PendingRequest::Target(..)));
            if self.lang.defs.link.as_ref() != Some(&place) {
                (self.lang.defs.link, self.lang.defs.url) = (Some(place), Some(address));
                self.update_cursor_icon();
                self.redraw();
            }
            return;
        }
        if self.lang.defs.url.take().is_some() {
            self.lang.defs.link = None;
            self.update_cursor_icon();
            self.redraw();
        }
        let editor = self
            .tabs
            .shown()
            .filter(|_| held && !self.chrome.setup_shown());
        let word = editor.and_then(|editor| {
            let cursor = self.pointed(self.mouse.at().y)?;
            let (start, end) = editor.buffer().word_at(cursor.line, cursor.column)?;

            Some((cursor.line, start, end))
        });
        if word.map(|word| (word.0, word.1)) == self.lang.defs.hovering {
            return;
        }
        self.lang.defs.hovering = word.map(|word| (word.0, word.1));
        if self.lang.defs.link.take().is_some() {
            self.update_cursor_icon();
            self.redraw();
        }
        let (Some(word), Some(editor)) = (word, self.tabs.shown()) else {
            return;
        };
        let Some(language) = self
            .language(self.tabs.active())
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let at = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Target(word), at);
        self.lsp
            .cancel(|asked| matches!(asked, PendingRequest::Target(..)));
        // Сервер, который не запущен, не готов или индексирует проект, о слове не спрашивается.
        if let Some(service) = self.lsp.ready(language, true) {
            send(service, question, Some(editor.buffer()));
        }
    }

    /// Щелчок по ссылке кадра с номером `index` (описания подсказки о слове или оформленного
    /// докблока): адрес открывается браузером, имя кода из докблока ведёт к определению общим
    /// переходом; блок остаётся оформленным.
    pub(crate) fn open_link(&mut self, index: usize) {
        match self.link_goal(index) {
            Some(LinkTarget::Page(url)) => self.open_url(&url),
            Some(LinkTarget::Code(from)) => {
                let scale = self.pane_frame().map_or(1.0, |(_, scale)| scale);
                let spot = (
                    self.mouse.at().x,
                    self.mouse.at().y + crate::paint::line_height(scale) as f64 / 2.0,
                );
                self.define_at(Places::Definition, Some(spot), from);
            }
            Some(LinkTarget::Lost) => self.nav_tip(NOTHING),
            None => {}
        }
    }

    /// Куда ведёт ссылка кадра с номером `index`: у имени кода из докблока - место имени в
    /// тексте блока показанной вкладки.
    pub(crate) fn link_goal(&self, index: usize) -> Option<LinkTarget> {
        let link = self.painter.link(index)?;
        let web = ["http://", "https://", "file://"];
        let Some(head) = (link.doc).filter(|_| !web.iter().any(|web| link.url.starts_with(web)))
        else {
            return Some(LinkTarget::Page(link.url.clone()));
        };
        let from = self.tabs.shown().and_then(|editor| {
            let buffer = editor.buffer();
            let docs = &self.lang.text_facts.get(buffer.path())?.docs;
            let block = docs.blocks.iter().find(|block| block.head == head)?;
            let lines = (head..=block.last).map(|line| buffer.line(line, 0..buffer.line_len(line)));
            let (line, column) = crate::lang::docblock::reference_at(lines, &link.url)?;

            Some(Cursor {
                line: head + line,
                column,
            })
        });

        Some(from.map_or(LinkTarget::Lost, LinkTarget::Code))
    }

    /// Ctrl+щелчок по ссылке: она открывается браузером, редактор её не ждёт.
    pub(crate) fn open_url(&mut self, url: &str) {
        match crate::platform::open(std::ffi::OsStr::new(url)) {
            Ok(()) => self.show_notice(Phrase::Opening(&url).to_string()),
            Err(error) => self.fail(error),
        }
    }
}

/// Ссылка в тексте `editor` на месте `cursor`: границы в символах строки и адрес.
pub(super) fn link_at(
    editor: &pepe_core::Editor,
    cursor: Cursor,
) -> Option<((usize, usize), String)> {
    let buffer = editor.buffer();
    let text = buffer.line(cursor.line, 0..buffer.line_len(cursor.line));
    let (start, end) = crate::infra::url::url_at(&text, cursor.column)?;
    let address = text.chars().skip(start).take(end - start).collect();

    Some(((start, end), address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_under_cursor_is_found_for_ctrl_b_and_ctrl_click() {
        let (app, _events) = crate::app::tests::with_tab("a.md", "see https://example.com/x now");
        let at = |column| link_at(&app.tabs[0], Cursor { line: 0, column });
        assert_eq!(
            at(8).map(|(_, address)| address).as_deref(),
            Some("https://example.com/x")
        );
        assert!(at(1).is_none());
    }
}
