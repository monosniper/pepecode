//! Файлы: запись на диск, кодировка, панель файлов, создание, перенос, удаление, отмена действий с файлами, изменения на диске.

use winit::event_loop::ActiveEventLoop;

use crate::app::{App, FileEvent};
pub(crate) mod disk_changes;
pub(crate) mod encodings;
pub(crate) mod file_moves;
pub(crate) mod file_ops;
pub(crate) mod file_undo;
pub(crate) mod files_panel;
pub(crate) mod panel_view;
pub(crate) mod save;
pub(crate) mod save_and_close;
mod state;

pub(crate) use state::{FileOps, Files};

impl App {
    /// Событие файлов: чтение, запись, перемены на диске.
    pub(crate) fn on_file(&mut self, event: FileEvent, event_loop: &ActiveEventLoop) {
        match event {
            FileEvent::Loaded(Ok(buffer)) => self.show(buffer),
            FileEvent::Loaded(Err((path, message))) => return self.not_loaded(&path, message),
            FileEvent::Listed(dir, Ok(entries), _) => self.dir_listed(dir, entries),
            FileEvent::Listed(_, Err(message), _) => return self.fail(message),
            FileEvent::Disk(paths, lost) => return self.disk_changed(paths, lost),
            FileEvent::Rechecked(path, state, outcome) => {
                return self.rechecked(path, state, outcome);
            }
            FileEvent::Restored(Ok(buffer), state, stamp) => {
                return self.reloaded(buffer, state, stamp, true);
            }
            FileEvent::Restored(Err(error), ..) => return self.fail(error),
            FileEvent::StampRead(path, stamp) => return self.file_ops.stamp_read(path, stamp),
            FileEvent::FileOp(Ok(result)) => return self.file_op_done(result),
            FileEvent::FileOp(Err(error)) => return self.refused(error),
            FileEvent::Saved(saved) => {
                let failure = self.saved(saved);
                let failed = failure.is_some();
                let next = self.guard.saved(failure, self.tabs.any_dirty());
                self.follow(next, event_loop);
                self.close_saved(failed);
            }
        }
        self.redraw();
    }
}
