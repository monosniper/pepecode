//! Автодополнение (C12): список вариантов у курсора при наборе. Варианты даёт языковой сервер
//! по вопросу `Complete`, а без него - слова открытого файла; список показывает `Popup` по
//! вопросу `Hints`, выбор встаёт правкой `Texts`.

use std::path::PathBuf;

use lsp_types::CompletionItemKind as K;
use pepe_core::{Change, Command, Cursor, Snapshot, is_word};

use crate::app::{Answer, Cx, Fx, Part, ask::Ticket};
use crate::chrome::notice::msg::NoticeMsg;
use crate::chrome::popup::{
    Popup,
    msg::{MenuView, PopupAnswer, PopupMsg},
};
use crate::editor::texts::msg::{Caret, CaretCause, Doc, ScrollAfter, TextsMsg};
use crate::lang::hints::{Asked, Hints};
use crate::lang::syntax::Language;
use crate::lsp::msg::{Cancelled, Kind, ServersAnswer, ServersMsg, Why};
use crate::text::{CountNoun, Phrase, Text, t};
use insert::{Insertion, insertion};

mod insert;
mod server;
mod words;

use words::{PHRASE, PhraseCache};

/// Вариант дополнения.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    label: String,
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

/// Список дополнения у `Popup`: файл, строка, начало слова, варианты по порядку строк.
#[derive(Debug)]
struct Completing {
    file: PathBuf,
    line: usize,
    start: usize,
    items: Vec<Item>,
}

/// Ждущий вопрос о вариантах, свой список у `Popup`, вставка до своей правки, кэш фраз и слов.
#[derive(Debug, Default)]
pub(crate) struct Completion {
    asked: Option<Ticket>,
    menu: Option<(Ticket, Completing)>,
    inserting: Option<Inserting>,
    phrasing: PhraseCache,
}

/// Вставка в текст (путь, номер): номер её правки и места курсора после неё.
#[derive(Debug)]
struct Inserting(PathBuf, u64, Option<u64>, (Cursor, Option<Cursor>));

impl Hints {
    /// Набор или стирание у курсора `caret` (C12 шаги 1-3): свой список снят или прежние варианты
    /// строки сужаются по набранному (без языка - слова файла), затем вопрос серверам.
    pub(super) fn complete(&mut self, caret: &Caret, cx: &Cx, fx: &mut Fx<Self>) {
        let CaretCause::Typed(typed) = &caret.cause else {
            return;
        };
        let held = (self.docs.get(&caret.path))
            .filter(|held| !caret.peek && caret.selection.is_none() && held.doc.supported);
        let Some(doc) = held.map(|held| held.doc.clone()) else {
            return self.close_completion(fx);
        };
        let (before, _, prefix) = typing(&doc.snapshot, caret.caret);
        let dot = doc.language != Some(Language::Php);
        let triggered = matches!(typed.as_deref(), Some(typed) if trigger(&before, typed, dot));
        if prefix.is_empty() && !triggered || typed.is_none() && self.completion.menu.is_none() {
            return self.close_completion(fx);
        }
        let (asking, line) = (doc.parsed_as().is_some(), caret.caret.line);
        let items = match asking {
            // Пока ответа нет, открытый список этой строки сужается по набранному.
            true => (self.completion.menu.as_mut())
                .filter(|(_, own)| own.file == doc.path && own.line == line)
                .map(|(_, own)| std::mem::take(&mut own.items))
                .unwrap_or_default(),
            false => words::words(&doc.snapshot, line, &prefix, &mut self.completion.phrasing),
        };
        self.offer(&doc, caret.caret, items, cx, fx);
        if asking {
            self.ask_about(&doc.path, (Kind::Complete, caret.caret), false, fx);
        }
    }

