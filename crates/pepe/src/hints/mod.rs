//! Подсказки: карточка о слове под указателем, параметры вызова у курсора, подсказки в коде,
//! оформленные докблоки и хлебные крошки.

mod breadcrumbs;
mod card;
mod declaration_doc;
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
    hints::hover::{HOVER_DELAY, HOVER_RETRY_DELAYS, InfoLine, lines, markdown, may_have_code},
    lang::syntax::Language,
};
use pepe_ui::{
    draw::{DrawList, UiStyle, parts::Painter},
    keys::KeyAction,
    text::{Phrase, UiText, shown},
};

use crate::{
    completion::view::CompletionList,
    config::view::{InlaySetting, LanguagesView, ToolCommandsView},
    diag::view::HoveredProblem,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed, Reply,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, CursorIcon, HitInfo, HitSpot, Input, Mods},
        view::{Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceId, Point, Rect},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::current_text,
    panes::view::text_area,
    popup::view::OpenMenu,
    servers::{
        Servers,
        msg::{QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::{
        msg::TextsEvent,
        view::{Decorations, HoveredChar, Text, Viewport},
    },
};
use breadcrumbs::BreadcrumbsBar;
use card::{card, card_path};
use declaration_doc::DeclarationDoc;
use docs::DocblocksState;
use inlays::InlayState;
use msg::{HintsMsg, HoveredWord};
use signature::{SIGNATURE_REQUEST, SignatureState, signature_hint_view, signature_widget};
use view::{Breadcrumbs, Hover, HoverView, InlayHints, InlayHintsView, SignatureHint};

const HOVER_REQUEST: RequestSlot = RequestSlot::new("hover");
const HOVER_LINES_REQUEST: RequestSlot = RequestSlot::new("hover lines");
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
    hover_deadline: Option<Instant>,
    /// Сколько раз вопрос о слове уже повторяли.
    hover_retries: usize,
    hover: TrackedMap<HoverState>,
    /// Описание над объявлением слова, если сервер его не прислал.
    declaration_doc: Option<DeclarationDoc>,
    /// Окошко подсказки о слове и замечания; когда оно есть, решает `update_card`.
    card: TrackedMap<HoverCardAnchor>,
    signature: TrackedMap<SignatureState>,
    /// Последнее значение настройки подсказок в коде.
    inlay_setting: Option<bool>,
    inlay_hints: TrackedMap<InlayState>,
    inlay_requests: BTreeMap<PathBuf, inlays::InlayRequest>,
    /// Настройки серверов и языков, при которых собран `languages_without_server`.
    server_settings: Option<(Option<ToolCommandsView>, Option<LanguagesView>)>,
    docs: TrackedMap<DocblocksState>,
    /// Языки без сервера: до смены настроек подсказки в коде для них не запрашивают.
    languages_without_server: BTreeSet<Language>,
    /// Полосы хлебных крошек показанных текстов.
    breadcrumbs: TrackedMap<BreadcrumbsBar>,
}

struct HoverState(HoverView);

/// Общее окошко подсказки о слове и замечания под указателем; строка замечания стоит в нём первой.
/// Внутри - файл и начало слова под указателем: окошко с одним замечанием встаёт под этим словом, а
/// если указатель не на слове - у самого указателя.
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

/// Верх и левый край видимой части текста. По их смене видно прокрутку: она убирает подсказку о
/// слове.
fn scroll_position(views: &ViewReader, path: &PathBuf) -> Option<(u64, u64)> {
    let viewport = views.read::<Viewport>(path)?;

    Some((viewport.top.to_bits(), viewport.left.to_bits()))
}

impl Hints {
    /// Слово под указателем в тексте с фокусом, если не зажат Ctrl.
    fn hovered_word(cx: &Cx<Self>) -> Option<HoveredWord> {
        let views = cx.views();
        if views.are_modifiers_held(Mods::CTRL) {
            return None;
        }
        let (path, (line, column)) = views.read::<HoveredChar>(&())?;
        let text = views.read::<Text>(path).filter(|text| text.is_supported)?;
        if current_text(&views) != Some(path) {
            return None;
        }
        let (start, _) = text.snapshot.word_at(*line, *column)?;

        Some(HoveredWord {
            path: path.clone(),
            revision: text.revision(),
            scroll: scroll_position(&views, path),
            line: *line,
            column: start,
        })
    }

