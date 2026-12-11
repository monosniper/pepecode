//! Вход `Files` объявлен вне `msg.rs`: корень К13 - по `type Msg`, не по имени файла.

use std::rc::Rc;

enum Command {
    Count(Rc<u8>),
}

impl Component for Files {
    type Msg = Command;
}

#[cfg(test)]
mod tests {
    #[test]
    fn reset_after_panic_files() {
        let mut h = Scene::new().build(Order::Forward);
        h.panic_in(Part::Files, Step::Msg("Count"));
    }
}
