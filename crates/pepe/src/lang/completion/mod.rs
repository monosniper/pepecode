//! Автодополнение: список вариантов у курсора при наборе. Варианты даёт языковой сервер,
//! а без него - слова открытого файла.

use std::path::PathBuf;

use lsp_types::{CompletionItemKind as K, CompletionResponse};
use pepe_core::{Command, Cursor, Editor, is_word};
use winit::keyboard::{Key, NamedKey};

use crate::lsp;
use crate::text::{CountNoun, Phrase, Text, t};
use crate::{
    app::App,
    chrome::menu::{Kind, Menu},
    editor::commands::ScrollAfter,
};

mod server;
pub(crate) mod words;

use server::items;
pub(crate) use words::PhraseCache;
use words::{PHRASE, phrases, words};

/// Вариант дополнения.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Item {
    pub(crate) label: String,
    hint: String,
    /// Текст, по которому вариант сравнивается с набранным.
    filter: String,
    /// Что встаёт вместо набранного начала слова.
    text: String,
    /// Где встаёт курсор после вставки: от и до (выделение) в символах от начала `text`.
    caret: Option<(usize, usize)>,
    /// Колонка, с которой заменяется набранное, если сервер назвал её сам.
    from: Option<usize>,
    /// Ключевое слово: после него ставится пробел.
    keyword: bool,
    /// Фраза кода, развёрнутая из сокращения.
    phrase: bool,
    /// Вид по языковому серверу; у слов файла его нет.
    kind: Option<K>,
    /// Правки в других местах файла (импорт класса): начало, конец и текст.
    edits: Vec<(Cursor, Cursor, String)>,
}

/// Открытый список дополнения.
pub(crate) struct Completing {
    file: PathBuf,
    line: usize,
    /// Колонка начала набираемого слова.
    start: usize,
    /// Все подходящие варианты по порядку строк меню.
    items: Vec<Item>,
    /// Набранное начало слова: его буквы подчёркнуты в вариантах.
    typed: String,
}

/// Буква вида варианта, вид подсветки её цвета и что он для сводки.
fn kind_of(item: &Item) -> (char, Option<crate::lang::syntax::Class>, CountNoun) {
    use crate::lang::syntax::Class;
    match item.kind {
        _ if item.phrase => ('s', Some(Class::String), CountNoun::Phrases),
        Some(K::METHOD | K::FUNCTION | K::CONSTRUCTOR) => {
            ('m', Some(Class::Function), CountNoun::Methods)
        }
        Some(K::FIELD | K::PROPERTY) => ('p', Some(Class::Property), CountNoun::Properties),
        Some(K::CLASS | K::INTERFACE | K::ENUM | K::STRUCT) => {
            ('t', Some(Class::Type), CountNoun::Classes)
        }
        Some(K::ENUM_MEMBER | K::CONSTANT) => ('c', Some(Class::Constant), CountNoun::Constants),
        Some(K::KEYWORD) => ('k', Some(Class::Keyword), CountNoun::Keywords),
        Some(K::VARIABLE) => ('v', None, CountNoun::Variables),
        _ => ('w', None, CountNoun::Words),
    }
}

impl Completing {
    /// Сводка вариантов по видам в порядке первого появления: "4 метода · 1 константа".
    pub(crate) fn summary(&self) -> String {
        let mut counts: Vec<(CountNoun, usize)> = Vec::new();
        for item in &self.items {
            let counted = kind_of(item).2;
            match counts.iter_mut().find(|(known, _)| *known == counted) {
                Some((_, count)) => *count += 1,
                None => counts.push((counted, 1)),
            }
        }
        let parts: Vec<String> = (counts.into_iter())
            .map(|(counted, count)| Phrase::Count(counted, count).to_string())
            .collect();

        parts.join(" · ")
    }
}

