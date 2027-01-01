//! Ключи фраз интерфейса с подстановками и числом. Сами фразы лежат в файле языка.

use std::{
    fmt::{self, Display},
    sync::Arc,
};

use super::{UiLanguage, UiText, Wording, en, language, ru};
use crate::keys::{Context, KeyAction};

/// Фраза интерфейса с подстановками. Хранит сами подстановки, а текст составляет при показе
/// (`Display`), поэтому на другом языке та же фраза читается сразу. Подстановка - имя, число или
/// другие слова интерфейса (`Wording`): сырому тексту ошибки места в ней нет, он идёт рядом
/// подробностями.
#[derive(Clone, Debug, PartialEq)]
pub enum Phrase {
    /// Что не вышло и почему: обе части - слова интерфейса.
    Because {
        text: Arc<Wording>,
        reason: Arc<Wording>,
    },
    /// Прежнее и новое имя символа.
    RenamedTo {
        old: Arc<str>,
        new: Arc<str>,
    },
    /// Имена файлов через запятую.
    FileNames(Arc<[Arc<str>]>),
    /// Первая строка сообщения коммита.
    CommitSubject(Arc<str>),
    /// Почему не отформатировано, и что текст прежний.
    TextUntouched(Arc<Wording>),
    /// Несколько сообщений подряд.
    Several(Arc<[Wording]>),
    ErrorAtLine(usize),
    /// Канал, сокет или устройство: копировать нечего.
    NotRegularFile(Arc<str>),
    AndMore(usize),
    Version(Arc<str>),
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
    InsideDirectory(Arc<str>),
    /// Область поиска в плашке: директория (пустая - корень проекта), с вложенными ли, и маска.
    SearchScope {
        directory: Option<(Arc<str>, bool)>,
        mask: Arc<str>,
    },
    /// Директория, в которой откроется поиск.
    DirectoryWithNested(Arc<str>),
    Page(usize),
    /// Страница с этим номером не нарисована: она испорчена.
    PageNotDrawn(usize),
    FoldedLines(usize),
    Count(CountNoun, usize),
    OfTotalHidden {
        at: usize,
        total: usize,
        hidden_count: usize,
    },
    /// Название вкладки без файла.
    Untitled(usize),
    SaveUntitledQuestion(Arc<str>),
    UntitledWillBeLost {
        lines: usize,
    },
    EditCount(usize),
    LineCount(usize),
    SavedTo(Arc<str>),
    /// Не ответила служба системы, без которой действие невозможно.
    NeedsService(Arc<str>),
    /// Буфер обмена есть только в этой оконной системе.
    ClipboardNeeds(Arc<str>),
    /// Файл, поверх которого сохраняют, открыт в другой вкладке с правками.
    TargetIsEdited(Arc<str>),
    /// Итог форматирования; строк может быть и ноль.
    Formatted {
        source: Arc<str>,
        lines: usize,
    },
    NotFormatted(Arc<str>),
    NothingFormats(Arc<str>),
    SetUpFormatting(Arc<str>),
    ToLine(usize),
    ServerIsOff(Arc<str>),
    FormatLines(usize),
    /// Нет ни сервера, как сказано в этих словах, ни программы форматирования.
    NoProgramEither(Arc<Wording>),
    /// Выделение расширено до файла: программа не форматирует часть.
    WholeFile(Arc<str>),
    FormatBy(Arc<str>),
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
        skipped_note: Arc<str>,
    },
    SaveOf {
        count: usize,
        total: usize,
    },
    ForAllTaken(usize),
    /// Архив распакован, кроме записей, пути которых выходят за директорию.
    UnpackedPartly {
        target: Arc<str>,
        skipped_count: usize,
    },
    /// Перенос между файловыми системами: копия готова, а источник удалён не до конца.
    SourceRemains(Arc<str>),
    CheckCopyFailed(Arc<str>),
    /// Коммиты рабочего каталога просмотра, на которые не указывает ни одна ссылка.
    LostCommits {
        commit: Arc<str>,
        worktree: Arc<str>,
    },
    /// Незакоммиченные правки в копии просмотра `worktree`, которую просят переключить.
    EditedReview {
        worktree: Arc<str>,
    },
    RescueFound(usize),
    /// Копии несохранённых правок, которые не прочитались: их пути.
    RescueUnreadable(Arc<str>),
    /// Файл больше не текст, и его несохранённые правки не вернуть: копия осталась.
    /// Ссылка не на сайт и не на почту.
    LinkRefused(Arc<str>),
    /// Git не сказал, какие строки файла изменены.
    ChangedLinesUnknown(Arc<str>),
    /// Итог замены по проекту, в котором файлов больше предела обхода.
    ReplaceTruncated(Arc<Wording>),
    RescueNotText(Arc<str>),
    /// Файл записан не до конца, и прежний текст в него не вернулся. `old_text` и `new_text` - файлы
    /// с прежним и новым текстом.
    FileSpoiled {
        old_text: Arc<str>,
        new_text: Arc<str>,
    },
    NoColor(Arc<str>),
    BadColor(Arc<str>),
    SettingsLine {
        line: usize,
        problem: Arc<Wording>,
    },
    /// То же о файле настроек проекта.
    ProjectSettingsLine {
        line: usize,
        problem: Arc<Wording>,
    },
    NoProjectSetting(Arc<str>),
    /// Нет языка с таким именем.
    NoSuchLanguage(Arc<str>),
    /// Отрезок набора `[z-a]` кончается раньше, чем начинается.
    ReversedPatternRange(Arc<str>, Arc<str>),
    /// Почему правило не действует; причина начинается со строчной буквы.
    RuleSkipped(Arc<Wording>),
    /// Добавленное правило языка; `earlier` - шаблон правила, под которое файл подходит раньше.
    AddedRule {
        pattern: Arc<str>,
        language: Arc<str>,
        earlier: Option<Arc<str>>,
    },
    /// Подвал списка языков: клавиши и сколько строк ниже видимых.
    LanguageListNote {
        accept: Arc<str>,
        close: Arc<str>,
        below: usize,
    },
    OnlyThisFile(Arc<str>),
    /// Заголовок выбора языка для нового правила с этим шаблоном.
    AlwaysOpen(Arc<str>),
    NoTheme(Arc<str>),
    NoStyle(Arc<str>),
    NoLanguage(Arc<str>),
    BadScope(Arc<str>),
    BadFontSize(Arc<str>),
    BadCodeSize(Arc<str>),
    BadIndent(Arc<str>),
    BadTabWidth(Arc<str>),
    BadGitlabHost(Arc<str>),
    NoSetting(Arc<str>),
    NoCheckSetting(Arc<str>),
    UnknownModule(Arc<str>),
    NoAct(Arc<str>),
    BadShortcut(Arc<str>),
    FixedAct(KeyAction),
    LockedShortcut {
        shortcut: Arc<str>,
        context: Context,
    },
    TypingShortcut {
        shortcut: Arc<str>,
        context: Context,
    },
    ShortcutCollision {
        shortcut: Arc<str>,
        context: Context,
        first: KeyAction,
        second: KeyAction,
    },
    OnOff {
        subject: UiText,
        value: Arc<str>,
    },
    CheckCode(Arc<str>),
    Missing(usize),
    NeedFor {
        purpose: Arc<Wording>,
        subject: Arc<str>,
    },
    /// Файл грамматики с этим именем.
    SystemPackage(Arc<str>),
    ForArchives(Arc<str>),
    ForServer(Arc<str>),
    /// Нет программы, через которую доступна связка ключей: её имя и как её поставить.
    KeyringNeeds {
        program: Arc<str>,
        install: Arc<str>,
    },
    PackageNotInstalled(Arc<str>),
    ServerFor(Arc<str>),
    HighlightFor(Arc<str>),
    CopiedText(Arc<str>),
    CodeSizeIs(Arc<str>),
    /// Своя проверка не выполнена: её прежние замечания остаются.
    CheckNotRun(Arc<str>),
    ExitCode(i32),
    Seconds(Arc<str>),
    PageOf {
        page: usize,
        pages: usize,
    },
    Number(usize),
    /// Путь показанного файла от корня проекта, директории через " / ".
    ShownPath(Arc<str>),
    /// Язык текста и его работающий сервер.
    LanguageIs {
        language: Arc<str>,
        server: Option<Arc<str>>,
    },
    EncodingIs(Arc<str>),
    /// Перевод строки и отступ: табами или пробелами и его ширина.
    TextLayout {
        line_break: Arc<str>,
        has_tabs: bool,
        size: usize,
    },
    /// Строка и столбец курсора с единицы.
    CaretAt {
        line: usize,
        column: usize,
    },
    /// Размер картинки, сведения о видео и масштаб в процентах.
    PictureFacts {
        width: usize,
        height: usize,
        video: Option<Arc<str>>,
        percent: Option<usize>,
    },
    /// Вид содержимого, которое лежит в Git LFS.
    ContentInLfs(Arc<str>),
    /// Номер версии сам по себе: метка об обновлении.
    VersionNumber(Arc<str>),
    Selected {
        chars: usize,
        lines: usize,
    },
    ChangedOutside(Arc<str>),
    NotWrittenFiles {
        first: Arc<Wording>,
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
        undo: Arc<str>,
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
    NextPlace(Arc<str>),
    /// Имена в файле с тех пор изменены, и вернуть можно не все.
    NamesEdited {
        path: Arc<str>,
        count: usize,
    },
    NotReplaced {
        done: Arc<Wording>,
        failures: Arc<[Wording]>,
    },
    NotRead(Arc<str>),
    /// Что добавляется к имени копии с этим номером, перед расширением.
    CopyName(usize),
    Exists(Arc<str>),
    NoRights(Arc<str>),
    /// Файлы, взятые в дереве для вставки: вырезаны ли, сколько их и сочетание вставки.
    Clipped {
        is_cut: bool,
        count: usize,
        paste: Arc<str>,
    },
    NoLongerText(Arc<str>),
    BadName(Arc<str>),
    UnsavedIn(Arc<str>),
    Act {
        act: UiText,
        name: Arc<str>,
    },
    ActCount {
        act: UiText,
        count: usize,
    },
    Done {
        is_undo: bool,
        operation: Arc<Wording>,
    },
    NotDone {
        is_undo: bool,
        operation: Arc<Wording>,
    },
    NotInPlace(Arc<str>),
    PlaceTaken(Arc<str>),
    Gone(Arc<str>),
    ChangedSince(Arc<str>),
    NotInTrash(Arc<str>),
    NotRestored(Arc<str>),
    /// Имя файла, о котором сказано дальше: "a.rs: нет прав".
    OfFile(Arc<str>),
    NotSaved(Arc<str>),
    /// Текст с большой буквы.
    Capitalized(Arc<Wording>),
    VersionIsOut(Arc<str>),
    YouHaveVersion(Arc<str>),
    DownloadOf(Arc<str>),
    InstallationOf(Arc<str>),
    /// Версия установлена и ждёт перезапуска.
    VersionInstalled(Arc<str>),
    /// Сколько мегабайт скачано.
    MegabytesOf {
        done: usize,
        total: usize,
    },
    /// Обновить не удалось: почему и какая версия работает.
    OldVersionWorks {
        failure: Arc<Wording>,
        version: Arc<str>,
    },
    /// Сколько изменений не поместилось.
    More(usize),
    /// Сколько уведомлений ждёт места в углу окна.
    ToastsWait(usize),
    /// Версия и день её выпуска: год, месяц, день.
    VersionOf(Arc<str>, (u16, u8, u8)),
    /// Версия и коммит её сборки.
    VersionOfCommit(Arc<str>, Arc<str>),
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
    /// Нет связи с узлом.
    NoConnectionTo(Arc<str>),
    /// Ключ командной строки, которого редактор не знает.
    UnknownFlag(Arc<str>),
    NotTrashed(Arc<str>),
    NotStarted(Arc<str>),
    ProgramFailed(Arc<str>),
    /// Программа ответила не тем, чего от неё ждали.
    ProgramAnswerUnclear(Arc<str>),
    /// Установленная версия git старше наименьшей.
    GitTooOld {
        version: Arc<str>,
        needed: Arc<str>,
    },
    ExitUnknown(Arc<str>),
    NoAnswerIn(Arc<str>),
    GitSettingRefused(Arc<str>),
    NoProgram(Arc<str>),
    FileOverMb(u64),
    /// Сервер остановлен: что случилось и какое сочетание запустит его заново.
    ServerRestartsBy {
        failure: Arc<Wording>,
        key: Arc<str>,
    },
    OpenBy(Arc<str>),
    RowNotButton {
        enter: Arc<str>,
        tab: Arc<str>,
    },
    CodeSizeNote {
        wheel: Arc<str>,
        reset: Arc<str>,
    },
    /// Встроенный шрифт в списке шрифтов.
    BuiltInFont(Arc<str>),
    /// Выбранного шрифта кода в системе нет.
    CodeFontMissing(Arc<str>),
    /// Подвал списка шрифтов: клавиши выбора и закрытия.
    FontListNote {
        accept: Arc<str>,
        close: Arc<str>,
    },
    WrapNote(Arc<str>),
    ServerGives {
        definition: Arc<str>,
        implementation: Arc<str>,
        usages: Arc<str>,
    },
    NothingToPaste {
        copy: Arc<str>,
        cut_shortcut: Arc<str>,
    },
    SaveBeforeProject(Arc<str>),
    /// Отказ сменить ветку: сочетание сохранения; пустое, если его нет.
    SaveBeforeBranch(Arc<str>),
    /// Git берёт файлы с диска: правок, которых там нет, он не увидит.
    SaveBeforeGit(Arc<str>),
    ServerNotInstalled(Arc<str>),
    ServerNeeds(Arc<str>),
    BadServerFolder(Arc<str>),
    /// Подсказка, когда команды установки программы нет.
    InstallProgram(Arc<str>),
    BadServerInstall(Arc<str>),
    ServerPackageNeedsVersion(Arc<str>),
    WalkLimit(usize),
    OfFiles {
        found_count: usize,
        files: usize,
    },
    Symbols(usize),
    BranchIs(Arc<str>),
    Locals(usize),
    BadBranchName(Arc<str>),
    NoTrashUndo(Arc<str>),
    InstallMayGoOn(Arc<Wording>),
    /// Файл больше предела сервера языка, в мегабайтах.
    FileTooLargeForServer(usize),
    NoServerFor(Arc<str>),
    Opening(Arc<str>),
    OnlyInLibraries(usize),
    Overrides {
        owner: Arc<str>,
        method: Arc<str>,
    },
    Implements {
        owner: Arc<str>,
        method: Arc<str>,
    },
    OverriddenIn(usize),
    Deprecated(Arc<str>),
    NoGrammarFile(Arc<str>),
    /// Файл грамматики не той версии или повреждён.
    GrammarMismatch(Arc<str>),
    GrammarFailed(Arc<str>),
    GrammarAbi {
        name: Arc<str>,
        abi: usize,
        min: usize,
        max: usize,
    },
    Package(Arc<str>),
    HighlightFailed(Arc<str>),
    /// Языки, подсветка которых выключена до исправления набора грамматик.
    HighlightOff(Arc<str>),
    /// Нет программы, которую ставит этот системный пакет.
    NeedPackage {
        program: Arc<str>,
        package: Arc<str>,
    },
    UnpackToFile(Arc<str>),
    UnpackToFolder(Arc<str>),
    AfterUnpack(Arc<str>),
    Unpacked(Arc<str>),
    ArchiveOver(Arc<str>),
    ArchiveFiles(usize),
    OutputOverMb {
        program: Arc<str>,
        megabytes: usize,
    },
    /// SVG не разобран на месте "строка:столбец".
    SvgNotParsedAt(Arc<str>),
    PictureTooBig {
        width: usize,
        height: usize,
    },
    PreviewTooBig(usize),
    SplitTo(f32),
    /// Сколько строк найденного в списке, который до конца не дошёл.
    ReplaceBeyondList(usize),
    ShownFirst(usize),
    ReadFailed(Arc<str>),
    Unencodable(Arc<str>, char),
    NotInEncoding {
        sign: char,
        encoding: Arc<str>,
    },
    RereadIn(Arc<str>),
    NotReadIn {
        path: Arc<str>,
        encoding: Arc<str>,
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
    NothingOn(Arc<str>),
    /// Сочетание уже назначено другому действию того же места.
    ShortcutTakenBy(Arc<[KeyAction]>),
    /// Сочетание назначается действию вложенного места: там сработает оно, а выше - `act`.
    WorksHere {
        context: Context,
        act: KeyAction,
    },
    /// Сочетание назначается действию внешнего места, но во вложенном сработает `act`.
    WorksThere {
        context: Context,
        act: KeyAction,
    },
    /// Во вложенном месте это сочетание отдано другому действию.
    OverlappedBy {
        context: Context,
        act: KeyAction,
    },
    /// Сочетание по умолчанию пользователь отдал другому действию.
    TakenBy(KeyAction),
    /// Сочетание есть и у действия соседнего места: они друг другу не мешают.
    NeighborHas {
        context: Context,
        act: KeyAction,
    },
    /// Сочетание снято с другого действия и назначено этому.
    TakenFrom {
        shortcut: Arc<str>,
        acts: Arc<[KeyAction]>,
    },
    /// Сколько действий изменено.
    ChangedCount(usize),
    PushTo {
        branch: Arc<str>,
        upstream: Arc<str>,
    },
    /// `remote` - имя удалённого, если его надо назвать; у `Fetched` и `BranchNotOnServer` так же.
    PushNew {
        branch: Arc<str>,
        remote: Option<Arc<str>>,
    },
    PushToRemote(Arc<str>),
    UpdateFrom(Arc<str>),
    FetchFrom(Arc<str>),
    Fetched(Option<Arc<str>>),
    BranchNotOnServer(Option<Arc<str>>),
    BranchNotFetched(Arc<str>),
    Pushed {
        branch: Arc<str>,
        count: usize,
    },
    Updated {
        branch: Arc<str>,
        count: usize,
    },
    /// Обновление ветки `branch` прервано, когда из `total` файлов записано `written`.
    UnfinishedUpdate {
        branch: Arc<str>,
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
    Committed(Arc<str>),
    Lasted(f64),
    MergeInto(Arc<str>),
    NewBranchFrom(Arc<str>),
    SwitchTitle(Arc<str>),
    UncommittedFiles(usize),
    EditsStay(usize),
    ShownBranches {
        shown_count: usize,
        total: usize,
    },
    MoreBranches(usize),
    BranchWithEdits(Arc<str>),
    BranchDeleted {
        name: Arc<str>,
        hash: Arc<str>,
    },
    OnlyHere {
        name: Arc<str>,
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
    SincePoint(Arc<str>),
    BeforeFileRevert(Arc<str>),
    RevertAllNote {
        files: usize,
        time: Arc<str>,
    },
    LineHistory(usize),
    LinesHistory {
        first: usize,
        last: usize,
    },
    HistoryOf(Arc<str>),
    PickStopped(usize),
    RevertStopped(usize),
    CommitCount(usize),
    NoRecentRequest(Arc<str>),
    FilesIn(usize),
    RequestInStatus(u64),
    /// На сервере у запроса `number` новых коммитов `count`; ноль - прежние убрали или заменили.
    NewCommits {
        number: u64,
        count: usize,
    },
    /// Кнопка, которая показывает новые коммиты запроса: сколько их; ноль - прежние убрали или
    /// заменили.
    RefreshRequest(usize),
    /// Подсказка той же кнопки.
    NewCommitsToShow {
        number: u64,
        count: usize,
    },
    /// Запрос с этим номером за время между запусками закрыли или слили.
    RequestClosed(u64),
    /// Запрос с этим номером обновлять нечем.
    RequestIsFresh(u64),
    UntouchedInRequest(u64),
    SshWorks(Arc<str>),
    GhSignedIn(Arc<str>),
    /// Последний день токена: год, месяц, день.
    TokenUntil((u16, u8, u8)),
    CheckedAt {
        hour: u8,
        minute: u8,
    },
    /// Правки ветки лежат в этой записи `git stash`.
    EditsInStash(Arc<str>),
    /// Правки, которые ждут удаляемую ветку.
    EditsOutliveBranch(Arc<str>),
    HttpStatus(u16),
    /// Сдвиг подмодуля: записанный и текущий коммит.
    SubmoduleShift {
        old: Arc<str>,
        new: Arc<str>,
    },
    /// Первый коммит нового подмодуля или последний убранного.
    SubmoduleCommit(Arc<str>),
    /// Содержимое файла лежит на сервере: что это, формат и размер.
    LfsOnServer {
        kind: LfsKind,
        facts: Arc<str>,
    },
    LfsNeedsProgram {
        kind: LfsKind,
        facts: Arc<str>,
        /// Путь программы из настроек; пустой - её искали в `PATH`.
        program: Arc<str>,
    },
    LfsProgress {
        done: Arc<str>,
        total: Arc<str>,
        remote: Arc<str>,
    },
    LfsPulled(Arc<str>),
    ChooseProgram(Arc<str>),
}

/// Подстановка фразы из того, что показывается: имени, пути, числа.
pub fn shown(value: impl Display) -> Arc<str> {
    value.to_string().into()
}

/// Названия действий в кавычках через запятую.
pub(super) fn act_names(acts: &[KeyAction]) -> String {
    let names: Vec<_> = acts.iter().map(|act| format!("\"{act}\"")).collect();

    names.join(", ")
}

/// Перечень через `separator`.
pub(super) fn listed(items: &[Wording], separator: &str) -> String {
    let items: Vec<_> = items.iter().map(Wording::to_string).collect();

    items.join(separator)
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

impl Display for Phrase {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match language() {
            UiLanguage::Russian => ru::phrase(self.clone(), f),
            UiLanguage::English => en::phrase(self.clone(), f),
        }
    }
}