    /// Когда под указателем другое слово, убирает подсказку прежнего и назначает срок вопроса о
    /// новом. Пока указатель над самой карточкой, подсказка остаётся.
    fn update_hovered_word(&mut self, cx: &mut Cx<Self>) {
        let word = Self::hovered_word(cx);
        if word == self.word {
            return;
        }
        let is_over_card = cx.views().hovered_spot(&CARD_AREA).is_some();
        if word.is_none() && is_over_card && self.card.get(&()).is_some() {
            return;
        }
        self.clear_hover(cx);
        self.hover_deadline = word.as_ref().map(|_| cx.now + HOVER_DELAY);
        self.word = word;
        self.update_card(cx);
    }

    fn clear_hover(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(HOVER_REQUEST);
        cx.cancel(HOVER_LINES_REQUEST);
        self.forget_declaration_doc(cx);
        (self.word, self.hover_deadline, self.hover_retries) = (None, None, 0);
        self.hover.remove(&(), cx);
        self.update_card(cx);
    }

    /// Показывает окошко, пока есть подсказка о слове или замечание под указателем и не открыто
    /// меню или список дополнения.
    fn update_card(&mut self, cx: &mut Cx<Self>) {
        let has_content = self.hover.get(&()).is_some() || cx.read::<HoveredProblem>(&()).is_some();
        let is_menu_open =
            cx.read::<OpenMenu>(&()).is_some() || cx.read::<CompletionList>(&()).is_some();
        let is_visible = has_content && !is_menu_open;
        let anchor = (self.word.as_ref()).map(|word| (word.path.clone(), (word.line, word.column)));
        match (is_visible, self.card.get(&())) {
            (true, None) => _ = self.card.insert((), HoverCardAnchor(anchor), cx),
            (true, Some(card)) if card.0 != anchor => {
                _ = self.card.insert((), HoverCardAnchor(anchor), cx)
            }
            (false, Some(_)) => _ = self.card.remove(&(), cx),
            _ => {}
        }
    }

    /// Указатель постоял на слове: спрашивает о нём сервер. В тексте без языка спрашивать некого.
    fn ask_hover(&mut self, cx: &mut Cx<Self>) {
        let Some(word) = self.word.clone() else {
            return;
        };
        let language = cx
            .read::<Text>(&word.path)
            .and_then(|text| text.served_as());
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

    /// Показывает ответ о слове, если оно всё ещё под указателем. На пустой ответ сервера, который
    /// мог ещё не прочесть текст, вопрос повторяется.
    fn hover_answered(
        &mut self,
        word: HoveredWord,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) = reply
        else {
            return;
        };
        let ServerAnswer::Hover(hover) = &*answer.answer else {
            return;
        };
        if self.word.as_ref() != Some(&word) || answer.revision != word.revision {
            return;
        }
        let markup = (hover.as_ref()).map_or_else(String::new, |it| markdown(it.contents.clone()));
        let retry_delay = HOVER_RETRY_DELAYS.get(self.hover_retries);
        let is_early = answer.is_text_recent && markup.trim().is_empty();
        self.hover_deadline = retry_delay
            .filter(|_| is_early)
            .map(|delay| cx.now + *delay);
        self.hover_retries += usize::from(self.hover_deadline.is_some());
        let markup = self.with_declaration_doc(&word, markup, cx);
        self.show_markup(word, markup, cx);
    }

    /// Показывает разметку подсказки о слове. Код в ней красится долго, поэтому разметка с кодом
    /// сначала уходит на разбор.
    fn show_markup(&mut self, word: HoveredWord, markup: String, cx: &mut Cx<Self>) {
        let language = cx.read::<Text>(&word.path).and_then(|text| text.language());
        // Раскраска сохранённого ответа не должна прийти после свежего.
        cx.cancel(HOVER_LINES_REQUEST);
        // Текст без кода раскраски не ждёт.
        if !may_have_code(&markup) {
            let lines = Answer::Fresh(lines(&markup, None).into());

            return self.hover_lines_ready(word, markup, lines, cx);
        }
        let text = markup.clone();
        let query = Query::new(WorkQueue::Highlight, move |_| {
            lines(&markup, language).into()
        });
        cx.query(query.in_slot(HOVER_LINES_REQUEST), move |answer| {
            HintsMsg::HoverLinesReady(word.clone(), text.clone(), answer)
        });
    }