impl App {
    /// Набран текст или стёрт символ: список дополнения открывается, сужается или закрывается,
    /// а языковому серверу уходит вопрос о вариантах. `typed` - набранный текст.
    pub(crate) fn complete(&mut self, typed: Option<&str>) {
        // В предпросмотре поиска по проекту список встал бы у курсора основного редактора.
        if self.find.grepping() {
            return self.close_completion();
        }
        let open = self.chrome.menu().is_some_and(|menu| menu.completing());
        let Some(editor) = self
            .tabs
            .get(self.tabs.active())
            .filter(|editor| editor.selection().is_none() && editor.buffer().is_supported())
        else {
            return self.close_completion();
        };
        let cursor = editor.cursor();
        let typing = TypedPrefix::of(editor);
        let (before, prefix) = (&typing.before, &typing.prefix);
        let dot = self.language(self.tabs.active()) != Some(crate::lang::syntax::Language::Php);
        let triggered = typed.is_some_and(|typed| trigger(before, typed, dot));
        // Ввод без слова перед курсором и без знака обращения к члену список закрывает.
        if prefix.is_empty() && !triggered || typed.is_none() && !open {
            return self.close_completion();
        }
        let file = editor.buffer().path().to_owned();
        let asked = self.ask_completion();
        // Пока ответа нет, открытый список сужается по набранному; без сервера варианты -
        // слова файла.
        let mut items = match self.chrome.menu_mut().map(|menu| &mut menu.kind) {
            Some(Kind::Completion(completing))
                if completing.file == file && completing.line == cursor.line =>
            {
                std::mem::take(&mut completing.items)
            }
            _ => Vec::new(),
        };
        if !asked {
            items = words(
                &self.tabs[self.tabs.active()],
                prefix,
                &mut self.lang.phrasing.words,
            );
        }
        self.show_completion(file, items, typing);
    }

    /// Ответ языкового сервера о вариантах для файла `file` с номером текста `revision`.
    pub(crate) fn completed(
        &mut self,
        file: PathBuf,
        revision: u64,
        result: Option<CompletionResponse>,
    ) {
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        // Ответ о тексте, который с тех пор правили, устарел: на новый текст уже спросили.
        if editor.buffer().path() != file || editor.buffer().revision() != revision {
            return;
        }
        // Открытое за это время меню другого вида ответ не затирает.
        if self.chrome.menu().is_some_and(|menu| !menu.completing()) {
            return;
        }
        let typing = TypedPrefix::of(editor);
        self.show_completion(file, items(result), typing);
    }

    /// Показывает варианты `items`, подходящие к слову перед курсором, а перед ними - фразы
    /// кода, которые сокращает это слово.
    fn show_completion(&mut self, file: PathBuf, mut items: Vec<Item>, typing: TypedPrefix) {
        let editor = &self.tabs[self.tabs.active()];
        let cursor = editor.cursor();
        let TypedPrefix {
            before,
            start,
            prefix,
        } = typing;
        narrow(&mut items, &prefix);
        // Фразы зависят от текста, строки и набранного: ответ сервера на тот же набор их не
        // пересчитывает.
        let key = (
            file.clone(),
            editor.buffer().revision(),
            cursor.line,
            prefix.clone(),
        );
        let found = match &self.lang.phrasing.last {
            Some((known, found)) if *known == key => found.clone(),
            _ => {
                let found = phrases(
                    &self.tabs,
                    self.tabs.active(),
                    &mut self.lang.phrasing,
                    &before,
                    &prefix,
                );
                self.lang.phrasing.last = Some((key, found.clone()));
                found
            }
        };
        let items: Vec<Item> = found.into_iter().chain(items).collect();
        let line = cursor.line;
        let at = self.spot(Cursor {
            line,
            column: start,
        });
        let Some(at) = at.filter(|_| !items.is_empty()) else {
            return self.fold_completion();
        };
        let completing = Completing {
            file,
            line,
            start,
            items,
            typed: prefix,
        };
        let menu = Menu::completion(at, completing, &self.chrome.settings().theme);
        self.show_menu(menu);
    }

    pub(crate) fn close_completion(&mut self) {
        if self.chrome.menu().is_some_and(Menu::completing) {
            self.close_menu();
        }
    }

    /// Клавиша при открытом списке дополнения; `plain` - без Ctrl, Alt и Super. `false` -
    /// клавиша идёт в текст как обычно: буква слова и Backspace оставляют список открытым,
    /// и он сужается по набранному, остальные его закрывают.
    pub(crate) fn completion_key(&mut self, key: &Key, plain: bool) -> bool {
        let Some(menu) = self.chrome.menu_mut() else {
            return false;
        };
        let Kind::Completion(completing) = &menu.kind else {
            return false;
        };
        let (count, picked) = (completing.items.len(), menu.picked);
        let moved = crate::editor::keys::pick(
            key,
            picked,
            (count, crate::chrome::menu::FEW),
            false,
            |_| false,
        );
        match moved.map_or_else(|| pick(key, plain), Pick::Step) {
            Pick::Step(picked) => {
                menu.picked = picked;
                menu.scroll.show(picked, crate::chrome::menu::FEW);
                self.redraw();

                true
            }
            Pick::Insert => {
                self.choose_menu(None, false);

                true
            }
            Pick::Keep => true,
            Pick::Narrow => false,
            Pick::Drop => {
                self.close_menu();

                true
            }
            Pick::Close => {
                self.close_menu();

                false
            }
        }
    }

