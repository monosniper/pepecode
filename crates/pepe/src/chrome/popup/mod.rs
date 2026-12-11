//! Всплывающий список (служба `Popup`): меню действий и меню с данными, места, дополнение,
//! кодировки, исправления; открыт один, новый снимает прежний. Окошки - у `Chrome` до Т19б.

pub(crate) mod msg;
mod view;

use pepe_ui::keys::Act;

use crate::app::{Component, Cx, Fact, Fx, Layer, Layers, Part};
use crate::chrome::menu::{Kind, Menu, keys::MenuStep};
use crate::keymap::msg::KeymapMsg;
use crate::paint;
use crate::text::{Text, t};
use msg::{Item, MenuKey, PopupAnswer, PopupMsg};

/// Всплывающий список и что о нём помнится до закрытия редактора.
#[derive(Debug, Default)]
pub(crate) struct Popup {
    pub(super) menu: Option<Menu>,
    /// Номер открытого списка: у каждого нового - следующий.
    opened: u64,
    /// Скрытые виды мест списка использований.
    pub(super) usages_hidden: u8,
}

impl Component for Popup {
    const PART: Part = Part::Popup;
    type Msg = PopupMsg;
    type Answer = PopupAnswer;

    fn handle(&mut self, msg: PopupMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            PopupMsg::Show { menu, items, asker } => {
                self.open(Menu::shown(menu, items, Kind::Asked(asker)), fx);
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
        }
    }

    /// Меню сброшенного спросившего снимается без ответа.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        if let Fact::Reset(part) = fact
            && matches!(&self.menu, Some(Menu { kind: Kind::Asked(asker), .. }) if asker.is_from(*part))
        {
            self.menu = None;
            fx.redraw();
        }
    }

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: std::time::Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    fn layers(&self) -> Layers {
        match &self.menu {
            Some(menu) if menu.completing() => Layers::default().with(Layer::Completion),
            Some(_) => Layers::default().with(Layer::Menu),
            None => Layers::default(),
        }
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    /// Список закрывается; скрытые виды мест остаются.
    fn reset_after_panic(&mut self) {
        self.menu = None;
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

/// Выбрана строка `item` списка старого пути: место, кодировка, исправление.
fn old_list(kind: Kind, item: usize, aside: bool, fx: &mut Fx<Popup>) {
    match kind {
        Kind::Places { mut places, .. } if item < places.len() => {
            let (path, place) = places.swap_remove(item);
            // мост: Т8
            fx.legacy("место списка", move |app| {
                app.open_place(path, place, aside)
            });
        }
        kind @ (Kind::Encoding(_) | Kind::Encodings { .. }) => {
            // мост: Т4а
            fx.legacy("кодировка", move |app| match kind {
                Kind::Encoding(path) => app.encodings_menu(path, item == 0),
                Kind::Encodings { path, reread, list } => match (list.get(item), reread) {
                    (Some(&encoding), true) => app.reread_in(path, encoding),
                    (Some(&encoding), false) => app.save_in(path, encoding),
                    (None, _) => {}
                },
                _ => {}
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
    use crate::chrome::popup::Popup;
    use crate::editor::texts::msg::TextsMsg;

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
