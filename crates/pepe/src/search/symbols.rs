//! Поиск символа по проекту: спрашивает о набранном все серверы, которые это умеют, сводит их ответы
//! в один список и переходит к выбранному.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

use pepe_core::TextPosition;
use pepe_lib::{
    infra::util::relative,
    lsp::{Program, command_text},
    nav::symbols::{ProjectSymbol, best_symbols, is_name_range, name_position, symbol_icon},
};
use pepe_ui::{
    draw::parts::FoundSymbolRow,
    text::{UiText, t},
};

use super::{
    Search,
    line::{SearchLine, SearchMode},
    msg::{SearchMsg, SymbolTarget},
    view::{SearchKind, TYPING_DELAY},
};
use crate::{
    exec::{
        Cx, Reply, ViewReader,
        view::{OpenCause, Project},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    servers::{
        Servers,
        msg::{NoAnswerReason, ProjectSymbolsQuestion, ServerResponse},
        view::symbol_servers,
    },
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::{
        msg::{JumpTarget, OpenParams, TextsMsg},
        view::Text,
    },
    widget::list::{List, Rows},
};

pub(super) const SYMBOL_TARGET: RequestSlot = RequestSlot::new("symbol target");

/// Имя вопроса серверу; второй частью места служит команда сервера.
const SYMBOLS_REQUEST: &str = "project symbols";

fn request_slot(server: &Program) -> RequestSlot {
    RequestSlot::for_file(SYMBOLS_REQUEST, Path::new(&command_text(server)))
}

/// Поиск символа по проекту. Закрытое окошко ничего не оставляет: ответы помнит очередь сервера.
#[derive(Default)]
pub(super) struct SymbolSearch {
    pub(super) rows: Vec<ListedSymbol>,
    pub(super) list: List,
    pub(super) version: u64,
    /// Набранное, по которому составлен список: пока оно то же, выбор остаётся на месте.
    listed_query: Option<String>,
    /// Ответы серверов на нынешнее набранное.
    answers: BTreeMap<Program, Vec<ProjectSymbol>>,
    /// Готовые серверы: новый среди них спрашивается сразу.
    servers: BTreeSet<Program>,
    /// Серверы, которые ещё не ответили.
    waiting_for: BTreeSet<Program>,
    /// Почему ответил отказом последний из отказавших серверов.
    failure: Option<String>,
    /// Когда спросить серверы, если набор не продолжится.
    pub(super) search_deadline: Option<Instant>,
}

/// Символ списка и его файл путём от корня проекта.
pub(super) struct ListedSymbol {
    symbol: ProjectSymbol,
    place: String,
}

impl ListedSymbol {
    pub(super) fn row(&self) -> FoundSymbolRow<'_> {
        let (icon, class) = symbol_icon(self.symbol.kind);

        FoundSymbolRow {
            icon,
            class,
            name: &self.symbol.name,
            letters: &self.symbol.letters,
            container: &self.symbol.container,
            place: &self.place,
            depth: 0,
        }
    }

    /// Тот же ли это символ в другом ответе.
    fn is_same(&self, other: &ListedSymbol) -> bool {
        let key = |it: &ListedSymbol| (it.symbol.path.clone(), it.symbol.range);

        self.symbol.name == other.symbol.name && key(self) == key(other)
    }
}

impl SymbolSearch {
    pub(super) fn is_searching(&self) -> bool {
        self.search_deadline.is_some() || !self.waiting_for.is_empty()
    }

    /// Что стоит на месте пустого списка; `is_empty` - ничего не набрано.
    pub(super) fn empty_text(&self, is_empty: bool, views: &ViewReader) -> String {
        if let Some(reason) = no_servers_reason(views) {
            return t(reason).into();
        }
        let has_servers = !symbol_servers(views).ready_programs.is_empty();
        let text = match &self.failure {
            _ if !has_servers => UiText::ServerPreparing,
            _ if is_empty => UiText::SymbolNameHint,
            _ if self.is_searching() => UiText::Searching,
            Some(failure) => return failure.clone(),
            None => UiText::NothingFound,
        };

        t(text).into()
    }

    /// Составляет список из пришедших ответов на `query`. Выбор остаётся на прежнем символе, если
    /// набранное то же, иначе переходит на первый.
    fn list_answers(&mut self, query: &str, root: &Path, (page, now): (usize, Instant)) {
        let symbols = best_symbols(self.answers.values().flatten().cloned().collect());
        let rows: Vec<ListedSymbol> = (symbols.into_iter())
            .map(|symbol| ListedSymbol {
                place: relative(&symbol.path, root).display().to_string(),
                symbol,
            })
            .collect();
        let is_same_query = self.listed_query.as_deref() == Some(query);
        let selected = self.rows.get(self.list.selected());
        let kept_row = selected
            .filter(|_| is_same_query)
            .and_then(|selected| rows.iter().position(|row| row.is_same(selected)));
        if !is_same_query {
            self.list = List::default();
        }
        let count = rows.len();
        self.list
            .select(kept_row.unwrap_or(0), Rows::Even { count, page }, now);
        (self.rows, self.listed_query) = (rows, Some(query.to_owned()));
        self.version += 1;
    }

