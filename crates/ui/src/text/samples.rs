//! Образцы текстов для перебора: длинные подстановки и по образцу на каждую фразу интерфейса.

use std::sync::Arc;

use pepe_core::PatternErrorKind;

use super::{CountNoun, LfsKind, Phrase, UiText, Wording};
use crate::keys::{Context, KeyAction};

/// Число подстановок: длиннее не бывает. Единицу оставляют фразы, которые считают с нуля.
pub(crate) const COUNT: usize = usize::MAX - 1;

/// Имя в сто двадцать знаков без единого пробела.
pub(crate) fn long_name() -> String {
    format!("{}.controller.spec.ts", "ОченьДлинноеИмяФайла".repeat(5))
}

/// Чем заполняется каждое текстовое место: длинные подстановки, какие бывают на деле.
pub(crate) fn long_samples() -> Vec<String> {
    let directories: Vec<_> = (1..=12)
        .map(|number| format!("директория{number}"))
        .collect();
    let output_line = "error: failed to push some refs to 'git@gitlab.example.com:group/project': \
        updates were rejected because the remote contains work that you do not have locally";

    vec![
        long_name(),
        format!("{}/{}", directories.join("/"), long_name()),
        format!("feature/{}", "very-long-branch-name-".repeat(5)),
        [output_line; 6].join("\n"),
        COUNT.to_string(),
        format!("{}-language-server", "extremely-configurable-".repeat(2)),
        "قائمة الملفات المفتوحة في المحرر مع أسماء طويلة جدا ".repeat(3),
    ]
}

fn words(text: &str) -> Arc<Wording> {
    Phrase::OfFile(text.into()).into()
}

/// Собирает фразы из перечисленных; фраза, которой в перечне нет, не даёт ему собраться.
macro_rules! every_phrase {
    ($($phrase:ident $fields:tt,)*) => {{
        // У фразы, чей вид зависит от поля, образцов несколько.
        #[allow(unreachable_patterns)]
        let _is_listed = |phrase: &Phrase| match phrase {
            $(Phrase::$phrase { .. } => {})*
        };

        vec![$(Phrase::$phrase $fields),*]
    }};
}

