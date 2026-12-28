//! Интерфейс PepeCode: рисование окна (`draw`), данные, которые оно получает от приложения, тексты
//! интерфейса (`text`) и разбор Markdown для показа. Логики приложения здесь нет: состояние
//! передаётся аргументами, а что под точкой, говорят методы `under` раскладок.

pub mod blame;
pub mod draw;
pub mod git_status;
pub mod keys;
pub mod markdown;
#[cfg(feature = "measure")]
pub mod measure;
pub mod picture;
pub mod project_files;
pub mod semantic;
pub mod syntax;
pub mod table;
pub mod text;
pub mod theme;
pub mod util;
