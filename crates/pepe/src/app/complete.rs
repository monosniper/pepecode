//! Автодополнение: список вариантов у курсора при наборе. Варианты даёт языковой сервер,
//! а без него - слова открытого файла.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use pepe_core::{Command, Cursor, Editor};
use serde_json::Value;
use winit::keyboard::{Key, NamedKey};

use super::{
    App, Follow,
    menu::{Kind, Menu},
};
use crate::lsp;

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

/// Кэш фраз дополнения.
#[derive(Default)]
pub(super) struct Phrasing {
    /// Последние найденные фразы и то, для чего они найдены.
    last: Option<(PhraseKey, Vec<Item>)>,
    /// Фразы показанных не активными вкладок по пути: для ревизии текста.
    tables: HashMap<PathBuf, (u64, Arc<Table>)>,
}

/// Вариант дополнения.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Item {
    pub(super) label: String,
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
    /// Правки в других местах файла (импорт класса): начало, конец и текст.
    edits: Vec<(Cursor, Cursor, String)>,
}

/// Открытый список дополнения.
pub(super) struct Completing {
    file: PathBuf,
    line: usize,
    /// Колонка начала набираемого слова.
    start: usize,
    /// Все подходящие варианты по порядку строк меню.
    items: Vec<Item>,
}

impl App {
    /// Набран текст или стёрт символ: список дополнения открывается, сужается или закрывается,
    /// а языковому серверу уходит вопрос о вариантах. `typed` - набранный текст.
    pub(super) fn complete(&mut self, typed: Option<&str>) {
        // ponytail: в предпросмотре поиска по проекту список дополнения не показывается: он встал
        // бы у курсора основного редактора; привязать к области предпросмотра, если понадобится.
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
        let dot = self.language(self.active) != Some(crate::syntax::Language::Php);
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
            items = words(&self.tabs[self.active], prefix);
        }
        self.show_completion(file, items, typing);
    }

    /// Ответ языкового сервера о вариантах для файла `file` в состоянии текста `state`.
    pub(super) fn completed(&mut self, file: PathBuf, state: u64, result: &Value) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        // Ответ о тексте, который с тех пор правили, устарел: на новый текст уже спросили.
        if editor.buffer().path() != file || editor.buffer().revision() != state {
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
                    &mut self.phrasing.tables,
                    &before,
                    &prefix,
                );
                self.phrasing.last = Some((key, found.clone()));
                found
            }
        };
        let items: Vec<Item> = found.into_iter().chain(items).collect();
        let line = cursor.line;
        if items.is_empty() {
            return self.close_completion();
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
        };
        self.menu = Some(Menu::completion(at, completing));
        self.redraw();
    }

    pub(super) fn close_completion(&mut self) {
        if self.menu.take_if(|menu| menu.completing()).is_some() {
            self.redraw();
        }
    }

    /// Список дополнения закрыт клавишей: ответ на прежний вопрос его уже не откроет.
    fn drop_completion(&mut self) {
        self.cancel(|asked| matches!(asked, super::servers::Asked::Complete(..)));
        self.redraw();
    }

    /// Клавиша при открытом списке дополнения; `plain` - без Ctrl, Alt и Super. `false` -
    /// клавиша идёт в текст как обычно: буква слова и Backspace оставляют список открытым,
    /// и он сужается по набранному, остальные его закрывают.
    pub(super) fn completion_key(&mut self, key: &Key, plain: bool) -> bool {
        let Some(mut menu) = self.menu.take() else {
            return false;
        };
        let Kind::Completion(completing) = &mut menu.kind else {
            self.menu = Some(menu);

            return false;
        };
        let (count, picked) = (completing.items.len(), menu.picked);
        menu.picked = match pick(key, plain) {
            Pick::Step(step) => (picked + count).wrapping_add_signed(step) % count,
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
                self.drop_completion();

                return true;
            }
            Pick::Close => {
                self.drop_completion();

                return false;
            }
        };
        menu.scroll.show(menu.picked, super::menu::FEW);
        self.menu = Some(menu);
        self.redraw();

        true
    }

    /// Вставляет вариант из строки `row` списка, а без неё - выбранный.
    pub(super) fn insert_completion(&mut self, menu: Menu, row: Option<usize>) {
        let Kind::Completion(completing) = menu.kind else {
            return;
        };
        let Some(item) = completing.items.get(row.unwrap_or(menu.picked)) else {
            return;
        };
        let Some(editor) = self.tabs.get(self.active) else {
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
        let mut edits: Vec<(Cursor, Cursor, String)> = (item.edits.iter())
            .map(|(start, end, text)| (chars(*start), chars(*end), text.clone()))
            .collect();
        edits.sort_by_key(|(start, ..)| std::cmp::Reverse((start.line, start.column)));
        let mut word = Cursor {
            line: cursor.line,
            column: from.unwrap_or(completing.start).min(cursor.column),
        };
        let mut end = cursor;
        let at = |cursor: Cursor| (cursor.line, cursor.column);
        let touches = |(start, stop, _): &(Cursor, Cursor, String)| {
            at(*start) < at(end) && at(*stop) > at(word)
        };
        if edits.iter().any(touches) {
            return self
                .say("дополнение не вставлено: правка сервера задевает набранное слово".into());
        }
        for edit in &edits {
            let (start, stop, text) = edit;
            self.act(place(*start, false), Follow::Stay);
            self.act(place(*stop, true), Follow::Stay);
            self.act(Command::Insert(text.clone()), Follow::Stay);
            // Правка за курсором слово не сдвигает, даже вставка прямо у курсора.
            if at(*stop) <= at(word) {
                (word, end) = (moved(word, edit), moved(end, edit));
            }
        }
        let (line, mut start) = (word.line, word.column);
        // Переменная PHP вставляется со знаком `$`, который уже набран перед словом.
        let typed = self.tabs[self.active].buffer().line(line, 0..start);
        if from.is_none() && item.text.starts_with('$') && typed.ends_with('$') {
            start -= 1;
        }
        let text = match item.keyword {
            true => format!("{} ", item.text),
            false => item.text.clone(),
        };
        self.act(
            place(
                Cursor {
                    line,
                    column: start,
                },
                false,
            ),
            Follow::Stay,
        );
        self.act(place(end, true), Follow::Stay);
        self.act(Command::Insert(text.clone()), Follow::Reveal);
        if let Some((from, to)) = item.caret {
            let at = |offset| {
                shifted(
                    Cursor {
                        line,
                        column: start,
                    },
                    &text[..crate::fuzzy::byte(&text, offset)],
                )
            };
            self.act(place(at(from), false), Follow::Stay);
            if to > from {
                self.act(place(at(to), true), Follow::Stay);
            }
        }
        self.redraw();
    }
}

