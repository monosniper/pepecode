//! Что делает с текстом действие раскладки и какие модификаторы у жестов мыши.

use pepe_ui::keys::Mods;

/// Команда текста по действию; `None` - действие не о курсоре и правке.
pub fn edit(act: pepe_ui::keys::Act, ctrl: bool) -> Option<pepe_core::Command> {
    use pepe_core::{Command, Motion};
    use pepe_ui::keys::Act;
    let motion = |motion, select| Some(Command::Move { motion, select });
    match act {
        Act::CaretLeft => motion(Motion::Left, false),
        Act::CaretRight => motion(Motion::Right, false),
        Act::CaretUp => motion(Motion::Lines(-1), false),
        Act::CaretDown => motion(Motion::Lines(1), false),
        Act::CaretWordLeft => motion(Motion::WordLeft, false),
        Act::CaretWordRight => motion(Motion::WordRight, false),
        Act::CaretLineStart => motion(Motion::LineStart, false),
        Act::CaretLineEnd => motion(Motion::LineEnd, false),
        Act::CaretFileStart => motion(Motion::FileStart, false),
        Act::CaretFileEnd => motion(Motion::FileEnd, false),
        Act::CaretLeftSelect => motion(Motion::Left, true),
        Act::CaretRightSelect => motion(Motion::Right, true),
        Act::CaretUpSelect => motion(Motion::Lines(-1), true),
        Act::CaretDownSelect => motion(Motion::Lines(1), true),
        Act::CaretWordLeftSelect => motion(Motion::WordLeft, true),
        Act::CaretWordRightSelect => motion(Motion::WordRight, true),
        Act::CaretLineStartSelect => motion(Motion::LineStart, true),
        Act::CaretLineEndSelect => motion(Motion::LineEnd, true),
        Act::CaretFileStartSelect => motion(Motion::FileStart, true),
        Act::CaretFileEndSelect => motion(Motion::FileEnd, true),
        Act::EditNewline => Some(Command::NewLine),
        Act::EditIndent => Some(Command::Indent),
        Act::EditBackspace => Some(Command::Delete(Motion::Left)),
        Act::EditDelete => Some(Command::Delete(Motion::Right)),
        Act::EditDeleteWordLeft => Some(Command::Delete(Motion::WordLeft)),
        Act::EditDeleteWordRight => Some(Command::Delete(Motion::WordRight)),
        Act::EditDuplicate => Some(Command::Duplicate),
        Act::EditUndo => Some(Command::Undo),
        Act::EditRedo => Some(Command::Redo),
        Act::EditSelectAll => Some(Command::SelectAll),
        // Alt+J с Ctrl без Shift - не курсоры.
        Act::CaretSelectNext if ctrl => None,
        Act::CaretSelectNext => Some(Command::SelectNext),
        Act::CaretDropLast if !ctrl => Some(Command::DropLast),
        Act::CaretSelectEvery => Some(Command::SelectEvery),
        Act::CaretAddAbove => Some(Command::CaretLine(-1)),
        Act::CaretAddBelow => Some(Command::CaretLine(1)),
        Act::CaretSingle => Some(Command::SingleCaret),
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
    pub fn held(self, mods: Mods) -> bool {
        mods.has(self.mods())
    }
}
