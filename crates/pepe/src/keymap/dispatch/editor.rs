//! Строки показанного текста - низ стека слоёв.

use pepe_core::{Command, Motion};
use pepe_ui::keys::{Act, Mods};

use super::super::{Keymap, PEEK, edit, msg::Press};
use super::{GlobalRows, apply, jump, line};
use crate::app::{Cx, Fx, Layer, Layers};
use crate::{
    editor::texts::msg::{Exchange, On, ScrollAfter, TextsMsg},
    history::msg::HistoryMsg,
    lang::diag::msg::DiagMsg,
    lang::hints::msg::HintsMsg,
    lang::nav::msg::NavMsg,
    lsp::language_servers::Places,
    vcs::msg::VcsMsg,
};
use pepe_lib::lsp::Call;

impl super::EditorRows for Keymap {
    fn editor(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
        if self.global(press, layers, fx) {
            return true;
        }
        let (ctrl, shift) = (press.held(Mods::CTRL), press.held(Mods::SHIFT));
        let command = match press.act {
            Some(Act::ViewWrap) if ctrl || shift => return true,
            Some(Act::ViewWrap) => {
                fx.to(TextsMsg::Wrap);
                return true;
            }
            Some(Act::EditCopy) => return exchange(Exchange::Copy, fx),
            Some(Act::EditCut) => return exchange(Exchange::Cut, fx),
            Some(Act::EditPaste) => return exchange(Exchange::Paste, fx),
            Some(Act::FindNext) => return jump(1, fx),
            Some(Act::FindPrev) => return jump(-1, fx),
            Some(Act::CodeNextChange) => return change(1, fx),
            Some(Act::CodePrevChange) => return change(-1, fx),
            Some(Act::CodeSignature) => return signature(fx),
            // Удержание клавиши перехода его не повторяет.
            Some(Act::CodeDefinition | Act::CodeImplementation | Act::CodeUsages)
                if press.repeat =>
            {
                return true;
            }
            Some(Act::CodeDefinition) => return follow(fx),
            Some(Act::CodeImplementation) => return define(Places::Implementation, fx),
            Some(Act::CodeUsages) => return define(Places::References, fx),
            Some(Act::CodeFixes) => return fixes(fx),
            Some(Act::NavBack) => return walk(true, fx),
            Some(Act::NavForward) => return walk(false, fx),
            Some(Act::DocsRaw) => return docs(true, fx),
            Some(Act::DocsRendered) => return docs(false, fx),
            Some(act) if layers.has(Layer::Peek) && PEEK.contains(&act) => return line(press, fx),
            Some(
                act @ (Act::CaretPageUp
                | Act::CaretPageDown
                | Act::CaretPageUpSelect
                | Act::CaretPageDownSelect),
            ) => {
                return page(act, cx, fx);
            }
            Some(act) => match edit(act, ctrl) {
                Some(command) => command,
                None => return true,
            },
            None => match press.typed() {
                Some(text) => Command::Type(text.into()),
                None => return true,
            },
        };
        let scroll = match command {
            Command::SelectAll => ScrollAfter::Stay,
            _ => ScrollAfter::Reveal,
        };
        let on = match layers.has(Layer::Peek) {
            true => On::Peek,
            false => On::Shown,
        };

        apply(on, command, scroll, fx)
    }
}

fn signature(fx: &mut Fx<Keymap>) -> bool {
    fx.to(HintsMsg::Signature(Call::Invoked));

    true
}

/// Ctrl+B: ссылка под курсором, пространство имён PHP или определение.
fn follow(fx: &mut Fx<Keymap>) -> bool {
    fx.to(NavMsg::FollowLink);

    true
}

/// Alt+B, Alt+F7: реализации и использования того, что под курсором.
fn define(method: Places, fx: &mut Fx<Keymap>) -> bool {
    fx.to(NavMsg::Define {
        method,
        at: None,
        from: None,
    });

    true
}

fn fixes(fx: &mut Fx<Keymap>) -> bool {
    fx.to(DiagMsg::OfferFixes);

    true
}

fn docs(raw: bool, fx: &mut Fx<Keymap>) -> bool {
    fx.to(HintsMsg::Docs { raw });

    true
}

fn exchange(exchange: Exchange, fx: &mut Fx<Keymap>) -> bool {
    fx.to(TextsMsg::Exchange(exchange));

    true
}

fn change(step: isize, fx: &mut Fx<Keymap>) -> bool {
    fx.to(VcsMsg::JumpToChange(step));

    true
}

/// Шаг по истории переходов назад (`backward`) или вперёд.
fn walk(backward: bool, fx: &mut Fx<Keymap>) -> bool {
    fx.to(HistoryMsg::Step { backward });

    true
}

/// Страница вверх или вниз: курсор и область просмотра вместе; без окна - ничего.
fn page(act: Act, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
    if cx.screen.width == 0 {
        return true;
    }
    let rows = crate::paint::page(cx.geometry.pane.0.height, cx.geometry.scale as f32);
    let sign = match act {
        Act::CaretPageUp | Act::CaretPageUpSelect => -1,
        _ => 1,
    };
    let lines = sign * rows as isize;
    let select = matches!(act, Act::CaretPageUpSelect | Act::CaretPageDownSelect);
    let command = Command::Move {
        motion: Motion::Lines(lines),
        select,
    };

    apply(On::Shown, command, ScrollAfter::Glide(lines as f64), fx)
}
