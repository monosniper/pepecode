//! Маршрутизация к подсказкам языка: у слова под указателем, параметров, в коде, докблоки,
//! хлебные крошки.

use std::{ops::Range, path::PathBuf, sync::Arc, time::Instant};

use lsp_types::{DocumentSymbolResponse, Hover, InlayHint, SignatureHelp};
use pepe_core::{Command, Cursor};

use crate::{
    app::{App, Event, LangEvent},
    editor::commands::ScrollAfter,
    lang::{
        crumbs::{path, symbols},
        docs::rendered,
        hover::{Info, WordSpan, lines, markdown},
        inlays::{PAGE, inlay},
        signature::{Call, Tip},
        syntax::Language,
    },
    lsp::language_servers::{Kind, Question},
    paint,
};

impl App {
    /// Слово под указателем в показанном тексте; за концом строки указатель не над словом.
    pub(crate) fn word_under(&self) -> Option<WordSpan> {
        let editor = self.parts.texts.at(self.parts.panes.shown())?;
        let cursor = self.pointed(self.parts.mouse.at().y)?;
        let (start, end) = editor.buffer().word_at(cursor.line, cursor.column)?;

        Some((cursor.line, start, end))
    }

    /// Указатель двинулся: если он встал на другое слово, прежняя подсказка гаснет, а о новом
    /// слове спросят, когда указатель на нём постоит.
    pub(crate) fn pointer_moved(&mut self) {
        // Указатель на карточке подсказки: она остаётся, по её ссылкам можно щёлкнуть.
        let over = match self.parts.mouse.hovered_target() {
            paint::Target::Info => true,
            paint::Target::Link(index) => {
                (self.painter.link(index)).is_some_and(|link| link.doc.is_none())
            }
            _ => false,
        };
        if self.parts.lang.hint_info().is_some() && over {
            return;
        }
        let calm = self.pane_free()
            && !self.parts.mouse.dragging()
            && !self.parts.mouse.modifiers().control_key()
            && !self.parts.mouse.hovered();
        let text = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .is_some_and(|editor| editor.buffer().is_supported());
        let word = self.word_under().filter(|_| calm && text);
        // Наступит срок - о слове спросит цикл событий.
        if self.parts.lang.hover_moved(word, Instant::now()) {
            self.redraw();
        }
    }

    /// Ответ сервера о слове `word` файла `file` в состоянии текста `revision`: строки
    /// подсказки готовятся в фоновом потоке. Ответ о другом тексте отбрасывается.
    pub(crate) fn answered_info(
        &mut self,
        (file, revision, word): (PathBuf, u64, WordSpan),
        hover: Option<Hover>,
    ) {
        let shown = (self.parts.texts.at(self.parts.panes.shown())).map(|editor| editor.buffer());
        if shown.is_none_or(|buffer| buffer.path() != file || buffer.revision() != revision) {
            return;
        }
        let Some(text) = hover.map(|hover| markdown(hover.contents)) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        let (proxy, id) = (self.proxy.clone(), self.parts.lang.hover_request());
        let language = Language::of(&file);
        proxy.spawn(move || {
            let lines = lines(&text, language).into();
            let info = Info { file, word, lines };
            Event::Lang(LangEvent::HoverReady(id, info))
        });
    }

    /// Гасит подсказку: нажата клавиша или текст сдвинулся под указателем.
    pub(crate) fn hide_info(&mut self) {
        if self.parts.lang.hide_hover() {
            self.redraw();
        }
    }
}

impl App {
    /// Набран текст `typed`: знак вызова сервера спрашивает параметры (видимая подсказка
    /// следует за правкой и так, `signature_moved`).
    pub(crate) fn signature_typed(&mut self, typed: &str) {
        let Some(last) = typed.chars().last() else {
            return;
        };
        let language = self.language(self.parts.panes.active());
        let triggered =
            language.is_some_and(|language| self.parts.lsp.triggers_signature(language, last));
        if triggered {
            self.ask_signature(Call::Typed(last));
        }
    }

    /// Курсор или текст показанной вкладки сдвинулись: видимая подсказка спрашивается заново
    /// (сервер скажет, что вызова больше нет, и она погаснет).
    pub(crate) fn signature_moved(&mut self) {
        if self.parts.lang.signature_shown() {
            self.ask_signature(Call::Moved);
        }
    }

