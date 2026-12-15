//! Строки сочетаний окна: с Ctrl и Alt+1 над слоями, которые держат клавиши, и под текстом.

use pepe_ui::keys::{Act, Context, Mods};

use super::super::{Keymap, chord, found, msg::Press};
use crate::app::{Cx, Fx, Layer, Layers};
use crate::{
    chrome::setup::msg::SetupMsg,
    config::msg::ConfigMsg,
    editor::panes::msg::{Closing, PanesMsg, Pick},
    guard::msg::GuardMsg,
    search::msg::{SearchKind, SearchMsg},
    search::prompt::msg::PromptKind,
    session::msg::SessionMsg,
    vcs::msg::VcsMsg,
    viewers::msg::ViewersMsg,
};
use pepe_lib::editor::tabs::{CloseAction, PathForm};

impl super::GlobalRows for Keymap {
    fn windowed(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
        let act = found(press, Context::Global, false, cx);
        let silent = layers.has(Layer::Setup)
            && matches!(
                act,
                Some(Act::TabsClose | Act::FindInFile | Act::ReplaceInFile)
            );
        match act {
            Some(_) if silent => true,
            // Сочетание окна с Ctrl (не Alt+Shift+стрелка вкладки) или Alt+1.
            Some(act) if press.held(Mods::CTRL) && chord(act, cx) || act == Act::PanelFiles => {
                let press = Press {
                    act: Some(act),
                    ..press.clone()
                };
                self.global(&press, layers, fx)
            }
            _ => false,
        }
    }

    fn global(&self, press: &Press, layers: Layers, fx: &mut Fx<Keymap>) -> bool {
        let (repeat, shift) = (press.repeat, press.held(Mods::SHIFT));
        match press.act {
            Some(Act::ProjectOpen) if !repeat => choose(fx),
            Some(Act::ViewPreview) => toggle_preview(fx),
            // Удержание клавиши не ставит запись в очередь повторно.
            Some(Act::FileSave) if !repeat => save(fx),
            Some(Act::TabsClose) if !repeat => close(Closing::Active, fx),
            Some(Act::TabsClosePane) if !repeat => close(Closing::Pane, fx),
            Some(Act::GitBlame) => blame(fx),
            Some(Act::GitBranches) => vcs_prompt(PromptKind::Branch, fx),
            Some(Act::GitCheckout) => vcs_prompt(PromptKind::Checkout, fx),
            Some(Act::GitReview) => vcs_prompt(PromptKind::Review, fx),
            Some(Act::CodeSizeReset) if !shift => code_size(fx),
            Some(Act::FindInFile) => find(SearchKind::Find, false, fx),
            Some(Act::ReplaceInFile) => find(SearchKind::Find, true, fx),
            Some(Act::FindProject) => find(SearchKind::Grep, false, fx),
            Some(Act::FindFile) => find(SearchKind::File, false, fx),
            Some(Act::ReplaceProject) => find(SearchKind::Grep, true, fx),
            Some(Act::PaneLeft | Act::PaneRight) if shift => false,
            Some(Act::PaneLeft) => switch(Pick::Pane(Some(false)), layers, fx),
            Some(Act::PaneRight) => switch(Pick::Pane(Some(true)), layers, fx),
            Some(Act::TabsNext) => switch(Pick::Cycle(1), layers, fx),
            Some(Act::TabsPrev) => switch(Pick::Cycle(-1), layers, fx),
            // Показанная с клавишами - в другую панель.
            Some(act @ (Act::TabsToLeftPane | Act::TabsToRightPane)) => {
                let to = Some(act == Act::TabsToRightPane);
                fx.to(PanesMsg::MoveTab { path: None, to });
                true
            }
            Some(Act::TabsCloseOthers) if !repeat => close(Closing::Shown(CloseAction::Others), fx),
            Some(Act::TabsCloseRight) if !repeat => close(Closing::Shown(CloseAction::Right), fx),
            Some(Act::ProjectOpen | Act::TabsClose | Act::TabsClosePane | Act::FileSave) => true,
            Some(Act::TabsCloseOthers | Act::TabsCloseRight) => true,
            Some(act @ (Act::SettingsOpen | Act::SettingsConnections)) => setup(act, fx),
            Some(Act::PanelFiles) => panel_files(fx),
            Some(Act::PathCopy) => copy_path(PathForm::Full, fx),
            Some(Act::PathCopyFromRoot) => copy_path(PathForm::FromRoot, fx),
            Some(Act::PathCopyName) => copy_path(PathForm::Name, fx),
            _ => false,
        }
    }
}

/// Alt+1: показать панель файлов, отдать ей клавиши или спрятать - решает `Panes` (C29 шаг 13а).
fn panel_files(fx: &mut Fx<Keymap>) -> bool {
    fx.to(PanesMsg::PanelFiles);

    true
}

/// Ctrl+, и Ctrl+Shift+, - экран настроек открыть или закрыть.
fn setup(act: Act, fx: &mut Fx<Keymap>) -> bool {
    let connections = act == Act::SettingsConnections;
    fx.to(SetupMsg::Toggle { connections });

    true
}

fn close(closing: Closing, fx: &mut Fx<Keymap>) -> bool {
    fx.to(PanesMsg::Close(closing));

    true
}

/// Показать вкладку `pick`; уход с прежней - в историю, кроме шагов поисков (`layers`).
fn switch(pick: Pick, layers: Layers, fx: &mut Fx<Keymap>) -> bool {
    let record = !layers.has(Layer::Search) && !layers.has(Layer::Peek);
    fx.to(PanesMsg::Switch { pick, record });

    true
}

fn blame(fx: &mut Fx<Keymap>) -> bool {
    fx.to(VcsMsg::ToggleBlame);

    true
}

fn vcs_prompt(kind: PromptKind, fx: &mut Fx<Keymap>) -> bool {
    fx.to(VcsMsg::Prompt(kind));

    true
}

fn save(fx: &mut Fx<Keymap>) -> bool {
    fx.to(GuardMsg::Save(None));

    true
}

fn choose(fx: &mut Fx<Keymap>) -> bool {
    fx.to(SessionMsg::Choose);

    true
}

fn find(kind: SearchKind, replace: bool, fx: &mut Fx<Keymap>) -> bool {
    fx.to(SearchMsg::Open { kind, replace });

    true
}

fn code_size(fx: &mut Fx<Keymap>) -> bool {
    fx.to(ConfigMsg::CodeSize { step: None });

    true
}

fn copy_path(form: PathForm, fx: &mut Fx<Keymap>) -> bool {
    fx.to(PanesMsg::CopyPath(form));

    true
}

fn toggle_preview(fx: &mut Fx<Keymap>) -> bool {
    fx.to(ViewersMsg::TogglePreview);

    true
}
