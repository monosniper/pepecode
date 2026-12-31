//! Обновление редактора: проверяет, не вышла ли новая версия, по просьбе пользователя качает и
//! ставит её и перезапускает окно. Сам ничего не ставит.

mod card;
mod check;
pub mod msg;
mod news;
pub mod view;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use msg::{CheckResult, UpdatesMsg};
use pepe_lib::{
    infra::failure::Failure,
    updates::{
        Description, UpdateError, Version,
        changelog::{self, Release},
        local_time::LocalTime,
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{StatusPart, StatusSlot},
    },
    text::{Phrase, UiText, Wording, shown, t},
};
use view::{
    CHECK_INTERVAL, CheckTime, MIN_CHECK_INTERVAL, NewReleases, RestartWarning, UPDATE_CARD,
    UpdateStatus, UpdateStatusView,
};

use crate::{
    config::view::{CurrentSettings, Style},
    exec::{
        AfterExit, Component, ComponentId, ComputeView, Cx, Deadline, Event, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input},
        view::{
            Area, AreaId, AreaKind, AreaView, Place, PlaceId, PlaceView, Point, Project, Rect,
            RunningVersion, Window,
        },
        views_from_state,
        work::{
            Answer, Query, RequestSlot, Subscription, SubscriptionSender, SubscriptionSource,
            WorkQueue,
        },
    },
    status::{
        msg::StatusEvent,
        view::{STATUS_AREA, StatusParts, StatusSubject},
    },
    system::{System, UpdateSetup, WatchEvent},
    texts::msg::{OpenParams, TextsMsg},
    unsaved_changes::msg::UnsavedChangesMsg,
    vcs::view::OpenedRequest,
};

const PREPARE: RequestSlot = RequestSlot::new("prepare updates");
const CHECK: RequestSlot = RequestSlot::new("check updates");
const DOWNLOAD: RequestSlot = RequestSlot::new("download update");
const INSTALL: RequestSlot = RequestSlot::new("install update");
const LINKED: RequestSlot = RequestSlot::new("linked version");
const TIME: RequestSlot = RequestSlot::new("local time");
const PAGE: RequestSlot = RequestSlot::new("changes page");
const POSTPONE: RequestSlot = RequestSlot::new("postpone update");

const CHECK_DEADLINE: &str = "проверка обновлений";
const MIDNIGHT_DEADLINE: &str = "смена дня проверки обновлений";

/// Что с новой версией.
#[derive(Clone, Default, PartialEq)]
enum Stage {
    /// Новой нет или о ней не известно.
    #[default]
    Nothing,
    Available(Description),
    Downloading {
        description: Description,
        downloaded_size: usize,
    },
    Installing(Description),
    /// Установлена и ждёт перезапуска.
    Ready(Version),
    Failed(Description, UpdateError),
}

/// Последняя проверка, о которой говорится пользователю.
#[derive(Clone, Default, PartialEq)]
enum LastCheck {
    #[default]
    Never,
    /// Идёт проверка по кнопке.
    Running,
    Done(CheckTime),
    Failed(UpdateError),
}

#[derive(Default)]
struct UpdateState {
    /// Откуда запущен редактор; `None` - ещё не известно.
    setup: Option<UpdateSetup>,
    /// Описание последнего выпуска, если он новее запущенной версии.
    latest: Option<Description>,
    stage: Stage,
    last_check: LastCheck,
    is_card_open: bool,
    /// Плашку убирали: в строке статуса стоит метка.
    is_postponed: bool,
}

pub struct Updates {
    state: TrackedMap<UpdateState>,
    /// Пришло `UpdatesMsg::Start`.
    is_started: bool,
    versions_watch: Option<Subscription>,
    /// Версия, которую просили больше не показывать.
    postponed: Option<Version>,
    /// Проверка идёт.
    is_checking: bool,
    /// Когда редактор проверит обновления сам.
    check_at: Option<Instant>,
    /// Когда "сегодня" у времени проверки станет неправдой.
    midnight: Option<Instant>,
    is_focused: bool,
    /// Версия поставлена, и осталось узнать, ведёт ли на неё команда `pepe`.
    awaits_link: bool,
}

