//! Маршрутизация к подсказкам языка: в коде, докблоки, хлебные крошки.

use std::{ops::Range, path::PathBuf, sync::Arc};

use lsp_types::{DocumentSymbolResponse, InlayHint};
use pepe_core::Command;

use crate::editor::texts::msg::TextsMsg;
use crate::{
    app::App,
    app::screen,
    editor::texts::msg::ScrollAfter,
    frame::derive,
    lang::{
        hints::crumbs::{path, symbols},
        hints::docs::rendered,
        hints::inlays::{PAGE, inlay},
        hints::msg::HintsMsg,
        nav::msg::NavMsg,
        syntax::Language,
    },
    paint,
};

impl App {
    /// Указатель двинулся или сменились модификаторы: место под ним - переходам (ссылка под
    /// Ctrl, подсказка о переходе), при `hints` - и подсказкам (слово под указателем).
    pub(crate) fn tell_pointer(&mut self, hints: bool) {
        let mouse = &self.parts.mouse;
        let (ctrl, dragging) = (mouse.modifiers().control_key(), mouse.dragging());
        let held = ctrl
            && mouse.hovered_target() == paint::Target::Text
            && !dragging
            && !self.parts.prompt.grepping()
            && !self.parts.chrome.setup_shown();
        let at = (mouse.window().x, mouse.window().y);
        let pointed = self.pointed(mouse.at().y);
        self.send(NavMsg::Pointer { at, pointed, held });
        if !hints {
            return;
        }
        let mouse = &self.parts.mouse;
        // Указатель на карточке подсказки: она остаётся, по её ссылкам можно щёлкнуть.
        let over_card = match mouse.hovered_target() {
            paint::Target::Info => true,
            paint::Target::Link(index) => {
                (self.painter.link(index)).is_some_and(|link| link.doc.is_none())
            }
            _ => false,
        };
        let calm = self.pane_free() && !dragging && !ctrl && !mouse.hovered();
        self.send(HintsMsg::Pointer {
            pointed,
            calm,
            over_card,
        });
    }
}

impl App {
    /// Спрашивает у сервера подсказки видимых строк вкладки `index` с запасом в страницу, если
    /// о них для нынешнего текста ещё не спрошено. Текст, которого сервер ещё не знает,
    /// спрашивается, когда он уйдёт серверу после паузы набора.
    pub(crate) fn ask_inlays(&mut self, index: usize) {
        if !self.parts.config.settings().inlays || index >= self.parts.panes.len() {
            return;
        }
        let Some(language) = crate::frame::derive::language(&self.parts, index) else {
            return;
        };
        let page = (derive::sheet(&self.parts, screen(&self.surface), index))
            .map_or(PAGE, |(area, scale)| {
                area.height / paint::line_height(scale) + 1
            });
        let editor = &self.parts.texts[&self.parts.panes[index]];
        let buffer = editor.buffer();
        let (file, revision) = (buffer.path(), buffer.revision());
        let top = editor.top() as usize;
        let seen = editor.line_at(top)..editor.line_at((top + page).min(editor.rows() - 1)) + 1;
        if self.parts.hints.inlays_covered(file, revision, &seen)
            || !self.parts.lsp.inlays_ready(language, file, revision)
        {
            return;
        }
        let lines = seen.start.saturating_sub(page)..(seen.end + page).min(buffer.line_count());
        self.parts
            .hints
            .inlays_asked(file.to_owned(), revision, lines.clone());
        self.parts.lsp.ask_inlays(language, (file, revision), lines);
    }

    /// Подсказки `result` строк `lines` текста `revision` файла `file` от сервера; ответ
    /// о прежнем тексте отбрасывается.
    pub(crate) fn inlays_arrived(
        &mut self,
        (file, revision, lines): (PathBuf, u64, Range<usize>),
        hints: Vec<InlayHint>,
    ) {
        let Some(index) = self.parts.panes.index_of(&file) else {
            return;
        };
        if self.parts.texts[&self.parts.panes[index]]
            .buffer()
            .revision()
            != revision
            || !self.parts.config.settings().inlays
        {
            return;
        }
        let buffer = self.parts.texts[&self.parts.panes[index]].buffer();
        let fresh = (hints.into_iter())
            .filter_map(|hint| inlay(buffer, hint))
            .collect();
        self.parts.hints.inlays_arrived(file, &lines, fresh);
        if self.show_inlays(index) {
            self.redraw();
        }
    }

    /// Подсказки файла вкладки `index` - её редактору, выключенные в настройках - никаких.
    /// Возвращает, сменились ли они у редактора.
    pub(crate) fn show_inlays(&mut self, index: usize) -> bool {
        let path = self.parts.texts[&self.parts.panes[index]].buffer().path();
        let known = (self.parts.hints.known(path)).filter(|_| self.parts.config.settings().inlays);
        let list = known.map(|known| known.inlays.list.clone());

        self.parts.texts.apply(
            self.parts.panes.get(index),
            Command::Inlays(list.unwrap_or_default()),
        )
    }

    /// Подсказки включены или выключены в настройках: известные забываются, видимые строки
    /// спрашиваются заново.
    pub(crate) fn inlays_switched(&mut self) {
        self.parts.hints.forget_inlays();
        for index in 0..self.parts.panes.len() {
            self.show_inlays(index);
        }
        self.redraw();
    }
}

