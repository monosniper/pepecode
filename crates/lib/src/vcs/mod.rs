//! Работа с git: запуск команд и разбор их вывода (`git`, `status`), защита от программ из настроек
//! репозитория (`config_overrides`), отчёт о подключениях и просмотр ветки в отдельном окне.

pub mod branch_review;
mod config_overrides;
pub mod connections;
pub mod git;
pub mod status;