    /// Окошко закрыто: отменяет вопросы, на которые ещё не ответили.
    pub(super) fn cancel(self, cx: &mut Cx<Search>) {
        cancel_requests(self.waiting_for, cx);
    }

    fn clear(&mut self) {
        (self.rows, self.list, self.listed_query) = (Vec::new(), List::default(), None);
        self.version += 1;
    }
}

fn cancel_requests(servers: BTreeSet<Program>, cx: &mut Cx<Search>) {
    for server in &servers {
        cx.cancel(request_slot(server));
    }
}

/// Почему искать символы некому; `None` - сервер есть или готовится.
fn no_servers_reason(views: &ViewReader) -> Option<UiText> {
    let servers = symbol_servers(views);
    if !servers.ready_programs.is_empty() || servers.is_preparing {
        return None;
    }

    Some(match servers.is_running {
        true => UiText::ServerCannotFindSymbols,
        false => UiText::NoRunningServer,
    })
}

impl Search {
    pub(super) fn symbols(&self) -> Option<(&SearchLine, &SymbolSearch)> {
        let line = self.line.get(&())?;
        match &line.mode {
            SearchMode::Symbol(symbols) => Some((line, symbols)),
            _ => None,
        }
    }

    fn symbols_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut SymbolSearch> {
        self.symbols()?;
        match &mut self.line.get_mut(&(), cx)?.mode {
            SearchMode::Symbol(symbols) => Some(symbols),
            _ => None,
        }
    }

    /// Набранное без пробелов по краям; `None` - окошко закрыто или в нём пусто.
    fn typed_symbol(&self) -> Option<&str> {
        let typed_text = self.symbols()?.0.query_field.text().trim();

        (!typed_text.is_empty()).then_some(typed_text)
    }

    /// Открывает окошко поиска символа с выделенным искомым, а открытое закрывает. Если искать некому,
    /// вместо окошка причина стоит в строке статуса.
    pub(super) fn open_symbols(&mut self, cause: OpenCause, cx: &mut Cx<Self>) {
        if self.symbols().is_some() {
            return self.close(cx);
        }
        let reason = match cx.views().project() {
            None => Some(UiText::NoProject),
            Some(_) => no_servers_reason(&cx.views()),
        };
        if let Some(reason) = reason {
            return cx.send(StatusMsg::Show(t(reason).into()));
        }
        let symbols = SymbolSearch {
            servers: symbol_servers(&cx.views())
                .ready_programs
                .into_iter()
                .collect(),
            ..SymbolSearch::default()
        };
        let query = self.query_from_selection(SearchKind::Symbol, cx);
        self.open(
            cause,
            (query.unwrap_or_default(), None),
            SearchMode::Symbol(symbols),
            cx,
        );
        self.schedule_symbol_search(cx);
    }

    /// Набрано другое: прежние вопросы отменяются, а новые уйдут серверам после паузы в наборе. До
    /// первого ответа на экране прежний список.
    pub(super) fn schedule_symbol_search(&mut self, cx: &mut Cx<Self>) {
        let has_query = self.typed_symbol().is_some();
        let search_deadline = has_query.then_some(cx.now + TYPING_DELAY);
        let waiting_for = self.symbols_mut(cx).map(|symbols| {
            symbols.search_deadline = search_deadline;
            symbols.failure = None;
            if !has_query {
                symbols.clear();
            }

            std::mem::take(&mut symbols.waiting_for)
        });
        cancel_requests(waiting_for.unwrap_or_default(), cx);
    }

    /// Набор затих: спрашивает все готовые серверы.
    pub(super) fn run_symbol_search(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let Some(symbols) = self.symbols_mut(cx) else {
            return;
        };
        if (symbols.search_deadline.take_if(|at| *at <= now)).is_none() {
            return;
        }
        symbols.answers.clear();
        for server in symbols.servers.clone() {
            self.ask_symbols(server, cx);
        }
    }

    fn ask_symbols(&mut self, server: Program, cx: &mut Cx<Self>) {
        let Some(typed_text) = self.typed_symbol().map(str::to_owned) else {
            return;
        };
        if let Some(symbols) = self.symbols_mut(cx) {
            symbols.waiting_for.insert(server.clone());
        }
        let slot = request_slot(&server);
        let question = ProjectSymbolsQuestion {
            server: server.clone(),
            typed_text,
        };
        cx.ask::<Servers>(question, slot, move |reply| {
            SearchMsg::SymbolsFound(server.clone(), reply)
        });
    }

