//! Строки вкладки "Изменения": группы и файлы в них.

use pepe_lib::vcs::status::StatusEntry;
use pepe_ui::{
    draw::{
        Icon,
        parts::{ChangeRow, ChangedFileRow},
    },
    git_status::GitStatus,
    text::{UiText, t},
};

use super::msg::ChangeTotals;
use crate::diffs::msg::ComparedFile;

/// Группа файлов; порядок тот же, что на экране.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Group {
    Conflicts,
    Staged,
    Modified,
    Untracked,
    /// Всё, что изменилось с выбранной точки.
    SincePoint,
}

impl Group {
    fn label(self) -> UiText {
        match self {
            Group::Conflicts => UiText::GroupConflicts,
            Group::Staged => UiText::GroupStaged,
            Group::Modified => UiText::GroupModified,
            Group::Untracked => UiText::GroupUntracked,
            Group::SincePoint => UiText::GroupSincePoint,
        }
    }

    /// Кнопка, которая переносит файлы группы; у конфликтов её нет: их решают.
    pub(super) fn button(self) -> Option<Icon> {
        match self {
            Group::Conflicts | Group::SincePoint => None,
            Group::Staged => Some(Icon::Minus),
            Group::Modified | Group::Untracked => Some(Icon::Plus),
        }
    }

    /// Название кнопки: у строки или у всей группы.
    pub(super) fn button_name(self, is_whole: bool) -> UiText {
        match (self, is_whole) {
            (Group::Staged, true) => UiText::UnstageAll,
            (Group::Staged, false) => UiText::UnstageOne,
            (Group::Untracked, true) => UiText::StageAllNew,
            (_, true) => UiText::StageAll,
            (_, false) => UiText::StageOne,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ChangedFile {
    pub(super) group: Group,
    /// Путь от корня репозитория.
    pub(super) path: String,
    /// Прежний путь переименованного.
    pub(super) original: Option<String>,
    pub(super) status: GitStatus,
    pub(super) lines: (usize, usize),
    /// В индексе файл не целиком.
    pub(super) is_partial: bool,
    /// В последнем коммите его нет.
    pub(super) is_new: bool,
}

impl ChangedFile {
    pub(super) fn compared_file(&self) -> ComparedFile {
        ComparedFile {
            path: self.path.clone(),
            original: self.original.clone(),
            status: self.status,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    /// Группа, сколько в ней файлов и не все ли из них перечислены.
    Group(Group, usize, bool),
    File(ChangedFile),
}

impl Row {
    pub(super) fn file(&self) -> Option<&ChangedFile> {
        match self {
            Row::File(file) => Some(file),
            Row::Group(..) => None,
        }
    }

    pub(super) fn view(&self) -> ChangeRow<'_> {
        match self {
            Row::Group(group, count, is_cut) => ChangeRow::Group {
                label: t(match is_cut {
                    true => UiText::GroupUntrackedCut,
                    false => group.label(),
                }),
                count: *count,
                button: group.button(),
            },
            Row::File(file) => {
                let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));

                ChangeRow::File(ChangedFileRow {
                    name,
                    dir,
                    status: file.status,
                    lines: file.lines,
                    badge: match file.is_partial {
                        true => t(UiText::PartlyStaged),
                        false => "",
                    },
                    button: file.group.button(),
                })
            }
        }
    }
}

/// Файлы всех групп по порядку. Пока новые файлы не перечислены, их место занимают названные
/// целиком директории.
pub(super) fn files(entries: &[StatusEntry], totals: &ChangeTotals) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    for entry in entries {
        let file = |group, status, lines: Option<&(usize, usize)>| ChangedFile {
            group,
            path: entry.path.clone(),
            original: entry.original.clone(),
            status,
            lines: lines.copied().unwrap_or_default(),
            is_partial: entry.is_partial(),
            is_new: entry.is_new(),
        };
        let unstaged_lines = totals.unstaged.get(&entry.path);
        if let Some(status) = entry.staged {
            files.push(file(Group::Staged, status, totals.staged.get(&entry.path)));
        }
        match entry.unstaged {
            None | Some(GitStatus::Ignored) => {}
            Some(GitStatus::Conflict) => {
                files.push(file(Group::Conflicts, GitStatus::Conflict, unstaged_lines));
            }
            Some(GitStatus::Untracked) => {
                let is_inside = |path: &str| {
                    path.strip_prefix(&entry.path)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                };
                let untracked_files = (totals.untracked.iter()).filter(|(path, _)| is_inside(path));
                let untracked_files: Vec<ChangedFile> = untracked_files
                    .map(|(path, count)| ChangedFile {
                        path: path.clone(),
                        ..file(Group::Untracked, GitStatus::Untracked, Some(&(*count, 0)))
                    })
                    .collect();
                match untracked_files.is_empty() {
                    true => files.push(file(Group::Untracked, GitStatus::Untracked, None)),
                    false => files.extend(untracked_files),
                }
            }
            Some(status) => files.push(file(Group::Modified, status, unstaged_lines)),
        }
    }
    files.sort_by(|one, other| (one.group, &one.path).cmp(&(other.group, &other.path)));

    files
}

/// Строки списка: шапка перед каждой непустой группой. `is_untracked_cut` - новые файлы перечислены
/// не все.
pub(super) fn rows(files: Vec<ChangedFile>, is_untracked_cut: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last_group = None;
    for (index, file) in files.iter().enumerate() {
        if last_group != Some(file.group) {
            last_group = Some(file.group);
            let count = files[index..]
                .iter()
                .take_while(|it| it.group == file.group)
                .count();
            let is_cut = is_untracked_cut && file.group == Group::Untracked;
            rows.push(Row::Group(file.group, count, is_cut));
        }
        rows.push(Row::File(file.clone()));
    }

    rows
}

/// Какую строку выбрать в новых `rows`, если прежде была выбрана `selected` из `old_rows`: тот же
/// файл, иначе соседний из той же группы, иначе ближайший.
pub(super) fn kept_selection(old_rows: &[Row], selected: usize, rows: &[Row]) -> usize {
    let is_file = |index: &usize| rows.get(*index).is_some_and(|row| row.file().is_some());
    let old_file = old_rows.get(selected).and_then(Row::file);
    if let Some(old_file) = old_file {
        let same = |file: &ChangedFile| file.group == old_file.group && file.path == old_file.path;
        if let Some(index) = rows.iter().position(|row| row.file().is_some_and(same)) {
            return index;
        }
        let in_group = |row: &Row| row.file().is_some_and(|file| file.group == old_file.group);
        let next = (rows.iter()).position(|row| {
            in_group(row) && row.file().is_some_and(|file| file.path > old_file.path)
        });
        if let Some(index) = next.or_else(|| rows.iter().rposition(in_group)) {
            return index;
        }
    }

    (selected..rows.len())
        .find(is_file)
        .or_else(|| (0..selected.min(rows.len())).rev().find(is_file))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, staged: Option<GitStatus>, unstaged: Option<GitStatus>) -> StatusEntry {
        StatusEntry {
            path: path.into(),
            original: None,
            staged,
            unstaged,
        }
    }

