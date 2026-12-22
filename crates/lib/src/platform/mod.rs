//! Всё, что зависит от операционной системы. Остальной код зовёт только этот модуль:
//! `cfg(target_os)` и `std::os::*` есть лишь здесь, реализация - в `linux.rs`, на других
//! системах функции без крейта отвечают ошибкой "не поддерживается" (`other.rs`).
//!
//! Поддерживается Linux. Зависит от системы:
//! - выбор папки - системный диалог крейтом `rfd`: на Linux xdg-desktop-portal, на Windows и
//!   macOS родной (`choose_folder`, `desktop.rs`);
//! - открыть файл или ссылку программой по умолчанию - крейт `open` (`open`);
//! - корзина и возврат из неё - крейт `trash`: на Linux корзина freedesktop, на Windows
//!   системная; macOS возврата не даёт (`trash`, `restore`);
//! - шрифты системы - `fontdb`: каталоги шрифтов каждой ОС (`system_fonts`);
//! - слежка за каталогами - inotify (`Watcher`, `Change`);
//! - низкий приоритет запуска - `nice` (`low_priority`); своя группа процессов и её
//!   убийство - `process_group`, `kill` (`own_group`, `kill_group`);
//! - каталоги дома, настроек, состояния, кэша и данных по XDG (`home`, `config`, `state`,
//!   `cache`, `data_home`, `data`);
//! - случайный UUID от ядра - `/proc/sys/kernel/random/uuid` (`uuid`);
//! - закрыт ли файл для записи - `access` (`is_read_only`);
//! - права файла, исполняемость, файл и каталог только для владельца, символьная ссылка
//!   (`mode`, `set_mode`, `owner_only`, `create_private_dir`, `symlink`);
//! - путь и его байты (`bytes`, `os_str`, `os_string`);
//! - имя системы для готовых сборок языковых серверов (`SYSTEM`) и проверка архива
//!   `sha256sum` (`sha256`).
//!
//! Что из этого есть на машине и как поставить недостающее - `environment::check_environment`.
//!
//! Вне модуля, но тоже только Linux: окно и буфер обмена - Wayland (`winit` с
//! `WindowAttributesExtWayland` в `app.rs`, `smithay-clipboard`, `softbuffer` с фичей
//! `wayland`). Программы `git`, `sh`, `env`, `curl`, `tar`, `ffmpeg` зовутся по имени из
//! `PATH`.

mod desktop;
pub mod environment;
#[cfg(target_os = "linux")]
mod linux;
pub mod requirements;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(not(target_os = "linux"))]
mod other;
#[cfg(not(target_os = "linux"))]
use other as system;

use std::path::PathBuf;

pub use desktop::{choose_folder, open, restore, system_fonts, trash};
pub use system::{
    SYSTEM, Watcher, bytes, cache, config, create_private_dir, data, data_home, home, is_read_only,
    kill_group, low_priority, os_str, os_string, own_group, owner_only, sha256, state, symlink,
    uuid,
};
#[cfg(feature = "tests")]
pub use system::{mode, set_mode};

/// Путь, которого коснулось изменение на диске.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChange {
    pub path: PathBuf,
    /// Путь появился, пропал или переименован, а не только переписан.
    pub existence_changed: bool,
}
