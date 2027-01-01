//! Поддельная система: часы, диск, корзина, git и прочее, чем сценарий управляет сам.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use crate::system::{GitArgs, GitOutput, ObjectRef};

use lsp_types::request::{HoverRequest, Request as _};
use pepe_core::{Buffer, EditHistory, FileEncoding, IndentationLayer, Snapshot};
use pepe_lib::{
    config::settings::{self, SettingsWrite},
    files::{RestoreError, Restorer, Trash, disk::save, file_ops},
    infra::{
        failure::{Failure, not_started},
        log,
    },
    lang::languages::GrammarRules,
    lsp::{registry::ServerEntry, server_progress::WorkTokens},
    platform::environment,
    search::{
        files::{ProjectFiles, project_files},
        scope::SearchScope,
    },
    session::rescue_files::{WindowCopies, remove_copy},
    updates::{
        Description, SignedDescription, UpdateError, Version, app_version::AppVersion,
        local_time::LocalTime,
    },
    vcs::path::RepoPath,
    viewers::{
        self,
        archive::{self, ArchiveContents, Format},
        pdf::Document,
        preview::{self, PreviewContent},
        preview_images::Images,
    },
};
use pepe_ui::{
    markdown::Block,
    picture::Picture,
    text::{Phrase, UiText, shown},
};
use serde_json::{Value, json};

use super::*;
use crate::{
    config::view::Language,
    exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender},
    system::{
        self, CheckJob, CheckResults, ClipboardReadFn, ClipboardText, DocumentNotice, FileStamp,
        FormatError, FormatJob, GrammarFault, GrammarPool, HighlightRequest, InstallResult,
        Installable, Object, Observer, ParseResult, ProjectCode, ProjectMatches, ProjectQuery,
        Replacement, Requirement, RescuedFiles, SaveDialog, SavedPoint, ServerEvent, ServerStart,
        System, SystemClipboard, UnpackedArchive, UpdateSetup, UserResult, WatchEvent, WriteError,
        store,
    },
};

/// Чем кончится программа форматирования.
#[derive(Clone, Debug, Default)]
pub enum FormatterReply {
    #[default]
    SameText,
    Text(String),
    Fails(FormatError),
    Panics,
}

/// Чем отказывает чтение буфера обмена.
#[derive(Clone, Debug)]
pub enum ClipboardFailure {
    Error(&'static str),
    Panic,
}

/// Чем отказывает запись файла. Прежний файл при любом отказе цел: неполную запись проверяют тесты
/// `files::disk::save`.
#[derive(Clone, Copy, Debug)]
pub enum WriteFailure {
    NoRights,
    /// На диске кончилось место.
    DiskFull,
    /// Файловая система открыта только для чтения.
    ReadOnlyDisk,
    /// Диск отказал посреди записи.
    Interrupted,
}

impl WriteFailure {
    pub const ALL: [WriteFailure; 4] = [
        WriteFailure::NoRights,
        WriteFailure::DiskFull,
        WriteFailure::ReadOnlyDisk,
        WriteFailure::Interrupted,
    ];

