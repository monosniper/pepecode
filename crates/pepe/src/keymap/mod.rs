//! Компонент `Keymap`: нажатие по слоям в действие и действие в сообщение владельцу; раскладка -
//! `pepe_lib::keymap`.

mod dispatch;
pub(crate) mod msg;
#[cfg(test)]
mod outside;
#[cfg(test)]
mod today;

use crate::app::{Component, Cx, Fact, Fx, Layer, Layers, Part, ask::Never};
use crate::paint::SearchToggle;
use crate::search::prompt::msg::PromptKey;
use msg::{KeymapMsg, Press};
use pepe_lib::keymap::parent;
use pepe_ui::keys::{Act, Context, Mods};

/// Перевод нажатия в действие по слоям и действия в сообщение владельцу (C26). Своего состояния
/// нет: раскладка - в `Cx.settings`.
#[derive(Debug, Default)]
pub(crate) struct Keymap;

/// Таблица `dispatch.rs`: только чтение себя и `Cx`, эффекты - через `Fx`.
trait Dispatch {
    fn key(&self, press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>);
    fn act(
        &self,
        act: pepe_ui::keys::Act,
        context: pepe_ui::keys::Context,
        cx: &Cx,
        fx: &mut Fx<Keymap>,
    );
}

impl Component for Keymap {
    const PART: Part = Part::Keymap;
    type Msg = KeymapMsg;
    type Answer = Never;

    fn handle(&mut self, msg: KeymapMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            KeymapMsg::Key { press, layers } => self.key(&press, layers, cx, fx),
            KeymapMsg::Act { act, context } => self.act(act, context, cx, fx),
        }
    }

    fn on_fact(&mut self, _: &Fact, _: &mut Cx, _: &mut Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: std::time::Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    fn reset_after_panic(&mut self) {}

    fn replay(&self, _: &mut Fx<Self>) {}
}

/// Действия слоя `Viewer` (C30): что из них о показанном виде, решает `Viewers`; `)` (Shift+0) -
/// не масштаб, удержание Enter не распаковывает снова. Фокус у предпросмотра (слой `Preview`) -
/// только Ctrl+C.
const VIEWER: [Act; 10] = [
    Act::ViewZoomIn,
    Act::ViewZoomOut,
    Act::ViewZoomToggle,
    Act::ArchiveUnpack,
    Act::ListUp,
    Act::ListDown,
    Act::ListPageUp,
    Act::ListPageDown,
    Act::ListFirst,
    Act::ListLast,
];

/// Действие сочетания `press` в контексте `context` (с предками, если `up`).
fn found(press: &Press, context: Context, up: bool, cx: &Cx) -> Option<Act> {
    let stroke = press.stroke?;
    let mut chain = vec![context];
    while let Some(next) = parent(*chain.last()?, stroke).filter(|_| up) {
        chain.push(next);
    }

    cx.settings.keymap.find(stroke, &chain)
}

/// У действия есть сочетание с Ctrl.
fn chord(act: Act, cx: &Cx) -> bool {
    let strokes = cx.settings.keymap.strokes(act);

    strokes.iter().any(|stroke| stroke.mods.has(Mods::CTRL))
}