views_from_state! { Updates {
    state: UpdateState[id: ()] => {
        UpdateStatus(id),
        StatusParts((ComponentId::Updates, StatusSubject::Window)),
        NewReleases(id),
        Area(UPDATE_CARD),
        Place(PlaceId { area: UPDATE_CARD, parent: UPDATE_CARD }),
    }
} }

/// Номер запущенной версии.
fn running_version(views: &ViewReader) -> Option<Version> {
    Version::parse(&views.read::<RunningVersion>(&())?.number).ok()
}

impl UpdateState {
    fn is_card_shown(&self) -> bool {
        self.is_card_open && self.stage != Stage::Nothing
    }

    fn status(&self, views: &mut TrackingReader) -> UpdateStatusView {
        match &self.setup {
            Some(setup) if setup.is_configured && setup.versions.is_none() => {
                return UpdateStatusView::FromSources;
            }
            Some(setup) if setup.is_configured => {}
            Some(_) => return UpdateStatusView::NotConfigured,
            None => {
                return match &self.last_check {
                    LastCheck::Failed(error) => {
                        UpdateStatusView::CheckFailed(Failure::from(error.clone()).text)
                    }
                    _ => UpdateStatusView::NotConfigured,
                };
            }
        }
        let number = |description: &Description| description.version.to_string();
        match (&self.stage, &self.last_check) {
            (Stage::Nothing, LastCheck::Never) => UpdateStatusView::NotChecked,
            (Stage::Nothing, LastCheck::Running) => UpdateStatusView::Checking,
            (Stage::Nothing, LastCheck::Done(time)) => UpdateStatusView::Latest(*time),
            (Stage::Nothing, LastCheck::Failed(error)) => {
                UpdateStatusView::CheckFailed(Failure::from(error.clone()).text)
            }
            (Stage::Available(description), _) => {
                let running_version = running_version(&views.views());
                let releases: Vec<&Release> = (running_version.iter())
                    .flat_map(|running_version| description.releases_after(running_version))
                    .collect();

                UpdateStatusView::Available {
                    number: number(description),
                    changes: releases
                        .first()
                        .map_or_else(Vec::new, |release| release.changes.clone()),
                    change_count: releases.iter().map(|release| release.changes.len()).sum(),
                }
            }
            (
                Stage::Downloading {
                    description,
                    downloaded_size,
                },
                _,
            ) => UpdateStatusView::Downloading {
                number: number(description),
                downloaded_size: *downloaded_size,
                size: description.size as usize,
            },
            (Stage::Installing(description), _) => {
                UpdateStatusView::Installing(number(description))
            }
            (Stage::Ready(version), _) => {
                // Вкладки помнит сеанс проекта, а у запроса на слияние и у окна без проекта его нет.
                views.read::<Project>(&());
                let is_review = views.read::<OpenedRequest>(&()).is_some();
                let keeps_tabs = !is_review && views.views().project().is_some();
                let warning = match keeps_tabs {
                    false => RestartWarning::Tabs,
                    true => RestartWarning::Nothing,
                };

                UpdateStatusView::Ready {
                    number: version.to_string(),
                    warning,
                }
            }
            (Stage::Failed(_, error), _) => {
                UpdateStatusView::UpdateFailed(Failure::from(error.clone()).text)
            }
        }
    }
}

impl ComputeView<UpdateStatus> for UpdateState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> UpdateStatusView {
        self.status(views)
    }
}

impl ComputeView<Area> for UpdateState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Card)
    }
}

/// Пока плашка не показана, её место пустое.
impl ComputeView<Place> for UpdateState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        if !self.is_card_shown() {
            return PlaceView::default();
        }
        views.read::<Window>(&());
        views.read::<Style>(&());
        views.place(&STATUS_AREA);
        let status = self.status(views);

        card::place(&status, &views.views()).into()
    }
}

impl ComputeView<StatusParts> for UpdateState {
    /// Метка, которая напоминает об отложенном обновлении или перезапуске.
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Vec<StatusPart> {
        let mark: Wording = match &self.stage {
            _ if !self.is_postponed => return Vec::new(),
            Stage::Available(description) | Stage::Failed(description, _) => {
                Phrase::VersionNumber(shown(&description.version)).into()
            }
            Stage::Ready(_) => UiText::Restart.into(),
            Stage::Nothing | Stage::Downloading { .. } | Stage::Installing(_) => return Vec::new(),
        };

        vec![StatusPart::new(StatusSlot::UpdateMark, mark).clickable()]
    }
}

