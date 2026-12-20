//! Замеры времени отрисовки для инструмента замеров (`pepe --measure`, feature `measure`):
//! кадр редактора на больших файлах и поднятые поверхности.

use pepe_core::{Buffer, Editor};

/// Редактор над текстом `content`, записанным во временный файл.
pub fn editor(content: &str) -> Editor {
    let path = std::env::temp_dir().join(format!("pepe-measure-{}.txt", std::process::id()));
    std::fs::write(&path, content).expect("временный файл замера");
    let buffer = Buffer::open(&path).expect("временный файл замера");
    std::fs::remove_file(&path).ok();

    Editor::new(buffer)
}
