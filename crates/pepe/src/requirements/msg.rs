pub use pepe_lib::platform::requirements::Purpose;

use crate::{
    config::view::Language,
    exec::{QuestionId, Reply, Responder, work},
    popup::msg::PopupAnswer,
    system::{InstallResult, Installable, Requirement},
};

/// О чём спрашивают.
#[derive(Clone, Debug)]
pub enum RequirementQuestion {
    /// Есть ли программы; чат спрашивает о своей команде из настроек.
    Programs {
        programs: Vec<&'static str>,
        purpose: Purpose,
    },
    /// Поставить программу: пользователь уже согласился, и окошка с вопросом нет.
    Install {
        program: &'static str,
        purpose: Purpose,
    },
    /// Можно ли готовить сервер языка: есть ли он сам, а если нет - разрешена ли установка и есть
    /// ли чем его ставить.
    Server(Language),
}

/// Ответ; если `Requirements` сброшен, приходит `Reply::ServiceReset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RequirementAnswer {
    /// Программа есть или её разрешено установить: можно продолжать.
    Present,
    /// Программа только что установлена: действие можно повторить.
    Installed,
    Declined,
}

#[derive(Debug)]
pub enum RequirementsMsg {
    Ask(RequirementQuestion, Responder<super::Requirements>),
    /// Вопрос отменён спросившим.
    Withdrawn(QuestionId),
    /// Раздел "Окружение" показан: если итога проверки нет, она запускается.
    ShowReport,
    /// Проверить снова.
    Recheck,
    /// Это поставлено мимо окошка: отметить найденным и проверить снова.
    MarkInstalled(Installable),
    /// Скопировать найденный путь или команду установки программы с этим номером.
    Copy(usize),
    /// Нажата строка раздела "Окружение" с этим номером в `view::requirement_rows`.
    Row(usize),
    CheckResult(work::Answer<Vec<Requirement>>),
    /// Нажат вариант окошка.
    DialogAnswered(Reply<PopupAnswer>),
    /// Установка с этим номером закончилась.
    Installed(u64, work::Answer<InstallResult>),
    Browsed(work::Answer<Result<(), String>>),
}
