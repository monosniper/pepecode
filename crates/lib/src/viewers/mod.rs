//! Готовит к показу файлы, которые открываются не текстом (архивы, картинки, PDF, видео), и
//! предпросмотр таблиц, SVG и Markdown.

pub mod archive;
pub mod kind;
pub mod pdf;
pub mod picture;
pub mod preview;
pub mod preview_images;
pub mod video;
pub mod zoom;
