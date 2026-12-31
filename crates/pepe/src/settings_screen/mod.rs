//! Экран настроек: разделы со строками, вкладка "Клавиши", раздел "Подключения" с карточкой GitLab,
//! раздел "О программе". Здесь же список языков показанного файла, который открывает строка
//! состояния.
//! Изменения отправляются в `Config`, который пишет их в файл настроек и сразу применяет.

mod about;
mod connections;
mod file_language;
mod fonts;
mod form;
mod input;
mod keys;
pub mod msg;
mod rows;
mod rules;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use connections::{GitlabState, KeyringInstall, TokenError};
use file_language::{FileLanguageList, LANGUAGES_AREA};
use fonts::{CodeFonts, FontList};
use msg::{GithubCheck, GitlabCheck, SettingsScreenMsg};
use pepe_lib::{
    config::settings::{Settings, typed_host},
    editor::list::nearest_selectable,
    infra::failure::Failure,
    infra::{panics::internal_error, process::LOCAL_TIMEOUT},
    keymap::keys_page::KeysPage,
    platform::{
        requirements::{self as installation, InstallResult},
        secrets,
    },
    vcs::{queries, repository::CurrentBranch},
};
use pepe_ui::{
    draw::{
        self, DrawList, FieldLayout, InputView, PixelRect, UiStyle,
        parts::{
            Body, Card, KeysView, LanguageListSpot, LanguageListView, Painter, RowPart,
            SETTINGS_MIN_SIZE, SettingRow, SettingsLayout, SettingsPart, SettingsSpot,
            SettingsView, settings_area, style_cards,
        },
    },
    keys::KeyAction,
    text::{Phrase, UiText, shown},
    theme::Theme,
};
use rows::{
    ABOUT, CONNECTIONS, EMPTY_INPUTS, ENVIRONMENT, KEYS, LANGUAGES, RowAction, RowEffect,
    RowInputs, SECTIONS, row_effect,
};
use rules::RulesPage;
use view::{SCREEN, SettingsKeys, SettingsState, SettingsStateView, SettingsWindow};

use crate::{
    config::{
        msg::ConfigMsg,
        view::{CurrentSettings, ProjectSettingsView},
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Event, ExecEvent, TrackedMap, TrackingReader,
        ViewId, ViewReader, ViewTypeId,
        input::{
            Button, Context, CursorIcon, HitInfo, HitSpot, Input, PointerCapture, TooltipContent,
            TooltipText,
        },
        view::{
            Area, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, Place, PlaceId,
            PlaceView, Point, PointerTarget, Project, Rect, Window, WorkRank,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::{ShownFiles, Tabs},
    registry::AreaId,
    requirements::{
        msg::RequirementsMsg,
        view::{Environment, RequirementRowAction, requirement_rows},
    },
    servers::view::LanguageServer,
    system::{GhLogin, GithubStatus, GitlabStatus, TokenStatus},
    updates::{msg::UpdatesMsg, view::UpdateStatus},
    widget::{
        field::Field,
        floating::{Bounds, FloatingWindow, FloatingWindowView, RESIZE_BORDER_WIDTH, edge_at},
        list::{ListScroll, Rows},
    },
};

const SCROLL_DEADLINE: &str = "движение колонки настроек";

const REMOTE: RequestSlot = RequestSlot::new("gitlab remote");
const GITLAB: RequestSlot = RequestSlot::new("gitlab status");
const GITHUB: RequestSlot = RequestSlot::new("github status");
const KEYRING_INSTALL: RequestSlot = RequestSlot::new("keyring install");

const FIELD_AREA: AreaKey = AreaKey {
    component: ComponentId::SettingsScreen,
    area: AreaId::SettingsField,
};

const SCREEN_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ChoicePrev,
    KeyAction::ChoiceNext,
    KeyAction::ButtonPress,
    KeyAction::TabsNext,
    KeyAction::TabsPrev,
];

/// Поле, в которое идёт набор.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FocusedField {
    /// Поиск вкладки "Клавиши". При `captures_shortcuts` поле получает все нажатия сочетаниями:
    /// идёт запись или поиск по нажатию либо открыто окошко записи.
    Keys {
        captures_shortcuts: bool,
    },
    Gitlab,
    /// Поиск в списке шрифтов кода.
    Fonts,
    /// Шаблон пути в правиле языка.
    RulePattern,
    /// Поиск в списке языков правила.
    Languages,
}

impl ComputeView<Area> for FocusedField {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let (actions, captures_shortcuts) = match *self {
            FocusedField::Keys { captures_shortcuts } => (keys::ACTS, captures_shortcuts),
            FocusedField::Gitlab => (keys::GITLAB_ACTS, false),
            FocusedField::Fonts | FocusedField::RulePattern | FocusedField::Languages => {
                (keys::ACTS, false)
            }
        };

        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            actions,
            captures_shortcuts,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for FocusedField {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        full_window_place(views)
    }
}

