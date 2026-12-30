//! Загрузка архива версии программой `curl`.

use std::{
    ffi::OsStr,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use super::{Description, UpdateError};
use crate::{
    infra::{failure::Failure, process, process_log::ProcessLog},
    platform::{self, own_group},
    text::{Phrase, UiText},
};

/// Как часто сообщается ход загрузки и проверяется, нужна ли она ещё.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

/// Загрузка медленнее этой скорости в байтах в секунду столько секунд подряд считается обрывом.
/// Общего срока нет: на медленной связи архив качается долго.
const MIN_SPEED: &str = "1000";
const SLOW_TIME: &str = "60";

/// Во сколько раз распакованная версия вместе с архивом больше архива, с запасом.
const UNPACKED_RATIO: u64 = 6;

/// Код `curl`: ответ больше `--max-filesize`.
pub(super) const TOO_LARGE: i32 = 63;

pub(super) fn curl(find_program: &dyn Fn(&str) -> Option<PathBuf>) -> Result<PathBuf, UpdateError> {
    find_program("curl").ok_or(UpdateError::NoCurl)
}

/// Имя узла в адресе `url`, для показа.
fn host_of(url: &str) -> String {
    let address = url.split_once("://").map_or(url, |(_, rest)| rest);

    address.split('/').next().unwrap_or_default().into()
}

/// Что значит отказ `curl` с кодом `code` и сообщением `message` при загрузке `url`; без кода `curl`
/// прервал сигнал.
pub(super) fn refusal(code: Option<i32>, message: &str, url: &str) -> UpdateError {
    let last_line = message.trim().lines().last();
    match code {
        // Архив больше заявленного.
        Some(TOO_LARGE) => UpdateError::BadArchive,
        // Узел не нашёлся (5, 6), не ответил (7, 28, 52) или связь оборвалась (18, 55, 56).
        Some(5 | 6 | 7 | 18 | 28 | 52 | 55 | 56) => UpdateError::NoConnection(host_of(url)),
        Some(_) => UpdateError::Other(Failure::new(
            Phrase::ProgramFailed("curl".into()),
            last_line.unwrap_or_default(),
        )),
        None => UpdateError::Other(UiText::DownloadKilled.into()),
    }
}

/// Скачивает архив версии `description` в файл `file`. Раз в `PROGRESS_INTERVAL` отдаёт в `report`
/// число скачанных байт; когда `is_needed` ответит, что архив не нужен, завершает `curl`.
/// Незаконченный файл удаляется.
pub(super) fn download(
    description: &Description,
    file: &Path,
    find_program: &dyn Fn(&str) -> Option<PathBuf>,
    report: &dyn Fn(u64),
    is_needed: &dyn Fn() -> bool,
) -> Result<(), UpdateError> {
    let curl = curl(find_program)?;
    let directory = file.parent().unwrap_or(Path::new("."));
    if platform::free_space(directory)? < description.size.saturating_mul(UNPACKED_RATIO) {
        return Err(UpdateError::NoSpace);
    }
    let result = run_curl(&curl, description, file, report, is_needed).and_then(|()| {
        let sum = platform::sha256(file, process::LOCAL_TIMEOUT).map_err(UpdateError::Other)?;

        match sum.eq_ignore_ascii_case(&description.sha256) {
            true => Ok(()),
            false => Err(UpdateError::BadArchive),
        }
    });
    if result.is_err() {
        let _ = fs::remove_file(file);
    }

    result
}

fn run_curl(
    curl: &Path,
    description: &Description,
    file: &Path,
    report: &dyn Fn(u64),
    is_needed: &dyn Fn() -> bool,
) -> Result<(), UpdateError> {
    let max_size = description.size.to_string();
    let arguments: [&OsStr; 10] = [
        "-sSfL".as_ref(),
        "--speed-limit".as_ref(),
        MIN_SPEED.as_ref(),
        "--speed-time".as_ref(),
        SLOW_TIME.as_ref(),
        "--max-filesize".as_ref(),
        max_size.as_ref(),
        "-o".as_ref(),
        file.as_ref(),
        description.url.as_ref(),
    ];
    let mut command = Command::new(curl);
    command.args(arguments);
    let process_log = ProcessLog::start(&command);
    let mut child = own_group(&mut command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let downloaded_size = || fs::metadata(file).map_or(0, |metadata| metadata.len());
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if !is_needed() {
            process::end(child);
            process_log.into_iter().for_each(ProcessLog::stopped);

            return Err(UpdateError::Cancelled);
        }
        // Узел мог не назвать размер ответа, тогда предел `curl` не действует.
        if downloaded_size() > description.size {
            process::end(child);
            process_log.into_iter().for_each(ProcessLog::stopped);

            return Err(UpdateError::BadArchive);
        }
        report(downloaded_size());
        thread::sleep(PROGRESS_INTERVAL);
    };
    if let Some(process_log) = process_log {
        process_log.exited(status);
    }
    if status.success() {
        report(downloaded_size());

        return Ok(());
    }
    let mut message = String::new();
    if let Some(mut errors) = child.stderr.take() {
        // Без сообщения остаётся код выхода.
        let _ = errors.read_to_string(&mut message);
    }

    Err(refusal(status.code(), &message, &description.url))
}
