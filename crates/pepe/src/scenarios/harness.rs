//! Помощники сценариев: окно с настоящим исполнителем и поддельной системой, которое получает сырой
//! ввод, как от пользователя.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs, io,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use lsp_types::{
    DocumentSymbolResponse, Position,
    request::{DocumentSymbolRequest, HoverRequest, InlayHintRequest, Request as _},
};
use pepe_core::{Buffer, FileEncoding, IndentationLayer, Snapshot};
use pepe_lib::{
    config::settings::Settings,
    diag::Problem,
    editor::split_tree::PaneId,
    files::{RestoreError, Trash, disk::save, file_ops},
    keymap::key_press::{KeyPress, press},
    lsp::{
        self,
        registry::{self, ServerEntry},
    },
    platform::environment,
    search::files::project_files,
    session::rescue_files::{WindowCopies, decode_utf8, read_all, remove_copy},
    viewers::{
        self,
        archive::{self, ArchiveContents, Format},
        kind::ContentKind,
        pdf::Document,
        preview::{self, PreviewContent},
        preview_images::Images,
    },
};
use pepe_ui::{
    draw::{
        DrawList, Raster,
        parts::{Focus, Tone, row_height},
    },
    keys::{KeyAction, KeyName, Mods, Shortcut},
    picture::Picture,
    text::{Phrase, UiText, t},
};
use serde_json::{Value, json};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::probes::ObserverProbeMsg;
use crate::{
    completion::view::CompletionList,
    config::{
        msg::ConfigMsg,
        view::{Language, ToolCommands, WrapSetting},
    },
    disk::view::PendingWrite,
    exec::{
        ComponentCall, ComponentId, Exec, StoredView,
        input::{self, Action, Button},
        panic_injection::{self, InjectedPanic},
        place_of,
        view::{
            Area, AreaId, AreaKey, EDITOR, FileQuestion, OpenCause, Place, PlaceId, Point, Project,
            Rect, Stack, Window, WindowView,
        },
        work::{FinishedWork, PendingReply, RequestId, SubscriptionId, SubscriptionSender},
    },
    file_ops::view::NameField,
    files::view::{ExpandedFolders, FileTree, TREE, TreeRowView},
    hints::view::{Hover, SignatureHint},
    layout::view::FilesPanelWidth,
    panes::view::{ShownFiles, Tabs, tab_bar_area, text_area},
    popup::{
        msg::{Anchor, PopupMsg},
        view::{Dialog, OpenMenu},
    },
    preview::view::PreviewPane,
    search::view::INPUT_LINE,
    search::view::{Prompt, PromptView, SearchKind, TYPING_DELAY},
    servers::view::{Outline, Problems, ProblemsView},
    status::view::Notice,
    system::{
        self, ChatEvent, ChatStart, ChatUpdate, CheckJob, CheckResults, ClipboardReadFn,
        ClipboardText, DocumentNotice, FileChange, FileStamp, GrammarPool, HighlightRequest,
        InstallResult, Installable, ParseResult, ProjectMatches, ProjectQuery, Replacement,
        Requirement, RescuedFile, RescuedFiles, ServerEvent, ServerNotification, ServerStart,
        System, SystemClipboard, UnpackedArchive, WatchEvent, WriteError, store,
    },
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Text, Viewport, search_preview_text},
    },
};

pub const ROW_HEIGHT: f64 = 20.0;
/// Если работа не кончилась за столько кругов, она порождает сама себя.
const MAX_WORK_ROUNDS: usize = 5000;
/// Высота середины заголовка окна: на ней стоят его кнопки.
pub const TITLE_BUTTON_Y: f64 = 19.0;
pub const WIDTH: f64 = 800.0;
pub const HEIGHT: f64 = 400.0;

/// Так начинаются имена серверов, которые отвечают по записи.
const RECORDED_SERVER_PREFIX: &str = "подложной сервер ";

/// Машина, на которой сделана запись: пока она задана, система отвечает только по ней.
#[derive(Default)]
pub struct RecordedMachine {
    /// Программы, которые есть на машине.
    pub programs: Vec<String>,
    /// Ответы серверов по модулям языков.
    pub servers: BTreeMap<usize, BTreeMap<String, Value>>,
}

struct Server {
    start: ServerStart,
    started_at: Instant,
    documents: BTreeMap<PathBuf, Snapshot>,
    feed: SubscriptionSender<ServerEvent>,
}

impl Server {
    fn language(&self) -> Language {
        first_language(&self.start)
    }
}

/// Первый язык сервера, которого запустили командой поддельной системы.
fn first_language(start: &ServerStart) -> Language {
    let name = lsp::server_name(&start.command).unwrap();
    let module = match name.strip_prefix(RECORDED_SERVER_PREFIX) {
        Some(module) => module.parse().ok(),
        None => Language::TABLE.iter().position(|(_, it)| *it == name),
    };

    Language::TABLE[module.expect("команду дал поддельная система")].0
}

/// Считает ответ сервера по параметрам вопроса.
type ComputeReply = Box<dyn Fn(&Value) -> Value + Send>;

/// Готовый ответ сервера, который ещё не послан.
struct DelayedReply {
    id: RequestId,
    send: Box<dyn FnOnce() + Send>,
}

/// Процесс чата: с чем он запущен, что ему сказали и как ответили на его запросы разрешений.
struct Chat {
    start: ChatStart,
    feed: SubscriptionSender<ChatEvent>,
    messages: Vec<String>,
    permission_answers: Vec<(String, bool)>,
}

struct FakeState {
    now: Instant,
    watches: BTreeMap<SubscriptionId, (PathBuf, SubscriptionSender<WatchEvent>)>,
    chats: BTreeMap<SubscriptionId, Chat>,
    /// Номер последней сессии чата.
    last_session: u64,
    /// С чем запускали чаты, по порядку.
    started_chats: Vec<ChatStart>,
    servers: BTreeMap<SubscriptionId, Server>,
    delayed_replies: Vec<DelayedReply>,
    /// Сколько вопросов отменили, пока сервер держал ответ на них.
    cancelled_requests: usize,
    /// Уведомления серверам: "open a.rs", "change a.rs", "close a.rs".
    notices: Vec<String>,
    started_server_count: usize,
    /// Языки, чей сервер упал при запуске: второй раз его не запускают.
    failed_servers: BTreeSet<Language>,
    /// Сколько слежек открыто за всё время.
    watches_opened_total: usize,
    hover_requests: usize,
    read_count: usize,
    /// Запись файлов отказывает.
    writes_fail: bool,
    /// Чтение файлов отказывает.
    reads_fail: bool,
    /// Файл исчезнет перед следующим чтением.
    delete_before_read: bool,
    /// Язык, чьей грамматики нет, и номер установки, при которой её не нашли.
    missing_grammar: Option<(Language, Option<u64>)>,
    /// Имена разобранных файлов по порядку.
    parsed_files: Vec<String>,
    /// Имена программ, которых на машине нет.
    missing_programs: Vec<String>,
    /// Сколько раз проверяли окружение.
    environment_check_count: usize,
    /// Чем кончится установка программы.
    install_result: InstallResult,
    installs: Vec<Installable>,
    /// Отказ, которым кончается поиск команды сервера.
    server_lookup_error: Option<String>,
    /// С чем запускали серверы, по порядку.
    server_starts: Vec<ServerStart>,
    /// По каждой правке, посланной серверам: послана ли она диапазоном.
    changes_by_range: Vec<bool>,
    /// Серверы, чьи команды искали, и корни проектов, для которых их искали.
    server_lookups: Vec<(String, PathBuf)>,
    /// Что сервер отвечает на приветствие; `None` - молчит.
    capabilities: Option<Value>,
    /// Ответы, которые задал сценарий: метод и ответ или текст отказа.
    scripted_replies: Vec<(String, Result<Value, String>)>,
    /// Ответы, которые сценарий считает по параметрам вопроса.
    computed_replies: Vec<(String, ComputeReply)>,
    /// Вопросы серверам: метод и параметры.
    server_requests: Vec<(String, Value)>,
    opened_urls: Vec<String>,
    /// Файлы, которые открыли программой системы.
    externally_opened: Vec<PathBuf>,
    /// Сколько заданий проверок выполнено; задание с файлом `упадёт.rs` паникует.
    check_job_count: usize,
    /// Нарисованные страницы PDF: номер и ширина.
    rendered_pages: Vec<(usize, usize)>,
    recording: Option<RecordedMachine>,
    /// Приписка к ответам сервера: сменив её, сценарий отличает новый ответ от прежнего.
    reply_mark: &'static str,
    clipboard: SystemClipboard,
    /// Отказ чтения буфера обмена.
    clipboard_error: Option<String>,
    /// Файл, который изменят снаружи между чтением и записью замены, и его новый текст.
    changed_during_replace: Option<(PathBuf, String)>,
    /// Сколько раз обходили проект и сколько раз искали по нему.
    project_scan_count: usize,
    project_search_count: usize,
    /// Сколько поисков началось, когда их уже отменили.
    stale_search_count: usize,
    /// Обход проекта сообщает, что показал не всё.
    scan_is_truncated: bool,
    /// Прочитанные каталоги по порядку.
    listed_dirs: Vec<PathBuf>,
    /// Сколько файлов убрано в корзину.
    trashed_count: usize,
    /// Корзина отказывает.
    trash_fails: bool,
    /// Возврат из корзины паникует.
    restore_panics: bool,
    git: super::vcs::Git,
    /// Прочитанные файлы по порядку.
    read_files: Vec<PathBuf>,
    /// Файлы, аварийная копия которых записана, по порядку записи.
    copied_files: Vec<PathBuf>,
    /// Поиск по проекту просматривает не все файлы.
    search_is_incomplete: bool,
    /// Сколько разборов начато от прежнего дерева.
    partial_parse_count: usize,
    /// Каталог, который пользователь выберет в окошке системы.
    chosen_folder: Option<PathBuf>,
    /// Чтение и запись каталога состояния паникуют.
    read_state_panics: bool,
    write_state_panics: bool,
}

pub struct FakeSystem {
    dir: PathBuf,
    /// Каталог состояния: в нём лежат аварийные копии.
    state_dir: PathBuf,
    copies: Mutex<WindowCopies>,
    state: Mutex<FakeState>,
}

impl FakeSystem {
    fn backups_dir(&self) -> Option<PathBuf> {
        store::backups_dir(Some(&self.state_dir))
    }

    fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Сколько байт во всех файлах проекта, какими их видит сервер: открытые - по присланным
    /// текстам, остальные - с диска.
    fn visible_bytes(&self, server_id: SubscriptionId) -> u64 {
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

fn dir_entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect()
}

fn file_stamp(metadata: &fs::Metadata) -> FileStamp {
    (metadata.modified().ok(), metadata.len())
}

impl FakeSystem {
    /// Каталог корзины: для каждого убранного файла в нём свой каталог, названный меткой.
    fn trash_dir(&self) -> PathBuf {
        self.state_dir.join("корзина")
    }
}

/// Корзина лежит рядом с проектом: в каталоге метки хранятся прежний путь и сам убранный файл.
impl Trash for FakeSystem {
    fn trash(&self, path: &Path) -> Result<Option<OsString>, String> {
        let mut state = self.state();
        if state.trash_fails {
            return Err("корзина отказала".into());
        }
        state.trashed_count += 1;
        let id = state.trashed_count.to_string();
        let entry_dir = self.trash_dir().join(&id);
        fs::create_dir_all(&entry_dir).unwrap();
        fs::write(entry_dir.join("откуда"), path.to_str().unwrap()).unwrap();
        fs::rename(path, entry_dir.join("что")).map_err(|error| error.to_string())?;

        Ok(Some(id.into()))
    }

