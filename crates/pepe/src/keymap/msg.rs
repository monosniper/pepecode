//! Сообщения `Keymap`: нажатие клавиши со слоями и действие, выбранное не клавишей.

use pepe_ui::keys::{Act, Context, Mods, Stroke};

use crate::app::{
    Answer, Layers,
    ask::{Message, Ticket},
};

/// Сообщение `Keymap`.
#[derive(Debug)]
pub(crate) enum KeymapMsg {
    /// Нажатие клавиши; `layers` - активные слои всех компонентов.
    Key { press: Press, layers: Layers },
    /// Действие выбрано не клавишей: кнопкой мыши или в меню действий.
    Act { act: Act, context: Context },
}

/// Нажатие: сочетание (`None` - один модификатор или неопознанная клавиша), набранный текст,
/// автоповтор и действие, которое нашла раскладка в цепочке слоя.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Press {
    pub(crate) stroke: Option<Stroke>,
    /// Нажат только модификатор.
    pub(crate) modifier: bool,
    pub(crate) text: Option<String>,
    pub(crate) repeat: bool,
    pub(crate) act: Option<Act>,
}

impl Press {
    pub(crate) fn mods(&self) -> Mods {
        self.stroke.map_or(Mods::NONE, |stroke| stroke.mods)
    }

    pub(crate) fn held(&self, mods: Mods) -> bool {
        self.mods().has(mods)
    }

    /// Набранный текст, если он набирается: без Ctrl, Alt и Super и без управляющих знаков.
    pub(crate) fn typed(&self) -> Option<&str> {
        let plain = !self.held(Mods::CTRL) && !self.held(Mods::ALT) && !self.held(Mods::SUPER);
        let text = self.text.as_deref()?;

        (plain && !text.chars().any(char::is_control)).then_some(text)
    }

    /// Действие `act` нашла раскладка.
    pub(crate) fn is(&self, act: Act) -> bool {
        self.act == Some(act)
    }
}

impl Message for KeymapMsg {
    fn answered(_: Ticket, _: Answer) -> Option<Self> {
        None
    }
}

/// Жест мыши с модификатором; не перенастраивается.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Gesture {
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
    pub(crate) const fn mods(self) -> Mods {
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
    pub(crate) fn held(self, mods: Mods) -> bool {
        mods.has(self.mods())
    }
}
