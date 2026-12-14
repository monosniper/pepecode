//! Таблица клавиатуры (C26): слои сверху вниз (порядок - `LAYERS`), действие слоя -> сообщение
//! владельцу; у владельца без сообщений - мост старого пути (`App::keyed`). Строки слоёв - по
//! файлам `dispatch/`: сочетания окна, строка ввода, экраны поверх текста, показанный текст.

mod editor;
mod global;
mod prompt;
mod screens;

use pepe_core::Command;
use pepe_ui::keys::{Act, Context, Mods};

use super::{Dispatch, Keymap, LAYERS, PEEK, below, found, keys_tab, listed_key, msg::Press};
use crate::app::{Cx, Fx, Layer, Layers};
use crate::{
    chrome::notice::msg::NoticeMsg,
    chrome::popup::msg::PopupMsg,
    editor::pointer::msg::MouseMsg,
    editor::texts::msg::{On, ScrollAfter, TextsMsg},
    files::disk::msg::DiskMsg,
    lang::hints::msg::HintsMsg,
    search::msg::SearchMsg,
    search::prompt::msg::PromptMsg,
    text::{Text, t},
};

/// Сочетания окна (`dispatch/global.rs`); строки слоёв только читают себя и `Cx`, эффекты - через
/// `Fx`.
trait GlobalRows {
    /// Сочетание окна (с Ctrl и Alt+1) над слоем, который держит клавиши; `silent` - ничего.
    fn windowed(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool;
    /// Сочетания окна; `false` - действие не их.
    fn global(&self, press: &Press, layers: Layers, fx: &mut Fx<Keymap>) -> bool;
}

/// Показанный текст (`dispatch/editor.rs`).
trait EditorRows {
    /// Показанный текст - низ стека.
    fn editor(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool;
}

/// Строка ввода (`dispatch/prompt.rs`).
trait PromptRows {
    /// Клавиша строки ввода (C17): строка слоя - `prompt_layer`.
    fn prompt(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool;
}

/// Экраны поверх текста (`dispatch/screens.rs`).
trait ScreenRows {
    fn setup(&self, press: &Press, below: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool;
    fn welcome(&self, press: &Press, below: Layers, fx: &mut Fx<Keymap>) -> bool;
    fn opening(&self, press: &Press, cx: &Cx, fx: &mut Fx<Keymap>) -> bool;
    /// Дерево: список в панели (не правка) - ему, действия с файлами - `Files`, иное - старый путь.
    fn tree(
        &self,
        press: &Press,
        below: Layers,
        layers: Layers,
        cx: &Cx,
        fx: &mut Fx<Keymap>,
    ) -> bool;
    fn viewer(&self, press: &Press, fx: &mut Fx<Keymap>) -> bool;
    fn copy_preview(&self, fx: &mut Fx<Keymap>) -> bool;
}

impl Dispatch for Keymap {
    fn key(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) {
        for (at, &(layer, context, up)) in LAYERS.iter().enumerate() {
            // Запись сочетания молчит под окошком.
            let quiet = layer == Layer::Welcome && cx.split.project
                || layer == Layer::KeysRecording && layers.has(Layer::Modal);
            if !layers.has(layer) || quiet {
                continue;
            }
            let press = Press {
                act: found(press, context, up, cx),
                ..press.clone()
            };
            if take(layer, &press, below(layers, at), layers, cx, fx) {
                return;
            }
        }
        let press = Press {
            act: found(press, Context::Editor, true, cx),
            ..press.clone()
        };
        self.editor(&press, layers, cx, fx);
    }

