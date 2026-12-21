use crate::exec::{SinglePublisher, ViewType};

/// Есть, пока закрытие окна ждёт записи файлов.
pub struct ExitPending;

impl ViewType for ExitPending {
    type Publisher = SinglePublisher<super::Guard>;
    type Id = ();
    type Value = ();
}
