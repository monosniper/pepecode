//! Тексты интерфейса на русском.

mod keys;
mod phrase;

pub(super) use keys::{act, context, group};
pub(super) use phrase::phrase;

use super::Text;

pub(super) const fn text(key: Text) -> &'static str {
    match key {
        Text::Settings => "Настройки",
        Text::Files => "Файлы",
        Text::StoredInFile => "Хранятся в файле",
        Text::AppliedAtOnce => "применяется сразу",
        Text::OpenFolder => "Открыть папку",
        Text::ForgetRecent => "Убрать из недавних",
        Text::FindFile => "Найти файл",
        Text::ProjectSearch => "Поиск по проекту",
        Text::ProjectReplace => "Замена по проекту",
        Text::ReplaceAll => "Заменить все",
        Text::ReplaceRow => "Замена",
        Text::MatchCase => "Учитывать регистр",
        Text::WholeWord => "Целое слово",
        Text::RegexSwitch => "Регулярное выражение",
        Text::ChangedMeanwhile => "изменён во время замены",
        Text::NoOpenFiles => "Нет открытых файлов",
        Text::RecentProjects => "Недавние проекты",
        Text::NoMatchesTitle => "Нет совпадений",
        Text::Open => "открыть",
        Text::InOtherPane => "в соседней панели",
        Text::EditsSaveToFile => "правки сохраняются в файл",
        Text::NothingFoundLooksLike => "ничего не найдено, похоже на ",
        Text::SearchForIt => "искать его",
        Text::Branch => "Ветка",
        Text::Current => "текущая",
        Text::SwitchTo => "переключиться",
        Text::Close => "закрыть",
        Text::NothingFound => "ничего не найдено",
        Text::NothingToFix => "исправить нечего",
        Text::Name => "Имя",
        Text::Size => "Размер",
        Text::Fit => "Вписать",
        Text::DashInsert => "- вставить",
        Text::StyleOfTheme => "как в теме",
        Text::Cut => "Вырезать",
        Text::Copy => "Копировать",
        Text::Paste => "Вставить",
        Text::DocsAsText => "Показать докблоки как текст",
        Text::DocsRendered => "Показать докблоки оформленными",
        Text::SelectNextOccurrence => "Выделить следующее вхождение",
        Text::SelectEveryOccurrence => "Выделить все вхождения",
        Text::SingleCaret => "Оставить один курсор",
        Text::WrapLines => "Переносить строки",
        Text::NoWrapLines => "Не переносить строки",
        Text::CloseItem => "Закрыть",
        Text::CloseOthers => "Закрыть другие",
        Text::CloseRight => "Закрыть вкладки справа",
        Text::CloseAll => "Закрыть все",
        Text::MoveToOtherPane => "Перенести в соседнюю панель",
        Text::CopyPath => "Копировать абсолютный путь",
        Text::CopyPathFromRoot => "Копировать относительный путь",
        Text::CopyName => "Копировать имя",
        Text::OpenInOtherPane => "Открыть в соседней панели",
        Text::NewFile => "Новый файл",
        Text::NewFolder => "Новая папка",
        Text::Rename => "Переименовать",
        Text::Delete => "Удалить",
        Text::ViaThis => "через $this->",
        Text::ViaSelf => "через self::",
        Text::ViaStatic => "через static::",
        Text::ViaParent => "через parent::",
        Text::InUseImports => "в импортах use",
        Text::Reading => "чтение",
        Text::Writing => "запись (присваивание, ++, --)",
        Text::Definitions => "Определения",
        Text::Implementations => "Реализации",
        Text::Usages => "Использования",
        Text::InNewWindow => "в новом окне",
        Text::OpenFolderDots => "Открыть папку…",
        Text::QuitWithoutSaving => "Выйти без сохранения",
        Text::CloseWithoutSaving => "Закрыть без сохранения",
        Text::SaveBeforeQuit => "Сохранить изменения перед выходом?",
        Text::SaveBeforeClose => "Сохранить изменения перед закрытием?",
        Text::UnsavedWillBeLost => "несохранённые правки пропадут",
        Text::DontSave => "Не сохранять",
        Text::Cancel => "Отменить",
        Text::TrashQuestion => "Убрать в корзину?",
        Text::TrashGoesWithContents => "уберётся в корзину со всем содержимым",
        Text::TrashGoes => "уберётся в корзину",
        Text::ToTrash => "В корзину",
        Text::NameTaken => "Имя уже занято",
        Text::TakenWhereCopied => "уже есть в папке, куда копируется",
        Text::TakenWhereMoved => "уже есть в папке, куда переносится",
        Text::Replace => "Заменить",
        Text::Skip => "Пропустить",
        Text::KeepBoth => "Оставить оба",
        Text::RestoreHint => "восстановить - открыть вкладками с несохранёнными правками",
        Text::Discard => "Отбросить",
        Text::Restore => "Восстановить",
        Text::WorkOpening => "Открытие",
        Text::WorkListing => "Чтение папки",
        Text::WorkSaving => "Запись",
        Text::WorkChoosing => "Выбор папки",
        Text::WorkSearching => "Поиск",
        Text::WorkReplacing => "Замена",
        Text::WorkSavingSettings => "Запись настроек",
        Text::WorkBranching => "Ветки",
        Text::WorkViewing => "Загрузка",
        Text::WorkSwitching => "Смена ветки",
        Text::WorkConnecting => "Проверка подключений",
        Text::WorkDefining => "Вопрос серверу",
        Text::WorkProviding => "Установка сервера",
        Text::WorkIndexing => "Индексация",
        Text::WorkReferencing => "Индекс использований",
        Text::WorkReadingVideoFrame => "Кадр видео",
        Text::WorkMoving => "Перенос",
        Text::WorkCopying => "Копирование",
        Text::Changes => "Изменения",
        Text::List => "Список",
        Text::Tab => "Таб",
        Text::SectionView => "Вид",
        Text::SectionLanguages => "Языки",
        Text::SectionConnections => "Подключения",
        Text::SectionChecks => "Проверки",
        Text::SectionEnvironment => "Окружение",
        Text::AllInPlace => "Всё на месте",
        Text::Recheck => "Проверить",
        Text::RecheckNote => "программы и файлы, нужные редактору",
        Text::Programs => "Программы",
        Text::LanguageServers => "Языковые серверы",
        Text::Grammars => "Грамматики подсветки",
        Text::GrammarsNote => "tools/grammars.py запускается в каталоге исходников PepeCode",
        Text::EnvironmentNote => "Щелчок по строке копирует команду установки или найденный путь",
        Text::WorkCheckingEnvironment => "Окружение",
        Text::UseGit => "авторы строк, ветки, просмотр изменений",
        Text::UseVideo => "кадр и сведения видео",
        Text::UseTar => "архивы tar",
        Text::UseXz => "архивы xz",
        Text::UseSevenZ => "архивы 7z",
        Text::UseRar => "архивы rar",
        Text::UseCurl => "проверка подключений, установка языковых серверов",
        Text::Install => "Установить",
        Text::OpenLink => "Открыть ссылку",
        Text::Understood => "Понятно",
        Text::RunInTerminal => "Команда установки скопирована: выполните её в терминале",
        Text::PackageNote => "Пакет ставится системой: она спросит пароль администратора",
        Text::OwnInstallNote => "Редактор поставит его сам, ход установки - в строке статуса",
        Text::InstallerFailed => "установка остановилась с ошибкой",
        Text::ClaudeSetupNote => "Claude Code ставится по инструкции на странице",
        Text::ForVideo => "видео",
        Text::ForGit => "веток и авторов строк",
        Text::ForDownload => "скачивания языкового сервера",
        Text::ForChat => "чатов Claude",
        Text::WorkInstalling => "Установка",
        Text::UseBzip2 => "архивы bzip2",
        Text::UseZstd => "архивы zstd",
        Text::UseClaude => "чаты Claude",
        Text::UseNode => "сервер JavaScript и TypeScript",
        Text::ThemeGraphite => "Графит",
        Text::ThemeDark => "тёмная",
        Text::ThemePaper => "Бумага",
        Text::ThemeLight => "светлая",
        Text::ThemeMidnight => "Полночь",
        Text::ThemeForOled => "для OLED",
        Text::ThemeSand => "Песок",
        Text::ThemeWarm => "тёплая",
        Text::ThemeForest => "Лес",
        Text::ThemeDarkGreen => "тёмная зелёная",
        Text::SampleFrom => "из",
        Text::SampleComment => "    // TTL из конфига",
        Text::Theme => "Тема",
        Text::HighlightStyle => "Стиль подсветки",
        Text::OverAnyTheme => "поверх любой темы",
        Text::Font => "Шрифт",
        Text::FontSize => "Размер шрифта",
        Text::FontSizeNote => "Весь интерфейс крупнее или мельче вместе с ним · от 8 до 40",
        Text::CodeSize => "Размер шрифта кода",
        Text::EditorGroup => "Редактор",
        Text::InlayHints => "Подсказки в коде",
        Text::InlayHintsNote => "Имена параметров у аргументов вызова - от языкового сервера",
        Text::ChangedFolders => "Подсвечивать папки с изменениями",
        Text::ChangedFoldersNote => "Папка с изменёнными или новыми файлами в дереве - синим",
        Text::OwnColors => "Свои цвета поверх темы",
        Text::OwnColorsNote => "Ключи color.* в файле настроек",
        Text::OpenFile => "Открыть файл",
        Text::WithServer => "С языковым сервером",
        Text::WithServerNote => "переходы, использования, ошибки",
        Text::HighlightOnly => "Только подсветка",
        Text::ServerInstalled => "Сервера нет - редактор ставит его сам.",
        Text::NotSet => "не задан",
        Text::GitlabHost => "Узел GitLab",
        Text::GitlabHostNote => "Токен берётся из переменной GITLAB_TOKEN и уходит только на этот узел",
        Text::ConnectionsNote => "git, GitHub, GitLab и ключи SSH",
        Text::Check => "Проверить",
        Text::Report => "Отчёт",
        Text::ChangedLines => "Изменённые строки",
        Text::WholeProject => "Весь проект",
        Text::WhenAndWhat => "Когда и что",
        Text::WhatToCheck => "Что проверять в фоне",
        Text::WhatToCheckNote => "Изменённые от HEAD строки или все файлы проекта",
        Text::ChecksNote => "команды: получают пути файлов, печатают \"файл:строка: сообщение\"",
        Text::AnyFiles => "любые файлы",
        Text::OpenButton => "Открыть",
        Text::NewCheck => "Новая проверка",
        Text::NewCheckNote => "Образец на sh откроется вкладкой",
        Text::Add => "Добавить",
        Text::ChecksMarks => "Замечания - жёлтая волна, отметки у полосы прокрутки и подсказка.",
        Text::ChecksInSettings => "В файле настроек: check.имя = команда {files}.",
        Text::NoSettingsDir => "не найден каталог настроек: не задан HOME",
        Text::LanguageOff => "выключен",
        Text::PreparingServer => "готовлю сервер…",
        Text::HighlightOnlyState => "только подсветка",
        Text::ServerRunning => "сервер запущен",
        Text::ServerWithFirstFile => "сервер - с первым файлом",
        Text::CheckSubject => "проверка",
        Text::ModuleSubject => "модуль языка",
        Text::NoEquals => "нет знака равенства",
        Text::SettingsTemplate => "\
# Настройки PepeCode. Строка - `ключ = значение`, решётка начинает комментарий.
# Настройки применяются при сохранении этого файла.

# Тема: dark, light, midnight, sand, forest.
theme = dark

# Стиль подсветки синтаксиса поверх темы: theme (как в теме), idea (Darcula из IDEA), темы
# Helix darcula, onedark, monokai, dracula, nord, solarized_dark, gruvbox, catppuccin_mocha,
# tokyonight, github_dark, github_light.
syntax = theme

# Размер шрифта в пикселях, от 8 до 40. Вместе с ним масштабируется весь интерфейс.
font_size = 13

# Размер шрифта кода в редакторе, от 8 до 40; без него - как font_size. Его меняют колесо
# с зажатым Ctrl и щипок над текстом, обычный размер кода возвращает font_size; интерфейс
# при этом не меняется.
# code_size = 13

# Перенос длинных строк по ширине панели: on или off. Так открываются вкладки, у вкладки
# перенос переключается отдельно.
wrap = off

# Папки с изменёнными, добавленными или не отслеживаемыми git файлами внутри - в дереве цветом
# изменённого: on или off.
changed_folders = on

# Отдельный цвет поверх темы, в виде #rrggbb:
# background, chrome, inset, raised, text, muted, dim, disabled, hair, strong, control,
# hover, active, shown, current, cursor, accent, selection, picked, primary, primary_hover,
# on_primary, thumb, thumb_hover, found, found_current, changed, changed_word, removed,
# removed_word, error, error_tint, warning, warning_tint, success, info, info_tint, added,
# modified, deleted, untracked, conflict, foreign, blame_new, blame_old,
# значки типов файлов - file.php, file.script, file.json, file.markdown, file.style,
# file.markup, file.rust, file.config, file.sql, file.image, file.archive, file.shell,
# а для подсветки синтаксиса - вид: keyword, string, comment, function, type, constant,
# property, tag, namespace, punctuation, operator, variable.parameter...
# color.cursor = #fcaccb

# Модули языков: подсветка синтаксиса. Выключенный язык не разбирается вовсе.
language.php = on
language.javascript = on
language.typescript = on
language.rust = on
language.html = on
language.json = on
language.css = on
language.sql = on

# Включённый язык - это подсветка и языковой сервер (переход к определению и реализации,
# использования). Сервер редактор находит или ставит сам и запускает, когда
# открыт первый файл языка. Встроенные серверы: php - PHPantom, javascript и typescript -
# typescript-language-server, rust - rust-analyzer. Свой сервер любому языку или вместо
# встроенного:
# server.php = программа аргументы
# Программа ищется в PATH или по пути; {dir} - каталог сервера в ~/.local/share/pepe/servers,
# программа {dir}/путь берётся из PATH по имени файла, если она там есть. Своя команда ничего
# не ставит, пока не задан способ установки:
# server.php.install = download адрес-архива-tar.gz sha256 версия
# server.php.install = npm пакеты
# server.php.install = cargo крейт
# server.php.install = rustup компонент
# server.php.install = package системный-пакет
# Имя сервера в окошке установки и проверке окружения:
# server.php.name = имя

# Узел GitLab для отчёта о подключениях. Токен из переменной
# окружения GITLAB_TOKEN отправляется только на этот узел.
# gitlab = git.example.ru

# Свои проверки кода (раздел Проверки на экране настроек): команда получает пути файлов
# и печатает замечания строками файл:строка: сообщение; {files} - место путей в команде.
# Область: changed - изменённые в git файлы и только изменённые строки, project - весь проект.
# checks.scope = changed
# Расширения файлов проверки (через пробел) - в .files, без него проверяются все файлы.
# check.my-rule = ~/.config/pepe/checks/my-rule.sh {files}
# check.my-rule.files = расширение другое

# Клавиши: key.<действие> = сочетания через запятую, none - без сочетания. Пишутся только
# отличия от умолчаний; вкладка Клавиши экрана настроек пишет их сама. Сочетание - модификаторы
# Ctrl, Alt, Shift, Super и клавиша через плюс; буквы латиницей, знаки именами: Comma, Period,
# Slash, Semicolon, Quote, BracketLeft, BracketRight, Backslash, Minus, Equal, Backquote, Space;
# стрелки Left, Right, Up, Down; PageUp, PageDown; цифровой блок Num0-Num9, NumAdd, NumSubtract,
# NumMultiply, NumDivide, NumDecimal.
# key.code.signature = none

# Чаты Claude Code: команда запуска (в редакторе чаты пока спрятаны).
# Режим разрешений и модель задаются её аргументами.
# claude = claude --permission-mode acceptEdits
",
        Text::CheckTemplate => "#!/bin/sh
# Своя проверка PepeCode. Получает пути файлов, печатает замечания строками
#   файл:строка: сообщение
# Редактор показывает их жёлтой волной по ходу набора и в фоне - по изменённым файлам
# или всему проекту (настройки, раздел \"Проверки\").
# Пример: строки длиннее 120 символов.
for file in \"$@\"; do
    awk -v file=\"$file\" 'length > 120 { print file \":\" NR \": строка длиннее 120 символов\" }' \"$file\"
done
",
        Text::FileChangedOnDisk => "Файл изменён на диске",
        Text::ChangedWithEdits => "изменён на диске, а во вкладке несохранённые правки: взять текст с диска или записать свой поверх.",
        Text::ChangedNoEdits => "изменён на диске, правок во вкладке нет.",
        Text::WriteMine => "Записать мои",
        Text::TakeFromDisk => "Взять с диска",
        Text::FileDeletedFromDisk => "Файл удалён с диска",
        Text::DeletedWithEdits => "удалён с диска, а во вкладке несохранённые правки: закрыть её без них или сохранить файл заново.",
        Text::SaveAgain => "Сохранить заново",
        Text::CloseTab => "Закрыть вкладку",
        Text::DeletedTabCloses => "удалён с диска, вкладка закроется.",
        Text::CannotCopyIntoItself => "папку нельзя скопировать в неё саму",
        Text::CannotMoveIntoItself => "папку нельзя перенести в неё саму",
        Text::NeedName => "нужно имя",
        Text::ActCopying => "копирование",
        Text::ActRenaming => "переименование",
        Text::ActMoving => "перенос",
        Text::NoWriteRights => "нет прав на запись в эту папку",
        Text::UndoBusy => "прошлая отмена ещё идёт",
        Text::NothingToUndo => "в дереве отменять нечего",
        Text::NothingToRedo => "в дереве повторять нечего",
        Text::WindowClosesAfterSave => "окно закроется, когда файлы запишутся",
        Text::ActCreating => "создание",
        Text::ActDeleting => "удаление",
        Text::Searching => "ищу…",
        Text::NoMatches => "нет совпадений",
        Text::WhatToSearch => "что искать: текст в файлах проекта",
        Text::AskFind => "Найти",
        Text::AskGrep => "Найти в проекте",
        Text::AskFile => "Файл",
        Text::AskBranch => "Показать ветку",
        Text::AskCheckout => "Переключить ветку",
        Text::AskReview => "Ссылка на merge request или pull request (Ctrl+V)",
        Text::AskGitlab => "Узел GitLab, например git.example.ru",
        Text::GitlabGroup => "GitLab",
        Text::NotReviewLink => "не похоже на ссылку merge request или pull request",
        Text::ReadingFileList => "читаю список файлов…",
        Text::FileNameHint => "имя файла или его части: SesLoTe",
        Text::StepRepository => "нахожу репозиторий",
        Text::StepMainBranch => "спрашиваю сервер об основной ветке",
        Text::StepFetch => "получаю ветку с сервера",
        Text::StepWorktree => "раскладываю файлы в отдельный каталог",
        Text::StepDiff => "считаю изменения",
        Text::NoCacheDir => "не найден каталог кэша: не задан HOME",
        Text::BranchNeedsProject => "ветку показывает открытый проект",
        Text::CacheNoParent => "у каталога кэша нет родителя",
        Text::NotResponding => "не отвечает",
        Text::No => "нет",
        Text::NotInstalled => "не установлен",
        Text::NotSetNeuter => "не задано",
        Text::NotSetFeminine => "не задана",
        Text::GhNotInstalled => "не установлен или не вошёл",
        Text::GitlabNoHost => "GitLab: узел не задан",
        Text::IsSet => "задан",
        Text::ApiNoAnswer => "не отвечает или токен не принят",
        Text::Recent => "Недавние",
        Text::SaveBeforeBranch => "есть несохранённые файлы: сохраните их (Ctrl+S) перед сменой ветки",
        Text::NoChangesFromBase => "от ревизии просмотра изменений нет",
        Text::NoChangedLines => "в этом файле нет изменённых строк",
        Text::ChatEnded => "чат Claude завершился: следующее сообщение в его вкладке запустит его заново",
        Text::NoSavedChats => "сохранённых чатов нет",
        Text::ClaudeLabel => "Claude: ",
        Text::NoHome => "не задан HOME",
        Text::EmptyClaudeCommand => "команда claude пуста",
        Text::ClaudeNoPipes => "у claude нет каналов ввода и вывода",
        Text::UserDenied => "пользователь не разрешил",
        Text::PathNotString => "путь не записывается строкой",
        Text::InternalError => "Внутренняя ошибка - подробности в журнале",
        Text::EmptyCommand => "команда пуста",
        Text::UnitB => "Б",
        Text::UnitKb => "КБ",
        Text::UnitMb => "МБ",
        Text::UnitGb => "ГБ",
        Text::UnitTb => "ТБ",
        Text::NotRegularFile => "не обычный файл",
        Text::NoExplanation => "без объяснения",
        Text::ServerRestarted => "языковой сервер остановился и запущен заново",
        Text::EmptyServerCommand => "команда сервера пуста",
        Text::ServerNoPipes => "у сервера нет каналов ввода и вывода",
        Text::NoBuildForSystem => "готовой сборки под эту систему нет",
        Text::ChecksumMismatch => "контрольная сумма архива не сошлась",
        Text::NoLanguageForFile => "нет включённого модуля языка, файл не текст или больше 1 МБ",
        Text::PhraseKind => "фраза",
        Text::CompletionClash => "дополнение не вставлено: правка сервера задевает набранное слово",
        Text::DocParams => "Параметры:",
        Text::DocReturns => "Возвращает:",
        Text::DocType => "Тип:",
        Text::DocThrows => "Исключения:",
        Text::DocSee => "См. также:",
        Text::InstallGrammars => "поставить: tools/grammars.py в исходниках pepe",
        Text::NoGrammar => "у языка нет грамматики",
        Text::NoUnpackOutput => "нет вывода распаковки",
        Text::GzNotArchive => "сжатый файл, не архив: распаковка даст один файл",
        Text::SevenZOnlyUnpack => "архивы 7z читаются только распаковкой",
        Text::RarOnlyUnpack => "архивы RAR читаются только распаковкой",
        Text::ArchiveStem => "архив",
        Text::ArchiveHugeHeader => "в архиве заголовок файла длиннее 1 МБ",
        Text::Unpacking => "Распаковка…",
        Text::Unpack => "Распаковать",
        Text::ReadingContents => "читаю содержимое…",
        Text::ArchiveUnreadable => "архив не читается",
        Text::GettingFrame => "достаю кадр…",
        Text::FrameFailed => "кадр не получен",
        Text::PdfUnreadable => "pdf не читается",
        Text::PictureUnreadable => "картинка не читается",
        Text::BinaryFile => "двоичный файл",
        Text::OpenInPlayer => "Открыть в плеере",
        Text::PdfNotParsed => "PDF не разобран",
        Text::PdfNoPages => "в PDF нет страниц",
        Text::DecoderFailed => "декодер картинки остановился с ошибкой",
        Text::NotPicture => "не PNG, не JPEG и не GIF",
        Text::PictureTooBigForMemory => "размер картинки не помещается в память",
        Text::NoPictureSize => "в файле нет размеров картинки",
        Text::GifNoFrames => "в GIF нет кадров",
        Text::FfmpegNoFrame => "ffmpeg не достал кадр",
        Text::VideoFrameNotParsed => "кадр видео не разобран",
        Text::SplitEven => "· двойной щелчок - поровну",
        Text::NotNow => "это действие сейчас недоступно",
        Text::ClipboardStopped => "чтение прервано",
        Text::ClipboardBusy => "буфер обмена ждёт ответа на прошлую вставку",
        Text::EditInSettings => "правка не сделана: открыты настройки, Esc - вернуться к тексту",
        Text::EditInFiles => "правка не сделана: клавиши у панели файлов, Esc - вернуться к тексту",
        Text::EditWhileOpening => "правка не сделана: файл ещё открывается",
        Text::EditNotEditable => "правка не сделана: текст этой вкладки сейчас не правится",
        Text::PasteDropped => "вставка отменена: текст или курсор изменились, пока она шла",
        Text::PasteNotEditable => "вставить нельзя: текст этой вкладки сейчас не правится",
        Text::CutNotEditable => "вырезать нельзя: текст этой вкладки сейчас не правится",
        Text::WaylandOnly => "буфер обмена работает только под Wayland",
        Text::PanicSeries => "три внутренние ошибки подряд: подробности в журнале",
        Text::Unsupported => "не поддерживается на этой системе: pepe работает только под Linux",
        Text::GitName => "имя",
        Text::GitEmail => "почта",
        Text::ProjectOrigin => "origin проекта",
        Text::GitlabToken => "токен GITLAB_TOKEN",
        Text::SshKeys => "Ключи SSH",
        Text::ServerStopped => "языковой сервер остановился",
        Text::HighlightStopped => "поток подсветки синтаксиса остановился: подробности в журнале",
        Text::ChatLimit => "[лимит подписки исчерпан]",
        Text::SvgFailed => "отрисовка SVG остановилась с ошибкой",
        Text::SvgNoSize => "нет размеров: width и height или viewBox",
        Text::SvgTooLarge => "растр SVG не помещается в память",
        Text::SvgNotParsed => "SVG не разбирается",
        Text::RereadInEncoding => "Перечитать в кодировке…",
        Text::SaveInEncoding => "Сохранить в кодировке…",
        Text::Reread => "Перечитать",
        Text::RereadLosesEdits => "перечитается с диска: несохранённые правки пропадут",
        Text::SaveInUtf8 => "Сохранить в UTF-8",
        Text::UnencodableHint => "не записан: сохранить его в UTF-8 или вернуться к правке",
        Text::CloseFind => "Закрыть поиск",
        Text::SectionKeys => "Клавиши",
        Text::FindAct => "Найти действие или сочетание",
        Text::PressStroke => "Нажмите сочетание",
        Text::Recording => "Нажмите сочетание…",
        Text::SearchByPress => "Поиск по сочетанию",
        Text::AllActs => "Все",
        Text::ResetAll => "Сбросить все",
        Text::AddStroke => "Добавить сочетание",
        Text::ResetStroke => "Сбросить",
        Text::FreeStroke => "Свободно",
        Text::AlreadySet => "Уже назначено",
        Text::Assign => "Назначить",
        Text::RecordAgain => "Записать заново",
        Text::ResetAllQuestion => "Сбросить все сочетания?",
        Text::TypesText => "Без Ctrl или Alt клавиша набирает текст",
        Text::SystemTakes => "Нажатие не появилось - его перехватывает система",
        Text::UnknownKey => "Клавиша не опознана",
    }
}