    /// Варианты `items` у слова перед курсором `at` текста `doc` и фразы кода перед ними (C12
    /// шаг 3); нет их - свой список свёрнут, ждущий вопрос остаётся.
    fn offer(&mut self, doc: &Doc, at: Cursor, mut items: Vec<Item>, cx: &Cx, fx: &mut Fx<Self>) {
        let (before, start, prefix) = typing(&doc.snapshot, at);
        narrow(&mut items, &prefix);
        let texts: Vec<&Snapshot> = (self.docs.values())
            .map(|held| &held.doc.snapshot)
            .collect();
        let key = (doc.path.clone(), doc.revision, at.line, prefix.clone());
        let phrasing = &mut self.completion.phrasing;
        let found = words::phrases((&texts, &doc.path, at.line), phrasing, key, &before);
        let items: Vec<Item> = found.into_iter().chain(items).collect();
        if items.is_empty() {
            return self.fold(fx);
        }
        let summary = summary(&items);
        let completing = Completing {
            file: doc.path.clone(),
            line: at.line,
            start,
            items,
        };
        let menu = MenuView::completion(
            Cursor {
                column: start,
                ..at
            },
            prefix,
            summary,
        );
        let items = rows(&completing.items, &cx.settings.theme);
        let (ticket, asker) = fx.ask::<Popup>();
        self.asked.wait(ticket, Asked::Menu);
        self.completion.menu = Some((ticket, completing));
        fx.to(PopupMsg::Show { menu, items, asker });
    }

    /// Свой список снят (`Popup` ответит на него `Dismissed`, тот уже не свой).
    fn fold(&mut self, fx: &mut Fx<Self>) {
        if self.completion.menu.take().is_some() {
            fx.to(PopupMsg::Close);
        }
    }

    /// Свой список снят, ждущий вопрос отменён.
    fn close_completion(&mut self, fx: &mut Fx<Self>) {
        self.fold(fx);
        self.cancel_completion(fx);
    }

    /// Ждущий вопрос о вариантах снят: ответа на него не будет.
    fn cancel_completion(&mut self, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.completion.asked.take() {
            self.asked.take(ticket);
            let kind = Cancelled::Complete;
            fx.to(ServersMsg::Cancel { kind, ticket });
        }
    }

    /// Вопрос о вариантах с билетом `ticket` задан: прежний `Servers` отменяет сам.
    pub(super) fn completion_asked(&mut self, ticket: Ticket) {
        self.completion.asked = Some(ticket);
    }

    /// Ответ по билету `ticket` дополнения (C12 шаги 5, 6, 8, 11); не на нынешний вопрос или
    /// список - отброшен.
    pub(super) fn completed(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        match answer {
            Answer::Servers(answer) if self.completion.asked == Some(ticket) => {
                self.completion.asked = None;
                self.completion_items(*answer, cx, fx);
            }
            Answer::Popup(answer) => {
                let mine = |(menu, _): &mut (Ticket, Completing)| *menu == ticket;
                let Some((_, completing)) = self.completion.menu.take_if(mine) else {
                    return;
                };
                self.cancel_completion(fx);
                if let PopupAnswer::Chosen { item, .. } = *answer {
                    self.insert(&completing, item, fx);
                }
            }
            _ => {}
        }
    }

    /// Варианты сервера о тексте копии; сервер не готов или его нет - слова файла.
    fn completion_items(&mut self, answer: ServersAnswer, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(caret) = self.caret.clone() else {
            return;
        };
        let Some(doc) = (self.docs.get(&caret.path)).map(|held| held.doc.clone()) else {
            return;
        };
        let items = match answer {
            ServersAnswer::Completed(file, revision, result)
                if file == doc.path && revision == doc.revision =>
            {
                server::items(result)
            }
            ServersAnswer::Refused(Why::NoServer | Why::NotReady) => {
                let (_, _, prefix) = typing(&doc.snapshot, caret.caret);
                let phrasing = &mut self.completion.phrasing;
                words::words(&doc.snapshot, caret.caret.line, &prefix, phrasing)
            }
            _ => return,
        };
        self.offer(&doc, caret.caret, items, cx, fx);
    }

    /// Вставка варианта `item` списка `completing` правкой по номеру копии (C12 шаг 8).
    fn insert(&mut self, completing: &Completing, item: usize, fx: &mut Fx<Self>) {
        let Some(item) = completing.items.get(item) else {
            return;
        };
        let caret = self.caret.as_ref();
        let Some((held, cursor)) = caret.and_then(|it| Some((self.docs.get(&it.path)?, it.caret)))
        else {
            return;
        };
        let Some(insertion) = insertion(&held.doc.snapshot, cursor, completing, item) else {
            return;
        };
        let Ok(Insertion { all, word, text }) = insertion else {
            return fx.to(NoticeMsg::Show(t(Text::CompletionClash).into()));
        };
        let at = |offset| shifted(word, &text[..crate::search::fuzzy::byte(&text, offset)]);
        let (from, to) = item.caret.unwrap_or((text.chars().count(), 0));
        let (path, revision) = (held.doc.path.clone(), held.doc.revision);
        let places = (at(from), (to > from).then(|| at(to)));
        self.completion.inserting = Some(Inserting(path.clone(), revision, None, places));
        let (command, scroll) = (Command::Replace(all), ScrollAfter::Stay);
        fx.to(TextsMsg::at(path, revision, command, scroll));
    }

