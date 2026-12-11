//! Старый путь строк таблицы клавиш.

impl App {
    fn keyed(&mut self, layer: Option<Layer>) {
        match layer {
            None => self.global_key(),
            // мост: Т2а
            Some(Layer::Menu) => self.menu_key(),
            // мост: Т1а
            Some(Layer::Modal) => self.modal_key(),
            Some(_) => {}
        }
    }

    fn global_key(&mut self) {
        match self.act {
            // мост: Т2а, Т2б
            Some(Act::FileSave) => self.save(),
            Some(Act::FindFile) => self.find(),
            _ => {}
        }
    }
}