    /// Показывает строки ответа о слове, если оно всё ещё под указателем и текст прежний.
    fn hover_lines_ready(
        &mut self,
        word: HoveredWord,
        text: String,
        answer: Answer<Arc<[InfoLine]>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(lines) | Answer::Fresh(lines)) = answer else {
            return;
        };
        let revision = cx.read::<Text>(&word.path).map(|text| text.revision());
        if self.word.as_ref() != Some(&word) || revision != Some(word.revision) {
            return;
        }
        if lines.is_empty() {
            // Сохранённый ответ мог уже показать подсказку, которой больше нет.
            self.hover.remove(&(), cx);

            return self.update_card(cx);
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
    fn browse(url: String, cx: &mut Cx<Self>) {
        let address = url.clone();
        let query = Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
        cx.query(query, move |answer| HintsMsg::Browsed(url.clone(), answer));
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
            HintsMsg::HoverLinesReady(word, text, answer) => {
                self.hover_lines_ready(word, text, answer, cx)
            }
            HintsMsg::DeclarationFound(word, reply) => self.declaration_found(word, reply, cx),
            HintsMsg::DeclarationRead(word, answer) => self.declaration_doc_read(word, answer, cx),
            HintsMsg::Signature(trigger) => self.ask_signature(trigger, cx),
            HintsMsg::SignatureAnswered(position, reply) => {
                self.signature_answered(position, reply, cx)
            }
            HintsMsg::InlaysAnswered(request, reply) => self.inlays_answered(request, reply, cx),
            HintsMsg::DocblocksFound(path, revision, answer) => {
                self.docblocks_found(&path, revision, answer, cx)
            }
            HintsMsg::ToggleDoc(path, line) => self.toggle_doc(path, line, cx),
            HintsMsg::Link { path, line, url } => self.open_doc_link(&path, line, url, cx),
            HintsMsg::Docs { is_raw } => self.set_docs_raw(is_raw, cx),
            HintsMsg::Browsed(url, Answer::Cached(Ok(())) | Answer::Fresh(Ok(()))) => {
                cx.tell(UiText::OpenLink, Phrase::Opening(shown(url)));
            }
            HintsMsg::Browsed(_, Answer::Cached(Err(error)) | Answer::Fresh(Err(error))) => {
                cx.tell_failure(UiText::OpenLink, error);
            }
            HintsMsg::Browsed(_, Answer::Failed) => {
                cx.tell_failure(UiText::OpenLink, UiText::InternalError);
            }
        }
    }

