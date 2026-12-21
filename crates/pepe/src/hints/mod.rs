//! Подсказки: о слове под указателем, параметры у курсора, подсказки в коде.

mod card;
mod crumbs;
mod docs;
mod inlays;
pub mod msg;
mod sign;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use pepe_lib::{
    hints::hover::{InfoLine, REST, lines, markdown},
    lang::syntax::Language,
};
use pepe_ui::{
    draw::{Display, Look, pen::Pen},
    keys::Act as K,
    text::Phrase,
};

use crate::{
    completion::view::Offer,
    config::view::{InlaySetting, LanguagesView, ToolsView},
    diag::view::Fault,
    exec::{
        Component, Cx, Due, Event, ExecEvent, Family, Frames, KeyRef, Part, Reader, Reply, Seen,
        Tracked, UserInputKind, View, feeds,
        input::{Button, Cursor as Pointer, Input, Mods, Source, Under},
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Place, PlaceId, Point, Rect},
        work::{Answer, Lane, Query, Slot},
    },
    panes::view::text_area,
    popup::view::Listed,
    servers::{
        Servers,
        msg::{Kind, Question, Told},
    },
    status::msg::StatusMsg,
    texts::{
        msg::TextsEvent,
        view::{Decor, Pointed, Text, Viewport, facing},
    },
    world::Found,
};
use card::{card, card_path};
use crumbs::Bar;
use docs::Docs;
use inlays::Known;
use msg::{HintsMsg, Word};
use sign::{SIGNING, Sign, sign_view, signature};
use view::{Crumbs, Hover, HoverView, Inlaid, InlaidView, Signed};

/// Место вопроса о слове.
const ASKED: Slot = Slot::new("hover");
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

/// Окошко подсказки о слове и замечания под указателем, одно на обоих: строка
/// замечания - первой в карточке; без подсказки - одна она под началом слова под указателем, не
/// на слове - у указателя. Внутри - то слово: файл и место его начала.
struct Board(Option<(PathBuf, (usize, usize))>);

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
    /// или список дополнения.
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
    /// Адрес `url` - браузеру.
    fn browse(url: String, cx: &mut Cx<Self>) {
        let address = url.clone();
        let browse = Query::new(Lane::Tools, move |world| world.browse(&address));
        cx.query(browse, move |answer| HintsMsg::Browsed(url.clone(), answer));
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
        Family::InlaySetting,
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
            HintsMsg::Link { path, line, url } => self.link(&path, line, url, cx),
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
            Event::Exec(ExecEvent::Acted(UserInputKind::Key)) => self.clear(cx),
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
            KeyRef::InlaySetting(()) => {
                let on = cx.see::<InlaySetting>(&()).copied();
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
                    Self::browse(url, cx);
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