    fn restore(&self, id: &OsStr) -> Result<(), RestoreError> {
        let must_panic = self.state().restore_panics;
        assert!(!must_panic, "корзина упала");
        let entry_dir = self.trash_dir().join(id);
        let failed = |error: io::Error| RestoreError::Failed(error.to_string());
        let original_path =
            fs::read_to_string(entry_dir.join("откуда")).map_err(|_| RestoreError::Missing)?;
        fs::rename(entry_dir.join("что"), original_path).map_err(failed)?;

        fs::remove_dir_all(entry_dir).map_err(failed)
    }
}

impl System for FakeSystem {
    fn now(&self) -> Instant {
        self.state().now
    }

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<pepe_core::DiskEntry>> {
        assert!(!dir.ends_with("упадёт"), "чтение каталога упало");
        self.state().listed_dirs.push(dir.to_owned());

        file_ops::read(dir)
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<FileStamp>> {
        match fs::metadata(path) {
            Ok(metadata) => Ok(Some(file_stamp(&metadata))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn editorconfig(&self, path: &Path) -> IndentationLayer {
        pepe_lib::config::editorconfig::indentation(path)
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
            return Err(io::Error::other("нет прав"));
        }
        drop(state);
        let stamp = file_stamp(&fs::metadata(path)?);

        Ok((ContentKind::read(path, encoding)?, stamp))
    }

    fn write_settings(
        &self,
        file: &Path,
        values: &[(String, Option<String>)],
    ) -> Result<String, String> {
        assert!(!file.ends_with("упадёт.conf"), "запись настроек упала");
        if self.state().writes_fail {
            return Err("нет прав".into());
        }

        save::write_settings(file, values, self.backups_dir().as_deref())
    }

    fn rescue(&self, root: &Path, text: &Snapshot) -> bool {
        self.state().copied_files.push(text.path().to_owned());

        store::rescue(Some(&self.state_dir), &self.copies, root, text)
    }

    fn forget_own_rescued(&self, path: &Path, revision: u64) {
        store::lock(&self.copies).forget(path, revision);
    }

    fn rescued(&self, root: &Path) -> RescuedFiles {
        store::rescued(Some(&self.state_dir), root)
    }

    fn forget_rescued(&self, copies: &[PathBuf]) {
        copies.iter().for_each(|copy| remove_copy(copy));
    }

    fn read_state(&self, name: &Path) -> Option<Vec<u8>> {
        assert!(!self.state().read_state_panics, "чтение состояния упало");
        store::read_state(Some(&self.state_dir), name)
    }

    fn write_state(&self, files: &[(PathBuf, Vec<u8>)]) {
        assert!(!self.state().write_state_panics, "запись состояния упала");
        store::write_state(Some(&self.state_dir), files);
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn home(&self) -> Option<PathBuf> {
        None
    }

    fn choose_folder(&self) -> Option<PathBuf> {
        self.state().chosen_folder.clone()
    }

    fn create(&self, path: &Path, text: &str) -> io::Result<()> {
        if self.state().writes_fail {
            return Err(io::Error::other("нет прав"));
        }
        pepe_lib::editor::tabs::create(path, text)
    }

    fn write(
        &self,
        snapshot: &Snapshot,
        overwrite_read_only: bool,
    ) -> Result<FileStamp, WriteError> {
        assert!(!snapshot.text().contains('§'), "запись упала");
        // Файл с "нельзя" в имени не пишется даже у root, которому права не помеха.
        let is_forbidden = snapshot.path().to_string_lossy().contains("нельзя");
        if self.state().writes_fail || is_forbidden {
            return Err(io::Error::other("нет прав").into());
        }

        save::write(snapshot, overwrite_read_only, self.backups_dir().as_deref())
    }

    /// Набор грамматик один на все сценарии: готовить его долго.
    fn highlight(
        &self,
        request: &HighlightRequest,
        installation: u64,
    ) -> Result<ParseResult, String> {
        static HIGHLIGHTING: LazyLock<GrammarPool> = LazyLock::new(GrammarPool::default);
        let file_name = request.text.path().file_name().unwrap().to_string_lossy();
        assert!(!request.text.text().contains('¶'), "разбор упал");
        let mut state = self.state();
        state.parsed_files.push(file_name.into_owned());
        state.partial_parse_count += usize::from(request.previous.is_some());
        if let Some((language, missing_since)) = &mut state.missing_grammar
            && *language == request.language
            && *missing_since.get_or_insert(installation) == installation
        {
            return Err("грамматики нет".into());
        }
        drop(state);

        // Разборов разом бывает не больше, чем потоков у сценариев. Лишний набор готовится долго, и
        // проверка срабатывает раньше.
        let pool_count = HIGHLIGHTING.created_count();
        assert!(
            pool_count <= 64,
            "наборов грамматик приготовлено {pool_count}: разобравший свой не вернул"
        );

        HIGHLIGHTING.parse(request, 0)
    }

    fn copy(&self, text: ClipboardText) {
        self.state().clipboard.copy(text);
    }

    fn paste(&self) -> ClipboardReadFn {
        let state = self.state();
        match state.clipboard_error.clone() {
            Some(error) if error.is_empty() => Box::new(|| panic!("чтение буфера упало")),
            Some(error) => Box::new(|| Err(error)),
            None => state.clipboard.paste(),
        }
    }

    fn list_project_files(
        &self,
        root: &Path,
        is_needed: &dyn Fn() -> bool,
    ) -> (Vec<PathBuf>, bool) {
        assert!(!root.join("упадёт.txt").exists(), "обход упал");
        let mut state = self.state();
        state.project_scan_count += 1;
        let is_truncated = state.scan_is_truncated;
        drop(state);
        let (files, _) = project_files(root, &|| !is_needed());

        (files, is_truncated)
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
        let is_incomplete = state.search_is_incomplete;
        drop(state);

        ProjectMatches {
            is_incomplete,
            ..system::search_project(query, is_needed)
        }
    }

    fn has_matches(&self, path: &Path, replacement: &Replacement) -> bool {
        system::has_matches(path, replacement)
    }

    fn replace_in_file(&self, path: &Path, replacement: &Replacement) -> Result<usize, String> {
        let text = fs::read_to_string(path).unwrap_or_default();
        assert!(!text.contains('§'), "запись упала");
        let mut state = self.state();
        if state.writes_fail {
            return Err(replacement.failure_message(path, "нет прав"));
        }
        let outside_change = state.changed_during_replace.take_if(|(it, _)| it == path);
        drop(state);

        system::replace_in_file(path, replacement, self.backups_dir().as_deref(), || {
            if let Some((path, text)) = outside_change {
                fs::write(path, text).unwrap();
            }
        })
    }

    fn watch(&self, root: PathBuf, feed: SubscriptionSender<WatchEvent>) {
        let mut state = self.state();
        state.watches_opened_total += 1;
        state.watches.insert(feed.id(), (root, feed));
    }

    fn start_server(&self, start: ServerStart, feed: SubscriptionSender<ServerEvent>) {
        let mut state = self.state();
        state.started_server_count += 1;
        state.server_starts.push(start.clone());
        let capabilities = match &state.recording {
            Some(recording) => {
                let module = first_language(&start).module();

                Some(json!({"result": recording.servers[&module]["initialize"]}))
            }
            None => state.capabilities.clone(),
        };
        if let Some(capabilities) = capabilities {
            feed.send(ServerEvent::from_initialize(&mut capabilities.clone()));
        }
        let server = Server {
            start,
            started_at: state.now,
            documents: BTreeMap::new(),
            feed: feed.clone(),
        };
        state.servers.insert(feed.id(), server);
    }

    /// Текст после правки диапазоном обязан совпасть с целым текстом, присланным вместе с ней.
    fn notify_server(&self, server_id: SubscriptionId, notice: DocumentNotice) {
        let mut state = self.state();
        let notice_kind = match &notice {
            DocumentNotice::Open { .. } => "open",
            DocumentNotice::Change { .. } => "change",
            DocumentNotice::Close(_) => "close",
        };
        let path = notice.path().to_owned();
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        state.notices.push(format!("{notice_kind} {file_name}"));
        if let DocumentNotice::Change { part, .. } = &notice {
            state.changes_by_range.push(part.is_some());
        }
        let Some(server) = state.servers.get_mut(&server_id) else {
            return;
        };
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
                if let Some((part, range)) = part.and_then(|it| Some((it.clone(), it.range?))) {
                    let (start, end) =
                        (offset(&old_text, range.start), offset(&old_text, range.end));
                    let edited = [&old_text[..start], &part.text, &old_text[end..]].concat();
                    assert_eq!(edited, text.text(), "правка диапазоном");
                }
            }
            DocumentNotice::Close(_) => {
                assert!(
                    server.documents.remove(&path).is_some(),
                    "didClose закрытого"
                );
            }
        }
    }

    fn ask_server(
        &self,
        server_id: SubscriptionId,
        method: &'static str,
        params: Value,
        answer: PendingReply<Result<Value, String>>,
    ) {
        let visible_bytes = self.visible_bytes(server_id);
        let mut state = self.state();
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
        let reply = match scripted_reply {
            _ if computed_reply.is_some() => {
                Ok(computed_reply.map(|(_, compute)| compute(&params)).unwrap())
            }
            Some((_, reply)) => reply.clone(),
            None if state.recording.is_some() => match state.recorded_reply(server_id, method) {
                Some(reply) => Ok(reply),
                // Ответа в записи нет: сервер молчит.
                None => return,
            },
            None => Ok(state.default_reply(server_id, (method, &params), visible_bytes)),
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
    ) -> Result<Vec<OsString>, String> {
        let mut state = self.state();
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
            Some(error) => Err(error.clone()),
            // У модулей одной записи команда одна.
            None => Ok(vec![Language::MODULES[entry.modules[0]].into()]),
        }
    }

    fn check_environment(&self, claude: &str, servers: &[ServerEntry]) -> Vec<Requirement> {
        let mut state = self.state();
        state.environment_check_count += 1;
        if let Some(recording) = &state.recording {
            let is_installed = |name: &str| recording.programs.iter().any(|it| it == name);
            let find_program =
                |name: &str| is_installed(name).then(|| Path::new("/usr/bin").join(name));
            let file_exists = |path: &Path| path.extension().is_some_and(|it| it == "so");
            let grammar_path =
                |name: &str| Some(Path::new("/d/grammars").join(format!("{name}.so")));

            return environment::check_environment(
                claude,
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
        let grammar_path = |name: &str| {
            is_installed(name).then(|| Path::new("/data/grammars").join(format!("{name}.so")))
        };

        environment::check_environment(
            claude,
            servers,
            find_program,
            file_exists,
            file_exists,
            grammar_path,
            Path::new("/data"),
        )
    }

    fn install(&self, installable: Installable) -> InstallResult {
        let mut state = self.state();
        state.installs.push(installable);

        std::mem::replace(&mut state.install_result, InstallResult::Done)
    }

    fn open_url(&self, address: &str) -> Result<(), String> {
        self.state().opened_urls.push(address.to_owned());

        Ok(())
    }

    fn picture(&self, path: &Path) -> Result<Picture, String> {
        assert!(!path.ends_with("упадёт.png"), "чтение картинки упало");

        viewers::picture::open(path)
    }

    /// Поддельные ffprobe и ffmpeg дают кадр 2 на 1 и сведения о видео, а из файла с текстом
    /// "битое" кадра не получают.
    fn video_preview(&self, path: &Path) -> Result<(Picture, String), String> {
        let missing_programs = self.state().missing_programs.clone();
        if let Some(name) = ["ffprobe", "ffmpeg"]
            .iter()
            .find(|it| missing_programs.iter().any(|missing| missing == *it))
        {
            let error = format!("{name}: не найден");
            return Err(Phrase::NeedPackage {
                error: &error,
                package: "ffmpeg",
            }
            .to_string());
        }
        if fs::read_to_string(path).map_err(|error| error.to_string())? == "битое" {
            return Err(t(UiText::FfmpegNoFrame).into());
        }
        let frame = Picture {
            width: 2,
            height: 1,
            pixels: vec![0xff00_0000, 0xffff_ffff],
            frames: Vec::new(),
        };

        Ok((frame, "0:01 · h264".into()))
    }

    fn archive(&self, path: &Path, format: Format) -> (Result<ArchiveContents, String>, String) {
        (archive::list(path, format), archive::target_name(path))
    }

    fn unpack(&self, path: &Path, format: Format) -> (Result<UnpackedArchive, String>, String) {
        let target = archive::target(path);
        let result = archive::extract(path, format, &target);
        let result = result.map(|skipped| UnpackedArchive { target, skipped });

        (result, archive::target_name(path))
    }

    fn open_externally(&self, path: &Path) -> Result<(), String> {
        self.state().externally_opened.push(path.to_owned());

        Ok(())
    }

    fn git(&self, dir: &Path, arguments: &[&str], timeout: Duration) -> Result<String, String> {
        let state = &mut self.state();
        let is_missing = state.missing_programs.iter().any(|name| name == "git");

        state.git.run(is_missing, dir, arguments, timeout)
    }

    fn checkout(&self, root: &Path, name: &str, is_remote: bool) -> Result<(), String> {
        self.state().git.checkout(root, name, is_remote)
    }

    fn prepare_review(
        &self,
        _: Option<&Path>,
        target: &crate::system::ReviewTarget,
        report_step: &dyn Fn(usize),
    ) -> crate::system::PreparedReview {
        let prepared = self.state().git.prepare(target);
        report_step(1);

        prepared
    }

    fn open_window(
        &self,
        root: &Path,
        base: Option<&str>,
        label: Option<&str>,
    ) -> Result<(), String> {
        self.state().git.launch(root, base, label)
    }

    fn run_checks(&self, mut job: CheckJob) -> CheckResults {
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

        pepe_lib::diag::checks::inspect_job(job)
    }

    fn preview(&self, path: &Path, text: &str, mut images: Images) -> (PreviewContent, Images) {
        assert!(!text.contains("упадёт"), "разбор предпросмотра упал");
        let preview = preview::parse(path, text, &mut images);

        (preview, images)
    }

    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), String> {
        Document::open(path)
    }

    /// Поддельная страница - квадрат, цвет которого зависит от её номера.
    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture> {
        let _ = document;
        self.state().rendered_pages.push((page, width));

        Some(Picture {
            width,
            height: width,
            pixels: vec![0x0010_2030 + page as u32; width * width],
            frames: Vec::new(),
        })
    }

    fn connections_report(&self, _: Option<&Path>, gitlab: &str) -> String {
        assert!(gitlab != "упадёт", "отчёт о подключениях упал");

        format!("git: есть\nGitLab {gitlab}: нет ключа")
    }

    fn cancel_request(&self, _: SubscriptionId, request: RequestId) {
        let mut state = self.state();
        let count_before = state.delayed_replies.len();
        state.delayed_replies.retain(|reply| reply.id != request);
        state.cancelled_requests += count_before - state.delayed_replies.len();
    }

    fn create_transcript(&self, home: &Path, title: &str) -> Result<PathBuf, String> {
        let mut state = self.state();
        state.last_session += 1;
        let transcript = home.join(format!("{}.md", state.last_session));
        fs::create_dir_all(home).unwrap();
        if !transcript.exists() {
            fs::write(&transcript, title).unwrap();
        }

        Ok(transcript)
    }

    fn start_chat(&self, start: ChatStart, feed: SubscriptionSender<ChatEvent>) {
        let mut state = self.state();
        state.started_chats.push(start.clone());
        let chat = Chat {
            start,
            feed,
            messages: Vec::new(),
            permission_answers: Vec::new(),
        };
        state.chats.insert(chat.feed.id(), chat);
    }

    fn send_to_chat(&self, chat_id: SubscriptionId, text: &str) {
        if let Some(chat) = self.state().chats.get_mut(&chat_id) {
            chat.messages.push(text.to_owned());
        }
    }

    fn answer_permission(&self, chat_id: SubscriptionId, id: &str, input: Option<Value>) {
        if let Some(chat) = self.state().chats.get_mut(&chat_id) {
            chat.permission_answers
                .push((id.to_owned(), input.is_some()));
        }
    }

    fn saved_chats(&self, home: &Path) -> Vec<(PathBuf, String)> {
        system::saved_chats(home)
    }

    fn stop_subscription(&self, id: SubscriptionId) {
        let mut state = self.state();
        assert!(
            state.servers.remove(&id).is_some()
                | state.watches.remove(&id).is_some()
                | state.chats.remove(&id).is_some(),
            "погашено неоткрытое"
        );
    }
}

/// Настройки сценариев: включены только Rust и Python, а сервер Python запускается командой
/// `command`.
fn scenario_settings(command: &str) -> Box<Settings> {
    let mut settings = Box::new(Settings::default());
    settings.servers[Language::Python.module()].command = command.into();
    let enabled_modules = [Language::Rust, Language::Python].map(Language::module);
    settings.languages = std::array::from_fn(|module| enabled_modules.contains(&module));
    // Поддельный сервер ставит подсказку в начало каждого текста: она сдвинула бы точки, в которые
    // нажимают сценарии.
    settings.inlays = false;

    settings
}

/// Что поддельный сервер отвечает на приветствие по умолчанию.
pub fn default_capabilities() -> Value {
    json!({"result": {"capabilities": {
        "textDocumentSync": 2,
        "documentSymbolProvider": true,
        "inlayHintProvider": true,
    }}})
}

/// Сколько байт в `text` до места `position` протокола.
fn offset(text: &str, position: Position) -> usize {
    let lines_before = text.split_inclusive('\n').take(position.line as usize);
    let line_start: usize = lines_before.map(str::len).sum();
    let line = text[line_start..].split('\n').next().unwrap();
    let chars = line
        .chars()
        .take(lsp::column(line, position.character as usize));

    line_start + chars.map(char::len_utf8).sum::<usize>()
}

impl FakeState {
    /// Записанный ответ сервера на вопрос `method`.
    fn recorded_reply(&self, server: SubscriptionId, method: &str) -> Option<Value> {
        let module = self.servers.get(&server)?.language().module();

        self.recording.as_ref()?.servers[&module]
            .get(method)
            .cloned()
    }

    /// Ответ, который сценарий не задал. На вопрос о слове - само слово и сколько байт в проекте
    /// видит сервер, на вопросы о структуре файла и о подсказках в коде - сколько байт в тексте.
    fn default_reply(
        &self,
        server: SubscriptionId,
        (method, params): (&str, &Value),
        visible_bytes: u64,
    ) -> Value {
        let reply_mark = self.reply_mark;
        let document_path = params["textDocument"]["uri"].as_str().and_then(lsp::path);
        let document =
            document_path.and_then(|path| self.servers.get(&server)?.documents.get(&path));
        let Some(document) = document else {
            return Value::Null;
        };
        let zero = json!({"line": 0, "character": 0});
        let size_label = format!("{} байт{reply_mark}", document.len_bytes());
        match method {
            HoverRequest::METHOD => {
                let position: Position =
                    serde_json::from_value(params["position"].clone()).unwrap();
                let line = document.line(position.line as usize);
                let column = lsp::column(&line, position.character as usize);
                let Some((start, end)) = document.word_at(position.line as usize, column) else {
                    return Value::Null;
                };
                let word: String = line.chars().skip(start).take(end - start).collect();

                json!({"contents": format!("{word}{reply_mark} {visible_bytes}")})
            }
            DocumentSymbolRequest::METHOD => {
                let range = json!({"start": zero, "end": zero});

                json!([{"name": size_label, "kind": 5, "range": range, "selectionRange": range}])
            }
            InlayHintRequest::METHOD => json!([{"position": zero, "label": size_label}]),
            _ => Value::Null,
        }
    }
}

/// Имя первого символа в структуре файла.
pub fn first_symbol_name(response: &DocumentSymbolResponse) -> &str {
    match response {
        DocumentSymbolResponse::Nested(symbols) => &symbols[0].name,
        DocumentSymbolResponse::Flat(symbols) => &symbols[0].name,
    }
}

impl Drop for FakeSystem {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
        let _ = fs::remove_dir_all(&self.state_dir);
    }
}

pub struct Harness {
    pub exec: Exec,
    pub system: Arc<FakeSystem>,
    reversed: bool,
    /// Точка прошлого щелчка.
    last_press: Option<Point>,
}

/// Окно без фокуса, масштаб 1.
pub fn window(width: f64, height: f64) -> WindowView {
    WindowView {
        width,
        height,
        scale: 1.0,
        maximized: false,
        focused: false,
    }
}

/// Надписи списка рисования без номеров строк: прямоугольник и текст.
pub fn lines(list: &DrawList) -> Vec<(Rect, String)> {
    let texts = list.texts().into_iter();
    // Номер строки отличается от кода только цветом: приглушённым или цветом курсора.
    let number_colors = [
        pepe_ui::draw::DEFAULT_STYLE.theme.dim,
        pepe_ui::draw::DEFAULT_STYLE.theme.accent,
    ];

    texts
        .filter(|it| {
            !number_colors.contains(&it.color) || !it.text.chars().all(|it| it.is_ascii_digit())
        })
        .map(|it| {
            let rect = Rect::new(it.left.into(), it.top.into(), it.width.into(), ROW_HEIGHT);

            (rect, it.text.to_owned())
        })
        .collect()
}

/// Компоненты редактора без тестовых.
pub fn editor_components() -> impl Iterator<Item = ComponentId> {
    let is_probe = |component: &ComponentId| {
        [ComponentId::EchoProbe, ComponentId::ObserverProbe].contains(component)
    };

    ComponentId::ALL
        .iter()
        .copied()
        .filter(move |component| !is_probe(component))
}

/// Играет сценарий дважды: получатели и итоги работ идут в прямом порядке, затем в обратном. После
/// каждого раза проверяет `Harness::check`.
pub fn in_both_orders(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::new(files, reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Имя закрытия окна для `Harness::act`.
pub const CLOSE: &str = "закрыть";

/// Нажатие по имени: один символ набирается, прочее - сочетание клавиш в раскладке US.
pub fn pressed(name: &str) -> KeyPress {
    match name.chars().count() {
        1 => press::text(name),
        _ => press::pressed(name),
    }
}

/// Модификаторы, названные через плюс.
pub fn mods(names: &str) -> Mods {
    let matching = Mods::NAMES
        .iter()
        .filter(|(_, name)| names.split('+').any(|it| it == *name));

    matching.fold(Mods::NONE, |all, (one, _)| all.with(*one))
}

/// Точка внутри ячейки `cell` ряда `row` области.
pub fn cell_point(exec: &Exec, area: &AreaKey, row: usize, cell: usize) -> Point {
    let place = place_of(exec, area).unwrap();
    assert!(!place.is_empty(), "область {area:?} скрыта");

    let views = exec.views();
    let width = f64::from(views.fonts().cell(views.style().scale));
    let gutter = match &area.area {
        AreaId::Text(path) => views
            .read::<Viewport>(path)
            .map_or(0.0, |it| it.grid.gutter.into()),
        _ => 0.0,
    };

    Point {
        x: place.x + gutter + (cell as f64 + 0.25) * width,
        y: place.y + (row as f64 + 0.5) * views.style().line() as f64,
    }
}

impl Harness {
    pub fn new(files: &[(&str, &str)], reversed: bool) -> Self {
        Harness::with_dirs(files, &[], reversed)
    }

    /// Кроме файлов, в проекте есть пустые каталоги `dirs`.
    pub fn with_dirs(files: &[(&str, &str)], dirs: &[&str], reversed: bool) -> Self {
        let mut h = Harness::not_started(files, reversed);
        for dir in dirs {
            fs::create_dir(h.path(dir)).unwrap();
        }
        h.begin();

        h
    }

    /// Открывает окно; настройки и путь их файла приходят сразу.
    pub fn begin(&mut self) {
        self.exec.start();
        self.send_settings();
    }

    /// Открывает окно просмотра ветки, как при запуске с ревизией: `Session` знает о нём с начала.
    pub fn begin_review(&mut self) {
        self.exec.start();
        self.exec.send(crate::session::msg::SessionMsg::Review);
        self.send_settings();
    }

    fn send_settings(&mut self) {
        self.exec
            .send(ConfigMsg::Settings(scenario_settings("pylsp")));
        let settings_file = self.settings_file();
        self.exec.send(ConfigMsg::SettingsPath {
            shown: settings_file.display().to_string(),
            file: Some(settings_file),
            home: None,
        });
        self.settle();
    }

    /// Файл настроек сценария. Он лежит рядом с проектом, а не внутри.
    pub fn settings_file(&self) -> PathBuf {
        self.system
            .dir
            .with_extension("config")
            .join("settings.conf")
    }

    /// Окно, которое ещё не открыли: его открывает `begin`.
    pub fn not_started(files: &[(&str, &str)], reversed: bool) -> Self {
        Harness::with_project(Harness::folder(files), window(WIDTH, HEIGHT), reversed)
    }

    /// Создаёт сценарию свой каталог с файлами `files`. Каталог состояния - рядом, с расширением
    /// `.state`.
    pub fn folder(files: &[(&str, &str)]) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir_name = format!("pepe-{}-{number}", std::process::id());
        let dir = std::env::temp_dir().join(dir_name);
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        dir
    }

    /// Окно `window` проекта `dir`. Его ещё не открыли.
    pub fn with_project(dir: PathBuf, window: WindowView, reversed: bool) -> Self {
        Harness::with_root(dir.clone(), dir, window, reversed)
    }

    /// Окно `window` с корнем проекта `root`; файлы сценария лежат в `dir`.
    pub fn with_root(dir: PathBuf, root: PathBuf, window: WindowView, reversed: bool) -> Self {
        panic_injection::inject(None);
        // У потока теста могли остаться стенограммы чатов прошлого сценария.
        pepe_lib::chat::fresh();
        let state = FakeState {
            now: Instant::now(),
            watches: BTreeMap::new(),
            chats: BTreeMap::new(),
            last_session: 0,
            started_chats: Vec::new(),
            servers: BTreeMap::new(),
            delayed_replies: Vec::new(),
            cancelled_requests: 0,
            notices: Vec::new(),
            started_server_count: 0,
            failed_servers: BTreeSet::new(),
            watches_opened_total: 0,
            hover_requests: 0,
            read_count: 0,
            writes_fail: false,
            reads_fail: false,
            delete_before_read: false,
            missing_grammar: None,
            parsed_files: Vec::new(),
            missing_programs: Vec::new(),
            environment_check_count: 0,
            install_result: InstallResult::Done,
            installs: Vec::new(),
            server_lookup_error: None,
            server_starts: Vec::new(),
            changes_by_range: Vec::new(),
            server_lookups: Vec::new(),
            capabilities: Some(default_capabilities()),
            scripted_replies: Vec::new(),
            computed_replies: Vec::new(),
            server_requests: Vec::new(),
            opened_urls: Vec::new(),
            externally_opened: Vec::new(),
            check_job_count: 0,
            rendered_pages: Vec::new(),
            recording: None,
            reply_mark: "",
            clipboard: SystemClipboard::default(),
            clipboard_error: None,
            changed_during_replace: None,
            project_scan_count: 0,
            project_search_count: 0,
            stale_search_count: 0,
            scan_is_truncated: false,
            listed_dirs: Vec::new(),
            trashed_count: 0,
            trash_fails: false,
            restore_panics: false,
            git: super::vcs::Git::default(),
            read_files: Vec::new(),
            copied_files: Vec::new(),
            search_is_incomplete: false,
            partial_parse_count: 0,
            chosen_folder: None,
            read_state_panics: false,
            write_state_panics: false,
        };
        let system = Arc::new(FakeSystem {
            dir: dir.clone(),
            state_dir: dir.with_extension("state"),
            copies: Mutex::default(),
            state: Mutex::new(state),
        });
        let exec = Exec::new(system.clone(), root, window, reversed);

        Harness {
            exec,
            system,
            reversed,
            last_press: None,
        }
    }

    /// Проверяет, что компоненты, исполнитель и система согласны между собой: у каждой вкладки есть
    /// текст, вопросы относятся к открытым файлам, подписки исполнителя совпадают с подписками
    /// системы, а повторная доставка `changed` ничего не меняет.
    pub fn check(&mut self) {
        self.settle();
        if self.exec.should_close() {
            return;
        }
        let components: Vec<ComponentId> = editor_components().collect();
        assert!(
            self.exec.resend_changes_nothing(&components),
            "повтор changed сменил опубликованное"
        );
        self.settle();

        let views = self.exec.views();
        let texts: BTreeSet<&PathBuf> = views.ids::<Text>().collect();
        let tab_path = |id: &PlaceId| match &id.area.area {
            AreaId::Text(path) if id.parent == EDITOR => Some(path.clone()),
            _ => None,
        };
        let tabs: BTreeSet<PathBuf> = views.ids::<Place>().filter_map(tab_path).collect();
        assert!(tabs.iter().eq(texts.iter().copied()), "{tabs:?} {texts:?}");
        for (path, opened) in self.exec.tabs() {
            assert_eq!(
                views.read::<Text>(&path).unwrap().opened,
                opened,
                "{path:?}"
            );
        }
        let is_previewed = |path: &PathBuf| {
            let mut places = views.ids::<Place>();
            let is_on_top = |id: &&PlaceId| views.read::<Place>(id).is_some_and(|it| it.on_top);

            places.any(|id| id.area == text_area(path.clone()) && is_on_top(&id))
        };
        for path in &texts {
            let is_temporary = views.read::<Text>(path).unwrap().temporary;
            assert!(
                !is_temporary || is_previewed(path),
                "временный без предпросмотра {path:?}"
            );
        }
        let shown_files = views.read::<ShownFiles>(&()).unwrap().paths();
        for path in shown_files {
            assert!(texts.contains(path), "показан закрытый {path:?}");
        }
        for (_, path) in views.ids::<FileQuestion>() {
            assert!(texts.contains(path), "вопрос о закрытом {path:?}");
        }
        assert!(
            views.ids::<PendingWrite>().next().is_none(),
            "запись не кончилась"
        );

        let state = self.system.state();
        let system_subscriptions: BTreeSet<SubscriptionId> = state
            .watches
            .keys()
            .chain(state.servers.keys())
            .chain(state.chats.keys())
            .copied()
            .collect();
        assert!(
            system_subscriptions
                .iter()
                .eq(self.exec.subscriptions().iter()),
            "подписки"
        );
        // За каталогом `.git` репозитория следит `Vcs`, когда узнаёт о нём.
        let git_dir = views.read::<Project>(&()).map(|root| root.join(".git"));
        let mut watched_dirs: Vec<&Path> = state.watches.values().map(|(dir, _)| &**dir).collect();
        watched_dirs.retain(|dir| Some(*dir) != git_dir.as_deref());
        watched_dirs.sort();
        // Без проекта следить не за чем.
        let root = views.read::<Project>(&()).into_iter();
        let root = root.filter(|root| !root.as_os_str().is_empty());
        let expected_dirs = root.chain(views.read::<ExpandedFolders>(&()).unwrap());
        let expected_dirs = expected_dirs.map(PathBuf::as_path);
        let expected_dirs: BTreeSet<&Path> = expected_dirs
            .chain(texts.iter().filter_map(|it| it.parent()))
            .collect();
        assert!(
            watched_dirs.iter().eq(expected_dirs.iter()),
            "слежка {watched_dirs:?}, показано {expected_dirs:?}"
        );
        let mut languages: Vec<Language> = state.servers.values().map(Server::language).collect();
        languages.sort();
        let count = languages.len();
        languages.dedup();
        assert_eq!(languages.len(), count, "серверов языка больше одного");
        for path in texts {
            let language = views.read::<Text>(path).and_then(|text| text.served_as());
            let Some(language) = language.filter(|_| state.server_lookup_error.is_none()) else {
                continue;
            };
            let custom_servers = &views.read::<ToolCommands>(&()).unwrap().servers;
            let Some(entry) = registry::entry(language.module(), custom_servers) else {
                continue;
            };
            let language_with_server = Language::TABLE[entry.modules[0]].0;
            if !state.missing_programs.contains(&entry.name) {
                let is_running_or_failed = languages.contains(&language_with_server)
                    != state.failed_servers.contains(&language_with_server);
                assert!(is_running_or_failed, "нет сервера {path:?}");
            }
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.system.dir.join(name)
    }

    /// Применяет настройки по умолчанию, изменённые в `change`.
    pub fn configure(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = Box::new(Settings::default());
        // Подсказки в коде выключены по той же причине, что и в `scenario_settings`.
        settings.inlays = false;
        change(&mut settings);
        self.exec.send(ConfigMsg::Settings(settings));
        self.settle();
    }

    /// Назначает действию `action` сочетание Ctrl+Alt+K.
    pub fn bind(&mut self, action: KeyAction) {
        let shortcut = Shortcut::new(Mods::CTRL.with(Mods::ALT), KeyName::Letter(b'K'));
        self.configure(|settings| settings.keymap.set(action, vec![shortcut]).unwrap());
    }

    /// Меняет размер окна.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.exec.window(window(width, height));
    }

    /// Точка на имени во вкладке файла `name`.
    pub fn tab(&self, name: &str) -> Point {
        let panes = &self.see::<Tabs>(&()).unwrap().panes;
        let tab_rows: Vec<_> = (panes.iter())
            .map(|pane| self.rows(&tab_bar_area(pane.id)))
            .collect();
        let found = tab_rows.iter().flatten().find(|(_, text)| text == name);
        let (rect, _) = found.unwrap_or_else(|| panic!("вкладки {name} не видно: {tab_rows:?}"));

        Point {
            x: rect.x + 2.0,
            y: rect.y + 5.0,
        }
    }

    /// Полоса вкладок панели с номером `index`, считая слева направо и сверху вниз.
    pub fn tab_bar(&self, index: usize) -> AreaKey {
        let panes = &self.see::<Tabs>(&()).unwrap().panes;

        tab_bar_area(panes.get(index).map_or(PaneId(u32::MAX), |pane| pane.id))
    }

    /// Дерево разрезов редактора.
    pub fn splits(&self) -> String {
        self.see::<Tabs>(&()).unwrap().splits.to_text()
    }

    /// Вкладки панелей, например "!a *b|c": звёздочкой отмечены показанные, "!" - активная панель.
    /// После единственной панели тоже стоит "|".
    pub fn tabs(&self) -> String {
        let (tabs, shown) = self
            .see::<Tabs>(&())
            .zip(self.see::<ShownFiles>(&()))
            .unwrap();
        let mut words: Vec<String> = (tabs.panes.iter())
            .map(|pane| {
                let names = pane.tabs.iter().map(|path| {
                    let shown_mark = if pane.shown.as_ref() == Some(path) {
                        "*"
                    } else {
                        ""
                    };

                    format!(
                        "{shown_mark}{}",
                        path.file_name().unwrap().to_string_lossy()
                    )
                });
                let active_mark = if shown.active_pane == pane.id {
                    "!"
                } else {
                    ""
                };

                format!("{active_mark}{}", names.collect::<Vec<_>>().join(" "))
            })
            .collect();
        if words.len() == 1 {
            words.push(String::new());
        }

        words.join("|")
    }

    /// Надписи, нарисованные в первом месте области: прямоугольник ряда и текст.
    pub fn rows(&self, area: &AreaKey) -> Vec<(Rect, String)> {
        self.exec.drawn(area).next().map(lines).unwrap_or_default()
    }

    pub fn text_area(&self, name: &str) -> AreaKey {
        text_area(self.path(name))
    }

    /// Исполняет работы очередей и принимает фоновые сообщения, пока они не кончатся. Ответы
    /// сервера ждут `work_on_replies`. Паникует, если за `MAX_WORK_ROUNDS` кругов работа не
    /// кончилась.
    pub fn work(&mut self) {
        let mut last_works = Vec::new();
        for _ in 0..MAX_WORK_ROUNDS {
            let works = self.exec.take_works();
            let work_names: Vec<_> = works.iter().map(|it| (it.queue(), it.name())).collect();
            let finished: Vec<_> = works
                .into_iter()
                .map(|work| work.run(&*self.system))
                .collect();
            let is_idle = finished.is_empty();
            self.finish(finished);
            if !self.exec.receive_background() && is_idle {
                return;
            }
            last_works = work_names;
        }
        panic!("работа не стихает за {MAX_WORK_ROUNDS} кругов, последние: {last_works:?}");
    }

    /// Доставляет ответы, которые держал сервер, и доводит начатое ими до конца. Возвращает,
    /// сколько было ответов.
    pub fn work_on_replies(&mut self) -> usize {
        let count = self.deliver_replies();
        self.work();

        count
    }

    /// Доставляет ответы, которые держал сервер, но работ очередей не исполняет. Возвращает,
    /// сколько было ответов.
    pub fn deliver_replies(&mut self) -> usize {
        let mut replies = std::mem::take(&mut self.system.state().delayed_replies);
        if self.reversed {
            replies.reverse();
        }
        let count = replies.len();
        replies.into_iter().for_each(|reply| (reply.send)());
        while self.exec.receive_background() {}

        count
    }

    /// Доводит до конца всё начатое.
    pub fn settle(&mut self) {
        self.work();
        while self.work_on_replies() > 0 {}
    }

    /// Исполняет работы очередей, но итоги исполнителю не отдаёт.
    pub fn run_works(&mut self) -> Vec<FinishedWork> {
        self.exec
            .take_works()
            .into_iter()
            .map(|work| work.run(&*self.system))
            .collect()
    }

    pub fn finish(&mut self, mut finished: Vec<FinishedWork>) {
        if self.reversed {
            finished.reverse();
        }
        for work in finished {
            self.exec.work_finished(work);
        }
    }

    /// Просит открыть файл в активной панели, а с `in_other_pane` - в соседней.
    pub fn ask_open(&mut self, name: &str, in_other_pane: bool) {
        let (path, at) = (self.path(name), None);
        let params = OpenParams {
            in_other_pane,
            show: true,
            ..OpenParams::default()
        };
        self.exec.send(TextsMsg::Open { path, at, params });
    }

    /// Переименовывает файл или папку на диске и сообщает об этом событием.
    pub fn rename(&mut self, old: &str, new: &str) {
        let (old, new) = (self.path(old), self.path(new));
        fs::rename(&old, &new).unwrap();
        self.exec.send(ObserverProbeMsg::Moved { old, new });
    }

    /// Открывает файл и доводит до конца всё начатое.
    pub fn open(&mut self, name: &str, in_other_pane: bool) {
        self.ask_open(name, in_other_pane);
        self.settle();
    }

    /// Открывает файл через строку "открыть файл". Чтение файла ждёт `work`.
    pub fn open_typed(&mut self, name: &str) {
        self.key("Ctrl+Shift+N");
        self.type_in(name);
        self.work();
        self.key("Enter");
    }

    /// Набирает `text` по символу.
    pub fn type_in(&mut self, text: &str) {
        for letter in text.chars() {
            self.key(&letter.to_string());
        }
    }

    /// Открытая строка поиска.
    pub fn prompt(&self) -> Option<&PromptView> {
        self.see::<Prompt>(&())
    }

    /// Ищет `text` в окошке поиска по проекту. Найденное приходит сразу, прочее начатое ждёт
    /// `work`.
    pub fn grep(&mut self, text: &str) {
        let is_open = self.prompt().is_some_and(|it| it.kind == SearchKind::Grep);
        if !is_open || self.focus() != INPUT_LINE {
            self.key("Ctrl+Shift+F");
        }
        self.key("Ctrl+A");
        self.type_in(text);
        self.advance_and_wake(TYPING_DELAY);
        let found = self.run_works();
        self.finish(found);
    }

    /// Показывает файл `name` в предпросмотре окошка поиска по проекту: ищет его первое слово.
    pub fn peek(&mut self, name: &str) {
        let (path, text) = (self.path(name), self.on_disk(name));
        let is_separator = |character: char| !character.is_alphanumeric();
        let word = text.split(is_separator).find(|it| !it.is_empty()).unwrap();
        self.grep(word);
        for _ in 0..self.prompt().unwrap().rows.unwrap().count {
            if search_preview_text(&self.exec.views()) == Some(&path) {
                return;
            }
            self.key("Down");
        }
        assert_eq!(
            search_preview_text(&self.exec.views()),
            Some(&path),
            "не найден"
        );
    }

    /// Строка ввода и её список словами для итогов записей. Список помнится и после закрытия
    /// строки, поэтому нужны его прежние слова `previous_list`.
    pub fn prompted(&self, previous_list: &str) -> [(&'static str, String); 2] {
        if let Some(words) = self.branch_popup_words() {
            return [("строка", words), ("список", String::new())];
        }
        if let Some(input_line) = crate::status::view::open_input_line(&self.exec.views()) {
            let (label, text) = (&input_line.label, &input_line.text);
            let words = format!("{label} {text:?} [false, false, false] замена в фокусе false");

            return [("строка", words), ("список", previous_list.into())];
        }
        let Some(prompt) = self.prompt() else {
            // Поле имени в дереве для итогов - такая же строка ввода.
            let name_words = self.see::<NameField>(&()).map(|name_field| {
                let (label, text) = (t(UiText::Name), &name_field.text);

                format!("{label} {text:?} [false, false, false] замена в фокусе false")
            });
            // Поле узла GitLab - тоже.
            let screen = self.see::<crate::settings_screen::view::SettingsState>(&());
            let gitlab_words = screen.and_then(|it| it.gitlab.as_ref()).map(|text| {
                let label = t(UiText::AskGitlab);

                format!("{label} {text:?} [false, false, false] замена в фокусе false")
            });
            let words = name_words.or(gitlab_words);

            return [
                ("строка", words.unwrap_or_default()),
                ("список", previous_list.into()),
            ];
        };
        let label = t(match prompt.kind {
            SearchKind::Find => UiText::AskFind,
            SearchKind::Grep => UiText::AskGrep,
            SearchKind::File => UiText::AskFile,
        });
        let replacement_words = prompt
            .replacement
            .as_ref()
            .map(|replacement| format!(" -> {replacement:?}"));
        let (text, switches, replace_focused) =
            (&prompt.text, prompt.switches, prompt.replace_focused);
        let replacement_words = replacement_words.unwrap_or_default();
        let words = format!(
            "{label} {text:?}{replacement_words} {switches:?} замена в фокусе {replace_focused}"
        );
        let rows = prompt.rows.filter(|_| prompt.kind == SearchKind::File);
        let list_words = rows.map(|rows| match rows.count {
            0 => String::new(),
            count => format!("{count} строк, выбрана {}, в панели false", rows.selected),
        });

        [
            ("строка", words),
            ("список", list_words.unwrap_or(previous_list.into())),
        ]
    }

    /// Окошко веток, описанное как строка ввода: подпись и набранное. Само оно веток без git не
    /// знает.
    fn branch_popup_words(&self) -> Option<String> {
        let popup_area = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::InputLine,
        };
        let cause = self.see::<Area>(&popup_area)?.cause.as_ref()?;
        let label = match cause.action {
            Action::Key(KeyAction::GitBranches) => UiText::AskBranch,
            _ => UiText::AskCheckout,
        };
        // Поле ввода - первая надпись окошка; пустое показывает подсказку вместо текста.
        let typed = self
            .rows(&popup_area)
            .into_iter()
            .next()
            .map(|(_, text)| text);
        let typed = typed
            .filter(|it| it != t(UiText::Branch))
            .unwrap_or_default();

        Some(format!(
            "{} {typed:?} [false, false, false] замена в фокусе false",
            t(label)
        ))
    }

    /// Сколько раз с прошлого вызова обошли проект и сколько раз искали по нему.
    pub fn walks(&self) -> (usize, usize) {
        let mut state = self.system.state();

        (
            std::mem::take(&mut state.project_scan_count),
            std::mem::take(&mut state.project_search_count),
        )
    }

    /// Сколько поисков по проекту с прошлого вызова началось уже отменёнными.
    pub fn stale_searches(&self) -> usize {
        std::mem::take(&mut self.system.state().stale_search_count)
    }

    /// Отныне обход проекта сообщает, что показал не всё.
    pub fn truncate_scans(&self) {
        self.system.state().scan_is_truncated = true;
    }

    /// Во время замены в файле `name` его текст снаружи изменят на `text`.
    pub fn change_during_replace(&self, name: &str, text: &str) {
        self.system.state().changed_during_replace = Some((self.path(name), text.into()));
    }

    pub fn close(&mut self, name: &str) {
        let paths = vec![self.path(name)];
        self.exec.send(TextsMsg::Close { paths });
    }

    pub fn see<K: StoredView>(&self, id: &K::Id) -> Option<&K::Value> {
        self.exec.read::<K>(id)
    }

    pub fn text(&self, name: &str) -> String {
        self.see::<Text>(&self.path(name))
            .map_or("<закрыт>".into(), |it| it.snapshot.text())
    }

    pub fn dirty(&self, name: &str) -> bool {
        self.see::<Text>(&self.path(name))
            .is_some_and(|text| text.dirty)
    }

    /// Видимые строки дерева с отступом по уровню: "src>" - каталог свёрнут, "src<" - раскрыт, "*"
    /// в конце - строка выделена.
    pub fn tree(&self) -> Vec<String> {
        let lines = self.see::<FileTree>(&()).expect("дерево").lines.iter();
        let row_words = |row: &TreeRowView| {
            let name = row.path.file_name().unwrap().to_string_lossy();
            let arrow = match (row.dir, row.open) {
                (false, _) => "",
                (true, false) => ">",
                (true, true) => "<",
            };
            let mark = if row.marked { "*" } else { "" };

            format!("{}{name}{arrow}{mark}", " ".repeat(row.depth))
        };

        lines.map(row_words).collect()
    }

    /// Дерево файлов словами для итогов записей.
    pub fn tree_words(&self) -> String {
        let tree = self.see::<FileTree>(&()).expect("дерево");

        format!(
            "клавиши {}, строк {}, выбрана {:?}, отмечено {}",
            tree.has_focus, tree.count, tree.selected, tree.marked
        )
    }

    /// Показана ли панель файлов и есть ли справа предпросмотр.
    pub fn panel_words(&self) -> String {
        let has_preview = self.see::<PreviewPane>(&()).is_some_and(Option::is_some);

        format!(
            "{} {has_preview}",
            self.see::<FilesPanelWidth>(&()).expect("раскладка")
        )
    }

    /// Точка строки дерева с путём `name` от корня.
    pub fn row(&self, name: &str) -> Point {
        let (tree, path) = (self.see::<FileTree>(&()).expect("дерево"), self.path(name));
        let place = place_of(&self.exec, &TREE).expect("место дерева");
        let index = tree.lines.iter().position(|line| line.path == path);
        let index = index.unwrap_or_else(|| panic!("{name}: {:?}", self.tree()));
        let height = row_height(self.exec.views().style().scale.ui) as f64;

        Point {
            x: place.x + 100.0,
            y: place.y + (index as f64 - tree.top.fract() + 0.5) * height,
        }
    }

    /// Щёлкает по строке дерева и доводит до конца всё начатое.
    pub fn click_row(&mut self, name: &str) {
        self.click_at(self.row(name), Button::Left);
        self.settle();
    }

    /// Выделяет одну строку дерева и отдаёт ему фокус: каталог не раскрывается, файл не
    /// открывается.
    pub fn choose(&mut self, name: &str) {
        let at = self.row(name);
        self.exec.press(at, Button::Right);
        self.exec.release(at, Button::Right);
        self.key("Esc");
        assert_eq!(self.focus(), TREE);
    }

    /// Перетаскивает строку дерева `from` в точку `to` и отпускает.
    pub fn drag_row(&mut self, from: &str, to: Point) {
        self.exec.press(self.row(from), Button::Left);
        self.exec.move_pointer(to);
        self.exec.release(to, Button::Left);
    }

    /// Нажимает клавишу или сочетание: "Ctrl+Z", "Alt+Enter", "F3", "x". Начатая работа ждёт
    /// `work`.
    pub fn key(&mut self, name: &str) {
        self.exec.key(&pressed(name));
    }

    /// Повтор нажатия, который посылает удержанная клавиша.
    pub fn repeat(&mut self, name: &str) {
        let mut press = pressed(name);
        press.repeat = true;
        self.exec.key(&press);
    }

    /// Зажимает модификаторы, например "Ctrl+Shift"; с пустой строкой отпускает все.
    pub fn hold(&mut self, names: &str) {
        self.exec.modifiers(mods(names));
    }

    /// Верх области текста `name`.
    pub fn top(&self, name: &str) -> f64 {
        crate::exec::place_of(&self.exec, &self.text_area(name)).map_or(0.0, |place| place.y)
    }

    /// Точка внутри ячейки `cell` ряда `row` области.
    pub fn at(&self, area: &AreaKey, row: usize, cell: usize) -> Point {
        cell_point(&self.exec, area, row, cell)
    }

    /// Середина подписи `text`, нарисованной в области.
    pub fn label(&self, area: &AreaKey, text: &str) -> Point {
        let rows = self.rows(area);
        let found = rows.iter().find(|(_, label)| label == text);
        let (
            Rect {
                x,
                y,
                width,
                height,
            },
            _,
        ) = found.unwrap_or_else(|| panic!("{text}: {rows:?}"));

        Point {
            x: x + width / 2.0,
            y: y + height / 2.0,
        }
    }

    /// Щёлкает по подписи `text` области.
    pub fn click_label(&mut self, area: &AreaKey, text: &str) {
        let at = self.label(area, text);
        self.click_at(at, Button::Left);
    }

    pub fn click(&mut self, area: &AreaKey, row: usize, cell: usize) {
        let at = self.at(area, row, cell);
        self.click_at(at, Button::Left);
    }

    /// Щелчком в текст `name` под строкой поиска отдаёт ему фокус и ставит курсор в начало.
    pub fn focus_text_below(&mut self, name: &str) {
        let area = self.text_area(name);
        self.click(&area, 12, 0);
        assert_eq!(self.focus(), area);
        self.key("Ctrl+Home");
    }

    /// Щёлкает. Чтобы повторный щелчок в той же точке не стал двойным, перед ним проходит время.
    pub fn click_at(&mut self, at: Point, button: Button) {
        if self.last_press == Some(at) {
            self.advance_and_wake(Duration::from_secs(1));
        }
        self.last_press = Some(at);
        self.click_times(at, button, 1);
    }

    /// Щёлкает `times` раз подряд.
    pub fn click_times(&mut self, at: Point, button: Button, times: usize) {
        for _ in 0..times {
            self.exec.press(at, button);
            self.exec.release(at, button);
        }
    }

    /// Нажимает клавишу `name`, а для `CLOSE` просит закрыть окно.
    pub fn act(&mut self, name: &str) {
        match name {
            CLOSE => self.quit(),
            key => self.key(key),
        }
    }

    /// Просит закрыть окно.
    pub fn quit(&mut self) {
        self.exec.close_requested();
    }

    /// Крутит колесо в точке `at`; каждый щелчок - три ряда вниз.
    pub fn wheel(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(0.0, -clicks);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Крутит колесо вбок; каждый щелчок - три ячейки вправо.
    pub fn sideways(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(-clicks, 0.0);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Ведёт пальцы по тачпаду на `offset` точек; `None` - пальцы отрывают.
    pub fn touch(&mut self, at: Point, offset: Option<(f64, f64)>) {
        let phase = match offset {
            Some(_) => TouchPhase::Moved,
            None => TouchPhase::Ended,
        };
        let delta = MouseScrollDelta::PixelDelta(offset.unwrap_or_default().into());
        self.exec.wheel(at, delta, phase);
    }

    /// Наводит указатель на место текста и держит его там, пока не появится подсказка о слове.
    pub fn point(&mut self, name: &str, row: usize, cell: usize) {
        let at = self.at(&self.text_area(name), row, cell);
        self.exec.move_pointer(at);
        self.advance_and_wake(pepe_lib::hints::hover::HOVER_DELAY);
    }

    pub fn close_button(&mut self) {
        self.click_at(
            Point {
                x: WIDTH - 16.0,
                y: TITLE_BUTTON_Y,
            },
            Button::Left,
        );
    }

    /// Сколько заданий проверок выполнено.
    pub fn check_job_count(&self) -> usize {
        self.system.state().check_job_count
    }

    /// Середина отметки у строки с замечанием: `line` - номер строки в тексте без свёрток и
    /// переноса.
    pub fn problem_mark(&self, name: &str, line: usize) -> Point {
        let place = place_of(&self.exec, &self.text_area(name)).unwrap();
        let rows = self
            .see::<Text>(&self.path(name))
            .unwrap()
            .snapshot
            .line_count();
        let views = self.exec.views();
        let style = views.style();
        let height = place.area().height;
        let top =
            pepe_ui::draw::scrollbar::mark_at((line, rows), (height, style.line()), style.scale.ui);
        let thickness = style.scale.size(pepe_ui::draw::scrollbar::MARK_THICK) as f64;

        Point {
            x: place.x + place.width - 1.0,
            y: place.y + f64::from(top) + thickness / 2.0,
        }
    }

    /// Открывает меню из двух действий у курсора текста `name`, как с клавиатуры.
    pub fn menu_at_caret(&mut self, name: &str) {
        let path = self.path(name);
        let caret = self.see::<Caret>(&path).unwrap().position;
        let cause = OpenCause {
            action: input::Action::Key(KeyAction::CodeFixes),
            spot: input::HitSpot::Keyboard,
        };
        self.exec.send(PopupMsg::Menu {
            cause,
            area: text_area(path.clone()),
            anchor: Anchor::Text(path, (caret.line, caret.column)),
            acts: vec![KeyAction::EditUndo, KeyAction::FindInFile],
            enabled: Vec::new(),
        });
        self.settle();
    }

    pub fn menu_button(&mut self) {
        self.click_at(
            Point {
                x: 5.0,
                y: TITLE_BUTTON_Y,
            },
            Button::Left,
        );
    }

    /// Переводит часы системы вперёд, но исполнителя не будит.
    pub fn advance_clock(&self, time: Duration) {
        self.system.state().now += time;
    }

    pub fn advance_and_wake(&mut self, time: Duration) {
        self.advance_clock(time);
        self.exec.wake();
    }

    /// Проходит `ms` миллисекунд, и исполнитель просыпается.
    pub fn wait(&mut self, ms: u64) {
        self.advance_and_wake(Duration::from_millis(ms));
    }

    /// Меняет файл на диске, но слежка об этом ещё не сообщает.
    pub fn rewrite(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    /// Слежка сообщает, что файлы `names` появились или исчезли.
    pub fn watched(&mut self, names: &[&str]) {
        let changes: Vec<(&str, bool)> = names.iter().map(|name| (*name, true)).collect();
        self.watched_as(&changes);
    }

    /// Слежка сообщает об изменениях; у каждого имени указано, появился или пропал файл (`true`)
    /// или только переписан. Сообщение получает лишь тот, кто следит за каталогом файла.
    pub fn watched_as(&mut self, names: &[(&str, bool)]) {
        for (dir, feed) in self.watchers() {
            let changes = names.iter().map(|&(name, presence)| FileChange {
                path: self.path(name),
                existence_changed: presence,
            });
            let dir_changes: Vec<FileChange> = changes
                .filter(|change| change.path.parent() == Some(&dir))
                .collect();
            if !dir_changes.is_empty() {
                feed.send(WatchEvent::Paths(dir_changes));
            }
        }
    }

    /// Слежка сообщает, что потеряла часть событий.
    pub fn watch_lost(&mut self) {
        let watchers = self.watchers();
        watchers[0].1.send(WatchEvent::EventsLost);
    }

    /// Кто и за каким каталогом следит.
    fn watchers(&self) -> Vec<(PathBuf, SubscriptionSender<WatchEvent>)> {
        self.system.state().watches.values().cloned().collect()
    }

    /// Файл исчезнет перед следующим чтением, уже после взятия отметки.
    pub fn delete_on_next_read(&mut self) {
        self.system.state().delete_before_read = true;
    }

    /// Запись файлов отказывает (`is_refused`) или снова удаётся.
    pub fn no_writes(&self, is_refused: bool) {
        self.system.state().writes_fail = is_refused;
    }

    /// За сколькими каталогами сейчас следят.
    pub fn watched_dir_count(&self) -> usize {
        self.system.state().watches.len()
    }

    /// Корзина отказывает (`is_refused`) или снова работает.
    pub fn no_bin(&self, is_refused: bool) {
        self.system.state().trash_fails = is_refused;
    }

    /// Возврат из корзины паникует (`must_panic`) или снова удаётся.
    pub fn make_bin_panic(&self, must_panic: bool) {
        self.system.state().restore_panics = must_panic;
    }

    /// Каталоги, прочитанные с прошлого вызова.
    pub fn listed(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().listed_dirs)
    }

    /// Окно получает фокус или теряет его.
    pub fn focus_window(&mut self, focused: bool) {
        let window = *self.see::<Window>(&()).expect("окно");
        self.exec.window(WindowView { focused, ..window });
    }

    /// Чтение файлов отказывает (`is_refused`) или снова удаётся; отметки файлов видны всегда.
    pub fn no_reads(&self, is_refused: bool) {
        self.system.state().reads_fail = is_refused;
    }

    pub fn change_on_disk(&mut self, name: &str, text: &str) {
        self.rewrite(name, text);
        self.watched(&[name]);
        self.settle();
    }

    /// Аварийные копии всех проектов.
    fn rescue_copies(&self) -> Vec<RescuedFile> {
        let projects = fs::read_dir(self.system.state_dir.join("recovery"));

        (projects.into_iter().flatten().flatten())
            .flat_map(|dir| read_all(&dir.path(), decode_utf8).files)
            .collect()
    }

    pub fn rescue_copy_count(&self) -> usize {
        self.rescue_copies().len()
    }

    /// Последняя аварийная копия файла `name`.
    pub fn rescued(&self, name: &str) -> Option<String> {
        let path = self.path(name);
        let mut copies = self.rescue_copies().into_iter().rev();

        copies.find(|copy| copy.path == path).map(|copy| copy.text)
    }

    /// Изображает убитый процесс: аварийные копии окна остались, а их замков больше нет.
    pub fn end_suddenly(&self) {
        *store::lock(&self.system.copies) = WindowCopies::default();
    }

    /// Файл в каталоге состояния.
    pub fn state_file(&self, name: &str) -> PathBuf {
        self.system.state_dir.join(name)
    }

    /// Каталог, который пользователь выберет в окошке системы.
    pub fn choose_folder(&self, chosen: Option<PathBuf>) {
        self.system.state().chosen_folder = chosen;
    }

    /// Проекты, открытые в новых окнах с прошлого вызова.
    pub fn launched(&self) -> Vec<PathBuf> {
        let launches = std::mem::take(&mut self.system.state().git.launches);
        let root = |(root, base, label): (PathBuf, Option<String>, Option<String>)| {
            assert_eq!((base, label), (None, None), "окно без просмотра ветки");
            root
        };
        launches.into_iter().map(root).collect()
    }

    /// Чтение (`read_panics`) или запись (`write_panics`) каталога состояния паникуют.
    pub fn make_state_panic(&self, read_panics: bool, write_panics: bool) {
        let mut state = self.system.state();
        (state.read_state_panics, state.write_state_panics) = (read_panics, write_panics);
    }

    pub fn on_disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Уведомления серверам с прошлого вызова.
    pub fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().notices)
    }

    /// Сколько вопросов отменено, пока сервер держал ответ.
    pub fn cancelled_requests(&self) -> usize {
        self.system.state().cancelled_requests
    }

    /// Текст в буфере обмена.
    pub fn copied(&self) -> Option<String> {
        self.system.state().clipboard.text().map(str::to_owned)
    }

    /// Переносятся ли строки в показанном тексте.
    pub fn wrapped(&self) -> bool {
        let path = self.see::<ShownFiles>(&()).and_then(|shown| shown.active());
        let text = path.and_then(|path| self.see::<Text>(path));
        let default_wrap = self.see::<WrapSetting>(&()).is_some_and(|wraps| *wraps);

        text.is_some_and(|text| text.wraps.unwrap_or(default_wrap))
    }

    /// Другая программа положила в буфер обмена `text`.
    pub fn copy_from_outside(&self, text: &str) {
        self.system.state().clipboard.set_from_outside(text);
    }

    /// Чтение буфера обмена отказывает словами `error`, а с пустой строкой паникует.
    pub fn break_clipboard(&self, error: &str) {
        self.system.state().clipboard_error = Some(error.into());
    }

    /// Сколько раз прочитаны файлы.
    pub fn reads(&self) -> usize {
        self.system.state().read_count
    }

    /// Прочитанные файлы по порядку с прошлого вызова.
    pub fn partial_parse_count(&self) -> usize {
        self.system.state().partial_parse_count
    }

    pub fn cut_searches_short(&self) {
        self.system.state().search_is_incomplete = true;
    }

    pub fn copied_files(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().copied_files)
    }

    pub fn read_files(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().read_files)
    }

    /// Грамматики языка нет, пока её не установят.
    pub fn no_grammar(&self, language: Language) {
        self.system.state().missing_grammar = Some((language, None));
    }

    /// Имена файлов, разобранных с прошлого вызова, по порядку.
    pub fn parsed(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().parsed_files)
    }

