//! Всё, что зависит от операционной системы. Остальной код обращается только к этому модулю:
//! `cfg(target_os)` и `std::os::*` встречаются, кроме тестов, лишь здесь. Поддерживается Linux
//! (`linux.rs`), на других системах функции, для которых нет крейта, возвращают ошибку "не
//! поддерживается" (`other.rs`).
//!
//! Что зависит от системы:
//! - директорию и место для файла выбирают в системном окне: на Linux его открывает
//!   xdg-desktop-portal через крейт `ashpd`, который отличает отказ пользователя от отсутствия
//!   портала, на Windows и macOS - крейт `rfd` (`choose_folder`, `choose_save_path`);
//! - файл или ссылку программой по умолчанию открывает крейт `open` (`open`);
//! - в корзину убирает и из неё возвращает крейт `trash`: на Linux это корзина freedesktop, на
//!   Windows - системная, а на macOS возврата нет (`trash`, `restore`);
//! - шрифты системы находит `fontdb` в каталогах шрифтов каждой ОС (`system_fonts`);
//! - за каталогами следит inotify (`Watcher`, `WatchScope`, `FileChange`);
//! - приоритет процесса понижает `nice` (`low_priority`);
//! - группу процессов создаёт `process_group`, просит завершиться сигнал TERM и убивает KILL
//!   (`own_group`, `terminate_group`, `kill_group`);
//!   жив ли процесс, отвечает сигнал 0 (`is_process_alive`);
//! - процесс заменяет себя другой программой через `exec` (`replace_process`);
//! - программы процессов читаются из `/proc/*/exe` (`running_programs`), свободное место на диске -
//!   `statvfs` (`free_space`);
//! - каталоги дома, настроек, состояния, кэша и данных определяются по XDG (`home`, `config`,
//!   `state`, `cache`, `data_home`, `data`);
//! - язык интерфейса, если он не выбран в настройках, - по `LC_ALL`, `LC_MESSAGES` и `LANG`
//!   (`ui_language`);
//! - закрыт ли файл для записи и можно ли его запустить, проверяет `access` (`is_read_only`,
//!   `is_executable`);
//! - права файлов и каталогов и символьные ссылки задаются средствами Unix (`mode`, `set_mode`,
//!   `owner_only`, `create_private_dir`, `ensure_private_dir`, `symlink`);
//! - владельца, права и расширенные атрибуты файла при записи сохраняют `copy_attributes`,
//!   `has_other_names`, `open_in_place`;
//! - открытие канала вместо файла не ждёт благодаря `O_NONBLOCK` (`non_blocking`);
//! - путь переводится в байты и обратно без потерь (`bytes`, `os_str`, `os_string`);
//! - готовая сборка языкового сервера выбирается по имени системы (`SYSTEM`), а её архив проверяет
//!   `sha256sum` (`sha256`).
//!
//! Что из этого есть на машине и как поставить недостающее, определяет
//! `environment::check_environment`.
//!
//! Вне модуля тоже есть код только для Linux: окно и буфер обмена работают через Wayland (`winit` с
//! `WindowAttributesExtWayland`, `smithay-clipboard`, `softbuffer` с фичей `wayland`), а программы
//! `git`, `sh`, `env`, `curl`, `tar`, `ffmpeg` вызываются по имени из `PATH`.

mod desktop;
pub mod environment;
#[cfg(target_os = "linux")]
mod linux;
mod locale;
pub mod requirements;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(not(target_os = "linux"))]
mod other;
#[cfg(not(target_os = "linux"))]
use other as system;

use std::path::{Path, PathBuf};

pub use desktop::{open, restore, system_fonts, trash};
pub use locale::ui_language;
pub use system::{
    SYSTEM, Watcher, bytes, cache, choose_folder, choose_program, choose_save_path, config,
    copy_attributes, create_private_dir, data, data_home, ensure_private_dir, file_number,
    free_space, has_other_names, home, is_executable, is_process_alive, is_read_only, is_same_file,
    kill_group, low_priority, mode, non_blocking, open_in_place, os_str, os_string, own_group,
    owner_only, rename_new, replace_process, running_programs, set_mode, sha256, state, symlink,
    sync_volume, terminate_group,
};
#[cfg(feature = "tests")]
pub use system::{attribute_value, fifo, permissions_are_enforced, set_attribute, socket};

/// Что показать в системном окне сохранения.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveDialog {
    /// Директория, с которой окно откроется; `None` - выбирает система.
    pub folder: Option<PathBuf>,
    /// Имя файла в поле окна.
    pub name: String,
}

impl SaveDialog {
    /// Окно для копии файла `path`: его директория и имя.
    pub fn for_file(path: &Path) -> SaveDialog {
        SaveDialog {
            folder: path.parent().map(Path::to_owned),
            name: crate::infra::util::name(path),
        }
    }
}

/// О чём сообщает слежка за каталогом.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WatchScope {
    /// Только о том, что переименован он сам. Перемены внутри него поток слежки не будят.
    Location,
    /// Обо всём, что лежит прямо в нём, и о нём самом.
    Contents,
}

/// Изменение на диске.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChange {
    pub path: PathBuf,
    /// Путь появился, пропал или переименован; иначе изменилось только содержимое.
    pub existence_changed: bool,
}
