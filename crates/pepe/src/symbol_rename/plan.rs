//! План переименования: правки сервера, разложенные по файлам и местам, и тексты после выбранных
//! замен.

use std::{collections::HashMap, path::Path, path::PathBuf};

use pepe_core::{Buffer, Command, Editor, IndentationLayer, Snapshot, TextPosition, visible_path};
use pepe_lib::{
    diag::fixes::edits_from_end, infra::failure::Failure, lang::file_languages::FileLanguages,
    lsp::rename::FileEdits,
};
use pepe_ui::{
    syntax::FileHighlight,
    text::{Phrase, UiText, shown},
};

use super::msg::{
    ClosedFile, PlaceChange, PlaceKind, PlannedFile, PlannedPlace, PreparedRename, RecordedFile,
    RenamePlan,
};
use crate::{
    config::view::Language,
    disk::msg::{AskedFile, ClosedFileWrite},
    system::System,
};

/// Правка: место в тексте и новый текст.
pub(super) type Edit = (TextPosition, TextPosition, String);

impl RenamePlan {
    /// Раскладывает правки сервера по местам: тексты `open_texts` открыты во вкладках, остальные
    /// файлы читаются с диска. Ошибка - файл, который не прочесть или не записать: тогда не
    /// правится ничего.
    pub(super) fn new(
        system: &dyn System,
        files: Vec<FileEdits>,
        open_texts: &HashMap<PathBuf, Snapshot>,
    ) -> Result<RenamePlan, Failure> {
        let plan_file = |FileEdits { path, edits }| {
            let (snapshot, stamp) = match open_texts.get(&path) {
                Some(snapshot) => (snapshot.clone(), None),
                None => {
                    let (buffer, stamp) = system.read(&path, None).map_err(|error| {
                        Failure::from(error).of(Phrase::NotRead(shown(visible_path(&path))))
                    })?;
                    // Текст такого файла пуст: правка записала бы пустой файл поверх него.
                    if !buffer.is_supported() {
                        let text = Phrase::NotRead(shown(visible_path(&path)));

                        return Err(Failure::from(UiText::BinaryFile).of(text));
                    }
                    if system.is_read_only(&path) {
                        let file = Phrase::OfFile(shown(visible_path(&path)));

                        return Err(Failure::from(UiText::ReadOnlyFile).of(file));
                    }

                    (buffer.snapshot(), Some(stamp))
                }
            };
            let mut edits = edits_from_end(&snapshot, edits);
            // В открытом тексте символ не из его кодировки уже мог быть набран: о нём спросят при
            // записи, а переименованию он не помеха.
            let new_texts = edits.iter().map(|(_, _, new_text)| new_text.as_str());
            let unencodable = match stamp {
                Some(_) => apply_edits(&snapshot, edits.clone()).unencodable(),
                None => snapshot.encoding().unencodable(new_texts),
            };
            if let Some(character) = unencodable {
                return Err(Phrase::Unencodable(shown(visible_path(&path)), character).into());
            }
            edits.reverse();
            let places = edits
                .into_iter()
                .map(|(start, end, new_text)| PlannedPlace {
                    start,
                    end,
                    new_text,
                    kind: PlaceKind::Code,
                    is_checked: true,
                });

            let editorconfig = match stamp {
                Some(_) => system.editorconfig(&path),
                None => IndentationLayer::default(),
            };

            Ok(PlannedFile {
                editorconfig,
                path,
                places: places.collect(),
                snapshot,
                stamp,
            })
        };
        let files = files.into_iter().map(plan_file);

        Ok(RenamePlan {
            files: files.collect::<Result<_, _>>()?,
        })
    }

    /// Место файла `path`, которое начинается в `at`.
    pub(super) fn place_at(&mut self, path: &Path, at: TextPosition) -> Option<&mut PlannedPlace> {
        let file = self.files.iter_mut().find(|file| file.path == path)?;

        file.places.iter_mut().find(|place| place.start == at)
    }

    /// Сколько мест отмечено и в скольких файлах.
    pub(super) fn checked_counts(&self) -> (usize, usize) {
        let counts = (self.files.iter()).map(|file| file.checked().count());
        let counts: Vec<usize> = counts.filter(|&count| count > 0).collect();

        (counts.iter().sum(), counts.len())
    }

    /// Готовит отмеченные замены: новые тексты файлов и запись, по которой их отменяют.
    /// `own` - текст и место имени, от которого начали.
    pub(super) fn prepare_rename(&self, own_caret: &(PathBuf, TextPosition)) -> PreparedRename {
        let mut prepared_rename = PreparedRename::default();
        for file in &self.files {
            let edits: Vec<Edit> = (file.checked())
                .map(|place| (place.start, place.end, place.new_text.clone()))
                .collect();
            if edits.is_empty() {
                continue;
            }
            let changes = changes_of(&file.snapshot, &edits);
            if file.path == own_caret.0 {
                let own_change = changes.iter().find(|change| change.old.0 == own_caret.1);
                prepared_rename.caret =
                    own_change.map(|change| (own_caret.0.clone(), change.new.1));
            }
            let new_snapshot = apply_edits(&file.snapshot, edits.iter().rev().cloned().collect());
            let record = RecordedFile {
                path: file.path.clone(),
                old_snapshot: file.snapshot.clone(),
                new_snapshot: new_snapshot.clone(),
                changes,
            };
            match file.stamp {
                None => prepared_rename.texts.push(record),
                Some(_) => prepared_rename.closed.push(ClosedFile {
                    write: ClosedFileWrite {
                        snapshot: new_snapshot,
                        read_file: AskedFile(file.stamp),
                    },
                    record,
                }),
            }
        }

        prepared_rename
    }
}

