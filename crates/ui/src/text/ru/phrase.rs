//! Фразы с подстановками и числом на русском.

use std::fmt::{self, Display, Formatter};

use super::text;
use crate::text::{CountNoun, LfsKind, Phrase, UiText, capitalized};
use pepe_core::PatternErrorKind;

/// Форма слова для числа `count`. В `forms` стоят формы для 1, для 2-4 и для 5: "метод", "метода",
/// "методов".
fn plural(count: usize, forms: [&'static str; 3]) -> &'static str {
    match (count % 10, count % 100) {
        (1, last_two) if last_two != 11 => forms[0],
        (2..=4, last_two) if !(12..=14).contains(&last_two) => forms[1],
        _ => forms[2],
    }
}

/// Месяц `month` в родительном падеже: "21 декабря".
fn month_name(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];

    NAMES
        .get(usize::from(month).wrapping_sub(1))
        .copied()
        .unwrap_or_default()
}

/// Просьба сохранить файлы сочетанием `save` (пустое - без него) до действия `before`.
fn save_first(f: &mut Formatter, save: &dyn Display, before: &str) -> fmt::Result {
    let shortcut = match save.to_string().as_str() {
        "" => String::new(),
        save => format!(" ({save})"),
    };

    write!(
        f,
        "есть несохранённые файлы: сохраните их{shortcut} {before}"
    )
}

pub(in crate::text) fn phrase(phrase: Phrase, f: &mut Formatter) -> fmt::Result {
    match phrase {
        Phrase::AndMore(count) => write!(f, "и ещё {count}"),
        Phrase::Version(version) => write!(f, "версия {version}"),
        Phrase::OfTotal { at, total } => write!(f, "{at} из {total}"),
        Phrase::MatchesInFiles {
            matches,
            has_more,
            files,
        } => write!(
            f,
            "{matches}{} {} в {files} {}",
            if has_more { "+" } else { "" },
            plural(matches, ["совпадение", "совпадения", "совпадений"]),
            plural(files, ["файле", "файлах", "файлах"])
        ),
        Phrase::InsideDirectory(path) => write!(f, "В {path}/"),
        Phrase::SearchScope { directory, mask } => {
            if let Some((path, is_nested)) = directory {
                let path = if path.is_empty() { "корне" } else { path };
                let nested = if is_nested {
                    ""
                } else {
                    " без вложенных"
                };
                write!(f, "в {path}{nested}")?;
            }
            let separator = if directory.is_some() && !mask.is_empty() {
                ", "
            } else {
                ""
            };

            write!(f, "{separator}{mask}")
        }
        Phrase::DirectoryWithNested(path) => write!(f, "{path}, с вложенными"),
        Phrase::Page(page) => write!(f, "стр. {page}"),
        Phrase::FoldedLines(hidden_count) => write!(
            f,
            "… {hidden_count} {}",
            plural(hidden_count, ["строка", "строки", "строк"])
        ),
        Phrase::Count(noun, count) => write!(f, "{count} {}", plural(count, forms(noun))),
        Phrase::OfTotalHidden {
            at,
            total,
            hidden_count,
        } => {
            write!(f, "{at} из {total} · скрыто {hidden_count}")
        }
        Phrase::Untitled(number) => write!(f, "Без имени {number}"),
        Phrase::SaveUntitledQuestion(name) => write!(f, "Сохранить \"{name}\"?"),
        Phrase::UntitledWillBeLost { lines } => write!(
            f,
            "В вкладке {}, файла на диске нет: без записи текст пропадёт",
            Phrase::LineCount(lines)
        ),
        Phrase::EditCount(count) => {
            write!(
                f,
                "{count} {}",
                plural(count, ["правка", "правки", "правок"])
            )
        }
        Phrase::LineCount(count) => {
            write!(
                f,
                "{count} {}",
                plural(count, ["строка", "строки", "строк"])
            )
        }
        Phrase::SavedTo(path) => write!(f, "Сохранено · {path}"),
        Phrase::NoSaveDialog(error) => write!(f, "системное окно сохранения не открылось, {error}"),
        Phrase::NoFileDialog(error) => write!(f, "системное окно выбора не открылось, {error}"),
        Phrase::NeedsService { service, error } => write!(f, "нужен {service}: {error}"),
        Phrase::ClipboardNeeds(system) => write!(f, "буфер обмена работает только под {system}"),
        Phrase::TargetIsEdited(path) => write!(
            f,
            "{path} открыт с несохранёнными правками: сначала сохраните или закройте его"
        ),
        Phrase::SaveFilesAnd { count, exit } => {
            let verb = if exit { "выйти" } else { "закрыть" };
            write!(f, "Сохранить {count} и {verb}")
        }
        Phrase::Formatted { source, lines: 0 } => {
            write!(f, "Отформатировано: {source} · изменений нет")
        }
        Phrase::Formatted { source, lines } => write!(
            f,
            "Отформатировано: {source} · {}",
            Phrase::FormatLines(lines)
        ),
        Phrase::NotFormatted(source) => write!(f, "Не отформатировано: {source}"),
        Phrase::SavedNotFormatted(reason) => {
            write!(f, "Сохранено, не отформатировано: {reason}")
        }
        Phrase::NothingFormats(what) => write!(f, "Нечем форматировать {what}"),
        Phrase::SetUpFormatting(language) => write!(f, "Настроить форматирование {language}"),
        Phrase::ToLine(line) => write!(f, "К строке {line}"),
        Phrase::ErrorAtLine { line, error } => write!(f, "строка {line}: {error}"),
        Phrase::ServerIsOff(name) => write!(f, "языковой сервер {name} выключен"),
        Phrase::FormatLines(count) => {
            write!(
                f,
                "{count} {}",
                plural(count, ["строка", "строки", "строк"])
            )
        }
        Phrase::WholeFile(source) => write!(f, "весь файл: {source} не форматирует часть"),
        Phrase::FormatBy(source) => write!(f, "формат: {source}"),
        Phrase::SaveAnd { count, exit } => {
            let verb = if exit { "выйти" } else { "закрыть" };
            match count {
                1 => write!(f, "Сохранить и {verb}"),
                _ => write!(f, "Сохранить {count} и {verb}"),
            }
        }
        Phrase::SaveWithout {
            count,
            skipped_note,
        } => write!(f, "Сохранить {count}, без {skipped_note}"),
        Phrase::SaveOf { count, total } => write!(f, "Сохранить {count} из {total}"),
        Phrase::ForAllTaken(left) => write!(f, "Для всех занятых ({left})"),
        Phrase::RescueFound(count) => write!(
            f,
            "Найдены несохранённые правки после сбоя: {count} {}",
            plural(count, forms(CountNoun::Files))
        ),
        Phrase::LinkRefused(link) => {
            write!(
                f,
                "{link}: открываются только ссылки на сайты, почту и файлы рядом"
            )
        }
        Phrase::ChangedLinesUnknown(path) => {
            write!(f, "{path}: изменённые строки не получены, git не ответил")
        }
        Phrase::ReplaceTruncated(done) => {
            write!(
                f,
                "{done}; файлов в проекте слишком много, просмотрены только первые"
            )
        }
        Phrase::RescueNotText(path) => write!(
            f,
            "{path}: файл больше не текстовый, несохранённые правки остались в аварийной копии"
        ),
        Phrase::RescueUnreadable(paths) => {
            write!(f, "несохранённые правки после сбоя не прочитались: {paths}")
        }
        Phrase::FileSpoiled {
            error,
            old_text,
            new_text,
        } => write!(
            f,
            "{error}; файл испорчен, прежний текст - в {old_text}, новый - в {new_text}"
        ),
        Phrase::SettingsUnreadable(error) => write!(f, "настройки: {error}"),
        Phrase::NoColor(name) => write!(f, "нет цвета \"{name}\""),
        Phrase::BadColor(value) => write!(f, "цвет \"{value}\" не в виде #rrggbb"),
        Phrase::SettingsLine { line, problem } => write!(f, "настройки, строка {line}: {problem}"),
        Phrase::ProjectSettingsLine { line, problem } => {
            write!(f, "настройки проекта, строка {line}: {problem}")
        }
        Phrase::NoProjectSetting(key) => write!(f, "у проекта нет настройки \"{key}\""),
        Phrase::NoSuchLanguage(name) => write!(f, "нет языка \"{name}\""),
        Phrase::ReversedPatternRange(start, end) => {
            write!(f, "отрезок {start}-{end} записан наоборот")
        }
        Phrase::RuleSkipped(problem) => {
            write!(f, "{} - правило пропускается", capitalized(problem))
        }
        Phrase::EarlierRule(pattern) => {
            write!(
                f,
                "Файл раньше подходит под правило {pattern}: действует оно"
            )
        }
        Phrase::LanguageListNote {
            accept,
            close,
            below,
        } => {
            write!(f, "{accept} - выбрать, {close} - закрыть")?;
            match below {
                0 => Ok(()),
                below => write!(f, " · ещё {below} ниже"),
            }
        }
        Phrase::OnlyThisFile(name) => write!(f, "Только этот файл: {name}"),
        Phrase::AlwaysOpen(pattern) => write!(f, "Всегда открывать {pattern} как…"),
        Phrase::NoTheme(value) => write!(f, "нет темы \"{value}\""),
        Phrase::NoStyle(value) => write!(f, "нет стиля подсветки \"{value}\""),
        Phrase::NoLanguage(value) => {
            write!(f, "язык интерфейса - system, ru или en, а не \"{value}\"")
        }
        Phrase::BadScope(value) => write!(
            f,
            "область проверок - changed или project, а не \"{value}\""
        ),
        Phrase::BadFontSize(value) => write!(f, "размер шрифта \"{value}\" не число от 8 до 40"),
        Phrase::BadCodeSize(value) => {
            write!(f, "размер шрифта кода \"{value}\" не число от 8 до 40")
        }
        Phrase::BadIndent(value) => {
            write!(f, "отступ \"{value}\" - не auto, tab или число от 1 до 16")
        }
        Phrase::BadTabWidth(value) => {
            write!(f, "ширина таба \"{value}\" не число от 1 до 16")
        }
        Phrase::BadGitlabHost(value) => write!(f, "узел GitLab \"{value}\" - не имя узла"),
        Phrase::NoSetting(key) => write!(f, "нет настройки \"{key}\""),
        Phrase::NoCheckSetting(key) => write!(f, "у проверки нет настройки \"{key}\""),
        Phrase::UnknownModule(name) => write!(f, "нет модуля языка \"{name}\""),
        Phrase::NoAct(id) => write!(f, "нет действия \"{id}\""),
        Phrase::BadShortcut(piece) => write!(
            f,
            "сочетание \"{piece}\" не распознано: знаки - именами, буквы - латиницей"
        ),
        Phrase::FixedAct(name) => write!(f, "действие \"{name}\" неизменяемо"),
        Phrase::LockedShortcut { shortcut, context } => {
            write!(f, "{shortcut} {context} неизменяемо")
        }
        Phrase::TypingShortcut { shortcut, context } => write!(
            f,
            "{shortcut} набирает текст {context}: нужен Ctrl, Alt или Super"
        ),
        Phrase::ShortcutCollision {
            shortcut,
            context,
            first,
            second,
        } => write!(
            f,
            "{shortcut} у двух действий {context}: \"{first}\" и \"{second}\", работает \"{first}\""
        ),
        Phrase::OnOff { subject, value } => {
            write!(
                f,
                "{subject} включается словом on или off, а не \"{value}\""
            )
        }
        Phrase::CheckCode(name) => write!(f, "Код проверки {name}"),
        Phrase::Missing(count) => write!(f, "Не хватает для работы: {count}"),
        Phrase::NeedFor { purpose, subject } => write!(f, "Для {purpose} нужен {subject}"),
        Phrase::GrammarOf(name) => write!(f, "файл грамматики {name}"),
        Phrase::SystemPackage(package) => write!(f, "пакет {package}"),
        Phrase::ForArchives(extension) => write!(f, "архивов {extension}"),
        Phrase::ForServer(title) => write!(f, "подсказок {title}"),
        Phrase::ForHighlight(title) => write!(f, "подсветки {title}"),
        Phrase::NotInstalledBecause(error) => write!(f, "не установлено: {error}"),
        Phrase::KeyringNeeds { program, install } => {
            write!(f, "Связке ключей нужна {program}: {install}")
        }
        Phrase::PackageNotInstalled { package, error } => match error.to_string().is_empty() {
            true => write!(f, "Не удалось установить {package}"),
            false => write!(f, "Не удалось установить {package}: {error}"),
        },
        Phrase::ServerFor(language) => write!(f, "языковой сервер {language}"),
        Phrase::HighlightFor(language) => write!(f, "подсветка {language}"),
        Phrase::CopiedText(text) => write!(f, "скопировано: {text}"),
        Phrase::CodeSizeIs(size) => write!(f, "размер шрифта кода: {size}"),
        Phrase::NotWatched(error) => write!(
            f,
            "нет слежки за директорией: {error}; изменения на диске видны при возврате в окно"
        ),
        Phrase::SettingsNotWritten(error) => write!(f, "настройки не записаны: {error}"),
        Phrase::CheckNotRun { check, reason } => write!(
            f,
            "проверка \"{check}\" не выполнена, прежние замечания оставлены: {reason}"
        ),
        Phrase::ExitCode(code) => write!(f, "код выхода {code}"),
        Phrase::Seconds(seconds) => write!(f, "{seconds} с"),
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
        Phrase::PatternError { at, problem } => {
            write!(f, "знак {}: ", at + 1)?;
            match problem {
                PatternErrorKind::Unclosed(bracket) => write!(f, "не закрыта {bracket}"),
                PatternErrorKind::Unopened => write!(f, "лишняя )"),
                PatternErrorKind::NothingToRepeat => write!(f, "повтор без знака"),
                PatternErrorKind::Escape => write!(f, "неизвестное после \\"),
                PatternErrorKind::Other => write!(f, "ошибка в выражении"),
            }
        }
        Phrase::Replaced { count, files } => write!(
            f,
            "заменено {count} в {files} {}",
            plural(files, ["файле", "файлах", "файлах"])
        ),
        Phrase::Renamed { files, undo } => {
            write!(f, "Переименовано в {}", in_files(files))?;
            match undo {
                "" => Ok(()),
                undo => write!(f, " · {undo} отменит везде"),
            }
        }
        Phrase::RenameUndone(files) => {
            write!(f, "Переименование отменено в {}", in_files(files))
        }
        Phrase::RenameRedone(files) => {
            write!(f, "Переименование возвращено в {}", in_files(files))
        }
        Phrase::RenameChecked { count, files } => {
            write!(f, "отмечено {} в {}", places(count), in_files(files))
        }
        Phrase::PlacesInGroup {
            checked,
            count,
            files,
        } => {
            match checked == count {
                true => write!(f, "{}", places(count))?,
                false => write!(f, "{checked} из {count}")?,
            }

            write!(
                f,
                " · {files} {}",
                plural(files, ["файл", "файла", "файлов"])
            )
        }
        Phrase::PlacesElsewhere { count, files } => write!(
            f,
            "ещё {} в {} - откроется предпросмотр",
            places(count),
            in_files(files)
        ),
        Phrase::PlacesInThisFile(count) => write!(f, "ещё {} в этом файле", places(count)),
        Phrase::AtLine(line) => write!(f, "строка {line}"),
        Phrase::NextPlace(key) => write!(f, "{key} - следующее место"),
        Phrase::NamesEdited { path, count } => {
            write!(f, "{path}: имя с тех пор изменено, {}", places(count))
        }
        Phrase::NotRenamed(reason) => write!(f, "символ не переименован: {reason}"),
        Phrase::NotReplaced { done, failed } => write!(f, "{done}; не записано: {failed}"),
        Phrase::NotRead { path, error } => write!(f, "{path}: не прочитан: {error}"),
        Phrase::CopyName(1) => write!(f, " копия"),
        Phrase::CopyName(number) => write!(f, " копия {number}"),
        Phrase::Exists(name) => write!(f, "{name} уже есть в этой директории"),
        Phrase::NoRights(name) => write!(f, "{name}: нет прав"),
        Phrase::Clipped {
            is_cut,
            count,
            paste,
        } => {
            let verb = if is_cut {
                "вырезано"
            } else {
                "скопировано"
            };
            match count {
                1 => write!(f, "{verb}")?,
                _ => write!(f, "{verb}: {count}")?,
            }
            match paste.to_string().as_str() {
                "" => Ok(()),
                paste => write!(f, " - {paste} вставит в выбранную директорию"),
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
        Phrase::Done { is_undo, operation } => match is_undo {
            true => write!(f, "отменено: {operation}"),
            false => write!(f, "повторено: {operation}"),
        },
        Phrase::NotDone {
            is_undo,
            operation,
            reason,
        } => match is_undo {
            true => write!(f, "не отменено: {operation}: {reason}"),
            false => write!(f, "не повторено: {operation}: {reason}"),
        },
        Phrase::NotInPlace(name) => write!(f, "{name} уже не на месте"),
        Phrase::PlaceTaken(name) => write!(f, "место {name} уже занято"),
        Phrase::Gone(name) => write!(f, "{name} уже нет"),
        Phrase::ChangedSince(name) => write!(f, "{name} изменён с тех пор"),
        Phrase::NotInTrash(name) => write!(f, "{name} в корзине уже нет"),
        Phrase::SourceRemains { name, error } => write!(
            f,
            "{name}: копия полная, но прежнее место очищено не до конца: {error}"
        ),
        Phrase::NotCopied { name, reason } => write!(f, "{name}: {reason}"),
        Phrase::CheckCopyFailed { name, error } => {
            write!(f, "{name}: копия для проверки не записана: {error}")
        }
        Phrase::LostCommits { commit, worktree } => write!(
            f,
            "в просмотре есть коммиты, которых нет ни в одной ветке; сохранить их веткой: git -C \
             {worktree} branch <имя> {commit}"
        ),
        Phrase::EditedReview { worktree } => write!(
            f,
            "в копии просмотра есть незакоммиченные правки; отложить их: git -C {worktree} stash -u"
        ),
        Phrase::NotSaved { path, error } => write!(f, "не удалось сохранить {path}: {error}"),
        Phrase::Capitalized(text) => {
            let mut chars = text.chars();
            if let Some(first) = chars.next() {
                write!(f, "{}", first.to_uppercase())?;
            }

            f.write_str(chars.as_str())
        }
        Phrase::VersionIsOut(number) => write!(f, "Вышла версия {number}"),
        Phrase::YouHaveVersion(number) => write!(f, "У вас {number}"),
        Phrase::DownloadOf(number) => write!(f, "Загрузка {number}"),
        Phrase::InstallationOf(number) => write!(f, "Установка {number}"),
        Phrase::VersionInstalled(number) => write!(f, "Версия {number} установлена"),
        Phrase::MegabytesOf { done, total } => write!(f, "{done} из {total} МБ"),
        Phrase::OldVersionWorks { reason, version } => {
            write!(f, "{reason}. Работает прежняя версия, {version}.")
        }
        Phrase::More(count) => write!(f, "Ещё {count}"),
        Phrase::VersionOf(number, (year, month, day)) => {
            write!(f, "Версия {number} от {day} {} {year}", month_name(month))
        }
        Phrase::VersionOfCommit(number, commit) => write!(f, "Версия {number}, коммит {commit}"),
        Phrase::Date { year, month, day } => write!(f, "{day:02}.{month:02}.{year}"),
        Phrase::CheckedToday(hour, minute) => {
            write!(
                f,
                "{}. Проверено сегодня в {hour}:{minute:02}",
                text(UiText::LatestVersion)
            )
        }
        Phrase::CheckedOn {
            month,
            day,
            hour,
            minute,
        } => write!(
            f,
            "{}. Проверено {day} {} в {hour}:{minute:02}",
            text(UiText::LatestVersion),
            month_name(month)
        ),
        Phrase::CheckFailed(reason) => write!(f, "Не удалось проверить: {reason}"),
        Phrase::UpdateFailedBecause(reason) => {
            write!(f, "{}: {reason}", text(UiText::UpdateFailed))
        }
        Phrase::NoConnectionTo(host) => write!(f, "нет связи с {host}"),
        Phrase::VersionsNotWritable(error) => {
            write!(f, "директория версий закрыта для записи: {error}")
        }
        Phrase::VersionDoesNotStart(error) => {
            write!(f, "новая версия не запустилась на этой системе: {error}")
        }
        Phrase::UnknownFlag(flag) => {
            write!(
                f,
                "pepe: незнакомый ключ {flag}, список ключей: pepe --help"
            )
        }
        Phrase::TrashFailed { path, reason } => write!(f, "корзина: {path}: {reason}"),
        Phrase::NotStarted { program, error } => {
            write!(f, "не удалось запустить \"{program}\": {error}")
        }
        Phrase::GitSettingRefused(setting) => write!(
            f,
            "настройка репозитория запускает программу, и отключить её нельзя: {setting}"
        ),
        Phrase::ExitUnknown { program, error } => {
            write!(f, "неизвестно, чем кончилась \"{program}\": {error}")
        }
        Phrase::NoAnswerIn(seconds) => write!(f, "нет ответа за {seconds} с"),
        Phrase::NoProgram(program) => write!(f, "нет программы {program}"),
        Phrase::FileOverMb(megabytes) => write!(f, "файл больше {megabytes} МБ"),
        Phrase::ServerSays(reason) => write!(f, "языковой сервер: {reason}"),
        Phrase::ServerRestartsBy { failure, key } => match key.to_string().as_str() {
            "" => write!(f, "{failure}: переход к определению запустит его заново"),
            key => write!(f, "{failure}: {key} запустит его заново"),
        },
        Phrase::OpenBy(key) => match key.to_string().as_str() {
            "" => write!(f, "открыть"),
            key => write!(f, "{key} - открыть"),
        },
        Phrase::RowNotButton { enter, tab } => {
            write!(f, "{enter} не нажимает кнопку: {tab} - к кнопке")
        }
        Phrase::CodeSizeNote { wheel, reset } => {
            write!(f, "Только текст в редакторе · {wheel}колесо")?;
            match reset.to_string().as_str() {
                "" => Ok(()),
                reset => write!(f, ", {reset} - как у интерфейса"),
            }
        }
        Phrase::BuiltInFont(name) => write!(f, "{name} (встроенный)"),
        Phrase::CodeFontMissing(name) => {
            write!(f, "{name} - не найден, используется встроенный")
        }
        Phrase::FontListNote { accept, close } => write!(
            f,
            "{accept} - выбрать, {close} - закрыть · шрифт интерфейса не меняется"
        ),
        Phrase::WrapNote(key) => {
            write!(
                f,
                "Длинные строки - по ширине панели во вкладках по умолчанию"
            )?;
            match key.to_string().as_str() {
                "" => Ok(()),
                key => write!(f, " · у вкладки {key}"),
            }
        }
        Phrase::ServerGives {
            definition,
            implementation,
            usages,
        } => {
            let in_brackets = |key: &dyn std::fmt::Display| match key.to_string() {
                key if key.is_empty() => key,
                key => format!(" ({key})"),
            };
            write!(
                f,
                "Сервер даёт переход к определению{}, к реализации{} и использования{}.",
                in_brackets(definition),
                in_brackets(implementation),
                in_brackets(usages)
            )
        }
        Phrase::NothingToPaste { copy, cut_shortcut } => {
            match (copy.to_string(), cut_shortcut.to_string()) {
                (copy, cut) if copy.is_empty() || cut.is_empty() => {
                    write!(
                        f,
                        "вставлять нечего: сначала скопируйте или вырежьте файлы в дереве"
                    )
                }
                (copy, cut) => write!(f, "вставлять нечего: сначала {copy} или {cut} в дереве"),
            }
        }
        Phrase::SaveBeforeBranch(save) => save_first(f, save, "перед сменой ветки"),
        Phrase::SaveBeforeProject(save) => save_first(f, save, "перед сменой проекта"),
        Phrase::ServerNotInstalled { name, reason } => {
            write!(f, "языковой сервер {name} не установлен: {reason}")
        }
        Phrase::ServerNeeds(program) => {
            write!(f, "для установки языкового сервера нужен {program}")
        }
        Phrase::DownloadFailed(reason) => write!(f, "архив не скачан: {reason}"),
        Phrase::BadServerFolder(path) => {
            write!(f, "директория сервера вне директории серверов: {path}")
        }
        Phrase::InstallProgram(program) => write!(f, "установите {program}"),
        Phrase::BadServerInstall(value) => write!(
            f,
            "способ установки сервера \"{value}\" - не download адрес sha256 версия, npm пакет@версия, cargo крейт@версия, rustup компонент или package пакет"
        ),
        Phrase::ServerPackageNeedsVersion(package) => write!(
            f,
            "у пакета сервера \"{package}\" нет точной версии: нужно имя@версия, например taplo-cli@0.10.0"
        ),
        Phrase::WalkLimit(limit) => write!(
            f,
            "в проекте без git больше {limit} файлов: ищутся только первые"
        ),
        Phrase::OfFiles { found_count, files } => write!(
            f,
            "{found_count} из {files} {}",
            plural(files, ["файла", "файлов", "файлов"])
        ),
        Phrase::Symbols(count) => write!(
            f,
            "{count} {}",
            plural(count, ["символ", "символа", "символов"])
        ),
        Phrase::BranchIs(name) => write!(f, "ветка: {name}"),
        Phrase::Locals(count) => write!(f, "Локальные · {count}"),
        Phrase::BadBranchName(name) => write!(f, "\"{name}\" не годится как имя ветки"),
        Phrase::WatchStopped(error) => write!(
            f,
            "слежка за диском остановлена: {error}; изменения на диске видны при возврате в окно"
        ),
        Phrase::InstallMayGoOn(error) => {
            write!(f, "{error}; установка могла продолжиться без редактора")
        }
        Phrase::NoTrashUndo(name) => {
            write!(f, "{name} в корзине, но отмена вернуть его не сможет")
        }
        Phrase::FileTooLargeForServer(megabytes) => write!(f, "файл больше {megabytes} МБ"),
        Phrase::ServerNotAsked(reason) => write!(f, "языковой сервер не спрошен: {reason}"),
        Phrase::NoServerFor(language) => write!(f, "у языка {language} нет языкового сервера"),
        Phrase::Opening(url) => write!(f, "открытие {url}"),
        Phrase::OnlyInLibraries(hidden_count) => {
            write!(f, "реализации только в библиотеках: {hidden_count}")
        }
        Phrase::Overrides { owner, method } => write!(f, "Переопределяет {owner}::{method}"),
        Phrase::Implements { owner, method } => write!(f, "Реализует {owner}::{method}"),
        Phrase::OverriddenIn(classes) => write!(
            f,
            "Переопределён в {classes} {}",
            plural(classes, ["классе", "классах", "классах"])
        ),
        Phrase::Overload { number, total } => write!(f, "{number} из {total}"),
        Phrase::ChangedActs(count) => write!(f, "Изменённые · {count}"),
        Phrase::KeyErrors(count) => write!(f, "Ошибки · {count}"),
        Phrase::NothingOn(shortcut) => write!(f, "На {shortcut} ничего нет"),
        Phrase::ShortcutTakenBy(act) => write!(f, "Уже у \"{act}\""),
        Phrase::WorksHere { context, act } => {
            write!(f, "{context} работает это, в остальных местах - \"{act}\"")
        }
        Phrase::WorksThere { context, act } => {
            write!(f, "{context} работает \"{act}\", в остальных местах - это")
        }
        Phrase::OverlappedBy { context, act } => write!(f, "{context} перекрыто: \"{act}\""),
        Phrase::TakenBy(act) => write!(f, "занято: \"{act}\""),
        Phrase::NeighborHas { context, act } => write!(f, "{context}: \"{act}\""),
        Phrase::TakenFrom { shortcut, act } => write!(f, "{shortcut} снято с \"{act}\""),
        Phrase::ChangedCount(count) => write!(f, "Изменено: {count}"),
        Phrase::Deprecated(text) => write!(f, "**Устарело.** {text}"),
        Phrase::NoGrammarFile(name) => {
            write!(
                f,
                "нет грамматики {name}; {}",
                text(UiText::InstallGrammars)
            )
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
            text(UiText::InstallGrammars)
        ),
        Phrase::Package(name) => write!(f, "пакет: {name}"),
        Phrase::HighlightFailed { language, error } => write!(f, "подсветка {language}: {error}"),
        Phrase::NeedPackage { error, package } => write!(f, "{error} (пакет {package})"),
        Phrase::UnpackToFile(name) => write!(f, "Распаковать в файл {name}"),
        Phrase::UnpackToFolder(name) => write!(f, "Распаковать в директорию {name}/"),
        Phrase::AfterUnpack(size) => write!(f, "{size} после распаковки"),
        Phrase::Unpacked(target) => write!(f, "распаковано: {target}"),
        Phrase::UnpackedPartly {
            target,
            skipped_count,
        } => write!(
            f,
            "распаковано: {target}; пропущено записей с путями вне директории: {skipped_count}"
        ),
        Phrase::NotUnpacked(error) => write!(f, "не распаковано: {error}"),
        Phrase::ArchiveOver(limit) => {
            write!(f, "после распаковки больше {limit}: похоже на архив-бомбу")
        }
        Phrase::ArchiveFiles(count) => write!(f, "в архиве больше {count} файлов"),
        Phrase::OutputOverMb { program, megabytes } => {
            write!(f, "{program}: вывод больше {megabytes} МБ")
        }
        Phrase::PictureTooBig { width, height } => {
            write!(f, "картинка {width}x{height} слишком большая")
        }
        Phrase::PreviewTooBig(kilobytes) => {
            write!(f, "Файл больше {kilobytes} КБ: предпросмотр не строится.")
        }
        Phrase::SplitTo(width) => write!(f, "· двойной щелчок - {width}"),
        Phrase::ShownFirst(count) => write!(f, "показаны первые {count}"),
        Phrase::Clipboard(error) => write!(f, "буфер обмена: {error}"),
        Phrase::ReadFailed(path) => {
            write!(f, "{path}: файл не прочитан, чтение остановилось с ошибкой")
        }
        Phrase::SecondWindowFailed(status) => {
            write!(f, "второе окно завершилось с ошибкой: {status}")
        }
        Phrase::WindowNotOpened(error) => write!(f, "не удалось открыть окно: {error}"),
        Phrase::Unencodable(path, sign) => {
            write!(
                f,
                "{path}: знака \"{sign}\" нет в кодировке файла: не записан"
            )
        }
        Phrase::NotInEncoding { sign, encoding } => {
            write!(f, "Знака \"{sign}\" нет в {encoding}")
        }
        Phrase::RereadIn(encoding) => write!(f, "Перечитать в {encoding}?"),
        Phrase::NotReadIn { path, encoding } => write!(f, "{path} не читается в {encoding}"),
        Phrase::PushTo { branch, upstream } => write!(f, "{branch} → {upstream}"),
        Phrase::PushNew { branch, remote } => {
            write!(f, "{branch} - новая ветка на {}", server(remote, "сервере"))
        }
        Phrase::PushToRemote(remote) => write!(f, "Отправить в {remote}"),
        Phrase::UpdateFrom(remote) => write!(f, "Обновить ветку из {remote}"),
        Phrase::FetchFrom(remote) => write!(f, "Получить из {remote}"),
        Phrase::Fetched(remote) => write!(f, "ветки с {} получены", server(remote, "сервера")),
        Phrase::BranchNotOnServer(remote) => {
            write!(f, "этой ветки на {} нет", server(remote, "сервере"))
        }
        Phrase::BranchNotFetched(remote) => write!(
            f,
            "Ветка ещё не получена с сервера: сначала \"Получить из {remote}\""
        ),
        Phrase::Pushed { branch, count } => write!(
            f,
            "{branch}: {} {count} {}",
            plural(count, ["отправлен", "отправлено", "отправлено"]),
            plural(count, forms(CountNoun::Commits))
        ),
        Phrase::Updated { branch, count } => write!(
            f,
            "{branch}: {} {count} {}",
            plural(count, ["забран", "забрано", "забрано"]),
            plural(count, forms(CountNoun::Commits))
        ),
        Phrase::UnfinishedUpdate {
            branch,
            written,
            total,
        } => write!(
            f,
            "Git остановился, не дописав файлы: новых уже {written} из {total}, а ветка {branch} - на \
             прежнем коммите."
        ),
        Phrase::UpdateCanBeFinished { untouched } => {
            f.write_str("Остальные файлы будут записаны, и ветка перейдёт на новый коммит.")?;
            match untouched {
                0 => Ok(()),
                count => write!(
                    f,
                    " Правки в {} {} останутся.",
                    count,
                    plural(count, ["другом файле", "других файлах", "других файлах"])
                ),
            }
        }
        Phrase::UpdateHasEdits(count) => write!(
            f,
            "Довести обновление до конца нельзя: в {count} {} не прежняя и не новая версия. \
             Откатите правки в них или перенесите в другое место и повторите действие.",
            plural(count, ["файле", "файлах", "файлах"])
        ),
        Phrase::Diverged { ahead, behind } => write!(
            f,
            "{} {ahead} {}, на сервере новых - {behind}",
            plural(ahead, ["Не отправлен", "Не отправлено", "Не отправлено"]),
            plural(ahead, forms(CountNoun::Commits))
        ),
        Phrase::MergeStopped(value) => write!(
            f,
            "Слияние остановлено: конфликт в {value} {}",
            plural(value, ["файле", "файлах", "файлах"])
        ),
        Phrase::MoreCommits(value) => write!(
            f,
            "ещё {value} {}",
            plural(value, forms(CountNoun::Commits))
        ),
        Phrase::CommitFiles(value) => write!(
            f,
            "Закоммитить {value} {}",
            plural(value, forms(CountNoun::Files))
        ),
        Phrase::Committed(value) => write!(f, "коммит создан: {value}"),
        Phrase::Lasted(value) => {
            write!(f, "{} с", format!("{value:.1}").replace('.', ","))
        }
        Phrase::IndexRefused(value) => write!(f, "индекс не изменён: {value}"),
        Phrase::NotReverted(value) => write!(f, "файл не откачен: {value}"),
        Phrase::MergeInto(value) => write!(f, "Слить {value} в текущую"),
        Phrase::NewBranchFrom(value) => write!(f, "Новая ветка от {value}…"),
        Phrase::SwitchTitle(value) => write!(f, "Переключиться на {value}?"),
        Phrase::UncommittedFiles(value) => write!(
            f,
            "{value} {}",
            plural(
                value,
                [
                    "незакоммиченный файл",
                    "незакоммиченных файла",
                    "незакоммиченных файлов"
                ]
            )
        ),
        Phrase::EditsStay(value) => write!(
            f,
            "{value} {} в рабочей копии",
            plural(
                value,
                [
                    "незакоммиченный файл останется",
                    "незакоммиченных файла останутся",
                    "незакоммиченных файлов останутся"
                ]
            )
        ),
        Phrase::ShownBranches { shown_count, total } => write!(f, "{shown_count} из {total}"),
        Phrase::MoreBranches(value) => write!(f, "ещё {value} - фильтр по имени"),
        Phrase::BranchWithEdits(value) => write!(f, "ветка: {value}, её правки вернулись"),
        Phrase::BranchDeleted { name, hash } => {
            write!(f, "ветка {name} удалена, её последний коммит - {hash}")
        }
        Phrase::OnlyHere { name, count } => write!(
            f,
            "{count} {}: {name}",
            plural(
                count,
                [
                    "коммит есть только на ней и пропадёт",
                    "коммита есть только на ней и пропадут",
                    "коммитов есть только на ней и пропадут"
                ]
            )
        ),
        Phrase::ChangeNumber { number, count } => write!(f, "Изменение {number} из {count}"),
        Phrase::ChangeExtent {
            first,
            last,
            old,
            new,
        } => change_extent(f, (first, last), (old, new)),
        Phrase::UnchangedLines(count) => write!(
            f,
            "{count} {} без изменений",
            plural(count, ["строка", "строки", "строк"])
        ),
        Phrase::SolvedOf {
            solved_count,
            total,
        } => write!(f, "{solved_count} из {total} решено"),
        Phrase::ConflictOf { number, count } => write!(f, "Конфликт {number} / {count}"),
        Phrase::ConflictsLeft { conflicts, files } => write!(
            f,
            "{conflicts} {} в {files} {}",
            plural(conflicts, ["конфликт", "конфликта", "конфликтов"]),
            plural(files, ["файле", "файлах", "файлах"])
        ),
        Phrase::ConflictsInFile { conflicts } => write!(
            f,
            "{} {conflicts} {} в этом файле",
            plural(conflicts, ["остался", "осталось", "осталось"]),
            plural(conflicts, ["конфликт", "конфликта", "конфликтов"])
        ),
        Phrase::PointMade { days } => write!(
            f,
            "Точка поставлена: к ней можно вернуться в течение {days} {}",
            plural(days, ["дня", "дней", "дней"])
        ),
        Phrase::PointFailed(value) => write!(f, "точка не поставлена: {value}"),
        Phrase::SincePoint(value) => write!(f, "С точки {value}"),
        Phrase::BeforeFileRevert(value) => write!(f, "перед откатом файла {value}"),
        Phrase::RevertAllNote { files, time } => write!(
            f,
            "{files} {}, как {time}, а новые с тех пор уйдут в корзину. Перед откатом ставится точка: к ней можно вернуться.",
            plural(
                files,
                [
                    "файл снова будет таким",
                    "файла снова будут такими",
                    "файлов снова будут такими"
                ]
            )
        ),
        Phrase::LineHistory(value) => write!(f, "История строки {value}"),
        Phrase::LinesHistory { first, last } => write!(f, "История строк {first}-{last}"),
        Phrase::HistoryOf(value) => write!(f, "{value} · с учётом переименований"),
        Phrase::PickStopped(value) => write!(
            f,
            "Перенос остановлен: конфликт в {value} {}",
            plural(value, ["файле", "файлах", "файлах"])
        ),
        Phrase::RevertStopped(value) => write!(
            f,
            "Отмена остановлена: конфликт в {value} {}",
            plural(value, ["файле", "файлах", "файлах"])
        ),
        Phrase::CommitCount(value) => {
            write!(f, "{value} {}", plural(value, forms(CountNoun::Commits)))
        }
        Phrase::NoRecentRequest(value) => {
            write!(f, "!{value} нет среди недавних: вставьте ссылку на MR")
        }
        Phrase::FilesIn(value) => write!(f, "{value} {}", plural(value, forms(CountNoun::Files))),
        Phrase::RequestInStatus(value) => write!(f, "MR !{value}"),
        Phrase::UntouchedInRequest(value) => write!(f, "MR !{value} · файл не менялся в MR"),
        Phrase::SshWorks(value) => write!(f, "Ключ SSH работает · вход как {value}"),
        Phrase::GhSignedIn(value) => write!(f, "gh: вход как {value}"),
        Phrase::TokenUntil((year, month, day)) => {
            write!(f, "Токен действует до {day} {} {year}", month_name(month))
        }
        Phrase::CheckedAt { hour, minute } => write!(f, "проверено в {hour}:{minute:02}"),
        Phrase::TokenNotSaved(value) => write!(f, "Токен не записан: {value}"),
        Phrase::TokenNotForgotten(value) => write!(f, "Токен не удалён: {value}"),
        Phrase::TokenNotChecked(value) => write!(f, "Токен не проверен: {value}"),
        Phrase::EditsInStash(stash) => write!(
            f,
            "они ждут в git stash: верните их командой git stash pop --index '{stash}'"
        ),
        Phrase::SubmoduleShift { old, new } => write!(f, "подмодуль: {old} → {new}"),
        Phrase::SubmoduleCommit(commit) => write!(f, "подмодуль: {commit}"),
        Phrase::LfsOnServer { kind, facts } => write!(
            f,
            "на диске указатель, {} на сервере: {facts}",
            match kind {
                LfsKind::Picture => "сама картинка",
                LfsKind::Video => "само видео",
                LfsKind::Document => "сам документ",
                LfsKind::Archive => "сам архив",
                LfsKind::File => "сам файл",
            }
        ),
        Phrase::LfsNeedsProgram {
            kind,
            facts,
            program,
        } => {
            let kind = match kind {
                LfsKind::Picture => "картинка",
                LfsKind::Video => "видео",
                LfsKind::Document => "документ",
                LfsKind::Archive => "архив",
                LfsKind::File => "файл",
            };
            write!(
                f,
                "файл под LFS: на диске указатель, {kind} {facts} - на сервере. "
            )?;
            match program {
                "" => write!(f, "git-lfs не найдена в PATH"),
                program => write!(f, "git-lfs не запускается: {program}"),
            }
        }
        Phrase::LfsProgress {
            done,
            total,
            remote,
        } => write!(f, "{done} из {total} · {remote}"),
        Phrase::LfsPulled(path) => write!(f, "скачан {path}"),
        Phrase::ChooseProgram(program) => write!(f, "Программа {program}"),
        Phrase::HttpStatus(code) => write!(f, "сервер ответил кодом {code}"),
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
        (_, 0) => write!(f, "· в начале файла")?,
        (first, last) if last < first => write!(f, "· после строки {last}")?,
        (first, last) if last == first => write!(f, "· строка {first}")?,
        _ => write!(f, "· строки {first}-{last}")?,
    }
    let noun = |count| plural(count, ["строка", "строки", "строк"]);
    match (old, new) {
        (0, new) => {
            let verb = plural(new, ["добавлена", "добавлено", "добавлено"]);

            write!(f, " · {verb} {new} {}", noun(new))
        }
        (old, 0) => {
            let verb = plural(old, ["удалена", "удалено", "удалено"]);

            write!(f, " · {verb} {old} {}", noun(old))
        }
        (old, new) => {
            let verb = plural(old, ["была", "было", "было"]);

            write!(f, " · {verb} {old} {}, стало {new}", noun(old))
        }
    }
}

/// Формы слова для чисел 1, 2-4 и от 5.
const fn forms(noun: CountNoun) -> [&'static str; 3] {
    match noun {
        CountNoun::Files => ["файл", "файла", "файлов"],
        CountNoun::Frames => ["кадр", "кадра", "кадров"],
        CountNoun::Pages => ["страница", "страницы", "страниц"],
        CountNoun::Phrases => ["фраза", "фразы", "фраз"],
        CountNoun::Methods => ["метод", "метода", "методов"],
        CountNoun::Properties => ["свойство", "свойства", "свойств"],
        CountNoun::Classes => ["класс", "класса", "классов"],
        CountNoun::Constants => ["константа", "константы", "констант"],
        CountNoun::Keywords => ["слово языка", "слова языка", "слов языка"],
        CountNoun::Variables => ["переменная", "переменные", "переменных"],
        CountNoun::Words => ["слово", "слова", "слов"],
        CountNoun::Carets => ["курсор", "курсора", "курсоров"],
        CountNoun::Commits => ["коммит", "коммита", "коммитов"],
    }
}

fn in_files(count: usize) -> String {
    format!("{count} {}", plural(count, ["файле", "файлах", "файлах"]))
}

fn places(count: usize) -> String {
    format!("{count} {}", plural(count, ["место", "места", "мест"]))
}

/// Сервер словом `word` в нужном падеже и с именем удалённого, если оно не пусто.
fn server(remote: &str, word: &str) -> String {
    match remote {
        "" => word.to_owned(),
        _ => format!("{word} {remote}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_form_follows_the_last_digits() {
        let form = |count| plural(count, ["один", "два", "много"]);
        for (expected, counts) in [
            ("один", [1, 21, 101, 121]),
            ("два", [2, 4, 22, 104]),
            ("много", [0, 5, 20, 25]),
            ("много", [11, 12, 14, 111]),
        ] {
            for count in counts {
                assert_eq!(form(count), expected, "{count}");
            }
        }
    }

    #[test]
    fn words_agree_with_their_numbers() {
        let pushed = |count| {
            let branch = &"main";

            Phrase::Pushed { branch, count }.to_string()
        };
        assert_eq!(pushed(1), "main: отправлен 1 коммит");
        assert_eq!(pushed(3), "main: отправлено 3 коммита");
        assert_eq!(pushed(21), "main: отправлен 21 коммит");
        let (branch, count) = (&"main", 21);
        let updated = Phrase::Updated { branch, count }.to_string();
        assert_eq!(updated, "main: забран 21 коммит");
        let diverged = Phrase::Diverged {
            ahead: 1,
            behind: 2,
        };
        assert_eq!(
            diverged.to_string(),
            "Не отправлен 1 коммит, на сервере новых - 2"
        );
        let only_here = |count| Phrase::OnlyHere { name: &"x", count }.to_string();
        assert_eq!(only_here(1), "1 коммит есть только на ней и пропадёт: x");
        assert_eq!(only_here(5), "5 коммитов есть только на ней и пропадут: x");
        let left = |conflicts| Phrase::ConflictsInFile { conflicts }.to_string();
        assert_eq!(left(21), "остался 21 конфликт в этом файле");
        assert_eq!(left(2), "осталось 2 конфликта в этом файле");
        let reverted = |files| {
            let time = &"вчера";

            Phrase::RevertAllNote { files, time }.to_string()
        };
        assert!(reverted(1).starts_with("1 файл снова будет таким, как вчера"));
        assert!(reverted(2).starts_with("2 файла снова будут такими, как вчера"));
    }

    #[test]
    fn extent_of_a_change_agrees_with_its_numbers() {
        let extent = |old, new| {
            Phrase::ChangeExtent {
                first: 1,
                last: 30,
                old,
                new,
            }
            .to_string()
        };
        for (old, new, expected) in [
            (0, 1, "добавлена 1 строка"),
            (0, 21, "добавлена 21 строка"),
            (0, 3, "добавлено 3 строки"),
            (21, 0, "удалена 21 строка"),
            (5, 0, "удалено 5 строк"),
            (1, 3, "была 1 строка, стало 3"),
            (2, 3, "было 2 строки, стало 3"),
        ] {
            assert_eq!(extent(old, new), format!("· строки 1-30 · {expected}"));
        }
    }
}
