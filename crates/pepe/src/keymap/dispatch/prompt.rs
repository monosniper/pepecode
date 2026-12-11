//! Строки слоя `Prompt`: клавиши строки ввода.

use super::super::{Keymap, PromptLayer, msg::Press, prompt_layer, typed};
use super::{dismiss, jump};
use crate::app::{Cx, Fx, Layers};
use crate::{paint::SearchToggle, search::msg::SearchMsg, search::prompt::msg::PromptMsg};

impl super::PromptRows for Keymap {
    fn prompt(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
        match prompt_layer(press, layers, cx) {
            PromptLayer::Dismiss => dismiss(fx),
            PromptLayer::ToggleReplace => toggle_replace(fx),
            PromptLayer::Switch(switch) => search_switch(switch, fx),
            PromptLayer::Jump(step) => jump(step, fx),
            PromptLayer::Pass => false,
            PromptLayer::Key => prompt_key(press, fx),
        }
    }
}

fn prompt_key(press: &Press, fx: &mut Fx<Keymap>) -> bool {
    fx.to(PromptMsg::Key(typed(press)));

    true
}

fn toggle_replace(fx: &mut Fx<Keymap>) -> bool {
    fx.to(PromptMsg::ToggleReplace);

    true
}

fn search_switch(switch: SearchToggle, fx: &mut Fx<Keymap>) -> bool {
    fx.to(SearchMsg::Switch(switch));

    true
}
