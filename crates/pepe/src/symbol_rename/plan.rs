//! План переименования: правки открытых текстов и готовые тексты закрытых файлов.

use std::{collections::HashMap, path::PathBuf};

use pepe_core::{Command, Editor, Snapshot};
use pepe_lib::{diag::fixes::edits_from_end, lsp::rename::FileEdits};
use pepe_ui::text::{Phrase, UiText, t};

use super::msg::{ClosedFile, RenamePlan, TextEdits};
use crate::{disk::msg::ClosedFileWrite, system::System};

impl RenamePlan {
    /// Раскладывает правки сервера: тексты `open_texts` правятся во вкладках, остальные файлы
    /// читаются с диска. Ошибка - файл, который не прочесть или не записать: тогда не правится
    /// ничего.
    pub(super) fn new(
        system: &dyn System,
        files: Vec<FileEdits>,
        open_texts: &HashMap<PathBuf, Snapshot>,
    ) -> Result<RenamePlan, String> {
        let mut plan = RenamePlan::default();
        for FileEdits { path, edits } in files {
            if let Some(snapshot) = open_texts.get(&path) {
                plan.texts.push(TextEdits {
                    path,
                    revision: snapshot.revision(),
                    edits: edits_from_end(snapshot, edits),
                });
                continue;
            }
            let (buffer, stamp) = system.read(&path, None).map_err(|error| {
                let (path, error) = (&path.display(), &error);

                Phrase::NotRead { path, error }.to_string()
            })?;
            // Текст такого файла пуст: правка записала бы пустой файл поверх него.
            if !buffer.is_supported() {
                let (path, error) = (&path.display(), &t(UiText::BinaryFile));

                return Err(Phrase::NotRead { path, error }.to_string());
            }
            let count = edits.len();
            let edits = edits_from_end(&buffer.snapshot(), edits);
            let mut editor = Editor::new(buffer);
            editor.apply(Command::ReplaceElsewhere(edits));
            let snapshot = editor.take_snapshot();
            if let Some(character) = snapshot.unencodable() {
                return Err(Phrase::Unencodable(&path.display(), character).to_string());
            }
            plan.closed.push(ClosedFile {
                write: ClosedFileWrite {
                    snapshot,
                    read_stamp: Some(stamp),
                },
                count,
            });
        }

        Ok(plan)
    }

    /// Файлы и число правок в каждом, по порядку путей.
    pub(super) fn files(&self) -> Vec<(PathBuf, usize)> {
        let texts = self.texts.iter();
        let texts = texts.map(|text| (text.path.clone(), text.edits.len()));
        let closed = self.closed.iter().map(ClosedFile::entry);
        let mut files: Vec<_> = texts.chain(closed).collect();
        files.sort();

        files
    }
}

impl ClosedFile {
    pub(super) fn entry(&self) -> (PathBuf, usize) {
        (self.write.snapshot.path().to_owned(), self.count)
    }
}
