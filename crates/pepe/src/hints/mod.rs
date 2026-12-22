//! Подсказки: о слове под указателем, параметры у курсора, подсказки в коде.

mod breadcrumbs;
mod card;
mod docs;
mod inlays;
pub mod msg;
mod signature;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use pepe_lib::{
    hints::hover::{HOVER_DELAY, InfoLine, lines, markdown},
    lang::syntax::Language,
};
use pepe_ui::{
    draw::{DrawList, UiStyle, parts::Painter},
    keys::KeyAction,
    text::Phrase,
};

use crate::{
    completion::view::CompletionList,
    config::view::{InlaySetting, LanguagesView, ToolCommandsView},
    diag::view::HoveredProblem,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed, Reply,
        TrackedMap, TrackingReader, UserInputKind, ViewId, ViewReader, ViewTypeId,
        input::{Button, CursorIcon, HitInfo, HitSpot, Input, Mods},
        view::{Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceId, Point, Rect},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::text_area,
    popup::view::OpenMenu,
    servers::{
        Servers,
        msg::{QuestionKind, ServerQuestion, ServerResponse},
    },
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::{
        msg::TextsEvent,
        view::{Decorations, HoveredChar, Text, Viewport, current_text},
    },
};
use breadcrumbs::BreadcrumbsBar;
use card::{card, card_path};
use docs::DocblocksState;
use inlays::InlayState;
use msg::{HintsMsg, HoveredWord};
use signature::{SIGNATURE_REQUEST, SignatureState, signature_hint_view, signature_widget};
use view::{Breadcrumbs, Hover, HoverView, InlayHints, InlayHintsView, SignatureHint};

/// Место запроса о слове.
const HOVER_REQUEST: RequestSlot = RequestSlot::new("hover");
const HOVER_DEADLINE: &str = "подсказка у слова";

const CARD_AREA: AreaKey = AreaKey {
    component: ComponentId::Hints,
    area: AreaId::InfoPopup,
};

const SIGNATURE_AREA: AreaKey = AreaKey {
    component: ComponentId::Hints,
    area: AreaId::Signature,
};

#[derive(Default)]
pub struct Hints {
    /// Слово под указателем и когда спросить о нём.
    word: Option<HoveredWord>,
    due: Option<Instant>,
    hover: TrackedMap<HoverState>,
    /// Окошко подсказки: есть подсказка о слове или замечание под указателем, меню закрыто.
    card: TrackedMap<HoverCardAnchor>,
    signature: TrackedMap<SignatureState>,
    /// Подсказки в коде включены: по нынешней настройке.
    inlays_on: Option<bool>,
    inlay_hints: TrackedMap<InlayState>,
    inlay_requests: BTreeMap<PathBuf, inlays::InlayRequest>,
    /// Серверы и языки настроек, при которых языки без сервера найдены.
    server_settings: Option<(Option<ToolCommandsView>, Option<LanguagesView>)>,
    docs: TrackedMap<DocblocksState>,
    /// Языки без сервера: о подсказках в коде их текстов не спрашивают до смены настроек.
    languages_without_server: BTreeSet<Language>,
    /// Полосы хлебных крошек показанных текстов.
    breadcrumbs: TrackedMap<BreadcrumbsBar>,
}

struct HoverState(HoverView);

/// Окошко подсказки о слове и замечания под указателем, одно на обоих: строка
/// замечания - первой в карточке; без подсказки - одна она под началом слова под указателем, не
/// на слове - у указателя. Внутри - то слово: файл и место его начала.
struct HoverCardAnchor(Option<(PathBuf, (usize, usize))>);

views_from_state! { Hints {
    hover: HoverState[id: ()] => { Hover(id) }
    card: HoverCardAnchor[id: ()] => {
        Area(CARD_AREA),
        Place(PlaceId { area: CARD_AREA, parent: CARD_AREA }),
    }
    signature: SignatureState[id: ()] => {
        SignatureHint(id),
        Area(SIGNATURE_AREA),
        Place(PlaceId { area: SIGNATURE_AREA, parent: SIGNATURE_AREA }),
    }
    inlay_hints: InlayState[path: PathBuf] => { InlayHints(path) }
    docs: DocblocksState[id: (ComponentId, PathBuf)] => { Decorations(id) }
    breadcrumbs: BreadcrumbsBar[path: PathBuf] => {
        Breadcrumbs(path),
        Area(AreaKey { component: ComponentId::Hints, area: AreaId::Breadcrumbs(path) }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Hints, area: AreaId::Breadcrumbs(path) }, .. })
            = { let area = breadcrumbs::bar_area(path); PlaceId { parent: area.clone(), area } },
    }
} }

