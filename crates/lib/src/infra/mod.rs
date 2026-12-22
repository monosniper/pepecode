//! Общие помощники: журнал, перехват паник, дочерние процессы, отправка итогов фоновых потоков,
//! буфер обмена, ссылки, имена файлов.

#[macro_use]
pub mod log;
pub mod clipboard;
pub mod dirs;
pub mod panics;
pub mod process;
pub mod proxy;
pub mod url;
pub mod util;
