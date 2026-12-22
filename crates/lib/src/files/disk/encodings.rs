//! Образец текста и его перевод в другие кодировки для тестов.

#[cfg(feature = "tests")]
pub mod tests {
    use std::fs;

    use pepe_core::{Buffer, Command, FileEncoding};

    /// Текст, кодировку которого `chardetng` узнаёт по байтам.
    pub const SAMPLE: &str = "Съешь же ещё этих мягких французских булок";

    /// Байты текста `text` в кодировке `encoding`.
    pub fn encoded(text: &str, encoding: FileEncoding) -> Vec<u8> {
        let dir = crate::infra::util::TempDir::new("encoded");
        let path = dir.join("text");
        fs::write(&path, text).unwrap();
        let mut editor = pepe_core::Editor::new(Buffer::open(&path).unwrap());
        editor.apply(Command::Encode(encoding));
        let mut bytes = Vec::new();
        editor.take_snapshot().write_to(&mut bytes).unwrap();

        bytes
    }
}