struct OpenScreen {
    section: usize,
    /// Модуль языка, у которого раскрыто форматирование.
    expanded_format: Option<usize>,
    /// Выбранная строка раздела.
    row: usize,
    /// Выбор двигали клавишами, а не указателем: у выбранной строки видно кольцо фокуса.
    focus_visible: bool,
    list_scroll: ListScroll,
    keys: KeysPage<Field>,
    /// Поле узла GitLab или его токена, пока его правят.
    gitlab: Option<Field>,
    /// Узел, токен которого правят в этом поле; `None` - правят сам узел. Записанный после смены
    /// узла токен всё равно достаётся ему.
    token_host: Option<String>,
    /// Раскрытый список шрифтов кода.
    font_list: Option<FontList>,
    /// Правила "шаблон пути → язык" раздела "Языки".
    rules: RulesPage,
    /// Поле, в котором зажат указатель.
    pressed_field: Option<FieldLayout>,
    /// Текст, показанный при открытии экрана: показ другого текста закрывает экран.
    text_below: Option<PathBuf>,
    /// Проект при открытии экрана: смена проекта закрывает экран.
    project: Option<PathBuf>,
}

impl OpenScreen {
    fn focused_field(&self) -> Option<FocusedField> {
        if self.gitlab.is_some() {
            return Some(FocusedField::Gitlab);
        }
        if self.font_list.is_some() {
            return Some(FocusedField::Fonts);
        }
        if self.rules.is_list_open() {
            return Some(FocusedField::Languages);
        }
        if self.rules.is_pattern_edited() {
            return Some(FocusedField::RulePattern);
        }
        (self.section == KEYS).then(|| {
            let keys = &self.keys;
            let captures_shortcuts =
                keys.is_recording() || keys.by_press().is_some() || keys.popup().is_some();

            FocusedField::Keys { captures_shortcuts }
        })
    }

    /// Поле, в которое идёт набор.
    fn field_mut(&mut self) -> &mut Field {
        match (&mut self.gitlab, &mut self.font_list) {
            (Some(field), _) => field,
            (None, Some(list)) => list.field_mut(),
            (None, None) => match self.rules.field_mut() {
                Some(field) => field,
                None => self.keys.field_mut(),
            },
        }
    }
}

impl ComputeView<Area> for OpenScreen {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Settings,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            focused_child: self.focused_field().map(|_| FIELD_AREA),
            actions: SCREEN_ACTIONS,
            ..AreaView::without_keys(AreaKind::Backdrop)
        }
    }
}

impl ComputeView<Place> for OpenScreen {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        full_window_place(views)
    }
}

impl ComputeView<SettingsState> for OpenScreen {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> SettingsStateView {
        SettingsStateView {
            selected: (self.section, self.row),
            gitlab: (self.gitlab.as_ref())
                .filter(|_| self.token_host.is_none())
                .map(|field| field.text().to_owned()),
        }
    }
}

impl ComputeView<SettingsWindow> for FloatingWindow {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FloatingWindowView {
        self.view()
    }
}

fn full_window_place(views: &mut TrackingReader) -> PlaceView {
    let window = views.read::<Window>(&());

    window.map_or(PlaceView::default(), |window| {
        Rect::new(0.0, 0.0, window.width, window.height).into()
    })
}

/// Границы экрана: место по умолчанию - посреди окна.
fn window_bounds(views: &ViewReader) -> Bounds {
    let (window, scale) = (views.window_area(), views.style().scale.ui);
    let home = settings_area((window.width, window.height), scale);

    Bounds {
        window,
        home: draw::Rect {
            left: home.left as f32,
            top: home.top as i32,
            width: home.width as f32,
            height: home.height,
        },
        min_size: SETTINGS_MIN_SIZE,
        scale,
    }
}

/// Показанное содержимое вкладки "Клавиши".
fn shown_keys<'a>(views: &ViewReader<'a>) -> Option<&'a KeysView> {
    views.read::<SettingsKeys>(&())?.as_deref()
}

/// Прочитанное для строк, раскладки и рисования экрана.
struct ScreenInputs<'a> {
    views: ViewReader<'a>,
    style: &'a UiStyle,
    settings: Arc<Settings>,
    file: Arc<str>,
    project: Option<ProjectSettingsView>,
}

/// Набранный токен и узел, для которого его набрали.
#[derive(Clone)]
struct UnsavedToken {
    host: String,
    typed_text: String,
}

#[derive(Default)]
pub struct SettingsScreen {
    screen: TrackedMap<OpenScreen>,
    focused_field: TrackedMap<FocusedField>,
    /// Раскрытый список языков показанного файла: он стоит над строкой состояния.
    file_language: TrackedMap<FileLanguageList>,
    /// Место и размер экрана; сохраняются между открытиями.
    window: TrackedMap<FloatingWindow>,
    /// Карточки стилей подсветки и тема, для которой они собраны.
    cards: Option<(String, Vec<Card>)>,
    code_fonts: CodeFonts,
    /// Узел GitLab, который проверяли последним, назван ли он был в настройках, и проверка,
    /// пришедшая последней, с её узлом.
    asked_gitlab: Option<(String, bool)>,
    gitlab_status: Option<(String, GitlabCheck)>,
    /// GitHub проверяли; проверка, пришедшая последней, а пока идёт новая - `None`.
    asked_github: bool,
    github_status: Option<GithubCheck>,
    /// Проект, адрес удалённого которого прочитан или читается, и узел GitLab в нём.
    remote: Option<(Option<PathBuf>, Option<String>)>,
    /// Набранный токен, пока он не записан, и почему не записался.
    unsaved_token: Option<UnsavedToken>,
    token_error: Option<TokenError>,
    /// Номер последней записи токена: ответы прежних к полю не относятся.
    token_save_number: u64,
    keyring_install: Option<KeyringInstall>,
    is_window_focused: bool,
}

