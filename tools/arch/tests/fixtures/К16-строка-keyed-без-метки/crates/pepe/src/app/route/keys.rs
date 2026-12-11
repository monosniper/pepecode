//! Старый путь строк таблицы клавиш.

impl App {
    fn keyed(&mut self, layer: Option<Layer>) {
        match layer {
            None => self.global_key(),
            Some(Layer::Menu) => self.menu_key(),
            Some(_) => {}
        }
    }

    fn global_key(&mut self) {
        match self.act {
            // мост: Т2а
            Some(Act::FileSave) => self.save(),
            _ => {}
        }
    }
}
