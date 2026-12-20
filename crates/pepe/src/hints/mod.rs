//! Подсказки: о слове под указателем, параметры у курсора, подсказки в коде.

mod crumbs;
mod docs;
mod inlays;
pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use pepe_lib::{
    hints::{
        hover::{InfoLine, REST, lines, markdown},
        signature::Help,
    },
    lang::syntax::Language,
    lsp::Call,
};
use pepe_ui::{
    draw::base::InfoRow,
    draw::{Display, Fonts, Look, Signature, info::Card, pen::Pen},
    keys::Act as K,
    text::Phrase,
};

use crate::{
    completion::view::Offer,
    config::view::{InlayHints, LanguagesView, ToolsView},
    diag::view::{Fault, FaultView},
    exec::{
        Action, Component, Cx, Due, Event, ExecEvent, Family, Frames, KeyRef, Part, Reader, Reply,
        Seen, Tracked, View, feeds,
        input::{Button, Context, Cursor as Pointer, Input, Mods, Source, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Keys, Place, PlaceId, PlaceView, Point, Rect,
        },
        work::{Answer, Lane, Query, Slot},
    },
    panes::view::text_area,
    popup::view::Listed,
    servers::{
        Servers,
        msg::{Kind, Question, Told, Why},
    },
    status::msg::StatusMsg,
    texts::{
        msg::{Did, TextsEvent},
        view::{Beneath, Caret, Decor, Pointed, Text, Viewport, beneath, facing},
    },
    world::Found,
};
use crumbs::Bar;
use docs::Docs;
use inlays::Known;
use msg::{HintsMsg, Spot, Word};
use view::{Crumbs, Hover, HoverView, Inlaid, InlaidView, Signed, SignedView};

/// Место вопроса о слове.
const ASKED: Slot = Slot::new("hover");
/// Место вопроса о параметрах.
const SIGNING: Slot = Slot::new("signature");

const HOVER_DEADLINE: &str = "подсказка у слова";

const TIP: AreaRef = AreaRef {
    part: Part::Hints,
    area: AreaId::Tip,
};

const SIGN: AreaRef = AreaRef {
    part: Part::Hints,
    area: AreaId::Signature,
};

#[derive(Default)]
pub struct Hints {
    /// Слово под указателем и когда спросить о нём.
    word: Option<Word>,
    due: Option<Instant>,
    tip: Tracked<Tip>,
    /// Окошко подсказки: есть подсказка о слове или замечание под указателем, меню закрыто.
    card: Tracked<Board>,
    sign: Tracked<Sign>,
    /// Подсказки в коде включены: по нынешней настройке.
    inlays_on: Option<bool>,
    inlaid: Tracked<Known>,
    asking: BTreeMap<PathBuf, inlays::Asking>,
    /// Серверы и языки настроек, при которых языки без сервера найдены.
    served: Option<(Option<ToolsView>, Option<LanguagesView>)>,
    docs: Tracked<Docs>,
    /// Языки без сервера: о подсказках в коде их текстов не спрашивают до смены настроек.
    unserved: BTreeSet<Language>,
    /// Полосы крошек показанных текстов.
    crumbs: Tracked<Bar>,
}

struct Tip(HoverView);

/// Окошко подсказки о слове и замечания под указателем, одно на обоих, как у main: строка
/// замечания - первой в карточке; без подсказки - одна она под началом слова под указателем, не
/// на слове - у указателя. Внутри - то слово: файл и место его начала.
struct Board(Option<(PathBuf, (usize, usize))>);

/// Подсказка параметров: место, о котором ответ, и сигнатуры.
struct Sign {
    spot: Spot,
    help: Help,
}

