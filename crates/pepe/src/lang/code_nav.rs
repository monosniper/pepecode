//! Переходы по коду: вопросы языковому серверу о местах определения, реализации,
//! использования, о слове под указателем и интерфейсах классов, и ответы
//! на них. Сами серверы ведёт `language_servers`.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;

use crate::lang::syntax::Language;
use crate::{
    app::{App, Event},
    lsp::language_servers::{Asked, Kind, Places, Question, Spot, ask, send},
};

/// Ответ перехода, которому некуда вести.
const NOTHING: &str = "ничего не найдено";
/// Сколько держится подсказка о переходе.
const TOLD: std::time::Duration = std::time::Duration::from_millis(1500);
/// На сколько пикселей окна может сдвинуться указатель, не гася подсказку о переходе.
const JITTER: f64 = 4.0;

/// Куда ведёт ссылка кадра: страница браузера, место имени кода в тексте докблока или
/// никуда (имени в тексте блока нет).
#[derive(Debug, PartialEq)]
pub(crate) enum Goal {
    Page(String),
    Code(Cursor),
    Lost,
}

/// Файл интерфейса и объявленные в нём методы.
pub type Parent = (PathBuf, Methods);
/// Методы, объявленные в файле интерфейса: имя, строка и символ имени.
pub type Methods = Arc<Vec<(String, usize, usize)>>;

impl App {
    /// Спрашивает у языкового сервера место определения, реализации или использования того,
    /// что стоит под курсором; ответ приходит событием `Served`. Новый вопрос отменяет прежний,
    /// на который ответа ещё нет. Список нескольких мест встаёт у точки `at`, без неё - у курсора.
    /// Ctrl+B и Ctrl+щелчок: ссылка под курсором открывается браузером, иначе - переход
    /// к определению.
    /// Часть пространства имён PHP под курсором открывает в дереве свой каталог.
    pub(crate) fn follow_link(&mut self) {
        let Some(editor) = self.tabs.get(self.active) else {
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
        match namespace_dir(self.tree.root(), file, &namespace) {
            Some(dir) => self.show_in_tree(dir),
            None => self.nav_tip(NOTHING),
        }
    }

    /// Короткая подсказка о переходе у курсора показанной вкладки (у места Ctrl+щелчка курсор
    /// уже там); гаснет сама через `TOLD`, от движения указателя, нажатия или колеса.
    pub(crate) fn nav_tip(&mut self, text: impl Into<Cow<'static, str>>) {
        self.defs.told = Some(Told {
            text: text.into(),
            until: std::time::Instant::now() + TOLD,
            from: self.mouse.window,
        });
        self.redraw();
    }

    /// Подсказка о переходе гаснет.
    pub(crate) fn hush(&mut self) {
        if self.defs.told.take().is_some() {
            self.redraw();
        }
    }

    /// Указатель сдвинулся: подсказка о переходе гаснет, если он ушёл от места, где она
    /// появилась, дальше дрожания руки.
    pub(crate) fn hush_moved(&mut self) {
        let at = self.mouse.window;
        let moved = (self.defs.told.as_ref())
            .is_some_and(|told| (told.from.x - at.x).hypot(told.from.y - at.y) > JITTER);
        if moved {
            self.hush();
        }
    }

    /// Срок подсказки о переходе: вышедший гасит её, иначе - когда проснуться ради неё.
    pub(crate) fn told_due(&mut self, now: std::time::Instant) -> Option<std::time::Instant> {
        let until = self.defs.told.as_ref()?.until;
        if until > now {
            return Some(until);
        }
        self.hush();

        None
    }

    /// Подсказка о переходе для кадра: текст и место у курсора показанной вкладки.
    pub(crate) fn told_at(&mut self) -> Option<(Cow<'static, str>, (f64, f64))> {
        let text = self.defs.told.as_ref()?.text.clone();
        let cursor = self.shown_tab()?.cursor();

        Some((text, self.spot(cursor)?))
    }

    pub(crate) fn define(&mut self, method: Places, at: Spot) {
        if let Some(cursor) = self.tabs.get(self.active).map(pepe_core::Editor::cursor) {
            self.define_at(method, at, cursor);
        }
    }

    /// Спрашивает у языкового сервера места определения, реализации или использования того,
    /// что стоит в месте `from` показанного файла; курсор остаётся на своём месте.
    pub(crate) fn define_at(&mut self, method: Places, at: Spot, from: Cursor) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let language = self
            .language(self.active)
            .filter(|_| editor.buffer().is_supported());
        let Some(language) = language else {
            let why = "нет включённого модуля языка, файл не текст или больше 1 МБ";

            return self.say(format!("языковой сервер не спрошен: {why}"));
        };
        self.lsp.held.remove(&language.module());
        let command = match self.lsp.provided.get(&language.module()) {
            Some(command) if command.is_empty() => {
                return self.say(format!("у языка {} нет языкового сервера", language.id()));
            }
            Some(command) => command.clone(),
            None => {
                // Сервер ещё находится или ставится: вопрос запоминается и задаётся сам, когда
                // сервер будет готов. Подпись о подготовке уже в строке статуса.
                let buffer = editor.buffer();
                let file = (buffer.path().to_owned(), buffer.revision());
                self.lsp.wish = Some((method, at, from, file));

                return self.warm(language);
            }
        };
        let question = Question::at(editor, language, Kind::Places(method, at, from), from);
        // Сервер, который остановился, запускается заново.
        self.serve(&command, language.module());
        // Прежний вопрос о местах, какому бы серверу он ни был задан, отменяется; остальные
        // ожидаемые ответы (токены, интерфейсы, подсказки) остаются.
        self.cancel(|asked| matches!(asked, Asked::Places(..)));
        for service in self.lsp.services.values_mut() {
            service.wanted = None;
        }
        let Some(service) = self.lsp.services.get_mut(&command) else {
            return;
        };
        service.wanted = Some(question);
        if service.ready {
            ask(service);
        }
        self.rest();
    }