impl ComputeView<InlayHints> for InlayState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> InlayHintsView {
        self.view()
    }
}

impl ComputeView<Hover> for HoverState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> HoverView {
        self.0.clone()
    }
}

impl ComputeView<Area> for HoverCardAnchor {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

/// Верх и левый край видимого текста: прокрутка вниз и вбок убирает подсказку о слове.
fn scroll(views: &ViewReader, path: &PathBuf) -> Option<(u64, u64)> {
    let view = views.read::<Viewport>(path)?;

    Some((view.top.to_bits(), view.left.to_bits()))
}

impl Hints {
    /// Слово под свободным указателем в поддержанном тексте с фокусом; без Ctrl.
    fn hovered_word(cx: &Cx<Self>) -> Option<HoveredWord> {
        let views = cx.views();
        if views.are_modifiers_held(Mods::CTRL) {
            return None;
        }
        let (path, (line, column)) = views.read::<HoveredChar>(&())?;
        let text = views.read::<Text>(path).filter(|text| text.supported)?;
        if current_text(&views) != Some(path) {
            return None;
        }
        let (start, _) = text.snapshot.word_at(*line, *column)?;

        Some(HoveredWord {
            path: path.clone(),
            revision: text.revision(),
            scroll: scroll(&views, path),
            line: *line,
            column: start,
        })
    }

    /// Слово под указателем другое: подсказка прежнего убрана, о новом спросят по сроку. Над
    /// карточкой видимой подсказки - ничего.
    fn update_hovered_word(&mut self, cx: &mut Cx<Self>) {
        let word = Self::hovered_word(cx);
        if word == self.word {
            return;
        }
        let over = cx.views().hovered_spot(&CARD_AREA).is_some();
        if word.is_none() && over && self.card.get(&()).is_some() {
            return;
        }
        self.clear(cx);
        self.due = word.as_ref().map(|_| cx.now + HOVER_DELAY);
        self.word = word;
        self.update_card(cx);
    }

    fn clear(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(HOVER_REQUEST);
        (self.word, self.due) = (None, None);
        self.hover.remove(&(), cx);
        self.update_card(cx);
    }

    /// Окошко есть, пока есть подсказка о слове или замечание под указателем и не открыто меню
    /// или список дополнения.
    fn update_card(&mut self, cx: &mut Cx<Self>) {
        let said = self.hover.get(&()).is_some() || cx.read::<HoveredProblem>(&()).is_some();
        let menu = cx.read::<OpenMenu>(&()).is_some() || cx.read::<CompletionList>(&()).is_some();
        let shown = said && !menu;
        let word = (self.word.as_ref()).map(|word| (word.path.clone(), (word.line, word.column)));
        match (shown, self.card.get(&())) {
            (true, None) => _ = self.card.insert((), HoverCardAnchor(word), cx),
            (true, Some(board)) if board.0 != word => {
                _ = self.card.insert((), HoverCardAnchor(word), cx)
            }
            (false, Some(_)) => _ = self.card.remove(&(), cx),
            _ => {}
        }
    }

    /// Указатель постоял на слове: вопрос о нём серверу, прочитавшему проект; текст без языка не
    /// спрашивается.
    fn ask_hover(&mut self, cx: &mut Cx<Self>) {
        let Some(word) = self.word.clone() else {
            return;
        };
        let language = cx
            .read::<Text>(&word.path)
            .and_then(|text| text.parsed_as());
        if language.is_none() {
            return;
        }
        let question = ServerQuestion {
            path: word.path.clone(),
            revision: word.revision,
            kind: QuestionKind::Hover(pepe_core::TextPosition {
                line: word.line,
                column: word.column,
            }),
        };
        cx.ask::<Servers>(question, HOVER_REQUEST, move |answer| {
            HintsMsg::HoverAnswered(word.clone(), answer)
        });
    }