    fn row_labels(rows: &[Row]) -> Vec<String> {
        let label = |row: &Row| match row {
            Row::Group(group, count, _) => format!("{group:?} {count}"),
            Row::File(file) => file.path.clone(),
        };

        rows.iter().map(label).collect()
    }

    #[test]
    fn partly_staged_file_stands_in_both_groups() {
        let modified = Some(GitStatus::Modified);
        let entries = [
            entry("b", modified, modified),
            entry("a", None, modified),
            entry("c", None, Some(GitStatus::Conflict)),
            entry("новое", None, Some(GitStatus::Untracked)),
            entry("скрыто", None, Some(GitStatus::Ignored)),
        ];
        let totals = ChangeTotals {
            untracked: [("новое/x".into(), 3), ("новое/y".into(), 1)].into(),
            ..ChangeTotals::default()
        };
        let rows = rows(files(&entries, &totals), false);
        assert_eq!(
            row_labels(&rows),
            [
                "Conflicts 1",
                "c",
                "Staged 1",
                "b",
                "Modified 2",
                "a",
                "b",
                "Untracked 2",
                "новое/x",
                "новое/y"
            ]
        );
        assert!(rows[3].file().unwrap().is_partial);
        assert_eq!(rows[8].file().unwrap().lines, (3, 0));
    }

    #[test]
    fn selection_goes_to_the_neighbour_of_a_gone_file() {
        let modified = Some(GitStatus::Modified);
        let before: Vec<_> = ["a", "b", "c"]
            .map(|path| entry(path, None, modified))
            .into();
        let list = |entries: &[StatusEntry]| rows(files(entries, &ChangeTotals::default()), false);
        let old_rows = list(&before);
        let mut after = before.clone();
        after[1].staged = after[1].unstaged.take();
        let new_rows = list(&after);
        let selected = kept_selection(&old_rows, 2, &new_rows);
        assert_eq!(row_labels(&new_rows)[selected], "c");
        after[2].staged = after[2].unstaged.take();
        let last_rows = list(&after);
        let selected = kept_selection(&new_rows, selected, &last_rows);
        assert_eq!(row_labels(&last_rows)[selected], "a");
        assert_eq!(kept_selection(&last_rows, selected, &[]), 0);
    }
}