    /// Ошибка, какой её отдаёт система.
    pub fn error(self) -> io::Error {
        match self {
            WriteFailure::NoRights => io::Error::other(Failure::from(UiText::NoPermission)),
            WriteFailure::DiskFull => io::ErrorKind::StorageFull.into(),
            WriteFailure::ReadOnlyDisk => io::ErrorKind::ReadOnlyFilesystem.into(),
            WriteFailure::Interrupted => io::Error::from_raw_os_error(5),
        }
    }
}

/// Выпуски, какими их видит редактор: по умолчанию проверять нечем.
#[derive(Default)]
pub struct FakeUpdates {
    pub setup: UpdateSetup,
    pub linked_version: Option<Version>,
    /// Описание последнего выпуска, JSON; пусто - связи нет.
    pub latest: String,
    /// Сколько раз описание качали.
    pub fetch_count: usize,
    /// О каком ходе сообщает загрузка до конца.
    pub progress: Vec<usize>,
    pub download_error: Option<UpdateError>,
    pub install_error: Option<UpdateError>,
    /// По каждой загрузке: нужна ли она была, когда началась.
    pub downloads: Vec<bool>,
    pub installs: Vec<String>,
    /// Часы не читаются.
    pub has_no_clock: bool,
    /// На сколько секунд часы переведены назад.
    pub clock_lag: u64,
    /// Сколько секунд система проспала: часы сроков при этом стояли.
    pub slept: u64,
}

#[derive(Default)]
pub(super) struct FakeState {
    /// Проверки подключений паникуют.
    pub connections_panic: bool,
    /// Токены GitLab по узлам и ответ проверки GitHub.
    pub tokens: std::collections::BTreeMap<String, String>,
    /// `GITLAB_TOKEN` из окружения.
    pub environment_token: Option<String>,
    /// Отказ связки ключей при записи токена.
    pub keyring_error: Option<String>,
    pub github: Option<crate::system::GithubStatus>,
    pub(super) updates: FakeUpdates,
    pub(super) watches: BTreeMap<SubscriptionId, (PathBuf, SubscriptionSender<WatchEvent>)>,
    pub(super) servers: BTreeMap<SubscriptionId, Server>,
    pub(super) delayed_replies: Vec<DelayedReply>,
    /// Сколько вопросов отменили, пока сервер держал ответ на них.
    pub(super) cancelled_requests: usize,
    /// Уведомления серверам: "open a.rs", "change a.rs", "close a.rs".
    pub(super) notices: Vec<String>,
    pub(super) started_server_count: usize,
    /// Языки, чей сервер упал при запуске: второй раз его не запускают.
    pub(super) failed_servers: BTreeSet<Language>,
    /// Сколько слежек открыто за всё время.
    pub(super) watches_opened_total: usize,
    /// Отказ ядра следить за следующим каталогом.
    pub(super) watch_refusal: Option<String>,
    pub(super) hover_requests: usize,
    pub(super) read_count: usize,
    /// Чем отказывает запись файлов; `None` - удаётся.
    pub(super) write_failure: Option<WriteFailure>,
    /// Чтение файлов отказывает.
    pub(super) reads_fail: bool,
    /// Файл исчезнет перед следующим чтением.
    pub(super) delete_before_read: bool,
    /// Язык, чьей грамматики нет, номер установки, при которой её не нашли, и сказано ли об этом
    /// обычному разбору: дальше текст без цветов.
    pub(super) missing_grammar: Option<(Language, Option<u64>, bool)>,
    /// Находит ли сверка набора пропавшую грамматику (`missing_grammar`).
    pub(super) is_grammar_set_broken: bool,
    /// Почему набор грамматик не восстановить.
    pub(super) grammar_restore_error: Option<Failure>,
    pub(super) grammar_restore_count: usize,
    /// Имена разобранных файлов по порядку.
    pub(super) parsed_files: Vec<String>,
    /// Имена программ, которых на машине нет.
    pub(super) missing_programs: Vec<String>,
    /// Сколько раз проверяли окружение.
    pub(super) environment_check_count: usize,
    /// Чем кончится следующая установка программы; `None` - удачей.
    pub(super) install_result: Option<InstallResult>,
    pub(super) installs: Vec<Installable>,
    /// Отказ, которым кончается поиск команды сервера.
    pub(super) server_lookup_error: Option<String>,
    /// Имя программы, которым кончается найденная команда сервера.
    pub(super) server_program: Option<&'static str>,
    /// С чем запускали серверы, по порядку.
    pub(super) server_starts: Vec<ServerStart>,
    /// По каждой правке, посланной серверам: послана ли она диапазоном.
    pub(super) changes_by_range: Vec<bool>,
    /// Серверы, чьи команды искали, и корни проектов, для которых их искали.
    pub(super) server_lookups: Vec<(String, PathBuf)>,
    /// Страница PDF, которую нельзя нарисовать.
    pub(super) broken_page: Option<usize>,
    /// Серверы, поиск которых отменили раньше, чем он начался или кончился.
    pub(super) unneeded_server_lookups: Vec<String>,
    /// Что сервер отвечает на приветствие; `None` - молчит.
    pub(super) capabilities: Option<Value>,
    /// Ответы, которые задал сценарий: метод и ответ или текст отказа.
    pub(super) scripted_replies: Vec<(String, Result<Value, String>)>,
    /// Ответы, которые сценарий считает по параметрам вопроса.
    pub(super) computed_replies: Vec<(String, ComputeReply)>,
    /// Вопросы серверам: метод и параметры.
    pub(super) server_requests: Vec<(String, Value)>,
    pub(super) opened_urls: Vec<String>,
    /// Файлы, которые открыли программой системы.
    pub(super) externally_opened: Vec<PathBuf>,
    /// Сколько заданий проверок выполнено; задание с файлом `упадёт.rs` паникует.
    pub(super) check_job_count: usize,
    /// Что вернёт программа форматирования и какие задания ей дали.
    pub(super) formatter_reply: FormatterReply,
    pub(super) format_jobs: Vec<FormatJob>,
    /// Нарисованные страницы PDF: номер и ширина.
    pub(super) rendered_pages: Vec<(usize, usize)>,
    pub(super) recording: Option<RecordedMachine>,
    /// Приписка к ответам сервера: сменив её, сценарий отличает новый ответ от прежнего.
    pub(super) reply_mark: &'static str,
    /// Какие программы просили выбрать в окне системы.
    pub(super) asked_programs: Vec<String>,
    pub(super) clipboard: SystemClipboard,
    /// Чем отказывает чтение буфера обмена; `None` - удаётся.
    pub(super) clipboard_failure: Option<ClipboardFailure>,
    /// Файл, который изменят снаружи между чтением и записью замены, и его новый текст.
    pub(super) changed_during_replace: Option<(PathBuf, String)>,
    /// Сколько раз обходили проект и сколько раз искали по нему.
    pub(super) project_scan_count: usize,
    pub(super) project_search_count: usize,
    /// Сколько поисков началось, когда их уже отменили.
    pub(super) stale_search_count: usize,
    /// Обход проекта сообщает, что показал не всё.
    pub(super) scan_is_truncated: bool,
    /// Чем кончается обход проекта; `None` - удачно.
    pub(super) scan_error: Option<String>,
    /// Прочитанные каталоги по порядку.
    pub(super) listed_dirs: Vec<PathBuf>,
    /// Сколько файлов убрано в корзину.
    pub(super) trashed_count: usize,
    /// Корзина отказывает.
    pub(super) trash_fails: bool,
    /// Корзина не даёт меток: вернуть убранное нельзя.
    pub(super) trash_hides_ids: bool,
    /// Возврат из корзины паникует.
    pub(super) restore_panics: bool,
    pub(super) git: crate::scenarios::vcs::Git,
    /// Прочитанные файлы по порядку.
    pub(super) read_files: Vec<PathBuf>,
    /// Файлы, аварийная копия которых записана, по порядку записи.
    pub(super) copied_files: Vec<PathBuf>,
    /// Аварийные копии не пишутся.
    pub(super) rescue_fails: bool,
    /// Поиск по проекту просматривает не все файлы.
    pub(super) search_is_incomplete: bool,
    pub(super) project_code: Option<ProjectCode>,
    /// Сколько разборов начато от прежнего дерева.
    pub(super) partial_parse_count: usize,
    /// Каталог, который пользователь выберет в окошке системы.
    pub(super) chosen_folder: Option<PathBuf>,
    /// Что другая программа запишет в файл перед самой записью редактора.
    pub(super) change_before_write: Option<(PathBuf, String)>,
    /// Почему не открываются окна выбора директории и программы.
    pub(super) file_dialog_error: Option<String>,
    /// Файл, который выберут в окне выбора программы.
    pub(super) chosen_program: Option<PathBuf>,
    /// Ответы системного окна сохранения по порядку; без них пользователь отказывается.
    pub(super) save_dialog_answers: VecDeque<Result<Option<PathBuf>, String>>,
    /// С чем открывали системное окно сохранения.
    pub(super) save_dialogs: Vec<SaveDialog>,
    /// Чтение и запись каталога состояния паникуют.
    pub(super) read_state_panics: bool,
    pub(super) write_state_panics: bool,
}

pub struct FakeSystem {
    pub(super) dir: PathBuf,
    /// Каталог состояния: в нём лежат аварийные копии.
    pub(super) state_dir: PathBuf,
    pub(super) now: Mutex<Instant>,
    /// Когда открыто окно: в это время на часах 14:02 21 декабря 2026 года.
    pub(super) started_at: Instant,
    pub(super) copies: Mutex<WindowCopies>,
    pub(super) state: Mutex<FakeState>,
}

/// Отказ системного окна.
fn no_dialog(error: &str) -> Failure {
    Failure::new(Phrase::NeedsService("служба окон".into()), error)
}

impl FakeSystem {
    /// Отказывает в записи файла, если так велел сценарий. Файл с "нельзя" в имени не пишется даже
    /// у root, которому права не помеха.
    fn check_write(&self, path: &Path) -> io::Result<()> {
        let is_forbidden = path.to_string_lossy().contains("нельзя");
        let failure = self.state().write_failure;

        match failure.or(is_forbidden.then_some(WriteFailure::NoRights)) {
            Some(failure) => Err(failure.error()),
            None => Ok(()),
        }
    }