views_from_state! { SettingsScreen {
    screen: OpenScreen[id: ()] => { Area(SCREEN), Place(PlaceId { area: SCREEN, parent: SCREEN }), SettingsState(id), SettingsKeys(id) }
    focused_field: FocusedField[id: ()] => { Area(FIELD_AREA), Place(PlaceId { area: FIELD_AREA, parent: SCREEN }) }
    window: FloatingWindow[id: ()] => { SettingsWindow(id) }
    file_language: FileLanguageList[id: ()] => {
        Area(LANGUAGES_AREA),
        Place(PlaceId { area: LANGUAGES_AREA, .. }) = PlaceId::self_placed(LANGUAGES_AREA),
    }
} }

impl SettingsScreen {
    /// Место экрана в окне.
    fn screen_rect(&self, views: &ViewReader) -> PixelRect {
        let window = self.window.get(&()).map(FloatingWindow::view);
        let rect = window.unwrap_or_default().rect(&window_bounds(views));

        PixelRect {
            left: rect.left as usize,
            top: rect.top as usize,
            width: rect.width as usize,
            height: rect.height,
        }
    }

    fn layout(&self, views: &ViewReader) -> SettingsLayout {
        SettingsLayout::new(views.window_area(), self.screen_rect(views))
    }

    /// Состояние окна экрана; пока экран не трогали, его нет, и оно создаётся.
    fn window_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut FloatingWindow> {
        if self.window.get(&()).is_none() {
            self.window.insert((), FloatingWindow::default(), cx);
        }

        self.window.get_mut(&(), cx)
    }