    /// Меняет приписку к ответам сервера, чтобы отличить новый ответ от прежнего.
    pub fn set_reply_mark(&self, reply_mark: &'static str) {
        self.system.state().reply_mark = reply_mark;
    }

    /// Текст файла, который сейчас знает сервер.
    pub fn server_text(&self, name: &str) -> Option<String> {
        let (state, path) = (self.system.state(), self.path(name));
        let mut servers = state.servers.values();

        servers.find_map(|server| Some(server.documents.get(&path)?.text()))
    }

    /// Сколько раз у серверов спросили о слове.
    pub fn hover_requests(&self) -> usize {
        self.system.state().hover_requests
    }

    pub fn servers(&self) -> Vec<Language> {
        self.system
            .state()
            .servers
            .values()
            .map(Server::language)
            .collect()
    }

    /// Сколько слежек открыто за всё время.
    pub fn watches_opened_total(&self) -> usize {
        self.system.state().watches_opened_total
    }

    /// Сколько серверов запущено за всё время.
    pub fn server_start_count(&self) -> usize {
        self.system.state().started_server_count
    }

    /// Все серверы присылают по замечанию к строкам `lines` нынешнего текста.
    pub fn problems(&self, name: &str, lines: &[usize]) {
        let path = self.path(name);
        let revision = Some(self.see::<Text>(&path).unwrap().revision());
        let problems = lines.iter().map(|&line| {
            let start = pepe_core::TextPosition { line, column: 0 };

            Problem {
                start,
                end: start,
                is_error: true,
                message: format!("замечание {line}"),
                code: None,
            }
        });
        let problems = problems.collect();
        self.signal(|| ServerEvent::Problems {
            path: path.clone(),
            revision,
            problems: Vec::clone(&problems),
        });
    }

