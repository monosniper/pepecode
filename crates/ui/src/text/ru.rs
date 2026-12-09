//! Тексты интерфейса на русском.

use std::fmt::{self, Formatter};

use super::{Counted, Phrase, Text};
use crate::util::plural;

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
        Text::NoOpenFiles => "Нет открытых файлов",
        Text::RecentProjects => "Недавние проекты",
        Text::EnterOpens => "Enter - открыть",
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
        Text::Name => "Имя",
        Text::Size => "Размер",
        Text::Fit => "Вписать",
        Text::TypeToFilter => "набор букв - фильтр",
        Text::DashInsert => "- вставить",
        Text::StyleOfTheme => "как в теме",
        Text::Cut => "Вырезать",
        Text::Copy => "Копировать",
        Text::Paste => "Вставить",
        Text::DocsAsText => "Показать докблоки как текст",
        Text::DocsRendered => "Показать докблоки оформленными",
        Text::CloseItem => "Закрыть",
        Text::CloseOthers => "Закрыть другие",
        Text::CloseRight => "Закрыть вкладки справа",
        Text::CloseAll => "Закрыть все",
        Text::MoveToOtherPane => "Перенести в соседнюю панель",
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
        Text::WritingShort => "запись",
        Text::Writing => "запись (присваивание, ++, --)",
        Text::Definitions => "Определения",
        Text::Implementations => "Реализации",
        Text::Usages => "Использования",
        Text::InNewWindow => "в новом окне",
        Text::OpenFolderDots => "Открыть папку…",
        Text::EnterNotButton => "Enter не нажимает кнопку: Tab - к кнопке",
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
        Text::WorkTuning => "Запись настроек",
        Text::WorkBranching => "Ветки",
        Text::WorkViewing => "Загрузка",
        Text::WorkSwitching => "Смена ветки",
        Text::WorkConnecting => "Проверка подключений",
        Text::WorkDefining => "Вопрос серверу",
        Text::WorkProviding => "Установка сервера",
        Text::WorkIndexing => "Индексация",
        Text::WorkReferencing => "Индекс использований",
        Text::WorkFraming => "Кадр видео",
        Text::WorkMoving => "Перенос",
        Text::WorkCopying => "Копирование",
        Text::Changes => "Изменения",
        Text::List => "Список",
        Text::Tab => "Таб",
        Text::SectionView => "Вид",
        Text::SectionLanguages => "Языки",
        Text::SectionConnections => "Подключения",
        Text::SectionChecks => "Проверки",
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
        Text::CodeSizeNote => "Только текст в редакторе · Ctrl+колесо, Ctrl+0 - как у интерфейса",
        Text::OwnColors => "Свои цвета поверх темы",
        Text::OwnColorsNote => "Ключи color.* в файле настроек",
        Text::OpenFile => "Открыть файл",
        Text::WithServer => "С языковым сервером",
        Text::WithServerNote => "переходы, использования, ошибки",
        Text::HighlightOnly => "Только подсветка",
        Text::ServerGives => "Сервер даёт переход к определению (Ctrl+B), к реализации (Ctrl+Alt+B) и использования (Alt+F7).",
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

# Размер шрифта кода в редакторе, от 8 до 40; без него - как font_size. Его меняют Ctrl+колесо
# и щипок над текстом, Ctrl+0 возвращает font_size; интерфейс при этом не меняется.
# code_size = 13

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

# Включённый язык - это подсветка и языковой сервер (переход к определению Ctrl+B, реализации
# Ctrl+Alt+B, использования Alt+F7). Сервер редактор находит или ставит сам и запускает, когда
# открыт первый файл языка. Своя команда сервера вместо встроенной:
# server.php = программа аргументы

# Узел GitLab для отчёта о подключениях (Ctrl+Shift+запятая). Токен из переменной
# окружения GITLAB_TOKEN отправляется только на этот узел.
# gitlab = git.example.ru

