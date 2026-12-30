//! Чем форматируется текст: подпись пункта меню.

use std::{ops::Range, path::PathBuf, time::Duration};

use pepe_core::TextPosition;
use pepe_lib::{format::FormatSource, lsp::registry};
use pepe_ui::{
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

use crate::{
    config::view::{FormatSettings, Language, ToolCommands},
    exec::{
        ComponentId, ViewReader,
        view::{AreaId, AreaKey},
    },
    popup::msg::MenuLabel,
    servers::view::LanguageServer,
    texts::view::{Caret, Text},
};

/// Уведомление о том, что текст не отформатирован.
pub const FORMAT_TOAST: AreaKey = AreaKey {
    component: ComponentId::Formatting,
    area: AreaId::Toasts,
};

/// Сколько видно уведомление, что форматировать нечем.
pub const TOAST_TIME: Duration = Duration::from_secs(8);

/// Строки выделения от `start` до `end`: последняя без выделенных символов не считается.
pub(super) fn selected_lines((start, end): (TextPosition, TextPosition)) -> Range<usize> {
    let has_tail = end.column > 0 || end.line == start.line;

    start.line..end.line + usize::from(has_tail)
}

/// Имя сервера языка `language`, запущен он или нет.
pub(super) fn server_name(language: Language, views: &ViewReader) -> Option<String> {
    let overrides = &views.read::<ToolCommands>(&())?.servers;

    registry::entry(language.module(), overrides).map(|entry| entry.name)
}

/// Имя того, чем форматируется язык: программа или сервер.
pub(super) fn source_name(source: &FormatSource, language: Language, views: &ViewReader) -> String {
    match source.program_name() {
        Some(name) => name.to_owned(),
        None => server_name(language, views).unwrap_or_default(),
    }
}

/// Форматирует ли `source` часть текста. О сервере, который ещё не запущен, это неизвестно, и
/// считается, что да.
pub(super) fn formats_ranges(
    source: &FormatSource,
    language: Language,
    views: &ViewReader,
) -> bool {
    match source {
        FormatSource::Server => views
            .read::<LanguageServer>(&language.module())
            .is_none_or(|server| server.formats_ranges),
        source => source.formats_ranges(language),
    }
}

/// Пункт меню текста `path`: что будет отформатировано и чем.
pub fn menu_label(path: &PathBuf, views: &ViewReader) -> Option<MenuLabel> {
    let text = views.read::<Text>(path)?;
    let selection = views.read::<Caret>(path)?.selection;
    let lines = selection.map(selected_lines);
    let title = match lines {
        Some(_) => UiText::FormatSelection,
        None => UiText::FormatFile,
    };
    let format = views
        .read::<FormatSettings>(&())
        .and_then(|settings| settings.of_file(path));
    let source = format.as_ref().and_then(|format| {
        let source = format.source.as_ref()?;

        (*source != FormatSource::Off).then_some((source, format.language))
    });
    let detail = match source {
        None => t(UiText::NoFormat).to_owned(),
        Some((source, language)) => {
            let name = source_name(source, language, views);
            match lines {
                Some(_) if !formats_ranges(source, language, views) => {
                    Phrase::WholeFile(shown(name)).to_string()
                }
                lines => {
                    let count = lines.map_or(text.snapshot.line_count(), |lines| lines.len());

                    format!("{} · {name}", Phrase::FormatLines(count))
                }
            }
        }
    };

    Some(MenuLabel {
        action: KeyAction::CodeFormat,
        title: t(title).to_owned(),
        detail,
    })
}
