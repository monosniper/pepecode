//! Строки слоёв экранов поверх текста: настройки, стартовый, открытие, дерево, просмотр.

use pepe_ui::keys::{Act, Context, KeyName, Mods};

use super::super::{EDITS, Keymap, VIEWER, found, listed, msg::Press, old};
use super::{hit, notice};
use crate::app::{Cx, Fx, Layer, Layers};
use crate::{
    chrome::setup::msg::SetupMsg,
    editor::panes::msg::{Keys, PanesMsg},
    editor::texts::msg::{Exchange, TextsMsg},
    files::msg::FilesMsg,
    text::Text,
    viewers::msg::ViewersMsg,
};

/// Правка в дереве: при списке найденного и вырезание с Shift - отказ.
const FILE_EDITS: [Act; 6] = [
    Act::EditSelectAll,
    Act::EditCopy,
    Act::EditCut,
    Act::EditPaste,
    Act::EditUndo,
    Act::EditRedo,
];

/// Действия дерева (`TreeAct`, C29 шаг 12): шаг по строкам, раскрытие, открытие, действия с
/// файлами и путями.
const TREE: [Act; 24] = [
    Act::ListUp,
    Act::ListDown,
    Act::ListPageUp,
    Act::ListPageDown,
    Act::ListFirst,
    Act::ListLast,
    Act::ListAccept,
    Act::ListExtendUp,
    Act::ListExtendDown,
    Act::TreeCollapse,
    Act::TreeExpand,
    Act::ListOpenAside,
    Act::TreeNewFile,
    Act::TreeNewFolder,
    Act::TreeRename,
    Act::TreeDelete,
    Act::EditCut,
    Act::EditCopy,
    Act::EditPaste,
    Act::EditUndo,
    Act::EditRedo,
    Act::PathCopy,
    Act::PathCopyFromRoot,
    Act::PathCopyName,
];

fn tree_step(act: Act, fx: &mut Fx<Keymap>) -> bool {
    fx.to(FilesMsg::Step(act));

    true
}

fn mark_all(fx: &mut Fx<Keymap>) -> bool {
    fx.to(FilesMsg::MarkAll);

    true
}

/// Esc в дереве: клавиши редактору.
fn leave_tree(fx: &mut Fx<Keymap>) -> bool {
    fx.to(PanesMsg::Focus(Keys::Editor));

    true
}

fn copy_text(fx: &mut Fx<Keymap>) -> bool {
    fx.to(TextsMsg::Exchange(Exchange::Copy));

    true
}

impl super::ScreenRows for Keymap {
    /// Действие - экрану настроек; нажатие, которое не взяла вкладка "Клавиши", - ничьё.
    fn setup(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
        // Переход и копирование - о тексте под экраном настроек.
        const SILENT: [Act; 3] = [Act::CodeDefinition, Act::CodeImplementation, Act::EditCopy];
        match press.act {
            Some(_) if layers.has(Layer::Keys) || layers.has(Layer::KeysRecording) => {}
            Some(_) => fx.to(SetupMsg::Key(press.clone())),
            None => return under(press, Text::EditInSettings, &SILENT, cx, fx).unwrap_or(true),
        }

        true
    }

    fn welcome(&self, press: &Press, below: Layers, fx: &mut Fx<Keymap>) -> bool {
        if press.act.is_some() {
            old(Some(Layer::Welcome), press, below, fx);
        }

        true
    }

    fn opening(&self, press: &Press, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
        const SILENT: [Act; 2] = [Act::CodeDefinition, Act::CodeImplementation];
        match under(press, Text::EditWhileOpening, &SILENT, cx, fx) {
            Some(taken) => taken,
            None => notice(Text::EditWhileOpening, fx),
        }
    }

    fn tree(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
        let (listing, shift) = (layers.has(Layer::PromptList), press.held(Mods::SHIFT));
        match press.act {
            Some(act) if listing && listed(act) => hit(act, fx),
            // Копия с Shift и при списке найденного - о тексте вкладки, как без панели.
            Some(Act::EditCopy) if shift || listing => copy_text(fx),
            Some(act) if FILE_EDITS.contains(&act) && (listing || shift && act == Act::EditCut) => {
                notice(Text::EditInFiles, fx)
            }
            Some(Act::EditSelectAll) => mark_all(fx),
            Some(Act::CommonCancel) if !listing => leave_tree(fx),
            // Удержание Delete не считается вторым нажатием.
            Some(Act::TreeDelete) if press.repeat => true,
            Some(act) if !listing && TREE.contains(&act) => tree_step(act, fx),
            Some(_) => true,
            None => under(press, Text::EditInFiles, &[], cx, fx).unwrap_or(true),
        }
    }

    fn viewer(&self, press: &Press, fx: &mut Fx<Keymap>) -> bool {
        let shifted = press.is(Act::ViewZoomToggle) && press.held(Mods::SHIFT);
        let act = press.act.filter(|act| VIEWER.contains(act) && !shifted);
        if let Some(act) = act.filter(|act| !(press.repeat && *act == Act::ArchiveUnpack)) {
            fx.to(ViewersMsg::Act(act));
        }

        act.is_some()
    }

    fn copy_preview(&self, fx: &mut Fx<Keymap>) -> bool {
        fx.to(ViewersMsg::Copy);

        true
    }
}

/// Текст под слоем с клавишами: правка - отказ `refusal`, `silent` - ничего, остальное - дальше.
/// `Some(true)` - взято, `Some(false)` - дальше, `None` - решает слой.
fn under(
    press: &Press,
    refusal: Text,
    silent: &[Act],
    cx: &Cx,
    fx: &mut Fx<Keymap>,
) -> Option<bool> {
    let act = found(press, Context::Editor, false, cx);
    let (ctrl, shift) = (press.held(Mods::CTRL), press.held(Mods::SHIFT));
    let letter = (press.stroke).is_some_and(|stroke| matches!(stroke.key, KeyName::Letter(_)));
    match act {
        Some(act) if EDITS.contains(&act) => Some(notice(refusal, fx)),
        Some(Act::EditCopy) if shift => Some(false),
        Some(act) if silent.contains(&act) => Some(true),
        Some(Act::ViewWrap) if !ctrl && !shift => Some(false),
        Some(
            Act::CodeSignature | Act::EditCopy | Act::CodeDefinition | Act::CodeImplementation,
        ) => Some(false),
        _ if ctrl && letter => Some(true),
        _ => None,
    }
}