    fn screen_inputs<'a>(&self, views: &ViewReader<'a>) -> Option<ScreenInputs<'a>> {
        let current_settings = views.read::<CurrentSettings>(&())?;

        Some(ScreenInputs {
            views: *views,
            style: views.style(),
            settings: Arc::clone(&current_settings.settings),
            file: Arc::clone(&current_settings.file),
            project: current_settings.project.clone(),
        })
    }

    /// Ctrl+, закрывает открытый экран, а закрытый открывает на первом разделе. С `connections`
    /// речь о "Подключениях": на другом разделе экран переходит к ним.
    fn toggle(&mut self, connections: bool, cx: &mut Cx<Self>) {
        match self.screen.get(&()) {
            Some(screen) if connections && screen.section != CONNECTIONS => {
                self.submit_gitlab(cx);
                self.show(CONNECTIONS, cx);
            }
            Some(_) => self.close(cx),
            None => self.show(if connections { CONNECTIONS } else { 0 }, cx),
        }
    }

    /// Показывает раздел `section` с начала и выбирает его первую доступную строку. Для
    /// "Подключений" читает адрес удалённого проекта, для "Окружения" просит проверку требований.
    fn show(&mut self, section: usize, cx: &mut Cx<Self>) {
        self.submit_pattern(cx);
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        self.update_cards(&inputs.settings);
        let rows = self.rows(section, &inputs, &EMPTY_INPUTS);
        let last_row = rows.len().saturating_sub(1);
        let first_row = nearest_selectable(0, 1, last_row, |row| {
            rows.get(row)
                .is_some_and(|it| it.action == RowAction::Nothing)
        });
        let text_below = cx
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active().cloned());
        let project = cx.read::<Project>(&()).cloned();
        match self.screen.get_mut(&(), cx) {
            Some(screen) => {
                screen.section = section;
                screen.expanded_format = None;
                screen.row = first_row;
                screen.list_scroll = ListScroll::default();
                screen.keys = KeysPage::default();
                screen.font_list = None;
                screen.rules = RulesPage::default();
            }
            None => {
                let screen = OpenScreen {
                    section,
                    expanded_format: None,
                    row: first_row,
                    focus_visible: false,
                    list_scroll: ListScroll::default(),
                    keys: KeysPage::default(),
                    gitlab: None,
                    token_host: None,
                    font_list: None,
                    rules: RulesPage::default(),
                    pressed_field: None,
                    text_below,
                    project,
                };
                self.screen.insert((), screen, cx);
                // Фокус под экраном и после его закрытия - у редактора.
                cx.focus(crate::exec::view::EDITOR);
            }
        }
        if section == CONNECTIONS {
            // Есть ли программа связки ключей, говорит свежая проверка окружения.
            cx.send(RequirementsMsg::Recheck);
            // С прошлого раза адрес могли сменить.
            self.remote = None;
            self.read_remote(cx);
            if !self.asked_github {
                self.check_github(cx);
            }
        }
        self.sync_gitlab(cx);
        if section == ENVIRONMENT {
            cx.send(RequirementsMsg::ShowReport);
        }
        self.sync_field(cx);
    }

    /// Закрывает экран и записывает набранное: узел GitLab, шаблон правила.
    fn close(&mut self, cx: &mut Cx<Self>) {
        self.submit_gitlab(cx);
        self.submit_pattern(cx);
        self.screen.remove(&(), cx);
        self.sync_field(cx);
    }

    /// Приводит опубликованное поле экрана к его состоянию.
    fn sync_field(&mut self, cx: &mut Cx<Self>) {
        let field = self.screen.get(&()).and_then(OpenScreen::focused_field);
        match (field, self.focused_field.get(&()).copied()) {
            (None, Some(_)) => _ = self.focused_field.remove(&(), cx),
            (Some(field), None) => _ = self.focused_field.insert((), field, cx),
            (Some(field), Some(current_field)) if field != current_field => {
                if let Some(current_field) = self.focused_field.get_mut(&(), cx) {
                    *current_field = field;
                }
            }
            _ => {}
        }
    }

    /// Закрывает поле GitLab и записывает набранное, если оно другое.
    fn submit_gitlab(&mut self, cx: &mut Cx<Self>) {
        self.close_gitlab_field(false, cx);
    }

    /// Закрывает поле GitLab: другой набранный узел записывает в настройки, а токен - в связку
    /// ключей. Пустое поле токена его не меняет. С `is_confirmed` в настройки идёт и действующий узел,
    /// которого в них ещё нет: названному узлу достаётся токен из окружения.
    fn close_gitlab_field(&mut self, is_confirmed: bool, cx: &mut Cx<Self>) {
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        let Some(field) = screen.gitlab.take() else {
            return;
        };
        let typed_text = field.text().trim().to_owned();
        match screen.token_host.take() {
            Some(_) if typed_text.is_empty() => {
                (self.unsaved_token, self.token_error) = (None, None);
            }
            Some(host) => self.save_token(UnsavedToken { host, typed_text }, cx),
            None => match typed_host(&typed_text) {
                Some(host)
                    if self.gitlab_host(cx).unwrap_or_default() == host
                        && (!is_confirmed || self.is_configured(host, cx)) => {}
                Some(host) => {
                    let value = Some(host.to_owned());
                    cx.send(ConfigMsg::Store(vec![("gitlab".into(), value)]));
                }
                None => {
                    let message = Phrase::BadGitlabHost(shown(typed_text));
                    cx.tell_failure(UiText::Settings, message);
                    if let Some(screen) = self.screen.get_mut(&(), cx) {
                        screen.gitlab = Some(field);
                    }
                }
            },
        }
        self.sync_field(cx);
    }

    fn save_token(&mut self, token: UnsavedToken, cx: &mut Cx<Self>) {
        self.token_save_number += 1;
        let number = self.token_save_number;
        self.unsaved_token = Some(token.clone());
        let query = Query::new(WorkQueue::Keyring, move |system| {
            system.save_token(&token.host, &token.typed_text)
        });
        let query = query.shown(UiText::WorkSavingSettings, WorkRank::Requested);
        cx.query(query, move |answer| {
            SettingsScreenMsg::TokenSaved(number, answer)
        });
    }

    /// Записанный токен уходит из поля, а незаписанный остаётся в нём с причиной под полем.
    fn token_saved(&mut self, number: u64, answer: Answer<Result<(), Failure>>, cx: &mut Cx<Self>) {
        if number != self.token_save_number {
            return;
        }
        match answer {
            Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                self.token_error = Some(TokenError::NotSaved(error.into_text()));
            }
            Answer::Fresh(Ok(())) | Answer::Cached(Ok(())) => {
                (self.unsaved_token, self.token_error) = (None, None);
                self.check_gitlab(cx);
            }
            Answer::Failed => {
                self.token_error = Some(TokenError::NotSaved(UiText::InternalError.into()));
            }
        }
    }

    /// Токен узла `host` забыт: узел уходит и из настроек. Если связка ключей отказала, узел
    /// остаётся в них вместе с токеном. Если после просьбы записывали новый токен, ответ опоздал:
    /// узел снова нужен.
    fn token_forgotten(
        &mut self,
        (host, number): (&str, u64),
        answer: Answer<Result<(), Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if number != self.token_save_number {
            return;
        }
        match answer {
            Answer::Fresh(Ok(())) | Answer::Cached(Ok(())) => {
                if self.is_configured(host, cx) {
                    cx.send(ConfigMsg::Store(vec![("gitlab".into(), None)]));
                }
                self.check_gitlab(cx);
            }
            Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                self.token_error = Some(TokenError::NotForgotten(error.into_text()));
            }
            Answer::Failed => {
                self.token_error = Some(TokenError::NotForgotten(UiText::InternalError.into()));
            }
        }
    }

    /// Ставит программу связки ключей той же установкой, что и `Requirements`.
    fn install_keyring(&mut self, cx: &mut Cx<Self>) {
        let Some(installable) = secrets::PROGRAM.map(installation::installable_program) else {
            return;
        };
        self.keyring_install = Some(KeyringInstall::Running);
        let query = Query::new(WorkQueue::Installs, move |system| {
            system.install(installable)
        });
        let query = query
            .in_slot(KEYRING_INSTALL)
            .shown(UiText::WorkInstalling, WorkRank::Requested);
        cx.query(query, SettingsScreenMsg::KeyringInstalled);
    }

    /// После установки записывает токен, набранный в поле, если узел с тех пор прежний.
    fn keyring_installed(&mut self, answer: Answer<InstallResult>, cx: &mut Cx<Self>) {
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => InstallResult::Failed(UiText::InstallerFailed.into()),
        };
        self.keyring_install = match result {
            InstallResult::Done => {
                if let Some(installable) = secrets::PROGRAM.map(installation::installable_program) {
                    cx.send(RequirementsMsg::MarkInstalled(installable));
                }
                self.token_error = None;
                let host = self.gitlab_host(cx);
                let token =
                    (self.unsaved_token.take()).filter(|token| Some(&token.host) == host.as_ref());
                if let Some(token) = token {
                    self.save_token(token, cx);
                }
                None
            }
            InstallResult::Failed(error) => Some(KeyringInstall::Failed(error.into_text())),
            InstallResult::Terminal(command) => {
                cx.copy(command);
                Some(KeyringInstall::InTerminal)
            }
        };
    }

    /// Узел GitLab из адреса удалённого проекта `project`, если он уже прочитан.
    fn remote_host(&self, project: Option<&PathBuf>) -> Option<&str> {
        let (read_for, host) = self.remote.as_ref()?;

        (read_for.as_ref() == project).then_some(host.as_deref())?
    }

    /// Узел GitLab из настроек, а без него - из адреса удалённого проекта.
    fn gitlab_host(&self, cx: &Cx<Self>) -> Option<String> {
        let settings = cx.read::<CurrentSettings>(&())?;
        let stored_host = Some(settings.settings.gitlab.as_str()).filter(|host| !host.is_empty());
        let host = stored_host.or_else(|| self.remote_host(cx.read::<Project>(&())));

        host.map(str::to_owned)
    }

    /// Назван ли узел `host` в настройках.
    fn is_configured(&self, host: &str, cx: &Cx<Self>) -> bool {
        (cx.read::<CurrentSettings>(&())).is_some_and(|settings| settings.settings.gitlab == host)
    }

    /// Читает адрес удалённого проекта, если он ещё не прочитан.
    fn read_remote(&mut self, cx: &mut Cx<Self>) {
        let project = cx.read::<Project>(&()).cloned();
        if self
            .remote
            .as_ref()
            .is_some_and(|(read_for, _)| *read_for == project)
        {
            return;
        }
        self.remote = Some((project.clone(), None));
        let Some(root) = project.clone() else {
            return;
        };
        let query = Query::new(WorkQueue::Programs, move |system| {
            let branch = system.ask_git(&root, &queries::current_branch(), LOCAL_TIMEOUT);
            let branch = branch.ok().and_then(CurrentBranch::name);
            let remotes = system.ask_git(&root, &queries::remotes(), LOCAL_TIMEOUT);
            let remotes = remotes.unwrap_or_default();
            let url = queries::remote_url(remotes.of(&branch.unwrap_or_default()));
            let address = system.ask_git(&root, &url, LOCAL_TIMEOUT).ok()?;

            connections::gitlab_of_address(&address)
        });
        cx.query(query.in_slot(REMOTE), move |answer| {
            SettingsScreenMsg::RemoteRead(project.clone(), answer)
        });
    }

    fn remote_read(
        &mut self,
        (project, answer): (Option<PathBuf>, Answer<Option<String>>),
        cx: &mut Cx<Self>,
    ) {
        if (self.remote.as_ref()).is_some_and(|(read_for, _)| *read_for == project) {
            // Непрочитанный адрес спросят снова.
            self.remote = match answer {
                Answer::Fresh(host) | Answer::Cached(host) => Some((project, host)),
                Answer::Failed => None,
            };
        }
        self.sync_gitlab(cx);
    }

    /// Узел GitLab другой: в открытом разделе он проверяется сразу.
    fn sync_gitlab(&mut self, cx: &mut Cx<Self>) {
        let host = self.gitlab_host(cx);
        let gitlab = host.map(|host| {
            let is_configured = self.is_configured(&host, cx);

            (host, is_configured)
        });
        if self.asked_gitlab == gitlab {
            return;
        }
        if self
            .screen
            .get(&())
            .is_some_and(|screen| screen.section == CONNECTIONS)
        {
            self.asked_gitlab = gitlab;
            self.check_gitlab(cx);
        }
    }

    /// Проверяет ключ SSH и токен узла GitLab.
    fn check_gitlab(&mut self, cx: &mut Cx<Self>) {
        let Some(host) = self.gitlab_host(cx) else {
            return;
        };
        let asked_host = host.clone();
        let is_configured = self.is_configured(&host, cx);
        self.asked_gitlab = Some((host.clone(), is_configured));
        self.gitlab_status = None;
        let query = Query::new(WorkQueue::Programs, move |system| GitlabCheck {
            status: system.gitlab_status(&host, is_configured),
            time: system.local_time().map(|time| (time.hour, time.minute)),
        });
        let query = query
            .in_slot(GITLAB)
            .shown(UiText::WorkConnecting, WorkRank::Requested);
        cx.query(query, move |answer| {
            SettingsScreenMsg::GitlabChecked(asked_host.clone(), answer)
        });
    }

    /// Проверяет ключ SSH на GitHub и вход в `gh`.
    fn check_github(&mut self, cx: &mut Cx<Self>) {
        self.asked_github = true;
        self.github_status = None;
        let query = Query::new(WorkQueue::Programs, |system| GithubCheck {
            status: system.github_status(),
            time: system.local_time().map(|time| (time.hour, time.minute)),
        });
        let query = query
            .in_slot(GITHUB)
            .shown(UiText::WorkConnecting, WorkRank::Requested);
        cx.query(query, SettingsScreenMsg::GithubChecked);
    }

    fn gitlab_checked(&mut self, host: String, answer: Answer<GitlabCheck>, cx: &Cx<Self>) {
        let check = match answer {
            Answer::Fresh(check) | Answer::Cached(check) => check,
            Answer::Failed => GitlabCheck {
                status: GitlabStatus {
                    ssh: Err(internal_error().into()),
                    token: TokenStatus::Unchecked {
                        mask: String::new(),
                        failure: UiText::InternalError.into(),
                    },
                },
                time: None,
            },
        };
        if let TokenStatus::Unchecked { failure, .. } = &check.status.token {
            failure.log_detail();
        }
        if self.gitlab_host(cx).as_ref() == Some(&host) {
            self.gitlab_status = Some((host, check));
        }
    }

    fn github_checked(&mut self, answer: Answer<GithubCheck>) {
        self.github_status = Some(match answer {
            Answer::Fresh(check) | Answer::Cached(check) => check,
            Answer::Failed => GithubCheck {
                status: GithubStatus {
                    ssh: Err(internal_error().into()),
                    gh: GhLogin::SignedOut,
                },
                time: None,
            },
        });
    }

    /// Забывает токен узла, а узел, записанный в настройках, убирает из них.
    fn disconnect(&mut self, cx: &mut Cx<Self>) {
        (self.unsaved_token, self.token_error) = (None, None);
        self.token_save_number += 1;
        let number = self.token_save_number;
        let Some(host) = self.gitlab_host(cx) else {
            return;
        };
        let forgotten = host.clone();
        let query = Query::new(WorkQueue::Keyring, move |system| {
            system.save_token(&host, "")
        });
        let query = query.shown(UiText::WorkSavingSettings, WorkRank::Requested);
        cx.query(query, move |answer| {
            SettingsScreenMsg::TokenForgotten((forgotten.clone(), number), answer)
        });
    }
}

