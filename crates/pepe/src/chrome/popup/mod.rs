//! Всплывающее поверх окна (служба `Popup`): список - меню действий и меню с данными, места,
//! дополнение, кодировки, исправления - и окошко-вопрос; открыт один список и одно окошко. Новый
//! список снимает прежний, окошко снимает список; окошко другого спрашивающего ждёт ответа на
//! открытое, того же - заменяет его.

pub(crate) mod msg;
mod view;

use std::collections::VecDeque;

use pepe_ui::keys::Act;
use winit::dpi::PhysicalPosition;

use crate::app::ask::Ticket;
use crate::app::{Component, Cx, Fact, Fx, Layer, Layers, Part};
use crate::chrome::menu::{Kind, Menu, keys::MenuStep};
use crate::chrome::modal::{Ask, BOTH, GO, ModalAction, REPLACE, SKIP, drag::pulled, key};
use crate::editor::pointer::Clicks;
use crate::files::file_moves::CollisionPolicy;
use crate::keymap::msg::KeymapMsg;
use crate::paint::{self, Focus, ModalSpot};
use crate::text::{Text, t};
use msg::{Item, MenuKey, PopupAnswer, PopupMsg, Question, RowSign};

/// Всплывающий список и что о нём помнится до закрытия редактора.
#[derive(Debug, Default)]
pub(crate) struct Popup {
    pub(super) menu: Option<Menu>,
    /// Номер открытого списка: у каждого нового - следующий.
    opened: u64,
    /// Скрытые виды мест списка использований.
    pub(super) usages_hidden: u8,
    /// Окошко-вопрос.
    modal: Option<Modal>,
    /// Окошки других спрашивающих, пришедшие при открытом: по очереди, после него.
    waiting: VecDeque<Modal>,
    /// Сдвиг окошка (вопроса или вопроса о файле) от места посреди, пока оно открыто.
    dialog_shift: (f32, f32),
    /// Прошлая точка указателя, пока окошко тянут за шапку.
    moving: Option<(f64, f64)>,
    /// Нажатия по шапке окошка: двойное возвращает его на место.
    head_clicks: Clicks<()>,
}

/// Открытое окошко: вид, выбранное клавишами и кому ответ.
#[derive(Debug)]
struct Modal {
    question: Question,
    focus: paint::Focus,
    ask: Ask,
}

impl Modal {
    /// Строк списка, кнопок и кнопка Esc.
    fn shape(&self) -> (usize, usize, Option<usize>) {
        let question = &self.question;

        (question.rows.len(), question.buttons.len(), question.cancel)
    }
}

impl Component for Popup {
    const PART: Part = Part::Popup;
    type Msg = PopupMsg;
    type Answer = PopupAnswer;