    pub(super) fn backups_dir(&self) -> Option<PathBuf> {
        store::backups_dir(Some(&self.state_dir))
    }

    fn panic_in_connections(&self) {
        let must_panic = self.state().connections_panic;
        assert!(!must_panic, "проверка подключения паникует");
    }

    pub(super) fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Сколько байт во всех файлах проекта, какими их видит сервер: открытые - по присланным
    /// текстам, остальные - с диска.
    pub(super) fn visible_bytes(&self, server_id: SubscriptionId) -> u64 {
        let state = self.state();
        let documents = state
            .servers
            .get(&server_id)
            .map(|server| &server.documents);
        let file_size = |path: &PathBuf| match documents.and_then(|documents| documents.get(path)) {
            Some(document) => document.len_bytes() as u64,
            None => fs::metadata(path).map_or(0, |metadata| metadata.len()),
        };

        dir_entries(&self.dir).iter().map(file_size).sum()
    }
}

pub(super) fn dir_entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect()
}

impl FakeSystem {
    /// Каталог файла настроек: рядом с проектом, а не внутри.
    pub(super) fn config_dir(&self) -> PathBuf {
        self.dir.with_extension("config")
    }

    /// Каталог корзины: для каждого убранного файла в нём свой каталог, названный меткой.
    pub(super) fn trash_dir(&self) -> PathBuf {
        self.state_dir.join("корзина")
    }
}

/// Корзина лежит рядом с проектом: в каталоге метки хранятся прежний путь и сам убранный файл.
impl Trash for FakeSystem {
    fn discard(&self, path: &Path) -> Result<(), Failure> {
        let mut state = self.state();
        if state.trash_fails {
            return Err(Phrase::NotTrashed(shown(path.display())).into());
        }
        state.trashed_count += 1;
        let id = state.trashed_count.to_string();
        drop(state);
        let entry_dir = self.trash_dir().join(&id);
        fs::create_dir_all(&entry_dir).unwrap();
        fs::write(entry_dir.join("откуда"), path.to_str().unwrap()).unwrap();
        fs::rename(path, entry_dir.join("что"))?;

        Ok(())
    }

    fn labels(&self, paths: &[PathBuf]) -> Vec<Option<OsString>> {
        let (count, hides_ids) = {
            let state = self.state();

            (state.trashed_count, state.trash_hides_ids)
        };
        let label = |path: &PathBuf| {
            let is_from_here = |id: &String| {
                let old_path = fs::read_to_string(self.trash_dir().join(id).join("откуда"));

                old_path.is_ok_and(|old_path| Path::new(&old_path) == path)
            };
            let ids = (1..=count).rev().map(|number| number.to_string());

            ids.filter(|_| !hides_ids)
                .find(is_from_here)
                .map(Into::into)
        };

        paths.iter().map(label).collect()
    }

    fn restorer(&self) -> Restorer<'_> {
        Box::new(|id| {
            let must_panic = self.state().restore_panics;
            assert!(!must_panic, "корзина упала");
            let entry_dir = self.trash_dir().join(id);
            let failed = |error: io::Error| RestoreError::Failed(error.into());
            let original_path = fs::read_to_string(entry_dir.join("откуда")).map_err(|error| {
                match error.kind() {
                    io::ErrorKind::NotFound => RestoreError::Missing,
                    _ => failed(error),
                }
            })?;
            fs::rename(entry_dir.join("что"), original_path).map_err(failed)?;

            fs::remove_dir_all(entry_dir).map_err(failed)
        })
    }
}

impl System for FakeSystem {
    fn now(&self) -> Instant {
        *store::lock(&self.now)
    }

