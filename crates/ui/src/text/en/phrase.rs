//! Фразы с подстановками и числом на английском.

use std::fmt::{self, Display, Formatter};

use super::text;
use crate::text::{
    CountNoun, LfsKind, Phrase, UiText, capitalized,
    phrase::{act_names, listed},
};
use pepe_core::PatternErrorKind;

/// Месяц `month` сокращённо: "Dec 21".
fn month_name(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    NAMES
        .get(usize::from(month).wrapping_sub(1))
        .copied()
        .unwrap_or_default()
}

/// Слово при числе `count`: `one` для единицы, иначе `many`.
const fn plural(count: usize, one: &'static str, many: &'static str) -> &'static str {
    match count {
        1 => one,
        _ => many,
    }
}

const fn files_word(count: usize) -> &'static str {
    plural(count, "file", "files")
}

/// Просьба сохранить файлы сочетанием `save` (пустое - без него) до действия `before`.
fn save_first(f: &mut Formatter, save: &dyn Display, before: &str) -> fmt::Result {
    let shortcut = match save.to_string().as_str() {
        "" => String::new(),
        save => format!(" ({save})"),
    };

    write!(f, "There are unsaved files: save them{shortcut} {before}")
}

pub(in crate::text) fn phrase(phrase: Phrase, f: &mut Formatter) -> fmt::Result {
    match phrase {
        Phrase::Because { text, reason } => write!(f, "{text}: {reason}"),
        Phrase::AndMore(count) => write!(f, "and {count} more"),
        Phrase::Version(version) => write!(f, "version {version}"),
        Phrase::OfTotal { at, total } => write!(f, "{at} of {total}"),
        Phrase::MatchesInFiles {
            matches,
            has_more,
            files,
        } => write!(
            f,
            "{matches}{} {} in {files} {}",
            if has_more { "+" } else { "" },
            plural(matches, "result", "results"),
            files_word(files)
        ),
        Phrase::InsideDirectory(path) => write!(f, "In {path}/"),
        Phrase::SearchScope { directory, mask } => {
            if let Some((path, is_nested)) = &directory {
                let path = if path.is_empty() { "the root" } else { path };
                let nested = if *is_nested {
                    ""
                } else {
                    " without subdirectories"
                };
                write!(f, "in {path}{nested}")?;
            }
            let separator = if directory.is_some() && !mask.is_empty() {
                ", "
            } else {
                ""
            };

            write!(f, "{separator}{mask}")
        }
        Phrase::DirectoryWithNested(path) => write!(f, "{path}, with subdirectories"),
        Phrase::Page(page) => write!(f, "Page {page}"),
        Phrase::PageNotDrawn(number) => write!(f, "Page {number} could not be drawn"),
        Phrase::FoldedLines(hidden_count) => {
            write!(
                f,
                "… {hidden_count} {}",
                plural(hidden_count, "line", "lines")
            )
        }
        Phrase::Count(noun, count) => write!(f, "{count} {}", count_noun(noun, count)),
        Phrase::OfTotalHidden {
            at,
            total,
            hidden_count,
        } => {
            write!(f, "{at} of {total} · {hidden_count} hidden")
        }
        Phrase::Untitled(number) => write!(f, "Untitled {number}"),
        Phrase::SaveUntitledQuestion(name) => write!(f, "Save \"{name}\"?"),
        Phrase::UntitledWillBeLost { lines } => write!(
            f,
            "The tab has {} and no file on disk: without saving, the text will be lost",
            Phrase::LineCount(lines)
        ),
        Phrase::EditCount(count) => {
            write!(f, "{count} {}", plural(count, "edit", "edits"))
        }
        Phrase::LineCount(count) => {
            write!(f, "{count} {}", plural(count, "line", "lines"))
        }
        Phrase::SavedTo(path) => write!(f, "Saved · {path}"),
        Phrase::NeedsService(service) => write!(f, "{service} is required"),
        Phrase::ClipboardNeeds(system) => write!(f, "the clipboard works only on {system}"),
        Phrase::TargetIsEdited(path) => write!(
            f,
            "{path} is open with unsaved changes: save or close it first"
        ),
        Phrase::SaveFilesAnd { count, exit } => {
            let verb = if exit { "Quit" } else { "Close" };
            write!(f, "Save {count} and {verb}")
        }
        Phrase::Formatted { source, lines: 0 } => write!(f, "Formatted: {source} · no changes"),
        Phrase::Formatted { source, lines } => {
            write!(f, "Formatted: {source} · {}", Phrase::FormatLines(lines))
        }
        Phrase::NotFormatted(source) => write!(f, "Not formatted: {source}"),
        Phrase::NothingFormats(what) => write!(f, "Nothing formats {what}"),
        Phrase::SetUpFormatting(language) => write!(f, "Set Up {language} Formatting"),
        Phrase::ToLine(line) => write!(f, "Go to Line {line}"),
        Phrase::RenamedTo { old, new } => write!(f, "{old} → {new}"),
        Phrase::FileNames(names) => f.write_str(&names.join(", ")),
        Phrase::CommitSubject(subject) => f.write_str(&subject),
        Phrase::TextUntouched(reason) => write!(f, "{reason} · the text is unchanged"),
        Phrase::Several(messages) => f.write_str(&listed(&messages, "; ")),
        Phrase::ErrorAtLine(line) => write!(f, "error in line {line}"),
        Phrase::ServerIsOff(name) => write!(f, "the {name} language server is off"),
        Phrase::FormatLines(count) => {
            write!(f, "{count} {}", plural(count, "line", "lines"))
        }
        Phrase::NoProgramEither(server) => {
            write!(f, "{server}, {}", text(UiText::NoFormatProgram))
        }
        Phrase::WholeFile(source) => write!(f, "whole file: {source} can't format a part"),
        Phrase::FormatBy(source) => write!(f, "format: {source}"),
        Phrase::SaveAnd { count, exit } => {
            let verb = if exit { "Quit" } else { "Close" };
            match count {
                1 => write!(f, "Save and {verb}"),
                _ => write!(f, "Save {count} and {verb}"),
            }
        }
        Phrase::SaveWithout {
            count,
            skipped_note,
        } => write!(f, "Save {count}, Skip {skipped_note}"),
        Phrase::SaveOf { count, total } => write!(f, "Save {count} of {total}"),
        Phrase::ForAllTaken(left) => write!(f, "Apply to all conflicts ({left})"),
        Phrase::RescueFound(count) => write!(
            f,
            "Unsaved changes found after a crash: {count} {}",
            files_word(count)
        ),
        Phrase::LinkRefused(link) => {
            write!(
                f,
                "{link}: only links to websites, email and nearby files can be opened"
            )
        }
        Phrase::ChangedLinesUnknown(path) => {
            write!(f, "{path}: couldn't get changed lines, git didn't respond")
        }
        Phrase::ReplaceTruncated(done) => {
            write!(
                f,
                "{done}; the project has too many files, only the first ones were checked"
            )
        }
        Phrase::RescueNotText(path) => write!(
            f,
            "{path} is no longer a text file; its unsaved changes stay in the recovery copy"
        ),
        Phrase::RescueUnreadable(paths) => {
            write!(f, "Couldn't read unsaved changes after a crash: {paths}")
        }
        Phrase::FileSpoiled { old_text, new_text } => write!(
            f,
            "the file is damaged, the old text is in {old_text}, the new one is in {new_text}"
        ),
        Phrase::NoColor(name) => write!(f, "no color \"{name}\""),
        Phrase::BadColor(value) => write!(f, "color \"{value}\" isn't in the #rrggbb format"),
        Phrase::SettingsLine { line, problem } => write!(f, "Settings, line {line}: {problem}"),
        Phrase::ProjectSettingsLine { line, problem } => {
            write!(f, "Project settings, line {line}: {problem}")
        }
        Phrase::NoProjectSetting(key) => write!(f, "projects have no setting \"{key}\""),
        Phrase::NoSuchLanguage(name) => write!(f, "no language \"{name}\""),
        Phrase::ReversedPatternRange(start, end) => {
            write!(f, "the range {start}-{end} is reversed")
        }
        Phrase::RuleSkipped(problem) => {
            write!(
                f,
                "{} - the rule is skipped",
                capitalized(&problem.to_string())
            )
        }
        Phrase::AddedRule {
            pattern,
            language,
            earlier,
        } => {
            write!(f, "{pattern} → {language}")?;
            match earlier {
                Some(earlier) => write!(
                    f,
                    ". The file matches an earlier rule, {earlier}, and that one applies"
                ),
                None => Ok(()),
            }
        }
        Phrase::LanguageListNote {
            accept,
            close,
            below,
        } => {
            write!(f, "{accept} to choose, {close} to close")?;
            match below {
                0 => Ok(()),
                below => write!(f, " · {below} more below"),
            }
        }
        Phrase::OnlyThisFile(name) => write!(f, "Only this file: {name}"),
        Phrase::AlwaysOpen(pattern) => write!(f, "Always open {pattern} as…"),
        Phrase::NoTheme(value) => write!(f, "no theme \"{value}\""),
        Phrase::NoStyle(value) => write!(f, "no highlighting style \"{value}\""),
        Phrase::NoLanguage(value) => {
            write!(
                f,
                "interface language is system, ru, or en, not \"{value}\""
            )
        }
        Phrase::BadScope(value) => {
            write!(f, "check scope is changed or project, not \"{value}\"")
        }
        Phrase::BadFontSize(value) => {
            write!(f, "font size \"{value}\" isn't a number from 8 to 40")
        }
        Phrase::BadCodeSize(value) => {
            write!(f, "code font size \"{value}\" isn't a number from 8 to 40")
        }
        Phrase::BadIndent(value) => write!(
            f,
            "indentation \"{value}\" isn't auto, tab, or a number from 1 to 16"
        ),
        Phrase::BadTabWidth(value) => {
            write!(f, "tab width \"{value}\" isn't a number from 1 to 16")
        }
        Phrase::BadGitlabHost(value) => write!(f, "GitLab host \"{value}\" isn't a host name"),
        Phrase::NoSetting(key) => write!(f, "no setting \"{key}\""),
        Phrase::NoCheckSetting(key) => write!(f, "checks have no setting \"{key}\""),
        Phrase::UnknownModule(name) => write!(f, "no language \"{name}\""),
        Phrase::NoAct(id) => write!(f, "no action \"{id}\""),
        Phrase::BadShortcut(piece) => write!(
            f,
            "shortcut \"{piece}\" not recognized: use names for punctuation and Latin letters"
        ),
        Phrase::FixedAct(name) => write!(f, "\"{name}\" can't be reassigned"),
        Phrase::LockedShortcut { shortcut, context } => {
            write!(f, "{shortcut} can't be reassigned {context}")
        }
        Phrase::TypingShortcut { shortcut, context } => write!(
            f,
            "{shortcut} types text {context}: add Ctrl, Alt, or Super"
        ),
        Phrase::ShortcutCollision {
            shortcut,
            context,
            first,
            second,
        } => write!(
            f,
            "{shortcut} is assigned to two actions {context}: \"{first}\" and \"{second}\", \
             \"{first}\" is used"
        ),
        Phrase::OnOff { subject, value } => {
            let subject = text(subject);
            write!(f, "{subject} can be on or off, not \"{value}\"")
        }
        Phrase::CheckCode(name) => write!(f, "Code of {name}"),
        Phrase::Missing(count) => write!(f, "Missing: {count}"),
        Phrase::NeedFor { purpose, subject } => write!(f, "{subject} is required for {purpose}"),
        Phrase::SystemPackage(package) => write!(f, "{package} package"),
        Phrase::ForArchives(extension) => write!(f, "{extension} archives"),
        Phrase::ForServer(title) => write!(f, "{title} code insight"),
        Phrase::KeyringNeeds { program, install } => {
            write!(f, "The keyring needs {program}: {install}")
        }
        Phrase::PackageNotInstalled(package) => write!(f, "Could not install {package}"),
        Phrase::ServerFor(language) => write!(f, "{language} language server"),
        Phrase::HighlightFor(language) => write!(f, "{language} highlighting"),
        Phrase::CopiedText(text) => write!(f, "Copied: {text}"),
        Phrase::CodeSizeIs(size) => write!(f, "Code font size: {size}"),
        Phrase::CheckNotRun(check) => write!(
            f,
            "Check \"{check}\" didn't run, keeping its previous issues"
        ),
        Phrase::ExitCode(code) => write!(f, "exit code {code}"),
        Phrase::Seconds(seconds) => write!(f, "{seconds}s"),
        Phrase::PageOf { page, pages } => write!(f, "Page {page} of {pages}"),
        Phrase::Number(number) => write!(f, "{number}"),
        Phrase::ShownPath(name) | Phrase::EncodingIs(name) | Phrase::VersionNumber(name) => {
            f.write_str(&name)
        }
        Phrase::LanguageIs { language, server } => {
            f.write_str(&language)?;
            server.map_or(Ok(()), |server| write!(f, " · {server}"))
        }
        Phrase::TextLayout {
            line_break,
            has_tabs,
            size,
        } => match has_tabs {
            true => write!(f, "{line_break} · {} {size}", text(UiText::Tab)),
            false => write!(f, "{line_break} · {size}"),
        },
        Phrase::CaretAt { line, column } => write!(f, "{line}:{column}"),
        Phrase::PictureFacts {
            width,
            height,
            video,
            percent,
        } => {
            write!(f, "{width}x{height}")?;
            video.map_or(Ok(()), |video| write!(f, " · {video}"))?;
            percent.map_or(Ok(()), |percent| write!(f, " · {percent}%"))
        }
        Phrase::ContentInLfs(kind) => write!(f, "{kind} · LFS"),
        Phrase::Selected { chars, lines } => match lines {
            1 => write!(f, "{chars} selected"),
            _ => write!(f, "{chars} selected, {lines} lines"),
        },
        Phrase::ChangedOutside(path) => {
            write!(
                f,
                "{path} was changed on disk by another program: not saved"
            )
        }
        Phrase::NotWrittenFiles { first, count } => write!(f, "{first}; files not saved: {count}"),
        Phrase::PatternError { at, problem } => {
            write!(f, "Character {}: ", at + 1)?;
            match problem {
                PatternErrorKind::Unclosed(bracket) => write!(f, "unclosed {bracket}"),
                PatternErrorKind::Unopened => write!(f, "unmatched )"),
                PatternErrorKind::NothingToRepeat => write!(f, "nothing to repeat"),
                PatternErrorKind::Escape => write!(f, "unknown escape after \\"),
                PatternErrorKind::Other => write!(f, "invalid expression"),
            }
        }
        Phrase::Replaced { count, files } => {
            write!(f, "Replaced {count} in {files} {}", files_word(files))
        }
        Phrase::Renamed { files, undo } => {
            write!(f, "Renamed in {files} {}", files_word(files))?;
            match &*undo {
                "" => Ok(()),
                undo => write!(f, " · {undo} undoes it everywhere"),
            }
        }
        Phrase::RenameUndone(files) => {
            write!(f, "Rename undone in {files} {}", files_word(files))
        }
        Phrase::RenameRedone(files) => {
            write!(f, "Rename redone in {files} {}", files_word(files))
        }
        Phrase::RenameChecked { count, files } => write!(
            f,
            "{} in {files} {} selected",
            places(count),
            files_word(files)
        ),
        Phrase::PlacesInGroup {
            checked,
            count,
            files,
        } => {
            match checked == count {
                true => write!(f, "{}", places(count))?,
                false => write!(f, "{checked} of {count}")?,
            }

            write!(f, " · {files} {}", files_word(files))
        }
        Phrase::PlacesElsewhere { count, files } => write!(
            f,
            "{} more in {files} {} - a preview will open",
            places(count),
            files_word(files)
        ),
        Phrase::PlacesInThisFile(count) => write!(f, "{} more in this file", places(count)),
        Phrase::AtLine(line) => write!(f, "line {line}"),
        Phrase::NextPlace(key) => write!(f, "{key} - next place"),
        Phrase::NamesEdited { path, count } => {
            write!(f, "{path}: the name was edited since, {}", places(count))
        }
        Phrase::NotReplaced { done, failures } => {
            write!(f, "{done}; not saved: {}", listed(&failures, ", "))
        }
        Phrase::NotRead(path) => write!(f, "{path}: can't be read"),
        Phrase::CopyName(1) => write!(f, " copy"),
        Phrase::CopyName(number) => write!(f, " copy {number}"),
        Phrase::Exists(name) => write!(f, "{name} already exists in this folder"),
        Phrase::NoRights(name) => write!(f, "{name}: permission denied"),
        Phrase::Clipped {
            is_cut,
            count,
            paste,
        } => {
            let verb = if is_cut { "Cut" } else { "Copied" };
            match count {
                1 => write!(f, "{verb}")?,
                _ => write!(f, "{verb}: {count}")?,
            }
            match paste.to_string().as_str() {
                "" => Ok(()),
                paste => write!(f, ", press {paste} to paste into the selected folder"),
            }
        }
        Phrase::NoLongerText(name) => write!(
            f,
            "{name}: the file on disk is no longer text, the tab wasn't updated"
        ),
        Phrase::BadName(name) => write!(f, "\"{name}\" isn't a valid name"),
        Phrase::UnsavedIn(name) => write!(
            f,
            "\"{name}\" has unsaved changes: save them or close the tab first"
        ),
        Phrase::Act { act, name } => write!(f, "{} {name}", text(act)),
        Phrase::ActCount { act, count } => write!(f, "{} {count} items", text(act)),
        Phrase::Done { is_undo, operation } => match is_undo {
            true => write!(f, "Undone: {operation}"),
            false => write!(f, "Redone: {operation}"),
        },
        Phrase::NotDone { is_undo, operation } => match is_undo {
            true => write!(f, "Not undone: {operation}"),
            false => write!(f, "Not redone: {operation}"),
        },
        Phrase::NotInPlace(name) => write!(f, "{name} is no longer where it was"),
        Phrase::PlaceTaken(name) => write!(f, "something else is now at {name}"),
        Phrase::Gone(name) => write!(f, "{name} no longer exists"),
        Phrase::ChangedSince(name) => write!(f, "{name} has changed since then"),
        Phrase::NotRestored(name) => write!(f, "{name} couldn't be restored from the trash"),
        Phrase::OfFile(name) => f.write_str(&name),
        Phrase::NotInTrash(name) => write!(f, "{name} is no longer in the trash"),
        Phrase::SourceRemains(name) => write!(
            f,
            "{name}: fully copied, but the original wasn't completely removed"
        ),
        Phrase::NotRegularFile(name) => write!(f, "{name}: {}", text(UiText::NotRegularFile)),
        Phrase::CheckCopyFailed(name) => write!(f, "{name}: couldn't save a copy to check"),
        Phrase::LostCommits { commit, worktree } => write!(
            f,
            "the review has commits that aren't on any branch; to keep them on a branch: git -C \
             {worktree} branch <name> {commit}"
        ),
        Phrase::EditedReview { worktree } => write!(
            f,
            "the review copy has uncommitted changes; to set them aside: git -C {worktree} stash -u"
        ),
        Phrase::NotSaved(path) => write!(f, "Couldn't save {path}"),
        Phrase::Capitalized(text) => f.write_str(&capitalized(&text.to_string())),
        Phrase::VersionIsOut(number) => write!(f, "Version {number} is available"),
        Phrase::YouHaveVersion(number) => write!(f, "You have {number}"),
        Phrase::DownloadOf(number) => write!(f, "Downloading {number}"),
        Phrase::InstallationOf(number) => write!(f, "Installing {number}"),
        Phrase::VersionInstalled(number) => write!(f, "Version {number} installed"),
        Phrase::MegabytesOf { done, total } => write!(f, "{done} of {total} MB"),
        Phrase::OldVersionWorks { failure, version } => write!(
            f,
            "{}. The previous version, {version}, is still running.",
            Phrase::Capitalized(failure)
        ),
        Phrase::More(count) => write!(f, "{count} more"),
        Phrase::ToastsWait(count) => write!(f, "{count} more waiting"),
        Phrase::VersionOf(number, (year, month, day)) => {
            write!(f, "Version {number}, {} {day}, {year}", month_name(month))
        }
        Phrase::VersionOfCommit(number, commit) => write!(f, "Version {number}, commit {commit}"),
        Phrase::Date { year, month, day } => {
            let month = month_name(u8::try_from(month).unwrap_or_default());

            write!(f, "{month} {day}, {year}")
        }
        Phrase::CheckedToday(hour, minute) => write!(
            f,
            "{}. Checked today at {hour}:{minute:02}",
            text(UiText::LatestVersion)
        ),
        Phrase::CheckedOn {
            month,
            day,
            hour,
            minute,
        } => write!(
            f,
            "{}. Checked {} {day} at {hour}:{minute:02}",
            text(UiText::LatestVersion),
            month_name(month)
        ),
        Phrase::NoConnectionTo(host) => write!(f, "can't connect to {host}"),
        Phrase::UnknownFlag(flag) => {
            write!(
                f,
                "pepe: unknown option {flag}, see pepe --help for the list"
            )
        }
        Phrase::NotTrashed(path) => write!(f, "{path}: couldn't be moved to the trash"),
        Phrase::NotStarted(program) => write!(f, "couldn't start \"{program}\""),
        Phrase::GitSettingRefused(setting) => write!(
            f,
            "a repository setting runs a program and can't be turned off: {setting}"
        ),
        Phrase::ProgramAnswerUnclear(program) => {
            write!(f, "can't read the answer of \"{program}\"")
        }
        Phrase::GitTooOld { version, needed } => {
            write!(
                f,
                "Git {needed} or later is required, {version} is installed"
            )
        }
        Phrase::ProgramFailed(program) => write!(f, "\"{program}\" exited with an error"),
        Phrase::ExitUnknown(program) => write!(f, "can't tell how \"{program}\" finished"),
        Phrase::NoAnswerIn(seconds) => write!(f, "no response in {seconds}s"),
        Phrase::NoProgram(program) => write!(f, "{program} not found"),
        Phrase::FileOverMb(megabytes) => write!(f, "the file is over {megabytes} MB"),
        Phrase::ServerRestartsBy { failure, key } => match key.to_string().as_str() {
            "" => write!(f, "{failure}: go to a definition to start it again"),
            key => write!(f, "{failure}: press {key} to start it again"),
        },
        Phrase::OpenBy(key) => match key.to_string().as_str() {
            "" => write!(f, "open"),
            key => write!(f, "{key} to open"),
        },
        Phrase::RowNotButton { enter, tab } => {
            write!(
                f,
                "{enter} doesn't press the button here: {tab} moves to it"
            )
        }
        Phrase::CodeSizeNote { wheel, reset } => {
            write!(f, "Editor text only · {wheel}Scroll")?;
            match reset.to_string().as_str() {
                "" => Ok(()),
                reset => write!(f, ", {reset} to match the interface"),
            }
        }
        Phrase::BuiltInFont(name) => write!(f, "{name} (built-in)"),
        Phrase::CodeFontMissing(name) => write!(f, "{name} - not found, using the built-in font"),
        Phrase::FontListNote { accept, close } => write!(
            f,
            "{accept} to choose, {close} to close · the interface font stays the same"
        ),
        Phrase::WrapNote(key) => {
            write!(f, "Wrap long lines to the pane width in tabs by default")?;
            match key.to_string().as_str() {
                "" => Ok(()),
                key => write!(f, " · {key} for one tab"),
            }
        }
        Phrase::ServerGives {
            definition,
            implementation,
            usages,
        } => {
            let in_brackets = |key: &dyn fmt::Display| match key.to_string() {
                key if key.is_empty() => key,
                key => format!(" ({key})"),
            };
            write!(
                f,
                "The server provides go to definition{}, go to implementation{}, and find usages{}.",
                in_brackets(&definition),
                in_brackets(&implementation),
                in_brackets(&usages)
            )
        }
        Phrase::NothingToPaste { copy, cut_shortcut } => {
            match (copy.to_string(), cut_shortcut.to_string()) {
                (copy, cut) if copy.is_empty() || cut.is_empty() => {
                    write!(f, "Nothing to paste: copy or cut files in the tree first")
                }
                (copy, cut) => write!(
                    f,
                    "Nothing to paste: press {copy} or {cut} in the tree first"
                ),
            }
        }
        Phrase::SaveBeforeBranch(save) => save_first(f, &save, "before switching branches"),
        Phrase::SaveBeforeGit(save) => save_first(f, &save, "before this action"),
        Phrase::SaveBeforeProject(save) => save_first(f, &save, "before switching projects"),
        Phrase::ServerNotInstalled(name) => write!(f, "Language server {name} not installed"),
        Phrase::ServerNeeds(program) => {
            write!(f, "{program} is required to install the language server")
        }
        Phrase::BadServerFolder(path) => {
            write!(f, "the server folder is outside the servers folder: {path}")
        }
        Phrase::InstallProgram(program) => write!(f, "install {program}"),
        Phrase::BadServerInstall(value) => write!(
            f,
            "server install method \"{value}\" isn't one of: download <url> <sha256> <version>, \
             npm <name@version>, cargo <crate@version>, rustup <component>, package <name>"
        ),
        Phrase::ServerPackageNeedsVersion(package) => write!(
            f,
            "server package \"{package}\" has no exact version: use name@version, for example \
             taplo-cli@0.10.0"
        ),
        Phrase::WalkLimit(limit) => write!(
            f,
            "The project has no git and over {limit} files: only the first ones are searched"
        ),
        Phrase::OfFiles { found_count, files } => {
            write!(f, "{found_count} of {files} {}", files_word(files))
        }
        Phrase::Symbols(count) => write!(f, "{count} {}", plural(count, "symbol", "symbols")),
        Phrase::BranchIs(name) => write!(f, "Branch: {name}"),
        Phrase::Locals(count) => write!(f, "Local · {count}"),
        Phrase::BadBranchName(name) => write!(f, "\"{name}\" isn't a valid branch name"),
        Phrase::InstallMayGoOn(error) => {
            write!(f, "{error}; the installation may still be running")
        }
        Phrase::NoTrashUndo(name) => {
            write!(f, "{name} is in the trash, but undo can't restore it")
        }
        Phrase::FileTooLargeForServer(megabytes) => write!(f, "it's over {megabytes} MB"),
        Phrase::NoServerFor(language) => write!(f, "No language server for {language}"),
        Phrase::Opening(url) => write!(f, "Opening {url}"),
        Phrase::OnlyInLibraries(hidden_count) => {
            write!(f, "Implementations only in libraries: {hidden_count}")
        }
        Phrase::Overrides { owner, method } => write!(f, "Overrides {owner}::{method}"),
        Phrase::Implements { owner, method } => write!(f, "Implements {owner}::{method}"),
        Phrase::OverriddenIn(classes) => write!(
            f,
            "Overridden in {classes} {}",
            count_noun(CountNoun::Classes, classes)
        ),
        Phrase::Overload { number, total } => write!(f, "{number} of {total}"),
        Phrase::ChangedActs(count) => write!(f, "Changed · {count}"),
        Phrase::KeyErrors(count) => write!(f, "Errors · {count}"),
        Phrase::NothingOn(shortcut) => write!(f, "{shortcut} isn't assigned"),
        Phrase::ShortcutTakenBy(acts) => write!(f, "Already used by {}", act_names(&acts)),
        Phrase::WorksHere { context, act } => {
            write!(f, "Used for this {context}, for \"{act}\" elsewhere")
        }
        Phrase::WorksThere { context, act } => {
            write!(f, "Used for \"{act}\" {context}, for this elsewhere")
        }
        Phrase::OverlappedBy { context, act } => write!(f, "overridden {context} by \"{act}\""),
        Phrase::TakenBy(act) => write!(f, "used by \"{act}\""),
        Phrase::NeighborHas { context, act } => write!(f, "{context}: \"{act}\""),
        Phrase::TakenFrom { shortcut, acts } => {
            write!(f, "{shortcut} removed from {}", act_names(&acts))
        }
        Phrase::ChangedCount(count) => write!(f, "Changed: {count}"),
        Phrase::Deprecated(text) => write!(f, "**Deprecated.** {text}"),
        Phrase::NoGrammarFile(name) => write!(f, "no {name} grammar file"),
        Phrase::GrammarMismatch(name) => {
            write!(f, "{name} grammar file is damaged or of another version")
        }
        Phrase::GrammarFailed(name) => write!(f, "{name} grammar failed to load"),
        Phrase::GrammarAbi {
            name,
            abi,
            min,
            max,
        } => write!(
            f,
            "{name} grammar: ABI version {abi}, the editor reads {min}-{max}"
        ),
        Phrase::Package(name) => write!(f, "package: {name}"),
        Phrase::HighlightFailed(language) => write!(f, "No {language} highlighting"),
        Phrase::HighlightOff(languages) => write!(f, "Highlighting is off ({languages})"),
        Phrase::NeedPackage { program, package } => {
            write!(f, "{program} not found ({package} package)")
        }
        Phrase::UnpackToFile(name) => write!(f, "Unpack to File {name}"),
        Phrase::UnpackToFolder(name) => write!(f, "Unpack to Folder {name}/"),
        Phrase::AfterUnpack(size) => write!(f, "{size} unpacked"),
        Phrase::Unpacked(target) => write!(f, "Unpacked: {target}"),
        Phrase::UnpackedPartly {
            target,
            skipped_count,
        } => write!(
            f,
            "Unpacked: {target}; skipped entries with paths outside the folder: {skipped_count}"
        ),
        Phrase::ArchiveOver(limit) => {
            write!(f, "over {limit} when unpacked: looks like a zip bomb")
        }
        Phrase::ArchiveFiles(count) => write!(f, "the archive has over {count} files"),
        Phrase::OutputOverMb { program, megabytes } => {
            write!(f, "{program}: output is over {megabytes} MB")
        }
        Phrase::SvgNotParsedAt(place) => write!(f, "Couldn't parse the SVG: {place}"),
        Phrase::PictureTooBig { width, height } => {
            write!(f, "image {width}x{height} is too large")
        }
        Phrase::PreviewTooBig(kilobytes) => {
            write!(f, "The file is over {kilobytes} KB: no preview available.")
        }
        Phrase::SplitTo(width) => write!(f, "· double-click for {width}"),
        Phrase::ReplaceBeyondList(count) => write!(
            f,
            "The list shows only the first {count} lines. Every match will be replaced, also in the \
             files that are not listed. To choose the files, narrow the search scope."
        ),
        Phrase::ShownFirst(count) => write!(f, "showing the first {count}"),
        Phrase::ReadFailed(path) => {
            write!(f, "{path}: can't be read, reading stopped with an error")
        }
        Phrase::Unencodable(path, sign) => write!(
            f,
            "{path}: the file's encoding has no \"{sign}\" character: not saved"
        ),
        Phrase::NotInEncoding { sign, encoding } => {
            write!(f, "{encoding} has no \"{sign}\" character")
        }
        Phrase::RereadIn(encoding) => write!(f, "Reopen with {encoding}?"),
        Phrase::NotReadIn { path, encoding } => write!(f, "{path} can't be read as {encoding}"),
        Phrase::PushTo { branch, upstream } => write!(f, "{branch} → {upstream}"),
        Phrase::PushNew { branch, remote } => {
            write!(f, "{branch} is new on {}", server(remote.as_deref()))
        }
        Phrase::PushToRemote(remote) => write!(f, "Push to {remote}"),
        Phrase::UpdateFrom(remote) => write!(f, "Update Branch from {remote}"),
        Phrase::FetchFrom(remote) => write!(f, "Fetch from {remote}"),
        Phrase::Fetched(None) => write!(f, "the branches are fetched"),
        Phrase::Fetched(Some(remote)) => write!(f, "the branches are fetched from {remote}"),
        Phrase::BranchNotOnServer(remote) => {
            write!(f, "{} has no such branch", server(remote.as_deref()))
        }
        Phrase::BranchNotFetched(remote) => write!(
            f,
            "The branch isn't fetched yet: use \"Fetch from {remote}\" first"
        ),
        Phrase::Pushed { branch, count } => write!(
            f,
            "{branch}: {count} {} pushed",
            count_noun(CountNoun::Commits, count)
        ),
        Phrase::Updated { branch, count } => write!(
            f,
            "{branch}: {count} {} pulled",
            count_noun(CountNoun::Commits, count)
        ),
        Phrase::UnfinishedUpdate {
            branch,
            written,
            total,
        } => write!(
            f,
            "Git stopped before writing all the files: {written} of {total} are already new, while \
             the branch {branch} is still at the old commit."
        ),
        Phrase::UpdateCanBeFinished { untouched } => {
            f.write_str(
                "The remaining files will be written and the branch will move to the new commit.",
            )?;
            match untouched {
                0 => Ok(()),
                count => write!(
                    f,
                    " Edits in {count} other {} will stay.",
                    files_word(count)
                ),
            }
        }
        Phrase::UpdateHasEdits(count) => write!(
            f,
            "The update cannot be finished: {count} {} neither the old nor the new version. \
             Revert the edits in {them} or move {them} elsewhere, then repeat the action.",
            plural(count, "file holds", "files hold"),
            them = plural(count, "it", "them")
        ),
        Phrase::Diverged { ahead, behind } => write!(
            f,
            "{ahead} {} not pushed, {behind} new on the server",
            count_noun(CountNoun::Commits, ahead)
        ),
        Phrase::MergeStopped(value) => write!(
            f,
            "Merge stopped: conflicts in {value} {}",
            files_word(value)
        ),
        Phrase::MoreCommits(value) => {
            write!(f, "{value} more {}", count_noun(CountNoun::Commits, value))
        }
        Phrase::CommitFiles(value) => write!(f, "Commit {value} {}", files_word(value)),
        Phrase::Committed(value) => write!(f, "committed: {value}"),
        Phrase::Lasted(value) => write!(f, "{value:.1}s"),
        Phrase::MergeInto(value) => write!(f, "Merge {value} into Current"),
        Phrase::NewBranchFrom(value) => write!(f, "New Branch from {value}…"),
        Phrase::SwitchTitle(value) => write!(f, "Switch to {value}?"),
        Phrase::UncommittedFiles(value) => write!(f, "{value} uncommitted {}", files_word(value)),
        Phrase::EditsStay(value) => write!(
            f,
            "{value} uncommitted {} will stay in the working copy",
            files_word(value)
        ),
        Phrase::ShownBranches { shown_count, total } => write!(f, "{shown_count} of {total}"),
        Phrase::MoreBranches(value) => write!(f, "{value} more - filter by name"),
        Phrase::BranchWithEdits(value) => write!(f, "Branch: {value}, its edits are back"),
        Phrase::BranchDeleted { name, hash } => {
            write!(f, "branch {name} deleted, its last commit is {hash}")
        }
        Phrase::OnlyHere { name, count } => write!(
            f,
            "{count} {} {} only on it and will be lost: {name}",
            count_noun(CountNoun::Commits, count),
            plural(count, "exists", "exist")
        ),
        Phrase::ChangeNumber { number, count } => write!(f, "Change {number} of {count}"),
        Phrase::ChangeExtent {
            first,
            last,
            old,
            new,
        } => change_extent(f, (first, last), (old, new)),
        Phrase::UnchangedLines(count) => {
            write!(f, "{count} unchanged {}", plural(count, "line", "lines"))
        }
        Phrase::SolvedOf {
            solved_count,
            total,
        } => write!(f, "{solved_count} of {total} resolved"),
        Phrase::ConflictOf { number, count } => write!(f, "Conflict {number} / {count}"),
        Phrase::ConflictsLeft { conflicts, files } => write!(
            f,
            "{conflicts} {} in {files} {}",
            plural(conflicts, "conflict", "conflicts"),
            files_word(files)
        ),
        Phrase::ConflictsInFile { conflicts } => write!(
            f,
            "{conflicts} {} left in this file",
            plural(conflicts, "conflict", "conflicts")
        ),
        Phrase::PointMade { days } => write!(
            f,
            "Point made: you can return to it for {days} {}",
            plural(days, "day", "days")
        ),
        Phrase::SincePoint(value) => write!(f, "Since Point {value}"),
        Phrase::BeforeFileRevert(value) => write!(f, "before {value} was reverted"),
        Phrase::RevertAllNote { files, time } => write!(
            f,
            "{files} {} will be as of {time}, and the files created since go to the trash. A point is made first, so you can come back.",
            files_word(files)
        ),
        Phrase::LineHistory(value) => write!(f, "History of Line {value}"),
        Phrase::LinesHistory { first, last } => write!(f, "History of Lines {first}-{last}"),
        Phrase::HistoryOf(value) => write!(f, "{value} · renames included"),
        Phrase::PickStopped(value) => write!(
            f,
            "Cherry-pick stopped: conflicts in {value} {}",
            files_word(value)
        ),
        Phrase::RevertStopped(value) => write!(
            f,
            "Revert stopped: conflicts in {value} {}",
            files_word(value)
        ),
        Phrase::CommitCount(value) => {
            write!(f, "{value} {}", count_noun(CountNoun::Commits, value))
        }
        Phrase::NoRecentRequest(value) => write!(
            f,
            "!{value} is not among the recent ones: paste a link to the MR"
        ),
        Phrase::FilesIn(value) => write!(f, "{value} {}", files_word(value)),
        Phrase::RequestInStatus(value) => write!(f, "MR !{value}"),
        Phrase::NewCommits { number, count: 0 } => write!(f, "Commits in !{number} have changed"),
        Phrase::NewCommits { number, count } => write!(f, "New commits in !{number}: {count}"),
        Phrase::RefreshRequest(0) => write!(f, "Refresh ↓"),
        Phrase::RefreshRequest(count) => write!(f, "Refresh ↓{count}"),
        Phrase::NewCommitsToShow { number, count } => {
            write!(f, "{} - refresh", Phrase::NewCommits { number, count })
        }
        Phrase::RequestClosed(value) => write!(f, "MR !{value} is closed"),
        Phrase::RequestIsFresh(value) => write!(f, "Nothing new in !{value}"),
        Phrase::UntouchedInRequest(value) => write!(f, "MR !{value} · file not changed in the MR"),
        Phrase::SshWorks(value) => write!(f, "SSH key works · signed in as {value}"),
        Phrase::GhSignedIn(value) => write!(f, "gh: signed in as {value}"),
        Phrase::TokenUntil((year, month, day)) => {
            write!(
                f,
                "The token works until {} {day}, {year}",
                month_name(month)
            )
        }
        Phrase::CheckedAt { hour, minute } => write!(f, "checked at {hour}:{minute:02}"),
        Phrase::EditsInStash(stash) => write!(
            f,
            "they are waiting in git stash: restore them with git stash pop --index '{stash}'"
        ),
        Phrase::EditsOutliveBranch(name) => write!(
            f,
            "the edits left on branch {name} will not return by themselves: they stay in git stash"
        ),
        Phrase::SubmoduleShift { old, new } => write!(f, "submodule: {old} → {new}"),
        Phrase::SubmoduleCommit(commit) => write!(f, "submodule: {commit}"),
        Phrase::LfsOnServer { kind, facts } => {
            let kind = lfs_kind(kind);

            write!(
                f,
                "the pointer is on disk, the {kind} itself is on the server: {facts}"
            )
        }
        Phrase::LfsNeedsProgram {
            kind,
            facts,
            program,
        } => {
            let kind = lfs_kind(kind);
            write!(
                f,
                "file under LFS: the pointer is on disk, the {kind}, {facts}, is on the server. "
            )?;
            match &*program {
                "" => write!(f, "git-lfs is not found in PATH"),
                program => write!(f, "git-lfs does not run: {program}"),
            }
        }
        Phrase::LfsProgress {
            done,
            total,
            remote,
        } => write!(f, "{done} of {total} · {remote}"),
        Phrase::LfsPulled(path) => write!(f, "{path} is downloaded"),
        Phrase::ChooseProgram(program) => write!(f, "The {program} Program"),
        Phrase::HttpStatus(code) => write!(f, "the server answered with code {code}"),
    }
}