feeds! { Hints {
    tip: Tip[id: ()] => { Hover(id) }
    card: Board[id: ()] => {
        Area(TIP),
        Place(PlaceId { area: TIP, by: TIP }),
    }
    sign: Sign[id: ()] => {
        Signed(id),
        Area(SIGN),
        Place(PlaceId { area: SIGN, by: SIGN }),
    }
    inlaid: Known[path: PathBuf] => { Inlaid(path) }
    docs: Docs[id: (Part, PathBuf)] => { Decor(id) }
    crumbs: Bar[path: PathBuf] => {
        Crumbs(path),
        Area(AreaRef { part: Part::Hints, area: AreaId::Crumbs(path) }),
        Place(PlaceId { area: AreaRef { part: Part::Hints, area: AreaId::Crumbs(path) }, .. })
            = { let area = crumbs::bar_area(path); PlaceId { by: area.clone(), area } },
    }
} }

impl View<Inlaid> for Known {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> InlaidView {
        self.view()
    }
}

impl View<Hover> for Tip {
    fn view(&self, (): &(), _: &mut Reader) -> HoverView {
        self.0.clone()
    }
}

impl View<Area> for Board {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Tip)
    }
}

/// Карточка окошка в месте текста `room`: строки подсказки о слове `hover` и строка замечания
/// `fault`; ошибка ли замечание.
fn card(
    (hover, fault): (Option<&HoverView>, Option<&FaultView>),
    room: Rect,
    (look, fonts): (&Look, &Fonts),
) -> Option<(Card, bool)> {
    let lines = hover.map(|hover| rows(&hover.lines)).unwrap_or_default();
    let said = fault.map(|fault| (fault.text.as_str(), fault.error));
    let card = Card::lay(&lines, said, room.area().width, (look.scale, fonts))?;

    Some((card, fault.is_some_and(|fault| fault.error)))
}

/// Текст, у которого стоит окошко: подсказки о слове, без неё - замечания.
fn card_path<'a>(
    hover: Option<&'a HoverView>,
    fault: Option<&'a FaultView>,
) -> Option<&'a PathBuf> {
    hover
        .map(|hover| &hover.path)
        .or(fault.map(|fault| &fault.path))
}

/// Окошко в нарисованном кадре: карточка, место текста и ошибка ли замечание.
fn drawn_card(seen: &Seen) -> Option<(Card, Rect, bool)> {
    let (hover, fault) = (seen.see::<Hover>(&()), seen.see::<Fault>(&()));
    let (_, room) = seen.place(&text_area(card_path(hover, fault)?.clone()))?;
    let (card, error) = card((hover, fault), room.rect, (seen.look(), seen.fonts()))?;

    Some((card, room.rect, error))
}

/// Строки карточки.
fn rows(lines: &[InfoLine]) -> Vec<InfoRow<'_>> {
    lines
        .iter()
        .map(|line| InfoRow {
            text: line.text.as_str(),
            colors: line.colors.as_slice(),
            code: line.code,
        })
        .collect()
}

/// Прямоугольник в окне из места `rect` от угла `corner`.
fn placed(rect: pepe_ui::draw::Rect, corner: (f64, f64)) -> Rect {
    let (x, y) = (f64::from(rect.left), f64::from(rect.top));

    Rect::new(
        corner.0 + x,
        corner.1 + y,
        rect.width.into(),
        rect.height as f64,
    )
}

impl View<Place> for Board {
    /// Под словом, а не влезает - над ним. Прокрутка подсказку снимает: с текстом она не едет.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let (hover, fault) = (seen.see::<Hover>(&()), seen.see::<Fault>(&()));
        let at = match (hover, fault) {
            (Some(hover), _) => match beneath(&hover.path, hover.at, seen) {
                Some(Beneath::Seen(at, _)) => at,
                _ => return PlaceView::default(),
            },
            (None, Some(fault)) => {
                let word = self.0.as_ref().filter(|(path, _)| *path == fault.path);
                match word.and_then(|(path, at)| beneath(path, *at, seen)) {
                    Some(Beneath::Seen(start, _)) => start,
                    _ => fault.at,
                }
            }
            (None, None) => return PlaceView::default(),
        };
        let Some(path) = card_path(hover, fault) else {
            return PlaceView::default();
        };
        let Some((_, room)) = seen.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let room = room.rect;
        let Some((card, _)) = card((hover, fault), room, (seen.look(), seen.fonts())) else {
            return PlaceView::default();
        };
        let within = pepe_ui::draw::Area {
            left: 0,
            top: 0,
            ..room.area()
        };
        let rect = card.rect((at.x - room.x, at.y - room.y), within, seen.look());

