//! Переходы по коду: ищет определения, реализации и использования, подчёркивает ссылку под
//! указателем с Ctrl, рисует значки у методов по иерархии типов и подсказку о переходе у курсора.

mod locations;
mod marks;
pub mod msg;

use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::TextPosition;
use pepe_lib::{
    keymap::Gesture,
    lang::syntax::Language,
    lsp::LocationKind,
    nav::{
        HINT_DURATION, NOTHING_FOUND, hierarchy::Hierarchy, links::link_at, namespace_at,
        namespace_dir,
    },
};
use pepe_ui::{
    draw::{DrawList, UiStyle, text_tooltip},
    text::{Phrase, UiText, shown, t},
};

use crate::{
    config::view::Languages,
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed, Reply,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::HitInfo,
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceId, PlaceView, Point,
            PointerTarget, Project, Rect, Window,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::msg::FilesMsg,
    panes::view::ShownFiles,
    servers::{
        Servers,
        msg::{QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::view::{
        Caret, Decorations, HoveredChar, PositionOnScreen, Text, Viewport, text_position,
    },
};
use locations::LocationsMenu;
use marks::MethodIcons;
use msg::{CtrlWord, NavMsg};

const CTRL_WORD_REQUEST: RequestSlot = RequestSlot::new("ctrl word");

const HINT_AREA: AreaKey = AreaKey {
    component: ComponentId::Nav,
    area: AreaId::InfoPopup,
};

const HINT_DEADLINE: &str = "подсказка о переходе";

/// Подсказка о переходе у курсора.
struct NavigationHint {
    text: String,
    path: PathBuf,
    at: (usize, usize),
    expires_at: Instant,
    /// Первое место указателя после появления подсказки: когда он уйдёт с него, она исчезнет.
    pointer_start: Option<(PathBuf, (usize, usize))>,
}

/// Ссылка под указателем с Ctrl: файл, слово (строка, начало, конец) и адрес, если это веб-ссылка.
#[derive(Clone, Debug, PartialEq)]
struct HoveredLink {
    path: PathBuf,
    word: (usize, usize, usize),
    url: Option<String>,
}

#[derive(Default)]
pub struct Nav {
    method_icons: TrackedMap<MethodIcons>,
    hint: TrackedMap<NavigationHint>,
    hierarchy: Hierarchy,
    /// Корень проекта, к которому относится иерархия.
    root: Option<PathBuf>,
    /// Место текста под указателем.
    hovered_char: Option<(PathBuf, (usize, usize))>,
    /// Последнее прочитанное значение `HoveredChar`. После прокрутки `hovered_char` сброшен, и по
    /// этому полю видно, что указатель ещё не сдвинулся.
    last_hovered_char: Option<(PathBuf, (usize, usize))>,
    /// Прокрутка текста под указателем, когда он встал на это место.
    scroll_position: (f64, f64),
    /// Слово под указателем с Ctrl, о котором спросили: файл, ревизия, строка и начало.
    ctrl_word_key: Option<(PathBuf, u64, usize, usize)>,
    link: Option<HoveredLink>,
    /// Номер последнего вопроса о местах и пришёл ли на него ответ.
    locations_request: Option<(u64, bool)>,
    serial: u64,
    locations_menu: Option<LocationsMenu>,
    list_id: u64,
    /// Файлы, цвета которых запрошены для списка.
    color_requests: Vec<PathBuf>,
    /// Скрытые в списке виды использований, по биту на вид; сохраняются до закрытия редактора.
    hidden_usages: u8,
    /// Ревизия структуры открытого текста, из которой взяты его типы.
    outline_revisions: BTreeMap<PathBuf, u64>,
    /// Строки открытого текста, для классов которых построены значки.
    icon_lines: BTreeMap<PathBuf, Range<usize>>,
    /// Номер последнего вопроса о шаге иерархии; из него получается место запроса.
    hierarchy_request: u64,
}

views_from_state! { Nav {
    method_icons: MethodIcons[path: PathBuf] => { Decorations((ComponentId::Nav, path)) }
    hint: NavigationHint[id: ()] => {
        Area(HINT_AREA),
        Place(PlaceId { area: HINT_AREA, parent: HINT_AREA }),
    }
} }

impl ComputeView<Area> for NavigationHint {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for NavigationHint {
    /// Прямоугольник строки курсора, пока он виден: подсказка рисуется под ним.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let Some(PositionOnScreen::Visible(at, _)) = text_position(&self.path, self.at, views)
        else {
            return PlaceView::default();
        };
        let line = views.style().line() as f64;

        Rect::new(at.x, at.y - line, 1.0, line).into()
    }
}

impl Nav {
    /// Файл, показанный в активной панели.
    fn shown_path(cx: &Cx<Self>) -> Option<PathBuf> {
        cx.read::<ShownFiles>(&())?.active().cloned()
    }

    fn caret_position(path: &PathBuf, cx: &Cx<Self>) -> Option<TextPosition> {
        Some(cx.read::<Caret>(path)?.position)
    }

    /// Показывает подсказку `text` у курсора показанного текста.
    fn show_hint(&mut self, text: String, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown_path(cx) else {
            return;
        };
        let Some(position) = Self::caret_position(&path, cx) else {
            return;
        };
        let hint = NavigationHint {
            text,
            path,
            at: (position.line, position.column),
            expires_at: cx.now + HINT_DURATION,
            pointer_start: None,
        };
        self.hint.insert((), hint, cx);
    }

    /// Ctrl+B: открывает ссылку под курсором в браузере, для пространства имён PHP показывает его
    /// каталог в дереве, а в остальных случаях переходит к определению.
    fn follow_link(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown_path(cx) else {
            return;
        };
        let (Some(text), Some(position)) =
            (cx.read::<Text>(&path), Self::caret_position(&path, cx))
        else {
            return;
        };
        // Курсор стоит между символами: за последним знаком адреса он ещё у этого адреса.
        let previous = TextPosition {
            column: position.column.saturating_sub(1),
            ..position
        };
        let link = [position, previous]
            .iter()
            .find_map(|&place| link_at(&text.snapshot, place));
        if let Some((_, address)) = link {
            cx.tell(UiText::OpenLink, Phrase::Opening(shown(&address)));
            let query = Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
            return cx.query(query, NavMsg::Browsed);
        }
        // Пространство имён понятно и при выключенном языке.
        let languages = cx.read::<Languages>(&());
        let php = languages.and_then(|it| it.files().language_of(&path)) == Some(Language::Php);
        let line = text.snapshot.line(position.line);
        let Some(namespace) = php.then(|| namespace_at(&line, position.column)).flatten() else {
            return self.find_locations(LocationKind::Definition, None, cx);
        };
        let root = locations::project_root(cx);
        let query = Query::new(WorkQueue::Reads, move |system| {
            let read_text = |file: &Path| {
                let (buffer, _) = system.read(file, None).ok()?;
                let text = buffer.snapshot();
                let lines: Vec<String> = (0..text.line_count())
                    .map(|index| text.line(index))
                    .collect();

                Some(lines.join("\n"))
            };
            let is_dir = |dir: &Path| system.list_dir(dir).is_ok();

            namespace_dir((&root, &path, &namespace), read_text, is_dir)
        });
        cx.query(
            query.in_slot(RequestSlot::new("namespace")),
            NavMsg::Namespace,
        );
    }

    /// Обновляет ссылку под указателем. С зажатым Ctrl веб-ссылка подчёркивается сразу, а о слове
    /// спрашивается сервер: если у слова есть определение, оно станет ссылкой. Без Ctrl ссылки нет.
    fn update_link(&mut self, cx: &mut Cx<Self>) {
        let is_pointer_free = cx
            .read::<PointerTarget>(&())
            .is_none_or(|hovered| hovered.captured.is_none());
        let is_modifier_held =
            is_pointer_free && cx.views().are_modifiers_held(Gesture::Jump.mods());
        let shown_path = Self::shown_path(cx);
        let hovered_char = (self.hovered_char.clone())
            .filter(|(path, _)| is_modifier_held && Some(path) == shown_path.as_ref());
        let text = hovered_char
            .as_ref()
            .and_then(|(path, _)| cx.read::<Text>(path));
        let text_link =
            hovered_char
                .as_ref()
                .zip(text)
                .and_then(|((path, (line, column)), text)| {
                    let position = TextPosition {
                        line: *line,
                        column: *column,
                    };
                    let ((start, end), address) = link_at(&text.snapshot, position)?;

                    Some(HoveredLink {
                        path: path.clone(),
                        word: (*line, start, end),
                        url: Some(address),
                    })
                });
        if text_link.is_some() {
            self.ctrl_word_key = None;
            return self.set_link(text_link, cx);
        }
        if self.link.as_ref().is_some_and(|link| link.url.is_some()) {
            self.set_link(None, cx);
        }
        let word = hovered_char
            .zip(text)
            .and_then(|((path, (line, column)), text)| {
                let (start, end) = text.snapshot.word_at(line, column)?;
                let revision = text.revision();
                let can_ask = text.is_supported && text.served_as().is_some();

                Some((
                    CtrlWord {
                        path,
                        revision,
                        line,
                        start,
                        end,
                    },
                    can_ask,
                ))
            });
        let word_key = (word.as_ref())
            .map(|(word, _)| (word.path.clone(), word.revision, word.line, word.start));
        if word_key == self.ctrl_word_key {
            return;
        }
        self.ctrl_word_key = word_key;
        self.set_link(None, cx);
        cx.cancel(CTRL_WORD_REQUEST);
        let Some((word, true)) = word else {
            return;
        };
        let question = ServerQuestion {
            path: word.path.clone(),
            revision: word.revision,
            kind: QuestionKind::Target(TextPosition {
                line: word.line,
                column: word.start,
            }),
        };
        cx.ask::<Servers>(question, CTRL_WORD_REQUEST, move |reply| {
            NavMsg::CtrlWordAnswered(word.clone(), reply)
        });
    }

    /// Подчёркивает слово под указателем с Ctrl, если определение нашлось, текст не менялся и
    /// указатель всё ещё на этом слове.
    fn ctrl_word_answered(
        &mut self,
        word: CtrlWord,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) = reply
        else {
            return;
        };
        let has_definition =
            matches!(&*answer.answer, ServerAnswer::Locations(locations) if !locations.is_empty());
        let is_same_text =
            cx.read::<Text>(&word.path).map(|text| text.revision()) == Some(word.revision);
        let word_key = (word.path.clone(), word.revision, word.line, word.start);
        let is_still_hovered = self.ctrl_word_key == Some(word_key);
        let link = (has_definition && is_same_text && is_still_hovered).then_some(HoveredLink {
            word: (word.line, word.start, word.end),
            path: word.path,
            url: None,
        });
        self.set_link(link, cx);
    }

    fn set_link(&mut self, link: Option<HoveredLink>, cx: &mut Cx<Self>) {
        if self.link == link {
            return;
        }
        if let Some(old_link) = self.link.take()
            && let Some(method_icons) = self.method_icons.get_mut(&old_link.path, cx)
        {
            method_icons.decorations.link = None;
        }
        if let Some(new_link) = &link {
            match self.method_icons.get_mut(&new_link.path, cx) {
                Some(method_icons) => method_icons.decorations.link = Some(new_link.word),
                None => {
                    let mut method_icons = MethodIcons::default();
                    method_icons.decorations.link = Some(new_link.word);
                    self.method_icons
                        .insert(new_link.path.clone(), method_icons, cx);
                }
            }
        }
        self.link = link;
    }

    /// Указатель сдвинулся над текстом: обновляет ссылку и убирает подсказку о переходе, если он
    /// ушёл с места, на котором был после её появления.
    fn handle_pointer_move(
        &mut self,
        hovered_char: Option<&(PathBuf, (usize, usize))>,
        cx: &mut Cx<Self>,
    ) {
        self.hovered_char = hovered_char.cloned();
        if let Some((path, _)) = hovered_char {
            self.scroll_position = Self::scroll_position(path, cx);
        }
        let has_moved = self.hint.get(&()).map(|hint| match &hint.pointer_start {
            None => false,
            Some(start) => Some(start) != hovered_char,
        });
        match has_moved {
            Some(true) => _ = self.hint.remove(&(), cx),
            Some(false) => {
                if let Some(hint) = self.hint.get_mut(&(), cx) {
                    hint.pointer_start = hovered_char.cloned();
                }
            }
            None => {}
        }
        self.update_link(cx);
    }

    /// Верх и сдвиг вбок текста `path`.
    fn scroll_position(path: &PathBuf, cx: &Cx<Self>) -> (f64, f64) {
        cx.read::<Viewport>(path)
            .map_or((0.0, 0.0), |viewport| (viewport.top, viewport.left))
    }

    /// При смене проекта забывает иерархию прежнего.
    fn sync_project(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned();
        if self.root != root {
            self.hierarchy = Hierarchy::default();
            self.root = root;
        }
    }
}

impl Component for Nav {
    const ID: ComponentId = ComponentId::Nav;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::Viewport,
        ViewTypeId::HoveredChar,
        ViewTypeId::Outline,
        ViewTypeId::LanguageServer,
        ViewTypeId::HeldModifiers,
        ViewTypeId::Project,
    ];
    type Msg = NavMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: NavMsg, cx: &mut Cx<Self>) {
        match msg {
            NavMsg::GoTo => self.follow_link(cx),
            NavMsg::ShowHint(text) => self.show_hint(text, cx),
            NavMsg::FindLocations(kind, position) => self.find_locations(kind, position, cx),
            NavMsg::OpenDeclarations(found) => self.open_declarations(found, cx),
            NavMsg::MethodIconPressed { path, line } => self.open_method_targets(&path, line, cx),
            NavMsg::LocationsFound(request, reply) => self.locations_answered(request, reply, cx),
            NavMsg::CtrlWordAnswered(word, reply) => self.ctrl_word_answered(word, reply, cx),
            NavMsg::HierarchyAnswered(step, reply) => self.hierarchy_answered(step, reply, cx),
            NavMsg::LocationPicked(id, reply) => self.handle_pick(id, reply, cx),
            NavMsg::LinesRead(id, answer) => self.show_lines(id, answer, cx),
            NavMsg::ColorsReceived { id, path, reply } => self.apply_colors((id, path), reply, cx),
            NavMsg::Namespace(Answer::Fresh(Some(dir))) => cx.send(FilesMsg::Reveal(dir)),
            NavMsg::Namespace(Answer::Fresh(None)) => self.show_hint(t(NOTHING_FOUND).into(), cx),
            NavMsg::Browsed(Answer::Fresh(Err(error))) => cx.tell_failure(UiText::OpenLink, error),
            NavMsg::Browsed(Answer::Failed) => {
                cx.tell_failure(UiText::OpenLink, UiText::InternalError);
            }
            NavMsg::Namespace(_) | NavMsg::Browsed(_) => {}
        }
    }

    /// Клавиша, кнопка и колесо убирают подсказку о переходе.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => _ = self.hint.remove(&(), cx),
            Event::Disk(DiskEvent::Changed { paths, all, .. }) => {
                self.disk_changed(paths, *all, cx);
            }
            _ => {}
        }
    }

    /// Правка сдвигает значки, а прокрутка текста под указателем убирает ссылку. Новая структура
    /// файла и смена состояния сервера обновляют значки у методов.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        self.sync_project(cx);
        match view_id {
            ViewId::HoveredChar(()) => {
                let hovered_char = cx.read::<HoveredChar>(&()).cloned();
                if hovered_char != self.last_hovered_char {
                    self.last_hovered_char.clone_from(&hovered_char);
                    self.handle_pointer_move(hovered_char.as_ref(), cx);
                }
            }
            ViewId::Text(path) => {
                self.shift_method_icons(path, cx);
                // После правки под указателем может быть другое слово.
                if self
                    .hovered_char
                    .as_ref()
                    .is_some_and(|(hovered_path, _)| hovered_path == path)
                {
                    self.update_link(cx);
                }
            }
            ViewId::Viewport(path) => {
                self.viewport_changed(path, cx);
                if self
                    .hovered_char
                    .as_ref()
                    .is_some_and(|(hovered_path, _)| hovered_path == path)
                    && Self::scroll_position(path, cx) != self.scroll_position
                {
                    self.hovered_char = None;
                    self.update_link(cx);
                }
            }
            ViewId::Outline(path) => self.read_outline(path, cx),
            ViewId::LanguageServer(_) => self.update_all_method_icons(cx),
            ViewId::HeldModifiers(()) => self.update_link(cx),
            _ => {}
        }
    }

    fn hit_test(&self, _: &AreaId, _: Point, _: Instant, _: &ViewReader) -> Option<HitInfo> {
        None
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        _: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let (Some(hint), Some(window)) = (self.hint.get(&()), views.read::<Window>(&())) else {
            return;
        };
        let window = Rect::new(0.0, 0.0, window.width, window.height);
        let places = (rect.area(), window.area());
        text_tooltip(out, (style, views.fonts()), &hint.text, places);
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        let hint = self.hint.get(&())?;

        Some(Deadline {
            at: hint.expires_at,
            redraw: RedrawNeed::Nothing,
            name: HINT_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self
            .hint
            .get(&())
            .is_some_and(|hint| hint.expires_at <= cx.now)
        {
            self.hint.remove(&(), cx);
        }
    }

    /// Забывает подсказку, ссылку, вопросы и список мест. Иерархия и значки остаются, а шаги
    /// иерархии без ответа спросят снова.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Nav {
            method_icons: std::mem::take(&mut self.method_icons),
            hierarchy: std::mem::take(&mut self.hierarchy),
            outline_revisions: std::mem::take(&mut self.outline_revisions),
            root: self.root.take(),
            serial: self.serial,
            list_id: self.list_id,
            hidden_usages: self.hidden_usages,
            hierarchy_request: self.hierarchy_request,
            ..Nav::default()
        };
        self.hierarchy.forget_unanswered();
        for path in self.method_icons.ids() {
            if self
                .method_icons
                .get(&path)
                .is_some_and(|method_icons| method_icons.decorations.link.is_some())
                && let Some(method_icons) = self.method_icons.get_mut(&path, cx)
            {
                method_icons.decorations.link = None;
            }
        }
    }
}
