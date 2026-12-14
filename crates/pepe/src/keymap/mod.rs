//! Раскладка: умолчания и переопределения пользователя, поиск действия по сочетанию,
//! столкновения и перекрытия, запись сочетаний в файл настроек; компонент `Keymap` - нажатие
//! по слоям в действие и действие в сообщение владельцу.
// `Bindings::collisions` читают только проверки реестра в тестах.
#![allow(dead_code)]

mod defaults;
mod dispatch;
pub(crate) mod msg;
#[cfg(test)]
mod outside;
pub(crate) mod pressed;
#[cfg(test)]
mod today;

pub(crate) use defaults::{
    Binding, Bindings, Bound, DEFAULTS, Refusal, act, parent, parse, strokes_in, write,
};

use crate::app::{Component, Cx, Fact, Fx, Layer, Layers, Part, ask::Never};
use crate::paint::SearchToggle;
use crate::search::prompt::msg::PromptKey;
use msg::{KeymapMsg, Press};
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
    // мост: Т21б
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
    use super::defaults::changeable;
    use super::*;
    use pepe_ui::keys::{Act, Context, KeyName, Mods, Stroke};
    use pepe_ui::keys::{Group, KeyName::*};

    fn ctrl(letter: u8) -> Stroke {
        Stroke::new(Mods::CTRL, Letter(letter))
    }

    #[test]
    fn registry_is_consistent() {
        let mut ids: Vec<&str> = Act::ALL.iter().map(|act| act.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), Act::ALL.len());
        for &act in Act::ALL {
            let (group, name) = act.id().split_once('.').unwrap();
            assert!(!group.is_empty() && !name.is_empty(), "{act:?}");
            assert!(!act.name().is_empty() && !act.group().name().is_empty());
            assert!(
                DEFAULTS.iter().any(|row| row.act == act),
                "{act:?} без строки"
            );
            let rows = DEFAULTS.iter().filter(|row| row.act == act && !row.fixed);
            assert!(rows.count() <= 1, "{act:?}");
            assert_eq!(
                act.group() == Group::Fixed,
                changeable(act).is_none(),
                "{act:?}"
            );
        }
        let keymap = Bindings::default();
        assert_eq!(keymap.collisions(), []);
        // Умолчания не нарушают запретов назначения: каждое назначается заново.
        for row in DEFAULTS.iter().filter(|row| !row.fixed) {
            let mut fresh = Bindings::default();
            assert_eq!(
                fresh.set(row.act, row.strokes.to_vec()),
                Ok(()),
                "{:?}",
                row.act
            );
        }
        // Перекрытия в умолчаниях - только подсказка параметров и дополнение над редактором.
        for (context, stroke, near, far) in keymap.overlaps() {
            let allowed = matches!(context, Context::Signature | Context::Completion)
                && matches!(
                    far,
                    Act::CaretUp
                        | Act::CaretDown
                        | Act::CaretPageUp
                        | Act::CaretPageDown
                        | Act::EditIndent
                        | Act::EditNewline
                );
            assert!(allowed, "{context:?} {stroke}: {near:?} над {far:?}");
        }
    }

    #[test]
    fn values_are_written_and_read_back() {
        for key in KeyName::all() {
            let strokes = vec![
                Stroke::new(Mods::CTRL.with(Mods::SUPER), key),
                Stroke::new(Mods::NONE, key),
            ];
            assert_eq!(parse(&write(&strokes)), Ok(strokes), "{key:?}");
        }
        assert_eq!(
            write(&[ctrl(b'D'), Stroke::new(Mods::ALT, Comma)]),
            "Ctrl+D, Alt+Comma"
        );
        assert_eq!(
            write(&[Stroke::new(Mods(15), F(5))]),
            "Ctrl+Alt+Shift+Super+F5"
        );
        assert_eq!(
            parse("shift+CTRL+d, alt+s"),
            Ok(vec![
                Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D')),
                Stroke::new(Mods::ALT, Letter(b'S'))
            ])
        );
        assert_eq!(parse("Ctrl+Comma, Alt+S").unwrap().len(), 2);
        assert_eq!(parse("None"), Ok(Vec::new()));
        assert_eq!(parse("Ctrl+,"), Err("Ctrl+".into()));
        assert_eq!(parse("Ctrl+Д"), Err("Ctrl+Д".into()));
        assert_eq!(parse("Hyper+D"), Err("Hyper+D".into()));
        assert_eq!(parse("Ctrl+D,"), Err(String::new()));
        assert_eq!(Stroke::new(Mods::CTRL, Comma).to_string(), "Ctrl+,");
        assert_eq!(
            Stroke::new(Mods::ALT.with(Mods::SHIFT), Left).to_string(),
            "Alt+Shift+←"
        );
        assert_eq!(Stroke::new(Mods::NONE, NumAdd).to_string(), "Num+");
    }

    #[test]
    fn find_prefers_exact_strokes_then_the_closest_held_modifiers() {
        let keymap = Bindings::default();
        let editor = [Context::Editor, Context::Global];
        assert_eq!(keymap.find(ctrl(b'D'), &editor), Some(Act::EditDuplicate));
        // Лишние модификаторы не мешают: Ctrl+Shift+D дублирует, Shift+Enter - новая строка.
        let shifted = Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D'));
        assert_eq!(keymap.find(shifted, &editor), Some(Act::EditDuplicate));
        assert_eq!(
            keymap.find(Stroke::new(Mods::SHIFT, Enter), &editor),
            Some(Act::EditNewline)
        );
        // Точное совпадение важнее: Ctrl+Shift+Z - повтор, а не отмена.
        let redo = Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'Z'));
        assert_eq!(keymap.find(redo, &editor), Some(Act::EditRedo));
        // Из нестрогих - с наибольшим числом совпавших: Ctrl+Alt+Shift+Z - повтор.
        let all = Stroke::new(Mods(7), Letter(b'Z'));
        assert_eq!(keymap.find(all, &editor), Some(Act::EditRedo));
        assert_eq!(keymap.find(ctrl(b'Q'), &editor), None);
        // Ближний контекст важнее: ↑ при подсказке параметров - перегрузка.
        let up = Stroke::new(Mods::NONE, Up);
        let signature = [Context::Signature, Context::Editor, Context::Global];
        assert_eq!(keymap.find(up, &signature), Some(Act::SignaturePrev));
        assert_eq!(keymap.find(up, &editor), Some(Act::CaretUp));
        assert!(
            keymap
                .same(Stroke::new(Mods::NONE, Enter))
                .contains(&(Act::ListAccept, Context::Tree))
        );
    }

    #[test]
    fn overrides_take_strokes_from_defaults_and_refuse_what_they_cannot() {
        let mut keymap = Bindings::default();
        let alt_d = Stroke::new(Mods::ALT, Letter(b'D'));
        assert_eq!(keymap.set(Act::EditDuplicate, vec![alt_d]), Ok(()));
        let editor = [Context::Editor, Context::Global];
        assert_eq!(keymap.find(ctrl(b'D'), &editor), None);
        assert_eq!(keymap.find(alt_d, &editor), Some(Act::EditDuplicate));
        assert!(keymap.changed(Act::EditDuplicate));
        // Пользовательское снимает умолчание другого действия в том же контексте.
        assert_eq!(keymap.set(Act::CodeSignature, vec![ctrl(b'B')]), Ok(()));
        assert_eq!(keymap.strokes(Act::CodeDefinition), []);
        assert_eq!(keymap.labels().get(Act::CodeDefinition), "");
        assert_eq!(keymap.labels().get(Act::CodeSignature), "Ctrl+B");
        assert_eq!(keymap.collisions(), []);
        // Два пользовательских в одном контексте - столкновение, работает первое.
        assert_eq!(
            keymap.set(Act::ViewWrap, vec![alt_d]),
            Err(Refusal::Collision {
                stroke: alt_d,
                context: Context::Editor,
                first: Act::EditDuplicate
            })
        );
        // Соседние контексты не мешают друг другу: Alt+D в дереве свободно.
        assert_eq!(keymap.set(Act::TreeNewFolder, vec![alt_d]), Ok(()));
        // Неизменяемое в том же контексте - отказ, во вложенном - перекрытие.
        let ctrl_left = Stroke::new(Mods::CTRL, Left);
        assert_eq!(
            keymap.set(Act::TreeNewFile, vec![Stroke::new(Mods::NONE, Left)]),
            Err(Refusal::Locked(
                Stroke::new(Mods::NONE, Left),
                Context::Tree
            ))
        );
        assert_eq!(keymap.set(Act::FileSave, vec![ctrl_left]), Ok(()));
        let overlap = (
            Context::Prompt,
            ctrl_left,
            Act::CaretWordLeft,
            Act::FileSave,
        );
        assert!(keymap.overlaps().contains(&overlap));
        assert!(keymap.overlaps().contains(&(
            Context::Editor,
            ctrl_left,
            Act::CaretWordLeft,
            Act::FileSave
        )));
        // Esc - всегда отмена; буква без Ctrl набирает текст; неизменяемое не назначается.
        let esc = Stroke::new(Mods::NONE, Esc);
        assert_eq!(
            keymap.set(Act::ViewZoomIn, vec![esc]),
            Err(Refusal::Locked(esc, Context::Viewer))
        );
        let q = Stroke::new(Mods::SHIFT, Letter(b'Q'));
        assert_eq!(
            keymap.set(Act::FindFile, vec![q]),
            Err(Refusal::Types(q, Context::Global))
        );
        assert_eq!(keymap.set(Act::ViewZoomIn, vec![q]), Ok(()));
        assert_eq!(
            keymap.set(Act::ListUp, vec![q]),
            Err(Refusal::Fixed(Act::ListUp))
        );
        // Список, равный умолчанию, снимает переопределение.
        assert_eq!(keymap.set(Act::EditDuplicate, vec![ctrl(b'D')]), Ok(()));
        assert!(!keymap.changed(Act::EditDuplicate));
        assert_eq!(act("edit.duplicate"), Some(Act::EditDuplicate));
        assert_eq!(act("edit.nope"), None);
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