impl ComputeView<NewReleases> for UpdateState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Vec<Release> {
        let running_version = running_version(&views.views());
        let releases =
            (self.latest.iter().zip(running_version)).flat_map(|(latest, running_version)| {
                latest
                    .releases_after(&running_version)
                    .cloned()
                    .collect::<Vec<_>>()
            });

        releases.collect()
    }
}

struct VersionsWatch(PathBuf);

impl SubscriptionSource for VersionsWatch {
    type Item = WatchEvent;

    fn open(self, system: &dyn System, sender: SubscriptionSender<WatchEvent>) {
        system.watch(self.0, sender);
    }
}

impl Default for Updates {
    fn default() -> Self {
        Updates {
            state: TrackedMap::with_initial([((), UpdateState::default())]),
            is_started: false,
            versions_watch: None,
            postponed: None,
            is_checking: false,
            check_at: None,
            midnight: None,
            is_focused: false,
            awaits_link: false,
        }
    }
}

/// Проверяет ли редактор обновления сам.
fn checks_by_itself(cx: &Cx<Updates>) -> bool {
    cx.read::<CurrentSettings>(&())
        .is_some_and(|current| current.settings.check_updates)
}

/// Отказ из-за ошибки в самом редакторе.
fn internal_failure() -> UpdateError {
    UpdateError::Other(UiText::InternalError.into())
}

impl Updates {
    fn stage(&self) -> &Stage {
        self.state.get(&()).map_or(&Stage::Nothing, |it| &it.stage)
    }

    /// Программа, которую можно обновить: установленная и с ключом выпусков.
    fn can_update(&self) -> bool {
        let setup = self.state.get(&()).and_then(|state| state.setup.as_ref());

        setup.is_some_and(|setup| setup.is_configured && setup.versions.is_some())
    }

    /// Меняет стадию. `opens_card` - показать плашку; метка тогда ставится заново, только если
    /// плашку уберут.
    fn set_stage(&mut self, stage: Stage, opens_card: bool, cx: &mut Cx<Self>) {
        if let Some(state) = self.state.get_mut(&(), cx) {
            state.stage = stage;
            state.is_card_open = opens_card;
            state.is_postponed = !opens_card;
        }
    }

    fn set_last_check(&mut self, last_check: LastCheck, cx: &mut Cx<Self>) {
        if let Some(state) = self.state.get_mut(&(), cx) {
            state.last_check = last_check;
        }
    }

    /// Узнаёт, откуда запущен редактор.
    fn prepare(&mut self, cx: &mut Cx<Self>) {
        let query = Query::new(WorkQueue::Programs, |system| {
            (system.update_setup(), check::postponed(system))
        });
        cx.query(query.in_slot(PREPARE), UpdatesMsg::Prepared);
    }

    fn handle_setup(&mut self, setup: UpdateSetup, postponed: Option<Version>, cx: &mut Cx<Self>) {
        let versions = setup.versions.clone();
        self.postponed = postponed;
        if let Some(state) = self.state.get_mut(&(), cx) {
            state.setup = Some(setup);
        }
        if !self.can_update() {
            return;
        }
        if let Some(versions) = versions {
            let watch = cx.subscribe(VersionsWatch(versions), UpdatesMsg::VersionsChanged);
            self.versions_watch = Some(watch);
        }
        self.read_linked(cx);
        if checks_by_itself(cx) {
            self.check(false, cx);
        }
    }

    /// Запрашивает проверку. Своя (не `is_requested`) идёт молча.
    fn check(&mut self, is_requested: bool, cx: &mut Cx<Self>) {
        self.check_at = None;
        if !self.can_update() {
            return;
        }
        self.is_checking = true;
        if is_requested {
            self.set_last_check(LastCheck::Running, cx);
        }
        let query = Query::new(WorkQueue::Programs, move |system| {
            check::check(system, is_requested)
        });
        cx.query(query.in_slot(CHECK), UpdatesMsg::Checked);
    }

    /// Назначает следующую свою проверку через `delay`, если они включены.
    fn schedule_check(&mut self, delay: Duration, cx: &Cx<Self>) {
        self.check_at = checks_by_itself(cx).then(|| cx.now + delay);
    }

