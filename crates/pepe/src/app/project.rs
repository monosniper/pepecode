use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Instant,
};

use pepe_core::{Buffer, Editor, Entry};
use winit::event::MouseScrollDelta;

use super::{App, Event, TOUCHPAD_SPEED, WHEEL_LINES, layout};
use crate::paint;

const TAB_UNSAVED: &str =
    "в файле несохранённые правки: Ctrl+S - сохранить, закрыть ещё раз - закрыть без сохранения";

impl App {
    /// Читает каталог в фоновом потоке; содержимое приходит событием `Listed`.
    pub(super) fn list(&self, dir: PathBuf) {
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let listed = read(&dir).map_err(|error| format!("{}: {error}", dir.display()));
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Listed(dir, listed));
        });
    }

    /// Показывает файл во вкладке: открытый - сразу, иначе читает его в фоновом потоке,
    /// текст приходит событием `Loaded`.
    pub(super) fn open_file(&mut self, path: PathBuf) {
        if let Some(index) = self.tab_of(&path) {
            return self.activate(index);
        }
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let loaded =
                Buffer::open(&path).map_err(|error| format!("{}: {error}", path.display()));
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Loaded(loaded));
        });
    }

    /// Прочитанный файл встаёт новой вкладкой; файл, уже открытый за время чтения, не дублируется.
    pub(super) fn show(&mut self, buffer: Buffer) {
        let index = self.tab_of(buffer.path()).unwrap_or_else(|| {
            self.tabs.push(Editor::new(buffer));

            self.tabs.len() - 1
        });
        self.activate(index);
    }

    pub(super) fn tab_of(&self, path: &Path) -> Option<usize> {
        self.tabs
            .iter()
            .position(|editor| editor.buffer().path() == path)
    }

    pub(super) fn activate(&mut self, index: usize) {
        self.active = index;
        self.settle();
    }

    /// Следующая (`step` 1) или предыдущая (-1) вкладка по кругу.
    pub(super) fn cycle(&mut self, step: isize) {
        let count = self.tabs.len() as isize;
        if count > 0 {
            self.activate((self.active as isize + step).rem_euclid(count) as usize);
        }
    }

    /// Закрывает вкладку; первое закрытие файла с несохранёнными правками только предупреждает.
    pub(super) fn close(&mut self, index: usize) {
        let Some(editor) = self.tabs.get(index) else {
            return;
        };
        let warned = index == self.active && self.notice.as_deref() == Some(TAB_UNSAVED);
        if editor.is_dirty() && !warned {
            self.activate(index);

            return self.say(TAB_UNSAVED.into());
        }
        self.tabs.remove(index);
        self.active = after_close(self.active, index, self.tabs.len());
        self.settle();
    }

    /// Показан другой файл: всё, что относилось к прежнему, сбрасывается.
    fn settle(&mut self) {
        self.scroller.stop();
        self.sideways.stop();
        (self.dragging, self.grabbed, self.clicked) = (false, None, None);
        self.notice = None;
        self.guard.acted();
        self.shown = self.tabs.get(self.active).map_or(0.0, Editor::top);
        self.scrolled = None;
        self.hovered = self.over_bar();
        self.aim();
        self.painter.forget();
        self.blinked = Instant::now();
        self.redraw();
    }

    /// Нажатие в панели файлов: каталог раскрывается или сворачивается, файл открывается.
    pub(super) fn pick(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let (layout, scale) = (layout(window), window.scale_factor() as f32);
        let y = self.pointer.y + layout.pane.top as f64;
        let row = paint::tree_row(y, scale, &self.tree);
        match self.tree.nodes().get(row) {
            Some(node) if node.dir => {
                if let Some(dir) = self.tree.toggle(row).map(Path::to_owned) {
                    self.list(dir);
                }
                // Свёрнутый каталог мог оставить область просмотра ниже последней строки.
                let page = paint::tree_page(layout.panel.height, scale);
                self.tree.scroll(0.0, page);
                self.redraw();
            }
            Some(node) => self.open_file(node.path.clone()),
            None => {}
        }
    }

    /// Нажатие в полосе вкладок: вкладка показывается, нажатие на её знак закрытия закрывает её.
    pub(super) fn tab(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let scale = surface.window().scale_factor() as f32;
        match self.painter.tab_at(self.pointer.x, scale, &self.tabs) {
            Some((index, true)) => self.close(index),
            Some((index, false)) => self.activate(index),
            None => {}
        }
    }

    /// Колесо или тачпад над панелью файлов прокручивают дерево.
    pub(super) fn roll(&mut self, delta: MouseScrollDelta) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let scale = window.scale_factor() as f32;
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, along) => -f64::from(along) * WHEEL_LINES,
            MouseScrollDelta::PixelDelta(pixels) => {
                -pixels.y * TOUCHPAD_SPEED / paint::line_height(scale) as f64
            }
        };
        let page = paint::tree_page(layout(window).panel.height, scale);
        if self.tree.scroll(lines, page) {
            window.request_redraw();
        }
    }
}

/// Показанная вкладка после закрытия вкладки `closed`, когда вкладок осталось `left`:
/// та же, что была, а после закрытия показанной - её правая соседка или последняя.
fn after_close(active: usize, closed: usize, left: usize) -> usize {
    if closed < active || active == left {
        active.saturating_sub(1)
    } else {
        active
    }
}

fn read(dir: &Path) -> io::Result<Vec<Entry>> {
    fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;

            Ok(Entry {
                name: entry.file_name(),
                // Ссылка на каталог раскрывается как каталог.
                dir: entry.path().is_dir(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_a_tab_keeps_the_shown_file_or_moves_to_its_neighbour() {
        // Закрыта вкладка левее и правее показанной: показан тот же файл.
        assert_eq!(after_close(2, 0, 3), 1);
        assert_eq!(after_close(1, 3, 3), 1);
        // Закрыта показанная: её место занимает правая соседка, у последней - левая.
        assert_eq!(after_close(1, 1, 3), 1);
        assert_eq!(after_close(3, 3, 3), 2);
        assert_eq!(after_close(0, 0, 0), 0);
    }
}
