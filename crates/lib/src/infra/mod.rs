//! Общие помощники: лог, граница паник, дочерние процессы, итоги фоновых потоков, буфер обмена,
//! ссылки, имена файлов, мелочи.

#[macro_use]
pub mod log;
pub mod clipboard;
pub mod dirs;
pub mod panics;
pub mod process;
pub mod proxy;
pub mod url;
pub mod util;