# Свои проверки кода (раздел Проверки на экране настроек): команда получает пути файлов
# и печатает замечания строками файл:строка: сообщение; {files} - место путей в команде.
# Область: changed - изменённые в git файлы и только изменённые строки, project - весь проект.
# checks.scope = changed
# check.my-rule = php ~/.config/pepe/checks/my-rule.php {files}
# check.my-rule.files = php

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
        Text::NothingToPaste => "вставлять нечего: сначала Ctrl+C или Ctrl+X в дереве",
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
        Text::NoHome => "не задан HOME",
        Text::EmptyClaudeCommand => "команда claude пуста",
        Text::ClaudeNoPipes => "у claude нет каналов ввода и вывода",
        Text::UserDenied => "пользователь не разрешил",
        Text::SaveBeforeProject => "есть несохранённые файлы: сохраните их (Ctrl+S) перед сменой проекта",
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
        Text::NoPhpantomInArchive => "в архиве нет phpantom_lsp",
        Text::NoBuildForSystem => "готовой сборки под эту систему нет",
        Text::ChecksumMismatch => "контрольная сумма архива не сошлась",
        Text::NeedNode => "для языкового сервера нужен node: он не найден",
        Text::NeedNpm => "для установки языкового сервера нужен npm",
        Text::NpmNoScript => "языковой сервер не установлен: npm не положил его скрипт",
        Text::NeedRustup => "для rust-analyzer нужен rustup",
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
        Text::NoZenity => "не найден zenity: установите его или запустите pepe <каталог>",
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
    }
}

