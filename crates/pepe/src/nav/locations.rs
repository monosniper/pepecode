//! Места определения, реализаций, использований: вопрос серверам, переход к одному месту,
//! список нескольких в меню `Popup` со строками кода и их цветами.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextPosition;
use pepe_lib::{
    infra::util,
    lang::syntax::{edit_tracking, snippets},
    lsp::LocationKind,
    nav::{
        NOTHING_FOUND, is_after_new, is_own_definition,
        locations::{LocationLine, read_lines},
        project_locations,
    },
};
use pepe_ui::text::{Phrase, UiText, t};

use super::{
    Nav,
    msg::{LocationsRequest, NavMsg},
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
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::{
        msg::{JumpCause, JumpTarget, OpenParams, TextsMsg},
        view::{Journal, Text},
    },
};

/// Место запроса о местах.
const LOCATIONS_REQUEST: RequestSlot = RequestSlot::new("places");
/// Место списка мест у `Popup`.
const MENU_REQUEST: RequestSlot = RequestSlot::new("place list");
/// Место чтения строк кода мест.
const LINES_REQUEST: RequestSlot = RequestSlot::new("place lines");
/// Место запроса о цветах строк файла.
const COLORS_REQUEST: &str = "place tint";

/// Список мест у `Popup`.
pub(super) struct LocationsMenu {
    /// Номер вопроса `Popup`.
    menu: u64,
    /// Номер строк: по нему приходят строки и цвета.
    id: u64,
    /// Вопрос, свежий ответ на который его обновит.
    question: Option<u64>,
    /// Место и ревизия его открытого файла, о которой оно названо.
    locations: Vec<(PathBuf, TextPosition, Option<u64>)>,
    name: String,
    items: Vec<Item>,
    /// Где строка кода в строке файла: по нему режутся цвета.
    ranges: Vec<Option<(usize, snippets::SnippetRange)>>,
}

/// Корень проекта.
pub(super) fn root<C: crate::exec::Component>(cx: &Cx<C>) -> PathBuf {
    cx.read::<Project>(&()).cloned().unwrap_or_default()
}

/// Строки списка: имя файла и путь от корня с номером строки.
fn rows(locations: &[(PathBuf, TextPosition, Option<u64>)], root: &Path) -> Vec<Item> {
    let row = |(file, place, _): &(PathBuf, TextPosition, Option<u64>)| Item {
        text: util::name(file),
        detail: format!(
            "{}:{}",
            util::relative(file, root).display(),
            place.line + 1
        ),
        location: Some((file.clone(), place.line)),
        ..Item::default()
    };

    locations.iter().map(row).collect()
}