        placed(rect, (room.x, room.y)).into()
    }
}

impl View<Signed> for Sign {
    fn view(&self, (): &(), _: &mut Reader) -> SignedView {
        sign_view(self)
    }
}

impl View<Area> for Sign {
    /// Esc гасит подсказку, стрелки - перегрузки, если их несколько; прочие клавиши - тексту.
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        const ONE: &[K] = &[K::CommonCancel];
        const MANY: &[K] = &[K::CommonCancel, K::SignaturePrev, K::SignatureNext];
        let acts = match self.help.list.len() > 1 {
            true => MANY,
            false => ONE,
        };

        AreaView {
            keys: Some(Keys {
                context: Context::Signature,
                text: false,
                passing: false,
            }),
            acts,
            ..AreaView::plain(AreaKind::Overlay {
                dismiss: false,
                passes: true,
            })
        }
    }
}

impl View<Place> for Sign {
    /// Над строкой места, о котором ответ, у текста с клавишами; едет с текстом.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let path = &self.spot.path;
        if facing(&seen.seen()) != Some(path) {
            return PlaceView::default();
        }
        let at = (self.spot.at.line, self.spot.at.column);
        let Some(Beneath::Seen(at, slide)) = beneath(path, at, seen) else {
            return PlaceView::default();
        };
        let Some((_, room)) = seen.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let view = View::<Signed>::view(self, &(), seen);
        let (look, fonts) = (seen.look(), seen.fonts());
        let room = room.rect;
        let within = pepe_ui::draw::Area {
            left: 0,
            top: 0,
            ..room.area()
        };
        let tip = signature(&view);
        let rect = tip.rect((at.x - room.x, at.y - room.y), within, look, fonts);

        PlaceView {
            slide,
            ..placed(rect, (room.x, room.y)).into()
        }
    }
}

fn signature(view: &SignedView) -> Signature<'_> {
    Signature {
        label: &view.label,
        active: view.active.clone(),
        hint: &view.hint,
    }
}

/// Верх и левый край видимого текста: прокрутка вниз и вбок снимает подсказку о слове.
fn scroll(seen: &Seen, path: &PathBuf) -> Option<(u64, u64)> {
    let view = seen.see::<Viewport>(path)?;

    Some((view.top.to_bits(), view.left.to_bits()))
}

impl Hints {
    /// Слово под свободным указателем в поддержанном тексте с клавишами; без Ctrl.
    fn pointed(cx: &Cx<Self>) -> Option<Word> {
        let seen = cx.seen();
        if seen.held(Mods::CTRL) {
            return None;
        }
        let (path, (line, column)) = seen.see::<Pointed>(&())?;
        let text = seen.see::<Text>(path).filter(|text| text.supported)?;
        if facing(&seen) != Some(path) {
            return None;
        }
        let (start, _) = text.snapshot.word_at(*line, *column)?;

        Some(Word {
            path: path.clone(),
            revision: text.revision(),
            scroll: scroll(&seen, path),
            line: *line,
            column: start,
        })
    }

