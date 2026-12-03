//! Разбор текста для предпросмотра справа в фоновом потоке: Markdown - в блоки документа,
//! CSV и TSV - в разметку таблицы. Отрисовка берёт готовое.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Sender},
    },
    thread,
};

use pepe_core::Snapshot;
use winit::event_loop::EventLoopProxy;

use crate::{
    app::Event,
    markdown::{self, Block},
    paint::{self, Shape},
};

/// Готовое для предпросмотра.
#[derive(Clone)]
pub enum Preview {
    Markdown(Arc<Vec<Block>>),
    Table(Arc<Shape>),
}

/// Поток разбора: просьба - файл и снимок его текста, ответ - событие `Event::Preview`. Из
/// накопившихся просьб о файле разбирается последняя.
pub fn worker(proxy: EventLoopProxy<Event>) -> Sender<(PathBuf, Snapshot)> {
    let (asks, queue) = mpsc::channel::<(PathBuf, Snapshot)>();
    thread::spawn(move || {
        while let Ok(first) = queue.recv() {
            let latest: HashMap<PathBuf, Snapshot> =
                std::iter::once(first).chain(queue.try_iter()).collect();
            for (path, text) in latest {
                let mut bytes = Vec::new();
                // Запись в память не отказывает.
                let _ = text.write_to(&mut bytes);
                let text = String::from_utf8_lossy(&bytes);
                let ready = match paint::is_table(&path) {
                    true => Preview::Table(Arc::new(paint::measure(&text))),
                    false => Preview::Markdown(Arc::new(markdown::blocks(&text))),
                };
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy.send_event(Event::Preview(path, ready)).is_err() {
                    return;
                }
            }
        }
    });

    asks
}
