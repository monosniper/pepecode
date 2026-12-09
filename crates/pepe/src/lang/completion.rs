//! Автодополнение: список вариантов у курсора при наборе. Варианты даёт языковой сервер,
//! а без него - слова открытого файла.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use pepe_core::{Command, Cursor, Editor, is_word};
use serde_json::Value;
use winit::keyboard::{Key, NamedKey};

use crate::lsp;
use crate::{
    app::App,
    chrome::menu::{Kind, Menu},
    editor::commands::Follow,
};

/// Слова файла ищутся в стольких строках выше и ниже курсора.
const NEAR: usize = 2000;
/// Пояснение у фразы кода, развёрнутой из сокращения.
const PHRASE: &str = "фраза";
/// Сокращение фразы - от двух до стольких букв.
const ABBREVIATION: usize = 6;

/// Для чего найдены фразы: файл, ревизия текста, строка и набранное.
type PhraseKey = (PathBuf, u64, usize, String);

/// Фразы строк текста: фраза, отступ строки и сколько раз она так встретилась.
type Table = HashMap<String, HashMap<usize, usize>>;

/// Строки вокруг курсора активной вкладки без строки курсора: файл, строка курсора и число
/// строк файла. Пока набор идёт в одной строке, они не меняются, и их фразы и слова
/// не пересобираются на каждую букву. Правка другой строки без смены их числа и строки курсора
/// (замена всех, правка Claude) оставляет прежние фразы и слова до ухода со строки.
type NearKey = (PathBuf, usize, usize);

/// Кэш фраз дополнения.
#[derive(Default)]
pub(crate) struct Phrasing {
    /// Последние найденные фразы и то, для чего они найдены.
    last: Option<(PhraseKey, Vec<Item>)>,
    /// Фразы показанных не активными вкладок по пути: для ревизии текста.
    tables: HashMap<PathBuf, (u64, Arc<Table>)>,
    /// Фразы строк вокруг курсора активной вкладки.
    near: Option<(NearKey, Arc<Table>)>,
    /// Слова строк вокруг курсора активной вкладки, без повторов.
    words: Option<(NearKey, Arc<Vec<String>>)>,
}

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
    /// Вид по языковому серверу (`CompletionItemKind`); у слов файла его нет.
    kind: Option<u64>,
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