    fn handle_check_result(&mut self, result: CheckResult, cx: &mut Cx<Self>) {
        self.is_checking = false;
        let is_requested =
            (self.state.get(&())).is_some_and(|state| state.last_check == LastCheck::Running);
        let check = match result {
            Ok(check) => *check,
            Err(error) => {
                log!(
                    "проверка обновлений: {}",
                    Failure::from(error.clone()).full_text()
                );
                self.schedule_check(MIN_CHECK_INTERVAL, cx);
                if is_requested {
                    self.set_last_check(LastCheck::Failed(error), cx);
                }
                return;
            }
        };
        let age =
            (check.now.zip(check.at)).map_or(0, |(now, at)| now.seconds.saturating_sub(at.seconds));
        self.schedule_check(CHECK_INTERVAL.saturating_sub(Duration::from_secs(age)), cx);
        self.set_check_time(check.at, check.now, cx);
        let Some(running_version) = running_version(&cx.views()) else {
            return;
        };
        let version = check.description.version.clone();
        // Плашку могли убрать и здесь, пока шла проверка: верна более новая из версий.
        self.postponed = self.postponed.take().max(check.postponed);
        let is_new = version > running_version;
        if let Some(state) = self.state.get_mut(&(), cx) {
            state.latest = is_new.then(|| check.description.clone());
        }
        // Начатое обновление доводится до конца, а поставленная версия ждёт перезапуска.
        if matches!(
            self.stage(),
            Stage::Downloading { .. } | Stage::Installing(_)
        ) {
            return;
        }
        let is_installed = (check.linked_version.as_ref())
            .is_some_and(|linked_version| *linked_version >= version);
        match (is_new && !is_installed, self.stage()) {
            // О той же версии уже сказано.
            (true, Stage::Available(known)) if known.version == version => {}
            (true, _) => {
                let opens_card = self.postponed.as_ref() != Some(&version);
                self.set_stage(Stage::Available(check.description), opens_card, cx);
            }
            (false, stage) => {
                if matches!(stage, Stage::Available(_) | Stage::Failed(..)) {
                    self.set_stage(Stage::Nothing, false, cx);
                }
                self.handle_linked_version(check.linked_version, cx);
            }
        }
    }

    /// Узнаёт, который час: пока система спала, часы сроков стояли.
    fn read_time(&self, cx: &mut Cx<Self>) {
        let query = Query::new(WorkQueue::Programs, |system| system.local_time());
        cx.query(query.in_slot(TIME), UpdatesMsg::TimeRead);
    }

    /// Сверяет сроки с временем `now`: прошедшая полночь снимает "сегодня", а прошедшие сутки
    /// начинают проверку.
    fn time_read(&mut self, now: LocalTime, cx: &mut Cx<Self>) {
        let last_check = self.state.get(&()).map(|state| &state.last_check);
        let Some(&LastCheck::Done(CheckTime { time: Some(at), .. })) = last_check else {
            return;
        };
        self.set_check_time(Some(at), Some(now), cx);
        if !self.is_checking {
            let age = Duration::from_secs(now.seconds.saturating_sub(at.seconds));
            self.schedule_check(CHECK_INTERVAL.saturating_sub(age), cx);
        }
    }

    /// Запоминает, когда проверено; `now` - время этой же минуты.
    fn set_check_time(&mut self, at: Option<LocalTime>, now: Option<LocalTime>, cx: &mut Cx<Self>) {
        self.midnight = now.map(|now| cx.now + Duration::from_secs(now.seconds_to_midnight()));
        let is_today = at.zip(now).is_some_and(|(at, now)| at.date == now.date);
        self.set_last_check(LastCheck::Done(CheckTime { time: at, is_today }), cx);
    }

    /// Качает вышедшую версию. После отказа - снова.
    fn update(&mut self, cx: &mut Cx<Self>) {
        let (Stage::Available(description) | Stage::Failed(description, _)) = self.stage() else {
            return;
        };
        let description = description.clone();
        let stage = Stage::Downloading {
            description: description.clone(),
            downloaded_size: 0,
        };
        self.set_stage(stage, true, cx);
        let query =
            Query::with_progress(WorkQueue::Programs, move |system, report, cancel_token| {
                system.download_update(&description, report, &|| cancel_token.is_needed())
            });
        cx.query_with_progress(
            query.in_slot(DOWNLOAD),
            UpdatesMsg::Progress,
            UpdatesMsg::Downloaded,
        );
    }

