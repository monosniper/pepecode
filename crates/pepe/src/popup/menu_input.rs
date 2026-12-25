//! Ввод меню: клавиши, указатель и выбор строки.

use super::*;
use crate::exec::input::TextInput;

impl Popup {
    /// Делает то, что меню просит после ввода.
    fn apply_menu_outcome(&mut self, outcome: Option<menu::MenuOutcome>, cx: &mut Cx<Self>) {
        let responder = self.menu.get(&()).map(|menu| &menu.purpose);
        match outcome {
            None | Some(menu::MenuOutcome::Nothing) => {}
            Some(menu::MenuOutcome::Close) => self.close(cx),
            Some(menu::MenuOutcome::Choose {
                item,
                in_other_pane,
            }) => self.choose(item, in_other_pane, cx),
            Some(menu::MenuOutcome::RemoveItem(item)) => {
                if let Some(MenuPurpose::Answer(responder)) = responder {
                    cx.answer_partially(responder, PopupAnswer::RemoveItem(item));
                }
            }
            Some(menu::MenuOutcome::Filter(bit)) => {
                if let Some(MenuPurpose::Answer(responder)) = responder {
                    cx.answer_partially(responder, PopupAnswer::Filter(bit));
                }
            }
        }
    }

    /// Закрывает меню и выполняет выбранную строку `item`: её действие уходит области меню, а меню
    /// с данными отвечает спросившему.
    fn choose(&mut self, item: usize, in_other_pane: bool, cx: &mut Cx<Self>) {
        let is_disabled = cx
            .read::<OpenMenu>(&())
            .is_some_and(|view| view.is_disabled(item));
        let Some(menu) = self.menu.remove(&(), cx) else {
            return;
        };
        match menu.purpose {
            MenuPurpose::Actions { actions, area } => match !is_disabled {
                true => cx.act(Action::Key(actions[item]), HitSpot::Row(item), area),
                false => cx.refuse(UiText::NotNow),
            },
            MenuPurpose::Answer(responder) => {
                cx.answer(
                    responder,
                    Reply::Answered(PopupAnswer::Item {
                        item,
                        in_other_pane,
                    }),
                );
            }
        }
    }

    /// Сколько строк открытого меню видно сразу; без меню - ноль.
    pub(super) fn menu_page(&self, cx: &Cx<Self>) -> usize {
        self.menu.get(&()).map_or(0, |menu| menu.page(&cx.views()))
    }

    pub(super) fn menu_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let is_shift_held = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|mods| mods.has(Mods::SHIFT));
        let (line, now) = (cx.style().line(), cx.now);
        let page = self.menu_page(cx);
        let Some(menu) = self.menu.get_mut(&(), cx) else {
            return;
        };
        let outcome = match input {
            Input::Action(action, _) => menu.act(action, is_shift_held, (page, now)),
            Input::Text(TextInput::Typed(text) | TextInput::Composed(text)) => {
                menu.type_text(&text)
            }
            Input::Text(TextInput::Preedit(preedit)) => menu.compose(preedit.text),
            Input::UnhandledKey { .. } => menu.unhandled_key(),
            Input::Close => menu::MenuOutcome::Close,
            Input::Wheel { delta, phase, .. } => {
                menu.wheel((delta, phase), line, (page, now));

                menu::MenuOutcome::Nothing
            }
            Input::Pointer {
                button: Button::Left,
                spot,
                ..
            } => match spot {
                HitSpot::Row(row) => menu.item(row).map_or(menu::MenuOutcome::Nothing, |item| {
                    menu::MenuOutcome::Choose {
                        item,
                        in_other_pane: is_shift_held,
                    }
                }),
                HitSpot::RemoveRow(row) => menu
                    .item(row)
                    .map_or(menu::MenuOutcome::Nothing, menu::MenuOutcome::RemoveItem),
                HitSpot::UsageFilter(bit) => menu.filter(bit),
                _ => menu::MenuOutcome::Nothing,
            },
            _ => menu::MenuOutcome::Nothing,
        };
        self.apply_menu_outcome(Some(outcome), cx);
    }

    /// Раскладывает меню на его месте `rect` в окне так, как оно нарисовано в `now`, и передаёт
    /// раскладку в `callback`.
    pub(super) fn with_menu_layout<R>(
        &self,
        (rect, now): (Rect, Instant),
        (style, views): (&UiStyle, &ViewReader),
        callback: impl FnOnce(&pepe_ui::draw::parts::PopupView, PopupLayout, PixelRect) -> R,
    ) -> Option<R> {
        let (menu, view) = (self.menu.get(&())?, views.read::<OpenMenu>(&())?);

        lay_list(
            (&menu.anchor, view),
            (rect, menu.drawn_top(now)),
            (style, views),
            callback,
        )
    }
}
