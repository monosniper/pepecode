//! Автодополнение: список вариантов у курсора при наборе. Варианты даёт языковой сервер,
//! а без него - слова открытого файла.

use std::path::PathBuf;

use lsp_types::CompletionItemKind as K;
use pepe_core::{Command, Cursor, Editor, is_word};
use pepe_ui::keys::Act;

use crate::chrome::menu::{Kind, Menu};
use crate::text::{CountNoun, Phrase};

pub(crate) mod insert;
pub(crate) mod server;
pub(crate) mod words;

use words::PHRASE;
pub(crate) use words::PhraseCache;

/// Вариант дополнения.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Item {
    pub(crate) label: String,
    pub(crate) hint: String,
    /// Текст, по которому вариант сравнивается с набранным.
    pub(crate) filter: String,
    /// Что встаёт вместо набранного начала слова.
    pub(crate) text: String,
    /// Где встаёт курсор после вставки: от и до (выделение) в символах от начала `text`.
    pub(crate) caret: Option<(usize, usize)>,
    /// Колонка, с которой заменяется набранное, если сервер назвал её сам.
    pub(crate) from: Option<usize>,
    /// Ключевое слово: после него ставится пробел.
    pub(crate) keyword: bool,
    /// Фраза кода, развёрнутая из сокращения.
    pub(crate) phrase: bool,
    /// Вид по языковому серверу; у слов файла его нет.
    pub(crate) kind: Option<K>,
    /// Правки в других местах файла (импорт класса): начало, конец и текст.
    pub(crate) edits: Vec<(Cursor, Cursor, String)>,
}

