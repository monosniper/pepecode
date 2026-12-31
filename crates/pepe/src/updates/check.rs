//! Работа проверки: скачивает описание последнего выпуска или берёт сохранённое недавней проверкой.

use std::path::{Path, PathBuf};

use pepe_lib::updates::{SignedDescription, Version, local_time::LocalTime};

use super::{
    msg::{CheckResult, CheckedUpdate},
    view::MIN_CHECK_INTERVAL,
};
use crate::system::System;

/// Файлы каталога состояния: когда получено описание, оно само и его подпись, отложенная версия.
const TIME_FILE: &str = "updates/checked";
const DESCRIPTION_FILE: &str = "updates/latest.json";
const SIGNATURE_FILE: &str = "updates/latest.json.minisig";
const POSTPONED_FILE: &str = "updates/postponed";

fn read_file(system: &dyn System, name: &str) -> Option<Vec<u8>> {
    system.read_state(Path::new(name)).ok().flatten()
}

fn read_text(system: &dyn System, name: &str) -> Option<String> {
    String::from_utf8(read_file(system, name)?).ok()
}

/// Описание, полученное не раньше `MIN_CHECK_INTERVAL` назад, и когда. Время из будущего значит,
/// что часы переводили: такого описания нет.
fn recent(system: &dyn System, now: LocalTime) -> Option<(SignedDescription, LocalTime)> {
    let time = LocalTime::parse(&read_text(system, TIME_FILE)?)?;
    let age = now.seconds.checked_sub(time.seconds)?;
    if age >= MIN_CHECK_INTERVAL.as_secs() {
        return None;
    }
    let signed = SignedDescription {
        json: read_file(system, DESCRIPTION_FILE)?,
        signature: read_file(system, SIGNATURE_FILE)?,
    };

    Some((signed, time))
}

/// Проверяет, какая версия выпущена последней. По просьбе пользователя (`is_requested`) описание
/// всегда качается заново.
pub(super) fn check(system: &dyn System, is_requested: bool) -> CheckResult {
    let now = system.local_time();
    let result = |description, at| {
        Ok(Box::new(CheckedUpdate {
            description,
            linked_version: system.linked_version(),
            postponed: postponed(system),
            at,
            now,
        }))
    };
    if !is_requested
        && let Some((signed, time)) = now.and_then(|now| recent(system, now))
        && let Ok(description) = system.open_description(&signed)
    {
        return result(description, Some(time));
    }
    let signed = system.fetch_description()?;
    let description = system.open_description(&signed)?;
    if let Some(now) = now {
        let file = |name: &str, bytes: Vec<u8>| (PathBuf::from(name), bytes);
        system.write_state(&[
            file(DESCRIPTION_FILE, signed.json),
            file(SIGNATURE_FILE, signed.signature),
            file(TIME_FILE, now.to_string().into_bytes()),
        ]);
    }

    result(description, now)
}

/// Версия, плашку о которой убрали: сама она больше не всплывает.
pub(super) fn postponed(system: &dyn System) -> Option<Version> {
    Version::parse(read_text(system, POSTPONED_FILE)?.trim()).ok()
}

/// Записывает, что плашку о версии `version` убрали. Более новая, отложенная в другом окне,
/// остаётся.
pub(super) fn store_postponed(system: &dyn System, version: &Version) {
    system.update_state(Path::new(POSTPONED_FILE), &|content| {
        let stored = std::str::from_utf8(content).ok();
        let stored = stored.and_then(|text| Version::parse(text.trim()).ok());
        let newest = stored.as_ref().max(Some(version)).unwrap_or(version);

        newest.to_string().into_bytes()
    });
}
