//! Системный диалог выбора папки.

use crate::text::{Phrase, Text, t};
use std::{
    ffi::OsString,
    fs,
    io::{self, Read},
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

/// Предел ответа диалога (выбранный путь), байт.
const CHOSEN: u64 = 64 << 10;

/// Системный диалог выбора каталога: отдельный процесс `zenity`.
#[derive(Clone, Default)]
pub struct Chooser {
    shown: Arc<Mutex<DialogState>>,
}

#[derive(Default)]
struct DialogState {
    /// Процесс показанного диалога.
    dialog: Option<Child>,
    /// Редактор закрывается: диалог не показывается.
    closed: bool,
}

impl Chooser {
    /// Показывает диалог и ждёт ответа: вызывать не из UI-потока.
    /// `None` - каталог не выбран: диалог закрыт или `close` убрал его.
    pub fn ask(&self) -> Result<Option<PathBuf>, String> {
        // Процесс запускается под замком: `close` между запуском и записью его упустил бы.
        let mut shown = self.shown.lock().map_err(|error| error.to_string())?;
        if shown.closed {
            return Ok(None);
        }
        let mut dialog = Command::new("zenity")
            .args(["--file-selection", "--directory"])
            .arg(format!("--title={}", t(Text::OpenFolder)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            // Предупреждения GTK не должны попадать в терминал редактора.
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => t(Text::NoZenity).into(),
                _ => Phrase::FolderDialogFailed(&error).to_string(),
            })?;
        let stdout = dialog.stdout.take();
        shown.dialog = Some(dialog);
        drop(shown);
        let mut output = Vec::new();
        let read = stdout.map(|stdout| stdout.take(CHOSEN).read_to_end(&mut output));
        let dialog = (self.shown.lock().ok()).and_then(|mut shown| shown.dialog.take());
        let chosen = match (dialog.map(|mut dialog| dialog.wait()), read) {
            (Some(Ok(status)), Some(Ok(_))) if status.success() => path(output),
            _ => None,
        };

        // Коды возврата zenity переопределяются окружением, а для места без локального пути
        // он печатает мусор: выбранным считается только существующий каталог с полным путём.
        // Путь приводится к каноническому, как путь из командной строки.
        let chosen = chosen.filter(|path| path.is_absolute());

        Ok(chosen
            .and_then(|path| fs::canonicalize(path).ok())
            .filter(|path| path.is_dir()))
    }

    /// Редактор закрывается: показанный диалог убирается, иначе его окно осталось бы висеть,
    /// а ещё не показанный не показывается.
    pub fn close(&self) {
        let Ok(mut shown) = self.shown.lock() else {
            return;
        };
        shown.closed = true;
        if let Some(mut dialog) = shown.dialog.take() {
            // Ошибка означает, что диалог уже закрылся сам.
            let _ = dialog.kill();
            let _ = dialog.wait();
        }
    }
}

/// Путь из вывода диалога: одна строка с переводом строки в конце.
fn path(mut output: Vec<u8>) -> Option<PathBuf> {
    if output.last() == Some(&b'\n') {
        output.pop();
    }

    (!output.is_empty()).then(|| OsString::from_vec(output).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_is_the_output_without_its_line_break() {
        assert_eq!(
            path(b"/home/u/code\n".to_vec()),
            Some("/home/u/code".into())
        );
        assert_eq!(path(b"/a b/\xff\n".to_vec()).unwrap().as_os_str().len(), 6);
        assert_eq!(path(b"\n".to_vec()), None);
        assert_eq!(path(Vec::new()), None);
    }
}
