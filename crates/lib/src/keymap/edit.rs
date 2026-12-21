//! Что делает с текстом действие раскладки и какие модификаторы у жестов мыши.

use pepe_ui::keys::Mods;

/// Команда текста по действию; `None` - действие не о курсоре и правке.
pub fn edit(act: pepe_ui::keys::KeyAction, ctrl: bool) -> Option<pepe_core::Command> {
    use pepe_core::{Command, Motion};
    use pepe_ui::keys::KeyAction;
    let motion = |motion, select| Some(Command::Move { motion, select });
    match act {
        KeyAction::CaretLeft => motion(Motion::Left, false),
        KeyAction::CaretRight => motion(Motion::Right, false),
        KeyAction::CaretUp => motion(Motion::Lines(-1), false),
        KeyAction::CaretDown => motion(Motion::Lines(1), false),
        KeyAction::CaretWordLeft => motion(Motion::WordLeft, false),
        KeyAction::CaretWordRight => motion(Motion::WordRight, false),
        KeyAction::CaretLineStart => motion(Motion::LineStart, false),
        KeyAction::CaretLineEnd => motion(Motion::LineEnd, false),
        KeyAction::CaretFileStart => motion(Motion::FileStart, false),
        KeyAction::CaretFileEnd => motion(Motion::FileEnd, false),
        KeyAction::CaretLeftSelect => motion(Motion::Left, true),
        KeyAction::CaretRightSelect => motion(Motion::Right, true),
        KeyAction::CaretUpSelect => motion(Motion::Lines(-1), true),
        KeyAction::CaretDownSelect => motion(Motion::Lines(1), true),
        KeyAction::CaretWordLeftSelect => motion(Motion::WordLeft, true),
        KeyAction::CaretWordRightSelect => motion(Motion::WordRight, true),
        KeyAction::CaretLineStartSelect => motion(Motion::LineStart, true),
        KeyAction::CaretLineEndSelect => motion(Motion::LineEnd, true),
        KeyAction::CaretFileStartSelect => motion(Motion::FileStart, true),
        KeyAction::CaretFileEndSelect => motion(Motion::FileEnd, true),
        KeyAction::EditNewline => Some(Command::NewLine),
        KeyAction::EditIndent => Some(Command::Indent),
        KeyAction::EditBackspace => Some(Command::Delete(Motion::Left)),
        KeyAction::EditDelete => Some(Command::Delete(Motion::Right)),
        KeyAction::EditDeleteWordLeft => Some(Command::Delete(Motion::WordLeft)),
        KeyAction::EditDeleteWordRight => Some(Command::Delete(Motion::WordRight)),
        KeyAction::EditDuplicate => Some(Command::Duplicate),
        KeyAction::EditUndo => Some(Command::Undo),
        KeyAction::EditRedo => Some(Command::Redo),
        KeyAction::EditSelectAll => Some(Command::SelectAll),
        // Alt+J с Ctrl без Shift - не курсоры.
        KeyAction::CaretSelectNext if ctrl => None,
        KeyAction::CaretSelectNext => Some(Command::SelectNext),
        KeyAction::CaretDropLast if !ctrl => Some(Command::DropLast),
        KeyAction::CaretSelectEvery => Some(Command::SelectEvery),
        KeyAction::CaretAddAbove => Some(Command::AddCaretLine(-1)),
        KeyAction::CaretAddBelow => Some(Command::AddCaretLine(1)),
        KeyAction::CaretSingle => Some(Command::SingleCaret),
        _ => None,
    }
}

/// Жест мыши с модификатором; не перенастраивается.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// Ctrl+щелчок по имени - переход.
    Jump,
    /// Alt+щелчок - ещё один курсор.
    AddCaret,
    /// Shift+щелчок - выделение до места.
    Extend,
    /// Ctrl+колесо - размер кода.
    CodeSize,
    /// Shift+колесо - прокрутка вбок.
    Sideways,
    /// Ctrl+перетаскивание в дереве - копия.
    TreeCopy,
    /// Ctrl+щелчок в дереве - отметка строки.
    TreeMark,
    /// Shift+щелчок в дереве - отметка диапазона.
    TreeRange,
    /// Shift+выбор в списке - в соседней панели.
    Aside,
    /// Зажатый Ctrl - имя под указателем ссылкой.
    Link,
}

impl Gesture {
    pub const fn mods(self) -> Mods {
        match self {
            Gesture::Jump
            | Gesture::CodeSize
            | Gesture::TreeCopy
            | Gesture::TreeMark
            | Gesture::Link => Mods::CTRL,
            Gesture::AddCaret => Mods::ALT,
            Gesture::Extend | Gesture::Sideways | Gesture::TreeRange | Gesture::Aside => {
                Mods::SHIFT
            }
        }
    }

    /// Зажаты ли модификаторы жеста.
    pub fn is_held(self, mods: Mods) -> bool {
        mods.has(self.mods())
    }
}
