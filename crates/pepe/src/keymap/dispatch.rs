//! Таблица клавиатуры (C26): слои сверху вниз, действие слоя -> сообщение владельцу; у владельца
//! без сообщений - мост старого пути (`App::keyed`).

use pepe_core::{Command, Motion};
use pepe_ui::keys::{Act, Context, KeyName, Mods};

use super::{Dispatch, EDITS, Keymap, LAYERS, below, chord, edit, found, msg::Press};
use crate::app::{Cx, Fx, Layer, Layers};
use crate::{
    chrome::notice::msg::NoticeMsg,
    chrome::popup::msg::{MenuKey, PopupMsg},
    config::msg::ConfigMsg,
    editor::panes::msg::{CloseAction, Closing, PanesMsg, Pick},
    editor::texts::msg::{On, ScrollAfter, TextsMsg},
    files::disk::msg::DiskMsg,
    files::msg::FilesMsg,
    guard::msg::GuardMsg,
    history::msg::HistoryMsg,
    lang::hints::msg::{Call, HintsMsg},
    paint::SearchToggle,
    project::welcome::Project,
    search::msg::{SearchKind, SearchMsg},
    search::prompt::msg::{PromptKey, PromptKind, PromptMsg},
    text::{Text, t},
    vcs::msg::VcsMsg,
};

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
        editor(&press, layers, cx, fx);
    }

    /// Действие, выбранное не клавишей (меню действий): строка таблицы слоя контекста, как у
    /// нажатия этого действия без модификаторов.
    fn act(&self, act: Act, context: Context, cx: &Cx, fx: &mut Fx<Keymap>) {
        let press = Press {
            stroke: None,
            modifier: false,
            text: None,
            repeat: false,
            act: Some(act),
        };
        match context {
            Context::Tree => tree(&press, Layers::default(), Layers::default(), cx, fx),
            _ => editor(&press, Layers::default(), cx, fx),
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
        Layer::KeysRecording | Layer::Keys | Layer::Completion => {
            old(Some(layer), press, below, fx)
        }
        Layer::Prompt => prompt(press, below, layers, cx, fx),
        Layer::Modal => modal(press, fx),
        Layer::Menu => menu(press, fx),
        Layer::Drag | Layer::Peek | Layer::PromptList if cancel => {
            old(Some(layer), press, below, fx)
        }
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
        Layer::Carets if cancel => apply(Command::SingleCaret, ScrollAfter::Reveal, fx),
        Layer::Setup | Layer::Welcome | Layer::Opening | Layer::Tree | Layer::Viewer
            if windowed(press, layers, cx, fx) =>
        {
            true
        }
        Layer::Setup => setup(press, below, cx, fx),
        Layer::Welcome => welcome(press, below, fx),
        Layer::Opening => opening(press, cx, fx),
        Layer::Tree => tree(press, below, layers, cx, fx),
        Layer::Viewer => viewer(press, below, fx),
        _ => false,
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

/// Клавиша открытого списка - ему.
fn menu(press: &Press, fx: &mut Fx<Keymap>) -> bool {
    fx.to(PopupMsg::Key(MenuKey {
        act: press.act,
        stroke: press.stroke,
        text: press.text.clone(),
        repeat: press.repeat,
        held: press.held(Mods::CTRL) || press.held(Mods::ALT),
        shift: press.held(Mods::SHIFT),
    }));

    true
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
fn apply(command: Command, scroll: ScrollAfter, fx: &mut Fx<Keymap>) -> bool {
    fx.to(TextsMsg::Apply {
        on: On::Shown,
        command,
        scroll,
    });

    true
}

fn peek(command: Command, scroll: ScrollAfter, fx: &mut Fx<Keymap>) -> bool {
    // мост: Т11в
    fx.legacy("правка предпросмотра", move |app| {
        app.edit_shown(command, scroll)
    });

    true
}

fn signature(fx: &mut Fx<Keymap>) -> bool {
    fx.to(HintsMsg::Signature(Call::Invoked));

    true
}

fn docs(raw: bool, fx: &mut Fx<Keymap>) -> bool {
    fx.to(HintsMsg::Docs { raw });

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

fn change(step: isize, fx: &mut Fx<Keymap>) -> bool {
    fx.to(VcsMsg::JumpToChange(step));

    true
}

fn save(fx: &mut Fx<Keymap>) -> bool {
    fx.to(GuardMsg::Save(None));

    true
}

fn choose(fx: &mut Fx<Keymap>) -> bool {
    fx.to(Project::Choose);

    true
}

fn find(kind: SearchKind, replace: bool, fx: &mut Fx<Keymap>) -> bool {
    fx.to(SearchMsg::Open { kind, replace });

    true
}

fn line(press: &Press, fx: &mut Fx<Keymap>) -> bool {
    match press.act {
        Some(act @ (Act::ListUp | Act::ListDown | Act::ListPageUp | Act::ListPageDown)) => {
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

fn dismiss(fx: &mut Fx<Keymap>) -> bool {
    fx.to(PromptMsg::Dismiss);

    true
}

/// Клавиша строки ввода (C17). Строка поиска в файле (слой `Search`) и по проекту (`Peek`):
/// открывшее её сочетание закрывает её, сочетание замены - поле замены, Alt с буквой -
/// переключатели поиска, стрелки и F3 в поле поиска в файле - ход по найденному. Копия и вставка
/// в поле, Enter и Esc над экраном настроек (поле значения настройки) - старым путём; сочетание
/// окна с Ctrl и Alt+1, которых нет у поля, - слоям ниже; остальное - строке.
fn prompt(press: &Press, below: Layers, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
    let global = found(press, Context::Global, false, cx);
    let (find, grep) = (layers.has(Layer::Search), layers.has(Layer::Peek));
    let ctrl = press.held(Mods::CTRL);
    let window = global.is_some_and(|act| ctrl || act == Act::PanelFiles);
    match (press.act, global) {
        (_, Some(Act::FindInFile)) if find => dismiss(fx),
        (_, Some(Act::FindProject)) if grep => dismiss(fx),
        (_, Some(Act::ReplaceInFile)) if find => toggle_replace(fx),
        (_, Some(Act::ReplaceProject)) if grep => toggle_replace(fx),
        (Some(act @ (Act::FindCase | Act::FindWord | Act::FindRegex)), _)
            if (find || grep) && !ctrl =>
        {
            search_switch(act, fx)
        }
        (Some(Act::ListDown | Act::FindNext), _) if find => jump(1, fx),
        (Some(Act::ListUp | Act::FindPrev), _) if find => jump(-1, fx),
        (Some(Act::EditCopy | Act::EditCut | Act::EditPaste), _) => {
            old(Some(Layer::Prompt), press, below, fx)
        }
        (Some(Act::CommonCancel | Act::ListAccept | Act::ListOpenAside), _)
            if layers.has(Layer::Setup) =>
        {
            old(Some(Layer::Prompt), press, below, fx)
        }
        (None | Some(Act::FindCase | Act::FindWord | Act::FindRegex), _) if window => false,
        _ => prompt_key(press, fx),
    }
}

fn prompt_key(press: &Press, fx: &mut Fx<Keymap>) -> bool {
    fx.to(PromptMsg::Key(PromptKey {
        act: press.act,
        text: press.text.clone(),
        repeat: press.repeat,
        mods: press.mods(),
    }));

    true
}

fn toggle_replace(fx: &mut Fx<Keymap>) -> bool {
    fx.to(PromptMsg::ToggleReplace);

    true
}

fn search_switch(act: Act, fx: &mut Fx<Keymap>) -> bool {
    let switch = match act {
        Act::FindCase => SearchToggle::Case,
        Act::FindWord => SearchToggle::Word,
        _ => SearchToggle::Regex,
    };
    fx.to(SearchMsg::Switch(switch));

    true
}

fn code_size(fx: &mut Fx<Keymap>) -> bool {
    fx.to(ConfigMsg::CodeSize { step: None });

    true
}

/// Сочетание окна над слоем, который держит клавиши: с Ctrl и Alt+1; под экраном
/// настроек закрытие вкладки и поиск в файле - о тексте под ним, ничего.
fn windowed(press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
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
            global(&press, layers, fx)
        }
        _ => false,
    }
}

fn welcome(press: &Press, below: Layers, fx: &mut Fx<Keymap>) -> bool {
    if press.act.is_some() {
        old(Some(Layer::Welcome), press, below, fx);
    }

    true
}

/// Сочетания окна; `false` - действие не их.
fn global(press: &Press, layers: Layers, fx: &mut Fx<Keymap>) -> bool {
    let (repeat, shift) = (press.repeat, press.held(Mods::SHIFT));
    match press.act {
        Some(Act::ProjectOpen) if !repeat => choose(fx),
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
        Some(
            Act::SettingsOpen
            | Act::SettingsConnections
            | Act::ViewPreview
            | Act::PanelFiles
            | Act::PathCopy
            | Act::PathCopyFromRoot
            | Act::PathCopyName,
        ) => old(None, press, layers, fx),
        _ => false,
    }
}

/// Действие показанного текста под слоем, который держит клавиши (экран настроек, открытие,
/// дерево): правка - отказ `refusal`, `silent` - ничего, работающее и под слоем - дальше.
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

fn setup(press: &Press, below: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
    // Переход и копирование - о тексте под экраном настроек.
    const SILENT: [Act; 3] = [Act::CodeDefinition, Act::CodeImplementation, Act::EditCopy];
    match press.act {
        Some(_) => old(Some(Layer::Setup), press, below, fx),
        None => under(press, Text::EditInSettings, &SILENT, cx, fx).unwrap_or(true),
    }
}

fn opening(press: &Press, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
    const SILENT: [Act; 2] = [Act::CodeDefinition, Act::CodeImplementation];
    match under(press, Text::EditWhileOpening, &SILENT, cx, fx) {
        Some(taken) => taken,
        None => notice(Text::EditWhileOpening, fx),
    }
}

/// Дерево: действия с файлами - `Files` (не при списке найденного), остальное - старый путь.
fn tree(press: &Press, below: Layers, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
    use Act::{EditRedo, EditUndo, TreeDelete, TreeNewFile, TreeNewFolder, TreeRename};
    match press.act {
        Some(
            act @ (TreeNewFile | TreeNewFolder | TreeRename | TreeDelete | EditUndo | EditRedo),
        ) if !layers.has(Layer::PromptList) => {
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

fn viewer(press: &Press, below: Layers, fx: &mut Fx<Keymap>) -> bool {
    match press.act {
        None | Some(Act::CommonCancel) => false,
        Some(_) => old(Some(Layer::Viewer), press, below, fx),
    }
}

/// Показанный текст - низ стека.
fn editor(press: &Press, layers: Layers, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
    if global(press, layers, fx) {
        return true;
    }
    let (ctrl, shift) = (press.held(Mods::CTRL), press.held(Mods::SHIFT));
    let command = match press.act {
        Some(Act::ViewWrap) if ctrl || shift => return true,
        Some(Act::FindNext) => return jump(1, fx),
        Some(Act::FindPrev) => return jump(-1, fx),
        Some(Act::CodeNextChange) => return change(1, fx),
        Some(Act::CodePrevChange) => return change(-1, fx),
        Some(Act::CodeSignature) => return signature(fx),
        Some(Act::NavBack) => return walk(true, fx),
        Some(Act::NavForward) => return walk(false, fx),
        Some(Act::DocsRaw) => return docs(true, fx),
        Some(Act::DocsRendered) => return docs(false, fx),
        Some(
            Act::CaretPageUp
            | Act::CaretPageDown
            | Act::CaretPageUpSelect
            | Act::CaretPageDownSelect,
        ) if layers.has(Layer::Peek) => {
            return old(Some(Layer::Editor), press, layers, fx);
        }
        Some(
            act @ (Act::CaretPageUp
            | Act::CaretPageDown
            | Act::CaretPageUpSelect
            | Act::CaretPageDownSelect),
        ) => {
            return page(act, cx, fx);
        }
        Some(act) => match edit(act, ctrl) {
            Some(command) => command,
            None if EDITOR_OLD.contains(&act) && !(press.repeat && REPEATLESS.contains(&act)) => {
                return old(Some(Layer::Editor), press, layers, fx);
            }
            None => return true,
        },
        None => match press.typed() {
            Some(text) => Command::Type(text.into()),
            None => return true,
        },
    };
    let scroll = match command {
        Command::SelectAll => ScrollAfter::Stay,
        _ => ScrollAfter::Reveal,
    };
    match layers.has(Layer::Peek) {
        true => peek(command, scroll, fx),
        false => apply(command, scroll, fx),
    }
}

/// Действия показанного текста старым путём.
const EDITOR_OLD: [Act; 8] = [
    Act::EditCopy,
    Act::EditCut,
    Act::EditPaste,
    Act::ViewWrap,
    Act::CodeDefinition,
    Act::CodeImplementation,
    Act::CodeUsages,
    Act::CodeFixes,
];

/// Удержание клавиши их не повторяет.
const REPEATLESS: [Act; 3] = [
    Act::CodeDefinition,
    Act::CodeImplementation,
    Act::CodeUsages,
];

/// Шаг по истории переходов назад (`backward`) или вперёд.
fn walk(backward: bool, fx: &mut Fx<Keymap>) -> bool {
    fx.to(HistoryMsg::Step { backward });

    true
}

/// Страница вверх или вниз: курсор и область просмотра вместе; без окна - ничего.
fn page(act: Act, cx: &Cx, fx: &mut Fx<Keymap>) -> bool {
    if cx.screen.width == 0 {
        return true;
    }
    let rows = crate::paint::page(cx.geometry.pane.0.height, cx.geometry.scale as f32);
    let sign = match act {
        Act::CaretPageUp | Act::CaretPageUpSelect => -1,
        _ => 1,
    };
    let lines = sign * rows as isize;
    let select = matches!(act, Act::CaretPageUpSelect | Act::CaretPageDownSelect);
    let command = Command::Move {
        motion: Motion::Lines(lines),
        select,
    };

    apply(command, ScrollAfter::Glide(lines as f64), fx)
}