impl Menu {
    fn completion(at: (f64, f64), completing: Completing) -> Self {
        let rows = rows(&completing);

        Self::new(at, rows, Kind::Completion(completing))
    }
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
    /// Выбор сдвигается на столько строк.
    Step(isize),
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
    let word = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|sign| sign.is_alphanumeric() || sign == '_' || sign == '$')
    };
    match key {
        Key::Named(NamedKey::ArrowDown) => Pick::Step(1),
        Key::Named(NamedKey::ArrowUp) => Pick::Step(-1),
        Key::Named(NamedKey::Enter | NamedKey::Tab) => Pick::Insert,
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
        item.hint != PHRASE
            && matches(&item.filter, prefix)
            && item.filter.trim_start_matches('$') != prefix
    });
}

fn place(cursor: Cursor, select: bool) -> Command {
    Command::Place { cursor, select }
}

/// Строки меню: подпись и пояснение варианта.
fn rows(completing: &Completing) -> Vec<(String, String)> {
    (completing.items.iter())
        .map(|item| (item.label.clone(), item.hint.clone()))
        .collect()
}

/// Длина в символах слова, которое стоит перед курсором (текст строки до него - `before`).
fn word_before(before: &str) -> usize {
    before
        .chars()
        .rev()
        .take_while(|sign| sign.is_alphanumeric() || *sign == '_')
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

    crate::fuzzy::find(prefix, filter)
        .is_some_and(|found| found.marks.first().is_none_or(|&(from, _)| from == 0))
}