    fn handle(&mut self, msg: PopupMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            PopupMsg::Show { menu, items, asker } => {
                // Выбрана отмеченная строка - нынешнее значение - и видна.
                let checked = items
                    .iter()
                    .position(|item| item.sign == Some(RowSign::Check));
                let mut menu = Menu::shown(menu, items, Kind::Asked(asker));
                menu.picked = checked.unwrap_or(0);
                menu.scroll.show(menu.picked, crate::chrome::menu::FEW);
                self.open(menu, fx);
            }
            PopupMsg::Offer {
                menu,
                acts,
                on,
                context,
            } => {
                let items = acts.iter().map(|&act| item(act, on.contains(&act), cx));
                let items = items.collect();
                self.open(Menu::shown(menu, items, Kind::Acts { acts, context }), fx);
            }
            PopupMsg::Reload { ticket, items } => {
                if let Some(menu) = &mut self.menu
                    && matches!(&menu.kind, Kind::Asked(asker) if asker.of(ticket))
                {
                    menu.reload(items);
                    fx.redraw();
                }
            }
            PopupMsg::Key(key) => self.key(key, fx),
            PopupMsg::Press { spot, aside } => match spot {
                paint::PopupSpot::Filter(bit) => self.filter(bit, fx),
                paint::PopupSpot::Forget(row) => self.forget(row, fx),
                paint::PopupSpot::Row(row) => self.choose(Some(row), aside, fx),
                paint::PopupSpot::Name => {}
            },
            PopupMsg::Close => self.close(true, fx),
            PopupMsg::Ask {
                question,
                focus,
                asker,
            } => self.ask(*question, focus, Ask::Asker(asker), fx),
            PopupMsg::Dismiss(ticket) => self.dismissed(ticket, fx),
            PopupMsg::ModalKey(act) => self.modal_key(act, fx),
            PopupMsg::ModalPress(spot) => self.modal_press(spot, fx),
            PopupMsg::HeadPress { at } => self.head_press(at, cx, fx),
            PopupMsg::HeadPull { at } => self.head_pull(at, fx),
            PopupMsg::Release => self.moving = None,
            PopupMsg::Recolor { path, colors } => {
                if self.recolor(&path, &colors) {
                    fx.redraw();
                }
            }
        }
    }

    /// Меню и окошко сброшенного спросившего снимаются без ответа.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        let Fact::Reset(part) = fact else {
            return;
        };
        let asked = |kind: &Kind| matches!(kind, Kind::Asked(asker) if asker.is_from(*part));
        if self.menu.as_ref().is_some_and(|menu| asked(&menu.kind)) {
            self.menu = None;
            fx.redraw();
        }
        let asked = |ask: &Ask| matches!(ask, Ask::Asker(asker) if asker.is_from(*part));
        self.waiting.retain(|modal| !asked(&modal.ask));
        if self.modal.as_ref().is_some_and(|modal| asked(&modal.ask)) {
            self.modal = None;
            fx.redraw();
            self.next(fx);
        }
    }

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: std::time::Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    fn layers(&self) -> Layers {
        let layers = match &self.menu {
            Some(menu) if menu.completing() => Layers::default().with(Layer::Completion),
            Some(_) => Layers::default().with(Layer::Menu),
            None => Layers::default(),
        };
        match self.modal {
            Some(_) => layers.with(Layer::Modal),
            None => layers,
        }
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    /// Список и окошко закрываются, протяжка кончается; скрытые виды мест остаются.
    fn reset_after_panic(&mut self) {
        (self.menu, self.modal, self.moving) = (None, None, None);
        self.waiting.clear();
        self.dialog_shift = (0.0, 0.0);
    }

    fn replay(&self, _: &mut Fx<Self>) {}
}

impl Popup {
    /// Список `menu` вместо открытого: прежнему спросившему - `Dismissed`; вопрос серверу о
    /// дополнении снимается, если новый список - не дополнение.
    pub(crate) fn open(&mut self, menu: Menu, fx: &mut Fx<Self>) {
        self.close(!menu.completing(), fx);
        self.opened += 1;
        self.menu = Some(menu);
        fx.redraw();
    }

    /// Открытый список снят без выбора: спросившему - `Dismissed`; `cancel` - вопрос серверу о
    /// дополнении больше не нужен.
    pub(crate) fn close(&mut self, cancel: bool, fx: &mut Fx<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        match menu.kind {
            Kind::Asked(asker) => fx.answer(asker, PopupAnswer::Dismissed),
            Kind::Completion(_) if cancel => cancel_completion(fx),
            _ => {}
        }
        fx.redraw();
    }

    /// Выбрана строка `row` видимого списка (без неё - выбранная клавишами): список снят; меню
    /// действий - действие раскладки, меню с данными - ответ спросившему; `aside` - в соседнюю
    /// панель.
    pub(crate) fn choose(&mut self, row: Option<usize>, aside: bool, fx: &mut Fx<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        fx.redraw();
        let item = menu.original(row.unwrap_or(menu.picked));
        match (menu.kind, item) {
            (Kind::Acts { acts, context }, Some(item)) => {
                if let Some(&act) = acts.get(item) {
                    fx.to(KeymapMsg::Act { act, context });
                }
            }
            (Kind::Asked(asker), Some(item)) => {
                fx.answer(asker, PopupAnswer::Chosen { item, aside });
            }
            (Kind::Asked(asker), None) => fx.answer(asker, PopupAnswer::Dismissed),
            (Kind::Completion(completing), item) => {
                cancel_completion(fx);
                if item.is_some() {
                    let menu = Menu {
                        kind: Kind::Completion(completing),
                        ..menu
                    };
                    // мост: Т9б
                    fx.legacy("вариант дополнения", move |app| {
                        app.insert_completion(menu, row)
                    });
                }
            }
            (kind, Some(item)) => old_list(kind, item, aside, fx),
            (_, None) => {}
        }
    }