impl App {
    /// Оформляются ли докблоки вкладки `index`: файл чужой библиотеки на языке с докблоками.
    pub(crate) fn documented(&self, index: usize) -> bool {
        let languages = [
            Language::Php,
            Language::JavaScript,
            Language::TypeScript,
            Language::Tsx,
        ];
        let library = pepe_core::is_outside_project(
            self.parts.texts[&self.parts.panes[index]].buffer().path(),
            self.parts.files.tree().root(),
        );

        library
            && (crate::frame::derive::language(&self.parts, index))
                .is_some_and(|language| languages.contains(&language))
    }

    /// Перед кадром: докблоки вкладки `index` найдены по нынешнему тексту, высоты оформленных
    /// посчитаны по ширине области `width`; после открытия оформляются все, кроме блока под
    /// курсором.
    pub(crate) fn lay_docs(&mut self, index: usize, width: usize, scale: f32) {
        if index >= self.parts.panes.len() || !self.documented(index) {
            return;
        }
        let zoom = self.parts.config.settings().code_zoom().to_bits();
        let editor = &self.parts.texts[&self.parts.panes[index]];
        let Some((start, blocks)) =
            self.parts
                .hints
                .lay_docs(editor.buffer(), (width, scale), zoom)
        else {
            return;
        };
        let cursor = editor.cursor().line;
        let mut talls = Vec::new();
        for block in blocks.iter() {
            let open = (block.head + 1..=block.last).contains(&cursor);
            if (start && !open) || rendered(editor, block) {
                let rows = self.painter.doc_rows(editor, block, width, scale);
                let (head, last) = (block.head, block.last);
                talls.push(Command::Tall { head, last, rows });
            }
        }
        for tall in talls {
            self.parts.texts.apply(self.parts.panes.get(index), tall);
        }
    }

    /// Щелчок по докблоку с первой строкой `line` или по его знаку: оформленный блок
    /// показывается исходным текстом, исходный - оформленным.
    pub(crate) fn toggle_doc(&mut self, line: usize) {
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let Some((block, (width, scale))) =
            self.parts.hints.toggle_doc(editor.buffer().path(), line)
        else {
            return;
        };
        let command = match rendered(editor, &block) {
            true => Command::Fold(block.head, block.last),
            false => Command::Tall {
                head: block.head,
                last: block.last,
                rows: self.painter.doc_rows(editor, &block, width, scale),
            },
        };
        self.edit_shown(command, ScrollAfter::Stay);
    }

    /// Есть ли у показанной вкладки докблоки и показаны ли они текстом.
    pub(crate) fn docs_shown_raw(&self) -> Option<bool> {
        let editor = self.parts.texts.shown()?;
        let docs = &self.parts.hints.known(editor.buffer().path())?.docs;

        (self.documented(self.parts.panes.active()) && !docs.blocks.is_empty()).then_some(docs.raw)
    }

    /// Докблоки показанной вкладки - исходным текстом при `raw`, иначе оформленными.
    pub(crate) fn show_docs_raw(&mut self, raw: bool) {
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let Some(blocks) = self.parts.hints.docs_raw(editor.buffer().path(), raw) else {
            return;
        };
        let folds: Vec<Command> = (blocks.iter())
            .filter(|block| raw && rendered(editor, block))
            .map(|block| Command::Fold(block.head, block.last))
            .collect();
        for fold in folds {
            let run = |texts: &mut crate::editor::Texts, fx: &mut _| {
                texts.run(None, fold, ScrollAfter::Stay, None, fx);
            };
            self.within(|parts| &mut parts.texts, run);
        }
        self.redraw();
    }
}

impl App {
    /// Ответ сервера о структуре файла `file` с номером текста `revision`; ответ о тексте,
    /// который с тех пор правили, отбрасывается: о новом спросят после паузы набора.
    pub(crate) fn answered_symbols(
        &mut self,
        file: PathBuf,
        revision: u64,
        result: Option<DocumentSymbolResponse>,
    ) {
        let Some(index) = self.parts.panes.index_of(&file) else {
            return;
        };
        let buffer = self.parts.texts[&self.parts.panes[index]].buffer();
        if buffer.revision() != revision {
            return;
        }
        let types = crate::lang::nav::code_nav::types(result.as_ref());
        let found = symbols(result, buffer);
        self.parts
            .hints
            .outline(file.clone(), (revision, Arc::new(found)));
        self.redraw();
        self.tab_outlined(file, types);
    }

    /// Крошки вкладки `index`: имена частей у её курсора от внешней; `None` - крошек нет.
    pub(crate) fn crumbs(&self, index: usize) -> Option<Vec<String>> {
        if !derive::has_crumbs(&self.parts, index) {
            return None;
        }
        let editor = &self.parts.texts[&self.parts.panes[index]];
        let known = self.parts.hints.symbols(editor.buffer().path());
        let names = known.map_or_else(Vec::new, |(_, symbols)| {
            (path(symbols, editor.cursor()).into_iter())
                .map(|symbol| symbol.name.clone())
                .collect()
        });

        Some(names)
    }

    /// Щелчок по части `part` крошек показанной вкладки: курсор - в её начало.
    pub(crate) fn crumb_clicked(&mut self, part: usize) {
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let start = (self.parts.hints.symbols(editor.buffer().path()))
            .and_then(|(_, symbols)| Some(path(symbols, editor.cursor()).get(part)?.start));
        if let Some(start) = start {
            let select = TextsMsg::select(editor, start, None, self.records());
            self.acted();
            self.send(select);
        }
    }
}
