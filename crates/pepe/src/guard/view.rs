use crate::exec::{Key, One};

/// Есть, пока закрытие окна ждёт записи файлов.
pub struct Quitting;

impl Key for Quitting {
    type Pub = One<super::Guard>;
    type Id = ();
    type Value = ();
}
