use std::{
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    process::{Command, Stdio},
};

/// Показывает системный диалог выбора каталога и ждёт ответа: вызывать не из UI-потока.
/// `None` - пользователь закрыл диалог, ничего не выбрав.
pub fn folder() -> Result<Option<PathBuf>, String> {
    let output = Command::new("zenity")
        .args(["--file-selection", "--directory", "--title=Открыть папку"])
        // Предупреждения GTK не должны попадать в терминал редактора.
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("диалог выбора папки: не удалось запустить zenity: {error}"))?;
    match output.status.code() {
        Some(0) => Ok(path(output.stdout)),
        // Отмена и закрытие диалога.
        Some(1) => Ok(None),
        code => Err(format!(
            "диалог выбора папки: zenity завершился с кодом {code:?}"
        )),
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
