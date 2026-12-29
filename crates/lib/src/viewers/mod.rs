//! Готовит к показу файлы, которые открываются не текстом (архивы, картинки, PDF, видео), и
//! предпросмотр таблиц, SVG и Markdown.

pub mod archive;
pub mod kind;
pub mod markdown_page;
pub mod pdf;
pub mod picture;
pub mod preview;
pub mod preview_images;
pub mod video;
pub mod zoom;

use std::path::Path;

use crate::infra::process;
use crate::platform::package_of;
use crate::text::Phrase;

/// Ошибка запуска внешней программы `program`. Если программы нет, дополняется названием системного
/// пакета, который её ставит.
fn program_error(error: String, program: &str) -> String {
    match package_of(program) {
        Some(package) if process::tool(program, Path::new("")).is_none() => Phrase::NeedPackage {
            error: &error,
            package,
        }
        .to_string(),
        _ => error,
    }
}