/// Слово `noun` при числе `count`.
const fn lfs_kind(kind: LfsKind) -> &'static str {
    match kind {
        LfsKind::Picture => "picture",
        LfsKind::Video => "video",
        LfsKind::Document => "document",
        LfsKind::Archive => "archive",
        LfsKind::File => "file",
    }
}

const fn count_noun(noun: CountNoun, count: usize) -> &'static str {
    match noun {
        CountNoun::Files => files_word(count),
        CountNoun::Frames => plural(count, "frame", "frames"),
        CountNoun::Pages => plural(count, "page", "pages"),
        CountNoun::Phrases => plural(count, "phrase", "phrases"),
        CountNoun::Methods => plural(count, "method", "methods"),
        CountNoun::Properties => plural(count, "property", "properties"),
        CountNoun::Classes => plural(count, "class", "classes"),
        CountNoun::Constants => plural(count, "constant", "constants"),
        CountNoun::Keywords => plural(count, "keyword", "keywords"),
        CountNoun::Variables => plural(count, "variable", "variables"),
        CountNoun::Words => plural(count, "word", "words"),
        CountNoun::Carets => plural(count, "cursor", "cursors"),
        CountNoun::Commits => plural(count, "commit", "commits"),
    }
}

/// Какие строки изменены, от `first` до `last`, и сколько их было и стало. У удалённого `last` -
/// строка перед ним.
fn change_extent(
    f: &mut fmt::Formatter,
    (first, last): (usize, usize),
    (old, new): (usize, usize),
) -> fmt::Result {
    match (first, last) {
        (_, 0) => write!(f, "· at the start of the file")?,
        (first, last) if last < first => write!(f, "· after line {last}")?,
        (first, last) if last == first => write!(f, "· line {first}")?,
        _ => write!(f, "· lines {first}-{last}")?,
    }
    let noun = |count| plural(count, "line", "lines");
    match (old, new) {
        (0, new) => write!(f, " · {new} {} added", noun(new)),
        (old, 0) => write!(f, " · {old} {} deleted", noun(old)),
        (old, new) => write!(f, " · was {old} {}, now {new}", noun(old)),
    }
}

fn places(count: usize) -> String {
    match count {
        1 => "1 place".to_owned(),
        count => format!("{count} places"),
    }
}

/// Имя удалённого, а если оно пусто - просто сервер.
fn server(remote: Option<&str>) -> &str {
    remote.unwrap_or("the server")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_of_files_agrees_with_the_words_after_it() {
        /// Фраза по-английски, каким бы ни был язык теста.
        struct English(usize);

        impl fmt::Display for English {
            fn fmt(&self, f: &mut Formatter) -> fmt::Result {
                phrase(Phrase::UpdateHasEdits(self.0), f)
            }
        }

        let text = |count| English(count).to_string();
        assert!(text(1).contains("1 file holds neither"), "{}", text(1));
        assert!(
            text(1).contains("the edits in it or move it"),
            "{}",
            text(1)
        );
        assert!(text(2).contains("2 files hold neither"), "{}", text(2));
        assert!(
            text(2).contains("the edits in them or move them"),
            "{}",
            text(2)
        );
    }
}
