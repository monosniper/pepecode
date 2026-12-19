//! Хлебные крошки под редактором: путь к месту курсора по структуре файла (`Класс > метод`) из
//! ответа сервера на `textDocument/documentSymbol`; спрашивается на каждый новый текст, щелчок по
//! части ведёт к её началу. Сервер без `documentSymbol` - крошек нет.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_types::DocumentSymbolResponse;
use pepe_core::Cursor;
use pepe_lib::hints::crumbs::{Symbol, path, symbols};

use crate::app::Fx;
use crate::editor::texts::msg::TextsMsg;
use crate::lang::hints::{Asked, Hints};
use crate::lang::nav::msg::NavMsg;
use crate::lsp::msg::Kind;
use pepe_lib::nav::hierarchy::Type;

/// Структура файлов от серверов: номер текста, о котором ответ, и части.
pub(crate) type FileSymbols = (u64, Arc<Vec<Symbol>>);

impl Hints {
    /// Структура файла `path`, если сервер её прислал.
    pub(crate) fn symbols(&self, path: &Path) -> Option<&FileSymbols> {
        self.symbols.get(path)
    }

    /// Текст `path` открыт или сменился (C11 шаг 16а): вопрос серверам о его структуре, если
    /// прежний о нём не ждёт ответа (`Servers` спросит о тексте, который знает к отправке).
    pub(super) fn ask_symbols(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let waits = (self.asked.asks()).any(|asked| *asked == Asked::Symbols(path.to_owned()));
        if !waits {
            self.ask_about(
                path,
                (Kind::Symbols, Cursor { line: 0, column: 0 }),
                false,
                fx,
            );
        }
    }

    /// Ответ о структуре текста `revision` файла `file` (C11 шаг 25): о копии той же ревизии -
    /// крошки и типы для иерархии.
    pub(super) fn symbols_answered(
        &mut self,
        (file, revision): (PathBuf, u64),
        result: Option<DocumentSymbolResponse>,
        fx: &mut Fx<Self>,
    ) {
        let Some(held) = self
            .docs
            .get(&file)
            .filter(|held| held.doc.revision == revision)
        else {
            return;
        };
        let types = Type::all(result.as_ref());
        let found = symbols(result, &held.doc.snapshot);
        self.symbols
            .insert(file.clone(), (revision, Arc::new(found)));
        fx.redraw();
        fx.to(NavMsg::Outlined {
            file,
            revision,
            types,
        });
    }

    /// Щелчок по части `part` крошек показанного текста (C11 шаг 26): курсор - в её начало.
    pub(super) fn crumb(&mut self, part: usize, fx: &mut Fx<Self>) {
        let Some(caret) = self
            .caret
            .as_ref()
            .filter(|caret| Some(&caret.path) == self.shown.as_ref())
        else {
            return;
        };
        let Some((_, found)) = self.symbols.get(&caret.path) else {
            return;
        };
        let Some(start) = path(found, caret.caret)
            .get(part)
            .map(|symbol| symbol.start)
        else {
            return;
        };
        fx.to(TextsMsg::Select {
            path: caret.path.clone(),
            revision: caret.revision,
            from: start,
            to: None,
            center: true,
            record: true,
            row: None,
        });
    }
}
