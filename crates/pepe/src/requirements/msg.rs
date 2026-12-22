pub use pepe_lib::platform::requirements::Purpose;

use crate::{
    config::view::Language,
    exec::{QuestionId, Reply, Responder, work},
    popup::msg::PopupAnswer,
    system::{InstallResult, Requirement},
};

/// О чём спрашивают.
#[derive(Clone, Debug)]
pub enum RequirementQuestion {
    /// Есть ли программы; чат спрашивает о своей команде из настроек.
    Programs {
        programs: Vec<&'static str>,
        purpose: Purpose,
    },
    /// Можно ли готовить сервер языка: пакет, разрешение ставить, инструменты установки.
    Server(Language),
}

/// Ответ; `Reply::Gone` - `Requirements` сброшен, вопрос забыт.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RequirementAnswer {
    /// Есть или разрешено: делать сейчас.
    Present,
    /// Поставлено: делать снова.
    Installed,
    /// Отказ.
    Declined,
}

#[derive(Debug)]
pub enum RequirementsMsg {
    Ask(RequirementQuestion, Responder<super::Requirements>),
    /// Вопрос отменён спросившим.
    Withdrawn(QuestionId),
    /// Раздел окружения показан: итога проверки нет - проверка.
    ShowReport,
    /// Проверить снова.
    Recheck,
    /// Строка нужного с этим номером - в буфер обмена: найденный путь или команда установки.
    Copy(usize),
    /// Нажата строка раздела "Окружение" с этим номером среди `view::requirement_rows`.
    Row(usize),
    CheckResult(work::Answer<Vec<Requirement>>),
    /// Нажат вариант окошка.
    DialogAnswered(Reply<PopupAnswer>),
    /// Установка с этим номером кончилась.
    Installed(u64, work::Answer<InstallResult>),
    Browsed(work::Answer<Result<(), String>>),
}