    /// Крестик или Delete у строки `row` видимого списка: спросившему - какая строка убрана,
    /// список остаётся до его `Reload`.
    pub(crate) fn forget(&mut self, row: usize, fx: &mut Fx<Self>) {
        let Some(menu) = &self.menu else {
            return;
        };
        if let (Kind::Asked(asker), Some(item)) = (&menu.kind, menu.original(row)) {
            fx.update(asker, PopupAnswer::Forget(item));
        }
    }

    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, остальные
    /// закрывают.
    fn key(&mut self, key: MenuKey, fx: &mut Fx<Self>) {
        match self.menu_key(key) {
            MenuStep::Redraw => fx.redraw(),
            MenuStep::ToggleUsage(bit) => self.filter(bit, fx),
            MenuStep::Forget(row) => self.forget(row, fx),
            MenuStep::Choose(aside) => self.choose(None, aside, fx),
            MenuStep::Close => self.close(true, fx),
            MenuStep::Nothing => {}
        }
    }

    /// Вид мест `bit` в списке использований скрыт или возвращён.
    fn filter(&mut self, bit: usize, fx: &mut Fx<Self>) {
        if self.toggle_usage(bit) {
            fx.redraw();
        }
    }

    /// Номер открытого списка: новый список - новый номер.
    pub(crate) fn opened(&self) -> Option<u64> {
        self.menu.as_ref().map(|_| self.opened)
    }
}

impl Popup {
    /// Окошко `question`. Открыто окошко другого спрашивающего - новое ждёт в очереди и
    /// показывается после ответа на открытое (ждущее того же спрашивающего заменяется, ему -
    /// `Dismissed`). Иначе - вместо открытого окошка того же спрашивающего (ему - `Dismissed`),
    /// открытое меню снято (его спросившему - `Dismissed`).
    pub(crate) fn ask(&mut self, question: Question, focus: Focus, ask: Ask, fx: &mut Fx<Self>) {
        let modal = Modal {
            question,
            focus,
            ask,
        };
        if (self.modal.as_ref()).is_some_and(|open| !same_asker(&open.ask, &modal.ask)) {
            match (self.waiting.iter()).position(|wait| same_asker(&wait.ask, &modal.ask)) {
                Some(at) => answer_dismissed(std::mem::replace(&mut self.waiting[at], modal), fx),
                None => self.waiting.push_back(modal),
            }
            return;
        }
        self.dismiss(fx);
        self.show(modal, fx);
    }

    /// Окошко `modal` открыто, открытое меню снято.
    fn show(&mut self, modal: Modal, fx: &mut Fx<Self>) {
        self.close(true, fx);
        self.modal = Some(modal);
        fx.redraw();
    }

    /// Окошка нет: следующее ждущее открыто.
    fn next(&mut self, fx: &mut Fx<Self>) {
        if self.modal.is_none()
            && let Some(modal) = self.waiting.pop_front()
        {
            self.show(modal, fx);
        }
    }

    /// Открытое окошко снято без нажатия: спросившему - `Dismissed`.
    fn dismiss(&mut self, fx: &mut Fx<Self>) {
        if let Some(modal) = self.modal.take() {
            answer_dismissed(modal, fx);
            fx.redraw();
        }
    }

    /// Спросивший с билетом `ticket` снял свой вопрос: его окошко, открытое или ждущее, снято
    /// без ответа.
    fn dismissed(&mut self, ticket: Ticket, fx: &mut Fx<Self>) {
        let his = |modal: &Modal| matches!(&modal.ask, Ask::Asker(asker) if asker.of(ticket));
        self.waiting.retain(|modal| !his(modal));
        if self.modal.as_ref().is_some_and(his) {
            self.modal = None;
            fx.redraw();
            self.next(fx);
        }
    }

