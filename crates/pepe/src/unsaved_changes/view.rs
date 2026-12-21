use crate::exec::{SinglePublisher, ViewType};

/// Есть, пока закрытие окна ждёт записи файлов.
pub struct ExitPending;

impl ViewType for ExitPending {
    type Publisher = SinglePublisher<super::UnsavedChanges>;
    type Id = ();
    type Value = ();
}
