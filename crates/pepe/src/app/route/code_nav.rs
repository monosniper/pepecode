//! Маршрутизация к переходам по коду: определения, ссылки, места, иерархия типов.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

use pepe_core::Cursor;
use serde_json::Value;

use crate::editor::texts::msg::{Aim, How, TextsMsg};
use crate::{
    app::App,
    app::screen,
    frame::derive,
    lang::{
        nav::code_nav::marks::MethodMark,
        nav::code_nav::{
            JITTER, LinkTarget, NOTHING, NavHint, TOLD, constructs,
            hierarchy::{Step, Type},
            is_own_definition,
            links::link_at,
            namespace_at, namespace_dir, own_places,
        },
        syntax::Language,
    },
    lsp::language_servers::{Kind, PendingRequest, Places, Question, Spot},
    text::{Phrase, Text, t},
};

impl App {
    /// Короткая подсказка о переходе у курсора показанной вкладки (у места Ctrl+щелчка курсор
    /// уже там); гаснет сама через `TOLD`, от движения указателя, нажатия или колеса.
    pub(crate) fn nav_tip(&mut self, text: impl Into<Cow<'static, str>>) {
        self.parts.nav.tell_nav(NavHint {
            text: text.into(),
            until: std::time::Instant::now() + TOLD,
            from: self.parts.mouse.window(),
        });
        self.redraw();
    }

    /// Подсказка о переходе гаснет.
    pub(crate) fn hide_nav_hint(&mut self) {
        if self.parts.nav.hide_nav_hint() {
            self.redraw();
        }
    }

    /// Указатель сдвинулся: подсказка о переходе гаснет, если он ушёл от места, где она
    /// появилась, дальше дрожания руки.
    pub(crate) fn hide_nav_hint_if_moved(&mut self) {
        let at = self.parts.mouse.window();
        let moved = (self.parts.nav.nav_hint())
            .is_some_and(|told| (told.from.x - at.x).hypot(told.from.y - at.y) > JITTER);
        if moved {
            self.hide_nav_hint();
        }
    }

    /// Подсказка о переходе для кадра: текст и место у курсора показанной вкладки.
    pub(crate) fn told_at(&mut self) -> Option<(Cow<'static, str>, (f64, f64))> {
        let text = self.parts.nav.nav_hint()?.text.clone();
        let cursor = self.parts.texts.shown()?.cursor();

        Some((
            text,
            crate::frame::derive::spot(
                &self.parts,
                crate::app::screen(&self.surface),
                &mut self.painter,
                cursor,
            )?,
        ))
    }

    pub(crate) fn define(&mut self, method: Places, at: Spot) {
        if let Some(cursor) = self.parts.texts.shown().map(pepe_core::Editor::cursor) {
            self.define_at(method, at, cursor);
        }
    }

    /// Спрашивает у языкового сервера места определения, реализации или использования того,
    /// что стоит в месте `from` показанного файла; курсор остаётся на своём месте.
    pub(crate) fn define_at(&mut self, method: Places, at: Spot, from: Cursor) {
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let language = crate::frame::derive::language(&self.parts, self.parts.panes.active())
            .filter(|_| editor.buffer().is_supported());
        let Some(language) = language else {
            let why = t(Text::NoLanguageForFile);

            return self.show_notice(Phrase::ServerNotAsked(&why).to_string());
        };
        self.parts.lsp.allow_start(language.module());
        let command = match self.parts.lsp.server_command(language.module()) {
            Some(command) if command.is_empty() => {
                return self.show_notice(Phrase::NoServerFor(&language.id()).to_string());
            }
            Some(command) => command.clone(),
            None => {
                // Сервер ещё находится или ставится: вопрос запоминается и задаётся сам, когда
                // сервер будет готов. Подпись о подготовке уже в строке статуса.
                let buffer = editor.buffer();
                let file = (buffer.path().to_owned(), buffer.revision());
                self.parts.lsp.defer_places((method, at, from, file));

                return self.prepare_server(language);
            }
        };
        let question = Question::at(editor, language, Kind::Places(method, at, from), from);
        // Сервер, который остановился, запускается заново.
        self.serve(&command, language.module());
        // Прежний вопрос о местах, какому бы серверу он ни был задан, отменяется; остальные
        // ожидаемые ответы (токены, интерфейсы, подсказки) остаются.
        self.parts
            .lsp
            .cancel(|asked| matches!(asked, PendingRequest::Places(..)));
        self.parts.lsp.want(&command, question);
        self.rest();
    }