    /// Клавиша `act` в окошке.
    fn modal_key(&mut self, act: Act, fx: &mut Fx<Self>) {
        let Some(modal) = &mut self.modal else {
            return;
        };
        match key(modal.focus, Some(act), modal.shape()) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => {
                modal.focus = focus;
                fx.redraw();
            }
            ModalAction::Press(button) => self.press(button, fx),
            ModalAction::Toggle(row) => self.toggle(row, fx),
        }
    }

    /// Нажатие в окошке у места `spot`; крестик - кнопка Esc, без неё окошко снято.
    fn modal_press(&mut self, spot: ModalSpot, fx: &mut Fx<Self>) {
        let Some(modal) = &self.modal else {
            return;
        };
        match spot {
            ModalSpot::Button(button) => self.press(button, fx),
            ModalSpot::Check(row) => self.toggle(row, fx),
            ModalSpot::Close => match modal.question.cancel {
                Some(cancel) => self.press(cancel, fx),
                None => {
                    self.dismiss(fx);
                    self.next(fx);
                }
            },
            ModalSpot::Head => {}
        }
    }

    /// Флажок строки `row` переключён.
    fn toggle(&mut self, row: usize, fx: &mut Fx<Self>) {
        let rows = self.modal.as_mut().map(|modal| &mut modal.question.rows);
        if let Some((_, on)) = rows.and_then(|rows| rows.get_mut(row)) {
            *on = !*on;
            fx.redraw();
        }
    }

    /// Нажата кнопка `button`: окошко снято, спросившему - кнопка и флажки.
    fn press(&mut self, button: usize, fx: &mut Fx<Self>) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        fx.redraw();
        let checks: Vec<bool> = modal.question.rows.iter().map(|(_, on)| *on).collect();
        match modal.ask {
            Ask::Asker(asker) => fx.answer(asker, PopupAnswer::Pressed { button, checks }),
            ask => pressed_old(ask, button, checks.first() == Some(&true), fx),
        }
        self.next(fx);
    }

    /// Нажата шапка окошка в точке окна `at`: начало протяжки; второе нажатие подряд
    /// возвращает окошко посреди окна.
    fn head_press(&mut self, at: (f64, f64), cx: &Cx, fx: &mut Fx<Self>) {
        if self.head_clicks.press(cx.now, ()) > 1 {
            self.head_clicks.reset();
            self.dialog_shift = (0.0, 0.0);
            fx.redraw();
        } else {
            self.moving = Some(at);
        }
    }

    /// Указатель в точке окна `at`: протягиваемое окошко едет за ним.
    fn head_pull(&mut self, at: (f64, f64), fx: &mut Fx<Self>) {
        let Some(from) = self.moving.replace(at) else {
            return;
        };
        let point = |(x, y)| PhysicalPosition::new(x, y);
        self.dialog_shift = pulled(self.dialog_shift, point(from), point(at));
        fx.redraw();
    }

    /// Окошко нарисовано со сдвигом `shift`, подправленным под окно; окошка нет - сдвиг
    /// пропадает.
    pub(crate) fn dialog_drawn(&mut self, shift: (f32, f32)) {
        self.dialog_shift = shift;
    }
}

