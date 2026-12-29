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

use crate::{
    infra::{failure::Failure, process},
    platform::package_of,
    text::{Phrase, Wording},
};

/// Неудача внешней программы `program`. Если программы нет, назван системный пакет, который её
/// ставит.
fn program_error(error: impl Into<Failure>, program: &str) -> Failure {
    let failure = error.into();
    let text = match (package_of(program), failure.text) {
        (Some(package), _) if process::tool(program, Path::new("")).is_none() => {
            Phrase::NeedPackage {
                program: program.into(),
                package: package.into(),
            }
            .into()
        }
        // Программа запущена через `nice`: отказала она, а не он.
        (_, Wording::Phrase(Phrase::ProgramFailed(_))) => {
            Phrase::ProgramFailed(program.into()).into()
        }
        (_, text) => text,
    };

    Failure {
        text,
        detail: failure.detail,
    }
}
