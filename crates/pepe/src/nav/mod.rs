//! Переходы: определение, реализации, использования со списком мест; ссылка под указателем с
//! Ctrl; пространство имён PHP в дереве; иерархия типов и значки у методов; подсказка о переходе.

mod locations;
mod marks;
pub mod msg;

use std::{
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
    draw::{DrawList, Face, TooltipLabel, UiStyle},
    text::Phrase,
};

use crate::{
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
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::view::{
        Caret, Decorations, HoveredChar, PositionOnScreen, Text, Viewport, text_position,
    },
};
use locations::LocationsMenu;
use marks::MethodIcons;
use msg::{CtrlWord, NavMsg};

/// Место запроса о слове под указателем с Ctrl.
const CTRL_WORD_REQUEST: RequestSlot = RequestSlot::new("ctrl word");

const HINT_AREA: AreaKey = AreaKey {
    component: ComponentId::Nav,
    area: AreaId::InfoPopup,
};

const HINT_DEADLINE: &str = "подсказка о переходе";

/// Подсказка о переходе у курсора: текст, место, срок и первое место указателя после появления.
struct NavigationHint {
    text: String,
    path: PathBuf,
    at: (usize, usize),
    until: Instant,
    from: Option<(PathBuf, (usize, usize))>,
}

/// Ссылка под указателем с Ctrl: текст, слово и адрес, если это ссылка в тексте.
#[derive(Clone, Debug, PartialEq)]
struct HoveredLink {
    path: PathBuf,
    word: (usize, usize, usize),
    url: Option<String>,
}

#[derive(Default)]
pub struct Nav {
    decor: TrackedMap<MethodIcons>,
    hint: TrackedMap<NavigationHint>,
    hierarchy: Hierarchy,
    /// Корень проекта, к которому относится иерархия.
    root: Option<PathBuf>,
    /// Место текста под указателем.
    hovered_char: Option<(PathBuf, (usize, usize))>,
    /// Последнее прочитанное `HoveredChar`: место под указателем, сдвинувшееся с прокруткой, не
    /// возвращается, пока указатель не сдвинется.
    last_hovered_char: Option<(PathBuf, (usize, usize))>,
    /// Верх и сдвиг вбок текста под указателем, когда он встал на это место.
    scrolled: (f64, f64),
    /// Слово под указателем с Ctrl, о котором спросили: текст, ревизия, строка и начало.
    ctrl_word_key: Option<(PathBuf, u64, usize, usize)>,
    link: Option<HoveredLink>,
    /// Номер последнего вопроса о местах и пришёл ли на него ответ.
    locations_request: Option<(u64, bool)>,
    serial: u64,
    locations_menu: Option<LocationsMenu>,
    list_id: u64,
    /// Файлы, о цветах которых спросили для списка.
    color_requests: Vec<PathBuf>,
    /// Скрытые виды мест использования битами: помнятся до закрытия редактора.
    hidden_usages: u8,
    /// Ревизия структуры открытого текста, из которой взяты его типы.
    outlined: std::collections::BTreeMap<PathBuf, u64>,
    /// Номер вопроса о шаге иерархии: его место.
    hierarchy_request: u64,
}