    /// Вставляет вариант из строки `row` списка, а без неё - выбранный.
    pub(crate) fn insert_completion(&mut self, menu: Menu, row: Option<usize>) {
        let Kind::Completion(completing) = menu.kind else {
            return;
        };
        let Some(item) = completing.items.get(row.unwrap_or(menu.picked)) else {
            return;
        };
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        let cursor = editor.cursor();
        if editor.buffer().path() != completing.file || cursor.line != completing.line {
            return;
        }
        // Позиции сервера - в единицах UTF-16. Правки в других местах (импорт класса) идут
        // с конца файла к началу: место каждой следующей ими не сдвигается, а заменяемое слово
        // сдвигается правками перед ним.
        let chars = |at: Cursor| lsp::cursor(editor.buffer(), at.line, at.column);
        let from = (item.from).map(|units| {
            chars(Cursor {
                line: cursor.line,
                column: units,
            })
            .column
        });
        let at = |cursor: Cursor| (cursor.line, cursor.column);
        let mut edits: Vec<(Cursor, Cursor, String)> = (item.edits.iter())
            .map(|(start, end, text)| (chars(*start), chars(*end), text.clone()))
            .collect();
        edits.sort_by_key(|(start, stop, _)| std::cmp::Reverse((at(*start), at(*stop))));
        let mut word = Cursor {
            line: cursor.line,
            column: from.unwrap_or(completing.start).min(cursor.column),
        };
        // Переменная PHP вставляется со знаком `$`, который уже набран перед словом.
        let typed = editor.buffer().line(word.line, 0..word.column);
        if from.is_none() && item.text.starts_with('$') && typed.ends_with('$') {
            word.column -= 1;
        }
        // Вариант заменяет слово целиком: и набранное начало, и хвост справа от курсора.
        let line = editor
            .buffer()
            .line(cursor.line, 0..editor.buffer().line_len(cursor.line));
        let end = Cursor {
            line: cursor.line,
            column: word_end(&line, cursor.column),
        };
        let touches = |(start, stop, _): &(Cursor, Cursor, String)| {
            at(*start) < at(end) && at(*stop) > at(word)
        };
        if edits.iter().any(touches) {
            return self.show_notice(t(Text::CompletionClash).into());
        }
        let text = match item.keyword {
            true => format!("{} ", item.text),
            false => item.text.clone(),
        };
        let mut all = edits.clone();
        all.push((word, end, text.clone()));
        all.sort_by_key(|(start, stop, _)| std::cmp::Reverse((at(*start), at(*stop))));
        // Слово сдвигают правки перед ним; правка за курсором его не сдвигает, даже вставка
        // прямо у курсора.
        for edit in &edits {
            if at(edit.1) <= at(word) {
                word = moved(word, edit);
            }
        }
        // Отвергнутая правка (вопрос о файле, экран настроек) курсор не двигает.
        if !self.apply(Command::Replace(all), ScrollAfter::Stay) {
            return;
        }
        let at = |offset| shifted(word, &text[..crate::search::fuzzy::byte(&text, offset)]);
        let (from, to) = item.caret.unwrap_or((text.chars().count(), 0));
        self.apply_silently(place(at(from), false), ScrollAfter::Reveal);
        if to > from {
            self.apply_silently(place(at(to), true), ScrollAfter::Stay);
        }
        self.redraw();
    }
}

impl Menu {
    fn completion(at: (f64, f64), completing: Completing, theme: &crate::theme::Theme) -> Self {
        let rows = rows(&completing, theme);
        let marks = (completing.items.iter())
            .map(|item| {
                let marks = crate::chrome::menu::letters(&item.label, &completing.typed);
                (marks.unwrap_or_default(), Vec::new())
            })
            .collect();
        let mut menu = Self::new(at, rows, Kind::Completion(completing));
        menu.marks = marks;

        menu
    }
}

/// Колонка конца слова, в котором стоит колонка `column` строки `line`.
fn word_end(line: &str, column: usize) -> usize {
    column
        + line
            .chars()
            .skip(column)
            .take_while(|&sign| is_word(sign))
            .count()
}