    /// Опубликованные замечания к файлу: номер строки и слова.
    pub fn problem_messages(&self, name: &str) -> Vec<(usize, String)> {
        let problems = self.see::<Problems>(&self.path(name));
        let all = problems.into_iter().flat_map(ProblemsView::iter);

        all.map(|(start, _, it)| (start.line, it.message.clone()))
            .collect()
    }

    /// Структура открытого файла: ревизия и имя первого символа.
    pub fn outline(&self, name: &str) -> Option<(u64, String)> {
        let outline = self.see::<Outline>(&self.path(name))?;

        Some((
            outline.revision,
            first_symbol_name(&outline.symbols).to_owned(),
        ))
    }

    /// Каких программ, грамматик и серверов на машине нет.
    pub fn set_missing_programs(&self, names: &[&str]) {
        self.system.state().missing_programs = names.iter().map(|&name| name.into()).collect();
    }

    /// Система отвечает по записи `recording`.
    pub fn answer_from_recording(&self, recording: RecordedMachine) {
        self.system.state().recording = Some(recording);
    }

    /// Чем кончится следующая установка.
    pub fn install_ends(&self, result: InstallResult) {
        self.system.state().install_result = result;
    }

    /// Что устанавливали с прошлого вызова.
    pub fn installs(&self) -> Vec<Installable> {
        std::mem::take(&mut self.system.state().installs)
    }