/// Один ли спрашивающий у окошек `a` и `b`: спросивший сообщением - по `Part`, старый путь - по
/// виду вопроса.
fn same_asker(a: &Ask, b: &Ask) -> bool {
    match (a, b) {
        (Ask::Asker(a), Ask::Asker(b)) => a.same_part(b),
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Окошко `modal` снято без нажатия: спросившему - `Dismissed`.
fn answer_dismissed(modal: Modal, fx: &mut Fx<Popup>) {
    if let Ask::Asker(asker) = modal.ask {
        fx.answer(asker, PopupAnswer::Dismissed);
    }
}

/// Нажата кнопка `button` окошка старого пути `ask` (`all` - флажок "ко всем занятым").
fn pressed_old(ask: Ask, button: usize, all: bool, fx: &mut Fx<Popup>) {
    let taken = match button {
        REPLACE => Some(CollisionPolicy::Replace),
        SKIP => Some(CollisionPolicy::Skip),
        BOTH => Some(CollisionPolicy::Copy),
        _ => None,
    };
    let files = match &ask {
        Ask::Trash(_) => button == GO,
        Ask::Taken(_) => taken.is_some(),
        _ => false,
    };
    match ask {
        ask @ (Ask::Trash(_) | Ask::Taken(_)) if files => {
            // Корзина - Т6а, занятое место - Т6б.
            // мост: Т6а
            fx.legacy("действие с файлами", move |app| {
                match (ask, taken) {
                    (Ask::Trash(path), _) => app.trash_now(path),
                    (Ask::Taken(mut transfer), Some(take)) => {
                        transfer.answer(take, all);
                        app.proceed(transfer);
                    }
                    _ => {}
                }
            });
        }
        Ask::ResetKeys => {
            // мост: Т20б
            fx.legacy("сброс сочетаний", move |app| {
                app.keys_reset_all(button)
            });
        }
        Ask::Asker(_) | Ask::Trash(_) | Ask::Taken(_) => {}
    }
}

/// Выбрана строка `item` списка старого пути: место, исправление.
fn old_list(kind: Kind, item: usize, aside: bool, fx: &mut Fx<Popup>) {
    match kind {
        Kind::Places { mut places, .. } if item < places.len() => {
            let (path, place) = places.swap_remove(item);
            // мост: Т8
            fx.legacy("место списка", move |app| {
                app.open_place(path, place, aside)
            });
        }
        Kind::Fixes(asking, mut list) if item < list.len() => {
            let fix = list.swap_remove(item);
            // мост: Т10
            fx.legacy("исправление", move |app| app.fix(asking, fix));
        }
        Kind::Places { .. }
        | Kind::Fixes(..)
        | Kind::Acts { .. }
        | Kind::Asked(_)
        | Kind::Completion(_) => {}
    }
}

/// Вопрос серверу о дополнении снят.
fn cancel_completion(fx: &mut Fx<Popup>) {
    // мост: Т9б
    fx.legacy("отмена дополнения", |app| {
        let complete = |asked: &_| {
            matches!(
                asked,
                crate::lsp::language_servers::PendingRequest::Complete(..)
            )
        };
        app.parts.lsp.cancel(complete);
    });
}

/// Строка меню действия `act`: подпись и клавиша действия раскладки, которое оно повторяет;
/// `on` - переключатель включён.
fn item(act: Act, on: bool, cx: &Cx) -> Item {
    let (text, key) = match act {
        Act::ViewWrap if on => (t(Text::NoWrapLines), act),
        Act::ViewWrap => (t(Text::WrapLines), act),
        Act::GitBlame => ("Git Blame", act),
        Act::EditCut => (t(Text::Cut), act),
        Act::EditCopy => (t(Text::Copy), act),
        Act::EditPaste => (t(Text::Paste), act),
        Act::DocsRaw => (t(Text::DocsAsText), act),
        Act::DocsRendered => (t(Text::DocsRendered), act),
        Act::CaretSelectNext => (t(Text::SelectNextOccurrence), act),
        Act::CaretSelectEvery => (t(Text::SelectEveryOccurrence), act),
        Act::CaretSingle => (t(Text::SingleCaret), Act::CommonCancel),
        Act::ListOpenAside => (t(Text::OpenInOtherPane), act),
        Act::TreeNewFile => (t(Text::NewFile), act),
        Act::TreeNewFolder => (t(Text::NewFolder), act),
        Act::TreeRename => (t(Text::Rename), act),
        Act::TreeDelete => (t(Text::Delete), act),
        Act::PathCopy => (t(Text::CopyPath), act),
        Act::PathCopyFromRoot => (t(Text::CopyPathFromRoot), act),
        Act::PathCopyName => (t(Text::CopyName), act),
        _ => (act.name(), act),
    };

    Item::plain(text, cx.measure.key(key))
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chrome::popup::{Popup, msg::PopupMsg};
    use crate::editor::texts::msg::TextsMsg;
    use crate::guard::msg::GuardMsg;

    /// Правая кнопка в показанном тексте.
    fn menu(h: &mut Harness) {
        let at = (10.0, 10.0);
        let (pointed, docs) = (None, None);
        h.send(Part::Mouse, TextsMsg::ContextMenu { at, pointed, docs });
    }

    /// Пункт меню действий делает то же, что его сочетание.
    #[test]
    fn action_row_and_its_keys_do_the_same() {
        let every = |menu: bool| {
            let (mut app, _events) = crate::app::tests::with_tab("a.txt", "ab ab ab\n");
            crate::app::tests::press(&mut app, "Shift+Right");
            crate::app::tests::press(&mut app, "Shift+Right");
            match menu {
                true => {
                    let text = (crate::paint::Zone::Pane, crate::paint::Target::Text);
                    crate::app::tests::right_click(&mut app, text.0, text.1);
                    // Git Blame, вырезать, копировать, вставить, следующее, все вхождения.
                    crate::app::tests::choose_row(&mut app, Some(5));
                }
                false => crate::app::tests::press(&mut app, "Ctrl+Alt+Shift+J"),
            }
            app.observed()
        };
        let chosen = every(true);
        assert_eq!(chosen, every(false));
        let carets = chosen.iter().find(|(name, _)| *name == "курсоры");
        assert_eq!(carets.map(|(_, carets)| carets.split(' ').count()), Some(3));
    }

    /// Второе окошко снимает первое: первому спросившему - `Dismissed` (иначе его билет
    /// повис бы - ошибка обвязки); Esc - отмена второго.
    #[test]
    fn second_question_dismisses_the_first() {
        let steps = |h: &mut Harness| {
            let (a, b) = (h.path("a.txt"), h.path("b.txt"));
            let ask = |path| GuardMsg::Unsaved { paths: vec![path] };
            h.send(Part::Texts, ask(a));
            h.send(Part::Texts, ask(b.clone()));
            let rows = &h.view::<Popup>().modal().expect("окошко").rows;
            assert_eq!(rows[0].0, b.to_string_lossy());
            h.key("Esc");
        };
        let scene = |s: Scene| s.project(&[("a.txt", "а"), ("b.txt", "б")]);
        let h = scenario!(Popup, scene: scene, steps: steps);
        assert!(h.view::<Popup>().modal().is_none());
    }

    /// Окошко нехватки во время вопроса о правках не теряет вопрос: оно ждёт ответа на открытое
    /// (спросивший другой), "Отмена" вопроса о правках - и показано окошко нехватки.
    #[test]
    fn need_question_during_the_unsaved_question_does_not_lose_it() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+W");
            let path = h.path("b.ts");
            let how = crate::editor::texts::msg::How::default();
            h.send(
                Part::Files,
                TextsMsg::Open {
                    path,
                    at: None,
                    how,
                },
            );
            h.run(Part::Texts, "открытие файла");
            let rows = &h.view::<Popup>().modal().expect("вопрос о правках").rows;
            assert_eq!(rows.len(), 1);
            h.key("Esc");
        };
        let scene = |s: Scene| {
            (s.project(&[("a.txt", "а"), ("b.ts", "let b = 1;\n")])
                .open("a.txt"))
            .tools(&["node", "npm"])
            .edited("a.txt", "аа")
        };
        let h = scenario!(Popup, scene: scene, steps: steps);
        let modal = h.view::<Popup>().modal().expect("окошко нехватки");
        assert!(modal.rows.is_empty());
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 2);
        h.copies_agree();
    }

    /// Окошко тянут за шапку, двойное нажатие возвращает его посреди окна.
    #[test]
    fn head_drag_moves_the_dialog_and_double_press_brings_it_back() {
        let steps = |h: &mut Harness| {
            h.send(Part::Mouse, PopupMsg::HeadPress { at: (100.0, 50.0) });
            h.send(Part::Mouse, PopupMsg::HeadPull { at: (130.0, 40.0) });
            h.send(Part::Mouse, PopupMsg::HeadPull { at: (160.0, 45.0) });
            assert_eq!(h.view::<Popup>().dialog_shift(), (60.0, -5.0));
            h.send(Part::Mouse, PopupMsg::Release);
            assert!(!h.view::<Popup>().moving());
            h.send(Part::Mouse, PopupMsg::HeadPull { at: (400.0, 400.0) });
            assert_eq!(h.view::<Popup>().dialog_shift(), (60.0, -5.0));
            h.send(Part::Mouse, PopupMsg::HeadPress { at: (100.0, 50.0) });
            h.send(Part::Mouse, PopupMsg::Release);
            h.send(Part::Mouse, PopupMsg::HeadPress { at: (100.0, 50.0) });
            assert_eq!(h.view::<Popup>().dialog_shift(), (0.0, 0.0));
        };
        scenario!(Popup, scene: |s: Scene| s, steps: steps);
    }

    #[test]
    fn reset_after_panic_popup_drops_the_menu_and_the_next_one_opens() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Popup, Step::Msg("Offer"));
            menu(h);
            menu(h);
        };
        let scene = |s: Scene| s.project(&[("a.txt", "а")]).open("a.txt");
        let h = scenario!(Popup, scene: scene, steps: fall);
        assert!(h.view::<Popup>().menu().is_some());
        h.copies_agree();
    }
}
