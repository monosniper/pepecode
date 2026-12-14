//! Вход `Prompt`: сообщения и факты, строка по вопросу вместо прежней, список в панели файлов
//! по вопросу без строки - выбор строки ответом спросившему, закрытие; сброс.

use std::time::Instant;

use pepe_ui::keys::Act;

use super::msg::{Entered, Hit, PromptAnswer, PromptKind, PromptMsg, RowTarget};
use super::{Line, Prompt};
use crate::app::ask::{Asker, Ticket};
use crate::app::{Cx, Fx, Part};
use crate::editor::input_field::Field;
use crate::editor::panes::msg::{Keys, PanesMsg};
use crate::files::msg::FilesMsg;

impl crate::app::Component for Prompt {
    const PART: crate::app::Part = crate::app::Part::Prompt;
    type Msg = PromptMsg;
    type Answer = PromptAnswer;

    fn handle(&mut self, msg: PromptMsg, cx: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.handle_msg(msg, cx, fx);
    }

    /// Строка и список сброшенного спросившего закрываются без ответа; проект закрывается -
    /// строка закрыта (спросившему `Dismissed`), список забыт; путь переехал - строки
    /// найденного под ним ведут к новому.
    fn on_fact(&mut self, fact: &crate::app::Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            crate::app::Fact::Reset(part) => {
                self.clips.forget(*part);
                self.forget_asker(*part, fx);
            }
            crate::app::Fact::ProjectClosing => {
                self.dismiss(fx);
                self.forget_project(fx);
            }
            crate::app::Fact::Moved(old, new) => self.hits_moved(old, new),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let layers = [
            (self.typing(), Layer::Prompt),
            (self.listing, Layer::PromptList),
        ];

        (layers.into_iter())
            .filter(|(on, _)| *on)
            .fold(Layers::default(), |all, (_, layer)| all.with(layer))
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.clips.waits_on(part)
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {}

    /// Строка ввода и список в панели закрываются без ответа, вопросы `Board` забываются.
    fn reset_after_panic(&mut self) {
        (self.line, self.listed, self.listing) = (None, None, false);
        self.clips = crate::app::ask::Pending::default();
    }
}

/// Строки, которые закрывает нажатие мимо них: в дереве, окошки поиска по проекту, файла и веток.
const OUTSIDE: [PromptKind; 6] = [
    PromptKind::Create,
    PromptKind::Rename,
    PromptKind::Grep,
    PromptKind::File,
    PromptKind::Branch,
    PromptKind::Checkout,
];

/// Строка ввода по вопросу (`PromptMsg`): открыть вместо прежней, закрыть, клавиши - полю или
/// тексту, поле замены.
impl Prompt {
    fn handle_msg(&mut self, msg: PromptMsg, cx: &Cx, fx: &mut Fx<Self>) {
        match msg {
            ask @ PromptMsg::Ask { .. } => self.ask(ask, fx),
            PromptMsg::Offer { to, seq, hits } => {
                if !self.offered(to, seq, hits) {
                    return;
                }
            }
            PromptMsg::List { hits, asker } => self.list(hits, asker, fx),
            PromptMsg::HitPress { row, shift } => return self.hit_press(row, shift, fx),
            // Esc списка - как `CloseListing`.
            PromptMsg::CloseListing | PromptMsg::Hit(Act::CommonCancel) => {
                if self.hide_listing(fx) {
                    fx.to(PanesMsg::Focus(Keys::Editor));
                }
            }
            PromptMsg::Hit(act) => self.list_key(act, cx, fx),
            PromptMsg::WheelHits(wheel) => {
                let page = crate::frame::derive::prompt_page(
                    &cx.geometry,
                    cx.screen,
                    self,
                    cx.root.is_some(),
                );
                if !self.hits_scroll.wheel(wheel, cx.now, self.hits.len(), page) {
                    return;
                }
            }
            PromptMsg::Close(ticket) => {
                if self.asked(ticket) {
                    self.line = None;
                }
            }
            PromptMsg::Submit(ticket) => {
                if !self.asked(ticket) {
                    return;
                }
                self.typed(false, Entered::Field, fx);
            }
            PromptMsg::Dismiss => self.dismiss(fx),
            PromptMsg::Outside => {
                if !self.asking(&OUTSIDE) {
                    return;
                }
                self.dismiss(fx);
            }
            PromptMsg::FieldPress {
                id,
                at,
                clicks,
                extend,
            } => {
                self.press_field(id, at, clicks, extend);
                self.keys_in_text(false);
            }
            PromptMsg::FieldPull { id, at } => {
                if !self.pull_field(id, at) {
                    return;
                }
            }
            PromptMsg::Key(key) => return self.key(key, cx, fx),
            PromptMsg::KeysTo { field } => {
                if !self.keys_in_text(!field) {
                    return;
                }
            }
            PromptMsg::ToggleReplace => {
                if !self.toggle_replace() {
                    return;
                }
                self.retyped(fx);
            }
            PromptMsg::Answered(ticket, answer) => return self.clipped(ticket, answer, fx),
        }
        fx.redraw();
    }

    /// Строка вопроса `Ask` вместо открытой: прежней - её спросившему `Dismissed`; поле имени в
    /// строке дерева и свой список строки вытесняют список в панели.
    fn ask(&mut self, ask: PromptMsg, fx: &mut Fx<Self>) {
        let PromptMsg::Ask {
            kind,
            text,
            select,
            replace,
            close_on_submit,
            asker,
        } = ask
        else {
            return;
        };
        if covers_listing(kind) {
            self.hide_listing(fx);
        }
        let mut line = Line::new(kind, text);
        if let Some((from, to)) = select {
            line.field.place(from, false);
            line.field.place(to, true);
        }
        if let Some(with) = replace {
            line.on_replace = with.is_empty();
            line.replace = Some(Field::new(with));
        }
        (line.asker, line.close_on_submit) = (Some(asker), close_on_submit);
        if let Some(old) = self.replace_line(line) {
            dropped(old, fx);
        }
    }

