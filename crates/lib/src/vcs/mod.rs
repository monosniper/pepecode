//! Работа с git: служебные команды и разбор их вывода (`git`, `status`), команды по просьбе
//! пользователя (`user_command`), содержимое файлов из истории (`objects`), ветки и состояние
//! репозитория (`repository`), ответы сервера (`remote`), защита от программ из настроек
//! репозитория (`config_overrides`), отчёт о подключениях и просмотр ветки в отдельном окне.

pub mod branch_review;
mod config_overrides;
pub mod connections;
pub mod git;
pub mod history;
pub mod objects;
pub mod points;
pub mod remote;
pub mod repository;
pub mod status;
pub mod user_command;
