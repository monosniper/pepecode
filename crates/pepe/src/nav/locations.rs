//! Спрашивает серверы о местах определения, реализаций и использований. К единственному месту
//! переходит сразу, несколько показывает списком `Popup` со строками кода.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{TextPosition, visible_path};
use pepe_lib::{
    infra::util,
    lang::syntax::{edit_tracking::position_after_edit, snippets},
    lsp::LocationKind,
    nav::{
        NOTHING_FOUND, is_after_new, is_own_definition,
        locations::{LocationLine, read_lines},
        project_locations,
    },
};
use pepe_ui::text::{Phrase, UiText, Wording, t};

use super::{
    Nav,
    msg::{FoundDeclarations, LocationsRequest, NavMsg},
};
use crate::{
    exec::{
        Cx, Reply,
        view::Project,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    highlighting::{Highlighting, msg::FileColorsRequest},
    popup::{
        Popup,
        msg::{
            Anchor, CodeSnippet, Item, LocationsHeader, MenuRequest, PopupAnswer, PopupMsg,
            PopupRequest,
        },
    },
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::{
        msg::{JumpCause, JumpTarget, OpenParams, TextsMsg},
        view::{Journal, Text},
    },
};

const LOCATIONS_REQUEST: RequestSlot = RequestSlot::new("places");
const MENU_REQUEST: RequestSlot = RequestSlot::new("place list");
const LINES_REQUEST: RequestSlot = RequestSlot::new("place lines");
const COLORS_REQUEST: &str = "place tint";

/// Открытый список мест.
pub(super) struct LocationsMenu {
    /// Номер вопроса `Popup`.
    menu_id: u64,
    /// Номер набора строк: с ним приходят прочитанные строки кода и их цвета.
    lines_id: u64,
    /// Номер вопроса серверам, свежий ответ на который обновит список.
    request_serial: Option<u64>,
    /// Файл, место в нём и ревизия открытого текста, к которой оно относится.
    locations: Vec<(PathBuf, TextPosition, Option<u64>)>,
    name: String,
    /// Список открыт щелчком с Ctrl: выбранное место открывается в соседней панели.
    in_other_pane: bool,
    items: Vec<Item>,
    /// Для каждой строки списка - номер строки файла и показанная часть; по ней вырезаются цвета.
    snippet_ranges: Vec<Option<(usize, snippets::SnippetRange)>>,
}

pub(super) fn project_root<C: crate::exec::Component>(cx: &Cx<C>) -> PathBuf {
    cx.read::<Project>(&()).cloned().unwrap_or_default()
}

/// Строки списка: имя файла и его путь от корня с номером строки.
fn menu_items(locations: &[(PathBuf, TextPosition, Option<u64>)], root: &Path) -> Vec<Item> {
    let item = |(file, position, _): &(PathBuf, TextPosition, Option<u64>)| Item {
        text: util::name(file),
        detail: format!(
            "{}:{}",
            visible_path(util::relative(file, root)),
            position.line + 1
        ),
        location: Some((file.clone(), position.line)),
        ..Item::default()
    };

    locations.iter().map(item).collect()
}

/// Место вопроса `request` в нынешнем тексте.
fn position_now(request: &LocationsRequest, cx: &Cx<Nav>) -> TextPosition {
    let journal = cx.read::<Journal>(&request.path);

    journal.map_or(request.position, |it| {
        it.position_now(request.position, request.revision)
    })
}

impl Nav {
    /// Спрашивает серверы о местах `kind` для имени в месте `position` показанного текста, а при
    /// `None` - у курсора. Прежний вопрос о местах отменяется.
    pub(super) fn find_locations(
        &mut self,
        kind: LocationKind,
        position: Option<TextPosition>,
        cx: &mut Cx<Self>,
    ) {
        let Some(path) = Self::shown_path(cx) else {
            return;
        };
        let is_at_caret = position.is_none();
        let Some(position) = position.or_else(|| Self::caret_position(&path, cx)) else {
            return;
        };
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if let Some(reason) = text.server_refusal() {
            return cx.tell(
                UiText::WorkReferencing,
                Wording::from(UiText::ServerNotAsked).because(reason),
            );
        }
        self.serial += 1;
        self.locations_request = Some((self.serial, false));
        let request = LocationsRequest {
            serial: self.serial,
            kind,
            position,
            is_at_caret,
            path: path.clone(),
            revision: text.revision(),
        };
        let question = ServerQuestion {
            path,
            revision: request.revision,
            kind: QuestionKind::Locations(kind, position),
        };
        cx.ask::<Servers>(question, LOCATIONS_REQUEST, move |reply| {
            NavMsg::LocationsFound(request.clone(), reply)
        });
    }

    /// Принимает ответ о местах, если вопрос ещё не сменился и показан тот же текст. Свежий ответ
    /// после сохранённого обновляет уже открытый список.
    pub(super) fn locations_answered(
        &mut self,
        request: LocationsRequest,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Some((serial, has_answer)) = self.locations_request.filter(|it| it.0 == request.serial)
        else {
            return;
        };
        let (answer, is_cached) = match reply {
            Reply::Answered(ServerResponse::Cached(answer)) => (answer, true),
            Reply::Answered(ServerResponse::Fresh(answer)) => (answer, false),
            Reply::Answered(ServerResponse::Refused(reason)) if !has_answer => {
                return self.handle_refusal(request, reason, cx);
            }
            _ => return,
        };
        let is_shown = Self::shown_path(cx).is_some_and(|path| path == request.path);
        let is_same_text =
            cx.read::<Text>(&request.path).map(|text| text.revision()) == Some(answer.revision);
        let ServerAnswer::Locations(locations) = &*answer.answer else {
            return;
        };
        if !(is_shown && is_same_text) {
            return;
        }
        self.locations_request = Some((serial, true));
        self.show_locations(request, locations.clone(), has_answer, cx);
        // Сохранённый ответ без списка (переход, "не найдено"): свежий ответ, если он другой,
        // показывается заново, а не теряется.
        let is_menu_open =
            (self.locations_menu.as_ref()).is_some_and(|menu| menu.request_serial == Some(serial));
        if is_cached && !is_menu_open && self.locations_request == Some((serial, true)) {
            self.locations_request = Some((serial, false));
        }
    }

    /// Показывает ошибку сервера в строке статуса, а если текст сменился, пока сервер готовился,
    /// спрашивает заново: у курсора или о том же месте, сдвинутом за правками.
    fn handle_refusal(
        &mut self,
        request: LocationsRequest,
        reason: NoAnswerReason,
        cx: &mut Cx<Self>,
    ) {
        match reason {
            NoAnswerReason::Failed(error) => cx.tell_failure(UiText::WorkReferencing, error),
            NoAnswerReason::Stale
                if Self::shown_path(cx).is_some_and(|path| path == request.path) =>
            {
                let position = match request.is_at_caret {
                    true => None,
                    false => Some(position_now(&request, cx)),
                };
                self.find_locations(request.kind, position, cx);
            }
            _ => {}
        }
    }

    fn show_locations(
        &mut self,
        request: LocationsRequest,
        mut locations: Vec<(PathBuf, usize, usize)>,
        is_update: bool,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&request.path) else {
            return;
        };
        // Для имени после `new` сервер называет и класс, и конструктор. Нужен класс, он в ответе
        // первый.
        let line = text.snapshot.line(request.position.line);
        let text_before: String = line.chars().take(request.position.column).collect();
        if request.kind == LocationKind::Definition && is_after_new(&text_before) {
            locations.truncate(1);
        }
        let root = project_root(cx);
        let (locations, hidden_count) = match request.kind {
            LocationKind::Implementation => project_locations(locations, &request.path, &root),
            _ => (locations, 0),
        };
        // Ревизия местам не нужна: правка между ответом и выбором закрывает список.
        let locations: Vec<_> = (locations.into_iter())
            .map(|(file, line, column)| (file, TextPosition { line, column }, None))
            .collect();
        if is_update {
            return self.update_menu(request.serial, locations, cx);
        }
        if locations.is_empty() && hidden_count > 0 {
            return self.show_hint(Phrase::OnlyInLibraries(hidden_count).to_string(), cx);
        }
        let known_definitions = (locations.iter())
            .map(|(file, position, _)| (file.clone(), position.line, position.column));
        let known_definitions: Vec<_> = known_definitions.collect();
        if is_own_definition(
            &known_definitions,
            (&request.path, request.position.line),
            request.kind,
        ) {
            return self.find_locations(LocationKind::References, Some(request.position), cx);
        }
        match locations.as_slice() {
            [] => self.show_hint(t(NOTHING_FOUND).into(), cx),
            [(file, position, revision)] => {
                Self::jump((file.clone(), *position, *revision), false, cx)
            }
            _ => {
                let name = Self::word_at(&request.path, request.position, cx);
                let anchor = Anchor::Text(
                    request.path.clone(),
                    (request.position.line, request.position.column),
                );
                self.open_menu(
                    locations,
                    (request.kind, name, Some(request.serial)),
                    anchor,
                    cx,
                );
            }
        }
    }

    /// Открывает объявление имени из подсказки. Вопрос о местах, ответ на который ещё не пришёл,
    /// забывается.
    pub(super) fn open_declarations(&mut self, found: FoundDeclarations, cx: &mut Cx<Self>) {
        self.locations_request = None;
        let mut locations: Vec<_> = (found.locations.into_iter())
            .map(|(file, position)| (file, position, None))
            .collect();
        if locations.len() < 2 {
            if let Some(location) = locations.pop() {
                Self::jump(location, found.in_other_pane, cx);
            }
            return;
        }
        let kind = LocationKind::Definition;
        let anchor = Anchor::Text(found.path, found.at);
        self.open_menu(locations, (kind, found.name, None), anchor, cx);
        if let Some(menu) = &mut self.locations_menu {
            menu.in_other_pane = found.in_other_pane;
        }
    }

    /// Слово в месте `position` текста `path` или сразу перед ним.
    fn word_at(path: &PathBuf, position: TextPosition, cx: &Cx<Self>) -> String {
        let Some(text) = cx.read::<Text>(path) else {
            return String::new();
        };
        let text = &text.snapshot;
        let word = (text.word_at(position.line, position.column))
            .or_else(|| text.word_at(position.line, position.column.checked_sub(1)?));
        match word {
            Some((start, end)) => (text.line(position.line).chars())
                .skip(start)
                .take(end - start)
                .collect(),
            None => String::new(),
        }
    }

    /// Открывает место файла; колонка - в единицах UTF-16. Если файл правили после `revision`,
    /// место сдвигается за правками. При `in_other_pane` файл открывается в соседней панели.
    pub(super) fn jump(
        (path, position, revision): (PathBuf, TextPosition, Option<u64>),
        in_other_pane: bool,
        cx: &mut Cx<Self>,
    ) {
        let edits =
            revision.and_then(|revision| cx.read::<Journal>(&path)?.changes_since(revision));
        let position = match edits {
            Some(edits) => {
                let ((line, column), _) =
                    position_after_edit((position.line, position.column), &edits, |position| {
                        position.utf16
                    });
                TextPosition { line, column }
            }
            None => position,
        };
        let params = OpenParams {
            in_other_pane,
            show: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        let target = Some(JumpTarget {
            at: position,
            end: None,
            center: true,
            utf16: true,
        });
        cx.send(TextsMsg::Open {
            path,
            at: target,
            params,
        });
    }

    /// Открывает список мест имени `name` у якоря `anchor`; свежий ответ на вопрос `request_serial`
    /// его обновит.
    pub(super) fn open_menu(
        &mut self,
        locations: Vec<(PathBuf, TextPosition, Option<u64>)>,
        (kind, name, request_serial): (LocationKind, String, Option<u64>),
        anchor: Anchor,
        cx: &mut Cx<Self>,
    ) {
        let items = menu_items(&locations, &project_root(cx));
        let title = match kind {
            LocationKind::Definition => UiText::Definitions,
            LocationKind::Implementation => UiText::Implementations,
            LocationKind::References => UiText::Usages,
        };
        let hidden_kinds = (kind == LocationKind::References).then_some(self.hidden_usages);
        let header = LocationsHeader {
            title,
            name: name.clone(),
            hidden_kinds,
        };
        self.list_id += 1;
        let id = self.list_id;
        let menu_request = MenuRequest {
            cause: None,
            anchor,
            items: items.clone(),
            two_line_rows: false,
            locations_header: Some(header),
        };
        cx.ask::<Popup>(
            PopupRequest::Menu(menu_request),
            MENU_REQUEST,
            move |reply| NavMsg::LocationPicked(id, reply),
        );
        let snippet_ranges = vec![None; locations.len()];
        self.locations_menu = Some(LocationsMenu {
            menu_id: id,
            lines_id: id,
            request_serial,
            locations,
            name,
            in_other_pane: false,
            items,
            snippet_ranges,
        });
        self.read_lines(cx);
    }

    /// Запрашивает строки кода для мест списка: из открытых текстов берёт сразу, остальные читает с
    /// диска.
    fn read_lines(&mut self, cx: &mut Cx<Self>) {
        let Some(menu) = &self.locations_menu else {
            return;
        };
        let id = menu.lines_id;
        let known_lines: Vec<Option<String>> = (menu.locations.iter())
            .map(|(file, position, _)| {
                let text = &cx.read::<Text>(file)?.snapshot;
                (position.line < text.line_count()).then(|| text.line(position.line))
            })
            .collect();
        let locations: Vec<(PathBuf, TextPosition)> = (menu.locations.iter())
            .map(|(file, position, _)| (file.clone(), *position))
            .collect();
        let name_length = menu.name.chars().count();
        let query = Query::new(WorkQueue::Reads, move |system| {
            let read_text = |file: &Path| {
                let (buffer, _) = system.read(file, None).ok()?;
                let text = buffer.snapshot();
                let lines: Vec<String> = (0..text.line_count())
                    .map(|index| text.line(index))
                    .collect();

                Some(lines.join("\n"))
            };

            read_lines(&locations, known_lines, name_length, read_text)
        });
        cx.query(query.in_slot(LINES_REQUEST), move |answer| {
            NavMsg::LinesRead(id, answer)
        });
    }

    /// Заменяет места списка, открытого вопросом `request_serial`.
    fn update_menu(
        &mut self,
        request_serial: u64,
        locations: Vec<(PathBuf, TextPosition, Option<u64>)>,
        cx: &mut Cx<Self>,
    ) {
        let items = menu_items(&locations, &project_root(cx));
        let Some(menu) = self
            .locations_menu
            .as_mut()
            .filter(|menu| menu.request_serial == Some(request_serial))
        else {
            return;
        };
        self.list_id += 1;
        menu.lines_id = self.list_id;
        menu.snippet_ranges = vec![None; locations.len()];
        (menu.locations, menu.items) = (locations, items.clone());
        cx.send(PopupMsg::ReplaceItems {
            owner: crate::exec::ComponentId::Nav,
            items,
        });
        self.read_lines(cx);
    }

    /// Показывает прочитанные строки кода в списке, если набор строк `id` ещё нужен, и спрашивает
    /// `Highlighting` о цветах каждого файла, начиная с последнего.
    pub(super) fn show_lines(
        &mut self,
        id: u64,
        answer: Answer<Vec<LocationLine>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(lines) | Answer::Cached(lines)) = answer else {
            return;
        };
        let Some(menu) = self
            .locations_menu
            .as_mut()
            .filter(|menu| menu.lines_id == id)
        else {
            return;
        };
        for line in lines {
            let Some(item) = menu.items.get_mut(line.row) else {
                continue;
            };
            item.text = line.text;
            item.code = Some(CodeSnippet {
                spans: Arc::new([]),
                match_range: line.match_range,
            });
            item.usage_kinds = line.kinds;
            menu.snippet_ranges[line.row] = Some((menu.locations[line.row].1.line, line.range));
        }
        let items = menu.items.clone();
        let mut files: Vec<PathBuf> = Vec::new();
        for (file, ..) in &menu.locations {
            if !files.contains(file) {
                files.push(file.clone());
            }
        }
        cx.send(PopupMsg::ReplaceItems {
            owner: crate::exec::ComponentId::Nav,
            items,
        });
        self.cancel_color_requests(cx);
        self.color_requests.clone_from(&files);
        for path in files.into_iter().rev() {
            let question = FileColorsRequest {
                path: path.clone(),
                from_tabs: true,
                text: None,
            };
            cx.ask::<Highlighting>(
                question,
                RequestSlot::for_file(COLORS_REQUEST, &path),
                move |reply| NavMsg::ColorsReceived {
                    id,
                    path: path.clone(),
                    reply,
                },
            );
        }
    }

    /// Раскрашивает в списке строки кода из файла `path`.
    pub(super) fn apply_colors(
        &mut self,
        (id, path): (u64, PathBuf),
        reply: Reply<crate::highlighting::msg::FileLineColors>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(Some(colors)) = reply else {
            return;
        };
        let Some(menu) = self
            .locations_menu
            .as_mut()
            .filter(|menu| menu.lines_id == id)
        else {
            return;
        };
        let mut is_changed = false;
        let rows = (menu.items.iter_mut())
            .zip(&menu.locations)
            .zip(&menu.snippet_ranges);
        for ((item, (file, ..)), snippet) in rows {
            let (Some(code), Some((line, range))) = (item.code.as_mut(), snippet) else {
                continue;
            };
            if *file == path {
                let spans = colors
                    .get(*line)
                    .map_or_else(Vec::new, |line_colors| range.cut(line_colors));
                if *code.spans != *spans {
                    code.spans = spans.into();
                    is_changed = true;
                }
            }
        }
        if !is_changed {
            return;
        }
        let items = menu.items.clone();
        cx.send(PopupMsg::ReplaceItems {
            owner: crate::exec::ComponentId::Nav,
            items,
        });
    }

    /// Обрабатывает выбор в списке: место открывает, а включённые виды использований запоминает и
    /// для следующих списков.
    pub(super) fn handle_pick(&mut self, id: u64, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        if self
            .locations_menu
            .as_ref()
            .is_none_or(|menu| menu.menu_id != id)
        {
            return;
        }
        match reply {
            Reply::Answered(PopupAnswer::Filter(bit)) => self.hidden_usages ^= 1 << bit,
            Reply::Answered(PopupAnswer::Item {
                item,
                in_other_pane,
            }) => {
                let menu = self.locations_menu.take();
                self.forget_list(cx);
                if let Some(mut menu) = menu.filter(|menu| item < menu.locations.len()) {
                    let location = menu.locations.swap_remove(item);
                    Self::jump(location, in_other_pane || menu.in_other_pane, cx);
                }
            }
            Reply::Answered(PopupAnswer::Button { .. } | PopupAnswer::RemoveItem(_))
            | Reply::Withdrawn
            | Reply::ServiceReset => {
                self.locations_menu = None;
                self.forget_list(cx);
            }
        }
    }

    /// Отменяет запросы строк и цветов закрытого списка.
    fn forget_list(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(LINES_REQUEST);
        self.cancel_color_requests(cx);
    }

    fn cancel_color_requests(&mut self, cx: &mut Cx<Self>) {
        for path in std::mem::take(&mut self.color_requests) {
            cx.cancel(RequestSlot::for_file(COLORS_REQUEST, &path));
        }
    }
}