views_from_state! { Nav {
    decor: MethodIcons[path: PathBuf] => { Decorations((ComponentId::Nav, path)) }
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
    /// Под курсором, пока он виден: место нижнего края его строки.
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
    /// Текст активной панели.
    fn shown(cx: &Cx<Self>) -> Option<PathBuf> {
        cx.read::<ShownFiles>(&())?.active().cloned()
    }

    fn caret_position(path: &PathBuf, cx: &Cx<Self>) -> Option<TextPosition> {
        Some(cx.read::<Caret>(path)?.position)
    }

    /// Подсказка о переходе `text` у курсора показанного текста.
    fn show_hint(&mut self, text: String, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        let Some(at) = Self::caret_position(&path, cx) else {
            return;
        };
        let told = NavigationHint {
            text,
            path,
            at: (at.line, at.column),
            until: cx.now + HINT_DURATION,
            from: None,
        };
        self.hint.insert((), told, cx);
    }

    /// Ctrl+B: ссылка под курсором - браузеру, часть пространства имён PHP - каталогом в дереве,
    /// иначе - переход к определению.
    fn follow_link(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        let (Some(text), Some(position)) =
            (cx.read::<Text>(&path), Self::caret_position(&path, cx))
        else {
            return;
        };
        if let Some((_, address)) = link_at(&text.snapshot, position) {
            cx.send(StatusMsg::Show(Phrase::Opening(&address).to_string()));
            let browse = Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
            return cx.query(browse, NavMsg::Browsed);
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "пространство имён PHP - по имени файла и при выключенном языке"
        )]
        let php = Language::of(&path) == Some(Language::Php);
        let line = text.snapshot.line(position.line);
        let Some(namespace) = php.then(|| namespace_at(&line, position.column)).flatten() else {
            return self.find_locations(LocationKind::Definition, None, cx);
        };
        let root = locations::root(cx);
        let find = Query::new(WorkQueue::Reads, move |system| {
            let read = |file: &Path| {
                let (buffer, _) = system.read(file, None).ok()?;
                let text = buffer.snapshot();
                let lines: Vec<String> = (0..text.line_count()).map(|at| text.line(at)).collect();

                Some(lines.join("\n"))
            };
            let is_dir = |dir: &Path| system.list_dir(dir).is_ok();

            namespace_dir((&root, &path, &namespace), read, is_dir)
        });
        cx.query(
            find.in_slot(RequestSlot::new("namespace")),
            NavMsg::Namespace,
        );
    }

    /// Указатель над текстом или Ctrl сменился: ссылка в тексте под указателем с Ctrl
    /// подчёркивается, иначе о слове спрашивается сервер - есть определение, слово станет ссылкой;
    /// без Ctrl ссылки нет.
    fn update_link(&mut self, cx: &mut Cx<Self>) {
        let free = cx
            .read::<PointerTarget>(&())
            .is_none_or(|hovered| hovered.captured.is_none());
        let held = free && cx.views().are_modifiers_held(Gesture::Jump.mods());
        let shown = Self::shown(cx);
        let pointed =
            (self.hovered_char.clone()).filter(|(path, _)| held && Some(path) == shown.as_ref());
        let text = pointed.as_ref().and_then(|(path, _)| cx.read::<Text>(path));
        let url = pointed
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
        if url.is_some() {
            self.ctrl_word_key = None;
            return self.set_link(url, cx);
        }
        if self.link.as_ref().is_some_and(|link| link.url.is_some()) {
            self.set_link(None, cx);
        }
        let word = pointed
            .zip(text)
            .and_then(|((path, (line, column)), text)| {
                let (start, end) = text.snapshot.word_at(line, column)?;
                let revision = text.revision();
                let asks = text.supported && text.parsed_as().is_some();

                Some((
                    CtrlWord {
                        path,
                        revision,
                        line,
                        start,
                        end,
                    },
                    asks,
                ))
            });
        let key = (word.as_ref()).map(|(it, _)| (it.path.clone(), it.revision, it.line, it.start));
        if key == self.ctrl_word_key {
            return;
        }
        self.ctrl_word_key = key;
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

    /// Ответ о слове под указателем с Ctrl: слово - ссылка, если определение есть, текст тот же и
    /// указатель с него не ушёл.
    fn ctrl_word_answered(
        &mut self,
        word: CtrlWord,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(ServerResponse::Cached(said) | ServerResponse::Fresh(said)) = reply
        else {
            return;
        };
        let found = matches!(&*said.found, ServerAnswer::Locations(places) if !places.is_empty());
        let same = cx.read::<Text>(&word.path).map(|text| text.revision()) == Some(word.revision);
        let asked = (word.path.clone(), word.revision, word.line, word.start);
        let pointed = self.ctrl_word_key == Some(asked);
        let link = (found && same && pointed).then_some(HoveredLink {
            word: (word.line, word.start, word.end),
            path: word.path,
            url: None,
        });
        self.set_link(link, cx);
    }

    /// Ссылка под указателем - `link`.
    fn set_link(&mut self, link: Option<HoveredLink>, cx: &mut Cx<Self>) {
        if self.link == link {
            return;
        }
        if let Some(old) = self.link.take()
            && let Some(method_icons) = self.decor.get_mut(&old.path, cx)
        {
            method_icons.decor.link = None;
        }
        if let Some(new) = &link {
            match self.decor.get_mut(&new.path, cx) {
                Some(method_icons) => method_icons.decor.link = Some(new.word),
                None => {
                    let mut method_icons = MethodIcons::default();
                    method_icons.decor.link = Some(new.word);
                    self.decor.insert(new.path.clone(), method_icons, cx);
                }
            }
        }
        self.link = link;
    }

    /// Указатель сдвинулся над текстом: ссылка заново, подсказка о переходе исчезает, если он ушёл
    /// с первого своего места после её появления.
    fn handle_pointer_move(&mut self, at: Option<&(PathBuf, (usize, usize))>, cx: &mut Cx<Self>) {
        self.hovered_char = at.cloned();
        if let Some((path, _)) = at {
            self.scrolled = Self::scroll(path, cx);
        }
        let moved = self.hint.get(&()).map(|told| match &told.from {
            None => false,
            Some(from) => Some(from) != at,
        });
        match moved {
            Some(true) => _ = self.hint.remove(&(), cx),
            Some(false) => {
                if let Some(told) = self.hint.get_mut(&(), cx) {
                    told.from = at.cloned();
                }
            }
            None => {}
        }
        self.update_link(cx);
    }

    /// Верх и сдвиг вбок текста `path`.
    fn scroll(path: &PathBuf, cx: &Cx<Self>) -> (f64, f64) {
        cx.read::<Viewport>(path)
            .map_or((0.0, 0.0), |it| (it.top, it.left))
    }

    /// Проект сменился: иерархия прежнего забыта.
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
            NavMsg::FindLocations(method, from) => self.find_locations(method, from, cx),
            NavMsg::MethodIconPressed { path, line } => self.open_method_targets(&path, line, cx),
            NavMsg::LocationsFound(asked, reply) => self.locations_answered(asked, reply, cx),
            NavMsg::CtrlWordAnswered(word, reply) => self.ctrl_word_answered(word, reply, cx),
            NavMsg::HierarchyAnswered(step, reply) => self.hierarchy_answered(step, reply, cx),
            NavMsg::LocationPicked(id, reply) => self.handle_pick(id, reply, cx),
            NavMsg::LinesRead(id, answer) => self.show_lines(id, answer, cx),
            NavMsg::ColorsReceived { id, path, reply } => self.apply_colors((id, path), reply, cx),
            NavMsg::Namespace(Answer::Fresh(Some(dir))) => cx.send(FilesMsg::Reveal(dir)),
            NavMsg::Namespace(Answer::Fresh(None)) => self.show_hint(NOTHING_FOUND.into(), cx),
            NavMsg::Browsed(Answer::Fresh(Err(error))) => cx.send(StatusMsg::Fail(error)),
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

    /// Правка двигает значки и убирает ссылку; содержимое, сдвинувшееся под указателем, убирает
    /// ссылку; новая структура файла - значки заново; сервер прочёл проект - иерархия
    /// спрашивается.
    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        self.sync_project(cx);
        match key {
            ViewId::HoveredChar(()) => {
                let at = cx.read::<HoveredChar>(&()).cloned();
                if at != self.last_hovered_char {
                    self.last_hovered_char.clone_from(&at);
                    self.handle_pointer_move(at.as_ref(), cx);
                }
            }
            ViewId::Text(path) => {
                self.sync_with_text(path, cx);
                // Слово под указателем могло смениться.
                if self.hovered_char.as_ref().is_some_and(|(at, _)| at == path) {
                    self.update_link(cx);
                }
            }
            ViewId::Viewport(path) => {
                if self.hovered_char.as_ref().is_some_and(|(at, _)| at == path)
                    && Self::scroll(path, cx) != self.scrolled
                {
                    self.hovered_char = None;
                    self.update_link(cx);
                }
            }
            ViewId::Outline(path) => self.read_outline(path, cx),
            ViewId::LanguageServer(_) => self.resolve_all(cx),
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
        let (Some(told), Some(window)) = (self.hint.get(&()), views.read::<Window>(&())) else {
            return;
        };
        let chip = TooltipLabel {
            face: Face::Caption,
            text: &told.text,
            hint: "",
        };
        let window = Rect::new(0.0, 0.0, window.width, window.height);
        chip.draw_below(out, style, views.fonts(), rect.area(), window.area());
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        let told = self.hint.get(&())?;

        Some(Deadline {
            at: told.until,
            redraw: RedrawNeed::Nothing,
            name: HINT_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.hint.get(&()).is_some_and(|told| told.until <= cx.now) {
            self.hint.remove(&(), cx);
        }
    }

    /// Подсказка, ссылка, вопросы и список забыты (шаги иерархии без ответа спросят снова);
    /// иерархия и значки остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Nav {
            decor: std::mem::take(&mut self.decor),
            hierarchy: std::mem::take(&mut self.hierarchy),
            outlined: std::mem::take(&mut self.outlined),
            root: self.root.take(),
            serial: self.serial,
            list_id: self.list_id,
            hidden_usages: self.hidden_usages,
            hierarchy_request: self.hierarchy_request,
            ..Nav::default()
        };
        self.hierarchy.forget_unanswered();
        for path in self.decor.ids() {
            if self
                .decor
                .get(&path)
                .is_some_and(|method_icons| method_icons.decor.link.is_some())
                && let Some(method_icons) = self.decor.get_mut(&path, cx)
            {
                method_icons.decor.link = None;
            }
        }
    }
}