    /// Сколько раз проверено окружение.
    pub fn surveys(&self) -> usize {
        self.system.state().environment_check_count
    }

    /// Файлы, которые с прошлого вызова открыли программой системы.
    pub fn externally_opened(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().externally_opened)
    }

    /// Нарисованные страницы PDF (номер и ширина) с прошлого вызова.
    pub fn pages(&self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.system.state().rendered_pages)
    }

    /// Адреса, открытые в браузере с прошлого вызова.
    pub fn browsed(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().opened_urls)
    }

    /// Команда сервера не находится по причине `error`; `None` - снова находится.
    pub fn no_server(&self, error: Option<&str>) {
        self.system.state().server_lookup_error = error.map(Into::into);
    }

    /// Серверы, чьи команды искали.
    pub fn server_lookups(&self) -> Vec<String> {
        let state = self.system.state();

        (state.server_lookups.iter())
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Корни проектов, для которых искали команды серверов.
    pub fn server_lookup_roots(&self) -> Vec<PathBuf> {
        let state = self.system.state();

        (state.server_lookups.iter())
            .map(|(_, root)| root.clone())
            .collect()
    }

    pub fn starts(&self) -> Vec<ServerStart> {
        self.system.state().server_starts.clone()
    }

    /// По каждой правке, посланной серверам с прошлого вызова: послана ли она диапазоном.
    pub fn changes_by_range(&self) -> Vec<bool> {
        std::mem::take(&mut self.system.state().changes_by_range)
    }

    /// Сервер языка считается упавшим при запуске: `check` не ждёт его работы.
    pub fn fail_server_start(&self, language: Language) {
        self.system.state().failed_servers.insert(language);
    }

    /// Меняет команду сервера Python; языки остаются прежними.
    pub fn other_command(&mut self, command: &str) {
        self.system.state().failed_servers.remove(&Language::Python);
        self.exec
            .send(ConfigMsg::Settings(scenario_settings(command)));
    }

    /// С чем запускали чаты, по порядку.
    pub fn started_chats(&self) -> Vec<ChatStart> {
        self.system.state().started_chats.clone()
    }

    /// Стенограммы идущих чатов.
    pub fn chats(&self) -> Vec<PathBuf> {
        let state = self.system.state();

        state
            .chats
            .values()
            .map(|it| it.start.transcript.clone())
            .collect()
    }

    /// Что сказали чату стенограммы `transcript` и как ответили на его запросы разрешений.
    pub fn chat_messages(&self, transcript: &Path) -> (Vec<String>, Vec<(String, bool)>) {
        let state = self.system.state();
        let chat = state
            .chats
            .values()
            .find(|it| it.start.transcript == transcript);

        chat.map_or_else(Default::default, |it| {
            (it.messages.clone(), it.permission_answers.clone())
        })
    }

    /// Процесс чата стенограммы `transcript` посылает событие. Дописанный текст сначала попадает в
    /// файл, как у настоящей системы.
    pub fn claude(&mut self, transcript: &Path, event: ChatEvent) {
        if let ChatEvent::Update(ChatUpdate::Appended(text)) = &event {
            self.claude_wrote(transcript, text);
        }
        self.claude_said(transcript, event);
    }

    /// Процесс чата дописал `text` в файл стенограммы, но сообщить об этом ещё не успел.
    pub fn claude_wrote(&self, transcript: &Path, text: &str) {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(transcript)
            .unwrap();
        std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
    }

    /// Процесс чата стенограммы `transcript` посылает событие, и оно доставляется.
    pub fn claude_said(&mut self, transcript: &Path, event: ChatEvent) {
        let feed = {
            let state = self.system.state();
            let chat = state
                .chats
                .values()
                .find(|it| it.start.transcript == transcript);
            chat.expect("чат идёт").feed.clone()
        };
        feed.send(event);
        self.settle();
    }

    /// Все серверы посылают событие, о котором их не спрашивали.
    pub fn signal(&self, event: impl Fn() -> ServerEvent) {
        for server in self.system.state().servers.values() {
            server.feed.send(event());
        }
    }

    /// Значок работы в строке статуса.
    pub fn indicator(&self) -> String {
        let current = crate::status::view::current_indicator(&self.exec.views());

        current.map_or(String::new(), |shown| format!("{:?}", shown.indicator))
    }

    /// Значок работы словом, которое стоит в принятых итогах.
    pub fn indicator_word(&self) -> String {
        let indicator = self.indicator();
        let word = match indicator.as_str() {
            "ChoosingFolder" => "Choosing",
            "LoadingBranches" => "Branching",
            "PreparingReview" => "Viewing",
            "SwitchingBranch" => "Switching",
            "QueryingServer" => "Defining",
            "InstallingServer" => "Providing",
            "ScanningProject" => "Indexing",
            "IndexingUsages" => "Referencing",
            "ReadingChats" => "Searching",
            other => other,
        };

        word.to_owned()
    }

    /// Все серверы присылают уведомление `notification`.
    pub fn send_server_notification(&self, notification: &Value) {
        let state = self.system.state();
        for server in state.servers.values() {
            let open_revision = |path: &Path, _| {
                ControlFlow::Continue(server.documents.get(path).map(Snapshot::revision))
            };
            let event = ServerNotification::parse(&mut notification.clone())
                .and_then(|notification| notification.into_event(open_revision));
            server
                .feed
                .send(event.expect("уведомление нужно редактору"));
        }
    }

    /// Отныне серверы отвечают на приветствие сообщением `response`; `None` - молчат.
    pub fn set_initialize_result(&self, response: Option<Value>) {
        self.system.state().capabilities = response;
    }

    /// Все серверы отвечают на приветствие.
    pub fn servers_ready(&self) {
        self.signal(|| ServerEvent::from_initialize(&mut default_capabilities()));
    }

    /// На вопрос `method` сервер отвечает `reply`.
    pub fn answers(&self, method: &str, reply: Result<Value, &str>) {
        let state = &mut *self.system.state();
        state
            .computed_replies
            .retain(|(reply_method, _)| reply_method != method);
        let replies = &mut state.scripted_replies;
        replies.retain(|(reply_method, _)| reply_method != method);
        replies.push((method.into(), reply.map_err(Into::into)));
    }

    /// Ответ сервера на вопрос `method` считает `compute` по параметрам вопроса.
    pub fn answers_with(&self, method: &str, compute: impl Fn(&Value) -> Value + Send + 'static) {
        let computed = &mut self.system.state().computed_replies;
        computed.retain(|(reply_method, _)| reply_method != method);
        computed.push((method.into(), Box::new(compute)));
    }

    /// Параметры вопросов `method`, посланных серверам с прошлого вызова.
    pub fn take_requests(&self, method: &str) -> Vec<Value> {
        let requests = &mut self.system.state().server_requests;
        let matching = requests.extract_if(.., |(asked_method, _)| asked_method == method);

        matching.map(|(_, params)| params).collect()
    }

    /// Процессы всех серверов завершаются сами.
    pub fn servers_die(&self) {
        let state = &mut *self.system.state();
        for server in state.servers.values() {
            if state.now - server.started_at < Duration::from_secs(60) {
                state.failed_servers.insert(server.language());
            }
            server.feed.send(ServerEvent::Exited);
        }
    }

    /// Доступ к поддельному git: командам, которые исполняли, и окнам, которые открыли.
    pub fn git<R>(&self, access: impl FnOnce(&mut super::vcs::Git) -> R) -> R {
        access(&mut self.system.state().git)
    }

    /// Сообщение строки статуса.
    pub fn notice(&self) -> Option<(&str, Tone)> {
        let notice = self.see::<Notice>(&()).unwrap().as_ref()?;

        Some((&notice.text, notice.tone))
    }

    /// Подсказка параметров у показанного текста: подпись и номер перегрузки.
    pub fn signature_hint(&self) -> String {
        let active_file = self
            .see::<ShownFiles>(&())
            .and_then(|active_file| active_file.active());
        let hint = self
            .see::<SignatureHint>(&())
            .filter(|it| Some(&it.path) == active_file);

        hint.map_or(String::new(), |it| format!("{} {}", it.label, it.hint))
    }

    pub fn hint(&self) -> Option<String> {
        self.see::<Hover>(&()).map(|hover| hover.text.clone())
    }

    pub fn focus(&self) -> AreaKey {
        self.see::<Stack>(&()).unwrap().focused_area.clone()
    }

    pub fn visible(&self, area: &AreaKey) -> bool {
        self.see::<Stack>(&()).unwrap().order.contains(area)
    }

    pub fn popup(&self, area: AreaId) -> bool {
        self.visible(&AreaKey::new(ComponentId::Popup, area))
    }

    /// Область окошка с вопросом о файле `name`.
    pub fn question(&self, name: &str) -> AreaKey {
        AreaKey::new(
            ComponentId::Popup,
            AreaId::FileQuestion((ComponentId::Disk, self.path(name))),
        )
    }

    pub fn questions(&self) -> usize {
        self.exec.views().ids::<FileQuestion>().count()
    }

    /// Заголовок открытого окошка вопроса.
    pub fn title(&self) -> Option<String> {
        self.see::<Dialog>(&AreaId::Modal)
            .map(|dialog| dialog.title.clone())
    }

    /// Меню, окошко и видимый вопрос о файле словами для принятых итогов; чего нет - пустая строка.
    pub fn popups(&self) -> [(&'static str, String); 3] {
        let menu = self.see::<OpenMenu>(&()).map(|menu| {
            let first = menu.items.first().map_or("", |item| &item.text);
            let (count, selected, typed) = (menu.visible_items.len(), menu.selected, &menu.typed);

            format!("{first:?} из {count} строк, выбрана {selected}, фильтр {typed:?}")
        });
        // Список дополнения для итогов - тоже меню, но набранное идёт в текст, а не в фильтр.
        let completion = self.see::<CompletionList>(&()).map(|list| {
            let first = list.rows.first().map_or("", |row| &row.label);
            let (count, selected) = (list.rows.len(), list.selected);

            format!("{first:?} из {count} строк, выбрана {selected}, фильтр \"\"")
        });
        let menu = menu.or(completion);
        let modal = self.see::<Dialog>(&AreaId::Modal).map(|dialog| {
            let checks: Vec<bool> = dialog
                .checks
                .iter()
                .map(|(.., is_checked)| *is_checked)
                .collect();

            format!("{:?} {:?} {checks:?}", dialog.title, dialog.focus)
        });
        let order = &self.see::<Stack>(&()).expect("области").order;
        let question = order.iter().find_map(|area| match &area.area {
            AreaId::FileQuestion(key) => {
                self.see::<FileQuestion>(key)?;
                self.see::<Dialog>(&area.area)
            }
            _ => None,
        });
        let question = question.map(|it| match it.focus {
            Focus::Button(index) => format!("{:?} кнопка {index}", it.title),
            Focus::Row(_) => panic!("строк у вопроса о файле нет"),
        });

        [("меню", menu), ("окошко", modal), ("вопрос", question)]
            .map(|(name, words)| (name, words.unwrap_or_default()))
    }

    /// Точки нынешнего кадра.
    pub fn pixels(&self) -> Vec<u32> {
        let size = (WIDTH as usize, HEIGHT as usize);
        let (mut pixels, mut raster) = (vec![0; size.0 * size.1], Raster::default());
        for list in self.exec.frame() {
            let style_and_fonts = (&pepe_ui::draw::DEFAULT_STYLE, self.exec.views().fonts());
            raster.draw(list, style_and_fonts, &mut pixels, size);
        }

        pixels
    }

    /// Компонент запаникует в первом же вызове `method`, перед обращением номер `checkpoint` к
    /// исполнителю; 0 - раньше, чем начнётся его код.
    pub fn panic_at(&mut self, component: ComponentId, method: ComponentCall, checkpoint: usize) {
        panic_injection::inject(Some(InjectedPanic {
            component,
            method,
            call_number: 0,
            checkpoint,
            times: 1,
        }));
    }

    pub fn assert_panicked(&self) {
        assert_eq!(panic_injection::pending(), None, "паника не случилась");
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.assert_panicked();
        }
    }
}