/// Фразы кода, которые сокращает набранное `prefix` (`pf` - `public function`, `prf` -
/// `private function` и `protected function`): каждое слово фразы начинается со своего куска
/// сокращения. Фразы - подряд идущие слова из строчных букв в начале строк открытых файлов;
/// чаще встречающиеся идут выше, строки с тем же отступом, что у курсора, весят втрое.
/// Только в начале строки: `before` - текст строки до курсора. Фразы неактивных вкладок
/// берутся из `tables` и считаются заново, только когда их текст изменился.
fn phrases(
    tabs: &[Editor],
    active: usize,
    tables: &mut HashMap<PathBuf, (u64, Arc<Table>)>,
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
    tables.retain(|path, _| tabs.iter().any(|editor| editor.buffer().path() == path));
    let mut all = Vec::with_capacity(tabs.len());
    for (index, editor) in tabs.iter().enumerate() {
        let buffer = editor.buffer();
        if index == active {
            let middle = editor.cursor().line;
            let lines = middle.saturating_sub(NEAR)..(middle + NEAR).min(buffer.line_count());
            all.push(Arc::new(table(editor, lines, Some(middle))));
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
            hint: PHRASE.into(),
            filter: phrase.clone(),
            text: phrase,
            caret: None,
            from: None,
            keyword: true,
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

/// Варианты без языкового сервера: слова файла рядом с курсором, начинающиеся с набранного.
fn words(editor: &Editor, prefix: &str) -> Vec<Item> {
    if prefix.chars().count() < 2 {
        return Vec::new();
    }
    let buffer = editor.buffer();
    let line = editor.cursor().line;
    let lines = line.saturating_sub(NEAR)..(line + NEAR).min(buffer.line_count());
    let wanted: Vec<char> = prefix.chars().flat_map(char::to_lowercase).collect();
    // Начинается ли слово с набранного без учёта регистра - без строк на каждое слово.
    let starts = |word: &str| {
        let mut letters = word.chars().flat_map(char::to_lowercase);
        wanted.iter().all(|sign| letters.next() == Some(*sign))
    };
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for index in lines {
        let text = buffer.line(index, 0..buffer.line_len(index));
        let split = text.split(|sign: char| !sign.is_alphanumeric() && sign != '_');
        for word in split {
            if word.len() > prefix.len() && starts(word) && seen.insert(word.to_owned()) {
                found.push(word.to_owned());
            }
        }
    }
    // Сначала совпавшие с регистром набранного, затем короткие.
    found.sort_by_key(|word| (!word.starts_with(prefix), word.len()));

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
        assert_eq!(pick(&Key::Named(NamedKey::ArrowUp), true), Pick::Step(-1));
        assert_eq!(pick(&Key::Named(NamedKey::Tab), true), Pick::Insert);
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
                edits: Vec::new(),
            })
            .collect()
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
        let place = std::env::temp_dir().join(format!("pepe-phrases-{}", std::process::id()));
        std::fs::create_dir_all(&place).unwrap();
        let (one, two) = (place.join("a.php"), place.join("b.php"));
        std::fs::write(&one, "\n    public function a\n").unwrap();
        std::fs::write(
            &two,
            "public function b\nprivate function c\nprivate function d\n",
        )
        .unwrap();
        let open = |path| Editor::new(pepe_core::Buffer::open(path).unwrap());
        let tabs = [open(&one), open(&two)];
        let mut tables = HashMap::new();
        let labels = |tables: &mut _| {
            let found = phrases(&tabs, 0, tables, "    pf", "pf");
            found.into_iter().map(|item| item.label).collect::<Vec<_>>()
        };
        // Строка с отступом курсора весит втрое: "public function" (3 + 1) выше "private" (2).
        assert_eq!(labels(&mut tables), ["public function", "private function"]);
        let cached = Arc::clone(&tables[&two].1);
        labels(&mut tables);
        assert!(Arc::ptr_eq(&cached, &tables[&two].1));
        assert!(!tables.contains_key(&one));
        std::fs::remove_dir_all(&place).unwrap();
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