/// Каждая фраза интерфейса с подстановкой `text`.
pub(crate) fn phrases(text: &str) -> Vec<Phrase> {
    every_phrase![
        Because {
            text: words(text),
            reason: words(text)
        },
        RenamedTo {
            old: text.into(),
            new: text.into()
        },
        FileNames([text.into(), text.into()].into()),
        CommitSubject(text.into()),
        TextUntouched(words(text)),
        Several(
            [1, 2]
                .map(|_| Wording::from(Phrase::OfFile(text.into())))
                .into()
        ),
        ErrorAtLine(COUNT),
        NotRegularFile(text.into()),
        AndMore(COUNT),
        Version(text.into()),
        OfTotal {
            at: COUNT,
            total: COUNT
        },
        MatchesInFiles {
            matches: COUNT,
            has_more: true,
            files: COUNT
        },
        InsideDirectory(text.into()),
        SearchScope {
            directory: Some((text.into(), true)),
            mask: text.into()
        },
        DirectoryWithNested(text.into()),
        Page(COUNT),
        PageNotDrawn(COUNT),
        FoldedLines(COUNT),
        Count(CountNoun::Constants, COUNT),
        OfTotalHidden {
            at: COUNT,
            total: COUNT,
            hidden_count: COUNT
        },
        Untitled(COUNT),
        SaveUntitledQuestion(text.into()),
        UntitledWillBeLost { lines: COUNT },
        EditCount(COUNT),
        LineCount(COUNT),
        SavedTo(text.into()),
        NeedsService(text.into()),
        ClipboardNeeds(text.into()),
        TargetIsEdited(text.into()),
        Formatted {
            source: text.into(),
            lines: COUNT
        },
        NotFormatted(text.into()),
        NothingFormats(text.into()),
        SetUpFormatting(text.into()),
        ToLine(COUNT),
        ServerIsOff(text.into()),
        FormatLines(COUNT),
        NoProgramEither(words(text)),
        WholeFile(text.into()),
        FormatBy(text.into()),
        SaveAnd {
            count: COUNT,
            exit: true
        },
        SaveFilesAnd {
            count: COUNT,
            exit: true
        },
        SaveWithout {
            count: COUNT,
            skipped_note: text.into()
        },
        SaveOf {
            count: COUNT,
            total: COUNT
        },
        ForAllTaken(COUNT),
        UnpackedPartly {
            target: text.into(),
            skipped_count: COUNT
        },
        SourceRemains(text.into()),
        CheckCopyFailed(text.into()),
        LostCommits {
            commit: text.into(),
            worktree: text.into()
        },
        EditedReview {
            worktree: text.into()
        },
        RescueFound(COUNT),
        RescueUnreadable(text.into()),
        LinkRefused(text.into()),
        ChangedLinesUnknown(text.into()),
        ReplaceTruncated(words(text)),
        RescueNotText(text.into()),
        FileSpoiled {
            old_text: text.into(),
            new_text: text.into()
        },
        NoColor(text.into()),
        BadColor(text.into()),
        SettingsLine {
            line: COUNT,
            problem: words(text)
        },
        ProjectSettingsLine {
            line: COUNT,
            problem: words(text)
        },
        NoProjectSetting(text.into()),
        NoSuchLanguage(text.into()),
        ReversedPatternRange(text.into(), text.into()),
        RuleSkipped(words(text)),
        AddedRule {
            pattern: text.into(),
            language: text.into(),
            earlier: Some(text.into())
        },
        LanguageListNote {
            accept: text.into(),
            close: text.into(),
            below: COUNT
        },
        OnlyThisFile(text.into()),
        AlwaysOpen(text.into()),
        NoTheme(text.into()),
        NoStyle(text.into()),
        NoLanguage(text.into()),
        BadScope(text.into()),
        BadFontSize(text.into()),
        BadCodeSize(text.into()),
        BadIndent(text.into()),
        BadTabWidth(text.into()),
        BadGitlabHost(text.into()),
        NoSetting(text.into()),
        NoCheckSetting(text.into()),
        UnknownModule(text.into()),
        NoAct(text.into()),
        BadShortcut(text.into()),
        FixedAct(KeyAction::GitCloseRequest),
        LockedShortcut {
            shortcut: text.into(),
            context: Context::Prompt
        },
        TypingShortcut {
            shortcut: text.into(),
            context: Context::Prompt
        },
        ShortcutCollision {
            shortcut: text.into(),
            context: Context::Prompt,
            first: KeyAction::GitCloseRequest,
            second: KeyAction::GitCloseRequest
        },
        OnOff {
            subject: UiText::WindowClosesAfterSave,
            value: text.into()
        },
        CheckCode(text.into()),
        Missing(COUNT),
        NeedFor {
            purpose: words(text),
            subject: text.into()
        },
        SystemPackage(text.into()),
        ForArchives(text.into()),
        ForServer(text.into()),
        KeyringNeeds {
            program: text.into(),
            install: text.into()
        },
        PackageNotInstalled(text.into()),
        ServerFor(text.into()),
        HighlightFor(text.into()),
        CopiedText(text.into()),
        CodeSizeIs(text.into()),
        CheckNotRun(text.into()),
        ExitCode(i32::MIN),
        Seconds(text.into()),
        PageOf {
            page: COUNT,
            pages: COUNT
        },
        Number(COUNT),
        ShownPath(text.into()),
        LanguageIs {
            language: text.into(),
            server: Some(text.into())
        },
        EncodingIs(text.into()),
        TextLayout {
            line_break: "CRLF".into(),
            has_tabs: true,
            size: COUNT
        },
        CaretAt {
            line: COUNT,
            column: COUNT
        },
        PictureFacts {
            width: COUNT,
            height: COUNT,
            video: Some(text.into()),
            percent: Some(COUNT)
        },
        ContentInLfs(text.into()),
        VersionNumber(text.into()),
        Selected {
            chars: COUNT,
            lines: COUNT
        },
        ChangedOutside(text.into()),
        NotWrittenFiles {
            first: words(text),
            count: COUNT
        },
        PatternError {
            at: COUNT,
            problem: PatternErrorKind::NothingToRepeat
        },
        Replaced {
            count: COUNT,
            files: COUNT
        },
        Renamed {
            files: COUNT,
            undo: text.into()
        },
        RenameUndone(COUNT),
        RenameRedone(COUNT),
        RenameChecked {
            count: COUNT,
            files: COUNT
        },
        PlacesInGroup {
            checked: COUNT,
            count: COUNT,
            files: COUNT
        },
        PlacesElsewhere {
            count: COUNT,
            files: COUNT
        },
        PlacesInThisFile(COUNT),
        AtLine(COUNT),
        NextPlace(text.into()),
        NamesEdited {
            path: text.into(),
            count: COUNT
        },
        NotReplaced {
            done: words(text),
            failures: [Wording::from(Phrase::OfFile(text.into()))].into()
        },
        NotRead(text.into()),
        CopyName(COUNT),
        Exists(text.into()),
        NoRights(text.into()),
        Clipped {
            is_cut: true,
            count: COUNT,
            paste: text.into()
        },
        NoLongerText(text.into()),
        BadName(text.into()),
        UnsavedIn(text.into()),
        Act {
            act: UiText::WindowClosesAfterSave,
            name: text.into()
        },
        ActCount {
            act: UiText::WindowClosesAfterSave,
            count: COUNT
        },
        Done {
            is_undo: true,
            operation: words(text)
        },
        NotDone {
            is_undo: true,
            operation: words(text)
        },
        NotInPlace(text.into()),
        PlaceTaken(text.into()),
        Gone(text.into()),
        ChangedSince(text.into()),
        NotInTrash(text.into()),
        NotRestored(text.into()),
        OfFile(text.into()),
        NotSaved(text.into()),
        Capitalized(words(text)),
        VersionIsOut(text.into()),
        YouHaveVersion(text.into()),
        DownloadOf(text.into()),
        InstallationOf(text.into()),
        VersionInstalled(text.into()),
        MegabytesOf {
            done: COUNT,
            total: COUNT
        },
        OldVersionWorks {
            failure: words(text),
            version: text.into()
        },
        More(COUNT),
        ToastsWait(COUNT),
        VersionOf(text.into(), (2026, 12, 31)),
        VersionOfCommit(text.into(), text.into()),
        Date {
            year: u64::MAX,
            month: 12,
            day: 31
        },
        CheckedToday(59, 59),
        CheckedOn {
            month: 12,
            day: 31,
            hour: 23,
            minute: 59
        },
        NoConnectionTo(text.into()),
        UnknownFlag(text.into()),
        NotTrashed(text.into()),
        NotStarted(text.into()),
        ProgramFailed(text.into()),
        ProgramAnswerUnclear(text.into()),
        GitTooOld {
            version: text.into(),
            needed: text.into()
        },
        ExitUnknown(text.into()),
        NoAnswerIn(text.into()),
        GitSettingRefused(text.into()),
        NoProgram(text.into()),
        FileOverMb(u64::MAX),
        ServerRestartsBy {
            failure: words(text),
            key: text.into()
        },
        OpenBy(text.into()),
        RowNotButton {
            enter: text.into(),
            tab: text.into()
        },
        CodeSizeNote {
            wheel: text.into(),
            reset: text.into()
        },
        BuiltInFont(text.into()),
        CodeFontMissing(text.into()),
        FontListNote {
            accept: text.into(),
            close: text.into()
        },
        WrapNote(text.into()),
        ServerGives {
            definition: text.into(),
            implementation: text.into(),
            usages: text.into()
        },
        NothingToPaste {
            copy: text.into(),
            cut_shortcut: text.into()
        },
        SaveBeforeProject(text.into()),
        SaveBeforeBranch(text.into()),
        SaveBeforeGit(text.into()),
        ServerNotInstalled(text.into()),
        ServerNeeds(text.into()),
        BadServerFolder(text.into()),
        InstallProgram(text.into()),
        BadServerInstall(text.into()),
        ServerPackageNeedsVersion(text.into()),
        WalkLimit(COUNT),
        OfFiles {
            found_count: COUNT,
            files: COUNT
        },
        Symbols(COUNT),
        BranchIs(text.into()),
        Locals(COUNT),
        BadBranchName(text.into()),
        NoTrashUndo(text.into()),
        InstallMayGoOn(words(text)),
        FileTooLargeForServer(COUNT),
        NoServerFor(text.into()),
        Opening(text.into()),
        OnlyInLibraries(COUNT),
        Overrides {
            owner: text.into(),
            method: text.into()
        },
        Implements {
            owner: text.into(),
            method: text.into()
        },
        OverriddenIn(COUNT),
        Deprecated(text.into()),
        NoGrammarFile(text.into()),
        GrammarMismatch(text.into()),
        GrammarFailed(text.into()),
        GrammarAbi {
            name: text.into(),
            abi: COUNT,
            min: COUNT,
            max: COUNT
        },
        Package(text.into()),
        HighlightFailed(text.into()),
        HighlightOff(text.into()),
        NeedPackage {
            program: text.into(),
            package: text.into()
        },
        UnpackToFile(text.into()),
        UnpackToFolder(text.into()),
        AfterUnpack(text.into()),
        Unpacked(text.into()),
        ArchiveOver(text.into()),
        ArchiveFiles(COUNT),
        OutputOverMb {
            program: text.into(),
            megabytes: COUNT
        },
        SvgNotParsedAt(text.into()),
        PictureTooBig {
            width: COUNT,
            height: COUNT
        },
        PreviewTooBig(COUNT),
        SplitTo(9999.5),
        ReplaceBeyondList(COUNT),
        ShownFirst(COUNT),
        ReadFailed(text.into()),
        Unencodable(text.into(), 'щ'),
        NotInEncoding {
            sign: 'щ',
            encoding: text.into()
        },
        RereadIn(text.into()),
        NotReadIn {
            path: text.into(),
            encoding: text.into()
        },
        Overload {
            number: COUNT,
            total: COUNT
        },
        ChangedActs(COUNT),
        KeyErrors(COUNT),
        NothingOn(text.into()),
        ShortcutTakenBy([KeyAction::GitCloseRequest; 3].into()),
        WorksHere {
            context: Context::Prompt,
            act: KeyAction::GitCloseRequest
        },
        WorksThere {
            context: Context::Prompt,
            act: KeyAction::GitCloseRequest
        },
        OverlappedBy {
            context: Context::Prompt,
            act: KeyAction::GitCloseRequest
        },
        TakenBy(KeyAction::GitCloseRequest),
        NeighborHas {
            context: Context::Prompt,
            act: KeyAction::GitCloseRequest
        },
        TakenFrom {
            shortcut: text.into(),
            acts: [KeyAction::GitCloseRequest; 3].into()
        },
        ChangedCount(COUNT),
        PushTo {
            branch: text.into(),
            upstream: text.into()
        },
        PushNew {
            branch: text.into(),
            remote: Some(text.into())
        },
        PushNew {
            branch: text.into(),
            remote: None
        },
        PushToRemote(text.into()),
        UpdateFrom(text.into()),
        FetchFrom(text.into()),
        Fetched(Some(text.into())),
        Fetched(None),
        BranchNotOnServer(Some(text.into())),
        BranchNotOnServer(None),
        BranchNotFetched(text.into()),
        Pushed {
            branch: text.into(),
            count: COUNT
        },
        Updated {
            branch: text.into(),
            count: COUNT
        },
        UnfinishedUpdate {
            branch: text.into(),
            written: COUNT,
            total: COUNT
        },
        UpdateCanBeFinished { untouched: COUNT },
        UpdateHasEdits(COUNT),
        Diverged {
            ahead: COUNT,
            behind: COUNT
        },
        MergeStopped(COUNT),
        MoreCommits(COUNT),
        CommitFiles(COUNT),
        Committed(text.into()),
        Lasted(99999.5),
        MergeInto(text.into()),
        NewBranchFrom(text.into()),
        SwitchTitle(text.into()),
        UncommittedFiles(COUNT),
        EditsStay(COUNT),
        ShownBranches {
            shown_count: COUNT,
            total: COUNT
        },
        MoreBranches(COUNT),
        BranchWithEdits(text.into()),
        BranchDeleted {
            name: text.into(),
            hash: text.into()
        },
        OnlyHere {
            name: text.into(),
            count: COUNT
        },
        ChangeNumber {
            number: COUNT,
            count: COUNT
        },
        ChangeExtent {
            first: COUNT,
            last: COUNT,
            old: COUNT,
            new: COUNT
        },
        ChangeExtent {
            first: COUNT - 1,
            last: COUNT,
            old: COUNT,
            new: COUNT
        },
        UnchangedLines(COUNT),
        SolvedOf {
            solved_count: COUNT,
            total: COUNT
        },
        ConflictOf {
            number: COUNT,
            count: COUNT
        },
        ConflictsLeft {
            conflicts: COUNT,
            files: COUNT
        },
        ConflictsInFile { conflicts: COUNT },
        PointMade { days: COUNT },
        SincePoint(text.into()),
        BeforeFileRevert(text.into()),
        RevertAllNote {
            files: COUNT,
            time: text.into()
        },
        LineHistory(COUNT),
        LinesHistory {
            first: COUNT,
            last: COUNT
        },
        HistoryOf(text.into()),
        PickStopped(COUNT),
        RevertStopped(COUNT),
        CommitCount(COUNT),
        NoRecentRequest(text.into()),
        FilesIn(COUNT),
        RequestInStatus(u64::MAX),
        RequestClosed(u64::MAX),
        NewCommits {
            number: u64::MAX,
            count: COUNT
        },
        NewCommits {
            number: u64::MAX,
            count: 0
        },
        RefreshRequest(COUNT),
        NewCommitsToShow {
            number: u64::MAX,
            count: COUNT
        },
        NewCommitsToShow {
            number: u64::MAX,
            count: 0
        },
        RequestIsFresh(u64::MAX),
        UntouchedInRequest(u64::MAX),
        SshWorks(text.into()),
        GhSignedIn(text.into()),
        TokenUntil((2026, 12, 31)),
        CheckedAt {
            hour: 23,
            minute: 59
        },
        EditsInStash(text.into()),
        EditsOutliveBranch(text.into()),
        HttpStatus(599),
        SubmoduleShift {
            old: text.into(),
            new: text.into()
        },
        SubmoduleCommit(text.into()),
        LfsOnServer {
            kind: LfsKind::Document,
            facts: text.into()
        },
        LfsNeedsProgram {
            kind: LfsKind::Document,
            facts: text.into(),
            program: text.into()
        },
        LfsProgress {
            done: text.into(),
            total: text.into(),
            remote: text.into()
        },
        LfsPulled(text.into()),
        ChooseProgram(text.into()),
    ]
}
