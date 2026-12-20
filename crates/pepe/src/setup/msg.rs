use crate::{
    exec::{Reply, work::Answer},
    popup::msg::Picked,
    world::Pasted,
};

#[derive(Debug)]
pub enum SetupMsg {
    /// Ctrl+, (с `connections` - Ctrl+Shift+,, раздел "Подключения"): закрыт - открыть, открыт -
    /// закрыть.
    Toggle { connections: bool },
    /// Отчёт о подключениях: строки.
    Reported(Answer<Vec<String>>),
    /// Прочитанное из буфера обмена - в поле.
    Pasted(Pasted),
    /// Ответ окошка "Сбросить все сочетания?".
    Reset(Reply<Picked>),
}
