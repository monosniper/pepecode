//! Всё, что зависит от операционной системы. Остальной код зовёт функции этого модуля и не знает,
//! какая под ним система: её программы, пути, библиотеки, `cfg(target_os)` и `std::os::*` встречаются,
//! кроме тестов, лишь здесь и в `crates/pepe/src/system`, а за этим следит `pepe-arch` (правило `Н7`).
//! Поддерживается Linux (`linux.rs` и `linux/`), на других системах функции, для которых нет крейта,
//! возвращают ошибку "не поддерживается" (`other.rs`). Чтобы поддержать ещё одну систему, достаточно
//! написать для неё те же функции. Общие части слоя - проверка окружения (`environment`), установка
//! недостающего (`requirements`) и выбор пакета (`packages.rs`) - систему тоже не знают.
//!
//! Что зависит от системы:
//! - директорию и место для файла выбирают в системном окне: на Linux его открывает
//!   xdg-desktop-portal через крейт `ashpd`, который отличает отказ пользователя от отсутствия
//!   портала, на Windows и macOS - крейт `rfd` (`choose_folder`, `choose_program`,
//!   `choose_save_path`); чего системе для этого не хватает, говорит сама ошибка;
//! - программы ставит менеджер пакетов: у каждой известной программы есть имя пакета (`package_of`),
//!   а из имён в описании сервера выбирается своё (`system_package`). Слой даёт готовую команду для
//!   показа или подсказку без команды (`install_hint`) и команду, которой пакет ставит сам редактор
//!   (`package_installer`); на Linux это apt и pkexec (`linux/packages.rs`);
//! - секреты хранит связка ключей (`secrets`): прочитать, записать, удалить, есть ли она и какая
//!   программа ей нужна; на Linux это `secret-tool` (`linux/secrets.rs`);
//! - команды пользователя выполняет командная оболочка (`shell`): запуск, запись слов, коды отказа,
//!   образец своей проверки и команды установки для терминала; на Linux это `sh` (`linux/shell.rs`);
//! - буфер обмена даёт дисплей окна (`SystemClipboard`), на Linux - Wayland;
//! - файл или ссылку программой по умолчанию открывает крейт `open` (`open`);
//! - в корзину убирает и из неё возвращает крейт `trash`: на Linux это корзина freedesktop, на
//!   Windows - системная, а на macOS возврата нет (`trash`, `restorer`);
//! - шрифты системы находит `fontdb` в каталогах шрифтов каждой ОС (`system_fonts`);
//! - за каталогами следит inotify (`Watcher`, `WatchScope`, `FileChange`);
//! - приоритет процесса понижает `nice` (`low_priority`);
//! - группу процессов создаёт `process_group`, просит завершиться сигнал TERM и убивает KILL
//!   (`own_group`, `terminate_group`, `kill_group`);
//!   жив ли процесс, отвечает сигнал 0 (`is_process_alive`);
//! - процесс заменяет себя другой программой через `exec` (`replace_process`);
//! - программы процессов читаются из `/proc/*/exe` (`running_programs`), их аргументы и каталоги -
//!   из `cmdline` и `cwd` там же (`running_commands`), свободное место на диске - `statvfs`
//!   (`free_space`);
//! - каталоги дома, настроек, состояния, кэша и данных определяются по XDG (`home`, `config`,
//!   `state`, `cache`, `data_home`, `data`), а в образце настроек показаны как `SHOWN_CONFIG` и
//!   `SHOWN_DATA`, в справке команды - как `SHOWN_STATE`;
//! - команды программ, поставленных для одного пользователя, лежат в `user_programs`, а программы,
//!   которых может не быть в `PATH`, ищутся в `program_directories`;
//! - местное время печатает `date` (`local_time`);
//! - пустой файл и вывод ошибок названы путями (`NULL_FILE`, `ERROR_OUTPUT_FILE`), а библиотеки
//!   грамматик кончаются на `LIBRARY_EXTENSION`;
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
//! Окно открывает `crates/pepe/src/system`: через Wayland (`winit` с `WindowAttributesExtWayland`,
//! `softbuffer` с фичей `wayland`). Программы, одинаковые на всех системах (`git`, `ssh`, `curl`,
//! `tar`, `ffmpeg`, `npm`, `cargo`), вызываются по имени из `PATH` где угодно.

mod desktop;
pub mod environment;
#[cfg(target_os = "linux")]
mod linux;
mod locale;
mod packages;
pub mod requirements;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(not(target_os = "linux"))]
mod other;
#[cfg(not(target_os = "linux"))]
use other as system;

use std::path::{Path, PathBuf};

use crate::text::UiText;

pub use desktop::{open, restorer, system_fonts, trash, trash_labels};
pub use locale::ui_language;
pub use packages::{PackageName, install_hint, system_package};
pub use system::{
    ERROR_OUTPUT_FILE, LIBRARY_EXTENSION, NULL_FILE, SHOWN_CONFIG, SHOWN_DATA, SHOWN_STATE, SYSTEM,
    SystemClipboard, Watcher, bytes, cache, choose_folder, choose_program, choose_save_path,
    config, copy_attributes, create_private_dir, data, data_home, ensure_private_dir, file_number,
    free_space, has_other_names, home, is_executable, is_process_alive, is_read_only, is_same_file,
    kill_group, local_time, low_priority, mode, non_blocking, open_in_place, os_str, os_string,
    own_group, owner_only, package_installer, package_of, program_directories, rename_new,
    replace_process, running_commands, running_programs, secrets, set_mode, sha256, shell, state,
    symlink, sync_volume, terminate_group, user_programs,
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

/// Образец своей проверки кода на языке командной оболочки.
#[derive(Clone, Copy, Debug)]
pub struct ScriptSample {
    /// Расширение файла без точки.
    pub extension: &'static str,
    /// Программа, которая выполняет файл.
    pub program: &'static str,
    /// Текст файла и подпись к кнопке, которая его создаёт.
    pub text: UiText,
    pub note: UiText,
}

/// Изменение на диске.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChange {
    pub path: PathBuf,
    /// Путь появился, пропал или переименован; иначе изменилось только содержимое.
    pub existence_changed: bool,
}