/// Строка до курсора, колонка начала набираемого слова и набранное начало слова.
struct TypedPrefix {
    before: String,
    start: usize,
    prefix: String,
}

impl TypedPrefix {
    fn of(editor: &Editor) -> Self {
        let cursor = editor.cursor();
        let before = editor
            .buffer()
            .line(cursor.line, 0..cursor.column)
            .into_owned();
        let start = cursor.column - word_before(&before);
        let prefix = before.chars().skip(start).collect();

        Self {
            before,
            start,
            prefix,
        }
    }
}

/// Что делает клавиша с открытым списком дополнения.
#[derive(Debug, PartialEq)]
enum Pick {
    /// Выбор встаёт на эту строку: клавиши списка - `keys::pick`.
    Step(usize),
    Insert,
    /// Модификатор, нажатый перед буквой: список остаётся как есть.
    Keep,
    /// Клавиша правит слово, список сужается по нему.
    Narrow,
    /// Esc: список закрывается, клавиша дальше не идёт.
    Drop,
    /// Список закрывается, клавиша идёт дальше.
    Close,
}

/// `plain` - клавиша нажата без Ctrl, Alt и Super.
fn pick(key: &Key, plain: bool) -> Pick {
    let word =
        |text: &str| !text.is_empty() && text.chars().all(|sign| is_word(sign) || sign == '$');
    match key {
        // Вариант принимает только Tab; Enter закрывает список и переводит строку.
        Key::Named(NamedKey::Tab) => Pick::Insert,
        Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super) => {
            Pick::Keep
        }
        Key::Named(NamedKey::Escape) => Pick::Drop,
        Key::Named(NamedKey::Backspace) => Pick::Narrow,
        Key::Character(text) if plain && word(text) => Pick::Narrow,
        _ => Pick::Close,
    }
}

/// Оставляет варианты, подходящие к набранному `prefix`, кроме уже набранного целиком
/// и фраз: фразы ищутся заново.
fn narrow(items: &mut Vec<Item>, prefix: &str) {
    items.retain(|item| {
        !item.phrase
            && matches(&item.filter, prefix)
            && item.filter.trim_start_matches('$') != prefix
    });
}

fn place(cursor: Cursor, select: bool) -> Command {
    Command::Place { cursor, select }
}

/// Строки меню: буква вида, подпись и пояснение варианта.
fn rows(completing: &Completing, theme: &crate::theme::Theme) -> Vec<crate::chrome::menu::Item> {
    (completing.items.iter())
        .map(|item| {
            let hint = if item.phrase { PHRASE } else { &item.hint };
            let (letter, class, _) = kind_of(item);
            let color = class.map_or(theme.dim, |class| theme.syntax[class.index()]);

            crate::chrome::menu::Item {
                text: item.label.clone(),
                sub: hint.to_owned(),
                sign: Some(crate::paint::Sign::Kind(letter, color)),
                ..Default::default()
            }
        })
        .collect()
}

/// Длина в символах слова, которое стоит перед курсором (текст строки до него - `before`).
fn word_before(before: &str) -> usize {
    before
        .chars()
        .rev()
        .take_while(|&sign| is_word(sign))
        .count()
}

/// Открывает ли набранный текст `typed` обращение к члену: `->`, `::`, а при `dot` и точка
/// после имени или скобки.
fn trigger(before: &str, typed: &str, dot: bool) -> bool {
    let name = |sign: char| sign.is_alphabetic() || sign == '_' || sign == ')';
    let member = before.ends_with("->") || before.ends_with("::");
    let dotted = dot
        && before
            .strip_suffix('.')
            .is_some_and(|head| head.ends_with(name));

    !typed.contains(|sign: char| sign.is_alphanumeric()) && (member || dotted)
}

/// Подходит ли вариант к набранному (общий нечёткий поиск), если совпадение начинается
/// с первой буквы варианта.
fn matches(filter: &str, prefix: &str) -> bool {
    let filter = filter.trim_start_matches('$');

    crate::search::fuzzy::find(prefix, filter)
        .is_some_and(|found| found.marks.first().is_none_or(|&(from, _)| from == 0))
}

/// Место `at` после правки `edit` (начало, конец и новый текст), которая кончается не позже
/// него; правка после места его не сдвигает.
fn moved(at: Cursor, (start, end, text): &(Cursor, Cursor, String)) -> Cursor {
    if (at.line, at.column) < (end.line, end.column) {
        return at;
    }
    let after = shifted(*start, text);
    match at.line == end.line {
        true => Cursor {
            line: after.line,
            column: after.column + at.column - end.column,
        },
        false => Cursor {
            line: at.line + after.line - end.line,
            column: at.column,
        },
    }
}

