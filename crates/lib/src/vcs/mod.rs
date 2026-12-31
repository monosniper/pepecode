//! Работа с git: служебные команды и разбор их вывода (`git`, `status`), команды по просьбе
//! пользователя (`user_command`), содержимое файлов из истории (`objects`), ветки и состояние
//! репозитория (`repository`), удалённые репозитории (`remotes`) и ответы их серверов (`remote`),
//! защита от программ из настроек репозитория (`config_overrides`), подмодули (`submodules`) и файлы
//! LFS (`lfs`), остановка команд (`stop`), недописанное обновление ветки (`unfinished_update`), отчёт о подключениях и просмотр ветки в отдельном окне.

mod config_overrides;
pub mod connections;
pub mod git;
pub mod history;
pub mod lfs;
pub mod merge_requests;
pub mod objects;
pub mod points;
pub mod remote;
pub mod remotes;
pub mod repository;
pub mod review_copies;
mod review_dependencies;
pub mod status;
pub mod stop;
pub mod submodules;
pub mod tokens;
pub mod unfinished_update;
pub mod user_command;
