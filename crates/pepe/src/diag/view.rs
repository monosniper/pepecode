use std::{path::PathBuf, sync::Arc};

use pepe_lib::diag::Problem;

use crate::exec::{SinglePublisher, ViewType, view::Point};

/// Замечания своих проверок к файлу. Места - в символах; у открытого файла они относятся к
/// нынешнему тексту.
pub struct CheckProblems;

impl ViewType for CheckProblems {
    type Publisher = SinglePublisher<super::Diag>;
    type Id = PathBuf;
    type Value = Arc<[Problem]>;
}

/// Замечания под указателем: у места текста или у отметки строки.
#[derive(Clone, Debug, PartialEq)]
pub struct HoveredProblemView {
    pub path: PathBuf,
    /// Точка окна, у которой показывается подсказка.
    pub at: Point,
    /// Тексты замечаний через " · ".
    pub text: String,
    /// Есть ли среди них ошибка; тогда текст красный.
    pub is_error: bool,
}

pub struct HoveredProblem;

impl ViewType for HoveredProblem {
    type Publisher = SinglePublisher<super::Diag>;
    type Id = ();
    type Value = HoveredProblemView;
}