    /// Спрашивает у сервера параметры вызова у курсора показанной вкладки; прежний вопрос
    /// отменяется.
    pub(crate) fn ask_signature(&mut self, call: Call) {
        let index = self.parts.panes.active();
        let Some(editor) = self
            .parts
            .texts
            .at(self.parts.panes.get(index))
            .filter(|editor| editor.selection().is_none() && editor.buffer().is_supported())
        else {
            return self.hide_signature();
        };
        let Some(language) = self.language(index) else {
            return self.hide_signature();
        };
        let question = Question::at(editor, language, Kind::Signature(call), editor.cursor());
        if !self.parts.lsp.put(question, editor.buffer(), false) {
            self.hide_signature();
        }
    }

    /// Ответ о параметрах у места `at` файла `file` с номером текста `revision`: о нынешнем
    /// месте показанной вкладки - подсказка, без вызова - подсказка гаснет.
    pub(crate) fn answered_signature(
        &mut self,
        (file, revision, at): (PathBuf, u64, Cursor),
        result: Option<SignatureHelp>,
    ) {
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        let buffer = editor.buffer();
        if buffer.path() != file || buffer.revision() != revision || editor.cursor() != at {
            return;
        }
        self.parts.lang.show_signature(file, at, result);
        self.redraw();
    }

    /// Подсказка параметров показанной вкладки для кадра: подпись, текущий параметр, номер
    /// перегрузки и точка места, о котором ответ.
    pub(crate) fn signature_at(&mut self) -> Option<Tip> {
        let file = self
            .parts
            .texts
            .at(self.parts.panes.shown())?
            .buffer()
            .path();
        let (label, active, hint, at) = self.parts.lang.signature_tip(file)?;

        Some((label, active, hint, self.spot(at)?))
    }

    /// Подсказка параметров гаснет.
    pub(crate) fn hide_signature(&mut self) {
        if self.parts.lang.hide_signature() {
            self.redraw();
        }
    }

    /// Видна подсказка параметров.
    pub(crate) fn signature_shown(&self) -> bool {
        self.parts.lang.signature_shown()
    }

    /// Видна подсказка с несколькими перегрузками: стрелки вверх и вниз выбирают перегрузку.
    pub(crate) fn overloads_shown(&self) -> bool {
        self.parts.lang.overloads_shown()
    }

    /// Выбирает перегрузку видимой подсказки на `step` дальше по кругу.
    pub(crate) fn turn_signature(&mut self, step: isize) {
        if self.parts.lang.turn_signature(step) {
            self.redraw();
        }
    }
}

impl App {
    /// Спрашивает у сервера подсказки видимых строк вкладки `index` с запасом в страницу, если
    /// о них для нынешнего текста ещё не спрошено. Текст, которого сервер ещё не знает,
    /// спрашивается, когда он уйдёт серверу после паузы набора.
    pub(crate) fn ask_inlays(&mut self, index: usize) {
        if !self.parts.chrome.settings().inlays || index >= self.parts.panes.len() {
            return;
        }
        let Some(language) = self.language(index) else {
            return;
        };
        let page = (self.sheet(index)).map_or(PAGE, |(area, scale)| {
            area.height / paint::line_height(scale) + 1
        });
        let editor = &self.parts.texts[&self.parts.panes[index]];
        let buffer = editor.buffer();
        let (file, revision) = (buffer.path(), buffer.revision());
        let top = editor.top() as usize;
        let seen = editor.line_at(top)..editor.line_at((top + page).min(editor.rows() - 1)) + 1;
        if self.parts.lang.inlays_covered(file, revision, &seen)
            || !self.parts.lsp.inlays_ready(language, file, revision)
        {
            return;
        }
        let lines = seen.start.saturating_sub(page)..(seen.end + page).min(buffer.line_count());
        self.parts
            .lang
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
            || !self.parts.chrome.settings().inlays
        {
            return;
        }
        // Отметки строк догоняют нынешний текст: новые подсказки - о нём.
        self.follow_text(index);
        let buffer = self.parts.texts[&self.parts.panes[index]].buffer();
        let fresh = (hints.into_iter())
            .filter_map(|hint| inlay(buffer, hint))
            .collect();
        self.parts.lang.inlays_arrived(file, &lines, fresh);
        if self.show_inlays(index) {
            self.redraw();
        }
    }