    /// Версия не зависит от сборки: её рисуют записи.
    fn app_version(&self) -> AppVersion {
        AppVersion {
            number: "1.0.0-beta.1".into(),
            commit: Some("0123abc".into()),
            release_date: Some((2026, 12, 21)),
        }
    }

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<pepe_core::DiskEntry>> {
        assert!(!dir.ends_with("упадёт"), "чтение каталога упало");
        self.state().listed_dirs.push(dir.to_owned());

        file_ops::read(dir)
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<FileStamp>> {
        store::stamp(path)
    }

    fn editorconfig(&self, path: &Path) -> IndentationLayer {
        pepe_lib::config::editorconfig::indentation(path)
    }

    fn is_read_only(&self, path: &Path) -> bool {
        pepe_lib::platform::is_read_only(path)
    }

    fn read(&self, path: &Path, encoding: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)> {
        assert!(!path.ends_with("упадёт.txt"), "чтение упало");
        let mut state = self.state();
        state.read_count += 1;
        state.read_files.push(path.to_owned());
        if std::mem::take(&mut state.delete_before_read) {
            fs::remove_file(path)?;
        }
        if state.reads_fail {
            return Err(io::Error::other(Failure::from(UiText::NoPermission)));
        }
        drop(state);

        store::read(path, encoding)
    }

    fn read_settings(&self, file: &Path) -> io::Result<String> {
        if self.state().reads_fail {
            return Err(io::Error::other(Failure::from(UiText::NoPermission)));
        }

        settings::read(file)
    }

    fn write_settings(&self, write: &SettingsWrite) -> Result<String, Failure> {
        assert!(
            !write.file.ends_with("упадёт.conf"),
            "запись настроек упала"
        );
        if let Some(failure) = self.state().write_failure {
            return Err(failure.error().into());
        }

        save::write_settings(write, self.backups_dir().as_deref())
    }

    fn rescue(&self, root: &Path, text: &Snapshot, history: Option<&EditHistory>) -> bool {
        let mut state = self.state();
        state.copied_files.push(text.path().to_owned());
        if state.rescue_fails {
            return false;
        }
        drop(state);

        store::rescue(Some(&self.state_dir), &self.copies, root, (text, history))
    }

    fn forget_own_rescued(&self, path: &Path, revision: u64) {
        store::lock(&self.copies).forget(path, revision);
    }

    fn rescued_files(&self, root: &Path) -> RescuedFiles {
        store::rescued_files(Some(&self.state_dir), root)
    }

    fn forget_rescued(&self, copies: &[PathBuf]) {
        copies.iter().for_each(|copy| remove_copy(copy));
    }

    fn journal(&self) -> Option<PathBuf> {
        Some(self.dir.join(log::FILE_NAME))
    }

    fn read_state(&self, name: &Path) -> Result<Option<Vec<u8>>, Failure> {
        assert!(!self.state().read_state_panics, "чтение состояния упало");
        store::read_state(Some(&self.state_dir), name)
    }

    fn write_state(&self, files: &[(PathBuf, Vec<u8>)]) -> bool {
        assert!(!self.state().write_state_panics, "запись состояния упала");
        store::write_state(Some(&self.state_dir), files)
    }

    fn update_state(&self, name: &Path, change: &dyn Fn(&[u8]) -> Vec<u8>) -> bool {
        assert!(!self.state().write_state_panics, "запись состояния упала");

        store::update_state(Some(&self.state_dir), name, change)
    }

    /// Принятые итоги сценариев сняты на русском.
    fn ui_language(&self) -> UiLanguage {
        UiLanguage::Russian
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn home(&self) -> Option<PathBuf> {
        None
    }

    fn choose_folder(&self) -> Result<Option<PathBuf>, Failure> {
        let state = self.state();

        match &state.file_dialog_error {
            Some(error) => Err(no_dialog(error)),
            None => Ok(state.chosen_folder.clone()),
        }
    }

    fn choose_save_path(&self, dialog: &SaveDialog) -> Result<Option<PathBuf>, Failure> {
        let mut state = self.state();
        state.save_dialogs.push(dialog.clone());

        let answer = state.save_dialog_answers.pop_front().unwrap_or(Ok(None));

        answer.map_err(|error| no_dialog(&error))
    }

    fn choose_program(&self, program: &str) -> Result<Option<PathBuf>, Failure> {
        let mut state = self.state();
        state.asked_programs.push(program.to_owned());

        match &state.file_dialog_error {
            Some(error) => Err(no_dialog(error)),
            None => Ok(state.chosen_program.clone()),
        }
    }

    fn create(&self, path: &Path, text: &str) -> io::Result<()> {
        self.check_write(path)?;

        pepe_lib::editor::tabs::create(path, text)
    }

    fn write(
        &self,
        snapshot: &Snapshot,
        overwrite_read_only: bool,
        expected: Option<Option<FileStamp>>,
    ) -> Result<FileStamp, WriteError> {
        assert!(!snapshot.text().contains('§'), "запись упала");
        self.check_write(snapshot.path())?;

        let outside_change =
            (self.state().change_before_write).take_if(|(path, _)| path == snapshot.path());
        if let Some((path, text)) = outside_change {
            fs::write(path, text).unwrap();
        }
        let backups = self.backups_dir();

        save::write(snapshot, overwrite_read_only, expected, backups.as_deref())
    }

    /// Набор грамматик один на все сценарии: готовить его долго.
    fn highlight(
        &self,
        request: &HighlightRequest,
        installation: u64,
        is_background: bool,
    ) -> Result<ParseResult, Failure> {
        static HIGHLIGHTING: LazyLock<GrammarPool> = LazyLock::new(GrammarPool::default);
        let file_name = request.text.path().file_name().unwrap().to_string_lossy();
        assert!(!request.text.text().contains('¶'), "разбор упал");
        let mut state = self.state();
        state.parsed_files.push(file_name.into_owned());
        state.partial_parse_count += usize::from(request.previous.is_some());
        let is_set_broken = state.is_grammar_set_broken;
        if let Some((_, missing_since, is_told)) = &mut state.missing_grammar
            && is_set_broken
            && missing_since.is_some_and(|since| since < installation)
        {
            // Набор не восстановлен: и новые разборы отказывают, каждый по разу.
            (*missing_since, *is_told) = (Some(installation), false);
        }
        if let Some((language, missing_since, is_told)) = &mut state.missing_grammar
            && *language == request.languages.main()
            && *missing_since.get_or_insert(installation) == installation
        {
            if is_background || !std::mem::replace(is_told, true) {
                return Err(UiText::NoGrammar.into());
            }
            let line_count = request.text.line_count();

            return Ok(ParseResult {
                colors: (0..line_count).map(|_| Vec::new().into()).collect(),
                folds: Vec::new(),
                interface_names: Vec::new(),
                syntax_tree: None,
            });
        }
        drop(state);

        // Разборов разом бывает не больше, чем потоков у сценариев. Лишний набор готовится долго, и
        // проверка срабатывает раньше.
        let pool_count = HIGHLIGHTING.created_count();
        let max_count = std::thread::available_parallelism().map_or(64, |it| it.get().max(64));
        assert!(
            pool_count <= max_count,
            "наборов грамматик приготовлено {pool_count}: разобравший свой не вернул"
        );

        HIGHLIGHTING.parse(request, 0, is_background)
    }

    fn copy(&self, text: ClipboardText) {
        self.state().clipboard.copy(text);
    }

    fn paste(&self) -> ClipboardReadFn {
        let state = self.state();
        match state.clipboard_failure {
            Some(ClipboardFailure::Panic) => Box::new(|| panic!("чтение буфера упало")),
            Some(ClipboardFailure::Error(error)) => {
                Box::new(move || Err(Failure::new(UiText::SystemError, error)))
            }
            None => state.clipboard.paste(),
        }
    }

    fn list_project_files(
        &self,
        root: &Path,
        scope: &SearchScope,
        is_needed: &dyn Fn() -> bool,
    ) -> Result<ProjectFiles, Failure> {
        assert!(!root.join("упадёт.txt").exists(), "обход упал");
        let mut state = self.state();
        state.project_scan_count += 1;
        let scan_is_truncated = state.scan_is_truncated;
        if let Some(error) = state.scan_error.clone() {
            return Err(Failure::new(UiText::GitRefusedFiles, error));
        }
        drop(state);

        let mut files = project_files(root, scope, &|| !is_needed())?;
        files.is_truncated |= scan_is_truncated;

        Ok(files)
    }

    fn search_project(
        &self,
        query: &ProjectQuery,
        is_needed: &(dyn Fn() -> bool + Sync),
    ) -> ProjectMatches {
        assert!(!query.text.contains('¶'), "поиск упал");
        let mut state = self.state();
        state.project_search_count += 1;
        state.stale_search_count += usize::from(!is_needed());
        let search_is_incomplete = state.search_is_incomplete;
        drop(state);
        let mut matches = system::search_project(query, is_needed);
        matches.is_incomplete |= search_is_incomplete;

        matches
    }

    fn has_matches(&self, path: &Path, replacement: &Replacement) -> bool {
        system::has_matches(path, replacement)
    }

    fn replace_in_file(&self, path: &Path, replacement: &Replacement) -> Result<usize, Failure> {
        let text = fs::read_to_string(path).unwrap_or_default();
        assert!(!text.contains('§'), "запись упала");
        if let Err(error) = self.check_write(path) {
            return Err(replacement.failure(path, error.into()));
        }
        let mut state = self.state();
        let outside_change = state.changed_during_replace.take_if(|(it, _)| it == path);
        drop(state);

        system::replace_in_file(path, replacement, self.backups_dir().as_deref(), || {
            if let Some((path, text)) = outside_change {
                fs::write(path, text).unwrap();
            }
        })
    }

    /// Об отказе, как и в настоящей системе, узнаёт первая из подписок, а не обязательно новая.
    fn watch(&self, root: PathBuf, feed: SubscriptionSender<WatchEvent>) {
        let mut state = self.state();
        state.watches_opened_total += 1;
        state.watches.insert(feed.id(), (root, feed));
        if let Some(error) = state.watch_refusal.take()
            && let Some((_, first_feed)) = state.watches.values().next()
        {
            first_feed.send(WatchEvent::Refused(Failure::new(UiText::NotWatched, error)));
        }
    }

    fn start_server(&self, start: ServerStart, feed: SubscriptionSender<ServerEvent>) {
        let mut state = self.state();
        state.started_server_count += 1;
        state.server_starts.push(start.clone());
        state.git.server_started(&start.root);
        state.failed_servers.remove(&first_language(&start));
        let capabilities = match &state.recording {
            Some(recording) => {
                let module = first_language(&start).module();

                Some(json!({"result": recording.servers[&module]["initialize"]}))
            }
            None => state.capabilities.clone(),
        };
        if let Some(mut capabilities) = capabilities {
            feed.send(ServerEvent::from_initialize(&mut capabilities));
        }
        let server = Server {
            work_tokens: WorkTokens::new(start.background_works),
            start,
            started_at: self.now(),
            documents: BTreeMap::new(),
            feed: feed.clone(),
        };
        state.servers.insert(feed.id(), server);
    }

    /// Текст после правки обязан совпасть с целым текстом, присланным вместе с ней.
    fn notify_server(&self, server_id: SubscriptionId, notice: DocumentNotice) {
        let mut state = self.state();
        if !state.servers.contains_key(&server_id) {
            return;
        }
        let notice_kind = match &notice {
            DocumentNotice::Open { .. } => "open",
            DocumentNotice::Change { .. } => "change",
            DocumentNotice::Close(_) => "close",
            DocumentNotice::Save { text: None, .. } => "save",
            DocumentNotice::Save { text: Some(_), .. } => "save+text",
            DocumentNotice::WatchedFiles(files) => {
                for (path, kind) in files {
                    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
                    state.notices.push(format!("{kind:?} {file_name}"));
                }
                return;
            }
        };
        let path = notice.path().unwrap_or_else(|| Path::new("")).to_owned();
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        state.notices.push(format!("{notice_kind} {file_name}"));
        if let DocumentNotice::Change { part, .. } = &notice {
            let is_by_range = part.as_ref().is_some_and(|part| part.range.is_some());
            state.changes_by_range.push(is_by_range);
        }
        let server = state.servers.get_mut(&server_id).expect("сервер проверен");
        match notice {
            DocumentNotice::Open { text, .. } => {
                assert!(
                    server.documents.insert(path, text).is_none(),
                    "второй didOpen"
                );
            }
            DocumentNotice::Change { text, part } => {
                let old_snapshot = server.documents.insert(path, text.clone());
                let old_text = old_snapshot.expect("didChange закрытого").text();
                if let Some(part) = part {
                    // Правка без диапазона заменяет весь текст.
                    let (start, end) = part.range.map_or((0, old_text.len()), |range| {
                        (offset(&old_text, range.start), offset(&old_text, range.end))
                    });
                    let edited = [&old_text[..start], &part.text, &old_text[end..]].concat();
                    assert_eq!(edited, text.text(), "правка {:?}", part.range);
                }
            }
            DocumentNotice::Close(_) => {
                assert!(
                    server.documents.remove(&path).is_some(),
                    "didClose закрытого"
                );
            }
            DocumentNotice::Save { .. } => {
                assert!(server.documents.contains_key(&path), "didSave закрытого");
            }
            DocumentNotice::WatchedFiles(_) => unreachable!("разобрано выше"),
        }
    }

    fn ask_server(
        &self,
        server_id: SubscriptionId,
        method: &'static str,
        params: Value,
        answer: PendingReply<Result<Value, Failure>>,
    ) {
        // Каталог обходится только для подсказки: остальным ответам размер не нужен.
        let visible_bytes = match method {
            HoverRequest::METHOD => self.visible_bytes(server_id),
            _ => 0,
        };
        let mut state = self.state();
        // Остановленному серверу вопрос не дойдёт, и ответа не будет.
        if !state.servers.contains_key(&server_id) {
            return;
        }
        state.hover_requests += usize::from(method == HoverRequest::METHOD);
        state.server_requests.push((method.into(), params.clone()));
        let computed_reply = state
            .computed_replies
            .iter()
            .find(|(reply_method, _)| reply_method == method);
        let scripted_reply = state
            .scripted_replies
            .iter()
            .find(|(reply_method, _)| reply_method == method);
        let reply = match (computed_reply, scripted_reply) {
            (Some((_, compute)), _) => Ok(compute(&params)),
            (None, Some((_, reply))) => {
                (reply.clone()).map_err(|error| Failure::new(UiText::ServerRefused, error))
            }
            _ if state.recording.is_some() => match state.recorded_reply(server_id, method) {
                Some(reply) => Ok(reply),
                // Ответа в записи нет: сервер молчит.
                None => return,
            },
            _ => Ok(state.default_reply(server_id, (method, &params), visible_bytes)),
        };
        state.delayed_replies.push(DelayedReply {
            id: answer.id(),
            send: Box::new(move || answer.send(reply)),
        });
    }

    fn find_or_install_server(
        &self,
        entry: &ServerEntry,
        root: &Path,
        is_needed: &dyn Fn() -> bool,
    ) -> Result<Vec<OsString>, Failure> {
        let mut state = self.state();
        if !is_needed() {
            state.unneeded_server_lookups.push(entry.name.clone());
        }
        state
            .server_lookups
            .push((entry.name.clone(), root.to_owned()));
        if let Some(recording) = &state.recording {
            let module = entry.modules[0];
            assert!(
                recording.servers.contains_key(&module),
                "сервера в записи нет"
            );

            return Ok(vec![format!("{RECORDED_SERVER_PREFIX}{module}").into()]);
        }
        match &state.server_lookup_error {
            Some(error) => Err(Failure::new(UiText::ServerNotReady, error)),
            // У модулей одной записи команда одна.
            None => {
                let words = [Language::MODULES[entry.modules[0]]].into_iter();

                Ok(words.chain(state.server_program).map(Into::into).collect())
            }
        }
    }

    fn check_environment(&self, git_lfs: &str, servers: &[ServerEntry]) -> Vec<Requirement> {
        let mut state = self.state();
        state.environment_check_count += 1;
        if let Some(recording) = &state.recording {
            let is_installed = |name: &str| recording.programs.iter().any(|it| it == name);
            let find_program =
                |name: &str| is_installed(name).then(|| Path::new("/usr/bin").join(name));
            let file_exists = |path: &Path| path.extension().is_some_and(|it| it == "so");
            let grammar_path = |rules: &GrammarRules| {
                Some(Path::new("/d/grammars").join(format!("{}.so", rules.name)))
            };

            return environment::check_environment(
                git_lfs,
                servers,
                find_program,
                file_exists,
                file_exists,
                grammar_path,
                Path::new("/d"),
            );
        }
        let missing_programs = state.missing_programs.clone();
        let is_installed = |name: &str| !missing_programs.iter().any(|it| it == name);
        let find_program = |name: &str| is_installed(name).then(|| Path::new("/bin").join(name));
        // Файлы каталога данных - установленные серверы.
        let file_exists = |path: &Path| is_installed(&path.file_stem().unwrap().to_string_lossy());
        let grammar_path = |rules: &GrammarRules| {
            let path = Path::new("/data/grammars").join(format!("{}.so", rules.name));

            is_installed(rules.name).then_some(path)
        };

        environment::check_environment(
            git_lfs,
            servers,
            find_program,
            file_exists,
            file_exists,
            grammar_path,
            Path::new("/data"),
        )
    }

    fn grammar_faults(&self) -> Vec<GrammarFault> {
        let state = self.state();
        let missing_grammar = state.missing_grammar.as_ref();

        (missing_grammar
            .filter(|_| state.is_grammar_set_broken)
            .iter())
        .map(|(language, ..)| GrammarFault {
            languages: vec![*language],
            failure: UiText::NoGrammar.into(),
        })
        .collect()
    }

    fn restore_grammars(&self) -> Result<(), Failure> {
        let mut state = self.state();
        state.grammar_restore_count += 1;
        match state.grammar_restore_error.clone() {
            Some(error) => Err(error),
            None => {
                state.is_grammar_set_broken = false;

                Ok(())
            }
        }
    }

    fn install(&self, installable: Installable) -> InstallResult {
        let mut state = self.state();
        state.installs.push(installable);

        state.install_result.take().unwrap_or(InstallResult::Done)
    }

    fn open_url(&self, address: &str) -> Result<(), Failure> {
        if !system::is_web_address(address) {
            return Err(Phrase::LinkRefused(shown(address)).into());
        }
        self.state().opened_urls.push(address.to_owned());

        Ok(())
    }

    fn picture(&self, path: &Path) -> Result<Picture, Failure> {
        assert!(!path.ends_with("упадёт.png"), "чтение картинки упало");

        viewers::picture::open(path)
    }

    /// Поддельные ffprobe и ffmpeg дают кадр 2 на 1 и сведения о видео, а из файла с текстом
    /// "битое" кадра не получают.
    fn video_preview(&self, path: &Path) -> Result<(Picture, String), Failure> {
        let missing_programs = self.state().missing_programs.clone();
        if let Some(name) = ["ffprobe", "ffmpeg"].iter().find(|it| {
            missing_programs
                .iter()
                .any(|missing_program| missing_program == *it)
        }) {
            return Err(Phrase::NeedPackage {
                program: shown(name),
                package: "ffmpeg".into(),
            }
            .into());
        }
        if fs::read(path)? == "битое".as_bytes() {
            return Err(UiText::FfmpegNoFrame.into());
        }
        let frame = Picture {
            width: 2,
            height: 1,
            pixels: vec![0xff00_0000, 0xffff_ffff],
            frames: Vec::new(),
        };

        Ok((frame, "0:01 · h264".into()))
    }

    fn archive(
        &self,
        path: &Path,
        format: Format,
        is_needed: &dyn Fn() -> bool,
    ) -> (Result<ArchiveContents, Failure>, String) {
        (
            archive::list(path, format, is_needed),
            archive::target_name(path),
        )
    }

    fn unpack(&self, path: &Path, format: Format) -> (Result<UnpackedArchive, Failure>, String) {
        let target = archive::target(path);
        let result = archive::extract(path, format, &target);
        let result = result.map(|skipped_count| UnpackedArchive {
            target,
            skipped_count,
        });

        (result, archive::target_name(path))
    }

    fn open_externally(&self, path: &Path) -> Result<(), Failure> {
        self.state().externally_opened.push(path.to_owned());

        Ok(())
    }

    fn git(&self, dir: &Path, args: &GitArgs, timeout: Duration) -> Result<GitOutput, Failure> {
        let state = &mut self.state();
        let is_missing = state.missing_programs.iter().any(|name| name == "git");

        state.git.ask(is_missing, dir, args, timeout)
    }

    fn git_refusal(&self) -> Option<Failure> {
        self.state().git.refusal.clone()
    }

    fn git_for_user(
        &self,
        dir: &Path,
        args: &GitArgs,
        observer: &Observer,
    ) -> Result<UserResult, Failure> {
        self.state().git.run_for_user(dir, args, observer)
    }

    fn git_object(&self, dir: &Path, object: &ObjectRef) -> Result<Object, Failure> {
        self.state().git.object(dir, object)
    }

    fn lfs_pointers(&self, dir: &Path) -> Vec<PathBuf> {
        let names = pepe_lib::vcs::lfs::pointers_in(dir);

        names.into_iter().map(|name| dir.join(name)).collect()
    }

    fn working_tree(&self, toplevel: &Path, git_dir: &Path) -> Result<String, Failure> {
        pepe_lib::vcs::points::write_working_tree(toplevel, git_dir)
    }

    fn release_index(&self, toplevel: &Path, git_dir: &Path) -> Result<(), Failure> {
        pepe_lib::vcs::unfinished_update::release_index(toplevel, git_dir)
    }

    fn make_point(
        &self,
        toplevel: &Path,
        git_dir: &Path,
        reason: &str,
        observer: &Observer,
    ) -> Result<Option<SavedPoint>, Failure> {
        pepe_lib::vcs::points::make(toplevel, git_dir, reason, observer.is_needed)
    }

    fn line_counts(&self, root: &Path, paths: &[RepoPath]) -> Vec<usize> {
        pepe_lib::vcs::status::line_counts(root, paths)
    }

    fn checkout(&self, root: &Path, name: &str, remote: Option<&str>) -> Result<(), Failure> {
        self.state().git.checkout(root, name, remote)
    }

    fn request_info(
        &self,
        request: &crate::system::MergeRequest,
        _: &str,
        on_asked: &dyn Fn(),
    ) -> Result<Option<crate::system::RequestInfo>, crate::system::InfoRefusal> {
        let info = self.state().git.info(request);
        if info != Ok(None) {
            on_asked();
        }

        info
    }

    fn is_request_closed(
        &self,
        request: &crate::system::MergeRequest,
        _: &str,
    ) -> Result<Option<bool>, crate::system::InfoRefusal> {
        self.state().git.is_closed(request)
    }

    fn request_head(
        &self,
        _: Option<&Path>,
        request: &crate::system::MergeRequest,
        _: &str,
    ) -> Result<crate::system::RequestHead, crate::system::InfoRefusal> {
        self.state().git.head(request)
    }

    fn prepare_request(
        &self,
        _: Option<&Path>,
        request: &crate::system::MergeRequest,
        info: Option<crate::system::RequestInfo>,
    ) -> Result<crate::system::PreparedRequest, Failure> {
        self.state().git.prepare(request, info)
    }

    fn refresh_request(
        &self,
        (_, opened_repository): (&Path, &Path),
        request: &crate::system::MergeRequest,
        info: Option<crate::system::RequestInfo>,
        copy: &crate::system::ReviewCopy,
    ) -> Result<crate::system::PreparedRequest, Failure> {
        self.state()
            .git
            .refresh(opened_repository, (request, info), copy)
    }

    fn check_dependencies(
        &self,
        copy: &crate::system::ReviewCopy,
        _: &crate::system::PreparedRequest,
        _: &Path,
    ) -> Result<(), Failure> {
        self.state().git.dependencies.link(copy);

        Ok(())
    }

    fn lay_out_request(
        &self,
        request: &crate::system::PreparedRequest,
        project: &Path,
        _: Option<std::sync::Arc<crate::system::ReviewCopy>>,
    ) -> Result<std::sync::Arc<crate::system::ReviewCopy>, Failure> {
        self.state().git.lay_out(request, project)
    }

    fn open_window(&self, root: &Path) -> Result<(), Failure> {
        self.state().git.launches.push(root.to_owned());

        Ok(())
    }

    fn format(&self, job: &FormatJob) -> Result<String, FormatError> {
        let mut state = self.state();
        if !job.runs_project_programs
            && matches!(state.project_code, Some(ProjectCode::Settings(_)))
        {
            return Err(UiText::ProjectSettingsNotAllowed.into());
        }
        state.format_jobs.push(job.clone());
        match state.formatter_reply.clone() {
            FormatterReply::SameText => Ok(job.text.text()),
            FormatterReply::Text(text) => Ok(text),
            FormatterReply::Fails(error) => Err(error),
            FormatterReply::Panics => {
                drop(state);
                panic!("форматирование упало")
            }
        }
    }

    fn project_code(&self, _: &FormatJob) -> Option<ProjectCode> {
        self.state().project_code.clone()
    }

    fn run_checks(&self, mut job: CheckJob, is_needed: &dyn Fn() -> bool) -> CheckResults {
        let must_panic = |target: &system::CheckTarget| target.path.ends_with("упадёт.rs");
        assert!(!job.targets.iter().any(must_panic), "проверка упала");
        let mut state = self.state();
        state.check_job_count += 1;
        // По записи программы не запускаются: вместо каждой проверки идёт команда, которая молчит.
        if state.recording.is_some() {
            job.checks
                .iter_mut()
                .for_each(|check| check.command = "true".into());
        }
        drop(state);

        pepe_lib::diag::checks::inspect_job(job, is_needed)
    }

    fn preview(&self, path: &Path, text: &str, mut images: Images) -> (PreviewContent, Images) {
        assert!(!text.contains("упадёт"), "разбор предпросмотра упал");
        let preview = preview::parse(path, text, &mut images);

        (preview, images)
    }

    fn markdown_page(&self, path: &Path) -> Result<Arc<Vec<Block>>, Failure> {
        viewers::markdown_page::open(path)
    }

    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), Failure> {
        Document::open(path)
    }

    /// Поддельная страница - квадрат, цвет которого зависит от её номера.
    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture> {
        let _ = document;
        let mut state = self.state();
        state.rendered_pages.push((page, width));

        (state.broken_page != Some(page)).then(|| Picture {
            width,
            height: width,
            pixels: vec![0x0010_2030 + page as u32; width * width],
            frames: Vec::new(),
        })
    }

    /// Без заданного ответа ключ и `gh` работают под octocat.
    fn github_status(&self) -> crate::system::GithubStatus {
        self.panic_in_connections();
        (self.state().github.clone()).unwrap_or(crate::system::GithubStatus {
            ssh: Ok("octocat".into()),
            gh: crate::system::GhLogin::SignedIn("octocat".into()),
        })
    }

    fn gitlab_status(&self, host: &str, is_configured: bool) -> crate::system::GitlabStatus {
        self.panic_in_connections();
        let state = self.state();
        let from_environment = (state.environment_token.as_ref()).filter(|_| is_configured);

        crate::system::GitlabStatus {
            ssh: match host {
                "git.нет" => Err("Permission denied (publickey).".into()),
                _ => Ok("d.belov".into()),
            },
            token: match state.tokens.get(host).or(from_environment) {
                Some(token) => crate::system::TokenStatus::Valid {
                    mask: pepe_lib::vcs::connections::masked(token),
                    expiry_date: Some("2027-03-14".into()),
                },
                None => crate::system::TokenStatus::Missing,
            },
        }
    }

    fn save_token(&self, host: &str, token: &str) -> Result<(), Failure> {
        let mut state = self.state();
        let program = pepe_lib::platform::secrets::PROGRAM.expect("программа связки ключей");
        if state.missing_programs.iter().any(|name| name == program) {
            return Err(not_started(program, io::ErrorKind::NotFound.into()));
        }
        if let Some(error) = state.keyring_error.clone() {
            return Err(Failure::new(UiText::KeyringRefused, error));
        }
        match token {
            "" => state.tokens.remove(host),
            token => state.tokens.insert(host.to_owned(), token.to_owned()),
        };

        Ok(())
    }

    fn cancel_request(&self, _: SubscriptionId, request: RequestId) {
        let mut state = self.state();
        let count_before = state.delayed_replies.len();
        state.delayed_replies.retain(|reply| reply.id != request);
        state.cancelled_requests += count_before - state.delayed_replies.len();
    }

    /// Список не зависит от настоящего: каждый выпуск менял бы итоги записей.
    fn changelog(&self) -> &'static str {
        "# Список изменений\n\n## 1.0.0-beta.1 - 2026-12-21\n\n- Первая бета\n\
         - Ключ `pepe --version`\n"
    }