    /// Спрашивает у языкового сервера подсказку о месте `cursor` показанного файла
    /// (`textDocument/hover`); ответ приходит событием `Reply`. Сервер, который не готов или
    /// ещё сканирует проект, не спрашивается.
    pub(crate) fn ask_info(&mut self, word: crate::lang::hints::hover::WordSpan) {
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let Some(language) = crate::frame::derive::language(&self.parts, self.parts.panes.active())
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let cursor = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Info(word), cursor);
        self.parts.lsp.put(question, editor.buffer(), true);
    }

    /// Спрашивает у языкового сервера варианты дополнения в месте курсора; ответ приходит
    /// событием `Reply`. Прежний вопрос о дополнении забывается. `false` - сервер не готов
    /// ответить: не запущен или не начал работу. Индексация вопросу не мешает: PHPantom
    /// отвечает и во время полной индексации проекта, а она идёт минутами.
    pub(crate) fn ask_completion(&mut self) -> bool {
        let Some(editor) = self.parts.texts.shown() else {
            return false;
        };
        let Some(language) = crate::frame::derive::language(&self.parts, self.parts.panes.active())
        else {
            return false;
        };
        let question = Question::at(editor, language, Kind::Complete, editor.cursor());

        self.parts.lsp.put(question, editor.buffer(), false)
    }

    /// Ответ о слове под указателем при зажатом Ctrl: `found` - определение есть. Слово
    /// становится ссылкой, если указатель с него не ушёл, а текст с тех пор не правили.
    pub(crate) fn answered_hover(
        &mut self,
        file: PathBuf,
        revision: u64,
        word: (usize, usize, usize),
        found: bool,
    ) {
        let editor = self.parts.texts.shown();
        let same = editor.is_some_and(|editor| {
            editor.buffer().path() == file && editor.buffer().revision() == revision
        });
        // Ответ о слове, с которого указатель уже ушёл, не нужен.
        let held = self.parts.mouse.modifiers().control_key();
        self.parts
            .nav
            .ctrl_answered((file, word), found && same, held);
        self.update_cursor_icon();
        self.redraw();
    }

    /// Ответ на вопрос `question` о местах определения, реализации или использования места
    /// `from` файла `file` с номером текста `revision`, список - у точки `at`. Ответ о файле,
    /// с которого ушли или который правили, отбрасывается; второй ответ на тот же вопрос
    /// только обновляет открытый им список.
    pub(crate) fn answered_places(
        &mut self,
        (file, revision, question): (PathBuf, u64, u64),
        (method, at, from): (Places, Spot, Cursor),
        answer: Result<Vec<(PathBuf, usize, usize)>, String>,
    ) {
        self.rest();
        let editor = self.parts.texts.shown();
        if editor.is_none_or(|editor| {
            editor.buffer().path() != file || editor.buffer().revision() != revision
        }) {
            return;
        }
        let again = self.parts.nav.places_answered(question);
        let mut places = match answer {
            Ok(places) => places,
            Err(failure) => return self.fail(failure),
        };
        // Для имени после `new` сервер называет и класс, и его конструктор: редактор идёт
        // к классу, он в ответе первый.
        if self
            .parts
            .texts
            .shown()
            .is_some_and(|editor| constructs(editor, from))
        {
            places.truncate(1);
        }
        let (places, hidden) = match method {
            Places::Implementation => own_places(places, &file, self.parts.files.tree().root()),
            _ => (places, 0),
        };
        let cursor = |(file, line, column)| (file, Cursor { line, column });
        if again {
            return self.refresh_places(places.into_iter().map(cursor).collect(), question);
        }
        if places.is_empty() && hidden > 0 {
            return self.nav_tip(Phrase::OnlyInLibraries(hidden).to_string());
        }
        match is_own_definition(&places, (&file, from.line), method) {
            true => self.define_at(Places::References, at, from),
            false => self.show_places(places, (method, at, from), question),
        }
    }

    /// Места `places` ответа на вопрос `question`: ни одного - подсказка, одно - переход,
    /// несколько - список у точки `at`.
    fn show_places(
        &mut self,
        places: Vec<(PathBuf, usize, usize)>,
        (method, at, from): (Places, Spot, Cursor),
        question: u64,
    ) {
        match places.as_slice() {
            [] => self.nav_tip(NOTHING),
            [(file, line, column)] => {
                let place = Cursor {
                    line: *line,
                    column: *column,
                };
                self.acted();
                let how = How::jump(self.records(), false);
                let (path, at) = (file.clone(), Some(Aim::center(place, true)));
                self.send(TextsMsg::Open { path, at, how });
            }
            _ => {
                let cursor = |(file, line, column)| (file, Cursor { line, column });
                let places = places.into_iter().map(cursor).collect();
                let name = self.word_at(from);
                self.choose_place(places, (method, name, question), at);
            }
        }
        self.redraw();
    }
}