    /// Спрашивает у языкового сервера подсказку о месте `cursor` показанного файла
    /// (`textDocument/hover`); ответ приходит событием `Served`. Сервер, который не готов или
    /// ещё сканирует проект, не спрашивается.
    pub(crate) fn ask_info(&mut self, word: crate::lang::hover::Word) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let Some(language) = self
            .language(self.active)
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let Some(service) = self.lsp.ready(language, true) else {
            return;
        };
        service.cancel(|asked| matches!(asked, Asked::Info(..)));
        let cursor = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Info(word), cursor);
        send(service, question);
    }

    /// Спрашивает у языкового сервера варианты дополнения в месте курсора; ответ приходит
    /// событием `Served`. Прежний вопрос о дополнении забывается. `false` - сервер не готов
    /// ответить: не запущен или не начал работу. Индексация вопросу не мешает: PHPantom
    /// отвечает и во время полной индексации проекта, а она идёт минутами.
    pub(crate) fn ask_completion(&mut self) -> bool {
        let Some(editor) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(language) = self.language(self.active) else {
            return false;
        };
        let Some(service) = self.lsp.ready(language, false) else {
            return false;
        };
        service.cancel(|asked| matches!(asked, Asked::Complete(..)));
        let question = Question::at(editor, language, Kind::Complete, editor.cursor());
        send(service, question);

        true
    }

    /// Ctrl зажат, указатель двинулся или клавиша сменилась: слово под указателем проверяется
    /// у языкового сервера, и если у него есть определение, рисуется ссылкой.
    pub(crate) fn point_link(&mut self) {
        let held = self.mouse.modifiers.control_key()
            && self.mouse.hot == crate::paint::Target::Text
            && !self.mouse.dragging
            && !self.grepping();
        let editor = self
            .tabs
            .get(self.active)
            .filter(|_| held && self.setup.shown.is_none());
        // Ссылка в тексте важнее перехода к определению: её место - на строке под указателем.
        let url = editor.and_then(|editor| {
            let cursor = self.pointed(self.mouse.at.y)?;
            let ((start, end), address) = link_at(editor, cursor)?;

            Some((
                (editor.buffer().path().to_owned(), (cursor.line, start, end)),
                address,
            ))
        });
        if let Some((place, address)) = url {
            self.defs.hovering = None;
            self.cancel(|asked| matches!(asked, Asked::Target(..)));
            if self.defs.link.as_ref() != Some(&place) {
                (self.defs.link, self.defs.url) = (Some(place), Some(address));
                self.aim();
                self.redraw();
            }
            return;
        }
        if self.defs.url.take().is_some() {
            self.defs.link = None;
            self.aim();
            self.redraw();
        }
        let editor = self
            .shown_tab()
            .filter(|_| held && self.setup.shown.is_none());
        let word = editor.and_then(|editor| {
            let cursor = self.pointed(self.mouse.at.y)?;
            let (start, end) = editor.buffer().word_at(cursor.line, cursor.column)?;

            Some((cursor.line, start, end))
        });
        if word.map(|word| (word.0, word.1)) == self.defs.hovering {
            return;
        }
        self.defs.hovering = word.map(|word| (word.0, word.1));
        if self.defs.link.take().is_some() {
            self.aim();
            self.redraw();
        }
        let (Some(word), Some(editor)) = (word, self.shown_tab()) else {
            return;
        };
        let Some(language) = self
            .language(self.active)
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let at = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Target(word), at);
        self.cancel(|asked| matches!(asked, Asked::Target(..)));
        // Сервер, который не запущен, не готов или индексирует проект, о слове не спрашивается.
        if let Some(service) = self.lsp.ready(language, true) {
            send(service, question);
        }
    }

    /// Щелчок по ссылке кадра с номером `index` (описания подсказки о слове или оформленного
    /// докблока): адрес открывается браузером, имя кода из докблока ведёт к определению общим
    /// переходом; блок остаётся оформленным.
    pub(crate) fn open_link(&mut self, index: usize) {
        match self.link_goal(index) {
            Some(Goal::Page(url)) => self.open_url(&url),
            Some(Goal::Code(from)) => {
                let scale = self.pane_frame().map_or(1.0, |(_, scale)| scale);
                let spot = (
                    self.mouse.at.x,
                    self.mouse.at.y + crate::paint::line_height(scale) as f64 / 2.0,
                );
                self.define_at(Places::Definition, Some(spot), from);
            }
            Some(Goal::Lost) => self.nav_tip(NOTHING),
            None => {}
        }
    }

    /// Куда ведёт ссылка кадра с номером `index`: у имени кода из докблока - место имени в
    /// тексте блока показанной вкладки.
    pub(crate) fn link_goal(&self, index: usize) -> Option<Goal> {
        let link = self.painter.link(index)?;
        let web = ["http://", "https://", "file://"];
        let Some(head) = (link.doc).filter(|_| !web.iter().any(|web| link.url.starts_with(web)))
        else {
            return Some(Goal::Page(link.url.clone()));
        };
        let from = self.shown_tab().and_then(|editor| {
            let buffer = editor.buffer();
            let docs = &self.known.get(buffer.path())?.docs;
            let block = docs.blocks.iter().find(|block| block.head == head)?;
            let lines = (head..=block.last).map(|line| buffer.line(line, 0..buffer.line_len(line)));
            let (line, column) = crate::lang::docblock::reference_at(lines, &link.url)?;

            Some(Cursor {
                line: head + line,
                column,
            })
        });

        Some(from.map_or(Goal::Lost, Goal::Code))
    }

    /// Ctrl+щелчок по ссылке: она открывается браузером, редактор её не ждёт.
    pub(crate) fn open_url(&mut self, url: &str) {
        match crate::platform::open(std::ffi::OsStr::new(url)) {
            Ok(()) => self.say(format!("открываю {url}")),
            Err(error) => self.fail(error),
        }
    }

    /// Узнаёт у языкового сервера, где объявлены интерфейсы, названные классами файла `path`:
    /// по ним у методов, реализующих метод интерфейса, встаёт знак перехода к нему. Об
    /// интерфейсе спрашивается один раз; сервер, который не готов, спросят позже.
    pub(crate) fn resolve(&mut self, path: &Path) {
        self.raise(path);
        let heirs = self.known.get(path).map(|parsed| &parsed.heirs);
        let (Some(index), Some(heirs)) = (self.tab_of(path), heirs) else {
            return;
        };
        let Some(language) = self.language(index) else {
            return;
        };
        let editor = &self.tabs[index];
        let Some(service) = self.lsp.ready(language, true) else {
            return;
        };
        if !editor.buffer().is_supported() {
            return;
        }
        let mut asked = Vec::new();
        for heir in heirs {
            let (line, column, interface) = (
                &heir.interface.line,
                &heir.interface.column,
                &heir.interface_name,
            );
            let key = (path.to_owned(), interface.clone());
            if self.defs.parents.contains_key(&key) || asked.contains(interface) {
                continue;
            }
            asked.push(interface.clone());
            let at = Cursor {
                line: *line,
                column: *column,
            };
            let question = Question::at(editor, language, Kind::Parent(interface.clone()), at);
            send(service, question);
        }
        for interface in asked {
            self.defs.parents.insert((path.to_owned(), interface), None);
        }
    }

    /// Пересчитывает знаки перехода к методу интерфейса у методов файла `path` по тому, что
    /// известно об интерфейсах его классов.
    pub(crate) fn raise(&mut self, path: &Path) {
        let heirs = (self.known.get(path))
            .map(|parsed| parsed.heirs.as_slice())
            .unwrap_or_default();
        let ups = heirs.iter().filter_map(|heir| {
            let (line, method, interface) =
                (&heir.method.line, &heir.method_name, &heir.interface_name);
            let (target, methods) = self
                .defs
                .parents
                .get(&(path.to_owned(), interface.clone()))?
                .as_ref()?;
            let (_, row, column) = methods.iter().find(|(name, ..)| name == method)?;

            Some(crate::editor::text_analysis::Up {
                line: *line,
                file: target.clone(),
                at: Cursor {
                    line: *row,
                    column: *column,
                },
            })
        });
        let ups: Vec<_> = ups.collect();
        let parsed = self.known.entry(path.to_owned()).or_default();
        let mut lines: Vec<usize> = ups.iter().map(|up| up.line).collect();
        lines.sort_unstable();
        parsed.up_lines = std::sync::Arc::new(lines);
        parsed.ups = ups;
        self.redraw();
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
        let editor = self.shown_tab();
        let same = editor.is_some_and(|editor| {
            editor.buffer().path() == file && editor.buffer().revision() == revision
        });
        // Ответ о слове, с которого указатель уже ушёл, не нужен.
        let pointed =
            self.defs.hovering == Some((word.0, word.1)) && self.mouse.modifiers.control_key();
        self.defs.link = (found && same && pointed).then_some((file, word));
        self.aim();
        self.redraw();
    }

    /// Место интерфейса `interface`, названного в файле `file`: его методы читаются в фоне,
    /// итог приходит событием `Parented`.
    pub(crate) fn answered_parent(
        &mut self,
        file: PathBuf,
        interface: String,
        places: Vec<(PathBuf, usize, usize)>,
    ) {
        let Some((target, ..)) = places.into_iter().next() else {
            return;
        };
        if self.tab_of(&file).is_none() {
            return;
        }
        // Файл интерфейса, уже разобранный для другого класса, с диска не читается.
        if let Some(methods) = self.defs.declared.get(&target) {
            let parent = (target, Arc::clone(methods));

            return self.parented(file, interface, parent);
        }
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let methods = Language::of(&target)
                .zip(crate::infra::util::read_regular(&target, crate::infra::util::WHOLE).ok())
                .map(|(language, text)| crate::lang::syntax::declared(language, &text));
            let parent = (target, Arc::new(methods.unwrap_or_default()));
            Event::Parented(file, interface, parent)
        });
    }

    /// Файлы `paths` изменились: методы, прочитанные из них как из файлов интерфейсов,
    /// забываются, а классы, ссылавшиеся на них, спрашивают о своих интерфейсах заново.
    pub(crate) fn forget_declared<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let stale: HashSet<&Path> = (paths.into_iter())
            .filter(|path| self.defs.declared.remove(*path).is_some())
            .collect();
        if stale.is_empty() {
            return;
        }
        let mut files = HashSet::new();
        self.defs.parents.retain(|(file, _), parent| {
            let gone =
                (parent.as_ref()).is_some_and(|(target, _)| stale.contains(target.as_path()));
            if gone {
                files.insert(file.clone());
            }

            !gone
        });
        for file in files {
            self.resolve(&file);
        }
    }

    /// Методы интерфейса `interface`, названного в файле `file`, прочитаны.
    pub(crate) fn parented(&mut self, file: PathBuf, interface: String, parent: Parent) {
        (self.defs.declared).insert(parent.0.clone(), Arc::clone(&parent.1));
        // Вкладку закрыли, пока файл интерфейса читался.
        if self.tab_of(&file).is_none() {
            return;
        }
        self.defs
            .parents
            .insert((file.clone(), interface), Some(parent));
        self.raise(&file);
    }

    /// Ответ о местах определения, реализации или использования места `from` файла `file`
    /// с номером текста `revision`, список - у точки `at`. Ответ о файле, с которого ушли или
    /// который правили, отбрасывается.
    pub(crate) fn answered_places(
        &mut self,
        (file, revision): (PathBuf, u64),
        (method, at, from): (Places, Spot, Cursor),
        answer: Result<Vec<(PathBuf, usize, usize)>, String>,
    ) {
        self.rest();
        let editor = self.shown_tab();
        if editor.is_none_or(|editor| {
            editor.buffer().path() != file || editor.buffer().revision() != revision
        }) {
            return;
        }
        let places = match answer {
            Ok(places) => places,
            Err(failure) => return self.fail(failure),
        };
        let (places, hidden) = match method {
            Places::Implementation => own_places(places, &file, self.tree.root()),
            _ => (places, 0),
        };
        if places.is_empty() && hidden > 0 {
            return self.nav_tip(format!("реализации только в библиотеках: {hidden}"));
        }
        match is_own_definition(&places, (&file, from.line), method) {
            true => self.define_at(Places::References, at, from),
            false => self.arrive(places, (method, at, from)),
        }
    }

    /// Места из ответа сервера: к единственному курсор переходит сразу, из нескольких выбирают
    /// во всплывающем списке у точки `at`; длинный список листается. `from` - место, о котором
    /// спрашивали.
    fn arrive(
        &mut self,
        mut places: Vec<(PathBuf, usize, usize)>,
        (method, at, from): (Places, Spot, Cursor),
    ) {
        let cursor = |line, column| Cursor { line, column };
        // Для имени после `new` сервер называет и класс, и его конструктор: редактор идёт
        // к классу, он в ответе первый.
        if self
            .shown_tab()
            .is_some_and(|editor| constructs(editor, from))
        {
            places.truncate(1);
        }
        match places.as_slice() {
            [] => self.nav_tip(NOTHING),
            [(file, line, column)] => self.go_served(file.clone(), cursor(*line, *column)),
            _ => {
                let places = (places.into_iter())
                    .map(|(file, line, column)| (file, cursor(line, column)))
                    .collect();
                let name = self.word_at(from);
                self.choose_place(places, (method, name), at);
            }
        }
        self.redraw();
    }
}

