//! Ключи фраз интерфейса с подстановками и числом. Сами фразы лежат в файле языка.

use std::fmt::{self, Display};

use super::{UiLanguage, UiText, en, language, ru};

/// Фраза интерфейса с подстановками. Показывается через `Display` (`format!`, `to_string`).
#[derive(Clone, Copy)]
pub enum Phrase<'a> {
    AndMore(usize),
    Version(&'a str),
    OfTotal {
        at: usize,
        total: usize,
    },
    MatchesInFiles {
        matches: usize,
        has_more: bool,
        files: usize,
    },
    /// Директория, поддиректории которой перечислены.
    InsideDirectory(&'a str),
    /// Область поиска в плашке: директория (пустая - корень проекта), с вложенными ли, и маска.
    SearchScope {
        directory: Option<(&'a str, bool)>,
        mask: &'a str,
    },
    /// Директория, в которой откроется поиск.
    DirectoryWithNested(&'a str),
    Page(usize),
    FoldedLines(usize),
    Count(CountNoun, usize),
    OfTotalHidden {
        at: usize,
        total: usize,
        hidden_count: usize,
    },
    /// Название вкладки без файла.
    Untitled(usize),
    SaveUntitledQuestion(&'a dyn Display),
    UntitledWillBeLost {
        lines: usize,
    },
    EditCount(usize),
    LineCount(usize),
    SavedTo(&'a dyn Display),
    /// Системное окно сохранения не открылось.
    NoSaveDialog(&'a dyn Display),
    /// Системное окно выбора директории или программы не открылось.
    NoFileDialog(&'a dyn Display),
    /// Не ответила служба системы, без которой действие невозможно.
    NeedsService {
        service: &'a dyn Display,
        error: &'a dyn Display,
    },
    /// Буфер обмена есть только в этой оконной системе.
    ClipboardNeeds(&'a dyn Display),
    /// Файл, поверх которого сохраняют, открыт в другой вкладке с правками.
    TargetIsEdited(&'a dyn Display),
    /// Итог форматирования; строк может быть и ноль.
    Formatted {
        source: &'a dyn Display,
        lines: usize,
    },
    NotFormatted(&'a dyn Display),
    SavedNotFormatted(&'a dyn Display),
    NothingFormats(&'a dyn Display),
    SetUpFormatting(&'a dyn Display),
    ToLine(usize),
    ErrorAtLine {
        line: usize,
        error: &'a dyn Display,
    },
    ServerIsOff(&'a dyn Display),
    FormatLines(usize),
    /// Выделение расширено до файла: программа не форматирует часть.
    WholeFile(&'a dyn Display),
    FormatBy(&'a dyn Display),
    SaveAnd {
        count: usize,
        exit: bool,
    },
    /// Записать часть файлов, а безымянные тексты бросить.
    SaveFilesAnd {
        count: usize,
        exit: bool,
    },
    SaveWithout {
        count: usize,
        skipped_note: &'a dyn Display,
    },
    SaveOf {
        count: usize,
        total: usize,
    },
    ForAllTaken(usize),
    /// Архив распакован, кроме записей, пути которых выходят за директорию.
    UnpackedPartly {
        target: &'a dyn Display,
        skipped_count: usize,
    },
    /// Перенос между файловыми системами: копия готова, а источник удалён не до конца.
    SourceRemains {
        name: &'a str,
        error: &'a dyn Display,
    },
    NotCopied {
        name: &'a str,
        reason: &'a str,
    },
    CheckCopyFailed {
        name: &'a str,
        error: &'a dyn Display,
    },
    /// Коммиты рабочего каталога просмотра, на которые не указывает ни одна ссылка.
    LostCommits {
        commit: &'a str,
        worktree: &'a dyn Display,
    },
    /// Незакоммиченные правки в копии просмотра `worktree`, которую просят переключить.
    EditedReview {
        worktree: &'a dyn Display,
    },
    RescueFound(usize),
    /// Копии несохранённых правок, которые не прочитались: их пути.
    RescueUnreadable(&'a dyn Display),
    /// Файл больше не текст, и его несохранённые правки не вернуть: копия осталась.
    /// Ссылка не на сайт и не на почту.
    LinkRefused(&'a dyn Display),
    /// Git не сказал, какие строки файла изменены.
    ChangedLinesUnknown(&'a dyn Display),
    /// Итог замены по проекту, в котором файлов больше предела обхода.
    ReplaceTruncated(&'a dyn Display),
    RescueNotText(&'a dyn Display),
    /// Файл записан не до конца, и прежний текст в него не вернулся. `old_text` и `new_text` - файлы
    /// с прежним и новым текстом.
    FileSpoiled {
        error: &'a dyn Display,
        old_text: &'a dyn Display,
        new_text: &'a dyn Display,
    },
    SettingsUnreadable(&'a dyn Display),
    NoColor(&'a dyn Display),
    BadColor(&'a dyn Display),
    SettingsLine {
        line: usize,
        problem: &'a dyn Display,
    },
    /// То же о файле настроек проекта.
    ProjectSettingsLine {
        line: usize,
        problem: &'a dyn Display,
    },
    NoProjectSetting(&'a dyn Display),
    /// Нет языка с таким именем.
    NoSuchLanguage(&'a dyn Display),
    /// Отрезок набора `[z-a]` кончается раньше, чем начинается.
    ReversedPatternRange(&'a dyn Display, &'a dyn Display),
    /// Почему правило не действует; причина начинается со строчной буквы.
    RuleSkipped(&'a str),
    /// Файл раньше подходит под правило с этим шаблоном.
    EarlierRule(&'a dyn Display),
    /// Подвал списка языков: клавиши и сколько строк ниже видимых.
    LanguageListNote {
        accept: &'a dyn Display,
        close: &'a dyn Display,
        below: usize,
    },
    OnlyThisFile(&'a dyn Display),
    /// Заголовок выбора языка для нового правила с этим шаблоном.
    AlwaysOpen(&'a dyn Display),
    NoTheme(&'a dyn Display),
    NoStyle(&'a dyn Display),
    NoLanguage(&'a dyn Display),
    BadScope(&'a dyn Display),
    BadFontSize(&'a dyn Display),
    BadCodeSize(&'a dyn Display),
    BadIndent(&'a dyn Display),
    BadTabWidth(&'a dyn Display),
    BadGitlabHost(&'a dyn Display),
    NoSetting(&'a dyn Display),
    NoCheckSetting(&'a dyn Display),
    UnknownModule(&'a dyn Display),
    NoAct(&'a dyn Display),
    BadShortcut(&'a dyn Display),
    FixedAct(&'a dyn Display),
    LockedShortcut {
        shortcut: &'a dyn Display,
        context: &'a dyn Display,
    },
    TypingShortcut {
        shortcut: &'a dyn Display,
        context: &'a dyn Display,
    },
    ShortcutCollision {
        shortcut: &'a dyn Display,
        context: &'a dyn Display,
        first: &'a dyn Display,
        second: &'a dyn Display,
    },
    OnOff {
        subject: &'a dyn Display,
        value: &'a dyn Display,
    },
    CheckCode(&'a dyn Display),
    Missing(usize),
    NeedFor {
        purpose: &'a dyn Display,
        subject: &'a dyn Display,
    },
    /// Файл грамматики с этим именем.
    GrammarOf(&'a dyn Display),
    SystemPackage(&'a dyn Display),
    ForArchives(&'a dyn Display),
    ForServer(&'a dyn Display),
    ForHighlight(&'a dyn Display),
    NotInstalledBecause(&'a dyn Display),
    /// Нет программы, через которую доступна связка ключей: её имя и как её поставить.
    KeyringNeeds {
        program: &'a dyn Display,
        install: &'a dyn Display,
    },
    /// Пакет не установился; `error` бывает пустым.
    PackageNotInstalled {
        package: &'a dyn Display,
        error: &'a dyn Display,
    },
    ServerFor(&'a dyn Display),
    HighlightFor(&'a dyn Display),
    CopiedText(&'a dyn Display),
    CodeSizeIs(&'a dyn Display),
    SettingsNotWritten(&'a dyn Display),
    /// Ядро отказалось следить за каталогом.
    NotWatched(&'a dyn Display),
    /// Своя проверка не выполнена: её прежние замечания остаются.
    CheckNotRun {
        check: &'a dyn Display,
        reason: &'a dyn Display,
    },
    ExitCode(i32),
    Seconds(&'a dyn Display),
    PageOf {
        page: usize,
        pages: usize,
    },
    Selected {
        chars: usize,
        lines: usize,
    },
    ChangedOutside(&'a dyn Display),
    NotWrittenFiles {
        first: &'a dyn Display,
        count: usize,
    },
    PatternError {
        at: usize,
        problem: pepe_core::PatternErrorKind,
    },
    Replaced {
        count: usize,
        files: usize,
    },
    /// Во что переименовывается символ и сколько правок для этого нужно.
    /// `undo` - сочетание, которое отменит переименование во всех файлах; пустое - не называть.
    Renamed {
        files: usize,
        undo: &'a str,
    },
    RenameUndone(usize),
    RenameRedone(usize),
    /// Сколько мест отмечено в предпросмотре переименования.
    RenameChecked {
        count: usize,
        files: usize,
    },
    /// Сколько мест в группе предпросмотра; если отмечены не все, то сколько из них отмечено.
    PlacesInGroup {
        checked: usize,
        count: usize,
        files: usize,
    },
    PlacesElsewhere {
        count: usize,
        files: usize,
    },
    PlacesInThisFile(usize),
    /// Номер строки после имени файла.
    AtLine(usize),
    NextPlace(&'a str),
    /// Имена в файле с тех пор изменены, и вернуть можно не все.
    NamesEdited {
        path: &'a dyn Display,
        count: usize,
    },
    NotRenamed(&'a dyn Display),
    NotReplaced {
        done: &'a dyn Display,
        failed: &'a dyn Display,
    },
    NotRead {
        path: &'a dyn Display,
        error: &'a dyn Display,
    },
    /// Что добавляется к имени копии с этим номером, перед расширением.
    CopyName(usize),
    Exists(&'a dyn Display),
    NoRights(&'a dyn Display),
    /// Файлы, взятые в дереве для вставки: вырезаны ли, сколько их и сочетание вставки.
    Clipped {
        is_cut: bool,
        count: usize,
        paste: &'a dyn Display,
    },
    NoLongerText(&'a dyn Display),
    BadName(&'a dyn Display),
    UnsavedIn(&'a dyn Display),
    Act {
        act: UiText,
        name: &'a dyn Display,
    },
    ActCount {
        act: UiText,
        count: usize,
    },
    Done {
        is_undo: bool,
        operation: &'a dyn Display,
    },
    NotDone {
        is_undo: bool,
        operation: &'a dyn Display,
        reason: &'a dyn Display,
    },
    NotInPlace(&'a dyn Display),
    PlaceTaken(&'a dyn Display),
    Gone(&'a dyn Display),
    ChangedSince(&'a dyn Display),
    NotInTrash(&'a dyn Display),
    NotSaved {
        path: &'a dyn Display,
        error: &'a dyn Display,
    },
    /// Текст с большой буквы.
    Capitalized(&'a str),
    VersionIsOut(&'a dyn Display),
    YouHaveVersion(&'a dyn Display),
    DownloadOf(&'a dyn Display),
    InstallationOf(&'a dyn Display),
    /// Версия установлена и ждёт перезапуска.
    VersionInstalled(&'a dyn Display),
    /// Сколько мегабайт скачано.
    MegabytesOf {
        done: usize,
        total: usize,
    },
    /// Обновить не удалось: причина с большой буквы и версия, которая работает.
    OldVersionWorks {
        reason: &'a dyn Display,
        version: &'a dyn Display,
    },
    /// Сколько изменений не поместилось.
    More(usize),
    /// Версия и день её выпуска: год, месяц, день.
    VersionOf(&'a dyn Display, (u16, u8, u8)),
    /// Версия и коммит её сборки.
    VersionOfCommit(&'a dyn Display, &'a dyn Display),
    /// Дата в колонке и подписи авторов строк.
    Date {
        year: u64,
        month: u64,
        day: u64,
    },
    /// Проверено сегодня в это время.
    CheckedToday(u8, u8),
    /// Проверено в этот день: месяц и день, час и минута.
    CheckedOn {
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
    },
    CheckFailed(&'a dyn Display),
    UpdateFailedBecause(&'a dyn Display),
    /// Нет связи с узлом.
    NoConnectionTo(&'a dyn Display),
    /// Каталог версий закрыт для записи; с причиной от системы.
    VersionsNotWritable(&'a dyn Display),
    /// Скачанная версия не запустилась; с её сообщением.
    VersionDoesNotStart(&'a dyn Display),
    /// Ключ командной строки, которого редактор не знает.
    UnknownFlag(&'a dyn Display),
    TrashFailed {
        path: &'a dyn Display,
        reason: &'a dyn Display,
    },
    NotStarted {
        program: &'a dyn Display,
        error: &'a dyn Display,
    },
    ExitUnknown {
        program: &'a dyn Display,
        error: &'a dyn Display,
    },
    NoAnswerIn(&'a dyn Display),
    GitSettingRefused(&'a dyn Display),
    NoProgram(&'a dyn Display),
    FileOverMb(u64),
    ServerSays(&'a dyn Display),
    /// Сервер остановлен: что случилось и какое сочетание запустит его заново.
    ServerRestartsBy {
        failure: &'a dyn Display,
        key: &'a dyn Display,
    },
    OpenBy(&'a dyn Display),
    RowNotButton {
        enter: &'a dyn Display,
        tab: &'a dyn Display,
    },
    CodeSizeNote {
        wheel: &'a dyn Display,
        reset: &'a dyn Display,
    },
    /// Встроенный шрифт в списке шрифтов.
    BuiltInFont(&'a dyn Display),
    /// Выбранного шрифта кода в системе нет.
    CodeFontMissing(&'a dyn Display),
    /// Подвал списка шрифтов: клавиши выбора и закрытия.
    FontListNote {
        accept: &'a dyn Display,
        close: &'a dyn Display,
    },
    WrapNote(&'a dyn Display),
    ServerGives {
        definition: &'a dyn Display,
        implementation: &'a dyn Display,
        usages: &'a dyn Display,
    },
    NothingToPaste {
        copy: &'a dyn Display,
        cut_shortcut: &'a dyn Display,
    },
    SaveBeforeProject(&'a dyn Display),
    /// Отказ сменить ветку: сочетание сохранения; пустое, если его нет.
    SaveBeforeBranch(&'a dyn Display),
    ServerNotInstalled {
        name: &'a dyn Display,
        reason: &'a dyn Display,
    },
    ServerNeeds(&'a dyn Display),
    DownloadFailed(&'a dyn Display),
    BadServerFolder(&'a dyn Display),
    /// Подсказка, когда команды установки программы нет.
    InstallProgram(&'a dyn Display),
    BadServerInstall(&'a dyn Display),
    ServerPackageNeedsVersion(&'a dyn Display),
    WalkLimit(usize),
    OfFiles {
        found_count: usize,
        files: usize,
    },
    Symbols(usize),
    BranchIs(&'a dyn Display),
    Locals(usize),
    BadBranchName(&'a dyn Display),
    NoTrashUndo(&'a dyn Display),
    InstallMayGoOn(&'a dyn Display),
    WatchStopped(&'a dyn Display),
    /// Файл больше предела сервера языка, в мегабайтах.
    FileTooLargeForServer(usize),
    ServerNotAsked(&'a dyn Display),
    NoServerFor(&'a dyn Display),
    Opening(&'a dyn Display),
    OnlyInLibraries(usize),
    Overrides {
        owner: &'a str,
        method: &'a str,
    },
    Implements {
        owner: &'a str,
        method: &'a str,
    },
    OverriddenIn(usize),
    Deprecated(&'a dyn Display),
    NoGrammarFile(&'a dyn Display),
    GrammarFailed {
        name: &'a dyn Display,
        error: &'a dyn Display,
    },
    GrammarAbi {
        name: &'a dyn Display,
        abi: usize,
        min: usize,
        max: usize,
    },
    Package(&'a dyn Display),
    HighlightFailed {
        language: &'a dyn Display,
        error: &'a dyn Display,
    },
    NeedPackage {
        error: &'a dyn Display,
        package: &'a str,
    },
    UnpackToFile(&'a dyn Display),
    UnpackToFolder(&'a dyn Display),
    AfterUnpack(&'a dyn Display),
    Unpacked(&'a dyn Display),
    NotUnpacked(&'a dyn Display),
    ArchiveOver(&'a dyn Display),
    ArchiveFiles(usize),
    OutputOverMb {
        program: &'a dyn Display,
        megabytes: usize,
    },
    PictureTooBig {
        width: usize,
        height: usize,
    },
    PreviewTooBig(usize),
    SplitTo(f32),
    ShownFirst(usize),
    Clipboard(&'a dyn Display),
    ReadFailed(&'a dyn Display),
    SecondWindowFailed(&'a dyn Display),
    WindowNotOpened(&'a dyn Display),
    Unencodable(&'a dyn Display, char),
    NotInEncoding {
        sign: char,
        encoding: &'a dyn Display,
    },
    RereadIn(&'a dyn Display),
    NotReadIn {
        path: &'a dyn Display,
        encoding: &'a dyn Display,
    },
    /// Номер перегрузки в подсказке параметров и их число.
    Overload {
        number: usize,
        total: usize,
    },
    /// Сегмент изменённых действий вкладки "Клавиши" и их число.
    ChangedActs(usize),
    /// Сегмент действий с ошибками в файле настроек и их число.
    KeyErrors(usize),
    /// Поиск по нажатию ничего не нашёл для этого сочетания.
    NothingOn(&'a dyn Display),
    /// Сочетание уже назначено другому действию того же места.
    ShortcutTakenBy(&'a dyn Display),
    /// Сочетание назначается действию вложенного места: там сработает оно, а выше - `act`.
    WorksHere {
        context: &'a dyn Display,
        act: &'a dyn Display,
    },
    /// Сочетание назначается действию внешнего места, но во вложенном сработает `act`.
    WorksThere {
        context: &'a dyn Display,
        act: &'a dyn Display,
    },
    /// Во вложенном месте это сочетание отдано другому действию.
    OverlappedBy {
        context: &'a dyn Display,
        act: &'a dyn Display,
    },
    /// Сочетание по умолчанию пользователь отдал другому действию.
    TakenBy(&'a dyn Display),
    /// Сочетание есть и у действия соседнего места: они друг другу не мешают.
    NeighborHas {
        context: &'a dyn Display,
        act: &'a dyn Display,
    },
    /// Сочетание снято с другого действия и назначено этому.
    TakenFrom {
        shortcut: &'a dyn Display,
        act: &'a dyn Display,
    },
    /// Сколько действий изменено.
    ChangedCount(usize),
    PushTo {
        branch: &'a dyn Display,
        upstream: &'a dyn Display,
    },
    /// `remote` - имя удалённого, если его надо назвать, иначе пусто; у `Fetched` и
    /// `BranchNotOnServer` так же.
    PushNew {
        branch: &'a dyn Display,
        remote: &'a str,
    },
    PushToRemote(&'a dyn Display),
    UpdateFrom(&'a dyn Display),
    FetchFrom(&'a dyn Display),
    Fetched(&'a str),
    BranchNotOnServer(&'a str),
    BranchNotFetched(&'a dyn Display),
    Pushed {
        branch: &'a dyn Display,
        count: usize,
    },
    Updated {
        branch: &'a dyn Display,
        count: usize,
    },
    /// Обновление ветки `branch` прервано, когда из `total` файлов записано `written`.
    UnfinishedUpdate {
        branch: &'a dyn Display,
        written: usize,
        total: usize,
    },
    /// `untouched` - сколько файлов изменено помимо обновления.
    UpdateCanBeFinished {
        untouched: usize,
    },
    UpdateHasEdits(usize),
    Diverged {
        ahead: usize,
        behind: usize,
    },
    MergeStopped(usize),
    MoreCommits(usize),
    CommitFiles(usize),
    Committed(&'a dyn Display),
    Lasted(f64),
    IndexRefused(&'a dyn Display),
    NotReverted(&'a dyn Display),
    MergeInto(&'a dyn Display),
    NewBranchFrom(&'a dyn Display),
    SwitchTitle(&'a dyn Display),
    UncommittedFiles(usize),
    EditsStay(usize),
    ShownBranches {
        shown_count: usize,
        total: usize,
    },
    MoreBranches(usize),
    BranchWithEdits(&'a dyn Display),
    BranchDeleted {
        name: &'a dyn Display,
        hash: &'a dyn Display,
    },
    OnlyHere {
        name: &'a dyn Display,
        count: usize,
    },
    ChangeNumber {
        number: usize,
        count: usize,
    },
    ChangeExtent {
        first: usize,
        last: usize,
        old: usize,
        new: usize,
    },
    UnchangedLines(usize),
    SolvedOf {
        solved_count: usize,
        total: usize,
    },
    ConflictOf {
        number: usize,
        count: usize,
    },
    ConflictsLeft {
        conflicts: usize,
        files: usize,
    },
    ConflictsInFile {
        conflicts: usize,
    },
    /// Точка поставлена; сколько дней она хранится.
    PointMade {
        days: usize,
    },
    PointFailed(&'a dyn Display),
    SincePoint(&'a dyn Display),
    BeforeFileRevert(&'a dyn Display),
    RevertAllNote {
        files: usize,
        time: &'a dyn Display,
    },
    LineHistory(usize),
    LinesHistory {
        first: usize,
        last: usize,
    },
    HistoryOf(&'a dyn Display),
    PickStopped(usize),
    RevertStopped(usize),
    CommitCount(usize),
    NoRecentRequest(&'a dyn Display),
    FilesIn(usize),
    RequestInStatus(u64),
    UntouchedInRequest(u64),
    SshWorks(&'a dyn Display),
    GhSignedIn(&'a dyn Display),
    /// Последний день токена: год, месяц, день.
    TokenUntil((u16, u8, u8)),
    CheckedAt {
        hour: u8,
        minute: u8,
    },
    TokenNotSaved(&'a dyn Display),
    TokenNotForgotten(&'a dyn Display),
    TokenNotChecked(&'a dyn Display),
    /// Правки ветки лежат в этой записи `git stash`.
    EditsInStash(&'a dyn Display),
    HttpStatus(u16),
    /// Сдвиг подмодуля: записанный и текущий коммит.
    SubmoduleShift {
        old: &'a str,
        new: &'a str,
    },
    /// Первый коммит нового подмодуля или последний убранного.
    SubmoduleCommit(&'a str),
    /// Содержимое файла лежит на сервере: что это, формат и размер.
    LfsOnServer {
        kind: LfsKind,
        facts: &'a str,
    },
    LfsNeedsProgram {
        kind: LfsKind,
        facts: &'a str,
        /// Путь программы из настроек; пустой - её искали в `PATH`.
        program: &'a str,
    },
    LfsProgress {
        done: &'a str,
        total: &'a str,
        remote: &'a str,
    },
    LfsPulled(&'a dyn Display),
    ChooseProgram(&'a dyn Display),
}

/// Что лежит под LFS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfsKind {
    Picture,
    Video,
    Document,
    Archive,
    File,
}

/// Что считает `Phrase::Count`: к числу ставится слово в нужной форме.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountNoun {
    Files,
    Frames,
    Pages,
    Phrases,
    Methods,
    Properties,
    Classes,
    Constants,
    Keywords,
    Variables,
    Words,
    Carets,
    Commits,
}

impl fmt::Display for Phrase<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match language() {
            UiLanguage::Russian => ru::phrase(*self, f),
            UiLanguage::English => en::phrase(*self, f),
        }
    }
}