    fn local_time(&self) -> Option<LocalTime> {
        const STARTED: u64 = 1_797_861_720;
        let state = self.state();
        if state.updates.has_no_clock {
            return None;
        }
        let elapsed = self.now().duration_since(self.started_at).as_secs();
        let seconds = STARTED + elapsed + state.updates.slept - state.updates.clock_lag;
        let (year, month, day) = pepe_lib::infra::util::date(seconds);

        Some(LocalTime {
            seconds,
            date: (year as u16, month as u8, day as u8),
            hour: (seconds / 3600 % 24) as u8,
            minute: (seconds / 60 % 60) as u8,
        })
    }

    fn update_setup(&self) -> UpdateSetup {
        self.state().updates.setup.clone()
    }

    fn linked_version(&self) -> Option<Version> {
        self.state().updates.linked_version.clone()
    }

    fn fetch_description(&self) -> Result<SignedDescription, UpdateError> {
        let updates = &mut self.state().updates;
        updates.fetch_count += 1;
        match updates.latest.as_str() {
            "" => Err(UpdateError::NoConnection("github.com".into())),
            json => Ok(SignedDescription {
                json: json.into(),
                signature: b"signature".to_vec(),
            }),
        }
    }

    fn open_description(&self, signed: &SignedDescription) -> Result<Description, UpdateError> {
        if signed.signature != b"signature" {
            return Err(UpdateError::BadSignature);
        }
        Description::parse(&signed.json).ok_or(UpdateError::BadDescription)
    }

