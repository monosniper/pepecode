//! Места определения, реализаций, использований (C10): вопрос серверам, переход к одному месту,
//! список нескольких в меню `Popup` со строками кода и их цветами.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;
use pepe_lib::{
    infra::util,
    lang::syntax::{edit_tracking, snippets},
    lsp::PlacesKind,
    nav::{
        NOTHING, after_new, is_own_definition, own_places,
        places::{PlaceLine, read_lines},
    },
};
use pepe_ui::text::{Phrase, UiText as Words, t};

use super::{
    Nav,
    msg::{NavMsg, PlacesRequest},
};
use crate::{
    exec::{
        Cx, Reply,
        view::Project,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    highlighting::{Highlighting, msg::FileColorsRequest as Tint},
    popup::{
        Popup,
        msg::{
            Anchor, CodeSnippet, Item, MenuRequest, PlacesHeader as Head, PopupAnswer, PopupMsg,
            PopupRequest,
        },
    },
    servers::{
        Servers,
        msg::{NoAnswerReason, Question, QuestionKind, ServerResponse},
    },
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::{
        msg::{JumpCause, JumpTarget, OpenParams, TextsMsg},
        view::{Journal, Text},
    },
};

/// Место вопроса о местах.
const PLACES_REQUEST: RequestSlot = RequestSlot::new("places");
/// Место списка мест у `Popup`.
const MENU_REQUEST: RequestSlot = RequestSlot::new("place list");
/// Место чтения строк кода мест.
const LINES_REQUEST: RequestSlot = RequestSlot::new("place lines");
/// Место вопроса о цветах строк файла.
const COLORS_REQUEST: &str = "place tint";

/// Список мест у `Popup`.
pub(super) struct PlacesMenu {
    /// Номер вопроса `Popup`.
    menu: u64,
    /// Номер строк: по нему приходят строки и цвета.
    id: u64,
    /// Вопрос, свежий ответ на который его обновит.
    question: Option<u64>,
    /// Место и ревизия его открытого файла, о которой оно названо.
    places: Vec<(PathBuf, Cursor, Option<u64>)>,
    name: String,
    items: Vec<Item>,
    /// Где строка кода в строке файла: по нему режутся цвета.
    spots: Vec<Option<(usize, snippets::SnippetRange)>>,
}

/// Корень проекта.
pub(super) fn root<C: crate::exec::Component>(cx: &Cx<C>) -> PathBuf {
    cx.read::<Project>(&()).cloned().unwrap_or_default()
}

/// Строки списка: имя файла и путь от корня с номером строки.
fn rows(places: &[(PathBuf, Cursor, Option<u64>)], root: &Path) -> Vec<Item> {
    let row = |(file, place, _): &(PathBuf, Cursor, Option<u64>)| Item {
        text: util::name(file),
        detail: format!(
            "{}:{}",
            util::relative(file, root).display(),
            place.line + 1
        ),
        place: Some((file.clone(), place.line)),
        ..Item::default()
    };

    places.iter().map(row).collect()
}

impl Nav {
    /// Места вида `method` того, что стоит в месте `from` показанного текста (без него - у
    /// курсора): вопрос серверам, прежний вопрос о местах снят.
    pub(super) fn define(&mut self, method: PlacesKind, from: Option<Cursor>, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        let Some(from) = from.or_else(|| Self::cursor(&path, cx)) else {
            return;
        };
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if text.parsed_as().is_none() || !text.supported {
            let why = t(Words::NoLanguageForFile);
            return cx.send(StatusMsg::Show(Phrase::ServerNotAsked(&why).to_string()));
        }
        self.serial += 1;
        self.places_request = Some((self.serial, false));
        let asked = PlacesRequest {
            serial: self.serial,
            method,
            from,
            path: path.clone(),
            revision: text.revision(),
        };
        let question = Question {
            path,
            revision: asked.revision,
            kind: QuestionKind::Places(method, from),
        };
        cx.ask::<Servers>(question, PLACES_REQUEST, move |reply| {
            NavMsg::PlacesFound(asked.clone(), reply)
        });
    }

    /// Ответ серверов о местах (C10 шаг 4): вопрос сменился или показан другой текст - отброшен;
    /// свежий после сохранённого - новые строки открытого им списка.
    pub(super) fn places_answered(
        &mut self,
        asked: PlacesRequest,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Some((serial, answered)) = self.places_request.filter(|it| it.0 == asked.serial) else {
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
        let ServerAnswer::Places(places) = &*said.found else {
            return;
        };
        if !(shown && same) {
            return;
        }
        self.places_request = Some((serial, true));
        self.show_places(asked, places.clone(), answered, cx);
    }

    /// Отказ серверов: их слова - в строку статуса; текст сменился, пока сервер готовился, -
    /// вопрос заново у курсора (C10 шаг 6).
    fn refused(&mut self, asked: PlacesRequest, why: NoAnswerReason, cx: &mut Cx<Self>) {
        match why {
            NoAnswerReason::Failed(words) => cx.send(StatusMsg::Fail(words)),
            NoAnswerReason::Stale if Self::shown(cx).is_some_and(|path| path == asked.path) => {
                self.define(asked.method, None, cx);
            }
            _ => {}
        }
    }

    fn show_places(
        &mut self,
        asked: PlacesRequest,
        mut places: Vec<(PathBuf, usize, usize)>,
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
        if after_new(&before) {
            places.truncate(1);
        }
        let root = root(cx);
        let (places, hidden) = match asked.method {
            PlacesKind::Implementation => own_places(places, &asked.path, &root),
            _ => (places, 0),
        };
        // Места ответа - о нынешнем тексте: правки между ответом и выбором закрывают список.
        let places: Vec<_> = (places.into_iter())
            .map(|(file, line, column)| (file, Cursor { line, column }, None))
            .collect();
        if fresh {
            return self.refresh(asked.serial, places, cx);
        }
        if places.is_empty() && hidden > 0 {
            return self.show_hint(Phrase::OnlyInLibraries(hidden).to_string(), cx);
        }
        let own = (places.iter()).map(|(file, at, _)| (file.clone(), at.line, at.column));
        let own: Vec<_> = own.collect();
        if is_own_definition(&own, (&asked.path, asked.from.line), asked.method) {
            return self.define(PlacesKind::References, Some(asked.from), cx);
        }
        match places.as_slice() {
            [] => self.show_hint(NOTHING.into(), cx),
            [(file, at, known)] => Self::jump((file.clone(), *at, *known), false, cx),
            _ => {
                let name = Self::word_at(&asked.path, asked.from, cx);
                let anchor = Anchor::Text(asked.path.clone(), (asked.from.line, asked.from.column));
                self.open_menu(places, (asked.method, name, Some(asked.serial)), anchor, cx);
            }
        }
    }

    /// Слово в месте `at` текста `path`: имя, о местах которого спросили.
    fn word_at(path: &PathBuf, at: Cursor, cx: &Cx<Self>) -> String {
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
    /// назвали, - место едет за правками. `aside` - в соседнюю панель.
    pub(super) fn jump(
        (path, at, known): (PathBuf, Cursor, Option<u64>),
        aside: bool,
        cx: &mut Cx<Self>,
    ) {
        let moves = known.and_then(|revision| cx.read::<Journal>(&path)?.changes_since(revision));
        let at = match moves {
            Some(moves) => {
                let ((line, column), _) =
                    edit_tracking::place_after_edit((at.line, at.column), &moves, |spot| {
                        spot.utf16
                    });
                Cursor { line, column }
            }
            None => at,
        };
        let how = OpenParams {
            in_other_pane: aside,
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
        places: Vec<(PathBuf, Cursor, Option<u64>)>,
        (method, name, question): (PlacesKind, String, Option<u64>),
        anchor: Anchor,
        cx: &mut Cx<Self>,
    ) {
        let items = rows(&places, &root(cx));
        let title = match method {
            PlacesKind::Definition => Words::Definitions,
            PlacesKind::Implementation => Words::Implementations,
            PlacesKind::References => Words::Usages,
        };
        let hidden = (method == PlacesKind::References).then_some(self.hidden_usages);
        let head = Head {
            title,
            name: name.clone(),
            hidden,
        };
        self.list_id += 1;
        let id = self.list_id;
        let listing = MenuRequest {
            origin: None,
            anchor,
            items: items.clone(),
            two_line_rows: false,
            places: Some(head),
        };
        cx.ask::<Popup>(PopupRequest::Menu(listing), MENU_REQUEST, move |reply| {
            NavMsg::Picked(id, reply)
        });
        let spots = vec![None; places.len()];
        self.places_menu = Some(PlacesMenu {
            menu: id,
            id,
            question,
            places,
            name,
            items,
            spots,
        });
        self.read_lines(cx);
    }

    /// Строки кода мест открытого списка: открытые тексты - из опубликованного, прочие - с диска.
    fn read_lines(&mut self, cx: &mut Cx<Self>) {
        let Some(list) = &self.places_menu else {
            return;
        };
        let id = list.id;
        let known: Vec<Option<String>> = (list.places.iter())
            .map(|(file, at, _)| {
                let text = &cx.read::<Text>(file)?.snapshot;
                (at.line < text.line_count()).then(|| text.line(at.line))
            })
            .collect();
        let places: Vec<(PathBuf, Cursor)> = (list.places.iter())
            .map(|(file, at, _)| (file.clone(), *at))
            .collect();
        let name = list.name.chars().count();
        let read = Query::new(WorkQueue::Reads, move |world| {
            let text = |file: &Path| {
                let (buffer, _) = world.read(file, None).ok()?;
                let text = buffer.snapshot();
                let lines: Vec<String> = (0..text.line_count()).map(|at| text.line(at)).collect();

                Some(lines.join("\n"))
            };

            read_lines(&places, known, name, text)
        });
        cx.query(read.in_slot(LINES_REQUEST), move |answer| {
            NavMsg::Lines(id, answer)
        });
    }

    /// Свежий ответ на вопрос `question`: открытый им список получает новые места.
    fn refresh(
        &mut self,
        question: u64,
        places: Vec<(PathBuf, Cursor, Option<u64>)>,
        cx: &mut Cx<Self>,
    ) {
        let items = rows(&places, &root(cx));
        let Some(list) = self
            .places_menu
            .as_mut()
            .filter(|it| it.question == Some(question))
        else {
            return;
        };
        self.list_id += 1;
        list.id = self.list_id;
        list.spots = vec![None; places.len()];
        (list.places, list.items) = (places, items.clone());
        cx.send(PopupMsg::ReplaceItems {
            owner: crate::exec::ComponentId::Nav,
            items,
        });
        self.read_lines(cx);
    }

    /// Строки кода мест списка `id` прочитаны (C10 шаг 8): встают в его строки, цвета кусков -
    /// вопросом `Parse` о каждом файле, снизу вверх.
    pub(super) fn show_lines(
        &mut self,
        id: u64,
        answer: Answer<Vec<PlaceLine>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(lines) | Answer::Cached(lines)) = answer else {
            return;
        };
        let Some(list) = self.places_menu.as_mut().filter(|it| it.id == id) else {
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
            list.spots[line.row] = Some((list.places[line.row].1.line, line.spot));
        }
        let items = list.items.clone();
        let mut files: Vec<PathBuf> = Vec::new();
        for (file, ..) in &list.places {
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
            let question = Tint {
                path: path.clone(),
                from_tabs: true,
            };
            cx.ask::<Highlighting>(
                question,
                RequestSlot::for_file(COLORS_REQUEST, &path),
                move |reply| NavMsg::ColorsReady {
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
        let Some(list) = self.places_menu.as_mut().filter(|it| it.id == id) else {
            return;
        };
        let rows = (list.items.iter_mut()).zip(&list.places).zip(&list.spots);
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

    /// Выбор в списке `id` (C10 шаги 9, 10): место - переход, вид использований - помнится для
    /// следующих списков; закрытый список забыт.
    pub(super) fn handle_pick(&mut self, id: u64, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        if self.places_menu.as_ref().is_none_or(|it| it.menu != id) {
            return;
        }
        match reply {
            Reply::Answered(PopupAnswer::Filter(bit)) => self.hidden_usages ^= 1 << bit,
            Reply::Answered(PopupAnswer::Item { item, aside }) => {
                let place = self
                    .places_menu
                    .take()
                    .and_then(|it| it.places.into_iter().nth(item));
                self.forget_list(cx);
                if let Some(place) = place {
                    Self::jump(place, aside, cx);
                }
            }
            _ => {
                self.places_menu = None;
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