impl App {
    /// Слово в месте `cursor` показанной вкладки: имя, о местах которого спрашивали.
    pub(crate) fn word_at(&self, cursor: Cursor) -> String {
        let Some(editor) = self.parts.texts.shown() else {
            return String::new();
        };
        let buffer = editor.buffer();
        let word = (buffer.word_at(cursor.line, cursor.column))
            .or_else(|| buffer.word_at(cursor.line, cursor.column.checked_sub(1)?));
        match word {
            Some((from, to)) => buffer.line(cursor.line, from..to).into_owned(),
            None => String::new(),
        }
    }
}

impl App {
    /// Щелчок по знаку у метода: одно место - переход к нему, несколько - список мест у точки
    /// `at`. Места - из ответов сервера, в единицах UTF-16.
    pub(crate) fn go_to_marked(&mut self, mark: MethodMark, at: Option<(f64, f64)>) {
        match mark.targets.as_slice() {
            [] => {}
            [(file, place)] => {
                self.acted();
                let how = How::jump(self.records(), false);
                let (path, at) = (file.clone(), Some(Aim::center(*place, true)));
                self.send(TextsMsg::Open { path, at, how });
            }
            _ => {
                let method = match mark.up {
                    true => Places::Definition,
                    false => Places::Implementation,
                };
                // Список не обновляется ответом сервера: номера вопроса у него нет.
                self.choose_place(mark.targets, (method, mark.name, u64::MAX), at);
            }
        }
    }
}

impl App {
    /// Спрашивает у языкового сервера место определения, реализации или использования того,
    /// что стоит под курсором; ответ приходит событием `Reply`. Новый вопрос отменяет прежний,
    /// на который ответа ещё нет. Список нескольких мест встаёт у точки `at`, без неё - у курсора.
    /// Ctrl+B и Ctrl+щелчок: ссылка под курсором открывается браузером, иначе - переход
    /// к определению.
    /// Часть пространства имён PHP под курсором открывает в дереве свой каталог.
    pub(crate) fn follow_link(&mut self) {
        let Some(editor) = self.parts.texts.shown() else {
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
        match namespace_dir(self.parts.files.tree().root(), file, &namespace) {
            Some(dir) => self.show_in_tree(dir),
            None => self.nav_tip(NOTHING),
        }
    }

    /// Ctrl зажат, указатель двинулся или клавиша сменилась: слово под указателем проверяется
    /// у языкового сервера, и если у него есть определение, рисуется ссылкой.
    pub(crate) fn point_link(&mut self) {
        let held = self.parts.mouse.modifiers().control_key()
            && self.parts.mouse.hovered_target() == crate::paint::Target::Text
            && !self.parts.mouse.dragging()
            && !self.parts.prompt.grepping();
        let held = held && !self.parts.chrome.setup_shown();
        // Ссылка в тексте важнее перехода к определению: её место - на строке под указателем.
        if !self.point_url(held) {
            self.point_word(held);
        }
    }

    /// Ссылка под указателем с Ctrl (`held`) подчёркивается; `true` - ссылка есть.
    fn point_url(&mut self, held: bool) -> bool {
        let editor = self.parts.texts.shown().filter(|_| held);
        let url = editor.and_then(|editor| {
            let cursor = self.pointed(self.parts.mouse.at().y)?;
            let ((start, end), address) = link_at(editor, cursor)?;

            Some((
                (editor.buffer().path().to_owned(), (cursor.line, start, end)),
                address,
            ))
        });
        if let Some((place, address)) = url {
            self.parts
                .lsp
                .cancel(|asked| matches!(asked, PendingRequest::Target(..)));
            if self.parts.nav.point_url(place, address) {
                self.update_cursor_icon();
                self.redraw();
            }
            return true;
        }
        if self.parts.nav.drop_url() {
            self.update_cursor_icon();
            self.redraw();
        }

        false
    }

    /// Слово под указателем с Ctrl (`held`) проверяется у сервера: есть определение - ссылка.
    fn point_word(&mut self, held: bool) {
        let editor = self.parts.texts.shown().filter(|_| held);
        let word = editor.and_then(|editor| {
            let cursor = self.pointed(self.parts.mouse.at().y)?;
            let (start, end) = editor.buffer().word_at(cursor.line, cursor.column)?;

            Some((cursor.line, start, end))
        });
        let Some(dropped) = self.parts.nav.point_word(word.map(|word| (word.0, word.1))) else {
            return;
        };
        if dropped {
            self.update_cursor_icon();
            self.redraw();
        }
        let (Some(word), Some(editor)) = (word, self.parts.texts.shown()) else {
            return;
        };
        let Some(language) = crate::frame::derive::language(&self.parts, self.parts.panes.active())
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let at = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Target(word), at);
        self.parts
            .lsp
            .cancel(|asked| matches!(asked, PendingRequest::Target(..)));
        // Сервер, который не запущен, не готов или индексирует проект, о слове не спрашивается.
        self.parts.lsp.put(question, editor.buffer(), true);
    }

