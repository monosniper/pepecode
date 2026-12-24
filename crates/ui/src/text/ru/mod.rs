//! Тексты интерфейса на русском.

mod keys;
mod phrase;

pub(super) use keys::{act, context, group};
pub(super) use phrase::phrase;

use super::UiText;

pub(super) const fn text(key: UiText) -> &'static str {
    match key {
        UiText::Settings => "Настройки",
        UiText::Files => "Файлы",
        UiText::StoredInFile => "Хранятся в файле",
        UiText::AppliedAtOnce => "применяется сразу",
        UiText::OpenFolder => "Открыть папку",
        UiText::ForgetRecent => "Убрать из недавних",
        UiText::FindFile => "Найти файл",
        UiText::FindSymbolInFile => "Символ в файле",
        UiText::FindSymbol => "Символ в проекте",
        UiText::ProjectSearch => "Поиск по проекту",
        UiText::ProjectReplace => "Замена по проекту",
        UiText::ReplaceAll => "Заменить все",
        UiText::ReplaceRow => "Замена",
        UiText::MatchCase => "Учитывать регистр",
        UiText::WholeWord => "Целое слово",
        UiText::RegexSwitch => "Регулярное выражение",
        UiText::ChangedMeanwhile => "изменён во время замены",
        UiText::NoOpenFiles => "Нет открытых файлов",
        UiText::RecentProjects => "Недавние проекты",
        UiText::NoMatchesTitle => "Нет совпадений",
        UiText::Open => "открыть",
        UiText::InOtherPane => "в соседней панели",
        UiText::EditsSaveToFile => "правки сохраняются в файл",
        UiText::NothingFoundLooksLike => "ничего не найдено, похоже на ",
        UiText::SearchForIt => "искать его",
        UiText::Current => "текущая",
        UiText::SwitchTo => "переключиться",
        UiText::Close => "закрыть",
        UiText::NothingFound => "ничего не найдено",
        UiText::SearchIncomplete => "часть файлов не просмотрена из-за внутренней ошибки",
        UiText::NothingToFix => "исправить нечего",
        UiText::Name => "Имя",
        UiText::Size => "Размер",
        UiText::Fit => "Вписать",
        UiText::DashInsert => "- вставить",
        UiText::StyleOfTheme => "как в теме",
        UiText::StyleGithubDark => "GitHub тёмный",
        UiText::StyleGithubLight => "GitHub светлый",
        UiText::Cut => "Вырезать",
        UiText::Copy => "Копировать",
        UiText::Paste => "Вставить",
        UiText::DocsAsText => "Показать докблоки как текст",
        UiText::DocsRendered => "Показать докблоки оформленными",
        UiText::SelectNextOccurrence => "Выделить следующее вхождение",
        UiText::SelectEveryOccurrence => "Выделить все вхождения",
        UiText::SingleCaret => "Оставить один курсор",
        UiText::WrapLines => "Переносить строки",
        UiText::WrapSetting => "Переносить строки",
        UiText::NoWrapLines => "Не переносить строки",
        UiText::CloseItem => "Закрыть",
        UiText::CloseOthers => "Закрыть другие",
        UiText::CloseRight => "Закрыть вкладки справа",
        UiText::CloseAll => "Закрыть все",
        UiText::CopyPath => "Копировать абсолютный путь",
        UiText::CopyPathFromRoot => "Копировать относительный путь",
        UiText::CopyName => "Копировать имя",
        UiText::OpenInOtherPane => "Открыть в соседней панели",
        UiText::NewFile => "Новый файл",
        UiText::NewFolder => "Новая папка",
        UiText::Rename => "Переименовать",
        UiText::Delete => "Удалить",
        UiText::ViaThis => "через $this->",
        UiText::ViaSelf => "через self::",
        UiText::ViaStatic => "через static::",
        UiText::ViaParent => "через parent::",
        UiText::InUseImports => "в импортах use",
        UiText::Reading => "чтение",
        UiText::Writing => "запись (присваивание, ++, --)",
        UiText::Definitions => "Определения",
        UiText::Implementations => "Реализации",
        UiText::Usages => "Использования",
        UiText::InNewWindow => "в новом окне",
        UiText::OpenFolderDots => "Открыть папку…",
        UiText::QuitWithoutSaving => "Выйти без сохранения",
        UiText::CloseWithoutSaving => "Закрыть без сохранения",
        UiText::SaveBeforeQuit => "Сохранить изменения перед выходом?",
        UiText::SaveBeforeClose => "Сохранить изменения перед закрытием?",
        UiText::UnsavedWillBeLost => "несохранённые правки пропадут",
        UiText::DontSave => "Не сохранять",
        UiText::Cancel => "Отменить",
        UiText::TrashQuestion => "Убрать в корзину?",
        UiText::TrashGoesWithContents => "уберётся в корзину со всем содержимым",
        UiText::TrashGoes => "уберётся в корзину",
        UiText::ToTrash => "В корзину",
        UiText::NameTaken => "Имя уже занято",
        UiText::TakenWhereCopied => "уже есть в папке, куда копируется",
        UiText::TakenWhereMoved => "уже есть в папке, куда переносится",
        UiText::Replace => "Заменить",
        UiText::Skip => "Пропустить",
        UiText::KeepBoth => "Оставить оба",
        UiText::NameNotUtf8 => "вместо знаков не в UTF-8 нужны другие",
        UiText::ChangedFilesUnknown => "список изменённых файлов не получен: git не ответил",
        UiText::CopyNotWritten => {
            "аварийная копия правок не записана: до сохранения файла правки есть только в окне"
        }
        UiText::RestoreHint => "восстановить - открыть вкладками с несохранёнными правками",
        UiText::Discard => "Отбросить",
        UiText::Restore => "Восстановить",
        UiText::WorkOpening => "Открытие",
        UiText::WorkListing => "Чтение папки",
        UiText::WorkSaving => "Запись",
        UiText::WorkChoosing => "Выбор папки",
        UiText::WorkSearching => "Поиск",
        UiText::WorkReplacing => "Замена",
        UiText::WorkSavingSettings => "Запись настроек",
        UiText::WorkBranching => "Ветки",
        UiText::WorkViewing => "Загрузка",
        UiText::WorkSwitching => "Смена ветки",
        UiText::WorkConnecting => "Проверка подключений",
        UiText::WorkDefining => "Вопрос серверу",
        UiText::WorkProviding => "Установка сервера",
        UiText::WorkIndexing => "Индексация",
        UiText::WorkReferencing => "Индекс использований",
        UiText::WorkReadingVideoFrame => "Кадр видео",
        UiText::WorkMoving => "Перенос",
        UiText::WorkCopying => "Копирование",
        UiText::Changes => "Изменения",
        UiText::List => "Список",
        UiText::Tab => "Таб",
        UiText::SectionView => "Вид",
        UiText::SectionLanguages => "Языки",
        UiText::SectionConnections => "Подключения",
        UiText::SectionChecks => "Проверки",
        UiText::SectionEnvironment => "Окружение",
        UiText::AllInPlace => "Всё на месте",
        UiText::Recheck => "Проверить",
        UiText::RecheckNote => "программы и файлы, нужные редактору",
        UiText::Programs => "Программы",
        UiText::LanguageServers => "Языковые серверы",
        UiText::Grammars => "Грамматики подсветки",
        UiText::GrammarsNote => "tools/grammars.py запускается в каталоге исходников PepeCode",
        UiText::EnvironmentNote => "Щелчок по строке копирует команду установки или найденный путь",
        UiText::WorkCheckingEnvironment => "Окружение",
        UiText::UseGit => "авторы строк, ветки, просмотр изменений",
        UiText::UseVideo => "кадр и сведения видео",
        UiText::UseTar => "архивы tar",
        UiText::UseXz => "архивы xz",
        UiText::UseSevenZ => "архивы 7z",
        UiText::UseRar => "архивы rar",
        UiText::UseCurl => "проверка подключений, установка языковых серверов",
        UiText::Install => "Установить",
        UiText::OpenLink => "Открыть ссылку",
        UiText::Understood => "Понятно",
        UiText::RunInTerminal => "Команда установки скопирована: выполните её в терминале",
        UiText::PackageNote => "Пакет ставится системой: она спросит пароль администратора",
        UiText::OwnInstallNote => "Редактор поставит его сам, ход установки - в строке статуса",
        UiText::InstallerFailed => "установка остановилась с ошибкой",
        UiText::ClaudeSetupNote => "Claude Code ставится по инструкции на странице",
        UiText::RustSetupNote => "cargo и rustup ставятся по инструкции на странице",
        UiText::ForVideo => "видео",
        UiText::ForGit => "веток и авторов строк",
        UiText::ForDownload => "скачивания языкового сервера",
        UiText::ForChat => "чатов Claude",
        UiText::WorkInstalling => "Установка",
        UiText::UseBzip2 => "архивы bzip2",
        UiText::UseZstd => "архивы zstd",
        UiText::UseClaude => "чаты Claude",
        UiText::UseNode => "сервер JavaScript и TypeScript",
        UiText::UseRust => "установка серверов через cargo и rustup",
        UiText::ThemeGraphite => "Графит",
        UiText::ThemeDark => "тёмная",
        UiText::ThemePaper => "Бумага",
        UiText::ThemeLight => "светлая",
        UiText::ThemeMidnight => "Полночь",
        UiText::ThemeForOled => "для OLED",
        UiText::ThemeSand => "Песок",
        UiText::ThemeWarm => "тёплая",
        UiText::ThemeForest => "Лес",
        UiText::ThemeDarkGreen => "тёмная зелёная",
        UiText::SampleFrom => "из",
        UiText::SampleComment => "    // TTL из конфига",
        UiText::Theme => "Тема",
        UiText::HighlightStyle => "Стиль подсветки",
        UiText::OverAnyTheme => "поверх любой темы",
        UiText::Font => "Шрифт",
        UiText::FontSize => "Размер шрифта",
        UiText::FontSizeNote => "Весь интерфейс крупнее или мельче вместе с ним · от 8 до 40",
        UiText::CodeSize => "Размер шрифта кода",
        UiText::EditorGroup => "Редактор",
        UiText::InlayHints => "Подсказки в коде",
        UiText::InlayHintsNote => "Имена параметров у аргументов вызова - от языкового сервера",
        UiText::InvisibleCharacters => "Невидимые символы",
        UiText::InvisibleCharactersNote => "Пробелы нулевой ширины и знаки направления",
        UiText::ChangedFolders => "Подсвечивать папки с изменениями",
        UiText::ChangedFoldersNote => "Папка с изменёнными или новыми файлами в дереве - синим",
        UiText::OwnColors => "Свои цвета поверх темы",
        UiText::OwnColorsNote => "Ключи color.* в файле настроек",
        UiText::OpenFile => "Открыть файл",
        UiText::WithServer => "С языковым сервером",
        UiText::WithServerNote => "переходы, использования, ошибки",
        UiText::HighlightOnly => "Только подсветка",
        UiText::ServerInstalled => "Сервера нет - редактор ставит его сам.",
        UiText::NotSet => "не задан",
        UiText::GitlabHost => "Узел GitLab",
        UiText::GitlabHostNote => "Токен берётся из переменной GITLAB_TOKEN и уходит только на этот узел",
        UiText::ConnectionsNote => "git, GitHub, GitLab и ключи SSH",
        UiText::Check => "Проверить",
        UiText::Report => "Отчёт",
        UiText::ChangedLines => "Изменённые строки",
        UiText::WholeProject => "Весь проект",
        UiText::WhenAndWhat => "Когда и что",
        UiText::WhatToCheck => "Что проверять в фоне",
        UiText::WhatToCheckNote => "Изменённые от HEAD строки или все файлы проекта",
        UiText::ChecksNote => "команды: получают пути файлов, печатают \"файл:строка: сообщение\"",
        UiText::AnyFiles => "любые файлы",
        UiText::OpenButton => "Открыть",
        UiText::NewCheck => "Новая проверка",
        UiText::NewCheckNote => "Образец на sh откроется вкладкой",
        UiText::Add => "Добавить",
        UiText::ChecksMarks => "Замечания - жёлтая волна, отметки у полосы прокрутки и подсказка.",
        UiText::ChecksInSettings => "В файле настроек: check.имя = команда {files}.",
        UiText::NoSettingsDir => "не найден каталог настроек: не задан HOME",
        UiText::LanguageOff => "выключен",
        UiText::PreparingServer => "подготовка сервера…",
        UiText::HighlightOnlyState => "только подсветка",
        UiText::ServerRunning => "сервер запущен",
        UiText::ServerWithFirstFile => "сервер - с первым файлом",
        UiText::CheckSubject => "проверка",
        UiText::ModuleSubject => "модуль языка",
        UiText::NoEquals => "нет знака равенства",
        UiText::LanguageGroup => "Язык",
        UiText::LanguageOfSystem => "Как в системе",
        UiText::InterfaceLanguage => "Язык интерфейса",
        UiText::CommandHelp => "\
Использование: pepe [ПУТЬ]

ПУТЬ - файл или папка проекта; без него открывается последний проект.

  --version  напечатать версию
  --help     напечатать эту справку",
        UiText::GrammarsOutdated => "грамматики устарели, пересобрать: tools/grammars.py",
        UiText::CheckUpdates => "Проверять обновления",
        UiText::CheckUpdatesNote => "При запуске и раз в день. Ставятся только по кнопке.",
        UiText::CheckUpdatesButton => "Проверить обновления",
        UiText::UpdatesNotChecked => "Обновления ещё не проверялись",
        UiText::CheckingUpdates => "Проверка…",
        UiText::LatestVersion => "Последняя версия",
        UiText::WhatsNew => "Что нового",
        UiText::WhatsNewHere => "Что нового в этой версии",
        UiText::Changelog => "Список изменений",
        UiText::SourceCode => "Исходный код",
        UiText::SectionAbout => "О программе",
        UiText::BuiltFromSources => "Собрано из исходников, обновления не проверяются",
        UiText::Later => "Позже",
        UiText::Update => "Обновить",
        UiText::UpdateFailed => "Не удалось обновить",
        UiText::Restart => "Перезапустить",
        UiText::Repeat => "Повторить",
        UiText::CancelDownload => "Отмена",
        UiText::RestartKeepsTabs => {
            "Включится после перезапуска. Вкладки и курсоры вернутся на место."
        }
        UiText::RestartLosesTabs => {
            "Включится после перезапуска. Вкладки этого окна не вернутся."
        }
        UiText::RestartStopsClaude => {
            "Включится после перезапуска. Он оборвёт ответ Claude."
        }
        UiText::UnpackingVersion => "Распаковка и проверка",
        UiText::UpdatesNotConfigured => "проверка обновлений не настроена",
        UiText::NotInstalledVersion => "команда pepe ведёт не на установленную версию",
        UiText::BadUpdateSignature => "подпись не сошлась",
        UiText::BadUpdateDescription => "описание версии не разобрано",
        UiText::NoCurl => "нужна программа curl",
        UiText::NoDiskSpace => "нет места на диске",
        UiText::UpdateIsBusy => "установка в другом окне ещё не кончилась",
        UiText::UpdateCancelled => "загрузка отменена",
        UiText::SettingsTemplate => "\
# Настройки PepeCode. Строка - `ключ = значение`, решётка начинает комментарий.
# Настройки применяются при сохранении этого файла.

# Тема: dark, light, midnight, sand, forest.
theme = dark

# Язык интерфейса: system (как в системе), ru (русский), en (английский).
ui_language = system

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

# Отступ: auto - как уже отступлено в файле, tab или число пробелов от 1 до 16. Ширина таба -
# число от 1 до 16. То же для одного языка - с его именем. Файл .editorconfig проекта важнее.
# indent = auto
# tab_width = 4
# indent.typescript = 2
# tab_width.go = 8

# Подсказки сервера прямо в коде - типы и имена параметров: on или off.
inlay_hints = on

# Отмечать в тексте невидимые символы - пробелы нулевой ширины и знаки, управляющие
# направлением текста: on или off.
invisible_characters = on

# Папки с изменёнными, добавленными или не отслеживаемыми git файлами внутри - в дереве цветом
# изменённого: on или off.
changed_folders = on

# Проверять, не вышла ли новая версия, при запуске и раз в день: on или off. Сама она не ставится.
check_updates = on

# Отдельный цвет поверх темы, в виде #rrggbb:
# background, chrome, inset, raised, text, muted, dim, disabled, hair, strong, control,
# hover, active, shown, current, cursor, accent, selection, picked, primary, primary_hover,
# on_primary, thumb, found, changed, removed, error, warning, success, info, added,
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
# Программа ищется в PATH или по полному пути (можно от ~/); {dir} - каталог сервера
# в ~/.local/share/pepe/servers, программа {dir}/путь берётся из PATH по имени файла, если она
# там есть. Своя команда ничего не ставит, пока не задан способ установки:
# server.php.install = download адрес-архива-tar.gz sha256 версия
# server.php.install = npm пакет@версия пакет@версия
# server.php.install = cargo крейт@версия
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
# Выключенная проверка не запускается, но остаётся в настройках.
# check.my-rule.enabled = off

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
        UiText::CheckTemplate => "#!/bin/sh
# Своя проверка PepeCode. Получает пути файлов, печатает замечания строками
#   файл:строка: сообщение
# Редактор показывает их жёлтой волной по ходу набора и в фоне - по изменённым файлам
# или всему проекту (настройки, раздел \"Проверки\").
# Пример: строки длиннее 120 символов.
for file in \"$@\"; do
    # Символы считаются и там, где awk считает байты: байты продолжения UTF-8 убраны.
    FILE=\"$file\" LC_ALL=C awk '{ gsub(/[\\200-\\277]/, \"\") }
        length > 120 { print ENVIRON[\"FILE\"] \":\" NR \": строка длиннее 120 символов\" }' < \"$file\"
done
",
        UiText::FileChangedOnDisk => "Файл изменён на диске",
        UiText::ChangedWithEdits => "изменён на диске, а во вкладке несохранённые правки: взять текст с диска или записать свой поверх.",
        UiText::FileIsReadOnly => "Файл только для чтения",
        UiText::ReadOnlyWithEdits => "защищён от записи: записать правки поверх, оставив защиту, или пока не записывать.",
        UiText::WriteReadOnly => "Записать поверх",
        UiText::ChangedNoEdits => "изменён на диске, правок во вкладке нет.",
        UiText::WriteOwn => "Записать свои",
        UiText::TakeFromDisk => "Взять с диска",
        UiText::FileDeletedFromDisk => "Файл удалён с диска",
        UiText::DeletedWithEdits => "удалён с диска, а во вкладке несохранённые правки: закрыть её без них или сохранить файл заново.",
        UiText::SaveAgain => "Сохранить заново",
        UiText::CloseTab => "Закрыть вкладку",
        UiText::DeletedTabCloses => "удалён с диска, вкладка закроется.",
        UiText::CannotCopyIntoItself => "папку нельзя скопировать в неё саму",
        UiText::CannotMoveIntoItself => "папку нельзя перенести в неё саму",
        UiText::NeedName => "нужно имя",
        UiText::ActCopying => "копирование",
        UiText::ActRenaming => "переименование",
        UiText::ActMoving => "перенос",
        UiText::NoWriteRights => "нет прав на запись в эту папку",
        UiText::UndoBusy => "прошлая отмена ещё идёт",
        UiText::NothingToUndo => "в дереве отменять нечего",
        UiText::NothingToRedo => "в дереве повторять нечего",
        UiText::WindowClosesAfterSave => "окно закроется, когда файлы запишутся",
        UiText::ActCreating => "создание",
        UiText::ActDeleting => "удаление",
        UiText::Searching => "поиск…",
        UiText::NoMatches => "нет совпадений",
        UiText::WhatToSearch => "что искать: текст в файлах проекта",
        UiText::AskFind => "Найти",
        UiText::AskGrep => "Найти в проекте",
        UiText::AskFile => "Файл",
        UiText::AskSymbolInFile => "Символ в файле",
        UiText::AskSymbol => "Символ в проекте",
        UiText::AskCheckout => "Переключить ветку",
        UiText::AskReview => "Ссылка на merge request или pull request (Ctrl+V)",
        UiText::AskGitlab => "Узел GitLab, например git.example.ru",
        UiText::GitlabGroup => "GitLab",
        UiText::NotReviewLink => "не похоже на ссылку merge request или pull request",
        UiText::ReadingFileList => "чтение списка файлов…",
        UiText::FileNameHint => "имя файла или его части: SesLoTe",
        UiText::SymbolNameHint => "имя класса, функции или метода или его части: SesLoTe",
        UiText::StepRepository => "поиск репозитория",
        UiText::StepMainBranch => "запрос основной ветки у сервера",
        UiText::StepFetch => "получение ветки с сервера",
        UiText::StepWorktree => "раскладка файлов в отдельный каталог",
        UiText::StepDiff => "подсчёт изменений",
        UiText::NoCacheDir => "не найден каталог кэша: не задан HOME",
        UiText::ProcessKilled => "программу прервал сигнал",
        UiText::BranchNeedsProject => "ветку показывает открытый проект",
        UiText::NoProject => "папка не открыта",
        UiText::CacheNoParent => "у каталога кэша нет родителя",
        UiText::NotResponding => "не отвечает",
        UiText::No => "нет",
        UiText::NotInstalled => "не установлен",
        UiText::NotSetNeuter => "не задано",
        UiText::NotSetFeminine => "не задана",
        UiText::GhNotInstalled => "не установлен или не вошёл",
        UiText::GitlabNoHost => "GitLab: узел не задан",
        UiText::IsSet => "задан",
        UiText::ApiNoAnswer => "не отвечает или токен не принят",
        UiText::Recent => "Недавние",
        UiText::NoChangesFromBase => "от ревизии просмотра изменений нет",
        UiText::NoChangedLines => "в этом файле нет изменённых строк",
        UiText::ChatEnded => "чат Claude завершился: следующее сообщение в его вкладке запустит его заново",
        UiText::NoSavedChats => "сохранённых чатов нет",
        UiText::ClaudeLabel => "Claude: ",
        UiText::NoHome => "не задан HOME",
        UiText::EmptyClaudeCommand => "команда claude пуста",
        UiText::ClaudeNoPipes => "у claude нет каналов ввода и вывода",
        UiText::UserDenied => "пользователь не разрешил",
        UiText::InternalError => "Внутренняя ошибка - подробности в журнале",
        UiText::EmptyCommand => "команда пуста",
        UiText::UnitB => "Б",
        UiText::UnitKb => "КБ",
        UiText::UnitMb => "МБ",
        UiText::UnitGb => "ГБ",
        UiText::UnitTb => "ТБ",
        UiText::NotRegularFile => "не обычный файл",
        UiText::NoExplanation => "без объяснения",
        UiText::DownloadKilled => "загрузка прервана: программа curl остановлена",
        UiText::ServerRestarted => "языковой сервер остановился и запущен заново",
        UiText::EmptyServerCommand => "команда сервера пуста",
        UiText::ServerNoPipes => "у сервера нет каналов ввода и вывода",
        UiText::NoBuildForSystem => "готовой сборки под эту систему нет",
        UiText::ChecksumMismatch => "контрольная сумма архива не сошлась",
        UiText::NoLanguageForFile => "нет включённого модуля языка, файл не текст или больше 1 МБ",
        UiText::PhraseKind => "фраза",
        UiText::CompletionClash => "дополнение не вставлено: правка сервера задевает набранное слово",
        UiText::DocParams => "Параметры:",
        UiText::DocReturns => "Возвращает:",
        UiText::DocType => "Тип:",
        UiText::DocThrows => "Исключения:",
        UiText::DocSee => "См. также:",
        UiText::InstallGrammars => "поставить: tools/grammars.py в исходниках pepe",
        UiText::NoGrammar => "у языка нет грамматики",
        UiText::NoUnpackOutput => "нет вывода распаковки",
        UiText::GzNotArchive => "сжатый файл, не архив: распаковка даст один файл",
        UiText::SevenZOnlyUnpack => "архивы 7z читаются только распаковкой",
        UiText::RarOnlyUnpack => "архивы RAR читаются только распаковкой",
        UiText::ArchiveStem => "архив",
        UiText::ArchiveHugeHeader => "в архиве заголовок файла длиннее 1 МБ",
        UiText::Unpacking => "Распаковка…",
        UiText::Unpack => "Распаковать",
        UiText::ReadingContents => "чтение содержимого…",
        UiText::ArchiveUnreadable => "архив не читается",
        UiText::GettingFrame => "получение кадра…",
        UiText::FrameFailed => "кадр не получен",
        UiText::MarkdownUnreadable => "Страница не прочитана",
        UiText::PdfUnreadable => "pdf не читается",
        UiText::PictureUnreadable => "картинка не читается",
        UiText::BinaryFile => "двоичный файл",
        UiText::OpenInPlayer => "Открыть в плеере",
        UiText::PdfNotParsed => "PDF не разобран",
        UiText::PdfEncrypted => "PDF зашифрован и не открывается",
        UiText::UnexpectedColor => "неожиданный вид цвета",
        UiText::PdfNoPages => "в PDF нет страниц",
        UiText::DecoderFailed => "декодер картинки остановился с ошибкой",
        UiText::NotPicture => "не PNG, не JPEG и не GIF",
        UiText::PictureTooBigForMemory => "размер картинки не помещается в память",
        UiText::NoPictureSize => "в файле нет размеров картинки",
        UiText::GifNoFrames => "в GIF нет кадров",
        UiText::FfmpegNoFrame => "ffmpeg не достал кадр",
        UiText::VideoFrameNotParsed => "кадр видео не разобран",
        UiText::SplitEven => "· двойной щелчок - поровну",
        UiText::NotNow => "это действие сейчас недоступно",
        UiText::ClipboardStopped => "чтение прервано",
        UiText::ClipboardBusy => "буфер обмена ждёт ответа на прошлую вставку",
        UiText::LastPasteWaits => "прошлая вставка ещё ждёт ответа",
        UiText::EditInSettings => "правка не сделана: открыты настройки, Esc - вернуться к тексту",
        UiText::EditInFiles => "правка не сделана: клавиши у панели файлов, Esc - вернуться к тексту",
        UiText::NothingToSplit => "разрезать нечего: в панели одна вкладка",
        UiText::NoRoomToSplit => "панель не разрезана: новой панели не хватит места",
        UiText::NoTabsToClose => "закрывать нечего: вкладок нет",
        UiText::NoOtherTabs => "закрывать нечего: в панели одна вкладка",
        UiText::NoTabsToTheRight => "закрывать нечего: справа вкладок нет",
        UiText::NoPaneToClose => "панель не закрыта: она единственная",
        UiText::NothingToMerge => "объединять нечего: панель одна",
        UiText::NothingToRename => "здесь нечего переименовать",
        UiText::ServerCannotRename => "языковой сервер не умеет переименовывать символы",
        UiText::ServerNotReady => "языковой сервер не готов",
        UiText::ServerPreparing => "подготовка языкового сервера…",
        UiText::ServerCannotFindSymbols => "языковой сервер не умеет искать символы по проекту",
        UiText::FileNotOpen => "файл не открыт",
        UiText::NoFileOutline => "структуры у этого файла нет",
        UiText::ParsingFile => "разбор файла…",
        UiText::NoSymbolsInFile => "символов в файле нет",
        UiText::NoRunningServer => "символы ищет языковой сервер, а он запускается с первым открытым файлом своего языка",
        UiText::ServerDied => "языковой сервер остановился, не ответив",
        UiText::RenameMovesFiles => "вместе с именем сервер меняет сами файлы",
        UiText::RenamesOutsideFiles => "сервер прислал правки не файлов",
        UiText::FilesChangedMeanwhile => "тексты изменились, пока готовились правки",
        UiText::SymbolRename => "Переименование символа",
        UiText::ApplyRename => "Применить",
        UiText::WriteOverChanges => {
            "Правки посчитаны по прежнему содержимому: запись сотрёт изменения другой программы."
        }
        UiText::OverwriteForeign => "Записать поверх",
        UiText::EditWhileOpening => "правка не сделана: файл ещё открывается",
        UiText::EditNotEditable => "правка не сделана: текст этой вкладки сейчас не правится",
        UiText::PasteDropped => "вставка отменена: текст или курсор изменились, пока она шла",
        UiText::PasteNotEditable => "вставить нельзя: текст этой вкладки сейчас не правится",
        UiText::CutNotEditable => "вырезать нельзя: текст этой вкладки сейчас не правится",
        UiText::WaylandOnly => "буфер обмена работает только под Wayland",
        UiText::PanicSeries => "три внутренние ошибки подряд: подробности в журнале",
        UiText::Unsupported => "не поддерживается на этой системе: pepe работает только под Linux",
        UiText::GitName => "имя",
        UiText::GitEmail => "почта",
        UiText::ProjectOrigin => "origin проекта",
        UiText::GitlabToken => "токен GITLAB_TOKEN",
        UiText::SshKeys => "Ключи SSH",
        UiText::ServerStopped => "языковой сервер остановился",
        UiText::HighlightStopped => "поток подсветки синтаксиса остановился: подробности в журнале",
        UiText::ChatLimit => "[лимит подписки исчерпан]",
        UiText::SvgFailed => "отрисовка SVG остановилась с ошибкой",
        UiText::SvgNoSize => "нет размеров: width и height или viewBox",
        UiText::SvgTooLarge => "растр SVG не помещается в память",
        UiText::SvgNotParsed => "SVG не разбирается",
        UiText::RereadInEncoding => "Перечитать в кодировке…",
        UiText::SaveInEncoding => "Сохранить в кодировке…",
        UiText::Reread => "Перечитать",
        UiText::RereadLosesEdits => "перечитается с диска: несохранённые правки пропадут",
        UiText::SaveInUtf8 => "Сохранить в UTF-8",
        UiText::UnencodableHint => "не записан: сохранить его в UTF-8 или вернуться к правке",
        UiText::CloseFind => "Закрыть поиск",
        UiText::SectionKeys => "Клавиши",
        UiText::FindAct => "Найти действие или сочетание",
        UiText::PressShortcut => "Нажмите сочетание",
        UiText::Recording => "Нажмите сочетание…",
        UiText::SearchByPress => "Поиск по сочетанию",
        UiText::AllActs => "Все",
        UiText::ResetAll => "Сбросить все",
        UiText::AddShortcut => "Добавить сочетание",
        UiText::ResetShortcut => "Сбросить",
        UiText::FreeShortcut => "Свободно",
        UiText::AlreadySet => "Уже назначено",
        UiText::Assign => "Назначить",
        UiText::RecordAgain => "Записать заново",
        UiText::ResetAllQuestion => "Сбросить все сочетания?",
        UiText::TypesText => "Без Ctrl или Alt клавиша набирает текст",
        UiText::SystemTakes => "Нажатие не появилось - его перехватывает система",
        UiText::UnknownKey => "Клавиша не опознана",
        UiText::PushTitle => "Отправить ветку",
        UiText::PushButton => "Отправить",
        UiText::ReplaceOnServer => "Заменить на сервере",
        UiText::MergeAndPush => "Слить с сервера и отправить",
        UiText::ShowServerCommits => "Посмотреть коммиты",
        UiText::PushNewCommits => "Отправка отклонена: на сервере есть новые коммиты",
        UiText::PushDeclined => "Сервер не принял ветку",
        UiText::NoServerAccess => "Нет доступа к серверу: ключ не подошёл",
        UiText::NoServerConnection => "Нет связи с сервером",
        UiText::NoGitServer => "У репозитория нет сервера origin",
        UiText::PushFailed => "Ветка не отправлена",
        UiText::BranchUpdateFailed => "Ветка не обновлена",
        UiText::MergeFailed => "Слияние не выполнено",
        UiText::GitOutputButton => "Вывод git",
        UiText::CreateRequest => "Создать MR",
        UiText::NothingToPush => "отправлять нечего: все коммиты уже на сервере",
        UiText::NothingToUpdate => "ветка уже обновлена",
        UiText::NoCurrentBranch => "открыт отдельный коммит, а не ветка",
        UiText::BranchNotOnServer => "этой ветки на сервере нет",
        UiText::DivergedTitle => "Ветка разошлась с сервером",
        UiText::MergeFromServer => "Слить с сервера",
        UiText::OperationStopped => "остановлено",
        UiText::ProtectedNoReplace => "Ветка защищена: заменить её на сервере нельзя",
        UiText::ResolveConflicts => "Разрешить конфликты",
        UiText::AbortMerge => "Прервать слияние",
        UiText::StopWork => "Остановить",
        UiText::WorkPushing => "Отправка",
        UiText::WorkFetching => "Загрузка с сервера",
        UiText::WorkMerging => "Слияние",
        UiText::FinishOperation => "сначала закончите или прервите начатое слияние",
        UiText::ServerCommitsTitle => "Новые коммиты на сервере",
        UiText::Dismiss => "Отмена",
        UiText::MergeDone => "слияние выполнено",
        UiText::MergeAborted => "слияние прервано",
        UiText::AbortTitle => "Прервать слияние?",
        UiText::AbortNote => "Решённые конфликты и правки, сделанные во время слияния, пропадут",
        UiText::AbortFailed => "Слияние не прервано",
        UiText::GroupConflicts => "Конфликты",
        UiText::GroupStaged => "В индексе",
        UiText::GroupModified => "Изменены",
        UiText::GroupUntracked => "Новые",
        UiText::StageAll => "Добавить все в индекс",
        UiText::StageAllNew => "Добавить все новые в индекс",
        UiText::UnstageAll => "Убрать все из индекса",
        UiText::StageOne => "Добавить в индекс",
        UiText::UnstageOne => "Убрать из индекса",
        UiText::PartlyStaged => "частично",
        UiText::CommitMessage => "Сообщение коммита",
        UiText::MoreCommitActions => "Ещё",
        UiText::WorkCommitting => "Коммит",
        UiText::NoCommitMessage => "напишите сообщение коммита",
        UiText::NothingStaged => "в индексе ничего нет: добавьте файлы",
        UiText::ConflictsRemain => "сначала решите конфликты",
        UiText::CommitRefusedByHook => "Коммит не создан: отказал хук",
        UiText::CommitFailed => "Коммит не создан",
        UiText::CommitKept => "Сообщение и индекс сохранены",
        UiText::CommitWithoutHooks => "Коммит без хуков…",
        UiText::RepeatCommit => "Повторить",
        UiText::AmendTitle => "Коммит уже на сервере",
        UiText::AmendNote => "После дополнения ветка разойдётся с сервером, и отправить её можно будет только с заменой",
        UiText::AmendButton => "Дополнить",
        UiText::CommitAlreadyPushed => "коммит уже на сервере: отменить можно только неотправленный",
        UiText::NoCommitsYet => "коммитов ещё нет",
        UiText::CommitUndone => "коммит отменён, правки остались",
        UiText::RevertFileTitle => "Откатить файл?",
        UiText::RevertFileNote => "вернётся к последнему коммиту, правки пропадут",
        UiText::RevertNewFileNote => "новый файл: он уйдёт в корзину",
        UiText::RevertFileButton => "Откатить",
        UiText::NoRepository => "в проекте нет репозитория git",
        UiText::BranchOrAction => "Ветка или действие",
        UiText::InWorktree => "в другой копии",
        UiText::NewBranchItem => "Новая ветка…",
        UiText::FetchItem => "Получить из origin",
        UiText::UpdateItem => "Обновить ветку",
        UiText::PushItem => "Отправить…",
        UiText::MergeItem => "Слить в текущую…",
        UiText::BranchActions => "действия",
        UiText::SwitchItem => "Переключиться",
        UiText::CompareItem => "Сравнить с текущей",
        UiText::RenameItem => "Переименовать…",
        UiText::NewBranchTitle => "Новая ветка",
        UiText::RenameBranchTitle => "Новое имя ветки",
        UiText::BranchFrom => "От",
        UiText::SwitchToNew => "Переключиться на неё",
        UiText::CreateButton => "Создать",
        UiText::RenameButton => "Переименовать",
        UiText::ReplaceSpaces => "Заменить",
        UiText::SpaceInBranch => "Пробел в имени ветки недопустим - заменить на \"-\"?",
        UiText::BadBranch => "Такое имя ветки git не примет",
        UiText::BranchTaken => "Такая ветка уже есть",
        UiText::CurrentBranchBase => "текущая",
        UiText::FreshFromServer => "свежая с сервера",
        UiText::Fetched => "ветки с сервера получены",
        UiText::FetchFailed => "Ветки с сервера не получены",
        UiText::CarryEdits => "Перенести правки",
        UiText::LeaveOnBranch => "Оставить на ветке",
        UiText::SwitchFailed => "Ветка не переключена",
        UiText::BranchFailed => "Ветка не создана",
        UiText::RenameFailed => "Ветка не переименована",
        UiText::DeleteFailed => "Ветка не удалена",
        UiText::EditsNotReturned => "Правки этой ветки не вернулись сами",
        UiText::EditsInStash => "они ждут в git stash: верните их командой git stash pop",
        UiText::DeleteBranchTitle => "Удалить ветку?",
        UiText::MergeChoose => "выберите ветку, которую слить в текущую",
        UiText::ProtectedBranch => "защищена",
        UiText::MergingMark => "слияние",
        UiText::MergeAccept => "слить",
        UiText::RunAction => "выполнить",
        UiText::BranchMoved => "на ветке появились новые коммиты: она осталась",
        UiText::RevertChange => "Откатить",
        UiText::NextChange => "Следующее изменение",
        UiText::PreviousChange => "Предыдущее изменение",
        UiText::CloseChange => "Закрыть",
        UiText::ComparisonTab => "Сравнение",
        UiText::NothingToCompare => "Изменений нет",
        UiText::NotComparable => "Двоичный или слишком большой файл не сравнивается",
        UiText::UnifiedView => "Одной колонкой",
        UiText::SplitView => "Рядом",
        UiText::BranchNotFetched => "Ветка ещё не получена с сервера: сначала \"Получить из origin\"",
    }
}
