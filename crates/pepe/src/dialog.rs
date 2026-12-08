//! Системный диалог выбора папки.

mod portal;

use std::{
    ffi::OsString,
    fs,
    io::{self, Read},
    os::unix::{ffi::OsStringExt, net::UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

/// Системный диалог выбора каталога: `xdg-desktop-portal`, без него - процесс `zenity`.
#[derive(Clone, Default)]
pub struct Chooser {
    shown: Arc<Mutex<Shown>>,
}

#[derive(Default)]
struct Shown {
    dialog: Option<Dialog>,
    /// Редактор закрывается: диалог не показывается.
    closed: bool,
}

/// Показанный диалог.
enum Dialog {
    /// Связь с шиной и путь объекта запроса портала.
    Portal {
        bus: UnixStream,
        request: Option<String>,
    },
    Zenity(Child),
}

impl Chooser {
    /// Показывает диалог и ждёт ответа: вызывать не из UI-потока.
    /// `None` - каталог не выбран: диалог закрыт или `close` убрал его.
    pub fn ask(&self) -> Result<Option<PathBuf>, String> {
        let chosen = match portal::choose(&self.shown) {
            portal::Portal::Chosen(chosen) => chosen,
            portal::Portal::Broken(error) => return Err(error),
            portal::Portal::Absent => self.zenity()?,
        };

        // Выбранным считается только существующий каталог с полным путём,
        // путь приводится к каноническому, как путь из командной строки.
        Ok(chosen
            .filter(|path| path.is_absolute())
            .and_then(|path| fs::canonicalize(path).ok())
            .filter(|path| path.is_dir()))
    }

    fn zenity(&self) -> Result<Option<PathBuf>, String> {
        // Процесс запускается под замком: `close` между запуском и записью его упустил бы.
        let mut shown = self.shown.lock().map_err(|error| error.to_string())?;
        if shown.closed {
            return Ok(None);
        }
        let mut dialog = Command::new("zenity")
            .args(["--file-selection", "--directory", "--title=Открыть папку"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            // Предупреждения GTK не должны попадать в терминал редактора.
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => {
                    "не найден zenity: установите его или запустите pepe <каталог>".into()
                }
                _ => format!("диалог выбора папки: {error}"),
            })?;
        let stdout = dialog.stdout.take();
        shown.dialog = Some(Dialog::Zenity(dialog));
        drop(shown);
        let mut output = Vec::new();
        let read = stdout.map(|mut stdout| stdout.read_to_end(&mut output));
        let dialog = (self.shown.lock().ok()).and_then(|mut shown| shown.dialog.take());

        // Коды возврата zenity переопределяются окружением, а для места без локального пути
        // он печатает мусор: вывод проверяет `ask`.
        Ok(match (dialog, read) {
            (Some(Dialog::Zenity(mut dialog)), Some(Ok(_))) => (dialog.wait())
                .is_ok_and(|status| status.success())
                .then(|| path(output))
                .flatten(),
            _ => None,
        })
    }

    /// Редактор закрывается: показанный диалог убирается, иначе его окно осталось бы висеть,
    /// а ещё не показанный не показывается.
    pub fn close(&self) {
        let Ok(mut shown) = self.shown.lock() else {
            return;
        };
        shown.closed = true;
        match shown.dialog.take() {
            // Ошибка означает, что диалог уже закрылся сам.
            Some(Dialog::Zenity(mut dialog)) => {
                let _ = dialog.kill();
                let _ = dialog.wait();
            }
            Some(Dialog::Portal { bus, request }) => portal::close(&bus, request.as_deref()),
            None => {}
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
