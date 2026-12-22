//! Ввод меню: итог шага меню, выбор строки, клавиши и указатель над меню.

use super::*;

/// Меню.
impl Popup {
    /// Что меню просит сделать после ввода.
    fn apply_menu_outcome(&mut self, step: Option<menu::MenuOutcome>, cx: &mut Cx<Self>) {
        let responder = self.menu.get(&()).map(|menu| &menu.purpose);
        match step {
            None | Some(menu::MenuOutcome::Nothing) => {}
            Some(menu::MenuOutcome::Close) => self.close(cx),
            Some(menu::MenuOutcome::Choose { item, aside }) => self.choose(item, aside, cx),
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

    /// Выбрана строка `item`: меню закрыто, действие - его области, с данными - ответ.
    fn choose(&mut self, item: usize, in_other_pane: bool, cx: &mut Cx<Self>) {
        let off = cx
            .read::<OpenMenu>(&())
            .is_some_and(|view| view.is_disabled(item));
        let Some(menu) = self.menu.remove(&(), cx) else {
            return;
        };
        match menu.purpose {
            MenuPurpose::Acts { acts, area: at } => match !off {
                true => cx.act(Action::Key(acts[item]), HitSpot::Row(item), at),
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

    pub(super) fn menu_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let shift = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|mods| mods.has(Mods::SHIFT));
        let (line, now) = (cx.style().line(), cx.now);
        let Some(menu) = self.menu.get_mut(&(), cx) else {
            return;
        };
        let step = match input {
            Input::Action(act, _) => menu.act(act, shift, now),
            Input::Text(text) => menu.typed(&text),
            Input::UnhandledKey { .. } => menu.unhandled_key(),
            Input::Close => menu::MenuOutcome::Close,
            Input::Wheel { delta, phase, .. } => {
                menu.wheel((delta, phase), line, now);

                menu::MenuOutcome::Nothing
            }
            Input::Pointer {
                button: Button::Left,
                spot,
                ..
            } => match spot {
                HitSpot::Row(row) => menu.item(row).map_or(menu::MenuOutcome::Nothing, |item| {
                    menu::MenuOutcome::Choose { item, aside: shift }
                }),
                HitSpot::RemoveRow(row) => menu
                    .item(row)
                    .map_or(menu::MenuOutcome::Nothing, menu::MenuOutcome::RemoveItem),
                HitSpot::UsageFilter(bit) => menu.filter(bit),
                _ => menu::MenuOutcome::Nothing,
            },
            _ => menu::MenuOutcome::Nothing,
        };
        self.apply_menu_outcome(Some(step), cx);
    }

    /// Список с нарисованным верхом в `now` и его место в `rect` окна.
    pub(super) fn with_menu_layout<R>(
        &self,
        (rect, now): (Rect, Instant),
        (style, views): (&UiStyle, &ViewReader),
        using: impl FnOnce(&pepe_ui::draw::parts::PopupView, PopupLayout, PixelRect) -> R,
    ) -> Option<R> {
        let (menu, view) = (self.menu.get(&())?, views.read::<OpenMenu>(&())?);

        lay_list(
            (&menu.anchor, view),
            (rect, menu.drawn(now)),
            (style, views),
            using,
        )
    }
}