    /// Действие меню действий: строка таблицы слоя контекста, как у нажатия без модификаторов.
    fn act(&self, act: Act, context: Context, cx: &Cx, fx: &mut Fx<Keymap>) {
        let press = Press {
            stroke: None,
            modifier: false,
            text: None,
            repeat: false,
            act: Some(act),
        };
        match context {
            Context::Tree => self.tree(&press, Layers::default(), Layers::default(), cx, fx),
            _ => self.editor(&press, Layers::default(), cx, fx),
        };
    }
}

/// Слой `layer` берёт нажатие `press` (`below` - слои под ним); `false` - не его, дальше.
fn take(
    layer: Layer,
    press: &Press,
    below: Layers,
    layers: Layers,
    cx: &Cx,
    fx: &mut Fx<Keymap>,
) -> bool {
    let cancel = press.is(Act::CommonCancel);
    match layer {
        Layer::KeysRecording | Layer::Keys if keys_tab(layer, press) => {
            fx.to(crate::chrome::setup::msg::SetupMsg::Key(press.clone()));
            true
        }
        Layer::Completion => menu(press, true, fx),
        Layer::Prompt => Keymap.prompt(press, layers, cx, fx),
        Layer::Modal => modal(press, fx),
        Layer::Menu => menu(press, false, fx),
        Layer::Drag if cancel => cancel_drag(fx),
        Layer::Peek if cancel => dismiss(fx),
        Layer::PromptList if cancel => hit(Act::CommonCancel, fx),
        // Клавиши у поля окошка поиска по проекту: шаг по строкам - списку.
        Layer::Peek if layers.has(Layer::Prompt) => line(press, fx),
        Layer::Signature if cancel => hide_signature(fx),
        Layer::Question if !press.held(Mods::CTRL) => question(press, fx),
        Layer::Overloads if press.is(Act::SignaturePrev) || press.is(Act::SignatureNext) => {
            // Ctrl+Alt+стрелка - курсор, а не перегрузка.
            let caret = found(press, Context::Editor, false, cx);
            let step = match press.is(Act::SignaturePrev) {
                true => -1,
                false => 1,
            };
            !matches!(caret, Some(Act::CaretAddAbove | Act::CaretAddBelow))
                && turn_signature(step, fx)
        }
        Layer::Search if cancel => dismiss(fx),
        Layer::Search if press.is(Act::FindNext) => jump(1, fx),
        Layer::Search if press.is(Act::FindPrev) => jump(-1, fx),
        Layer::Carets if cancel => apply(On::Shown, Command::SingleCaret, ScrollAfter::Reveal, fx),
        Layer::Setup | Layer::Welcome | Layer::Opening | Layer::Tree | Layer::Viewer
            if Keymap.windowed(press, layers, cx, fx) =>
        {
            true
        }
        Layer::Setup => Keymap.setup(press, below, cx, fx),
        Layer::Welcome => Keymap.welcome(press, below, fx),
        Layer::Opening => Keymap.opening(press, cx, fx),
        Layer::Tree => Keymap.tree(press, below, layers, cx, fx),
        Layer::Viewer => Keymap.viewer(press, fx),
        Layer::Preview if press.is(Act::EditCopy) && !press.held(Mods::SHIFT) => {
            Keymap.copy_preview(fx)
        }
        _ => false,
    }
}

/// Esc при протяжке: отмена - у `Mouse`.
fn cancel_drag(fx: &mut Fx<Keymap>) -> bool {
    fx.to(MouseMsg::CancelDrag);

    true
}

/// Клавиша открытого списка - ему; у дополнения (`completion`) - только его (C12 шаг 7).
fn menu(press: &Press, completion: bool, fx: &mut Fx<Keymap>) -> bool {
    let (key, taken) = listed_key(press, completion);
    if let Some(key) = key {
        fx.to(PopupMsg::Key(key));
    }

    taken
}

/// Клавиша при вопросе о диске - `Disk`; остальные слои её не видят.
fn question(press: &Press, fx: &mut Fx<Keymap>) -> bool {
    if let Some(act) = press.act {
        fx.to(DiskMsg::QuestionKey(act));
    }

    true
}

/// Клавиша открытого окошка - ему; остальные слои её не видят.
fn modal(press: &Press, fx: &mut Fx<Keymap>) -> bool {
    if let Some(act) = press.act {
        fx.to(PopupMsg::ModalKey(act));
    }

    true
}

/// Правка показанного текста; в предпросмотре поиска по проекту - его область (старый путь).
fn apply(on: On, command: Command, scroll: ScrollAfter, fx: &mut Fx<Keymap>) -> bool {
    fx.to(TextsMsg::Apply {
        on,
        command,
        scroll,
    });

    true
}

fn hide_signature(fx: &mut Fx<Keymap>) -> bool {
    fx.to(HintsMsg::HideSignature);

    true
}

fn turn_signature(step: isize, fx: &mut Fx<Keymap>) -> bool {
    fx.to(HintsMsg::TurnSignature(step));

    true
}

fn notice(text: Text, fx: &mut Fx<Keymap>) -> bool {
    fx.to(NoticeMsg::Show(t(text).into()));

    true
}

fn line(press: &Press, fx: &mut Fx<Keymap>) -> bool {
    match press.act {
        Some(act) if PEEK.contains(&act) => {
            fx.to(SearchMsg::Line(act));
            true
        }
        _ => false,
    }
}

fn jump(step: isize, fx: &mut Fx<Keymap>) -> bool {
    fx.to(SearchMsg::Jump(step));

    true
}

fn hit(act: Act, fx: &mut Fx<Keymap>) -> bool {
    fx.to(PromptMsg::Hit(act));

    true
}

fn dismiss(fx: &mut Fx<Keymap>) -> bool {
    fx.to(PromptMsg::Dismiss);

    true
}
