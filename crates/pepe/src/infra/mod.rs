//! Общая обвязка: лог, кэш долгих ответов, граница паник, дочерние процессы, итоги фоновых потоков, рабочая очередь, буфер обмена, ссылки, имена файлов, мелочи.

#[macro_use]
pub(crate) mod log;
pub(crate) mod answers;
pub(crate) mod clipboard;
pub(crate) mod dirs;
pub(crate) mod guard;
pub(crate) mod process;
pub(crate) mod proxy;
pub(crate) mod url;
pub(crate) mod util;
pub(crate) mod work_queue;