    /// Курсор `caret` правки вставки (C12 шаг 10): курсор - после вставленного или выделение.
    pub(super) fn inserted(&mut self, caret: &Caret, fx: &mut Fx<Self>) {
        let Some(Inserting(path, _, edit, (from, to))) = self.completion.inserting.take() else {
            return;
        };
        if path != caret.path || edit != Some(caret.revision) {
            return;
        }
        let (command, revision) = (place(from, false), caret.revision);
        fx.to(TextsMsg::at(
            path.clone(),
            revision,
            command,
            ScrollAfter::Reveal,
        ));
        if let Some(to) = to {
            fx.to(TextsMsg::at(
                path,
                revision,
                place(to, true),
                ScrollAfter::Stay,
            ));
        }
    }

    /// `Reset(part)`: список `Popup` снят, как `Dismissed`; вопрос `Servers` забыт.
    pub(super) fn completion_reset(&mut self, part: Part, fx: &mut Fx<Self>) {
        match part {
            Part::Popup if self.completion.menu.take().is_some() => self.cancel_completion(fx),
            Part::Servers => self.completion.asked = None,
            _ => {}
        }
    }
}

impl Completion {
    /// Правка текста `doc` правками `changes`: начатая с номера вставки - её правка; другая -
    /// вставка забыта.
    pub(super) fn edited(&mut self, doc: &Doc, changes: &[Change]) {
        let Some(Inserting(path, revision, edit, _)) = &mut self.inserting else {
            return;
        };
        let from = changes.first().map(|change| change.from);
        match edit.is_none() && *path == doc.path && from == Some(*revision) {
            true => *edit = Some(doc.revision),
            false => self.inserting = None,
        }
    }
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

/// Сводка вариантов по видам в порядке первого появления: "4 метода · 1 константа".
fn summary(items: &[Item]) -> String {
    let mut counts: Vec<(CountNoun, usize)> = Vec::new();
    for counted in items.iter().map(|item| kind_of(item).2) {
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

/// Колонка конца слова, в котором стоит колонка `column` строки `line`.
fn word_end(line: &str, column: usize) -> usize {
    column
        + line
            .chars()
            .skip(column)
            .take_while(|&sign| is_word(sign))
            .count()
}

/// Строка до курсора `cursor` текста `text`, колонка начала набираемого слова и набранное
/// начало слова.
fn typing(text: &Snapshot, cursor: Cursor) -> (String, usize, String) {
    let before: String = text.line(cursor.line).chars().take(cursor.column).collect();
    let start = cursor.column - word_before(&before);
    let prefix = before.chars().skip(start).collect();

    (before, start, prefix)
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
fn rows(items: &[Item], theme: &crate::theme::Theme) -> Vec<crate::chrome::popup::msg::Item> {
    (items.iter())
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
    use crate::app::App;
    use crate::app::harness::Harness;
    use crate::app::tests::{close_list, press};
    use crate::lsp::language_servers::{
        PendingRequest,
        tests::{asked, serving},
    };

    /// Окошко о несохранённых правках поверх.
    fn unsaved() -> crate::guard::msg::GuardMsg {
        let paths = vec![PathBuf::from("/x")];

        crate::guard::msg::GuardMsg::Unsaved { paths }
    }

    fn complete(asked: &PendingRequest) -> bool {
        matches!(asked, PendingRequest::Complete(..))
    }

    fn list(app: &App) -> Option<&crate::chrome::popup::menu::Menu> {
        app.parts.popup.menu()
    }

    /// Номер открытого списка дополнения - как его помнит открывшая кнопка.
    fn opened(app: &App) -> crate::chrome::setup::toggle_buttons::OpenOverlay {
        let opened = app.parts.popup.opened().expect("список открыт");

        crate::chrome::setup::toggle_buttons::OpenOverlay::Completion(opened)
    }

    /// Ждёт ли сервер `command` вопроса о вариантах.
    fn asking(app: &App, command: &crate::lsp::Program) -> bool {
        !asked(app, command, complete).1.is_empty()
    }

    /// Открытый список дополнения в `a.php` (подложной сервер ответил на набор "fo") и ждущий
    /// вопрос о вариантах после набора "r": прогон и команда сервера.
    fn completing() -> (Harness, crate::lsp::Program) {
        let files = [("a.php", "<?php\nf")];
        let (mut h, command) = serving(&files, serde_json::json!({}), "inlay_hints = off\n");
        h.with_app(|app| {
            press(app, "Ctrl+End");
            press(app, "O");
            let (server, ids) = asked(app, &command, complete);
            let items = serde_json::json!([{"label": "foo"}, {"label": "format"}]);
            app.server_replied(server, serde_json::json!({"id": ids[0], "result": items}));
            press(app, "R");
            assert!(list(app).is_some() && asking(app, &command));
        });

        (h, command)
    }

    #[test]
    fn every_way_of_closing_completion_cancels_the_question() {
        use crate::chrome::setup::toggle_buttons::Source;
        let closed =
            |app: &App, command: &crate::lsp::Program| list(app).is_none() && !asking(app, command);
        let (mut h, command) = completing();
        h.with_app(|app| {
            close_list(app);
            assert!(closed(app, &command));
        });
        // Esc.
        let (mut h, command) = completing();
        h.with_app(|app| {
            press(app, "Esc");
            assert!(closed(app, &command));
        });
        // Повторное нажатие на место, открывшее список.
        let (mut h, command) = completing();
        h.with_app(|app| {
            app.parts.mouse.set_hot(crate::paint::Target::Footer);
            let opened = opened(app);
            app.parts.mouse.opener = Some((Source::Footer, opened));
            app.toggling(|_| panic!("нажатие не должно сработать"));
            assert!(closed(app, &command));
        });
        // Окошко поверх списка.
        let (mut h, command) = completing();
        h.with_app(|app| {
            app.send(unsaved());
            assert!(closed(app, &command));
        });
        // Другое меню вместо списка.
        let (mut h, command) = completing();
        h.with_app(|app| {
            let (pane, text) = (crate::paint::Zone::Pane, crate::paint::Target::Text);
            crate::app::tests::right_click(app, pane, text);
            assert!(!asking(app, &command));
        });
    }

    /// Свёрнутый без вариантов список вопроса не отменяет: ответ ещё может его открыть.
    #[test]
    fn folded_list_keeps_the_question_and_the_answer_opens_it() {
        let (mut h, command) = completing();
        h.with_app(|app| {
            press(app, "Z");
            assert!(list(app).is_none() && asking(app, &command));
            let (server, ids) = asked(app, &command, complete);
            let items = serde_json::json!([{"label": "forzen"}]);
            app.server_replied(server, serde_json::json!({"id": ids[0], "result": items}));
            let first = list(app).and_then(|menu| menu.all.first());
            assert_eq!(first.map(|item| item.text.as_str()), Some("forzen"));
        });
    }

    #[test]
    fn closed_completion_leaves_buttons_toggling() {
        use crate::chrome::setup::toggle_buttons::Source;
        use crate::paint::Target;
        let ways: [fn(&mut App); 5] = [
            close_list,
            |app| press(app, "Z"),
            |app| crate::app::tests::choose_row(app, None),
            |app| press(app, "Esc"),
            |app| app.send(unsaved()),
        ];
        for close in ways {
            let (mut h, _) = completing();
            h.with_app(|app| {
                let opened = opened(app);
                app.parts.mouse.opener = Some((Source::Footer, opened));
                close(app);
                assert!(list(app).is_none());
                // Кнопка, открывшая закрытый список, снова срабатывает.
                app.parts.mouse.set_hot(Target::Footer);
                let mut acted = false;
                app.toggling(|_| acted = true);
                assert!(acted);
            });
        }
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
    fn word_end_takes_the_rest_of_the_word() {
        assert_eq!(word_end("$this->rev", 10), 10);
        assert_eq!(word_end("$this->revoked();", 10), 14);
        assert_eq!(word_end("строка", 2), 6);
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
