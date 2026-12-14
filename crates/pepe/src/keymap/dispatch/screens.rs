//! Строки слоёв экранов поверх текста: настройки, стартовый, открытие, дерево, просмотр.

use pepe_ui::keys::{Act, Context, KeyName, Mods};

use super::super::{EDITS, Keymap, VIEWER, found, listed, msg::Press, old};
use super::{hit, notice};
use crate::app::{Cx, Fx, Layer, Layers};
use crate::{
    chrome::setup::msg::SetupMsg, files::msg::FilesMsg, text::Text, viewers::msg::ViewersMsg,
};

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

    fn tree(
        &self,
        press: &Press,
        below: Layers,
        layers: Layers,
        cx: &Cx,
        fx: &mut Fx<Keymap>,
    ) -> bool {
        use Act::{EditCopy, EditCut, EditPaste, EditRedo, EditUndo};
        use Act::{PathCopy, PathCopyFromRoot, PathCopyName};
        use Act::{TreeDelete, TreeNewFile, TreeNewFolder, TreeRename};
        match press.act {
            Some(act) if layers.has(Layer::PromptList) && listed(act) => hit(act, fx),
            // С Shift копия - о тексте вкладки, вырезание - отказ (старый путь).
            Some(
                act @ (TreeNewFile | TreeNewFolder | TreeRename | TreeDelete | EditUndo | EditRedo
                | EditCopy | EditCut | EditPaste | PathCopy | PathCopyFromRoot
                | PathCopyName),
            ) if !layers.has(Layer::PromptList)
                && !(matches!(act, EditCopy | EditCut) && press.held(Mods::SHIFT)) =>
            {
                // Удержание Delete не считается вторым нажатием.
                if !(press.repeat && act == TreeDelete) {
                    fx.to(FilesMsg::Step(act));
                }
                true
            }
            Some(_) => old(Some(Layer::Tree), press, below, fx),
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
