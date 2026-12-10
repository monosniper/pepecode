//! Цикл событий.

mod ask;
mod effect;
mod parts;

pub(crate) struct App {
    parts: Parts,
    painter: Painter,
    window: Window,
    fuse: Fuse,
}

impl App {
    fn run(&mut self) {
        self.window.wait();
    }

    fn draw(&mut self) {
        self.painter.draw();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frame_without_input_makes_no_frame() {
        let app = App::new();
        assert!(app.parts.texts.count() == 0);
    }
}