    /// Слово под указателем другое: подсказка прежнего снята, о новом спросят по сроку. Над
    /// карточкой видимой подсказки - ничего.
    fn point(&mut self, cx: &mut Cx<Self>) {
        let word = Self::pointed(cx);
        if word == self.word {
            return;
        }
        let over = cx.seen().hot(&TIP).is_some();
        if word.is_none() && over && self.card.get(&()).is_some() {
            return;
        }
        self.clear(cx);
        self.due = word.as_ref().map(|_| cx.now + REST);
        self.word = word;
        self.board(cx);
    }

    fn clear(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(ASKED);
        (self.word, self.due) = (None, None);
        self.tip.remove(&(), cx);
        self.board(cx);
    }

    /// Окошко есть, пока есть подсказка о слове или замечание под указателем и не открыто меню
    /// или список дополнения (у main это тоже меню).
    fn board(&mut self, cx: &mut Cx<Self>) {
        let said = self.tip.get(&()).is_some() || cx.see::<Fault>(&()).is_some();
        let menu = cx.see::<Listed>(&()).is_some() || cx.see::<Offer>(&()).is_some();
        let shown = said && !menu;
        let word = (self.word.as_ref()).map(|word| (word.path.clone(), (word.line, word.column)));
        match (shown, self.card.get(&())) {
            (true, None) => _ = self.card.insert((), Board(word), cx),
            (true, Some(board)) if board.0 != word => _ = self.card.insert((), Board(word), cx),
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
        let language = cx.see::<Text>(&word.path).and_then(|text| text.parsed_as());
        if language.is_none() {
            return;
        }
        let question = Question {
            path: word.path.clone(),
            revision: word.revision,
            kind: Kind::Info(pepe_core::Cursor {
                line: word.line,
                column: word.column,
            }),
        };
        cx.ask::<Servers>(question, ASKED, move |answer| {
            HintsMsg::Answered(word.clone(), answer)
        });
    }

    /// Ответ о слове, которое сейчас под указателем: строки подсказки из разметки.
    fn answered(&mut self, word: Word, reply: Reply<Told>, cx: &mut Cx<Self>) {
        let Reply::Answered(Told::Cached(said) | Told::Fresh(said)) = reply else {
            return;
        };
        let Found::Info(Some(hover)) = &*said.found else {
            return;
        };
        if self.word.as_ref() != Some(&word) || said.revision != word.revision {
            return;
        }
        let text = markdown(hover.contents.clone());
        if text.trim().is_empty() {
            return;
        }
        let language = cx.see::<Text>(&word.path).and_then(|text| text.language);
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
        self.tip.insert((), Tip(view), cx);
        self.board(cx);
    }
}

impl Hints {
    /// Курсор текста с клавишами без выделения, поддержанного и с языком.
    fn spot(cx: &Cx<Self>) -> Option<Spot> {
        let seen = cx.seen();
        let path = facing(&seen)?;
        let text = seen.see::<Text>(path).filter(|text| text.supported)?;
        text.parsed_as()?;
        let caret = seen
            .see::<Caret>(path)
            .filter(|it| it.selection.is_none())?;

        Some(Spot {
            path: path.clone(),
            revision: text.revision(),
            at: caret.cursor,
        })
    }

    /// Вопрос о параметрах у курсора; спросить не о чем - подсказка гаснет.
    fn ask_signature(&mut self, call: Call, cx: &mut Cx<Self>) {
        let Some(spot) = Self::spot(cx) else {
            cx.cancel(SIGNING);
            self.sign.remove(&(), cx);

            return;
        };
        let question = Question {
            path: spot.path.clone(),
            revision: spot.revision,
            kind: Kind::Signature(call, spot.at),
        };
        cx.ask::<Servers>(question, SIGNING, move |answer| {
            HintsMsg::Signed(spot.clone(), answer)
        });
    }