/// Открытый список дополнения.
#[derive(Debug)]
pub(crate) struct Completing {
    pub(crate) file: PathBuf,
    pub(crate) line: usize,
    /// Колонка начала набираемого слова.
    pub(crate) start: usize,
    /// Все подходящие варианты по порядку строк меню.
    pub(crate) items: Vec<Item>,
    /// Набранное начало слова: его буквы подчёркнуты в вариантах.
    pub(crate) typed: String,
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

impl Menu {
    pub(crate) fn completion(
        at: (f64, f64),
        completing: Completing,
        theme: &crate::theme::Theme,
    ) -> Self {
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
pub(crate) fn word_end(line: &str, column: usize) -> usize {
    column
        + line
            .chars()
            .skip(column)
            .take_while(|&sign| is_word(sign))
            .count()
}

/// Строка до курсора, колонка начала набираемого слова и набранное начало слова.
pub(crate) struct TypedPrefix {
    pub(crate) before: String,
    pub(crate) start: usize,
    pub(crate) prefix: String,
}

impl TypedPrefix {
    pub(crate) fn of(editor: &Editor) -> Self {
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
pub(crate) enum Pick {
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

/// Действие `act` при открытом списке; `typed` - набранное без Ctrl, Alt и Super, `modifier` -
/// нажат только модификатор.
pub(crate) fn pick(act: Option<Act>, typed: Option<&str>, modifier: bool) -> Pick {
    let word =
        |text: &str| !text.is_empty() && text.chars().all(|sign| is_word(sign) || sign == '$');
    match act {
        // Вариант принимает только Tab; Enter закрывает список и переводит строку.
        Some(Act::CompletionInsert) => Pick::Insert,
        _ if modifier => Pick::Keep,
        Some(Act::CommonCancel) => Pick::Drop,
        Some(Act::EditBackspace) => Pick::Narrow,
        _ if typed.is_some_and(word) => Pick::Narrow,
        _ => Pick::Close,
    }
}

/// Оставляет варианты, подходящие к набранному `prefix`, кроме уже набранного целиком
/// и фраз: фразы ищутся заново.
pub(crate) fn narrow(items: &mut Vec<Item>, prefix: &str) {
    items.retain(|item| {
        !item.phrase
            && matches(&item.filter, prefix)
            && item.filter.trim_start_matches('$') != prefix
    });
}

pub(crate) fn place(cursor: Cursor, select: bool) -> Command {
    Command::Place { cursor, select }
}

/// Строки меню: буква вида, подпись и пояснение варианта.
fn rows(
    completing: &Completing,
    theme: &crate::theme::Theme,
) -> Vec<crate::chrome::popup::msg::Item> {
    (completing.items.iter())
        .map(|item| {
            let hint = if item.phrase { PHRASE } else { &item.hint };
            let (letter, class, _) = kind_of(item);
            let color = class.map_or(theme.dim, |class| theme.syntax[class.index()]);

            crate::chrome::popup::msg::Item {
                text: item.label.clone(),
                sub: hint.to_owned(),
                sign: Some(crate::chrome::popup::msg::RowSign::Kind(letter, color)),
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
pub(crate) fn trigger(before: &str, typed: &str, dot: bool) -> bool {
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
pub(crate) fn moved(at: Cursor, (start, end, text): &(Cursor, Cursor, String)) -> Cursor {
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
pub(crate) fn shifted(at: Cursor, text: &str) -> Cursor {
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
    use crate::app::App;
    use crate::app::LspEvent;

    /// Окошко о несохранённых правках поверх.
    fn unsaved() -> crate::guard::msg::GuardMsg {
        let paths = vec![PathBuf::from("/x")];

        crate::guard::msg::GuardMsg::Unsaved { paths, exit: false }
    }

    /// Открытый список дополнения и ждущий вопрос о вариантах у сервера-заглушки.
    fn completing() -> App {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php fo");
        let dir = crate::infra::util::TempDir::new("complete");
        let proxy = app.proxy.map(|(id, _): (u64, Option<serde_json::Value>)| {
            crate::app::Event::Lsp(LspEvent::Stopped(id))
        });
        let command: Vec<std::ffi::OsString> = vec!["sleep".into(), "30".into()];
        let server = crate::lsp::Server::start(&command, &dir, proxy).unwrap();
        let file = app.parts.panes[0].to_owned();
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
        app.parts.lsp.add_service(command, service);
        let menu = Menu::completion((0.0, 0.0), every(), &app.parts.config.settings().theme);
        crate::app::tests::open_list(&mut app, menu);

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
        app.parts.lsp.asking()
    }

    #[test]
    fn every_way_of_closing_completion_cancels_the_question() {
        use crate::chrome::toggle_buttons::{OpenOverlay, Source};
        let mut app = completing();
        crate::app::tests::close_list(&mut app);
        assert!(app.parts.popup.menu().is_none() && !asking(&app));
        // Повторное нажатие на место, открывшее список.
        let mut app = completing();
        app.parts.mouse.set_hot(crate::paint::Target::Footer);
        let opened = OpenOverlay::Completion(app.parts.popup.opened().unwrap());
        app.parts.chrome.set_opener(Source::Footer, opened);
        app.toggling(|_| panic!("нажатие не должно сработать"));
        assert!(app.parts.popup.menu().is_none() && !asking(&app));
        // Окошко поверх списка.
        let mut app = completing();
        app.send(unsaved());
        assert!(app.parts.popup.menu().is_none() && !asking(&app));
        // Другое меню вместо списка.
        let mut app = completing();
        let (pane, text) = (crate::paint::Zone::Pane, crate::paint::Target::Text);
        crate::app::tests::right_click(&mut app, pane, text);
        assert!(!asking(&app));
    }

    #[test]
    fn closed_completion_leaves_buttons_toggling() {
        use crate::chrome::toggle_buttons::{OpenOverlay, Source};
        use crate::paint::{Target, Zone};
        let ways: [fn(&mut App); 5] = [
            crate::app::tests::close_list,
            App::fold_completion,
            |app| crate::app::tests::choose_row(app, None),
            |app| {
                crate::app::tests::press(app, "Esc");
            },
            |app| app.send(unsaved()),
        ];
        for close in ways {
            let mut app = completing();
            let opened = OpenOverlay::Completion(app.parts.popup.opened().unwrap());
            app.parts.chrome.set_opener(Source::Footer, opened);
            close(&mut app);
            assert!(app.parts.popup.menu().is_none());
            // Кнопка, открывшая закрытый список, снова срабатывает.
            app.parts.mouse.set_hot(Target::Footer);
            let mut acted = false;
            app.toggling(|_| acted = true);
            assert!(acted);
        }
        // Дополнение встаёт вместо меню, открытого вкладкой: вкладка снова открывает своё меню,
        // и повторное нажатие его закрывает.
        let mut app = completing();
        crate::app::tests::right_click(&mut app, Zone::Tabs, Target::Tab(0, false));
        let opened = app.parts.popup.opened();
        assert!(
            app.parts.chrome.opener() == opened.map(|at| (Source::Tab(0), OpenOverlay::Menu(at)))
        );
        let menu = Menu::completion((0.0, 0.0), every(), &app.parts.config.settings().theme);
        crate::app::tests::open_list(&mut app, menu);
        app.right_press();
        assert!(
            app.parts
                .popup
                .menu()
                .is_some_and(|menu| !menu.completing())
        );
        app.right_press();
        assert!(app.parts.popup.menu().is_none() && app.parts.chrome.opener().is_none());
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
        assert_eq!(pick(None, Some("a"), false), Pick::Narrow);
        assert_eq!(pick(None, Some("_"), false), Pick::Narrow);
        assert_eq!(pick(None, Some("$"), false), Pick::Narrow);
        assert_eq!(pick(Some(Act::EditBackspace), None, false), Pick::Narrow);
        assert_eq!(pick(None, None, false), Pick::Close);
        assert_eq!(pick(None, Some("("), false), Pick::Close);
        assert_eq!(pick(Some(Act::CaretLeft), None, false), Pick::Close);
        assert_eq!(pick(Some(Act::CommonCancel), None, false), Pick::Drop);
        assert_eq!(pick(Some(Act::CompletionInsert), None, false), Pick::Insert);
        assert_eq!(pick(Some(Act::EditNewline), None, false), Pick::Close);
        assert_eq!(word_end("$this->rev", 10), 10);
        assert_eq!(word_end("$this->revoked();", 10), 14);
        assert_eq!(word_end("строка", 2), 6);
        assert_eq!(pick(None, None, true), Pick::Keep);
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