/// Вопрос о сбросе сочетаний для сценариев: вид окошка сверяется с настоящим.
#[cfg(test)]
pub(crate) fn reset_question(count: usize) -> crate::popup::msg::PopupQuestion {
    keys::reset_question(count)
}

impl Component for SettingsScreen {
    const ID: ComponentId = ComponentId::SettingsScreen;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::CurrentSettings,
        ViewTypeId::Style,
        ViewTypeId::ShownFiles,
        ViewTypeId::Project,
        ViewTypeId::Window,
    ];
    type Msg = SettingsScreenMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SettingsScreenMsg, cx: &mut Cx<Self>) {
        match msg {
            SettingsScreenMsg::Toggle { connections } => self.toggle(connections, cx),
            SettingsScreenMsg::ShowFormat(module) => {
                self.show(LANGUAGES, cx);
                self.toggle_format(module, cx);
            }
            SettingsScreenMsg::ChooseFileLanguage(path, item) => {
                self.open_languages(path, item, cx);
            }
            SettingsScreenMsg::FileLanguagePasted(path, clipboard) => {
                self.language_pasted(&path, clipboard, cx);
            }
            SettingsScreenMsg::ShowFileRules(scope) => self.show_rules(scope, cx),
            SettingsScreenMsg::RulesRefused(scope, edit) => self.rules_refused(scope, edit, cx),
            SettingsScreenMsg::LinkOpened(answer) => match answer {
                Answer::Fresh(Ok(())) | Answer::Cached(Ok(())) => {}
                Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                    cx.tell_failure(UiText::Settings, error);
                }
                Answer::Failed => cx.tell_failure(UiText::Settings, UiText::InternalError),
            },
            SettingsScreenMsg::RemoteRead(project, answer) => {
                self.remote_read((project, answer), cx);
            }
            SettingsScreenMsg::GitlabChecked(host, answer) => self.gitlab_checked(host, answer, cx),
            SettingsScreenMsg::GithubChecked(answer) => self.github_checked(answer),
            SettingsScreenMsg::TokenSaved(number, answer) => self.token_saved(number, answer, cx),
            SettingsScreenMsg::TokenForgotten((host, number), answer) => {
                self.token_forgotten((&host, number), answer, cx);
            }
            SettingsScreenMsg::KeyringInstalled(answer) => self.keyring_installed(answer, cx),
            SettingsScreenMsg::CodeFontsFound(version, answer) => {
                self.code_fonts_found(version, answer, cx);
            }
            SettingsScreenMsg::Pasted(field, clipboard) => {
                self.paste_clipboard(field, clipboard, cx)
            }
            SettingsScreenMsg::ResetAnswered(reply) => self.reset_answered(reply, cx),
        }
        self.sync_field(cx);
    }

    /// Карточки стилей составлены на прежнем языке, поэтому собираются заново.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if !matches!(event, Event::Exec(ExecEvent::LanguageChanged)) {
            return;
        }
        self.cards = None;
        if self.screen.get(&()).is_some()
            && let Some(inputs) = self.screen_inputs(&cx.views())
        {
            self.update_cards(&inputs.settings);
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::CurrentSettings(()) => {
                if let Some(settings) = cx
                    .read::<CurrentSettings>(&())
                    .map(|current_settings| Arc::clone(&current_settings.settings))
                    && self.screen.get(&()).is_some()
                {
                    self.update_cards(&settings);
                }
                self.sync_rules(cx);
                self.sync_gitlab(cx);
            }
            // Могли прийти шрифты системы.
            ViewId::Style(()) => self.find_code_fonts(cx),
            // Показ другой вкладки закрывает экран. Если же закрыли вкладку под ним, экран остаётся
            // над соседней.
            ViewId::ShownFiles(()) => {
                self.sync_languages(cx);
                let shown_text = cx
                    .read::<ShownFiles>(&())
                    .and_then(|shown_files| shown_files.active().cloned());
                let text_below = self.screen.get(&()).map(|screen| screen.text_below.clone());
                let tabs = cx.read::<Tabs>(&());
                let is_tab_open = |path: &PathBuf| {
                    tabs.is_some_and(|tabs| {
                        (tabs.panes.iter()).any(|pane| pane.tabs.contains(path))
                    })
                };
                if shown_text.is_none()
                    && let Some(screen) = self.screen.get_mut(&(), cx)
                {
                    screen.text_below = None;
                }
                if let (Some(shown_text), Some(text_below)) = (shown_text, text_below)
                    && Some(&shown_text) != text_below.as_ref()
                {
                    match text_below.as_ref().is_none_or(is_tab_open) {
                        true => self.close(cx),
                        false => {
                            if let Some(screen) = self.screen.get_mut(&(), cx) {
                                screen.text_below = Some(shown_text);
                            }
                        }
                    }
                }
            }
            ViewId::Project(()) => {
                let project = cx.read::<Project>(&()).cloned();
                if self
                    .screen
                    .get(&())
                    .is_some_and(|screen| screen.project != project)
                {
                    self.close(cx);
                }
            }
            ViewId::Window(()) => {
                let is_focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                // Запись сочетания прерывает потеря фокуса, а не любая перемена окна без него.
                let was_focused = std::mem::replace(&mut self.is_window_focused, is_focused);
                if was_focused
                    && !is_focused
                    && let Some(screen) = self.screen.get_mut(&(), cx)
                    && screen.keys.is_recording()
                {
                    screen.keys.stop_recording();
                }
            }
            _ => {}
        }
        self.sync_field(cx);
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::FileLanguages {
            return self.languages_input(input, cx);
        }
        let is_field = *area == AreaId::SettingsField;
        let focus_visible = match input {
            Input::Action(..) => Some(true),
            Input::Pointer { .. } => Some(false),
            _ => None,
        };
        if let Some(focus_visible) = focus_visible
            && let Some(screen) = self.screen.get_mut(&(), cx)
        {
            screen.focus_visible = focus_visible;
        }
        match input {
            Input::Action(action, _) if is_field => self.field_action(action, cx),
            Input::Action(action, _) => self.screen_action(action, cx),
            Input::Text(text) if is_field => self.insert_text(&text, cx),
            Input::Shortcut(shortcut) => self.handle_shortcut(shortcut, cx),
            Input::Pointer {
                at: point,
                button: Button::Left,
                spot,
                clicks,
            } => {
                let settings_spot = match spot {
                    HitSpot::Settings(spot) => Some(spot),
                    _ => None,
                };
                self.click((settings_spot, point, clicks), cx);
                if let HitSpot::DialogEdge(direction) = spot {
                    let bounds = window_bounds(&cx.views());
                    let window = self.window_mut(cx);
                    if let Some(capture) = window.map(|it| it.press_edge(direction, point, &bounds))
                    {
                        cx.capture_pointer(capture);
                    }
                }
            }
            Input::Drag { at: point, .. } => self.drag(point, cx),
            Input::Release { .. } | Input::Cancel(_) => {
                self.drop_rule(matches!(input, Input::Cancel(_)), cx);
                if let Some(window) = self.window.get_mut(&(), cx) {
                    window.release();
                }
                if self.pressed_field().is_some()
                    && let Some(screen) = self.screen.get_mut(&(), cx)
                {
                    screen.pressed_field = None;
                }
            }
            Input::Wheel { delta, phase, .. } => self.wheel((delta, phase), cx),
            Input::Close => self.close(cx),
            _ => {}
        }
        self.sync_field(cx);
    }

    fn hit_test(
        &self,
        area: &AreaId,
        point: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        if *area == AreaId::FileLanguages {
            return self.languages_hit_test(point, now, views);
        }
        if !matches!(area, AreaId::Settings | AreaId::SettingsField) {
            return None;
        }
        let screen = self.screen.get(&())?;
        let inputs = self.screen_inputs(views)?;
        let rect = self.screen_rect(views);
        let edges = (
            rect.left as f64,
            rect.top as f64,
            rect.width as f64,
            rect.height as f64,
        );
        let border_width = RESIZE_BORDER_WIDTH * inputs.style.scale.ui;
        if let Some(direction) = edge_at(point, edges, border_width) {
            return Some(HitInfo {
                spot: HitSpot::DialogEdge(direction),
                cursor_icon: direction.into(),
                click_group: (3, 0),
                ..HitInfo::default()
            });
        }
        let spot = self.spot_at(screen, (&inputs, now), point);
        let cursor_icon = match spot {
            None | Some(SettingsSpot::Spot(SettingsPart::Outside)) => CursorIcon::Default,
            Some(SettingsSpot::Spot(SettingsPart::FontList)) => CursorIcon::Default,
            Some(SettingsSpot::Spot(
                SettingsPart::Languages(LanguageListSpot::Inside)
                | SettingsPart::Row(_, Some(RowPart::Blank)),
            )) => CursorIcon::Default,
            Some(SettingsSpot::Spot(
                SettingsPart::Head | SettingsPart::Row(_, Some(RowPart::Grip)),
            )) => CursorIcon::Grab,
            Some(SettingsSpot::Field(_)) if screen.section == LANGUAGES => CursorIcon::Text,
            Some(SettingsSpot::Field(_)) if screen.focused_field().is_some() => CursorIcon::Text,
            Some(_) => CursorIcon::Pointer,
        };

        let tooltip = match spot {
            Some(SettingsSpot::Spot(SettingsPart::Row(row, Some(RowPart::Delete)))) => {
                self.delete_tooltip(screen, (&inputs, now), row)
            }
            _ => None,
        };

        Some(HitInfo {
            tooltip,
            spot: spot.map_or(HitSpot::Unnamed, HitSpot::Settings),
            cursor_icon,
            // Повторные нажатия считаются отдельно для шапки, для краёв и для каждого поля.
            click_group: match spot {
                Some(SettingsSpot::Spot(SettingsPart::Head)) => (1, 0),
                Some(SettingsSpot::Field(index)) => (2, index),
                _ => (0, 0),
            },
            ..HitInfo::default()
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        if *area == AreaId::FileLanguages {
            return self.languages_paint(now, (style, views), out);
        }
        if *area != AreaId::Settings {
            return;
        }
        let (Some(screen), Some(inputs)) = (self.screen.get(&()), self.screen_inputs(views)) else {
            return;
        };
        let hovered = views
            .read::<PointerTarget>(&())
            .and_then(|target| target.hovered.as_ref());
        let hovered_spot = hovered.and_then(|(area_key, hit_spot)| match hit_spot {
            HitSpot::Settings(spot) if area_key.component == ComponentId::SettingsScreen => {
                Some(*spot)
            }
            _ => None,
        });
        let fonts = views.fonts();
        let layout = self.layout(views);
        let mut painter = Painter { out, style, fonts };
        match screen.section {
            KEYS => {
                let Some(view) = shown_keys(views) else {
                    return;
                };
                let body = Body::<()>::Keys(view);
                let settings_view = self.settings_view(screen, (&inputs, now), body, None);
                layout.paint(&mut painter, &settings_view, hovered_spot);
            }
            ABOUT => {
                let view = about::view(&inputs);
                let body = Body::<()>::About(&view);
                let settings_view = self.settings_view(screen, (&inputs, now), body, None);
                layout.paint(&mut painter, &settings_view, hovered_spot);
            }
            CONNECTIONS => {
                let view = self.connections_view(&inputs);
                let edited_input = screen.gitlab.as_ref().map(Field::input);
                let body = Body::<()>::Connections(&view);
                let settings_view = self.settings_view(screen, (&inputs, now), body, edited_input);
                layout.paint(&mut painter, &settings_view, hovered_spot);
            }
            _ => {
                self.with_rows_view(screen, (&inputs, now), |_, settings_view| {
                    layout.paint(&mut painter, settings_view, hovered_spot);
                });
            }
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<crate::exec::Deadline> {
        let screen_end = self.screen.get(&()).and_then(|screen| {
            let list_end = (screen.font_list.as_ref()).and_then(|list| list.animation_end(now));
            let list_end = list_end.max(screen.rules.animation_end(now));

            screen.list_scroll.animation_end(now).max(list_end)
        });
        let deadline = screen_end.max(self.languages_animation_end(now))?;

        Some(crate::exec::Deadline {
            at: deadline,
            redraw: crate::exec::RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    /// Закрывает экран; его место и размер и карточки остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = SettingsScreen {
            window: std::mem::take(&mut self.window),
            cards: self.cards.take(),
            is_window_focused: self.is_window_focused,
            ..SettingsScreen::default()
        };
    }
}