    /// Ответ о параметрах у нынешнего курсора: подсказка, без вызова - никакой; отказ гасит её.
    fn signed(&mut self, spot: Spot, reply: Reply<Told>, cx: &mut Cx<Self>) {
        let Reply::Answered(told) = reply else {
            return;
        };
        let help = match told {
            Told::Cached(said) | Told::Fresh(said) => match &*said.found {
                Found::Signature(help) => help.clone(),
                _ => return,
            },
            Told::Refused(Why::NotTrigger) => return,
            Told::Refused(_) => {
                self.sign.remove(&(), cx);

                return;
            }
        };
        if Self::spot(cx).as_ref() != Some(&spot) {
            return;
        }
        match help.and_then(Help::of) {
            Some(help) => _ = self.sign.insert((), Sign { spot, help }, cx),
            None => _ = self.sign.remove(&(), cx),
        }
    }

    /// Набор в тексте: видимая подсказка его файла спрашивается заново, иначе знак набора в
    /// тексте с языком спрашивает её.
    fn ran(&mut self, path: &std::path::PathBuf, did: &Did, cx: &mut Cx<Self>) {
        let shown = self.sign.get(&()).is_some_and(|it| it.spot.path == *path);
        let Did::Typed(typed) = did else {
            return;
        };
        let language = cx.see::<Text>(path).and_then(|text| text.language);
        match typed.chars().last().filter(|_| language.is_some()) {
            _ if shown => self.ask_signature(Call::Moved, cx),
            Some(last) => self.ask_signature(Call::Typed(last), cx),
            None => {}
        }
    }

    /// Курсор или текст видимой подсказки сменились: она спрашивается заново; текста нет - гаснет.
    fn moved(&mut self, path: &std::path::PathBuf, cx: &mut Cx<Self>) {
        let Some(shown) = self.sign.get(&()).filter(|it| it.spot.path == *path) else {
            return;
        };
        if cx.see::<Text>(path).is_none() {
            cx.cancel(SIGNING);
            self.sign.remove(&(), cx);

            return;
        }
        let spot = shown.spot.clone();
        let revision = cx.see::<Text>(path).map(|text| text.revision());
        let cursor = cx.see::<Caret>(path).map(|caret| caret.cursor);
        if (revision, cursor) != (Some(spot.revision), Some(spot.at)) {
            self.ask_signature(Call::Moved, cx);
        }
    }

