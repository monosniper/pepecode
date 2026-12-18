use std::{path::PathBuf, sync::Arc};

use pepe_lib::lang::diag::Problem;

use crate::exec::{Key, One, view::Point};

/// Замечания своих проверок к файлу; места - в символах, у открытого - к нынешнему тексту.
pub struct Checked;

impl Key for Checked {
    type Pub = One<super::Diag>;
    type Id = PathBuf;
    type Value = Arc<[Problem]>;
}

/// Замечания под указателем: у места текста или у отметки строки.
#[derive(Clone, Debug, PartialEq)]
pub struct FaultView {
    pub path: PathBuf,
    /// Точка окна, у которой встаёт подсказка.
    pub at: Point,
    /// Тексты замечаний через " · ".
    pub text: String,
    /// Среди них есть ошибка: текст красный.
    pub error: bool,
}

pub struct Fault;

impl Key for Fault {
    type Pub = One<super::Diag>;
    type Id = ();
    type Value = FaultView;
}