    fn handle_download_result(&mut self, result: Result<PathBuf, UpdateError>, cx: &mut Cx<Self>) {
        let Stage::Downloading { description, .. } = self.stage() else {
            return;
        };
        let description = description.clone();
        match result {
            Ok(archive) => {
                let version = description.version.clone();
                self.set_stage(Stage::Installing(description), true, cx);
                // Установку не отменяют: она короткая и доводится до конца.
                let query = Query::new(WorkQueue::Programs, move |system| {
                    system.install_update(&version, &archive)
                });
                cx.query(query.in_slot(INSTALL).must_finish(), UpdatesMsg::Installed);
            }
            Err(error) => self.fail(description, error, cx),
        }
    }

    fn fail(&mut self, description: Description, error: UpdateError, cx: &mut Cx<Self>) {
        log!(
            "обновление до {}: {}",
            description.version,
            Failure::from(error.clone()).full_text()
        );
        self.set_stage(Stage::Failed(description, error), true, cx);
    }

    fn installed(&mut self, result: Result<(), UpdateError>, cx: &mut Cx<Self>) {
        match (result, self.stage()) {
            (Err(error), Stage::Installing(description)) => {
                let description = description.clone();
                self.fail(description, error, cx);
            }
            // Поставленное видно по ссылке: после сброса стадия уже другая.
            (result, _) => {
                if let Err(error) = result {
                    log!(
                        "обновление не поставлено: {}",
                        Failure::from(error.clone()).full_text()
                    );
                }
                self.awaits_link = true;
                self.read_linked(cx);
            }
        }
    }

    /// Спрашивает, на какую версию ведёт команда `pepe`.
    fn read_linked(&mut self, cx: &mut Cx<Self>) {
        let query = Query::new(WorkQueue::Programs, |system| system.linked_version());
        cx.query(query.in_slot(LINKED), UpdatesMsg::Linked);
    }

    /// Версия поставлена, но ссылка ведёт не на неё: её вернули другим окном или не прочитали.
    /// Версию снова предлагают поставить.
    fn finish_installation(&mut self, cx: &mut Cx<Self>) {
        if std::mem::take(&mut self.awaits_link)
            && let Stage::Installing(description) = self.stage()
        {
            let description = description.clone();
            self.set_stage(Stage::Available(description), false, cx);
        }
    }

    /// Команда `pepe` ведёт на версию `linked_version`: новее запущенной - ждёт перезапуска, а если
    /// её вернули на прежнюю, перезапускаться незачем, и вышедшую версию снова предлагают поставить.
    /// Разговор о версии ещё новее идёт своим чередом.
    fn handle_linked_version(&mut self, linked_version: Option<Version>, cx: &mut Cx<Self>) {
        let (Some(linked_version), Some(running_version)) =
            (linked_version, running_version(&cx.views()))
        else {
            return;
        };
        match self.stage() {
            Stage::Available(description)
            | Stage::Downloading { description, .. }
            | Stage::Installing(description)
            | Stage::Failed(description, _)
                if description.version > linked_version => {}
            Stage::Ready(version) if *version == linked_version => {}
            _ if linked_version > running_version => {
                cx.cancel(DOWNLOAD);
                self.set_stage(Stage::Ready(linked_version), true, cx);
            }
            Stage::Ready(_) => {
                let latest = self.state.get(&()).and_then(|state| state.latest.clone());
                let stage = latest.map_or(Stage::Nothing, Stage::Available);
                self.set_stage(stage, false, cx);
            }
            _ => {}
        }
    }

    /// Открывает вкладкой `name` список изменений версий, которые вернёт `releases`. Вкладка
    /// показывает файл, и он пишется в каталог состояния.
    fn open_page(
        &mut self,
        title: UiText,
        releases: impl FnOnce(&dyn System) -> Vec<Release> + Send + 'static,
        cx: &mut Cx<Self>,
    ) {
        let name = t(title);
        let query = Query::new(WorkQueue::Writes, move |system| {
            system.write_markdown_page(name, &news::markdown(name, &releases(system)))
        });
        cx.query(query.in_slot(PAGE), move |answer| {
            UpdatesMsg::PageWritten(title, answer)
        });
    }