    fn turn(&mut self, step: isize, cx: &mut Cx<Self>) {
        if let Some(sign) = self.sign.get_mut(&(), cx) {
            sign.help.next_overload(step);
        }
    }
}

impl Hints {
    /// Ссылки карточки в окне и их адреса.
    fn links(&self, seen: &Seen) -> Vec<(pepe_ui::draw::Rect, String)> {
        let id = PlaceId { area: TIP, by: TIP };
        let (Some(_), Some(place)) = (self.card.get(&()), seen.see::<Place>(&id)) else {
            return Vec::new();
        };
        let (look, fonts) = (seen.look(), seen.fonts());
        let card = drawn_card(seen).map(|(card, ..)| card);
        let rect = pepe_ui::draw::Rect {
            left: place.rect.x as f32,
            top: place.rect.y as i32,
            width: place.rect.width as f32,
            height: place.rect.height as usize,
        };

        card.map_or(Vec::new(), |card| card.links(rect, look, fonts))
    }
}

impl Component for Hints {
    const PART: Part = Part::Hints;
    const WATCHES: &'static [Family] = &[
        Family::Text,
        Family::Viewport,
        Family::Caret,
        Family::Pointed,
        Family::Held,
        Family::Shown,
        Family::Served,
        Family::InlayHints,
        Family::Tools,
        Family::Languages,
        Family::Place,
        Family::Style,
        Family::Project,
        Family::Fault,
        Family::Listed,
        Family::Offer,
        Family::Outline,
        Family::Prompt,
    ];
    type Msg = HintsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: HintsMsg, cx: &mut Cx<Self>) {
        match msg {
            HintsMsg::Answered(word, reply) => self.answered(word, reply, cx),
            HintsMsg::Signature(call) => self.ask_signature(call, cx),
            HintsMsg::Signed(spot, reply) => self.signed(spot, reply, cx),
            HintsMsg::Inlaid(asked, reply) => self.inlays_answered(asked, reply, cx),
            HintsMsg::ToggleDoc(path, line) => self.toggle_doc(path, line, cx),
            HintsMsg::Docs { raw } => self.docs_raw(raw, cx),
            HintsMsg::Browsed(url, Answer::Cached(Ok(())) | Answer::Fresh(Ok(()))) => {
                cx.to(StatusMsg::Show(Phrase::Opening(&url).to_string()));
            }
            HintsMsg::Browsed(_, Answer::Cached(Err(error)) | Answer::Fresh(Err(error))) => {
                cx.to(StatusMsg::Fail(error));
            }
            HintsMsg::Browsed(_, Answer::Failed) => {}
        }
    }

    /// Клавиша снимает подсказку о слове и вопрос о нём; набор спрашивает о параметрах.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::Acted(Action::Key)) => self.clear(cx),
            Event::Texts(TextsEvent::Ran { path, did, .. }) => self.ran(path, did, cx),
            _ => {}
        }
    }

    /// Правка и прокрутка снимают подсказку о слове и вопрос о нём (вид сменился и без прокрутки:
    /// цвета, перенос - нет); указатель и Ctrl меняют слово.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        if matches!(
            key,
            KeyRef::Text(_) | KeyRef::Shown(()) | KeyRef::Served(_) | KeyRef::Prompt(())
        ) {
            self.bars(cx);
        }
        match key {
            KeyRef::Pointed(()) | KeyRef::Held(()) => self.point(cx),
            KeyRef::Fault(()) | KeyRef::Listed(()) | KeyRef::Offer(()) => self.board(cx),
            KeyRef::Text(path) | KeyRef::Viewport(path) => {
                let revision = cx.see::<Text>(path).map(|text| text.revision());
                let scroll = scroll(&cx.seen(), path);
                let stale = |word: &Word| {
                    word.path == *path && (Some(word.revision), word.scroll) != (revision, scroll)
                };
                if self.word.as_ref().is_some_and(stale) {
                    self.clear(cx);
                }
                if matches!(key, KeyRef::Text(_)) {
                    self.moved(path, cx);
                    self.inlays_follow(path, cx);
                    self.lay_docs(cx);
                }
                self.ask_inlays(cx);
            }
            KeyRef::Caret(path) => self.moved(path, cx),
            KeyRef::Shown(()) => {
                self.ask_inlays(cx);
                self.lay_docs(cx);
            }
            KeyRef::Served(_) => self.ask_inlays(cx),
            KeyRef::Place(PlaceId {
                area:
                    AreaRef {
                        part: Part::Texts,
                        area: AreaId::Text(_),
                    },
                ..
            })
            | KeyRef::Style(())
            | KeyRef::Project(()) => self.lay_docs(cx),
            KeyRef::InlayHints(()) => {
                let on = cx.see::<InlayHints>(&()).copied();
                if std::mem::replace(&mut self.inlays_on, on) != on {
                    self.inlays_switched(cx);
                }
            }
            KeyRef::Tools(()) | KeyRef::Languages(()) => self.served_again(cx),
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (AreaId::Tip, Input::Leave(_)) => self.point(cx),
            (
                AreaId::Tip,
                Input::Pointer {
                    button: Button::Left,
                    source: Source::Row(index),
                    ..
                },
            ) => {
                let links = self.links(&cx.seen());
                if let Some((_, url)) = links.into_iter().nth(index) {
                    let address = url.clone();
                    let browse = Query::new(Lane::Tools, move |world| world.browse(&address));
                    cx.query(browse, move |answer| HintsMsg::Browsed(url.clone(), answer));
                }
            }
            (
                AreaId::Crumbs(path),
                Input::Pointer {
                    button: Button::Left,
                    source: Source::Row(index),
                    ..
                },
            ) => Self::crumb(path, index, cx),
            (AreaId::Signature, Input::Act(K::CommonCancel, _)) => {
                cx.cancel(SIGNING);
                self.sign.remove(&(), cx);
            }
            (AreaId::Signature, Input::Act(K::SignaturePrev, _)) => self.turn(-1, cx),
            (AreaId::Signature, Input::Act(K::SignatureNext, _)) => self.turn(1, cx),
            _ => {}
        }
    }

    /// Карточка и подсказка параметров указатель держат: под ними нажимаются только ссылки.
    fn under(&self, area: &AreaId, at: Point, _: Instant, seen: &Seen) -> Option<Under> {
        match area {
            AreaId::Signature => return Some(Under::default()),
            AreaId::Crumbs(path) => return Some(Self::crumb_under(path, at, seen)),
            _ => {}
        }
        let x = |rect: &pepe_ui::draw::Rect| rect.left..rect.left + rect.width;
        let y = |rect: &pepe_ui::draw::Rect| rect.top..rect.top + rect.height as i32;
        let link = self.links(seen).into_iter().position(|(rect, _)| {
            x(&rect).contains(&(at.x as f32)) && y(&rect).contains(&(at.y as i32))
        });

        Some(match link {
            Some(index) => Under {
                source: Source::Row(index),
                cursor: Pointer::Pointer,
                ..Under::default()
            },
            None => Under::default(),
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        if let AreaId::Crumbs(path) = area {
            return Self::crumbs_paint(path, rect, (look, seen), out);
        }
        let (hover, fault) = (seen.see::<Hover>(&()), seen.see::<Fault>(&()));
        let path = match area {
            AreaId::Tip => card_path(hover, fault),
            AreaId::Signature => self.sign.get(&()).map(|sign| &sign.spot.path),
            _ => None,
        };
        let Some((_, room)) = path.and_then(|path| seen.place(&text_area(path.clone()))) else {
            return;
        };
        let (room, fonts) = (room.rect, seen.fonts());
        let at = pepe_ui::draw::Rect {
            left: (rect.x - room.x) as f32,
            top: (rect.y - room.y) as i32,
            width: rect.width as f32,
            height: rect.height as usize,
        };
        let mut pen = Pen { out, look, fonts };
        pen.part(room.area(), |pen| match area {
            AreaId::Tip => {
                if let Some((card, error)) = card((hover, fault), room, (look, fonts)) {
                    card.paint(pen, at, error);
                }
            }
            _ => {
                let Some(sign) = self.sign.get(&()) else {
                    return;
                };
                let view = sign_view(sign);
                signature(&view).paint(pen.out, look, fonts, at);
            }
        });
    }

    fn next_deadline(&self, _: Instant, _: &Seen) -> Option<Due> {
        Some(Due {
            at: self.due?,
            frames: Frames::No,
            why: HOVER_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.due.take_if(|at| *at <= cx.now).is_some() {
            self.ask_hover(cx);
        }
    }

    /// Подсказки и вопросы гаснут; слово под указателем - по опубликованному заново. Подсказки в
    /// коде и вид докблоков остаются, о подсказках спросят снова.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Hints {
            inlays_on: self.inlays_on,
            inlaid: std::mem::take(&mut self.inlaid),
            served: self.served.take(),
            docs: std::mem::take(&mut self.docs),
            ..Hints::default()
        };
    }
}

fn sign_view(sign: &Sign) -> SignedView {
    let (label, active) = sign.help.shown();
    let count = sign.help.list.len();
    let hint = match count > 1 {
        true => Phrase::Overload(sign.help.chosen + 1, count).to_string(),
        false => String::new(),
    };

    SignedView {
        path: sign.spot.path.clone(),
        at: sign.spot.at,
        label: label.to_owned(),
        active,
        hint,
        overloads: count > 1,
    }
}
