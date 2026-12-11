//! Меню вкладки по правой кнопке: закрыть, перенести в соседнюю панель, копировать путь.

use crate::app::ask::Ticket;
use crate::app::{Answer, Cx, Fx};
use crate::chrome::menu::actions::TabAction;
use crate::chrome::popup::{
    Popup,
    msg::{Item, MenuView, PopupAnswer, PopupMsg},
};
use crate::editor::panes::{
    Panes,
    msg::{Closing, Keys},
    sides::Sides,
};
use crate::editor::texts::msg::TextsMsg;

impl Panes {
    /// Правая кнопка на вкладке `index` у точки окна `at`: меню вкладки.
    pub(super) fn tab_menu(&mut self, index: usize, at: (f64, f64), cx: &Cx, fx: &mut Fx<Self>) {
        let Some(path) = self.tabs.get(index).cloned() else {
            return;
        };
        let right = self.sides.right(index);
        let items = (TabAction::ALL.iter())
            .map(|action| {
                let (label, act) = action.label(right);
                Item::plain(label, cx.measure.key(act))
            })
            .collect();
        let (ticket, asker) = fx.ask::<Popup>();
        self.asked.wait(ticket, path);
        fx.to(PopupMsg::Show {
            menu: MenuView::window(at),
            items,
            asker,
        });
    }

    /// Ответ меню вкладки: выбранный пункт - о вкладке, если она ещё открыта.
    pub(super) fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let Answer::Popup(answer) = answer else {
            return;
        };
        let item = match *answer {
            PopupAnswer::Chosen { item, .. } => item,
            PopupAnswer::Forget(_) | PopupAnswer::Filter(_) => {
                self.asked.get(ticket);
                return;
            }
            PopupAnswer::Pressed { .. } | PopupAnswer::Dismissed => {
                self.asked.take(ticket);
                return;
            }
        };
        let Some(path) = self.asked.take(ticket) else {
            return;
        };
        let (Some(index), Some(&action)) = (self.index_of(&path), TabAction::ALL.get(item)) else {
            return;
        };
        match action {
            TabAction::Carry => {
                let carry = |sides: &mut Sides, tabs: &mut Vec<_>, active: &mut usize| {
                    sides.move_to_other_pane(tabs, active, index, None)
                };
                if self.rearrange(carry, fx) {
                    self.focus(Keys::Editor, fx);
                }
            }
            TabAction::Path(form) => {
                // мост: Т18б
                fx.legacy("копия пути вкладки", move |app| {
                    app.copy_paths(&[path], form)
                });
            }
            // Вкладки закрываются в панели той, что под меню.
            action => {
                let Some(action) = action.close() else {
                    return;
                };
                let paths = self.closing(Closing::Menu { path, action });
                if !paths.is_empty() {
                    fx.to(TextsMsg::Close { paths });
                }
            }
        }
    }
}