    /// Клавиша убирает подсказку о слове и отменяет вопрос о нём; набор спрашивает о параметрах.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(input)) if input.is_key() => self.clear_hover(cx),
            Event::Texts(TextsEvent::CommandDone {
                path, command_kind, ..
            }) => self.handle_typing(path, command_kind, cx),
            _ => {}
        }
    }

    /// Правка и прокрутка убирают подсказку о слове и отменяют вопрос о нём. `Viewport` меняется и
    /// без прокрутки, например при переносе строк, - тогда подсказка остаётся.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        if matches!(
            view_id,
            ViewId::Text(_)
                | ViewId::ShownFiles(())
                | ViewId::LanguageServer(_)
                | ViewId::Prompt(())
        ) {
            self.update_breadcrumbs(cx);
        }
        match view_id {
            ViewId::HoveredChar(()) | ViewId::HeldModifiers(()) => self.update_hovered_word(cx),
            ViewId::HoveredProblem(()) | ViewId::OpenMenu(()) | ViewId::CompletionList(()) => {
                self.update_card(cx)
            }
            ViewId::Text(path) | ViewId::Viewport(path) => {
                let revision = cx.read::<Text>(path).map(|text| text.revision());
                let scroll = scroll_position(&cx.views(), path);
                let is_outdated = |word: &HoveredWord| {
                    word.path == *path && (Some(word.revision), word.scroll) != (revision, scroll)
                };
                if self.word.as_ref().is_some_and(is_outdated) {
                    self.clear_hover(cx);
                }
                if matches!(view_id, ViewId::Text(_)) {
                    self.update_signature(path, cx);
                    self.sync_inlays(path, cx);
                    self.layout_docs(cx);
                }
                self.ask_inlays(cx);
            }
            ViewId::Caret(path) => self.update_signature(path, cx),
            ViewId::ShownFiles(()) => {
                self.ask_inlays(cx);
                self.layout_docs(cx);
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
            | ViewId::Style(()) => self.layout_docs(cx),
            ViewId::Project(()) => {
                self.layout_docs(cx);
                self.ask_inlays(cx);
            }
            ViewId::InlaySetting(()) => {
                let setting = cx.read::<InlaySetting>(&()).copied();
                if std::mem::replace(&mut self.inlay_setting, setting) != setting {
                    self.reset_inlays(cx);
                }
            }
            ViewId::ToolCommands(()) | ViewId::Languages(()) => self.update_server_settings(cx),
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

    /// Карточка и подсказка параметров не пропускают указатель к тексту под ними; нажимаются в них
    /// только ссылки.
    fn hit_test(
        &self,
        area: &AreaId,
        point: Point,
        _: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::Signature => return Some(HitInfo::default()),
            AreaId::Breadcrumbs(path) => return Some(Self::breadcrumb_hit(path, point, views)),
            _ => {}
        }
        let x_range = |rect: &pepe_ui::draw::Rect| rect.left..rect.left + rect.width;
        let y_range = |rect: &pepe_ui::draw::Rect| rect.top..rect.top + rect.height as i32;
        let link_index = self.links(views).into_iter().position(|(rect, _)| {
            x_range(&rect).contains(&(point.x as f32)) && y_range(&rect).contains(&(point.y as i32))
        });

        Some(match link_index {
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
        let (hover, problem) = (views.read::<Hover>(&()), views.read::<HoveredProblem>(&()));
        let path = match area {
            AreaId::InfoPopup => card_path(hover, problem),
            AreaId::Signature => self
                .signature
                .get(&())
                .map(|signature| &signature.position.path),
            _ => None,
        };
        let Some((_, text_place)) = path.and_then(|path| views.place(&text_area(path.clone())))
        else {
            return;
        };
        let (text_rect, fonts) = (text_place.rect, views.fonts());
        let popup_rect = pepe_ui::draw::Rect {
            left: (rect.x - text_rect.x) as f32,
            top: (rect.y - text_rect.y) as i32,
            width: rect.width as f32,
            height: rect.height as usize,
        };
        let mut painter = Painter { out, style, fonts };
        painter.part(text_rect.area(), |painter| match area {
            AreaId::InfoPopup => {
                if let Some((card, is_error)) = card((hover, problem), text_rect, (style, fonts)) {
                    card.paint(painter, popup_rect, is_error);
                }
            }
            _ => {
                let Some(signature) = self.signature.get(&()) else {
                    return;
                };
                let view = signature_hint_view(signature);
                signature_widget(&view).paint(painter.out, style, fonts, popup_rect);
            }
        });
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.hover_deadline?,
            redraw: RedrawNeed::Nothing,
            name: HOVER_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self
            .hover_deadline
            .take_if(|deadline| *deadline <= cx.now)
            .is_some()
        {
            self.ask_hover(cx);
        }
    }

    /// Убирает подсказки о слове и параметрах. Подсказки в коде и вид докблоков остаются; подсказки
    /// в коде запросят снова, а прерванный поиск докблоков повторят.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Hints {
            inlay_setting: self.inlay_setting,
            inlay_hints: std::mem::take(&mut self.inlay_hints),
            server_settings: self.server_settings.take(),
            docs: std::mem::take(&mut self.docs),
            ..Hints::default()
        };
        self.forget_searched_docs(cx);
    }
}