impl Nav {
    /// Места `kind` того, что стоит в месте `from` показанного текста (без него - у
    /// курсора): вопрос серверам, прежний вопрос о местах отменён.
    pub(super) fn find_locations(
        &mut self,
        kind: LocationKind,
        from: Option<TextPosition>,
        cx: &mut Cx<Self>,
    ) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        let Some(from) = from.or_else(|| Self::caret_position(&path, cx)) else {
            return;
        };
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if text.parsed_as().is_none() || !text.supported {
            let why = t(UiText::NoLanguageForFile);
            return cx.send(StatusMsg::Show(Phrase::ServerNotAsked(&why).to_string()));
        }
        self.serial += 1;
        self.locations_request = Some((self.serial, false));
        let asked = LocationsRequest {
            serial: self.serial,
            kind,
            from,
            path: path.clone(),
            revision: text.revision(),
        };
        let question = ServerQuestion {
            path,
            revision: asked.revision,
            kind: QuestionKind::Locations(kind, from),
        };
        cx.ask::<Servers>(question, LOCATIONS_REQUEST, move |reply| {
            NavMsg::LocationsFound(asked.clone(), reply)
        });
    }

    /// Ответ серверов о местах: вопрос сменился или показан другой текст - отброшен; свежий после
    /// сохранённого - новые строки открытого им списка.
    pub(super) fn locations_answered(
        &mut self,
        asked: LocationsRequest,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Some((serial, answered)) = self.locations_request.filter(|it| it.0 == asked.serial)
        else {
            return;
        };
        let said = match reply {
            Reply::Answered(ServerResponse::Cached(said) | ServerResponse::Fresh(said)) => said,
            Reply::Answered(ServerResponse::Refused(why)) if !answered => {
                return self.refused(asked, why, cx);
            }
            _ => return,
        };
        let shown = Self::shown(cx).is_some_and(|path| path == asked.path);
        let same = cx.read::<Text>(&asked.path).map(|text| text.revision()) == Some(said.revision);
        let ServerAnswer::Locations(locations) = &*said.found else {
            return;
        };
        if !(shown && same) {
            return;
        }
        self.locations_request = Some((serial, true));
        self.show_locations(asked, locations.clone(), answered, cx);
    }

    /// Отказ серверов: их слова - в строку статуса; текст сменился, пока сервер готовился, -
    /// вопрос заново у курсора.
    fn refused(&mut self, asked: LocationsRequest, why: NoAnswerReason, cx: &mut Cx<Self>) {
        match why {
            NoAnswerReason::Failed(words) => cx.send(StatusMsg::Fail(words)),
            NoAnswerReason::Stale if Self::shown(cx).is_some_and(|path| path == asked.path) => {
                self.find_locations(asked.kind, None, cx);
            }
            _ => {}
        }
    }

    fn show_locations(
        &mut self,
        asked: LocationsRequest,
        mut locations: Vec<(PathBuf, usize, usize)>,
        fresh: bool,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&asked.path) else {
            return;
        };
        // Для имени после `new` сервер называет и класс, и его конструктор: переход - к классу,
        // он в ответе первый.
        let line = text.snapshot.line(asked.from.line);
        let before: String = line.chars().take(asked.from.column).collect();
        if is_after_new(&before) {
            locations.truncate(1);
        }
        let root = root(cx);
        let (locations, hidden) = match asked.kind {
            LocationKind::Implementation => project_locations(locations, &asked.path, &root),
            _ => (locations, 0),
        };
        // Места ответа - о нынешнем тексте: правки между ответом и выбором закрывают список.
        let locations: Vec<_> = (locations.into_iter())
            .map(|(file, line, column)| (file, TextPosition { line, column }, None))
            .collect();
        if fresh {
            return self.refresh(asked.serial, locations, cx);
        }
        if locations.is_empty() && hidden > 0 {
            return self.show_hint(Phrase::OnlyInLibraries(hidden).to_string(), cx);
        }
        let own = (locations.iter()).map(|(file, at, _)| (file.clone(), at.line, at.column));
        let own: Vec<_> = own.collect();
        if is_own_definition(&own, (&asked.path, asked.from.line), asked.kind) {
            return self.find_locations(LocationKind::References, Some(asked.from), cx);
        }
        match locations.as_slice() {
            [] => self.show_hint(NOTHING_FOUND.into(), cx),
            [(file, at, known)] => Self::jump((file.clone(), *at, *known), false, cx),
            _ => {
                let name = Self::word_at(&asked.path, asked.from, cx);
                let anchor = Anchor::Text(asked.path.clone(), (asked.from.line, asked.from.column));
                self.open_menu(
                    locations,
                    (asked.kind, name, Some(asked.serial)),
                    anchor,
                    cx,
                );
            }
        }
    }

    /// Слово в месте `at` текста `path`: имя, о местах которого спросили.
    fn word_at(path: &PathBuf, at: TextPosition, cx: &Cx<Self>) -> String {
        let Some(text) = cx.read::<Text>(path) else {
            return String::new();
        };
        let text = &text.snapshot;
        let word = (text.word_at(at.line, at.column))
            .or_else(|| text.word_at(at.line, at.column.checked_sub(1)?));
        match word {
            Some((from, to)) => (text.line(at.line).chars())
                .skip(from)
                .take(to - from)
                .collect(),
            None => String::new(),
        }
    }

    /// Переход к месту (колонка - в единицах сервера) файла; файл правили с тех пор, как место
    /// назвали, - место сдвигается за правками. `in_other_pane` - в соседнюю панель.
    pub(super) fn jump(
        (path, at, known): (PathBuf, TextPosition, Option<u64>),
        in_other_pane: bool,
        cx: &mut Cx<Self>,
    ) {
        let edits = known.and_then(|revision| cx.read::<Journal>(&path)?.changes_since(revision));
        let at = match edits {
            Some(edits) => {
                let ((line, column), _) =
                    edit_tracking::position_after_edit((at.line, at.column), &edits, |spot| {
                        spot.utf16
                    });
                TextPosition { line, column }
            }
            None => at,
        };
        let how = OpenParams {
            in_other_pane,
            show: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        let at = Some(JumpTarget {
            at,
            end: None,
            center: true,
            utf16: true,
        });
        cx.send(TextsMsg::Open { path, at, how });
    }

    /// Список мест вида `method` об имени `name` у якоря `anchor`; `question` - вопрос, свежий
    /// ответ на который его обновит.
    pub(super) fn open_menu(
        &mut self,
        locations: Vec<(PathBuf, TextPosition, Option<u64>)>,
        (method, name, question): (LocationKind, String, Option<u64>),
        anchor: Anchor,
        cx: &mut Cx<Self>,
    ) {
        let items = rows(&locations, &root(cx));
        let title = match method {
            LocationKind::Definition => UiText::Definitions,
            LocationKind::Implementation => UiText::Implementations,
            LocationKind::References => UiText::Usages,
        };
        let hidden = (method == LocationKind::References).then_some(self.hidden_usages);
        let head = LocationsHeader {
            title,
            name: name.clone(),
            hidden,
        };
        self.list_id += 1;
        let id = self.list_id;
        let listing = MenuRequest {
            cause: None,
            anchor,
            items: items.clone(),
            two_line_rows: false,
            locations_header: Some(head),
        };
        cx.ask::<Popup>(PopupRequest::Menu(listing), MENU_REQUEST, move |reply| {
            NavMsg::LocationPicked(id, reply)
        });
        let ranges = vec![None; locations.len()];
        self.locations_menu = Some(LocationsMenu {
            menu: id,
            id,
            question,
            locations,
            name,
            items,
            ranges,
        });
        self.read_lines(cx);
    }

    /// Строки кода мест открытого списка: открытые тексты - из опубликованного, прочие - с диска.
    fn read_lines(&mut self, cx: &mut Cx<Self>) {
        let Some(list) = &self.locations_menu else {
            return;
        };
        let id = list.id;
        let known: Vec<Option<String>> = (list.locations.iter())
            .map(|(file, at, _)| {
                let text = &cx.read::<Text>(file)?.snapshot;
                (at.line < text.line_count()).then(|| text.line(at.line))
            })
            .collect();
        let locations: Vec<(PathBuf, TextPosition)> = (list.locations.iter())
            .map(|(file, at, _)| (file.clone(), *at))
            .collect();
        let name = list.name.chars().count();
        let read = Query::new(WorkQueue::Reads, move |system| {
            let text = |file: &Path| {
                let (buffer, _) = system.read(file, None).ok()?;
                let text = buffer.snapshot();
                let lines: Vec<String> = (0..text.line_count()).map(|at| text.line(at)).collect();

                Some(lines.join("\n"))
            };

            read_lines(&locations, known, name, text)
        });
        cx.query(read.in_slot(LINES_REQUEST), move |answer| {
            NavMsg::LinesRead(id, answer)
        });
    }

    /// Свежий ответ на вопрос `question`: открытый им список получает новые места.
    fn refresh(
        &mut self,
        question: u64,
        locations: Vec<(PathBuf, TextPosition, Option<u64>)>,
        cx: &mut Cx<Self>,
    ) {
        let items = rows(&locations, &root(cx));
        let Some(list) = self
            .locations_menu
            .as_mut()
            .filter(|it| it.question == Some(question))
        else {
            return;
        };
        self.list_id += 1;
        list.id = self.list_id;
        list.ranges = vec![None; locations.len()];
        (list.locations, list.items) = (locations, items.clone());
        cx.send(PopupMsg::ReplaceItems {
            owner: crate::exec::ComponentId::Nav,
            items,
        });
        self.read_lines(cx);
    }

    /// Строки кода мест списка `id` прочитаны: встают в его строки, цвета кусков - вопросом
    /// `Parse` о каждом файле, снизу вверх.
    pub(super) fn show_lines(
        &mut self,
        id: u64,
        answer: Answer<Vec<LocationLine>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(lines) | Answer::Cached(lines)) = answer else {
            return;
        };
        let Some(list) = self.locations_menu.as_mut().filter(|it| it.id == id) else {
            return;
        };
        for line in lines {
            let Some(item) = list.items.get_mut(line.row) else {
                continue;
            };
            item.text = line.text;
            item.code = Some(CodeSnippet {
                spans: Arc::new([]),
                found: line.found,
            });
            item.usage_kinds = line.kinds;
            list.ranges[line.row] = Some((list.locations[line.row].1.line, line.range));
        }
        let items = list.items.clone();
        let mut files: Vec<PathBuf> = Vec::new();
        for (file, ..) in &list.locations {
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

    /// Цвета строк файла `path` готовы: строки кода его мест в списке `id` перекрашены.
    pub(super) fn apply_colors(
        &mut self,
        (id, path): (u64, PathBuf),
        reply: Reply<crate::highlighting::msg::FileLineColors>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(Some(colors)) = reply else {
            return;
        };
        let Some(list) = self.locations_menu.as_mut().filter(|it| it.id == id) else {
            return;
        };
        let rows = (list.items.iter_mut())
            .zip(&list.locations)
            .zip(&list.ranges);
        for ((item, (file, ..)), spot) in rows {
            let (Some(code), Some((line, spot))) = (item.code.as_mut(), spot) else {
                continue;
            };
            if *file == path {
                let spans = colors
                    .get(*line)
                    .map_or_else(Vec::new, |line| spot.cut(line));
                code.spans = spans.into();
            }
        }
        let items = list.items.clone();
        cx.send(PopupMsg::ReplaceItems {
            owner: crate::exec::ComponentId::Nav,
            items,
        });
    }

    /// Выбор в списке `id`: место - переход, вид использований - помнится для следующих списков;
    /// закрытый список забыт.
    pub(super) fn handle_pick(&mut self, id: u64, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        if self.locations_menu.as_ref().is_none_or(|it| it.menu != id) {
            return;
        }
        match reply {
            Reply::Answered(PopupAnswer::Filter(bit)) => self.hidden_usages ^= 1 << bit,
            Reply::Answered(PopupAnswer::Item {
                item,
                in_other_pane,
            }) => {
                let place = self
                    .locations_menu
                    .take()
                    .and_then(|it| it.locations.into_iter().nth(item));
                self.forget_list(cx);
                if let Some(place) = place {
                    Self::jump(place, in_other_pane, cx);
                }
            }
            _ => {
                self.locations_menu = None;
                self.forget_list(cx);
            }
        }
    }

    /// Строки и цвета закрытого списка не нужны.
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