    /// Подсказки файла вкладки `index` - её редактору, выключенные в настройках - никаких.
    /// Возвращает, сменились ли они у редактора.
    pub(crate) fn show_inlays(&mut self, index: usize) -> bool {
        let path = self.parts.texts[&self.parts.panes[index]].buffer().path();
        let known =
            (self.parts.lang.text_facts(path)).filter(|_| self.parts.chrome.settings().inlays);
        let list = known.map(|known| known.inlays.list.clone());

        self.parts.texts.apply(
            self.parts.panes.get(index),
            Command::Inlays(list.unwrap_or_default()),
        )
    }

    /// Подсказки включены или выключены в настройках: известные забываются, видимые строки
    /// спрашиваются заново.
    pub(crate) fn inlays_switched(&mut self) {
        self.parts.lang.forget_inlays();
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

        library && (self.language(index)).is_some_and(|language| languages.contains(&language))
    }

    /// Перед кадром: докблоки вкладки `index` найдены по нынешнему тексту, высоты оформленных
    /// посчитаны по ширине области `width`; после открытия оформляются все, кроме блока под
    /// курсором.
    pub(crate) fn lay_docs(&mut self, index: usize, width: usize, scale: f32) {
        if index >= self.parts.panes.len() || !self.documented(index) {
            return;
        }
        let zoom = self.parts.chrome.settings().code_zoom().to_bits();
        let editor = &self.parts.texts[&self.parts.panes[index]];
        let Some((start, blocks)) = self
            .parts
            .lang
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
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        let Some((block, (width, scale))) =
            self.parts.lang.toggle_doc(editor.buffer().path(), line)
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
        self.apply_silently(command, ScrollAfter::Stay);
    }

    /// Есть ли у показанной вкладки докблоки и показаны ли они текстом.
    pub(crate) fn docs_shown_raw(&self) -> Option<bool> {
        let editor = self.parts.texts.at(self.parts.panes.shown())?;
        let docs = &self.parts.lang.text_facts(editor.buffer().path())?.docs;

        (self.documented(self.parts.panes.active()) && !docs.blocks.is_empty()).then_some(docs.raw)
    }

    /// Докблоки показанной вкладки - исходным текстом при `raw`, иначе оформленными.
    pub(crate) fn show_docs_raw(&mut self, raw: bool) {
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        let Some(blocks) = self.parts.lang.docs_raw(editor.buffer().path(), raw) else {
            return;
        };
        let folds: Vec<Command> = (blocks.iter())
            .filter(|block| raw && rendered(editor, block))
            .map(|block| Command::Fold(block.head, block.last))
            .collect();
        for fold in folds {
            self.parts.texts.apply(self.parts.panes.shown(), fold);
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
        let types = crate::lang::code_nav::types(result.as_ref());
        let found = symbols(result, buffer);
        self.parts
            .lang
            .outline(file.clone(), (revision, Arc::new(found)));
        self.redraw();
        self.tab_outlined(file, types);
    }

    /// У вкладки `index` хлебные крошки: текст, а готовый сервер его языка отдаёт структуру.
    pub(crate) fn has_crumbs(&self, index: usize) -> bool {
        let Some(editor) = self.parts.texts.at(self.parts.panes.get(index)) else {
            return false;
        };
        let language = self.language(index);

        editor.buffer().is_supported()
            && language.is_some_and(|language| self.parts.lsp.provides_symbols(language))
    }

    /// Крошки вкладки `index`: имена частей у её курсора от внешней; `None` - крошек нет.
    pub(crate) fn crumbs(&self, index: usize) -> Option<Vec<String>> {
        if !self.has_crumbs(index) {
            return None;
        }
        let editor = &self.parts.texts[&self.parts.panes[index]];
        let known = self.parts.lang.symbols(editor.buffer().path());
        let names = known.map_or_else(Vec::new, |(_, symbols)| {
            (path(symbols, editor.cursor()).into_iter())
                .map(|symbol| symbol.name.clone())
                .collect()
        });

        Some(names)
    }

    /// Щелчок по части `part` крошек показанной вкладки: курсор - в её начало.
    pub(crate) fn crumb_clicked(&mut self, part: usize) {
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        let start = (self.parts.lang.symbols(editor.buffer().path()))
            .and_then(|(_, symbols)| Some(path(symbols, editor.cursor()).get(part)?.start));
        if let Some(start) = start {
            self.reach(start, None, true);
        }
    }
}