pub(super) fn phrase(phrase: Phrase, f: &mut Formatter) -> fmt::Result {
    match phrase {
        Phrase::AndMore(count) => write!(f, "и ещё {count}"),
        Phrase::Version(version) => write!(f, "версия {version}"),
        Phrase::OfTotal { at, total } => write!(f, "{at} из {total}"),
        Phrase::MatchesInFiles {
            matches,
            more,
            files,
        } => write!(
            f,
            "{matches}{} {} · {files} {}",
            if more { "+" } else { "" },
            plural(matches, ["совпадение", "совпадения", "совпадений"]),
            plural(files, ["файл", "файла", "файлов"])
        ),
        Phrase::Page(page) => write!(f, "стр. {page}"),
        Phrase::FoldedLines(hidden) => write!(
            f,
            "… {hidden} {}",
            plural(hidden, ["строка", "строки", "строк"])
        ),
        Phrase::Count(counted, count) => write!(f, "{count} {}", plural(count, forms(counted))),
        Phrase::OfTotalHidden { at, total, hidden } => {
            write!(f, "{at} из {total} · скрыто {hidden}")
        }
        Phrase::SaveAnd { count, exit } => {
            let verb = if exit { "выйти" } else { "закрыть" };
            match count {
                1 => write!(f, "Сохранить и {verb}"),
                _ => write!(f, "Сохранить {count} и {verb}"),
            }
        }
        Phrase::SaveWithout { count, skipped } => write!(f, "Сохранить {count}, без {skipped}"),
        Phrase::SaveOf { count, total } => write!(f, "Сохранить {count} из {total}"),
        Phrase::ForAllTaken(left) => write!(f, "Для всех занятых ({left})"),
        Phrase::RescueFound(count) => write!(
            f,
            "Найдены несохранённые правки после сбоя: {count} {}",
            plural(count, forms(Counted::Files))
        ),
        Phrase::SettingsUnreadable(error) => write!(f, "настройки: {error}"),
        Phrase::NoColor(name) => write!(f, "нет цвета \"{name}\""),
        Phrase::BadColor(value) => write!(f, "цвет \"{value}\" не в виде #rrggbb"),
        Phrase::SettingsLine { line, problem } => write!(f, "настройки, строка {line}: {problem}"),
        Phrase::NoTheme(value) => write!(f, "нет темы \"{value}\""),
        Phrase::NoStyle(value) => write!(f, "нет стиля подсветки \"{value}\""),
        Phrase::BadScope(value) => write!(
            f,
            "область проверок - changed или project, а не \"{value}\""
        ),
        Phrase::BadFontSize(value) => write!(f, "размер шрифта \"{value}\" не число от 8 до 40"),
        Phrase::BadCodeSize(value) => {
            write!(f, "размер шрифта кода \"{value}\" не число от 8 до 40")
        }
        Phrase::BadGitlabHost(value) => write!(f, "узел GitLab \"{value}\" - не имя узла"),
        Phrase::NoSetting(key) => write!(f, "нет настройки \"{key}\""),
        Phrase::NoCheckSetting(key) => write!(f, "у проверки нет настройки \"{key}\""),
        Phrase::UnknownModule(name) => write!(f, "нет модуля языка \"{name}\""),
        Phrase::OnOff { what, value } => {
            write!(f, "{what} включается словом on или off, а не \"{value}\"")
        }
        Phrase::CheckCode(name) => write!(f, "Код проверки {name}"),
        Phrase::CodeSizeIs(size) => write!(f, "размер шрифта кода: {size}"),
        Phrase::SettingsNotWritten(error) => write!(f, "настройки не записаны: {error}"),
        Phrase::Seconds(spent) => write!(f, "{spent} с"),
        Phrase::ClaudeAsks(about) => write!(
            f,
            "Ctrl+Enter - да, Ctrl+Delete - нет: Claude просит разрешения на {about}"
        ),
        Phrase::PageOf { page, pages } => write!(f, "стр. {page} из {pages}"),
        Phrase::Selected { chars, lines } => match lines {
            1 => write!(f, "выделено: {chars}"),
            _ => write!(f, "выделено: {chars}, строк: {lines}"),
        },
        Phrase::ChangedOutside(path) => {
            write!(f, "{path} изменён на диске вне редактора: не записан")
        }
        Phrase::NotWrittenFiles { first, count } => {
            write!(f, "{first}; не записано файлов: {count}")
        }
        Phrase::NotRead { path, error } => write!(f, "{path}: не прочитан: {error}"),
        Phrase::CopyName { stem, ext, number } => match number {
            1 => write!(f, "{stem} копия{ext}"),
            _ => write!(f, "{stem} копия {number}{ext}"),
        },
        Phrase::Exists(name) => write!(f, "{name} уже есть в этой папке"),
        Phrase::NoRights(name) => write!(f, "{name}: нет прав"),
        Phrase::Clipped { cut, count } => {
            let what = if cut {
                "вырезано"
            } else {
                "скопировано"
            };
            match count {
                1 => write!(f, "{what} - Ctrl+V вставит в выбранную папку"),
                _ => write!(f, "{what}: {count} - Ctrl+V вставит в выбранную папку"),
            }
        }
        Phrase::NoLongerText(name) => write!(
            f,
            "{name}: файл на диске больше не текст, вкладка не обновлена"
        ),
        Phrase::BadName(name) => write!(f, "имя \"{name}\" не годится"),
        Phrase::UnsavedIn(name) => write!(
            f,
            "в \"{name}\" несохранённые правки: сначала сохраните или закройте вкладку"
        ),
        Phrase::Act { act, name } => write!(f, "{} {name}", text(act)),
        Phrase::ActCount { act, count } => write!(f, "{}: {count}", text(act)),
        Phrase::Done { back, what } => match back {
            true => write!(f, "отменено: {what}"),
            false => write!(f, "повторено: {what}"),
        },
        Phrase::NotDone { back, what, reason } => match back {
            true => write!(f, "не отменено: {what}: {reason}"),
            false => write!(f, "не повторено: {what}: {reason}"),
        },
        Phrase::NotInPlace(name) => write!(f, "{name} уже не на месте"),
        Phrase::PlaceTaken(name) => write!(f, "место {name} уже занято"),
        Phrase::Gone(name) => write!(f, "{name} уже нет"),
        Phrase::ChangedSince(name) => write!(f, "{name} изменён с тех пор"),
        Phrase::NotInTrash(name) => write!(f, "{name} в корзине уже нет"),
        Phrase::NotSaved { path, error } => write!(f, "не удалось сохранить {path}: {error}"),
        Phrase::NotRevision(base) => write!(
            f,
            "pepe: второй аргумент \"{base}\" - не ревизия git: нужен хеш коммита"
        ),
        Phrase::TrashFailed { path, reason } => write!(f, "корзина: {path}: {reason}"),
        Phrase::FolderDialogFailed(error) => write!(f, "диалог выбора папки: {error}"),
        Phrase::NotStarted { program, error } => {
            write!(f, "не удалось запустить \"{program}\": {error}")
        }
        Phrase::NoAnswerIn(seconds) => write!(f, "нет ответа за {seconds} с"),
        Phrase::NoProgram(program) => write!(f, "нет программы {program}"),
        Phrase::FileOverMb(megabytes) => write!(f, "файл больше {megabytes} МБ"),
        Phrase::ServerSays(reason) => write!(f, "языковой сервер: {reason}"),
        Phrase::CtrlBRestarts(failure) => write!(f, "{failure}: Ctrl+B запустит его заново"),
        Phrase::PhpServerNotInstalled(why) => write!(f, "языковой сервер PHP не установлен: {why}"),
        Phrase::ServerNotInstalled(why) => write!(f, "языковой сервер не установлен: {why}"),
        Phrase::RustAnalyzerNotInstalled(why) => write!(f, "rust-analyzer не установлен: {why}"),
        Phrase::WalkLimit(limit) => write!(
            f,
            "в проекте без git больше {limit} файлов: ищутся только первые"
        ),
        Phrase::OfFiles { found, files } => write!(
            f,
            "{found} из {files} {}",
            plural(files, ["файла", "файлов", "файлов"])
        ),
        Phrase::GitUser(name) => write!(f, "пользователь {name}"),
        Phrase::BranchIs(name) => write!(f, "ветка: {name}"),
        Phrase::Locals(count) => write!(f, "Локальные · {count}"),
        Phrase::BadBranchName(name) => write!(f, "\"{name}\" не годится как имя ветки"),
        Phrase::NotSwitched(error) => write!(f, "ветка не переключена: {error}"),
        Phrase::ChatRefusal(said) => write!(f, "[отказ] {said}"),
        Phrase::ChatHook { hook, code, said } => write!(f, "[хук {hook}, код {code}] {said}"),
        Phrase::ChatPermission(about) => write!(f, "[нужно разрешение] {about}"),
        Phrase::ChatError(cause) => write!(f, "[ошибка] {cause}"),
        Phrase::ServerNotAsked(why) => write!(f, "языковой сервер не спрошен: {why}"),
        Phrase::NoServerFor(language) => write!(f, "у языка {language} нет языкового сервера"),
        Phrase::Opening(url) => write!(f, "открываю {url}"),
        Phrase::OnlyInLibraries(hidden) => write!(f, "реализации только в библиотеках: {hidden}"),
        Phrase::Deprecated(text) => write!(f, "**Устарело.** {text}"),
        Phrase::NoGrammarFile(name) => {
            write!(f, "нет грамматики {name}; {}", text(Text::InstallGrammars))
        }
        Phrase::GrammarFailed { name, error } => write!(f, "грамматика {name}: {error}"),
        Phrase::GrammarAbi {
            name,
            abi,
            min,
            max,
        } => write!(
            f,
            "грамматика {name}: версия ABI {abi}, редактор читает {min}-{max}; {}",
            text(Text::InstallGrammars)
        ),
        Phrase::Package(name) => write!(f, "пакет: {name}"),
        Phrase::HighlightFailed { language, error } => write!(f, "подсветка {language}: {error}"),
        Phrase::NeedPackage { error, package } => write!(f, "{error} (пакет {package})"),
        Phrase::UnpackToFile(name) => write!(f, "Распаковать в файл {name}"),
        Phrase::UnpackToFolder(name) => write!(f, "Распаковать в папку {name}/"),
        Phrase::AfterUnpack(size) => write!(f, "{size} после распаковки"),
        Phrase::Unpacked(target) => write!(f, "распаковано: {target}"),
        Phrase::NotUnpacked(error) => write!(f, "не распаковано: {error}"),
        Phrase::PdfNotParsedBecause(error) => write!(f, "{}: {error:?}", text(Text::PdfNotParsed)),
        Phrase::PictureTooBig { width, height } => {
            write!(f, "картинка {width}x{height} слишком большая")
        }
        Phrase::UnexpectedColor(kind) => write!(f, "неожиданный вид цвета {kind:?}"),
        Phrase::PreviewTooBig(kilobytes) => {
            write!(f, "Файл больше {kilobytes} КБ: предпросмотр не строится.")
        }
        Phrase::SplitTo(width) => write!(f, "· двойной щелчок - {width}"),
        Phrase::ShownFirst(count) => write!(f, "показаны первые {count}"),
        Phrase::Branches(count) => write!(f, "веток: {count}"),
        Phrase::Clipboard(error) => write!(f, "буфер обмена: {error}"),
        Phrase::ReadFailed(path) => {
            write!(f, "{path}: файл не прочитан, чтение остановилось с ошибкой")
        }
        Phrase::SecondWindowFailed(status) => {
            write!(f, "второе окно завершилось с ошибкой: {status}")
        }
        Phrase::WindowNotOpened(error) => write!(f, "не удалось открыть окно: {error}"),
    }
}

/// Формы слова для 1, для 2-4 и для 5.
const fn forms(counted: Counted) -> [&'static str; 3] {
    match counted {
        Counted::Files => ["файл", "файла", "файлов"],
        Counted::Frames => ["кадр", "кадра", "кадров"],
        Counted::Pages => ["страница", "страницы", "страниц"],
        Counted::Phrases => ["фраза", "фразы", "фраз"],
        Counted::Methods => ["метод", "метода", "методов"],
        Counted::Properties => ["свойство", "свойства", "свойств"],
        Counted::Classes => ["класс", "класса", "классов"],
        Counted::Constants => ["константа", "константы", "констант"],
        Counted::Keywords => ["слово языка", "слова языка", "слов языка"],
        Counted::Variables => ["переменная", "переменные", "переменных"],
        Counted::Words => ["слово", "слова", "слов"],
    }
}
