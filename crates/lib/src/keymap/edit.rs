//! Какую команду текста выполняет действие раскладки и какие модификаторы у жестов мыши.

use pepe_ui::keys::Mods;

/// Команда текста для действия; `None` - действие не двигает курсор и не правит текст.
pub fn edit(action: pepe_ui::keys::KeyAction, ctrl: bool) -> Option<pepe_core::Command> {
    use pepe_core::{Command, Motion};
    use pepe_ui::keys::KeyAction;
    let motion = |motion, select| Some(Command::Move { motion, select });
    match action {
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
        KeyAction::EditUnindent => Some(Command::Unindent),
        KeyAction::EditBackspace => Some(Command::Delete(Motion::Left)),
        KeyAction::EditDelete => Some(Command::Delete(Motion::Right)),
        KeyAction::EditDeleteWordLeft => Some(Command::Delete(Motion::WordLeft)),
        KeyAction::EditDeleteWordRight => Some(Command::Delete(Motion::WordRight)),
        KeyAction::EditDuplicate => Some(Command::Duplicate),
        KeyAction::EditMoveLineUp => Some(Command::MoveLines { down: false }),
        KeyAction::EditMoveLineDown => Some(Command::MoveLines { down: true }),
        KeyAction::EditUndo => Some(Command::Undo),
        KeyAction::EditRedo => Some(Command::Redo),
        KeyAction::EditSelectAll => Some(Command::SelectAll),
        // Если к Alt+J добавлен Ctrl без Shift, новый курсор не ставится.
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

/// Жест мыши с модификатором. Жесты не перенастраиваются.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// Ctrl+щелчок по имени переходит к определению.
    Jump,
    /// Alt+щелчок ставит ещё один курсор.
    AddCaret,
    /// Shift+щелчок выделяет текст до места щелчка.
    Extend,
    /// Ctrl+колесо меняет размер шрифта кода.
    CodeSize,
    /// Shift+колесо прокручивает вбок.
    Sideways,
    /// Ctrl+перетаскивание в дереве копирует, а не переносит.
    TreeCopy,
    /// Ctrl+щелчок в дереве отмечает строку.
    TreeMark,
    /// Shift+щелчок в дереве отмечает диапазон строк.
    TreeRange,
    /// Выбор в списке с Shift открывает файл в соседней панели.
    Aside,
    /// Пока зажат Ctrl, имя под указателем выглядит ссылкой.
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
