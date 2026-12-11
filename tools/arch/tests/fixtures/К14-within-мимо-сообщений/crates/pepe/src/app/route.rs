//! Маршрутизатор старого пути.

impl App {
    fn opened(&mut self) {
        self.within(|parts| &mut parts.texts, |texts, fx| fx.redraw());
    }
}