    /// Убирает плашку. О вышедшей версии запоминается на диске, чтобы не всплывала и в других
    /// окнах.
    fn postpone(&mut self, cx: &mut Cx<Self>) {
        if let Some(state) = self.state.get_mut(&(), cx) {
            (state.is_card_open, state.is_postponed) = (false, true);
        }
        if let Stage::Available(description) | Stage::Failed(description, _) = self.stage() {
            let version = description.version.clone();
            self.postponed = Some(version.clone());
            let query = Query::new(WorkQueue::Writes, move |system| {
                check::store_postponed(system, &version);
            });
            cx.query(query.in_slot(POSTPONE), |_| UpdatesMsg::Stored);
        }
    }
}

impl Component for Updates {
    const ID: ComponentId = ComponentId::Updates;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::CurrentSettings, ViewTypeId::Window];
    type Msg = UpdatesMsg;
    type Event = crate::exec::Never;

    /// Нажатие на метку в строке состояния открывает и закрывает плашку.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::Status(StatusEvent::PartChosen {
            component: ComponentId::Updates,
            ..
        }) = event
            && let Some(state) = self.state.get_mut(&(), cx)
        {
            state.is_card_open = !state.is_card_open;
        }
    }

    fn handle(&mut self, msg: UpdatesMsg, cx: &mut Cx<Self>) {
        match msg {
            UpdatesMsg::Start => {
                self.is_started = true;
                self.prepare(cx);
            }
            UpdatesMsg::Prepared(
                Answer::Fresh((setup, postponed)) | Answer::Cached((setup, postponed)),
            ) => {
                self.handle_setup(setup, postponed, cx);
            }
            UpdatesMsg::Prepared(Answer::Failed) => {
                log!("обновления: не узнать, откуда запущен редактор");
                let error = internal_failure();
                self.set_last_check(LastCheck::Failed(error), cx);
            }
            UpdatesMsg::Check => self.check(true, cx),
            UpdatesMsg::Checked(Answer::Fresh(result) | Answer::Cached(result)) => {
                self.handle_check_result(result, cx);
            }
            UpdatesMsg::Checked(Answer::Failed) => {
                self.handle_check_result(Err(internal_failure()), cx);
            }
            UpdatesMsg::Update => self.update(cx),
            UpdatesMsg::Progress(size) => {
                if matches!(self.stage(), Stage::Downloading { .. })
                    && let Some(state) = self.state.get_mut(&(), cx)
                    && let Stage::Downloading {
                        downloaded_size, ..
                    } = &mut state.stage
                {
                    *downloaded_size = size;
                }
            }
            UpdatesMsg::Downloaded(Answer::Fresh(result) | Answer::Cached(result)) => {
                self.handle_download_result(result, cx);
            }
            UpdatesMsg::Downloaded(Answer::Failed) => {
                self.handle_download_result(Err(internal_failure()), cx);
            }
            UpdatesMsg::Installed(Answer::Fresh(result) | Answer::Cached(result)) => {
                self.installed(result, cx);
            }
            UpdatesMsg::Installed(Answer::Failed) => {
                self.installed(Err(internal_failure()), cx);
            }
            UpdatesMsg::Cancel => {
                if let Stage::Downloading { description, .. } = self.stage() {
                    let description = description.clone();
                    cx.cancel(DOWNLOAD);
                    self.set_stage(Stage::Available(description), true, cx);
                }
            }
            UpdatesMsg::Restart => {
                if matches!(self.stage(), Stage::Ready(_)) {
                    cx.send(UnsavedChangesMsg::Quit(AfterExit::Restart));
                }
            }
            UpdatesMsg::OpenNews => {
                let releases = cx.read::<NewReleases>(&()).cloned().unwrap_or_default();
                self.open_page(UiText::WhatsNew, move |_| releases, cx);
            }
            UpdatesMsg::OpenChangelog => {
                let releases = |system: &dyn System| changelog::parse(system.changelog());
                self.open_page(UiText::Changelog, releases, cx);
            }
            UpdatesMsg::PageWritten(title, answer) => match answer {
                Answer::Fresh(Ok(path)) | Answer::Cached(Ok(path)) => {
                    let params = OpenParams {
                        show: true,
                        ..OpenParams::default()
                    };
                    cx.send(TextsMsg::Open {
                        path,
                        at: None,
                        params,
                    });
                }
                Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                    cx.tell_failure(title, error.of(Phrase::OfFile(t(title).into())));
                }
                Answer::Failed => {
                    let error = Failure::from(UiText::InternalError);
                    cx.tell_failure(title, error.of(Phrase::OfFile(t(title).into())));
                }
            },
            UpdatesMsg::Postpone => self.postpone(cx),
            UpdatesMsg::VersionsChanged(WatchEvent::Refused(error)) => {
                cx.tell_failure(UiText::CheckUpdates, error);
            }
            UpdatesMsg::VersionsChanged(WatchEvent::Paths(_) | WatchEvent::EventsLost) => {
                self.read_linked(cx)
            }
            UpdatesMsg::Linked(answer) => {
                // Сохранённый ответ мог быть прочитан до установки.
                let is_final = !matches!(answer, Answer::Cached(_));
                if let Answer::Fresh(linked) | Answer::Cached(linked) = answer {
                    let was_ready = matches!(self.stage(), Stage::Ready(_));
                    self.handle_linked_version(linked, cx);
                    // Версию ставило другое окно, а проверка этого окна о ней ещё не знала.
                    if was_ready
                        && matches!(self.stage(), Stage::Nothing)
                        && let Some(state) = self.state.get_mut(&(), cx)
                    {
                        state.last_check = LastCheck::Never;
                    }
                }
                if is_final {
                    self.finish_installation(cx);
                }
            }
            UpdatesMsg::TimeRead(Answer::Cached(Some(now)) | Answer::Fresh(Some(now))) => {
                self.time_read(now, cx);
            }
            UpdatesMsg::TimeRead(_) => {}
            UpdatesMsg::Stored => {}
        }
    }

    /// Выключатель своих проверок: включённый назначает проверку, выключенный снимает. Когда окно
    /// получает фокус, заново узнаёт, на какую версию ведёт команда `pepe`: слежки может не быть.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Window(()) = view_id {
            let is_focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
            let was_focused = std::mem::replace(&mut self.is_focused, is_focused);
            if is_focused && !was_focused && self.can_update() {
                self.read_linked(cx);
                self.read_time(cx);
            }
            return;
        }
        if !checks_by_itself(cx) {
            self.check_at = None;
        } else if self.can_update() && self.check_at.is_none() && !self.is_checking {
            self.schedule_check(Duration::ZERO, cx);
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if let Input::Pointer {
            button: Button::Left,
            spot: HitSpot::UpdateCard(spot),
            ..
        } = input
            && let Some(status) = cx.read::<UpdateStatus>(&())
            && let Some(msg) = card::press_msg(status, spot)
        {
            cx.send(msg);
        }
    }

    fn hit_test(&self, _: &AreaId, at: Point, _: Instant, views: &ViewReader) -> Option<HitInfo> {
        let status = views.read::<UpdateStatus>(&())?;

        Some(card::hit_info(status, at, views))
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        _: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        if let Some(status) = views.read::<UpdateStatus>(&()) {
            card::paint(status, rect, (style, views), out);
        }
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.midnight.is_some_and(|at| at <= cx.now) {
            self.midnight = None;
            if let Some(state) = self.state.get_mut(&(), cx)
                && let LastCheck::Done(time) = &mut state.last_check
            {
                time.is_today = false;
            }
        }
        if self.check_at.is_some_and(|at| at <= cx.now) {
            self.check(false, cx);
        }
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        let deadlines = [
            (self.check_at, CHECK_DEADLINE),
            (self.midnight, MIDNIGHT_DEADLINE),
        ];
        let nearest = (deadlines.into_iter())
            .filter_map(|(at, name)| Some((at?, name)))
            .min();

        nearest.map(|(at, name)| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name,
        })
    }

    /// Всё узнаётся заново, как при открытии окна. Загрузка отменена исполнителем, а установка
    /// дойдёт до конца: её итог придёт сообщением.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Updates {
            is_started: self.is_started,
            is_focused: self.is_focused,
            ..Updates::default()
        };
        if self.is_started {
            self.prepare(cx);
        }
    }
}