/// Команда текста по действию; `None` - действие не о курсоре и правке.
fn edit(act: pepe_ui::keys::Act, ctrl: bool) -> Option<pepe_core::Command> {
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

/// Что слой `Prompt` делает с нажатием (C17, таблица C26).
enum PromptLayer {
    Dismiss,
    ToggleReplace,
    Switch(SearchToggle),
    Jump(isize),
    /// Слоям ниже.
    Pass,
    Key,
}

/// Строка слоя `Prompt`. Строка поиска в файле (слой `Search`) и по проекту (`Peek`): открывшее
/// её сочетание закрывает её, сочетание замены - поле замены, Alt с буквой - переключатели
/// поиска, стрелки и F3 в поле поиска в файле - ход по найденному; сочетание окна с Ctrl и Alt+1,
/// которых нет у поля, - слоям ниже; остальное - строке.
fn prompt_layer(press: &Press, layers: Layers, cx: &Cx) -> PromptLayer {
    let global = found(press, Context::Global, false, cx);
    let (find, grep) = (layers.has(Layer::Search), layers.has(Layer::Peek));
    let ctrl = press.held(Mods::CTRL);
    let window = global.is_some_and(|act| ctrl || act == Act::PanelFiles);
    match (press.act, global) {
        (_, Some(Act::FindInFile)) if find => PromptLayer::Dismiss,
        (_, Some(Act::FindProject)) if grep => PromptLayer::Dismiss,
        (_, Some(Act::ReplaceInFile)) if find => PromptLayer::ToggleReplace,
        (_, Some(Act::ReplaceProject)) if grep => PromptLayer::ToggleReplace,
        (Some(Act::FindCase), _) if (find || grep) && !ctrl => {
            PromptLayer::Switch(SearchToggle::Case)
        }
        (Some(Act::FindWord), _) if (find || grep) && !ctrl => {
            PromptLayer::Switch(SearchToggle::Word)
        }
        (Some(Act::FindRegex), _) if (find || grep) && !ctrl => {
            PromptLayer::Switch(SearchToggle::Regex)
        }
        (Some(Act::ListDown | Act::FindNext), _) if find => PromptLayer::Jump(1),
        (Some(Act::ListUp | Act::FindPrev), _) if find => PromptLayer::Jump(-1),
        (None | Some(Act::FindCase | Act::FindWord | Act::FindRegex), _) if window => {
            PromptLayer::Pass
        }
        _ => PromptLayer::Key,
    }
}

/// Строка слоя вкладки "Клавиши" (C22) берёт нажатие `press`: запись сочетания
/// (`KeysRecording`) - всё; список с полем поиска (`Keys`) - Tab и Shift+Tab, строку и страницу
/// списка, Enter, Esc и клавиши поля.
fn keys_tab(layer: Layer, press: &Press) -> bool {
    use crate::chrome::setup::settings_dialog::keys::{ENTER, ESC};
    let tab =
        |s: pepe_ui::keys::Stroke| s.key == pepe_ui::keys::KeyName::Tab && Mods::SHIFT.has(s.mods);
    let list = crate::editor::keys::steps(press.act) || matches!(press.stroke, Some(ENTER | ESC));
    let field =
        || crate::editor::input_field::Field::takes(press.act, press.text.as_deref(), press.mods());

    layer == Layer::KeysRecording || press.stroke.is_some_and(tab) || list || field()
}

/// Клавиша открытого списка: что уходит ему и взята ли она (дальше не идёт). Список дополнения
/// (`completion`, C12 шаг 7) берёт шаг по строкам, Tab и Esc; набор слова и Backspace идут в
/// текст (список сужается за набором), один модификатор - никуда; прочие снимают список и идут
/// дальше.
fn listed_key(
    press: &Press,
    completion: bool,
) -> (Option<crate::chrome::popup::msg::MenuKey>, bool) {
    use Act::{
        CommonCancel, CompletionInsert, EditBackspace, ListDown, ListPageDown, ListPageUp, ListUp,
    };
    let word = |text: &str| {
        !text.is_empty() && (text.chars()).all(|sign| pepe_core::is_word(sign) || sign == '$')
    };
    match press.act {
        _ if !completion => (Some(menu_key(press)), true),
        Some(ListUp | ListDown | ListPageUp | ListPageDown | CompletionInsert | CommonCancel) => {
            (Some(menu_key(press)), true)
        }
        _ if press.modifier => (None, true),
        Some(EditBackspace) => (None, false),
        _ if press.typed().is_some_and(word) => (None, false),
        _ => (Some(menu_key(press)), false),
    }
}

/// Нажатие для открытого списка.
fn menu_key(press: &Press) -> crate::chrome::popup::msg::MenuKey {
    crate::chrome::popup::msg::MenuKey {
        act: press.act,
        stroke: press.stroke,
        text: press.text.clone(),
        repeat: press.repeat,
        held: press.held(Mods::CTRL) || press.held(Mods::ALT),
        shift: press.held(Mods::SHIFT),
    }
}

/// Действие дерева - списку в панели: правка и копия - старым путём (отказ, копия текста).
fn listed(act: Act) -> bool {
    !EDITS.contains(&act) && act != Act::EditCopy
}

/// Нажатие для поля строки ввода.
fn typed(press: &Press) -> PromptKey {
    PromptKey {
        act: press.act,
        text: press.text.clone(),
        repeat: press.repeat,
        mods: press.mods(),
    }
}

/// Старый путь владельца слоя `layer` (`None` - сочетания окна); он же отдаёт нажатие слоям
/// `below`, если оно не его.
fn old(layer: Option<Layer>, press: &Press, below: Layers, fx: &mut Fx<Keymap>) -> bool {
    let press = press.clone();
    // мост: Т14в
    fx.legacy("клавиша", move |app| app.keyed(layer, press, below));

    true
}

/// Слои сверху вниз - единственная таблица порядка; контекст поиска сочетания и ищется ли оно
/// дальше по цепочке предков контекста. Под экраном настроек, стартом, открытием, деревом и
/// просмотром сочетания окна - только с Ctrl и Alt+1 (`windowed`).
const LAYERS: [(Layer, Context, bool); 22] = [
    (Layer::KeysRecording, Context::Settings, false),
    (Layer::Drag, Context::Drag, false),
    (Layer::Completion, Context::Completion, false),
    (Layer::Modal, Context::Modal, false),
    (Layer::Menu, Context::Menu, false),
    (Layer::Question, Context::Question, false),
    (Layer::Permit, Context::Global, false),
    (Layer::Peek, Context::Peek, true),
    (Layer::PromptList, Context::PromptList, false),
    (Layer::Prompt, Context::Prompt, false),
    (Layer::Keys, Context::Prompt, false),
    (Layer::Setup, Context::Settings, false),
    (Layer::Welcome, Context::Welcome, false),
    (Layer::Opening, Context::Opening, false),
    (Layer::Tree, Context::Tree, false),
    (Layer::Viewer, Context::Viewer, false),
    (Layer::Preview, Context::Viewer, false),
    (Layer::Signature, Context::Signature, true),
    (Layer::Overloads, Context::Signature, false),
    (Layer::Carets, Context::Editor, true),
    (Layer::Search, Context::Editor, true),
    (Layer::Editor, Context::Editor, true),
];

/// Клавиши окошка поиска по проекту у `Search` (`SearchMsg::Line`): шаг по списку и страница
/// предпросмотра.
const PEEK: [Act; 8] = [
    Act::ListUp,
    Act::ListDown,
    Act::ListPageUp,
    Act::ListPageDown,
    Act::CaretPageUp,
    Act::CaretPageDown,
    Act::CaretPageUpSelect,
    Act::CaretPageDownSelect,
];

/// Правка текста: её не делают поверх экрана настроек, дерева и открытия.
const EDITS: [Act; 6] = [
    Act::EditUndo,
    Act::EditRedo,
    Act::EditSelectAll,
    Act::EditCut,
    Act::EditPaste,
    Act::EditDuplicate,
];

/// Слои ниже слоя номер `at`.
fn below(layers: Layers, at: usize) -> Layers {
    LAYERS[at + 1..]
        .iter()
        .filter(|(layer, ..)| layers.has(*layer))
        .fold(Layers::default(), |below, (layer, ..)| below.with(*layer))
}

#[cfg(test)]
mod tests {
    use super::msg::Gesture;
    use pepe_lib::keymap::pressed::mods;
    use pepe_ui::keys::Mods;
    use winit::keyboard::ModifiersState;

    #[test]
    fn window_modifiers_become_stroke_modifiers() {
        let state = ModifiersState::CONTROL | ModifiersState::SHIFT;
        assert_eq!(mods(state), Mods::CTRL.with(Mods::SHIFT));
        assert!(Gesture::Jump.held(mods(state)));
        assert!(!Gesture::AddCaret.held(mods(state)));
    }

    #[test]
    fn reset_after_panic_on_key_loses_the_press_and_keeps_the_text() {
        use crate::app::harness::{Harness, Part, Scene, Step, scenario};
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Keymap, Step::Msg("Key"));
            h.key("B");
            h.key("C");
        };
        let h = scenario!(
            Keymap,
            scene: |s: Scene| s.project(&[("a.txt", "а")]).open("a.txt"),
            steps: fall,
        );
        h.copies_agree();
    }
}
