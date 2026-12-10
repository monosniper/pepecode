//! Сообщения Layout.

#[derive(Debug)]
pub(crate) struct Split {
    pub(crate) panel: f32,
    pub(crate) project: bool,
    pub(crate) zoom: f32,
    pub(crate) blame_width: f32,
    pub(crate) share: f32,
}