    /// Открыта строка вопроса `ticket`.
    fn asked(&self, ticket: Ticket) -> bool {
        (self.line.as_ref()).is_some_and(|line| line.asker.as_ref().is_some_and(|a| a.of(ticket)))
    }

    /// Сброшен `part`: его строка и список в панели закрываются без ответа.
    fn forget_asker(&mut self, part: Part, fx: &mut Fx<Self>) {
        let asked = |line: &Line| line.asker.as_ref().is_some_and(|a| a.is_from(part));
        if self.line.as_ref().is_some_and(asked) {
            self.line = None;
            fx.redraw();
        }
        if self
            .listed
            .as_ref()
            .is_some_and(|asker| asker.is_from(part))
        {
            self.listed = None;
            self.hide_listing(fx);
        }
    }
}

/// Строка вида `kind` вытесняет список в панели: у неё свой список или поле в строке дерева.
fn covers_listing(kind: PromptKind) -> bool {
    use PromptKind::{Branch, Checkout, Create, File, Rename};

    matches!(kind, File | Branch | Checkout | Create | Rename)
}

/// Список в панели файлов (C17 шаги 8а, 12, 13): по вопросу без строки, выбор строки - ответ
/// спросившему, список остаётся до закрытия.
impl Prompt {
    /// Список `hits` по вопросу `asker` в панели, клавиши - ему; прежний список - его
    /// спросившему `Dismissed`.
    fn list(&mut self, hits: Vec<Hit>, asker: Asker<Prompt>, fx: &mut Fx<Self>) {
        if self
            .line
            .as_ref()
            .is_some_and(|line| covers_listing(line.ask))
        {
            return fx.answer(asker, PromptAnswer::Dismissed);
        }
        if let Some(old) = self.listed.replace(asker) {
            fx.answer(old, PromptAnswer::Dismissed);
        }
        self.offer_hits(hits);
        self.listing = true;
        fx.to(FilesMsg::Listing(true));
        fx.to(PanesMsg::Focus(Keys::Tree));
    }

    /// Список в панели скрыт, клавиши остаются, где были; его спросившему - `Dismissed`.
    /// `false` - списка нет.
    fn hide_listing(&mut self, fx: &mut Fx<Self>) -> bool {
        if !std::mem::take(&mut self.listing) {
            return false;
        }
        fx.to(FilesMsg::Listing(false));
        if let Some(asker) = self.listed.take() {
            fx.answer(asker, PromptAnswer::Dismissed);
        }
        fx.redraw();

        true
    }

    /// Клавиша списка в панели: Enter - выбранная строка (с Shift - в соседней панели),
    /// остальное - шаг по строкам (заголовок группы пропускается).
    fn list_key(&mut self, act: Act, cx: &Cx, fx: &mut Fx<Self>) {
        if !self.listing {
            return;
        }
        let page =
            crate::frame::derive::prompt_page(&cx.geometry, cx.screen, self, cx.root.is_some());
        let title = |row: usize| matches!(self.hits[row].aim, RowTarget::Title);
        let count = self.hits.len();
        match act {
            Act::ListAccept | Act::ListOpenAside => self.picked(act == Act::ListOpenAside, fx),
            _ => {
                let Some(hit) =
                    crate::editor::keys::pick(Some(act), self.hit, (count, page), true, title)
                else {
                    return;
                };
                if self.hit == hit {
                    return;
                }
                self.hit = hit;
                self.hits_scroll.show(hit, page);
                fx.redraw();
            }
        }
    }

    /// Нажатие по строке `row` списка (`shift` - с Shift): у строки со своим списком - выбор и
    /// Enter, у списка в панели - выбранная строка его спросившему.
    fn hit_press(&mut self, row: usize, shift: bool, fx: &mut Fx<Self>) {
        if row >= self.hits.len() {
            return;
        }
        match self.line.as_ref() {
            Some(line) if line.asker.is_some() && covers_listing(line.ask) => {
                self.hit = row;
                self.typed(shift, Entered::Field, fx);
            }
            _ if self.listing => {
                self.hit = row;
                self.picked(shift, fx);
            }
            _ => return,
        }
        fx.redraw();
    }

    /// Выбранная строка списка в панели (`back` - в соседней панели) - его спросившему.
    fn picked(&mut self, back: bool, fx: &mut Fx<Self>) {
        let (Some(asker), Some(hit)) = (&self.listed, self.hits.get(self.hit)) else {
            return;
        };
        let picked = Some(hit.clone());
        fx.update(
            asker,
            PromptAnswer::Typed {
                text: String::new(),
                picked,
                back,
                entered: Entered::Field,
            },
        );
    }

    /// Проект закрывается: список забыт, список в панели закрыт.
    fn forget_project(&mut self, fx: &mut Fx<Self>) {
        self.hits.clear();
        self.hit = 0;
        self.hits_scroll.reset();
        self.hide_listing(fx);
    }
}

/// Строка закрыта строкой вместо неё: спросившему - `Dismissed`.
fn dropped(old: Line, fx: &mut Fx<Prompt>) {
    if let Some(asker) = old.asker {
        fx.answer(asker, PromptAnswer::Dismissed);
    }
}