    /// Ответ о слове, которое сейчас под указателем: строки подсказки из разметки.
    fn hover_answered(
        &mut self,
        word: HoveredWord,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(ServerResponse::Cached(said) | ServerResponse::Fresh(said)) = reply
        else {
            return;
        };
        let ServerAnswer::Hover(Some(hover)) = &*said.found else {
            return;
        };
        if self.word.as_ref() != Some(&word) || said.revision != word.revision {
            return;
        }
        let text = markdown(hover.contents.clone());
        if text.trim().is_empty() {
            return;
        }
        let language = cx.read::<Text>(&word.path).and_then(|text| text.language);
        let lines: Arc<[InfoLine]> = lines(&text, language).into();
        if lines.is_empty() {
            return;
        }
        let view = HoverView {
            path: word.path,
            at: (word.line, word.column),
            text,
            lines,
        };
        self.hover.insert((), HoverState(view), cx);
        self.update_card(cx);
    }
}

impl Hints {
    /// Адрес `url` - браузеру.
    fn browse(url: String, cx: &mut Cx<Self>) {
        let address = url.clone();
        let browse = Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
        cx.query(browse, move |answer| HintsMsg::Browsed(url.clone(), answer));
    }
}

impl Component for Hints {
    const ID: ComponentId = ComponentId::Hints;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::Viewport,
        ViewTypeId::Caret,
        ViewTypeId::HoveredChar,
        ViewTypeId::HeldModifiers,
        ViewTypeId::ShownFiles,
        ViewTypeId::LanguageServer,
        ViewTypeId::InlaySetting,
        ViewTypeId::ToolCommands,
        ViewTypeId::Languages,
        ViewTypeId::Place,
        ViewTypeId::Style,
        ViewTypeId::Project,
        ViewTypeId::HoveredProblem,
        ViewTypeId::OpenMenu,
        ViewTypeId::CompletionList,
        ViewTypeId::Outline,
        ViewTypeId::Prompt,
    ];
    type Msg = HintsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: HintsMsg, cx: &mut Cx<Self>) {
        match msg {
            HintsMsg::HoverAnswered(word, reply) => self.hover_answered(word, reply, cx),
            HintsMsg::Signature(call) => self.ask_signature(call, cx),
            HintsMsg::SignatureAnswered(spot, reply) => self.signature_answered(spot, reply, cx),
            HintsMsg::InlaysAnswered(asked, reply) => self.inlays_answered(asked, reply, cx),
            HintsMsg::ToggleDoc(path, line) => self.toggle_doc(path, line, cx),
            HintsMsg::Link { path, line, url } => self.open_doc_link(&path, line, url, cx),
            HintsMsg::Docs { raw } => self.set_docs_raw(raw, cx),
            HintsMsg::Browsed(url, Answer::Cached(Ok(())) | Answer::Fresh(Ok(()))) => {
                cx.send(StatusMsg::Show(Phrase::Opening(&url).to_string()));
            }
            HintsMsg::Browsed(_, Answer::Cached(Err(error)) | Answer::Fresh(Err(error))) => {
                cx.send(StatusMsg::Fail(error));
            }
            HintsMsg::Browsed(_, Answer::Failed) => {}
        }
    }

    /// Клавиша убирает подсказку о слове и отменяет вопрос о нём; набор спрашивает о параметрах.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(UserInputKind::Key)) => self.clear(cx),
            Event::Texts(TextsEvent::CommandDone {
                path,
                command_kind: did,
                ..
            }) => self.handle_typing(path, did, cx),
            _ => {}
        }
    }

    /// Правка и прокрутка убирают подсказку о слове и отменяют вопрос о нём (вид сменился и без
    /// прокрутки: цвета, перенос - нет); указатель и Ctrl меняют слово.
    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        if matches!(
            key,
            ViewId::Text(_)
                | ViewId::ShownFiles(())
                | ViewId::LanguageServer(_)
                | ViewId::Prompt(())
        ) {
            self.update_bars(cx);
        }
        match key {
            ViewId::HoveredChar(()) | ViewId::HeldModifiers(()) => self.update_hovered_word(cx),
            ViewId::HoveredProblem(()) | ViewId::OpenMenu(()) | ViewId::CompletionList(()) => {
                self.update_card(cx)
            }
            ViewId::Text(path) | ViewId::Viewport(path) => {
                let revision = cx.read::<Text>(path).map(|text| text.revision());
                let scroll = scroll(&cx.views(), path);
                let stale = |word: &HoveredWord| {
                    word.path == *path && (Some(word.revision), word.scroll) != (revision, scroll)
                };
                if self.word.as_ref().is_some_and(stale) {
                    self.clear(cx);
                }
                if matches!(key, ViewId::Text(_)) {
                    self.recheck_signature(path, cx);
                    self.sync_inlays(path, cx);
                    self.lay_docs(cx);
                }
                self.ask_inlays(cx);
            }
            ViewId::Caret(path) => self.recheck_signature(path, cx),
            ViewId::ShownFiles(()) => {
                self.ask_inlays(cx);
                self.lay_docs(cx);
            }
            ViewId::LanguageServer(_) => self.ask_inlays(cx),
            ViewId::Place(PlaceId {
                area:
                    AreaKey {
                        component: ComponentId::Texts,
                        area: AreaId::Text(_),
                    },
                ..
            })
            | ViewId::Style(())
            | ViewId::Project(()) => self.lay_docs(cx),
            ViewId::InlaySetting(()) => {
                let on = cx.read::<InlaySetting>(&()).copied();
                if std::mem::replace(&mut self.inlays_on, on) != on {
                    self.reset_inlays(cx);
                }
            }
            ViewId::ToolCommands(()) | ViewId::Languages(()) => self.retry_unserved(cx),
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (AreaId::InfoPopup, Input::Leave(_)) => self.update_hovered_word(cx),
            (
                AreaId::InfoPopup,
                Input::Pointer {
                    button: Button::Left,
                    spot: HitSpot::Row(index),
                    ..
                },
            ) => {
                let links = self.links(&cx.views());
                if let Some((_, url)) = links.into_iter().nth(index) {
                    Self::browse(url, cx);
                }
            }
            (
                AreaId::Breadcrumbs(path),
                Input::Pointer {
                    button: Button::Left,
                    spot: HitSpot::Row(index),
                    ..
                },
            ) => Self::open_breadcrumb(path, index, cx),
            (AreaId::Signature, Input::Action(KeyAction::CommonCancel, _)) => {
                cx.cancel(SIGNATURE_REQUEST);
                self.signature.remove(&(), cx);
            }
            (AreaId::Signature, Input::Action(KeyAction::SignaturePrev, _)) => {
                self.switch_overload(-1, cx)
            }
            (AreaId::Signature, Input::Action(KeyAction::SignatureNext, _)) => {
                self.switch_overload(1, cx)
            }
            _ => {}
        }
    }

    /// Карточка и подсказка параметров указатель держат: под ними нажимаются только ссылки.
    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        _: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::Signature => return Some(HitInfo::default()),
            AreaId::Breadcrumbs(path) => return Some(Self::breadcrumb_under(path, at, views)),
            _ => {}
        }
        let x = |rect: &pepe_ui::draw::Rect| rect.left..rect.left + rect.width;
        let y = |rect: &pepe_ui::draw::Rect| rect.top..rect.top + rect.height as i32;
        let link = self.links(views).into_iter().position(|(rect, _)| {
            x(&rect).contains(&(at.x as f32)) && y(&rect).contains(&(at.y as i32))
        });

        Some(match link {
            Some(index) => HitInfo {
                spot: HitSpot::Row(index),
                cursor_icon: CursorIcon::Pointer,
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        if let AreaId::Breadcrumbs(path) = area {
            return Self::paint_breadcrumbs(path, rect, (style, views), out);
        }
        let (hover, fault) = (views.read::<Hover>(&()), views.read::<HoveredProblem>(&()));
        let path = match area {
            AreaId::InfoPopup => card_path(hover, fault),
            AreaId::Signature => self
                .signature
                .get(&())
                .map(|signature| &signature.position.path),
            _ => None,
        };
        let Some((_, room)) = path.and_then(|path| views.place(&text_area(path.clone()))) else {
            return;
        };
        let (room, fonts) = (room.rect, views.fonts());
        let at = pepe_ui::draw::Rect {
            left: (rect.x - room.x) as f32,
            top: (rect.y - room.y) as i32,
            width: rect.width as f32,
            height: rect.height as usize,
        };
        let mut painter = Painter { out, style, fonts };
        painter.part(room.area(), |painter| match area {
            AreaId::InfoPopup => {
                if let Some((card, error)) = card((hover, fault), room, (style, fonts)) {
                    card.paint(painter, at, error);
                }
            }
            _ => {
                let Some(signature) = self.signature.get(&()) else {
                    return;
                };
                let view = signature_hint_view(signature);
                signature_widget(&view).paint(painter.out, style, fonts, at);
            }
        });
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.due?,
            redraw: RedrawNeed::Nothing,
            name: HOVER_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.due.take_if(|at| *at <= cx.now).is_some() {
            self.ask_hover(cx);
        }
    }

    /// Подсказки исчезают, вопросы отменены; слово под указателем - по опубликованному заново.
    /// Подсказки в коде и вид докблоков остаются, о подсказках спросят снова.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Hints {
            inlays_on: self.inlays_on,
            inlay_hints: std::mem::take(&mut self.inlay_hints),
            server_settings: self.server_settings.take(),
            docs: std::mem::take(&mut self.docs),
            ..Hints::default()
        };
    }
}
