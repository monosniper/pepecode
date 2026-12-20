//! Интерфейс PepeCode: отрисовка окна (`paint`), данные, которые она получает от приложения,
//! и разбор Markdown для показа.
//! Логики приложения здесь нет: приложение передаёт состояние аргументами и читает карту
//! попаданий кадра.

pub mod blame;
pub mod draw;
pub mod git_status;
pub mod keys;
pub mod markdown;
#[cfg(feature = "measure")]
pub mod measure;
pub mod paint;
pub mod picture;
pub mod semantic;
pub mod syntax;
pub mod table;
pub mod text;
pub mod theme;
pub mod util;
