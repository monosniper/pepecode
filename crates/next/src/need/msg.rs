pub use pepe_lib::platform::needs::Purpose;

use crate::{
    config::view::Language,
    exec::{AskId, Asker, Reply, work},
    popup::msg::Picked,
    world::{Installed, Requirement},
};

/// О чём спрашивают.
#[derive(Clone, Debug)]
pub enum Question {
    /// Есть ли программы; чат спрашивает о своей команде из настроек.
    Programs {
        programs: Vec<&'static str>,
        purpose: Purpose,
    },
    /// Можно ли готовить сервер языка: пакет, разрешение ставить, инструменты установки.
    Server(Language),
}

/// Ответ; `Reply::Gone` - `Need` сброшен, вопрос забыт.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// Есть или разрешено: делать сейчас.
    Present,
    /// Поставлено: делать снова.
    Installed,
    /// Отказ.
    Dropped,
}

#[derive(Debug)]
pub enum NeedMsg {
    Ask(Question, Asker<super::Need>),
    /// Вопрос снят спросившим.
    Withdrawn(AskId),
    /// Раздел окружения показан: итога проверки нет - проверка.
    Survey,
    /// Проверить снова.
    Recheck,
    /// Строка нужного с этим номером - в буфер обмена: найденный путь или команда установки.
    Copy(usize),
    Surveyed(work::Answer<Vec<Requirement>>),
    /// Нажат вариант окошка.
    Picked(Reply<Picked>),
    /// Установка с этим номером кончилась.
    Installed(u64, work::Answer<Installed>),
    /// Текст в буфере обмена; что сказать в строке статуса.
    Copied(Option<String>, work::Answer<Result<(), String>>),
    Browsed(work::Answer<Result<(), String>>),
}