impl App {
    /// Слово в месте `cursor` показанной вкладки: имя, о местах которого спрашивали.
    fn word_at(&self, cursor: Cursor) -> String {
        let Some(editor) = self.shown_tab() else {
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

/// Ответ на вопрос об определении называет только строку `line` файла `file` под курсором:
/// слово - само определение, переходить некуда, и спрашиваются его использования. Пустой
/// ответ - не определение: он даёт "ничего не найдено".
fn is_own_definition(
    places: &[(PathBuf, usize, usize)],
    (file, line): (&Path, usize),
    method: Places,
) -> bool {
    method == Places::Definition
        && !places.is_empty()
        && (places.iter()).all(|(place, at, _)| place == file && *at == line)
}

/// Реализации, найденные из файла проекта `from`: места в файлах чужих библиотек
/// (`pepe_core::foreign`) отсеиваются, второе - сколько отсеяно. Из файла библиотеки
/// остаётся всё.
fn own_places(
    places: Vec<(PathBuf, usize, usize)>,
    from: &Path,
    root: &Path,
) -> (Vec<(PathBuf, usize, usize)>, usize) {
    if pepe_core::foreign(from, root) {
        return (places, 0);
    }
    let total = places.len();
    let own: Vec<_> = (places.into_iter())
        .filter(|(place, ..)| !pepe_core::foreign(place, root))
        .collect();
    let hidden = total - own.len();

    (own, hidden)
}

/// Стоит ли курсор на имени класса после `new`, возможно с пространством имён перед именем.
fn constructs(editor: &pepe_core::Editor, cursor: Cursor) -> bool {
    after_new(&editor.buffer().line(cursor.line, 0..cursor.column))
}

/// Кончается ли `before` словом `new` и именем класса после него.
fn after_new(before: &str) -> bool {
    let name = |sign: char| pepe_core::is_word(sign) || sign == '\\';
    let head = before.trim_end_matches(name).trim_end().strip_suffix("new");

    head.is_some_and(|head| !head.ends_with(|sign: char| pepe_core::is_word(sign) || sign == '$'))
}

/// Пространство имён PHP до сегмента под символом `column` строки `line` включительно, без `\`
/// в начале: в `namespace` - любой сегмент, в `use` и в полном имени с `\` в начале - кроме
/// последнего, это имя класса.
fn namespace_at(line: &str, column: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let word = |at: usize| chars.get(at).is_some_and(|&sign| pepe_core::is_word(sign));
    let column = match word(column) {
        true => column,
        false => column.checked_sub(1).filter(|&at| word(at))?,
    };
    let part = |sign: &char| pepe_core::is_word(*sign) || *sign == '\\';
    let start = (chars[..column].iter())
        .rposition(|sign| !part(sign))
        .map_or(0, |at| at + 1);
    let end = (chars[column..].iter())
        .position(|sign| !part(sign))
        .map_or(chars.len(), |at| column + at);
    let head: String = chars[..start].iter().collect();
    let every = match head.trim() {
        "namespace" => true,
        "use" | "use function" | "use const" => false,
        _ if chars[start] == '\\' => false,
        _ => return None,
    };
    // Сегмент перед `\` - пространство имён и в `use A\B\{C, D}`.
    let tail = chars[column..end].iter().position(|&sign| sign == '\\');
    if tail.is_none() && !every {
        return None;
    }
    let name: String = chars[start..tail.map_or(end, |tail| column + tail)]
        .iter()
        .collect();

    Some(name.trim_start_matches('\\').to_owned())
}

/// Каталог пространства имён `namespace`: по PSR-4 из `composer.json` (`autoload`
/// и `autoload-dev`) в каталогах от файла `file` до корня проекта `root`, с самым длинным
/// подходящим префиксом; без него - каталоги с именами сегментов от корня.
fn namespace_dir(root: &Path, file: &Path, namespace: &str) -> Option<PathBuf> {
    let wanted = format!("{namespace}\\");
    let homes = (file.ancestors().skip(1)).take_while(|dir| dir.starts_with(root));
    let mut best: Option<(usize, PathBuf)> = None;
    for home in homes.chain([root]) {
        let Ok(text) = std::fs::read_to_string(home.join("composer.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        for section in ["autoload", "autoload-dev"] {
            let Some(prefixes) = manifest[section]["psr-4"].as_object() else {
                continue;
            };
            for (prefix, bases) in prefixes {
                let Some(rest) = wanted.strip_prefix(prefix.as_str()) else {
                    continue;
                };
                if best
                    .as_ref()
                    .is_some_and(|(length, _)| *length >= prefix.len())
                {
                    continue;
                }
                let rest = rest.trim_end_matches('\\').replace('\\', "/");
                let bases = match bases {
                    serde_json::Value::Array(bases) => bases.iter().collect(),
                    base => vec![base],
                };
                let found = (bases.into_iter())
                    .filter_map(serde_json::Value::as_str)
                    .map(|base| home.join(base).join(&rest))
                    .find(|dir| dir.is_dir());
                if let Some(dir) = found {
                    best = Some((prefix.len(), dir));
                }
            }
        }
    }
    let by_path = || Some(root.join(namespace.replace('\\', "/"))).filter(|dir| dir.is_dir());

    best.map(|(_, dir)| dir).or_else(by_path)
}

/// Подсказка о переходе у курсора: текст, до каких пор она держится, и место указателя в окне,
/// когда она появилась.
pub(crate) struct Told {
    pub(crate) text: Cow<'static, str>,
    pub(crate) until: std::time::Instant,
    pub(crate) from: winit::dpi::PhysicalPosition<f64>,
}

/// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
#[derive(Default)]
pub(crate) struct Defs {
    /// Что известно об интерфейсе, названном в файле: файл интерфейса и объявленные в нём
    /// методы (имя, строка, символ). `None` - вопрос серверу задан, ответа ещё нет.
    pub(crate) parents: HashMap<(PathBuf, String), Option<Parent>>,
    /// Методы, объявленные в файле интерфейса: файл читается один раз на все классы.
    pub(crate) declared: HashMap<PathBuf, Methods>,
    /// Слово-ссылка: файл, строка и границы слова, у которого сервер нашёл определение.
    pub(crate) link: Option<(PathBuf, (usize, usize, usize))>,
    /// Слово под указателем при зажатом Ctrl, о котором уже спросили: строка и начало.
    pub(crate) hovering: Option<(usize, usize)>,
    /// Адрес ссылки под указателем при зажатом Ctrl: `link` - её место.
    pub(crate) url: Option<String>,
    pub(crate) told: Option<Told>,
}

/// Ссылка в тексте `editor` на месте `cursor`: границы в символах строки и адрес.
fn link_at(editor: &pepe_core::Editor, cursor: Cursor) -> Option<((usize, usize), String)> {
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

    #[test]
    fn interface_of_a_closed_tab_is_only_cached() {
        let (mut app, _events) = crate::app::tests::with_tab("open.php", "<?php\n");
        let closed = PathBuf::from("/p/closed.php");
        let parent = (PathBuf::from("/p/Contract.php"), Arc::new(Vec::new()));
        app.parented(closed.clone(), "Contract".into(), parent);
        assert!(app.defs.declared.contains_key(Path::new("/p/Contract.php")));
        assert!(app.defs.parents.is_empty() && !app.known.contains_key(&closed));
    }

    #[test]
    fn changed_interface_file_takes_its_methods_away() {
        let (mut app, _events) = crate::app::tests::with_tab("class.php", "<?php\n");
        let file = app.tabs[0].buffer().path().to_owned();
        let place = |line| crate::lang::syntax::Place { line, column: 0 };
        app.known.entry(file.clone()).or_default().heirs = vec![crate::lang::syntax::Heir {
            method: place(3),
            method_name: "run".into(),
            interface: place(1),
            interface_name: "Contract".into(),
        }];
        let contract = PathBuf::from("/p/Contract.php");
        let methods = Arc::new(vec![("run".to_owned(), 7, 4)]);
        app.parented(file.clone(), "Contract".into(), (contract.clone(), methods));
        assert_eq!(app.known[&file].ups.len(), 1);
        app.forget_declared([Path::new("/p/Other.php")]);
        assert_eq!(app.known[&file].ups.len(), 1);
        app.forget_declared([contract.as_path()]);
        assert!(app.known[&file].ups.is_empty() && app.defs.declared.is_empty());
        assert!(app.defs.parents.is_empty());
    }

    #[test]
    fn only_a_definition_naming_its_own_line_turns_to_references() {
        let file = Path::new("/a.php");
        let own = vec![(file.to_owned(), 3, 0)];
        let at = (file, 3);
        assert!(is_own_definition(&own, at, Places::Definition));
        assert!(!is_own_definition(&[], at, Places::Definition));
        assert!(!is_own_definition(&own, at, Places::Implementation));
        assert!(!is_own_definition(&own, (file, 4), Places::Definition));
    }

    #[test]
    fn library_implementations_are_hidden_only_from_project_files() {
        let root = Path::new("/w");
        let place = |path: &str| (PathBuf::from(path), 1, 0);
        let places = vec![
            place("/w/src/A.php"),
            place("/w/vendor/x/B.php"),
            place("/lib/C.php"),
        ];
        let project = Path::new("/w/src/Contract.php");
        let library = Path::new("/w/vendor/x/Contract.php");
        assert_eq!(
            own_places(places.clone(), project, root),
            (vec![place("/w/src/A.php")], 2)
        );
        assert_eq!(own_places(places.clone(), library, root), (places, 0));
        let foreign = vec![place("/w/node_modules/y/D.php")];
        assert_eq!(own_places(foreign, project, root), (vec![], 1));
    }

    #[test]
    fn namespace_segment_under_cursor_is_cut_up_to_itself() {
        let line = "namespace Crm\\Bots\\Model;";
        assert_eq!(namespace_at(line, 15).as_deref(), Some("Crm\\Bots"));
        assert_eq!(namespace_at(line, 20).as_deref(), Some("Crm\\Bots\\Model"));
        // Курсор сразу за словом - то же слово.
        assert_eq!(namespace_at(line, 13).as_deref(), Some("Crm"));
        let used = "use Crm\\Bots\\Foo;";
        assert_eq!(namespace_at(used, 9).as_deref(), Some("Crm\\Bots"));
        assert_eq!(namespace_at(used, 15), None);
        assert_eq!(
            namespace_at("use A\\B\\{C, D};", 6).as_deref(),
            Some("A\\B")
        );
        let code = "$a = new \\Crm\\Bots\\Foo();";
        assert_eq!(namespace_at(code, 10).as_deref(), Some("Crm"));
        assert_eq!(namespace_at(code, 20), None);
        assert_eq!(namespace_at("$a = new Bots\\Foo();", 10), None);
        assert_eq!(namespace_at(line, 9), None);
    }

    #[test]
    fn namespace_dir_follows_psr4_of_nearest_composer_then_path() {
        let root = crate::infra::util::TempDir::new("namespaces");
        let model = root.join("app/src/Crm/Bots/Model");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::create_dir_all(root.join("app/tests/Crm")).unwrap();
        std::fs::create_dir_all(root.join("Libs/Mail")).unwrap();
        let manifest = r#"{"autoload": {"psr-4": {"": "lib/", "Crm\\": ["none/", "src/Crm/"]}},
            "autoload-dev": {"psr-4": {"Tests\\Crm\\": "tests/Crm"}}}"#;
        std::fs::write(root.join("app/composer.json"), manifest).unwrap();
        let file = model.join("Foo.php");
        let dir = |namespace| namespace_dir(&root, &file, namespace);
        assert_eq!(dir("Crm\\Bots"), Some(root.join("app/src/Crm/Bots")));
        assert_eq!(dir("Crm"), Some(root.join("app/src/Crm/")));
        assert_eq!(dir("Tests\\Crm"), Some(root.join("app/tests/Crm/")));
        assert_eq!(dir("Libs\\Mail"), Some(root.join("Libs/Mail")));
        assert_eq!(dir("Crm\\Nope"), None);
    }

    /// Вкладка PHP с текстом `text` в проекте - её каталоге - и курсором на символе `column`
    /// второй строки.
    fn php_tab(text: &str, column: usize) -> App {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", text);
        let root = app.tabs[0].buffer().path().parent().unwrap().to_owned();
        app.tree = pepe_core::Tree::new(root);
        let cursor = Cursor { line: 1, column };
        app.tabs[0].apply(pepe_core::Command::Place {
            cursor,
            select: false,
        });

        app
    }

    #[test]
    fn missing_namespace_dir_leaves_tree_and_tells_at_cursor() {
        let mut app = php_tab("<?php\nnamespace Nope\\Here;\n", 11);
        app.follow_link();
        assert!(app.tree.nodes().is_empty() && app.tree.selected().is_none());
        assert!(app.session.unfold.is_empty() && app.session.seek.is_none());
        assert_eq!(
            app.defs.told.as_ref().map(|told| told.text.as_ref()),
            Some(NOTHING)
        );
        // Подсказка держится до срока и гаснет сама.
        let now = std::time::Instant::now();
        assert!(app.told_due(now).is_some() && app.defs.told.is_some());
        assert_eq!(app.told_due(now + TOLD * 2), None);
        assert!(app.defs.told.is_none());
    }

    #[test]
    fn tip_goes_out_on_pointer_move_beyond_jitter() {
        let mut app = php_tab("<?php\nnamespace Nope;\n", 11);
        app.follow_link();
        app.mouse.window.x += JITTER / 2.0;
        app.hush_moved();
        assert!(app.defs.told.is_some());
        app.mouse.window.x += JITTER * 2.0;
        app.hush_moved();
        assert!(app.defs.told.is_none());
    }

    #[test]
    fn found_namespace_dir_is_shown_in_tree() {
        let mut app = php_tab("<?php\nnamespace Crm\\Bots\\Model;\n", 15);
        let root = app.tree.root().to_owned();
        std::fs::create_dir_all(root.join("Crm/Bots/Model")).unwrap();
        app.split.panel = 0.0;
        app.follow_link();
        let bots = root.join("Crm/Bots");
        assert!(app.split.panel > 0.0 && app.defs.told.is_none());
        assert_eq!(app.session.seek.as_ref(), Some(&bots));
        // Строка выбрана и видна выбранной без фокуса панели, пока клавиши не уйдут к дереву.
        assert!(!app.browsing && app.session.found.as_ref() == Some(&bots));
        app.focus(true);
        assert!(app.session.found.is_none());
        assert!(
            app.session.unfold.contains(&bots) && app.session.unfold.contains(&root.join("Crm"))
        );
        assert!(!app.session.unfold.contains(&root.join("Crm/Bots/Model")));
    }

    #[test]
    fn class_after_new_is_told_apart_from_words_ending_in_new() {
        assert!(after_new("$a = new Fo"));
        assert!(after_new("new \\App\\Fo"));
        assert!(after_new("(new Fo"));
        assert!(!after_new("$renew Fo"));
        assert!(!after_new("isnew Fo"));
        assert!(!after_new("$a = Fo"));
    }
}