    fn download_update(
        &self,
        _: &Description,
        report: &dyn Fn(usize),
        is_needed: &dyn Fn() -> bool,
    ) -> Result<PathBuf, UpdateError> {
        let updates = &mut self.state().updates;
        updates.downloads.push(is_needed());
        if !is_needed() {
            return Err(UpdateError::Cancelled);
        }
        updates.progress.iter().for_each(|&size| report(size));

        updates
            .download_error
            .take()
            .map_or(Ok("pepe.tar.gz".into()), Err)
    }

    fn install_update(&self, version: &Version, archive: &Path) -> Result<(), UpdateError> {
        assert_eq!(archive, Path::new("pepe.tar.gz"));
        let updates = &mut self.state().updates;
        updates.installs.push(version.to_string());
        if let Some(error) = updates.install_error.take() {
            return Err(error);
        }
        updates.linked_version = Some(version.clone());

        Ok(())
    }

    fn write_markdown_page(&self, name: &str, text: &str) -> Result<PathBuf, Failure> {
        if let Some(failure) = self.state().write_failure {
            return Err(failure.error().into());
        }

        store::write_markdown_page(Some(&self.state_dir), name, text)
    }

    fn stop_subscription(&self, id: SubscriptionId) {
        let mut state = self.state();
        assert!(
            state.servers.remove(&id).is_some() | state.watches.remove(&id).is_some(),
            "погашено неоткрытое"
        );
    }
}

impl Drop for FakeSystem {
    fn drop(&mut self) {
        for dir in [&self.dir, &self.state_dir, &self.config_dir()] {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
