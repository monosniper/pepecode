//! Текст файлов у языкового сервера: открытие и правки - диапазоном, если сервер их принимает,
//! иначе целым текстом.

use std::path::PathBuf;

use lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, TextDocumentContentChangeEvent,
    TextDocumentItem, VersionedTextDocumentIdentifier,
    notification::{DidChangeTextDocument, DidOpenTextDocument},
};
use pepe_core::{Change, Snapshot};

use super::Service;
use crate::lang::syntax::Language;
use pepe_lib::lsp::{self, sync::ranged};

/// Отправляет серверу текст файла `file` из снимка `text`: открывает файл у сервера или сообщает
/// правку - диапазоном по правкам `joined` (как у `ranged`), если можно, иначе всем текстом.
pub(crate) fn send_text(
    service: &mut Service,
    file: PathBuf,
    language: Language,
    text: Snapshot,
    joined: impl FnOnce(u64, usize) -> Option<Change>,
) {
    let address = lsp::uri(&file);
    let revision = text.revision();
    match service.opened.get(&file).copied() {
        Some((known, version)) => {
            service.opened.insert(file, (revision, version + 1));
            let sync = service.abilities.sync;
            let (change, text) = match ranged(sync, known, &text, joined) {
                Some(change) => (change, None),
                None => {
                    let whole = TextDocumentContentChangeEvent {
                        range: None,
                        range_length: None,
                        text: String::new(),
                    };

                    (whole, Some((text, "/params/contentChanges/0/text")))
                }
            };
            let params = DidChangeTextDocumentParams {
                text_document: VersionedTextDocumentIdentifier::new(address, version + 1),
                content_changes: vec![change],
            };
            (service.server).notify::<DidChangeTextDocument>(params, text);
        }
        None => {
            service.opened.insert(file, (revision, 1));
            let document = TextDocumentItem::new(address, language.id().into(), 1, String::new());
            let text = Some((text, "/params/textDocument/text"));
            let params = DidOpenTextDocumentParams {
                text_document: document,
            };
            service.server.notify::<DidOpenTextDocument>(params, text);
        }
    }
}