    /// Щелчок по ссылке кадра с номером `index` (описания подсказки о слове или оформленного
    /// докблока): адрес открывается браузером, имя кода из докблока ведёт к определению общим
    /// переходом; блок остаётся оформленным.
    pub(crate) fn open_link(&mut self, index: usize) {
        match self.link_goal(index) {
            Some(LinkTarget::Page(url)) => self.open_url(&url),
            Some(LinkTarget::Code(from)) => {
                let scale = derive::sheet(
                    &self.parts,
                    screen(&self.surface),
                    self.parts.panes.active(),
                )
                .map_or(1.0, |(_, scale)| scale);
                let spot = (
                    self.parts.mouse.at().x,
                    self.parts.mouse.at().y + crate::paint::line_height(scale) as f64 / 2.0,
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
        let from = self.parts.texts.shown().and_then(|editor| {
            let buffer = editor.buffer();
            let docs = &self.parts.hints.known(buffer.path())?.docs;
            let block = docs.blocks.iter().find(|block| block.head == head)?;
            let lines = (head..=block.last).map(|line| buffer.line(line, 0..buffer.line_len(line)));
            let (line, column) = crate::lang::hints::docblock::reference_at(lines, &link.url)?;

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

impl App {
    /// Ответ `result` сервера на вопрос `step` об иерархии; ошибка - пустой ответ. Знаки всех
    /// вкладок пересчитываются, недостающее спрашивается.
    pub(crate) fn answered_hierarchy(&mut self, step: Step, result: Value) {
        self.parts.nav.hierarchy_answered(step, result);
        self.resolve_tabs();
    }

    /// Структура текста вкладки `file` от сервера: о родителях и наследниках её классов
    /// спрашивается заново.
    pub(crate) fn tab_outlined(&mut self, file: PathBuf, found: Vec<Type>) {
        self.parts.nav.outlined(file.clone(), found);
        self.resolve(&file);
    }

    /// Пересчитывает знаки у методов вкладки `path` по тому, что известно об иерархии, и
    /// спрашивает готовый сервер о недостающем.
    pub(crate) fn resolve(&mut self, path: &Path) {
        let Some(index) = self.parts.panes.index_of(path) else {
            return;
        };
        let root = self.parts.files.tree().root().to_owned();
        let steps = self.parts.nav.raise(path, &root);
        self.redraw();
        let Some(language) = crate::frame::derive::language(&self.parts, index) else {
            return;
        };
        if !self.parts.texts[&self.parts.panes[index]]
            .buffer()
            .is_supported()
        {
            return;
        }
        if self.parts.lsp.hierarchy_ready(language) {
            let asks = self.parts.nav.ask_hierarchy(steps);
            self.parts.lsp.ask_hierarchy(language, asks);
        }
    }

    /// Знаки у методов всех вкладок пересчитываются.
    pub(crate) fn resolve_tabs(&mut self) {
        let open = self.parts.panes.tabs().to_vec();
        open.iter().for_each(|path| self.resolve(path));
    }

    /// Файлы `paths` изменились на диске: их типы и вся иерархия забываются, вкладки
    /// спрашивают заново. Типы вкладок - из их текста, о нём спросят после перечитывания.
    pub(crate) fn forget_hierarchy<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        if self.parts.nav.forget_hierarchy(paths, &self.parts.texts) {
            self.resolve_tabs();
        }
    }
}