/// Буква вида варианта, вид подсветки её цвета и формы его названия для сводки.
fn kind_of(item: &Item) -> (char, Option<crate::lang::syntax::Class>, [&'static str; 3]) {
    use crate::lang::syntax::Class;
    match item.kind {
        _ if item.phrase => ('s', Some(Class::String), ["фраза", "фразы", "фраз"]),
        Some(2..=4) => ('m', Some(Class::Function), ["метод", "метода", "методов"]),
        Some(5 | 10) => (
            'p',
            Some(Class::Property),
            ["свойство", "свойства", "свойств"],
        ),
        Some(7 | 8 | 13 | 22) => ('t', Some(Class::Type), ["класс", "класса", "классов"]),
        Some(20 | 21) => (
            'c',
            Some(Class::Constant),
            ["константа", "константы", "констант"],
        ),
        Some(14) => (
            'k',
            Some(Class::Keyword),
            ["слово языка", "слова языка", "слов языка"],
        ),
        Some(6) => ('v', None, ["переменная", "переменные", "переменных"]),
        _ => ('w', None, ["слово", "слова", "слов"]),
    }
}

impl Completing {
    /// Сводка вариантов по видам в порядке первого появления: "4 метода · 1 константа".
    pub(crate) fn summary(&self) -> String {
        let mut counts: Vec<([&str; 3], usize)> = Vec::new();
        for item in &self.items {
            let forms = kind_of(item).2;
            match counts.iter_mut().find(|(known, _)| *known == forms) {
                Some((_, count)) => *count += 1,
                None => counts.push((forms, 1)),
            }
        }
        let parts: Vec<String> = (counts.into_iter())
            .map(|(forms, count)| format!("{count} {}", crate::infra::util::plural(count, forms)))
            .collect();

        parts.join(" · ")
    }
}

impl App {
    /// Набран текст или стёрт символ: список дополнения открывается, сужается или закрывается,
    /// а языковому серверу уходит вопрос о вариантах. `typed` - набранный текст.
    pub(crate) fn complete(&mut self, typed: Option<&str>) {
        // В предпросмотре поиска по проекту список встал бы у курсора основного редактора.
        if self.grepping() {
            return self.close_completion();
        }
        let open = self.menu.as_ref().is_some_and(|menu| menu.completing());
        let Some(editor) = self
            .tabs
            .get(self.active)
            .filter(|editor| editor.selection().is_none() && editor.buffer().is_supported())
        else {
            return self.close_completion();
        };
        let cursor = editor.cursor();
        let typing = Typing::of(editor);
        let (before, prefix) = (&typing.before, &typing.prefix);
        let dot = self.language(self.active) != Some(crate::lang::syntax::Language::Php);
        let triggered = typed.is_some_and(|typed| trigger(before, typed, dot));
        // Ввод без слова перед курсором и без знака обращения к члену список закрывает.
        if prefix.is_empty() && !triggered || typed.is_none() && !open {
            return self.close_completion();
        }
        let file = editor.buffer().path().to_owned();
        let asked = self.ask_completion();
        // Пока ответа нет, открытый список сужается по набранному; без сервера варианты -
        // слова файла.
        let mut items = match self.menu.take() {
            Some(Menu {
                kind: Kind::Completion(completing),
                ..
            }) if completing.file == file && completing.line == cursor.line => completing.items,
            _ => Vec::new(),
        };
        if !asked {
            items = words(&self.tabs[self.active], prefix, &mut self.phrasing.words);
        }
        self.show_completion(file, items, typing);
    }

    /// Ответ языкового сервера о вариантах для файла `file` с номером текста `revision`.
    pub(crate) fn completed(&mut self, file: PathBuf, revision: u64, result: &Value) {
        let Some(editor) = self.shown_tab() else {
            return;
        };
        // Ответ о тексте, который с тех пор правили, устарел: на новый текст уже спросили.
        if editor.buffer().path() != file || editor.buffer().revision() != revision {
            return;
        }
        // Открытое за это время меню другого вида ответ не затирает.
        if self.menu.as_ref().is_some_and(|menu| !menu.completing()) {
            return;
        }
        let typing = Typing::of(editor);
        self.show_completion(file, items(result), typing);
    }

    /// Показывает варианты `items`, подходящие к слову перед курсором, а перед ними - фразы
    /// кода, которые сокращает это слово.
    fn show_completion(&mut self, file: PathBuf, mut items: Vec<Item>, typing: Typing) {
        let editor = &self.tabs[self.active];
        let cursor = editor.cursor();
        let Typing {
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
        let found = match &self.phrasing.last {
            Some((known, found)) if *known == key => found.clone(),
            _ => {
                let found = phrases(
                    &self.tabs,
                    self.active,
                    &mut self.phrasing,
                    &before,
                    &prefix,
                );
                self.phrasing.last = Some((key, found.clone()));
                found
            }
        };
        let items: Vec<Item> = found.into_iter().chain(items).collect();
        let line = cursor.line;
        // Ждущий ответ сервера ещё может открыть список: вопрос не отменяется.
        if items.is_empty() {
            if self.menu.take_if(|menu| menu.completing()).is_some() {
                self.redraw();
            }
            return;
        }
        let Some(at) = self.spot(Cursor {
            line,
            column: start,
        }) else {
            return;
        };
        let completing = Completing {
            file,
            line,
            start,
            items,
            typed: prefix,
        };
        self.menu = Some(Menu::completion(at, completing, &self.settings.theme));
        self.redraw();
    }

    pub(crate) fn close_completion(&mut self) {
        if self.menu.as_ref().is_some_and(Menu::completing) {
            self.close_menu();
        }
    }

    /// Клавиша при открытом списке дополнения; `plain` - без Ctrl, Alt и Super. `false` -
    /// клавиша идёт в текст как обычно: буква слова и Backspace оставляют список открытым,
    /// и он сужается по набранному, остальные его закрывают.
    pub(crate) fn completion_key(&mut self, key: &Key, plain: bool) -> bool {
        let Some(mut menu) = self.menu.take() else {
            return false;
        };
        let Kind::Completion(completing) = &mut menu.kind else {
            self.menu = Some(menu);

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
        menu.picked = match moved.map_or_else(|| pick(key, plain), Pick::Step) {
            Pick::Step(picked) => picked,
            Pick::Insert => {
                self.insert_completion(menu, None);

                return true;
            }
            Pick::Keep => {
                self.menu = Some(menu);

                return true;
            }
            Pick::Narrow => {
                self.menu = Some(menu);

                return false;
            }
            Pick::Drop => {
                self.menu = Some(menu);
                self.close_menu();

                return true;
            }
            Pick::Close => {
                self.menu = Some(menu);
                self.close_menu();

                return false;
            }
        };
        menu.scroll.show(menu.picked, crate::chrome::menu::FEW);
        self.menu = Some(menu);
        self.redraw();

        true
    }

    /// Вставляет вариант из строки `row` списка, а без неё - выбранный.
    pub(crate) fn insert_completion(&mut self, menu: Menu, row: Option<usize>) {
        let Kind::Completion(completing) = menu.kind else {
            return;
        };
        let Some(item) = completing.items.get(row.unwrap_or(menu.picked)) else {
            return;
        };
        let Some(editor) = self.shown_tab() else {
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
            return self
                .say("дополнение не вставлено: правка сервера задевает набранное слово".into());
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
        if !self.apply(Command::Replace(all), Follow::Stay) {
            return;
        }
        let at = |offset| shifted(word, &text[..crate::search::fuzzy::byte(&text, offset)]);
        let (from, to) = item.caret.unwrap_or((text.chars().count(), 0));
        self.apply_silently(place(at(from), false), Follow::Reveal);
        if to > from {
            self.apply_silently(place(at(to), true), Follow::Stay);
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
struct Typing {
    before: String,
    start: usize,
    prefix: String,
}

impl Typing {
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

/// Фразы кода, которые сокращает набранное `prefix` (`pf` - `public function`, `prf` -
/// `private function` и `protected function`): каждое слово фразы начинается со своего куска
/// сокращения. Фразы - подряд идущие слова из строчных букв в начале строк открытых файлов;
/// чаще встречающиеся идут выше, строки с тем же отступом, что у курсора, весят втрое.
/// Только в начале строки: `before` - текст строки до курсора. Фразы неактивных вкладок
/// берутся из `phrasing` и считаются заново, только когда их текст изменился, фразы активной -
/// когда курсор ушёл на другую строку или число строк изменилось.
fn phrases(
    tabs: &[Editor],
    active: usize,
    phrasing: &mut Phrasing,
    before: &str,
    prefix: &str,
) -> Vec<Item> {
    let indent = before.len() - prefix.len();
    let at_start = before[..indent].chars().all(char::is_whitespace);
    let letters = prefix.chars().all(|sign| sign.is_ascii_lowercase());
    if !at_start || !letters || !(2..=ABBREVIATION).contains(&prefix.len()) {
        return Vec::new();
    }
    let table = |editor: &Editor, lines: std::ops::Range<usize>, skip: Option<usize>| {
        let buffer = editor.buffer();
        let mut table = Table::new();
        for line in lines.filter(|&line| Some(line) != skip) {
            tally(&mut table, &buffer.line(line, 0..buffer.line_len(line)));
        }

        table
    };
    let tables = &mut phrasing.tables;
    tables.retain(|path, _| tabs.iter().any(|editor| editor.buffer().path() == path));
    let mut all = Vec::with_capacity(tabs.len());
    for (index, editor) in tabs.iter().enumerate() {
        let buffer = editor.buffer();
        if index == active {
            let key = near(editor);
            let found = match &phrasing.near {
                Some((known, found)) if *known == key => Arc::clone(found),
                _ => {
                    let middle = key.1;
                    let lines = middle.saturating_sub(NEAR)..(middle + NEAR).min(key.2);
                    let found = Arc::new(table(editor, lines, Some(middle)));
                    phrasing.near = Some((key, Arc::clone(&found)));
                    found
                }
            };
            all.push(found);
            continue;
        }
        let revision = buffer.revision();
        let known = tables
            .get(buffer.path())
            .filter(|(known, _)| *known == revision);
        let found = match known {
            Some((_, found)) => Arc::clone(found),
            None => {
                let found = Arc::new(table(editor, 0..NEAR.min(buffer.line_count()), None));
                tables.insert(buffer.path().to_owned(), (revision, Arc::clone(&found)));
                found
            }
        };
        all.push(found);
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (phrase, indents) in all.iter().flat_map(|table| table.iter()) {
        let words: Vec<&str> = phrase.split(' ').collect();
        if !abbreviates(prefix, &words) {
            continue;
        }
        let weight = |(&at, &count): (&usize, &usize)| if at == indent { 3 * count } else { count };
        *counts.entry(phrase).or_default() += indents.iter().map(weight).sum::<usize>();
    }
    let mut found: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(phrase, count)| (phrase.to_owned(), count))
        .collect();
    found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    found
        .into_iter()
        .take(5)
        .map(|(phrase, _)| Item {
            label: phrase.clone(),
            hint: String::new(),
            filter: phrase.clone(),
            text: phrase,
            caret: None,
            from: None,
            keyword: true,
            phrase: true,
            kind: None,
            edits: Vec::new(),
        })
        .collect()
}

/// Добавляет в `table` фразы строки `text`: подряд идущие слова из строчных букв в её начале,
/// от двух слов.
fn tally(table: &mut Table, text: &str) {
    let body = text.trim_start();
    let indent = text.len() - body.len();
    let mut phrase = String::new();
    let words = body
        .split(' ')
        .take_while(|word| !word.is_empty() && word.chars().all(|sign| sign.is_ascii_lowercase()));
    for (index, word) in words.enumerate() {
        if index > 0 {
            phrase.push(' ');
        }
        phrase.push_str(word);
        if index > 0 {
            *table
                .entry(phrase.clone())
                .or_default()
                .entry(indent)
                .or_default() += 1;
        }
    }
}

/// Делится ли `abbreviation` на непустые куски, с которых по порядку начинаются все `words`.
fn abbreviates(abbreviation: &str, words: &[&str]) -> bool {
    let Some((word, rest)) = words.split_first() else {
        return abbreviation.is_empty();
    };
    (1..=abbreviation.len().min(word.len()))
        .filter(|&take| word.starts_with(&abbreviation[..take]))
        .any(|take| abbreviates(&abbreviation[take..], rest))
}

/// Строки вокруг курсора вкладки `editor`.
fn near(editor: &Editor) -> NearKey {
    let buffer = editor.buffer();

    (
        buffer.path().to_owned(),
        editor.cursor().line,
        buffer.line_count(),
    )
}

/// Варианты без языкового сервера: слова файла рядом с курсором, начинающиеся с набранного.
/// Слова строк вокруг строки курсора берутся из `cache`, строки курсора - заново.
fn words(
    editor: &Editor,
    prefix: &str,
    cache: &mut Option<(NearKey, Arc<Vec<String>>)>,
) -> Vec<Item> {
    if prefix.chars().count() < 2 {
        return Vec::new();
    }
    let buffer = editor.buffer();
    let key = near(editor);
    let line = key.1;
    let around = match cache {
        Some((known, around)) if *known == key => Arc::clone(around),
        _ => {
            let lines = line.saturating_sub(NEAR)..(line + NEAR).min(key.2);
            let mut seen = HashSet::new();
            for index in lines.filter(|&index| index != line) {
                let text = buffer.line(index, 0..buffer.line_len(index));
                for word in text.split(|sign: char| !is_word(sign)) {
                    if !word.is_empty() && !seen.contains(word) {
                        seen.insert(word.to_owned());
                    }
                }
            }
            let around = Arc::new(seen.into_iter().collect::<Vec<_>>());
            *cache = Some((key, Arc::clone(&around)));
            around
        }
    };
    let wanted: Vec<char> = prefix.chars().flat_map(char::to_lowercase).collect();
    // Начинается ли слово с набранного без учёта регистра - без строк на каждое слово.
    let starts = |word: &str| {
        let mut letters = word.chars().flat_map(char::to_lowercase);
        wanted.iter().all(|sign| letters.next() == Some(*sign))
    };
    let own = buffer.line(line, 0..buffer.line_len(line));
    let own = own.split(|sign: char| !is_word(sign));
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for word in (around.iter().map(String::as_str)).chain(own) {
        if word.len() > prefix.len() && starts(word) && seen.insert(word) {
            found.push(word.to_owned());
        }
    }
    // Сначала совпавшие с регистром набранного, затем короткие.
    let rank = |word: &String| (!word.starts_with(prefix), word.len());
    found.sort_by(|one, other| rank(one).cmp(&rank(other)).then_with(|| one.cmp(other)));

    found
        .into_iter()
        .map(|word| Item {
            label: word.clone(),
            hint: String::new(),
            filter: word.clone(),
            text: word,
            caret: None,
            from: None,
            keyword: false,
            phrase: false,
            kind: None,
            edits: Vec::new(),
        })
        .collect()
}

/// Варианты из ответа языкового сервера на `textDocument/completion`: список или объект со
/// списком в `items`, по порядку `sortText`.
fn items(result: &Value) -> Vec<Item> {
    let list = result
        .get("items")
        .unwrap_or(result)
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut sorted: Vec<&Value> = list.iter().collect();
    let order = |item: &Value| {
        let text = item.get("sortText").or_else(|| item.get("label"));

        text.and_then(Value::as_str).unwrap_or_default().to_owned()
    };
    sorted.sort_by_cached_key(|item| order(item));

    sorted.into_iter().filter_map(item).collect()
}

fn item(value: &Value) -> Option<Item> {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    let label = text("label")?.to_owned();
    let edit = value.get("textEdit");
    let raw = edit
        .and_then(|edit| edit.get("newText"))
        .and_then(Value::as_str)
        .or_else(|| text("insertText"))
        .unwrap_or(&label);
    let (insert, caret) = match value.get("insertTextFormat").and_then(Value::as_u64) {
        Some(2) => snippet(raw),
        _ => (raw.to_owned(), None),
    };
    let range = |range: &Value| {
        let point = |name: &str| {
            let point = range.get(name)?;
            let number = |key: &str| Some(point.get(key)?.as_u64()? as usize);

            Some(Cursor {
                line: number("line")?,
                column: number("character")?,
            })
        };

        Some((point("start")?, point("end")?))
    };
    let from = edit
        .and_then(|edit| edit.get("range").or_else(|| edit.get("insert")))
        .and_then(range)
        .map(|(start, _)| start.column);
    let edits = value
        .get("additionalTextEdits")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|edit| {
            // Диапазон с концом раньше начала сервер прислать не вправе: такая правка отброшена.
            let (start, end) = range(edit.get("range")?).filter(|(start, end)| start <= end)?;

            Some((start, end, edit.get("newText")?.as_str()?.to_owned()))
        })
        .collect();
    // У класса, интерфейса и перечисления пояснение - пространство имён, у остальных - тип.
    let kind = value.get("kind").and_then(Value::as_u64);
    let space = value
        .pointer("/labelDetails/description")
        .and_then(Value::as_str)
        .filter(|_| matches!(kind, Some(7 | 8 | 13 | 22)));
    let hint: String = space
        .or_else(|| text("detail"))
        .unwrap_or_default()
        .chars()
        .take(40)
        .collect();

    Some(Item {
        filter: text("filterText").unwrap_or(&label).to_owned(),
        label,
        hint,
        text: insert,
        caret,
        from,
        // Вид 14 - ключевое слово.
        keyword: kind == Some(14),
        phrase: false,
        kind,
        edits,
    })
}

/// Текст шаблона вставки (`name($1)$0`, `${1:value}`) без меток и место курсора: первая
/// метка по порядку в тексте, с текстом-заполнителем - выделенным.
fn snippet(source: &str) -> (String, Option<(usize, usize)>) {
    let mut text = String::new();
    let mut caret = None;
    let mut signs = source.chars().peekable();
    let mut count = 0;
    while let Some(sign) = signs.next() {
        match sign {
            '\\' => {
                if let Some(next) = signs.next() {
                    text.push(next);
                    count += 1;
                }
            }
            '$' if signs.peek().is_some_and(char::is_ascii_digit) => {
                while signs.next_if(char::is_ascii_digit).is_some() {}
                caret.get_or_insert((count, count));
            }
            '$' if signs.peek() == Some(&'{') => {
                signs.next();
                while signs.next_if(char::is_ascii_digit).is_some() {}
                signs.next_if_eq(&':');
                let begin = count;
                // Заполнитель до закрывающей скобки; вложенные метки не разбираются.
                for inner in signs.by_ref() {
                    if inner == '}' {
                        break;
                    }
                    text.push(inner);
                    count += 1;
                }
                caret.get_or_insert((begin, count));
            }
            _ => {
                text.push(sign);
                count += 1;
            }
        }
    }
    // Курсор в самом конце вставки - там, где он и так встанет.
    let caret = caret.filter(|&(from, to)| from != count || to != count);

    (text, caret)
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
    use serde_json::json;

    use super::*;

    /// Открытый список дополнения и ждущий вопрос о вариантах у сервера-заглушки.
    fn completing() -> App {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php fo");
        let dir = crate::infra::util::TempDir::new("complete");
        let proxy = app
            .proxy
            .map(|(id, _): (u64, Option<Value>)| crate::app::Event::Stopped(id));
        let command: Vec<std::ffi::OsString> = vec!["sleep".into(), "30".into()];
        let server = crate::lsp::Server::start(&command, &dir, proxy).unwrap();
        let file = app.tabs[0].buffer().path().to_owned();
        let service = crate::lsp::language_servers::Service {
            server,
            ready: true,
            asked: std::collections::HashMap::from([(
                7,
                crate::lsp::language_servers::Asked::Complete(file.clone(), 0),
            )]),
            opened: std::collections::HashMap::new(),
            wanted: None,
            indexing: Default::default(),
            legend: Vec::new(),
            started: std::time::Instant::now(),
        };
        app.lsp.services.insert(command, service);
        let completing = Completing {
            file,
            line: 0,
            start: 6,
            items: Vec::new(),
            typed: "fo".into(),
        };
        app.menu = Some(Menu::completion(
            (0.0, 0.0),
            completing,
            &app.settings.theme,
        ));

        app
    }

    fn asking(app: &App) -> bool {
        (app.lsp.services.values()).any(|service| !service.asked.is_empty())
    }

    #[test]
    fn every_way_of_closing_completion_cancels_the_question() {
        let mut app = completing();
        app.close_menu();
        assert!(app.menu.is_none() && !asking(&app));
        // Повторное нажатие на место, открывшее список.
        let mut app = completing();
        app.mouse.hot = crate::paint::Target::Footer;
        app.opener = Some((
            crate::chrome::toggle_buttons::Source::Footer,
            crate::chrome::toggle_buttons::Opened::Menu,
        ));
        app.toggling(|_| panic!("нажатие не должно сработать"));
        assert!(app.menu.is_none() && !asking(&app));
        // Окошко поверх списка.
        let mut app = completing();
        app.ask_trash(PathBuf::from("/x"), false);
        assert!(app.menu.is_none() && !asking(&app));
        // Другое меню вместо списка.
        let mut app = completing();
        app.open_menu();
        assert!(!asking(&app));
    }

    /// Время фраз и слов на букву в UI-потоке:
    /// `PEPE_COMPLETE_FILE=<файл> cargo test --release -- --ignored --nocapture phrase_`.
    #[test]
    #[ignore = "нужен файл на диске"]
    fn phrase_and_word_time_per_letter() {
        let Ok(file) = std::env::var("PEPE_COMPLETE_FILE") else {
            return;
        };
        let mut editor = Editor::new(pepe_core::Buffer::open(std::path::Path::new(&file)).unwrap());
        let middle = editor.buffer().line_count() / 2;
        let cursor = Cursor {
            line: middle,
            column: 0,
        };
        editor.apply(pepe_core::Command::Place {
            cursor,
            select: false,
        });
        let tabs = [editor];
        let measure = |name: &str, work: &dyn Fn(&str)| {
            let mut times: Vec<f64> = ["pu", "pub", "publ", "pf", "prf", "re"]
                .iter()
                .flat_map(|prefix| std::iter::repeat_n(prefix, 50))
                .map(|prefix| {
                    let started = std::time::Instant::now();
                    work(prefix);
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let (median, p99) = (times[times.len() / 2], times[times.len() * 99 / 100]);
            println!("{name}: медиана {median:.3} мс, p99 {p99:.3} мс");
        };
        let phrase = |phrasing: &mut Phrasing, prefix: &str| {
            let before = format!("    {prefix}");
            std::hint::black_box(phrases(&tabs, 0, phrasing, &before, prefix));
        };
        measure(
            "фразы, первая буква в строке",
            &|prefix| {
                phrase(&mut Phrasing::default(), prefix);
            },
        );
        let warm = std::cell::RefCell::new(Phrasing::default());
        phrase(&mut warm.borrow_mut(), "pu");
        measure("фразы, следующие буквы", &|prefix| {
            phrase(&mut warm.borrow_mut(), prefix);
        });
        measure(
            "слова, первая буква в строке",
            &|prefix| {
                std::hint::black_box(words(&tabs[0], prefix, &mut None));
            },
        );
        let warm = std::cell::RefCell::new(None);
        words(&tabs[0], "pu", &mut warm.borrow_mut());
        measure("слова, следующие буквы", &|prefix| {
            std::hint::black_box(words(&tabs[0], prefix, &mut warm.borrow_mut()));
        });
    }

    #[test]
    fn snippet_marks_become_text_and_a_caret() {
        assert_eq!(snippet("getAccountId()$0"), ("getAccountId()".into(), None));
        assert_eq!(snippet("send($1)$0"), ("send()".into(), Some((5, 5))));
        assert_eq!(
            snippet("push(${1:value})"),
            ("push(value)".into(), Some((5, 10)))
        );
        assert_eq!(snippet("a\\$b"), ("a$b".into(), None));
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
    fn server_answer_keeps_its_order_and_imports() {
        let answer = json!({"isIncomplete": true, "items": [
            {"label": "PublicIp", "kind": 7, "sortText": "b2", "insertText": "PublicIp",
             "labelDetails": {"description": "Integration\\Hook"},
             "additionalTextEdits": [{"range": {"start": {"line": 7, "character": 0},
                 "end": {"line": 7, "character": 0}}, "newText": "use Integration\\Hook\\PublicIp;\n"}]},
            {"label": "public", "kind": 14, "sortText": "3_043_public", "insertText": "public"},
        ]});
        let found = items(&answer);
        assert_eq!(found[0].label, "public");
        assert!(found[0].keyword);
        assert_eq!(found[1].hint, "Integration\\Hook");
        assert_eq!(found[1].edits[0].0, Cursor { line: 7, column: 0 });
        let backwards = json!({"items": [{"label": "A", "additionalTextEdits": [
            {"range": {"start": {"line": 7, "character": 0}, "end": {"line": 6, "character": 0}},
             "newText": "use A;\n"}]}]});
        assert!(items(&backwards)[0].edits.is_empty());
    }

    #[test]
    fn phrases_of_other_tabs_are_counted_once_per_text() {
        let place = crate::infra::util::TempDir::new("phrases");
        let (one, two) = (place.join("a.php"), place.join("b.php"));
        std::fs::write(&one, "\n    public function a\n").unwrap();
        std::fs::write(
            &two,
            "public function b\nprivate function c\nprivate function d\n",
        )
        .unwrap();
        let open = |path| Editor::new(pepe_core::Buffer::open(path).unwrap());
        let tabs = [open(&one), open(&two)];
        let mut phrasing = Phrasing::default();
        let labels = |phrasing: &mut _| {
            let found = phrases(&tabs, 0, phrasing, "    pf", "pf");
            found.into_iter().map(|item| item.label).collect::<Vec<_>>()
        };
        // Строка с отступом курсора весит втрое: "public function" (3 + 1) выше "private" (2).
        assert_eq!(
            labels(&mut phrasing),
            ["public function", "private function"]
        );
        let cached = Arc::clone(&phrasing.tables[&two].1);
        let near = Arc::clone(&phrasing.near.as_ref().unwrap().1);
        labels(&mut phrasing);
        assert!(Arc::ptr_eq(&cached, &phrasing.tables[&two].1));
        assert!(Arc::ptr_eq(&near, &phrasing.near.as_ref().unwrap().1));
        assert!(!phrasing.tables.contains_key(&one));
    }

    #[test]
    fn abbreviation_takes_a_piece_of_every_word() {
        assert!(abbreviates("pf", &["public", "function"]));
        assert!(abbreviates("prf", &["private", "function"]));
        assert!(abbreviates("prf", &["protected", "function"]));
        assert!(abbreviates("psf", &["public", "static", "function"]));
        assert!(!abbreviates("pf", &["public", "static", "function"]));
        assert!(!abbreviates("pfx", &["public", "function"]));
    }

    #[test]
    fn caret_after_inserted_lines() {
        let at = Cursor { line: 3, column: 4 };
        assert_eq!(shifted(at, "ab"), Cursor { line: 3, column: 6 });
        assert_eq!(shifted(at, "a\nbc"), Cursor { line: 4, column: 2 });
    }
}
