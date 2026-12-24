//! Тексты интерфейса на английском.

mod keys;
mod phrase;

pub(super) use keys::{act, context, group};
pub(super) use phrase::phrase;

use super::UiText;

pub(super) const fn text(key: UiText) -> &'static str {
    match key {
        UiText::Settings => "Settings",
        UiText::Files => "Files",
        UiText::StoredInFile => "Stored in file",
        UiText::AppliedAtOnce => "changes apply instantly",
        UiText::OpenFolder => "Open Folder",
        UiText::ForgetRecent => "Remove from Recent",
        UiText::FindFile => "Go to File",
        UiText::FindSymbolInFile => "Go to Symbol in File",
        UiText::FindSymbol => "Go to Symbol in Project",
        UiText::ProjectSearch => "Find in Files",
        UiText::ProjectReplace => "Replace in Files",
        UiText::ReplaceAll => "Replace All",
        UiText::ReplaceRow => "Replace",
        UiText::MatchCase => "Match Case",
        UiText::WholeWord => "Whole Word",
        UiText::RegexSwitch => "Regular Expression",
        UiText::ChangedMeanwhile => "changed during the replacement",
        UiText::NoOpenFiles => "No open files",
        UiText::RecentProjects => "Recent projects",
        UiText::NoMatchesTitle => "No results",
        UiText::Open => "open",
        UiText::InOtherPane => "open to the side",
        UiText::EditsSaveToFile => "edits are saved to the file",
        UiText::NothingFoundLooksLike => "Nothing found, did you mean ",
        UiText::SearchForIt => "search for it",
        UiText::Branch => "Branch",
        UiText::Current => "current",
        UiText::SwitchTo => "switch",
        UiText::Close => "close",
        UiText::NothingFound => "Nothing found",
        UiText::SearchIncomplete => "some files were skipped because of an internal error",
        UiText::NothingToFix => "No quick fixes available",
        UiText::Name => "Name",
        UiText::Size => "Size",
        UiText::Fit => "Fit",
        UiText::DashInsert => "to insert",
        UiText::StyleOfTheme => "match theme",
        UiText::StyleGithubDark => "GitHub Dark",
        UiText::StyleGithubLight => "GitHub Light",
        UiText::Cut => "Cut",
        UiText::Copy => "Copy",
        UiText::Paste => "Paste",
        UiText::DocsAsText => "Show Doc Comments as Text",
        UiText::DocsRendered => "Render Doc Comments",
        UiText::SelectNextOccurrence => "Select Next Occurrence",
        UiText::SelectEveryOccurrence => "Select All Occurrences",
        UiText::SingleCaret => "Keep a Single Cursor",
        UiText::WrapLines => "Wrap Lines",
        UiText::WrapSetting => "Wrap lines",
        UiText::NoWrapLines => "Don't Wrap Lines",
        UiText::CloseItem => "Close",
        UiText::CloseOthers => "Close Others",
        UiText::CloseRight => "Close to the Right",
        UiText::CloseAll => "Close All",
        UiText::CopyPath => "Copy Path",
        UiText::CopyPathFromRoot => "Copy Relative Path",
        UiText::CopyName => "Copy File Name",
        UiText::OpenInOtherPane => "Open to the Side",
        UiText::NewFile => "New File",
        UiText::NewFolder => "New Folder",
        UiText::Rename => "Rename",
        UiText::Delete => "Delete",
        UiText::ViaThis => "via $this->",
        UiText::ViaSelf => "via self::",
        UiText::ViaStatic => "via static::",
        UiText::ViaParent => "via parent::",
        UiText::InUseImports => "in use imports",
        UiText::Reading => "read",
        UiText::Writing => "write (assignment, ++, --)",
        UiText::Definitions => "Definitions",
        UiText::Implementations => "Implementations",
        UiText::Usages => "Usages",
        UiText::InNewWindow => "in a new window",
        UiText::OpenFolderDots => "Open Folder…",
        UiText::QuitWithoutSaving => "Quit Without Saving",
        UiText::CloseWithoutSaving => "Close Without Saving",
        UiText::SaveBeforeQuit => "Save changes before quitting?",
        UiText::SaveBeforeClose => "Save changes before closing?",
        UiText::UnsavedWillBeLost => "Unsaved changes will be lost",
        UiText::DontSave => "Don't Save",
        UiText::Cancel => "Cancel",
        UiText::TrashQuestion => "Move to trash?",
        UiText::TrashGoesWithContents => "will be moved to the trash with everything inside",
        UiText::TrashGoes => "will be moved to the trash",
        UiText::ToTrash => "Move to Trash",
        UiText::NameTaken => "Name already taken",
        UiText::TakenWhereCopied => "already exists in the destination folder",
        UiText::TakenWhereMoved => "already exists in the destination folder",
        UiText::Replace => "Replace",
        UiText::Skip => "Skip",
        UiText::KeepBoth => "Keep Both",
        UiText::NameNotUtf8 => "Replace the characters that aren't valid UTF-8",
        UiText::ChangedFilesUnknown => "Couldn't get the list of changed files: git didn't respond",
        UiText::ShowReview => "show changes",
        UiText::CopyNotWritten => {
            "Couldn't write the recovery copy: until the file is saved, the changes exist only in this window"
        }
        UiText::RestoreHint => "restoring opens them in tabs with unsaved changes",
        UiText::Discard => "Discard",
        UiText::Restore => "Restore",
        UiText::WorkOpening => "Opening",
        UiText::WorkListing => "Reading folder",
        UiText::WorkSaving => "Saving",
        UiText::WorkChoosing => "Choosing folder",
        UiText::WorkSearching => "Searching",
        UiText::WorkReplacing => "Replacing",
        UiText::WorkSavingSettings => "Saving settings",
        UiText::WorkBranching => "Branches",
        UiText::WorkViewing => "Loading",
        UiText::WorkSwitching => "Switching branch",
        UiText::WorkConnecting => "Checking connections",
        UiText::WorkDefining => "Asking server",
        UiText::WorkProviding => "Installing server",
        UiText::WorkIndexing => "Indexing",
        UiText::WorkReferencing => "Indexing usages",
        UiText::WorkReadingVideoFrame => "Video frame",
        UiText::WorkMoving => "Moving",
        UiText::WorkCopying => "Copying",
        UiText::Changes => "Changes",
        UiText::List => "List",
        UiText::Tab => "Tab",
        UiText::SectionView => "Appearance",
        UiText::SectionLanguages => "Languages",
        UiText::SectionConnections => "Connections",
        UiText::SectionChecks => "Checks",
        UiText::SectionEnvironment => "Environment",
        UiText::AllInPlace => "Everything is installed",
        UiText::Recheck => "Recheck",
        UiText::RecheckNote => "programs and files the editor needs",
        UiText::Programs => "Programs",
        UiText::LanguageServers => "Language servers",
        UiText::Grammars => "Highlighting grammars",
        UiText::GrammarsNote => "Run tools/grammars.py in the PepeCode source folder",
        UiText::EnvironmentNote => "Click a row to copy its install command or the path found",
        UiText::WorkCheckingEnvironment => "Environment",
        UiText::UseGit => "blame, branches, change review",
        UiText::UseVideo => "video frame and details",
        UiText::UseTar => "tar archives",
        UiText::UseXz => "xz archives",
        UiText::UseSevenZ => "7z archives",
        UiText::UseRar => "rar archives",
        UiText::UseCurl => "connection checks, language server installs",
        UiText::Install => "Install",
        UiText::OpenLink => "Open Link",
        UiText::Understood => "Got It",
        UiText::RunInTerminal => "Install command copied: run it in a terminal",
        UiText::PackageNote => "Installed by the system, which will ask for the administrator password",
        UiText::OwnInstallNote => "Installed automatically, with progress in the status bar",
        UiText::InstallerFailed => "the installer stopped with an error",
        UiText::ClaudeSetupNote => "To install Claude Code, follow the instructions on its page",
        UiText::RustSetupNote => "To install cargo and rustup, follow the instructions on their page",
        UiText::ForVideo => "video previews",
        UiText::ForGit => "branches and blame",
        UiText::ForDownload => "downloading the language server",
        UiText::ForChat => "Claude chats",
        UiText::WorkInstalling => "Installing",
        UiText::UseBzip2 => "bzip2 archives",
        UiText::UseZstd => "zstd archives",
        UiText::UseClaude => "Claude chats",
        UiText::UseNode => "JavaScript and TypeScript server",
        UiText::UseRust => "installing servers with cargo and rustup",
        UiText::ThemeGraphite => "Graphite",
        UiText::ThemeDark => "dark",
        UiText::ThemePaper => "Paper",
        UiText::ThemeLight => "light",
        UiText::ThemeMidnight => "Midnight",
        UiText::ThemeForOled => "for OLED",
        UiText::ThemeSand => "Sand",
        UiText::ThemeWarm => "warm",
        UiText::ThemeForest => "Forest",
        UiText::ThemeDarkGreen => "dark green",
        UiText::SampleFrom => "from",
        UiText::SampleComment => "    // TTL from config",
        UiText::Theme => "Theme",
        UiText::HighlightStyle => "Syntax highlighting",
        UiText::OverAnyTheme => "on top of any theme",
        UiText::Font => "Font",
        UiText::FontSize => "Font size",
        UiText::FontSizeNote => "Scales the whole interface · 8 to 40",
        UiText::CodeSize => "Code font size",
        UiText::EditorGroup => "Editor",
        UiText::InlayHints => "Inlay hints",
        UiText::InlayHintsNote => "Parameter names in calls, from the language server",
        UiText::InvisibleCharacters => "Invisible characters",
        UiText::InvisibleCharactersNote => "Zero-width spaces and text direction marks",
        UiText::ChangedFolders => "Highlight changed folders",
        UiText::ChangedFoldersNote => "Folders with modified or new files are blue in the tree",
        UiText::OwnColors => "Custom colors on top of the theme",
        UiText::OwnColorsNote => "color.* keys in the settings file",
        UiText::OpenFile => "Open File",
        UiText::WithServer => "With a language server",
        UiText::WithServerNote => "navigation, usages, errors",
        UiText::HighlightOnly => "Highlighting only",
        UiText::ServerInstalled => "Missing servers are installed automatically.",
        UiText::NotSet => "not set",
        UiText::GitlabHost => "GitLab host",
        UiText::GitlabHostNote => "Token from GITLAB_TOKEN, sent only to this host",
        UiText::ConnectionsNote => "git, GitHub, GitLab, and SSH keys",
        UiText::Check => "Check",
        UiText::Report => "Report",
        UiText::ChangedLines => "Changed Lines",
        UiText::WholeProject => "Whole Project",
        UiText::WhenAndWhat => "When and what",
        UiText::WhatToCheck => "Check in the background",
        UiText::WhatToCheckNote => "Lines changed since HEAD or all project files",
        UiText::ChecksNote => "commands that take file paths and print \"file:line: message\"",
        UiText::AnyFiles => "any files",
        UiText::OpenButton => "Open",
        UiText::NewCheck => "New check",
        UiText::NewCheckNote => "Opens a sample sh script in a tab",
        UiText::Add => "Add",
        UiText::ChecksMarks => "Issues get a yellow underline, a mark by the scrollbar, and a tooltip.",
        UiText::ChecksInSettings => "In the settings file: check.name = command {files}.",
        UiText::NoSettingsDir => "Settings folder not found: HOME is not set",
        UiText::LanguageOff => "off",
        UiText::PreparingServer => "preparing the server…",
        UiText::HighlightOnlyState => "highlighting only",
        UiText::ServerRunning => "server running",
        UiText::ServerWithFirstFile => "server starts with the first file",
        UiText::CheckSubject => "check",
        UiText::ModuleSubject => "language",
        UiText::NoEquals => "missing equals sign",
        UiText::LanguageGroup => "Language",
        UiText::LanguageOfSystem => "System",
        UiText::InterfaceLanguage => "Interface language",
        UiText::CommandHelp => "\
Usage: pepe [PATH]

PATH is a file or a project folder; without it, the last project opens.

  --version  print the version
  --help     print this help",
        UiText::GrammarsOutdated => "Highlighting grammars are outdated, rebuild them: tools/grammars.py",
        UiText::CheckUpdates => "Check for updates",
        UiText::CheckUpdatesNote => "At startup and once a day. Nothing is installed without your click.",
        UiText::CheckUpdatesButton => "Check for Updates",
        UiText::UpdatesNotChecked => "No update checks yet",
        UiText::CheckingUpdates => "Checking…",
        UiText::LatestVersion => "Up to date",
        UiText::WhatsNew => "What's New",
        UiText::WhatsNewHere => "What's new in this version",
        UiText::Changelog => "Changelog",
        UiText::SourceCode => "Source code",
        UiText::SectionAbout => "About",
        UiText::BuiltFromSources => "Built from source, updates aren't checked",
        UiText::Later => "Later",
        UiText::Update => "Update",
        UiText::UpdateFailed => "Update failed",
        UiText::Restart => "Restart",
        UiText::Repeat => "Try Again",
        UiText::CancelDownload => "Cancel",
        UiText::RestartKeepsTabs => "Takes effect after a restart. Your tabs and cursors will be restored.",
        UiText::RestartLosesTabs => "Takes effect after a restart. The tabs in this window won't be restored.",
        UiText::RestartStopsClaude => "Takes effect after a restart. It will interrupt Claude's response.",
        UiText::UnpackingVersion => "Unpacking and verifying",
        UiText::UpdatesNotConfigured => "update checks aren't configured",
        UiText::NotInstalledVersion => "the pepe command doesn't point to an installed version",
        UiText::BadUpdateSignature => "signature mismatch",
        UiText::BadUpdateDescription => "the version description can't be read",
        UiText::NoCurl => "curl is required",
        UiText::NoDiskSpace => "not enough disk space",
        UiText::UpdateIsBusy => "another window is still installing an update",
        UiText::UpdateCancelled => "download canceled",
        UiText::SettingsTemplate => "\
# PepeCode settings. Each line is `key = value`, a hash sign starts a comment.
# Settings apply when this file is saved.

# Theme: dark, light, midnight, sand, forest.
theme = dark

# Interface language: system (same as the system), ru (Russian), en (English).
ui_language = system

# Syntax highlighting style on top of the theme: theme (match the theme), idea (Darcula from
# IDEA), Helix themes darcula, onedark, monokai, dracula, nord, solarized_dark, gruvbox,
# catppuccin_mocha, tokyonight, github_dark, github_light.
syntax = theme

# Font size in pixels, 8 to 40. The whole interface scales with it.
font_size = 13

# Code font size in the editor, 8 to 40; same as font_size if not set. Change it with Ctrl and
# the mouse wheel or by pinching over the text; the interface stays the same.
# code_size = 13

# Wrap long lines to the pane width: on or off. Applies to newly opened tabs, each tab can be
# switched separately.
wrap = off

# Indentation: auto (detect from the file), tab, or the number of spaces from 1 to 16. Tab width
# is a number from 1 to 16. Add a language name to set it for one language. The project's
# .editorconfig takes precedence.
# indent = auto
# tab_width = 4
# indent.typescript = 2
# tab_width.go = 8

# Language server hints right in the code, such as types and parameter names: on or off.
inlay_hints = on

# Mark invisible characters in the text, such as zero-width spaces and text direction marks:
# on or off.
invisible_characters = on

# Show folders that contain modified, added, or untracked files in the color of modified files:
# on or off.
changed_folders = on

# Check for a new version at startup and once a day: on or off. It is never installed on its own.
check_updates = on

# A single color on top of the theme, as #rrggbb:
# background, chrome, inset, raised, text, muted, dim, disabled, hair, strong, control,
# hover, active, shown, current, cursor, accent, selection, picked, primary, primary_hover,
# on_primary, thumb, found, changed, removed, error, warning, success, info, added,
# modified, deleted, untracked, conflict, foreign, blame_new, blame_old,
# file type icons: file.php, file.script, file.json, file.markdown, file.style,
# file.markup, file.rust, file.config, file.sql, file.image, file.archive, file.shell,
# and syntax highlighting kinds: keyword, string, comment, function, type, constant,
# property, tag, namespace, punctuation, operator, variable.parameter...
# color.cursor = #fcaccb

# Language modules: syntax highlighting. A language that is off isn't parsed at all.
language.php = on
language.javascript = on
language.typescript = on
language.rust = on
language.html = on
language.json = on
language.css = on
language.sql = on

# An enabled language gets highlighting and a language server (go to definition and
# implementation, find usages). The server is found or installed automatically and starts with
# the first open file of the language. Built-in servers: php - PHPantom, javascript and
# typescript - typescript-language-server, rust - rust-analyzer. To use your own server for any
# language or instead of a built-in one:
# server.php = program arguments
# The program is looked up in PATH or by its full path (may start with ~/); {dir} is the server
# folder in ~/.local/share/pepe/servers, and {dir}/path is taken from PATH by file name if it is
# there. Your own command installs nothing unless you set how to install it:
# server.php.install = download tar.gz-archive-url sha256 version
# server.php.install = npm package@version package@version
# server.php.install = cargo crate@version
# server.php.install = rustup component
# server.php.install = package system-package
# Server name in the install dialog and in the environment check:
# server.php.name = name

# GitLab host for the connection report. The token from the GITLAB_TOKEN environment variable
# is sent only to this host.
# gitlab = git.example.com

# Your own code checks (Checks section in settings): the command takes file paths and prints
# issues as file:line: message; {files} is where the paths go in the command.
# Scope: changed - files changed in git and only their changed lines, project - all files.
# checks.scope = changed
# File extensions for a check, separated by spaces, go to .files; without it all files are checked.
# check.my-rule = ~/.config/pepe/checks/my-rule.sh {files}
# check.my-rule.files = extension another
# A check that is off doesn't run but stays in the settings.
# check.my-rule.enabled = off

# Keyboard: key.<action> = shortcuts separated by commas, none for no shortcut. Only differences
# from the defaults are written; the Keyboard section in settings does it for you. A shortcut is
# modifiers Ctrl, Alt, Shift, Super and a key joined with plus signs; Latin letters, punctuation
# by name: Comma, Period, Slash, Semicolon, Quote, BracketLeft, BracketRight, Backslash, Minus,
# Equal, Backquote, Space; arrows Left, Right, Up, Down; PageUp, PageDown; numpad Num0-Num9,
# NumAdd, NumSubtract, NumMultiply, NumDivide, NumDecimal.
# key.code.signature = none

# Claude Code chats: the launch command (chats are hidden in the editor for now).
# The permission mode and model are set by its arguments.
# claude = claude --permission-mode acceptEdits
",
        UiText::CheckTemplate => "#!/bin/sh
# A custom PepeCode check. Takes file paths and prints issues as
#   file:line: message
# The editor shows them with a yellow underline as you type and in the background: for changed
# files or the whole project (settings, \"Checks\" section).
# Example: lines longer than 120 characters.
for file in \"$@\"; do
    # Counts characters even if awk counts bytes: UTF-8 continuation bytes are removed.
    FILE=\"$file\" LC_ALL=C awk '{ gsub(/[\\200-\\277]/, \"\") }
        length > 120 { print ENVIRON[\"FILE\"] \":\" NR \": line longer than 120 characters\" }' < \"$file\"
done
",
        UiText::FileChangedOnDisk => "File changed on disk",
        UiText::ChangedWithEdits => "changed on disk while the tab has unsaved changes: load the version from disk or overwrite it with yours.",
        UiText::FileIsReadOnly => "File is read-only",
        UiText::ReadOnlyWithEdits => "is write-protected: overwrite it and keep the protection, or don't save for now.",
        UiText::WriteReadOnly => "Overwrite",
        UiText::ChangedNoEdits => "changed on disk, the tab has no unsaved changes.",
        UiText::WriteOwn => "Overwrite",
        UiText::TakeFromDisk => "Load from Disk",
        UiText::FileDeletedFromDisk => "File deleted from disk",
        UiText::DeletedWithEdits => "was deleted from disk while the tab has unsaved changes: close it without them or save the file again.",
        UiText::SaveAgain => "Save Again",
        UiText::CloseTab => "Close Tab",
        UiText::DeletedTabCloses => "was deleted from disk, the tab will close.",
        UiText::CannotCopyIntoItself => "a folder can't be copied into itself",
        UiText::CannotMoveIntoItself => "a folder can't be moved into itself",
        UiText::NeedName => "enter a name",
        UiText::ActCopying => "copying",
        UiText::ActRenaming => "renaming",
        UiText::ActMoving => "moving",
        UiText::NoWriteRights => "no permission to write to this folder",
        UiText::UndoBusy => "The previous undo is still running",
        UiText::NothingToUndo => "Nothing to undo in the tree",
        UiText::NothingToRedo => "Nothing to redo in the tree",
        UiText::WindowClosesAfterSave => "The window will close once the files are saved",
        UiText::ActCreating => "creating",
        UiText::ActDeleting => "deleting",
        UiText::Searching => "Searching…",
        UiText::NoMatches => "no results",
        UiText::WhatToSearch => "Type to search in project files",
        UiText::AskFind => "Find",
        UiText::AskGrep => "Find in Files",
        UiText::AskFile => "File",
        UiText::AskSymbolInFile => "Symbol in File",
        UiText::AskSymbol => "Symbol in Project",
        UiText::AskBranch => "Review Branch",
        UiText::AskCheckout => "Switch Branch",
        UiText::AskReview => "Merge request or pull request link (Ctrl+V)",
        UiText::AskGitlab => "GitLab host, for example git.example.com",
        UiText::GitlabGroup => "GitLab",
        UiText::NotReviewLink => "Not a merge request or pull request link",
        UiText::ReadingFileList => "Reading the file list…",
        UiText::FileNameHint => "File name or parts of it: SesLoTe",
        UiText::SymbolNameHint => "Class, function, or method name or parts of it: SesLoTe",
        UiText::StepRepository => "finding the repository",
        UiText::StepMainBranch => "asking the server for the main branch",
        UiText::StepFetch => "fetching the branch",
        UiText::StepWorktree => "checking out files into a separate folder",
        UiText::StepDiff => "computing changes",
        UiText::NoCacheDir => "cache folder not found: HOME is not set",
        UiText::ProcessKilled => "the program was killed by a signal",
        UiText::BranchNeedsProject => "open a project to review a branch",
        UiText::NoProject => "No folder is open",
        UiText::CacheNoParent => "the cache folder has no parent",
        UiText::NotResponding => "not responding",
        UiText::No => "none",
        UiText::NotInstalled => "not installed",
        UiText::NotSetNeuter => "not set",
        UiText::NotSetFeminine => "not set",
        UiText::GhNotInstalled => "not installed or not signed in",
        UiText::GitlabNoHost => "GitLab: host not set",
        UiText::IsSet => "set",
        UiText::ApiNoAnswer => "not responding or the token was rejected",
        UiText::Recent => "Recent",
        UiText::NoChangesFromBase => "No changes since the review revision",
        UiText::NoChangedLines => "No changed lines in this file",
        UiText::ChatEnded => "Claude chat ended: the next message in its tab will start it again",
        UiText::NoSavedChats => "No saved chats",
        UiText::ClaudeLabel => "Claude: ",
        UiText::NoHome => "HOME is not set",
        UiText::EmptyClaudeCommand => "the claude command is empty",
        UiText::ClaudeNoPipes => "claude has no input and output pipes",
        UiText::UserDenied => "denied by the user",
        UiText::InternalError => "Internal error, see the log for details",
        UiText::EmptyCommand => "the command is empty",
        UiText::UnitB => "B",
        UiText::UnitKb => "KB",
        UiText::UnitMb => "MB",
        UiText::UnitGb => "GB",
        UiText::UnitTb => "TB",
        UiText::NotRegularFile => "not a regular file",
        UiText::NoExplanation => "no explanation",
        UiText::DownloadKilled => "download interrupted: curl was stopped",
        UiText::ServerRestarted => "Language server stopped and was restarted",
        UiText::EmptyServerCommand => "the server command is empty",
        UiText::ServerNoPipes => "the server has no input and output pipes",
        UiText::NoBuildForSystem => "no prebuilt binary for this system",
        UiText::ChecksumMismatch => "archive checksum mismatch",
        UiText::NoLanguageForFile => "its language is turned off, or the file isn't text or is over 1 MB",
        UiText::PhraseKind => "phrase",
        UiText::CompletionClash => "Completion not inserted: the server's edit overlaps the typed word",
        UiText::DocParams => "Parameters:",
        UiText::DocReturns => "Returns:",
        UiText::DocType => "Type:",
        UiText::DocThrows => "Throws:",
        UiText::DocSee => "See also:",
        UiText::InstallGrammars => "install it with tools/grammars.py from the pepe sources",
        UiText::NoGrammar => "the language has no grammar",
        UiText::NoUnpackOutput => "unpacking produced no output",
        UiText::GzNotArchive => "a compressed file, not an archive: unpacking gives a single file",
        UiText::SevenZOnlyUnpack => "7z archives can only be unpacked",
        UiText::RarOnlyUnpack => "RAR archives can only be unpacked",
        UiText::ArchiveStem => "archive",
        UiText::ArchiveHugeHeader => "a file header in the archive is over 1 MB",
        UiText::Unpacking => "Unpacking…",
        UiText::Unpack => "Unpack",
        UiText::ReadingContents => "Reading contents…",
        UiText::ArchiveUnreadable => "Can't read the archive",
        UiText::GettingFrame => "Getting a frame…",
        UiText::FrameFailed => "Couldn't get a frame",
        UiText::MarkdownUnreadable => "Can't read the page",
        UiText::PdfUnreadable => "Can't read the PDF",
        UiText::PictureUnreadable => "Can't read the image",
        UiText::BinaryFile => "Binary file",
        UiText::OpenInPlayer => "Open in Player",
        UiText::PdfNotParsed => "PDF can't be parsed",
        UiText::PdfEncrypted => "the PDF is encrypted and can't be opened",
        UiText::UnexpectedColor => "unexpected color type",
        UiText::PdfNoPages => "the PDF has no pages",
        UiText::DecoderFailed => "the image decoder stopped with an error",
        UiText::NotPicture => "not a PNG, JPEG, or GIF",
        UiText::PictureTooBigForMemory => "the image doesn't fit in memory",
        UiText::NoPictureSize => "the file has no image dimensions",
        UiText::GifNoFrames => "the GIF has no frames",
        UiText::FfmpegNoFrame => "ffmpeg couldn't extract a frame",
        UiText::VideoFrameNotParsed => "the video frame can't be decoded",
        UiText::SplitEven => "· double-click to split evenly",
        UiText::NotNow => "This action isn't available right now",
        UiText::ClipboardStopped => "reading was interrupted",
        UiText::ClipboardBusy => "The clipboard is still busy with the previous paste",
        UiText::LastPasteWaits => "the previous paste is still waiting for a response",
        UiText::EditInSettings => "Not edited: settings are open, press Esc to return to the text",
        UiText::EditInFiles => "Not edited: the file panel has focus, press Esc to return to the text",
        UiText::NothingToSplit => "Nothing to split: the pane has only one tab",
        UiText::NoRoomToSplit => "Pane not split: not enough room for a new one",
        UiText::NoTabsToClose => "Nothing to close: no open tabs",
        UiText::NoOtherTabs => "Nothing to close: the pane has only one tab",
        UiText::NoTabsToTheRight => "Nothing to close: no tabs to the right",
        UiText::NoPaneToClose => "Pane not closed: it's the only one",
        UiText::NothingToMerge => "Nothing to merge: there's only one pane",
        UiText::NothingToRename => "nothing to rename here",
        UiText::ServerCannotRename => "the language server can't rename symbols",
        UiText::ServerNotReady => "the language server isn't ready",
        UiText::ServerPreparing => "Preparing the language server…",
        UiText::ServerCannotFindSymbols => "The language server can't search for project symbols",
        UiText::NoFileOutline => "This file has no symbol list",
        UiText::ParsingFile => "Parsing the file…",
        UiText::NoSymbolsInFile => "No symbols in this file",
        UiText::NoRunningServer => "Symbols come from a language server, and it starts with the first open file of its language",
        UiText::ServerDied => "the language server stopped without responding",
        UiText::RenameMovesFiles => "the server wants to rename files along with the symbol",
        UiText::RenamesOutsideFiles => "the server returned edits outside of files",
        UiText::FilesChangedMeanwhile => "the files changed while the edits were being prepared",
        UiText::SymbolRename => "Rename symbol",
        UiText::ApplyRename => "Apply",
        UiText::WriteOverChanges => "The edits are based on the previous contents: saving will discard the other program's changes.",
        UiText::OverwriteForeign => "Overwrite",
        UiText::EditWhileOpening => "Not edited: the file is still opening",
        UiText::EditNotEditable => "Not edited: the text in this tab can't be edited right now",
        UiText::PasteDropped => "Paste canceled: the text or cursor changed in the meantime",
        UiText::PasteNotEditable => "Can't paste: the text in this tab can't be edited right now",
        UiText::CutNotEditable => "Can't cut: the text in this tab can't be edited right now",
        UiText::WaylandOnly => "the clipboard works only on Wayland",
        UiText::PanicSeries => "three internal errors in a row: see the log for details",
        UiText::Unsupported => "not supported on this system: pepe runs only on Linux",
        UiText::GitName => "name",
        UiText::GitEmail => "email",
        UiText::ProjectOrigin => "project origin",
        UiText::GitlabToken => "GITLAB_TOKEN token",
        UiText::SshKeys => "SSH keys",
        UiText::ServerStopped => "Language server stopped",
        UiText::HighlightStopped => "The syntax highlighting thread stopped: see the log for details",
        UiText::ChatLimit => "[subscription limit reached]",
        UiText::SvgFailed => "SVG rendering stopped with an error",
        UiText::SvgNoSize => "no dimensions: width and height or viewBox",
        UiText::SvgTooLarge => "the SVG image doesn't fit in memory",
        UiText::SvgNotParsed => "SVG can't be parsed",
        UiText::RereadInEncoding => "Reopen with Encoding…",
        UiText::SaveInEncoding => "Save with Encoding…",
        UiText::Reread => "Reopen",
        UiText::RereadLosesEdits => "will be reloaded from disk: unsaved changes will be lost",
        UiText::SaveInUtf8 => "Save as UTF-8",
        UiText::UnencodableHint => "not saved: save it as UTF-8 or go back to editing",
        UiText::CloseFind => "Close Find",
        UiText::SectionKeys => "Keyboard",
        UiText::FindAct => "Find an action or shortcut",
        UiText::PressShortcut => "Press a shortcut",
        UiText::Recording => "Press a shortcut…",
        UiText::SearchByPress => "Search by Shortcut",
        UiText::AllActs => "All",
        UiText::ResetAll => "Reset All",
        UiText::AddShortcut => "Add Shortcut",
        UiText::ResetShortcut => "Reset",
        UiText::FreeShortcut => "Available",
        UiText::AlreadySet => "Already assigned",
        UiText::Assign => "Assign",
        UiText::RecordAgain => "Record Again",
        UiText::ResetAllQuestion => "Reset all shortcuts?",
        UiText::TypesText => "Without Ctrl or Alt, this key types text",
        UiText::SystemTakes => "No key press received: the system intercepts it",
        UiText::UnknownKey => "Unknown key",
        UiText::FileNotOpen => "no file is open",
        UiText::PushTitle => "Push Branch",
        UiText::PushButton => "Push",
        UiText::ReplaceOnServer => "Replace on Server",
        UiText::MergeAndPush => "Merge from Server and Push",
        UiText::ShowServerCommits => "Show Commits",
        UiText::PushNewCommits => "Push rejected: the server has new commits",
        UiText::PushDeclined => "The server declined the branch",
        UiText::NoServerAccess => "No access to the server: the key was refused",
        UiText::NoServerConnection => "No connection to the server",
        UiText::NoGitServer => "The repository has no origin server",
        UiText::PushFailed => "The branch was not pushed",
        UiText::BranchUpdateFailed => "The branch was not updated",
        UiText::MergeFailed => "The merge failed",
        UiText::GitOutputButton => "Git Output",
        UiText::CreateRequest => "Create MR",
        UiText::NothingToPush => "nothing to push: every commit is on the server",
        UiText::NothingToUpdate => "the branch is up to date",
        UiText::NoCurrentBranch => "a commit is checked out, not a branch",
        UiText::BranchNotOnServer => "the server has no such branch",
        UiText::DivergedTitle => "The Branch Has Diverged",
        UiText::MergeFromServer => "Merge from Server",
        UiText::OperationStopped => "stopped",
        UiText::ProtectedNoReplace => "The branch is protected: it cannot be replaced on the server",
        UiText::ResolveConflicts => "Resolve Conflicts",
        UiText::AbortMerge => "Abort Merge",
        UiText::StopWork => "Stop",
        UiText::WorkPushing => "Pushing",
        UiText::WorkFetching => "Fetching",
        UiText::WorkMerging => "Merging",
        UiText::FinishOperation => "finish or abort the merge in progress first",
        UiText::ServerCommitsTitle => "New Commits on the Server",
        UiText::Dismiss => "Cancel",
        UiText::MergeDone => "merge finished",
        UiText::MergeAborted => "merge aborted",
        UiText::AbortTitle => "Abort the Merge?",
        UiText::AbortNote => "Resolved conflicts and edits made during the merge will be lost",
        UiText::AbortFailed => "The merge was not aborted",
        UiText::GroupConflicts => "Conflicts",
        UiText::GroupStaged => "Staged",
        UiText::GroupModified => "Modified",
        UiText::GroupUntracked => "Untracked",
        UiText::StageAll => "Stage All",
        UiText::StageAllNew => "Stage All Untracked",
        UiText::UnstageAll => "Unstage All",
        UiText::StageOne => "Stage",
        UiText::UnstageOne => "Unstage",
        UiText::PartlyStaged => "partial",
        UiText::CommitMessage => "Commit message",
        UiText::MoreCommitActions => "More",
        UiText::WorkCommitting => "Committing",
        UiText::NoCommitMessage => "write a commit message",
        UiText::NothingStaged => "nothing is staged: add files",
        UiText::ConflictsRemain => "resolve the conflicts first",
        UiText::CommitRefusedByHook => "Commit not created: a hook refused",
        UiText::CommitFailed => "Commit not created",
        UiText::CommitKept => "The message and the index are kept",
        UiText::CommitWithoutHooks => "Commit Without Hooks…",
        UiText::RepeatCommit => "Retry",
        UiText::AmendTitle => "The Commit Is Already Pushed",
        UiText::AmendNote => "After amending, the branch will diverge from the server and can only be pushed with a replacement",
        UiText::AmendButton => "Amend",
        UiText::CommitAlreadyPushed => "the commit is already pushed: only unpushed commits can be undone",
        UiText::NoCommitsYet => "there are no commits yet",
        UiText::CommitUndone => "commit undone, the edits are kept",
        UiText::RevertFileTitle => "Revert the File?",
        UiText::RevertFileNote => "will return to the last commit, and the edits will be lost",
        UiText::RevertNewFileNote => "is new: it will go to the trash",
        UiText::RevertFileButton => "Revert",
        UiText::NoRepository => "the project has no git repository",
    }
}