/// Место после вставки текста `text` в место `at`.
fn shifted(at: Cursor, text: &str) -> Cursor {
    match text.rsplit_once('\n') {
        Some((head, tail)) => Cursor {
            line: at.line + head.matches('\n').count() + 1,
            column: tail.chars().count(),
        },
        None => Cursor {
            line: at.line,
            column: at.column + text.chars().count(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::LspEvent;

    /// Открытый список дополнения и ждущий вопрос о вариантах у сервера-заглушки.
    fn completing() -> App {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php fo");
        let dir = crate::infra::util::TempDir::new("complete");
        let proxy = app.proxy.map(|(id, _): (u64, Option<serde_json::Value>)| {
            crate::app::Event::Lsp(LspEvent::Stopped(id))
        });
        let command: Vec<std::ffi::OsString> = vec!["sleep".into(), "30".into()];
        let server = crate::lsp::Server::start(&command, &dir, proxy).unwrap();
        let file = app.tabs[0].buffer().path().to_owned();
        let service = crate::lsp::language_servers::Service {
            server,
            ready: true,
            asked: std::collections::HashMap::from([(
                7,
                crate::lsp::language_servers::PendingRequest::Complete(file, 0),
            )]),
            opened: std::collections::HashMap::new(),
            wanted: None,
            indexing: Default::default(),
            legend: Vec::new(),
            abilities: Default::default(),
            started: std::time::Instant::now(),
        };
        app.lsp.add_service(command, service);
        let menu = Menu::completion((0.0, 0.0), every(), &app.chrome.settings().theme);
        app.show_menu(menu);

        app
    }

    /// Список дополнения в начале файла `a.php`.
    fn every() -> Completing {
        Completing {
            file: PathBuf::from("a.php"),
            line: 0,
            start: 6,
            items: Vec::new(),
            typed: "fo".into(),
        }
    }

    fn asking(app: &App) -> bool {
        app.lsp.asking()
    }

    #[test]
    fn every_way_of_closing_completion_cancels_the_question() {
        let mut app = completing();
        app.close_menu();
        assert!(app.chrome.menu().is_none() && !asking(&app));
        // Повторное нажатие на место, открывшее список.
        let mut app = completing();
        app.mouse.set_hot(crate::paint::Target::Footer);
        app.chrome.set_opener(
            crate::chrome::toggle_buttons::Source::Footer,
            crate::chrome::toggle_buttons::OpenOverlay::Completion,
        );
        app.toggling(|_| panic!("нажатие не должно сработать"));
        assert!(app.chrome.menu().is_none() && !asking(&app));
        // Окошко поверх списка.
        let mut app = completing();
        app.ask_trash(PathBuf::from("/x"), false);
        assert!(app.chrome.menu().is_none() && !asking(&app));
        // Другое меню вместо списка.
        let mut app = completing();
        app.open_menu();
        assert!(!asking(&app));
    }

    #[test]
    fn closed_completion_leaves_no_opener_and_buttons_still_toggle() {
        use crate::chrome::toggle_buttons::{OpenOverlay, Source};
        use crate::paint::{Target, Zone};
        let ways: [fn(&mut App); 5] = [
            App::close_menu,
            App::fold_completion,
            |app| app.choose_menu(None, false),
            |app| {
                app.completion_key(&Key::Named(NamedKey::Escape), true);
            },
            |app| app.ask_trash(PathBuf::from("/x"), false),
        ];
        for close in ways {
            let mut app = completing();
            app.chrome
                .set_opener(Source::Footer, OpenOverlay::Completion);
            close(&mut app);
            assert!(app.chrome.menu().is_none() && app.chrome.opener().is_none());
        }
        // Дополнение встаёт вместо меню, открытого вкладкой: вкладка снова открывает своё меню,
        // и повторное нажатие его закрывает.
        let mut app = completing();
        app.mouse.set_zone(Zone::Tabs);
        app.mouse.set_hot(Target::Tab(0, false));
        app.right_press();
        assert!(app.chrome.opener() == Some((Source::Tab(0), OpenOverlay::Menu)));
        let menu = Menu::completion((0.0, 0.0), every(), &app.chrome.settings().theme);
        app.show_menu(menu);
        assert!(app.chrome.opener().is_none());
        app.right_press();
        assert!(app.chrome.menu().is_some_and(|menu| !menu.completing()));
        app.right_press();
        assert!(app.chrome.menu().is_none() && app.chrome.opener().is_none());
    }

    #[test]
    fn typed_letters_match_in_order_from_the_first() {
        assert!(matches("public", "pub"));
        assert!(matches("CollectionsService", "colser"));
        assert!(!matches("ReturnTag", "tag"));
        assert!(matches("anything", ""));
    }

    #[test]
    fn edits_before_the_word_move_it_and_edits_after_do_not() {
        let at = |line, column| Cursor { line, column };
        let edit = |start, end, text: &str| (start, end, text.to_owned());
        let word = at(5, 8);
        // Импорт строкой выше: слово уходит на строку ниже.
        assert_eq!(moved(word, &edit(at(2, 0), at(2, 0), "use A;\n")), at(6, 8));
        // Удалены две строки выше.
        assert_eq!(moved(word, &edit(at(1, 0), at(3, 0), "")), at(3, 8));
        // Вставка в той же строке перед словом.
        assert_eq!(moved(word, &edit(at(5, 0), at(5, 2), "abcd")), at(5, 10));
        // Вставка прямо перед словом.
        assert_eq!(moved(word, &edit(at(5, 8), at(5, 8), "$")), at(5, 9));
        // Правка после слова.
        assert_eq!(moved(word, &edit(at(5, 9), at(5, 9), "()")), word);
        assert_eq!(moved(word, &edit(at(7, 0), at(7, 0), "x\n")), word);
    }

    #[test]
    fn word_keys_narrow_the_list_and_others_close_it() {
        let letter = |text: &str| Key::Character(text.into());
        assert_eq!(pick(&letter("a"), true), Pick::Narrow);
        assert_eq!(pick(&letter("_"), true), Pick::Narrow);
        assert_eq!(pick(&letter("$"), true), Pick::Narrow);
        assert_eq!(pick(&Key::Named(NamedKey::Backspace), true), Pick::Narrow);
        assert_eq!(pick(&letter("a"), false), Pick::Close);
        assert_eq!(pick(&letter("("), true), Pick::Close);
        assert_eq!(pick(&Key::Named(NamedKey::ArrowLeft), true), Pick::Close);
        assert_eq!(pick(&Key::Named(NamedKey::Escape), true), Pick::Drop);
        assert_eq!(pick(&Key::Named(NamedKey::Tab), true), Pick::Insert);
        assert_eq!(pick(&Key::Named(NamedKey::Enter), true), Pick::Close);
        assert_eq!(word_end("$this->rev", 10), 10);
        assert_eq!(word_end("$this->revoked();", 10), 14);
        assert_eq!(word_end("строка", 2), 6);
        assert_eq!(pick(&Key::Named(NamedKey::Shift), true), Pick::Keep);
    }

    #[test]
    fn open_list_narrows_by_the_typed_word() {
        let mut found = words_of(&["getAccount", "getAccountId", "setName", "get"]);
        narrow(&mut found, "getAcc");
        let labels: Vec<&str> = found.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["getAccount", "getAccountId"]);
        narrow(&mut found, "getAccount");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "getAccountId");
    }

    fn words_of(labels: &[&str]) -> Vec<Item> {
        (labels.iter())
            .map(|label| Item {
                label: label.to_string(),
                hint: String::new(),
                filter: label.to_string(),
                text: label.to_string(),
                caret: None,
                from: None,
                keyword: false,
                phrase: false,
                kind: None,
                edits: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn narrowing_drops_phrases_by_kind_not_by_hint() {
        let mut items = words_of(&["foreach", "format"]);
        items[0].phrase = true;
        items[1].hint = PHRASE.into();
        narrow(&mut items, "fo");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "format");
    }

    #[test]
    fn member_access_opens_the_list() {
        assert!(trigger("$this->", ">", false));
        assert!(trigger("Foo::", ":", false));
        assert!(trigger("user.", ".", true));
        assert!(!trigger("user.", ".", false));
        assert!(!trigger("1.", ".", true));
        assert!(!trigger("$a -", "-", false));
    }

    #[test]
    fn caret_after_inserted_lines() {
        let at = Cursor { line: 3, column: 4 };
        assert_eq!(shifted(at, "ab"), Cursor { line: 3, column: 6 });
        assert_eq!(shifted(at, "a\nbc"), Cursor { line: 4, column: 2 });
    }
}