impl PlannedFile {
    fn checked(&self) -> impl Iterator<Item = &PlannedPlace> {
        self.places.iter().filter(|place| place.is_checked)
    }

    /// Относит места в строках и комментариях, судя по цветам файла, к отдельной группе и снимает с
    /// них отметки. В тексте без кода к ней относится всё.
    /// Текстом файл остаётся и при выключенном языке, поэтому `languages` этого не учитывает.
    pub(super) fn sort_places(
        &mut self,
        colors: Option<&FileHighlight>,
        languages: &FileLanguages,
    ) {
        let language = languages.language_of(&self.path);
        let is_prose = matches!(language, None | Some(Language::Markdown));
        for place in &mut self.places {
            let line = self.snapshot.line(place.start.line);
            if is_prose || colors.is_some_and(|colors| is_in_text(colors, &line, place.start)) {
                (place.kind, place.is_checked) = (PlaceKind::Text, false);
            }
        }
    }
}

/// Стоит ли место в строке кода или комментарии. Имя сразу после `{` или `$` - подстановка в
/// строку: это код.
pub(super) fn is_in_text(colors: &FileHighlight, line: &str, at: TextPosition) -> bool {
    let text_before: String = line.chars().take(at.column).collect();
    let start = text_before.len() as u32;
    let is_substituted = text_before.ends_with(['{', '$']);
    let spans = colors.get(at.line);
    let kind = spans.and_then(|spans| {
        let around = |span: &&(u32, u32, _)| span.0 <= start && start < span.1;

        spans.iter().find(around).map(|&(_, _, kind)| kind)
    });

    kind.is_some_and(|kind| kind.is_comment() || kind.is_string() && !is_substituted)
}

/// Текст `snapshot` после правок `edits`, которые идут от его конца к началу.
pub(super) fn apply_edits(snapshot: &Snapshot, edits: Vec<Edit>) -> Snapshot {
    let mut editor = Editor::new(Buffer::of_snapshot(snapshot));
    editor.apply(Command::ReplaceElsewhere(edits));

    editor.take_snapshot()
}

/// Место после `text`, поставленного в `start`.
fn end_of(start: TextPosition, text: &str) -> TextPosition {
    let line_breaks = text.matches('\n').count();
    let last_line = text.rsplit('\n').next().unwrap_or(text).chars().count();

    TextPosition {
        line: start.line + line_breaks,
        column: match line_breaks {
            0 => start.column + last_line,
            _ => last_line,
        },
    }
}

/// Текст между местами одного текста.
fn between(snapshot: &Snapshot, (start, end): (TextPosition, TextPosition)) -> String {
    let mut text = String::new();
    for line in start.line..=end.line {
        let content = snapshot.line(line);
        let first = if line == start.line { start.column } else { 0 };
        let last = if line == end.line {
            end.column
        } else {
            usize::MAX
        };
        text.extend(content.chars().take(last).skip(first));
        if line < end.line {
            text.push('\n');
        }
    }

    text
}

/// Чем станут правки `edits`, идущие по порядку: где стоит каждая до замены и после неё.
fn changes_of(old_snapshot: &Snapshot, edits: &[Edit]) -> Vec<PlaceChange> {
    // Сдвиг строк и, на строке `line` прежнего текста, сдвиг символов.
    let (mut line_shift, mut column_shift, mut line) = (0_isize, 0_isize, usize::MAX);
    let edits = edits.iter().map(|(start, end, new_text)| {
        if start.line != line {
            column_shift = 0;
        }
        let new_start = TextPosition {
            line: start.line.saturating_add_signed(line_shift),
            column: start.column.saturating_add_signed(column_shift),
        };
        let new_end = end_of(new_start, new_text);
        line_shift = new_end.line as isize - end.line as isize;
        column_shift = new_end.column as isize - end.column as isize;
        line = end.line;

        PlaceChange {
            old: (*start, *end),
            old_text: between(old_snapshot, (*start, *end)),
            new: (new_start, new_end),
            new_text: new_text.clone(),
        }
    });

    edits.collect()
}

impl ClosedFile {
    pub(super) fn path(&self) -> &Path {
        self.write.snapshot.path()
    }

    pub(super) fn entry(&self) -> (PathBuf, usize) {
        (self.path().to_owned(), self.record.changes.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Символ, которого нет в кодировке файла, уже набран: правки за ним и сам текст на месте.
    #[test]
    fn text_outside_the_encoding_is_edited_to_the_end() {
        let cp1251 = pepe_core::FileEncoding::named("windows-1251").unwrap();
        let mut editor = Editor::new(Buffer::decoded(Path::new("a"), b"a\nb a\n", Some(cp1251)));
        editor.apply(Command::Type("✓ ".into()));
        let snapshot = editor.take_snapshot();
        assert_eq!(snapshot.unencodable(), Some('✓'));
        let edit = |line: usize, column: usize| {
            let start = TextPosition { line, column };

            (
                start,
                TextPosition {
                    line,
                    column: column + 1,
                },
                "имя".to_owned(),
            )
        };
        let edited = apply_edits(&snapshot, vec![edit(1, 2), edit(0, 2)]);
        assert_eq!(edited.text(), "✓ имя\nb имя\n");
        assert_eq!(edited.encoding(), cp1251);
    }
}