    /// Состояние серверов сменилось: сервер, который стал готов, спрашивается о набранном, а ответы
    /// остановленного забываются.
    pub(super) fn symbol_servers_changed(&mut self, cx: &mut Cx<Self>) {
        let ready_programs: BTreeSet<Program> = symbol_servers(&cx.views())
            .ready_programs
            .into_iter()
            .collect();
        let Some((_, symbols)) = self
            .symbols()
            .filter(|(_, it)| it.servers != ready_programs)
        else {
            return;
        };
        let new_servers: Vec<Program> = ready_programs
            .difference(&symbols.servers)
            .cloned()
            .collect();
        let is_scheduled = symbols.search_deadline.is_some();
        if let Some(symbols) = self.symbols_mut(cx) {
            symbols
                .answers
                .retain(|server, _| ready_programs.contains(server));
            symbols
                .waiting_for
                .retain(|server| ready_programs.contains(server));
            symbols.servers = ready_programs;
        }
        self.list_symbols(cx);
        if !is_scheduled {
            for server in new_servers {
                self.ask_symbols(server, cx);
            }
        }
    }

    /// Сервер `server` ответил на набранное: его символы встают в общий список.
    pub(super) fn symbols_found(
        &mut self,
        server: Program,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Some(symbols) = self.symbols_mut(cx) else {
            return;
        };
        symbols.waiting_for.remove(&server);
        match reply {
            Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) => {
                if let ServerAnswer::ProjectSymbols(found_symbols) = &*answer.answer {
                    symbols.answers.insert(server, found_symbols.clone());
                }
            }
            Reply::Answered(ServerResponse::Refused(reason)) => {
                symbols.failure = Some(match reason {
                    NoAnswerReason::Failed(error) => error.into(),
                    NoAnswerReason::Died => t(UiText::ServerDied).into(),
                    _ => t(UiText::ServerNotReady).into(),
                });
            }
            Reply::Withdrawn | Reply::ServiceReset => {}
        }
        self.list_symbols(cx);
    }

    /// Составляет список из пришедших ответов. Пока на нынешнее набранное не ответил ни один
    /// сервер, на экране прежний список.
    fn list_symbols(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        let page = super::paint::visible_name_rows(cx.style(), &cx.views());
        let (typed_text, now) = (self.typed_symbol().map(str::to_owned), cx.now);
        if let Some((typed_text, symbols)) = typed_text.zip(self.symbols_mut(cx))
            && !(symbols.answers.is_empty() && symbols.is_searching())
        {
            symbols.list_answers(&typed_text, &root, (page, now));
        }
    }

    /// Закрывает окошко и открывает файл выбранного символа с курсором на имени; если список пуст,
    /// ничего не делает.
    pub(super) fn open_symbol(&mut self, is_aside: bool, cx: &mut Cx<Self>) {
        let selected = self
            .symbols()
            .and_then(|(_, symbols)| symbols.rows.get(symbols.list.selected()));
        let Some(ProjectSymbol {
            name, path, range, ..
        }) = selected.map(|row| row.symbol.clone())
        else {
            return;
        };
        self.close(cx);
        let target = |at| SymbolTarget {
            path: path.clone(),
            at,
            is_aside,
        };
        let Some(range) = range else {
            return Self::go_to_symbol(target(None), cx);
        };
        if is_name_range(&name, range) {
            return Self::go_to_symbol(target(Some(range.0)), cx);
        }
        if let Some(text) = cx.read::<Text>(&path) {
            let at = position_in_text(&name, range, &text.snapshot);
            return Self::go_to_symbol(target(Some(at)), cx);
        }
        let target = target(Some(range.0));
        let query = Query::new(WorkQueue::Reads, move |system| {
            let file = system.read(&target.path, None);
            let at = file.map_or(range.0, |(buffer, _)| {
                position_in_text(&name, range, &buffer.snapshot())
            });

            SymbolTarget {
                at: Some(at),
                ..target
            }
        });
        cx.query(query.in_slot(SYMBOL_TARGET), SearchMsg::SymbolLocated);
    }

    pub(super) fn symbol_located(answer: Answer<SymbolTarget>, cx: &mut Cx<Self>) {
        if let Answer::Fresh(target) | Answer::Cached(target) = answer {
            Self::go_to_symbol(target, cx);
        }
    }

    fn go_to_symbol(SymbolTarget { path, at, is_aside }: SymbolTarget, cx: &mut Cx<Self>) {
        let target = at.map(|at| JumpTarget {
            at,
            end: None,
            center: true,
            utf16: true,
        });
        let params = OpenParams {
            in_other_pane: is_aside,
            show: true,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: target,
            params,
        });
    }
}

/// Место имени `name` символа `range` в тексте `text`; столбцы - в единицах UTF-16.
fn position_in_text(
    name: &str,
    range: (TextPosition, TextPosition),
    text: &pepe_core::Snapshot,
) -> TextPosition {
    name_position(name, range, |line| {
        (line < text.line_count()).then(|| text.line(line))
    })
}
