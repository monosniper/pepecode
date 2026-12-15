//! Эффекты и факты.

use std::path::PathBuf;
use std::sync::Arc;

use pepe_core::Change;
use pepe_ui::keys::Mods;
use pepe_ui::paint::Target;
use pepe_ui::Picture;
use winit::window::ResizeDirection;

use crate::config::msg::SettingsDiff;
use pepe_lib::config::settings::Settings;
use crate::editor::texts::msg::{Caret, Doc, Placement, TextsState};
use crate::files::disk::msg::DiskEventBatch;
use crate::layout::msg::Split;

pub(crate) enum Effect {
    To(Msg),
    Fact(Fact, Audience),
    Redraw,
    Spawn(&'static str, Job, Keep),
    Window(WindowOp),
    Paint(PaintOp),
}

pub(crate) enum Audience {
    All,
    Only(Part),
}

pub(crate) enum Keep {
    Detach,
    JoinOnExit,
}

pub(crate) enum WindowOp {
    Exit,
    Launch { root: PathBuf, base: Option<String>, label: Option<String> },
    Title(String),
    DragResize(ResizeDirection),
    DragMove,
    Minimize,
    ToggleMaximize,
}

pub(crate) enum PaintOp {
    Settings(Arc<Settings>),
    Fonts(FontBase),
    Favicon(Picture),
    Hover(Target),
    ForgetRows(PathBuf),
}

pub(crate) enum InputKind {
    Key,
    Button,
    Wheel,
    Move,
}

#[derive(Debug)]
pub(crate) enum Fact {
    Opened(Doc),
    Edited { doc: Doc, changes: Arc<[Change]> },
    Caret(Caret),
    Closed { path: PathBuf, dir_still_open: bool, placement: Option<Placement> },
    OpenFailed(PathBuf),
    Saved { path: PathBuf, state: u64, clean: bool },
    Resynced(TextsState),
    Shown { path: Option<PathBuf>, other: Option<PathBuf>, covered: bool },
    Moved(PathBuf, PathBuf),
    DiskChanged(DiskEventBatch, bool),
    ProjectClosing,
    ProjectOpened(PathBuf),
    Resync,
    Configured(Arc<Settings>, SettingsDiff),
    Laid(Split),
    Acted { input: InputKind },
    Focused(bool),
    Modifiers(Mods),
    PointerLeft,
    Resized,
    Frame,
    Drawn,
    Reset(Part),
}
