//! Уведомления git в правом нижнем углу: отказ сервера, остановленное слияние, ссылка на новый
//! запрос на слияние. Уведомление стоит, пока его не закроют или не начнут то же дело заново.

use std::{fmt, time::Instant};

use pepe_lib::vcs::repository::Operation;
use pepe_ui::{
    draw::{
        DrawList, Icon, UiStyle,
        parts::{Painter, Toast, ToastButton, ToastSpot, ToastTone, ToastsLayout},
    },
    text::{Phrase, UiText, shown, t},
};

use super::{
    Vcs,
    msg::{OutputState, VcsMsg},
    view::TOASTS_AREA,
    view::abort_label,
};
use crate::{
    config::view::Style,
    diffs::msg::DiffsMsg,
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, CursorIcon, HitInfo, HitSpot, Input},
        view::{Area, AreaKind, AreaView, Place, PlaceView, Point, Rect, Window},
        work::{Query, WorkQueue},
    },
    status::view::STATUS_AREA,
    updates::view::UPDATE_CARD,
    widget::with_measuring_pen,
};

/// Больше стольких уведомлений разом не бывает: новое вытесняет самое старое.
const MAX_TOASTS: usize = 3;

/// О каком деле уведомление: новое о том же деле заменяет прежнее.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToastTopic {
    Push,
    Update,
    Merge,
    Branch,
    Request,
    /// Новые коммиты открытого запроса.
    NewCommits,
}

/// Заголовок. Хранится не текстом, чтобы сменить язык вместе с интерфейсом.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ToastTitle {
    Key(UiText),
    Pushed { branch: String, count: usize },
    MergeStopped(usize),
    PickStopped(usize),
    RevertStopped(usize),
    NewCommits { number: u64, count: usize },
}

impl fmt::Display for ToastTitle {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ToastTitle::Key(key) => f.write_str(t(*key)),
            ToastTitle::Pushed { branch, count } => Phrase::Pushed {
                branch: shown(branch),
                count: *count,
            }
            .fmt(f),
            ToastTitle::MergeStopped(count) => Phrase::MergeStopped(*count).fmt(f),
            ToastTitle::PickStopped(count) => Phrase::PickStopped(*count).fmt(f),
            ToastTitle::RevertStopped(count) => Phrase::RevertStopped(*count).fmt(f),
            ToastTitle::NewCommits { number, count } => Phrase::NewCommits {
                number: *number,
                count: *count,
            }
            .fmt(f),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ToastNote {
    Key(UiText),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ToastAction {
    /// Открыть страницу нового запроса на слияние.
    OpenLink(String),
    /// Показать вывод git целиком.
    ShowOutput {
        title: UiText,
        log: String,
    },
    /// Скопировать команду, которая устраняет причину.
    CopyCommand(String),
    /// Слить ветку с сервера с этим именем и отправить снова.
    MergeAndPush(String),
    ShowServerCommits(String),
    ResolveConflicts(Vec<String>),
    Abort(Operation),
    /// Показать новые коммиты открытого запроса.
    RefreshRequest,
}

impl ToastAction {
    fn label(&self) -> UiText {
        match self {
            ToastAction::OpenLink(_) => UiText::CreateRequest,
            ToastAction::ShowOutput { .. } => UiText::GitOutputButton,
            ToastAction::CopyCommand(_) => UiText::Copy,
            ToastAction::MergeAndPush(_) => UiText::MergeAndPush,
            ToastAction::ShowServerCommits(_) => UiText::ShowServerCommits,
            ToastAction::ResolveConflicts(_) => UiText::ResolveConflicts,
            ToastAction::Abort(operation) => abort_label(*operation),
            ToastAction::RefreshRequest => UiText::Update,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ToastState {
    pub(super) topic: ToastTopic,
    pub(super) icon: Icon,
    pub(super) tone: ToastTone,
    pub(super) title: ToastTitle,
    pub(super) note: ToastNote,
    pub(super) actions: Vec<ToastAction>,
}

impl ToastState {
    pub(super) fn done(topic: ToastTopic, title: ToastTitle) -> Self {
        ToastState {
            topic,
            icon: Icon::Check,
            tone: ToastTone::Success,
            title,
            note: ToastNote::Text(String::new()),
            actions: Vec::new(),
        }
    }

    pub(super) fn failure(topic: ToastTopic, title: UiText) -> Self {
        ToastState {
            icon: Icon::Error,
            tone: ToastTone::Error,
            ..Self::done(topic, ToastTitle::Key(title))
        }
    }
}

/// Стопка уведомлений, новое - внизу.
pub(super) struct Toasts(Vec<ToastState>);

impl Toasts {
    fn with<R>(&self, callback: impl FnOnce(&[Toast]) -> R) -> R {
        let texts: Vec<(String, &str, Vec<ToastButton>)> = (self.0.iter())
            .map(|toast| {
                let note = match &toast.note {
                    ToastNote::Key(key) => t(*key),
                    ToastNote::Text(text) => text,
                };
                let labels = toast.actions.iter().map(|it| ToastButton {
                    label: t(it.label()).to_owned(),
                    icon: None,
                });

                (toast.title.to_string(), note, labels.collect())
            })
            .collect();
        let toasts: Vec<Toast> = (self.0.iter().zip(&texts))
            .map(|(toast, (title, note, buttons))| Toast {
                icon: toast.icon,
                tone: toast.tone,
                title,
                note,
                buttons,
            })
            .collect();

        callback(&toasts)
    }

    fn layout(&self, painter: &Painter) -> ToastsLayout {
        self.with(|toasts| ToastsLayout::new(painter, toasts))
    }
}

impl ComputeView<Area> for Toasts {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Card)
    }
}

impl ComputeView<Place> for Toasts {
    /// Над строкой статуса, а если открыта плашка обновления - над ней.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Style>(&());
        let Some(window) = views.read::<Window>(&()).copied() else {
            return PlaceView::default();
        };
        let status_top =
            (views.place(&STATUS_AREA)).map_or(window.height, |(_, place)| place.rect.y);
        let card_top = views
            .place(&UPDATE_CARD)
            .filter(|(_, place)| !place.rect.is_empty())
            .map(|(_, place)| place.rect.y);
        let corner = (window.width as f32, card_top.unwrap_or(status_top) as f32);
        let rect = with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.layout(painter).place(painter, corner)
        });

        Rect::from(rect).into()
    }
}

impl Vcs {
    /// Показывает уведомление взамен прежнего о том же деле.
    pub(super) fn show_toast(&mut self, toast: ToastState, cx: &mut Cx<Self>) {
        self.close_toasts(toast.topic, cx);
        if self.toasts.get(&()).is_none() {
            self.toasts.insert((), Toasts(Vec::new()), cx);
        }
        if let Some(toasts) = self.toasts.get_mut(&(), cx) {
            toasts.0.push(toast);
            let excess_count = toasts.0.len().saturating_sub(MAX_TOASTS);
            toasts.0.drain(..excess_count);
        }
    }

    pub(super) fn close_toasts(&mut self, topic: ToastTopic, cx: &mut Cx<Self>) {
        self.retain_toasts(|toast| toast.topic != topic, cx);
    }

    fn retain_toasts(&mut self, mut is_kept: impl FnMut(&ToastState) -> bool, cx: &mut Cx<Self>) {
        let Some(toasts) = self.toasts.get(&()) else {
            return;
        };
        let kept_toasts: Vec<ToastState> = (toasts.0.iter())
            .filter(|toast| is_kept(toast))
            .cloned()
            .collect();
        match kept_toasts.len() {
            0 => _ = self.toasts.remove(&(), cx),
            count if count == toasts.0.len() => {}
            _ => _ = self.toasts.insert((), Toasts(kept_toasts), cx),
        }
    }

    pub(super) fn toast_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let Input::Pointer {
            button: Button::Left,
            spot: HitSpot::Toast(index, spot),
            ..
        } = input
        else {
            return;
        };
        let toast = self.toasts.get(&()).and_then(|toasts| toasts.0.get(index));
        let Some(toast) = toast.cloned() else {
            return;
        };
        let action = match spot {
            ToastSpot::Close => None,
            ToastSpot::Button(button) => toast.actions.get(button).cloned(),
        };
        // Вывод и список коммитов только показывают, а команду ещё исполнят: решение остаётся за
        // уведомлением.
        let stays_open = matches!(
            action,
            Some(
                ToastAction::ShowOutput { .. }
                    | ToastAction::ShowServerCommits(_)
                    | ToastAction::CopyCommand(_)
            )
        );
        if !stays_open {
            self.close_toasts(toast.topic, cx);
        }
        match action {
            None => {}
            Some(ToastAction::OpenLink(address)) => {
                let query =
                    Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
                cx.query(query, VcsMsg::LinkOpened);
            }
            Some(ToastAction::ShowOutput { title, log }) => {
                self.show_output(OutputState::of_git(title, &log), cx);
            }
            Some(ToastAction::CopyCommand(command)) => cx.copy(command),
            Some(ToastAction::MergeAndPush(remote)) => self.start_server_merge(remote, true, cx),
            Some(ToastAction::ShowServerCommits(remote)) => self.ask_server_commits(remote, cx),
            Some(ToastAction::ResolveConflicts(files)) => {
                cx.send(DiffsMsg::Merge(files.into_iter().next()))
            }
            Some(ToastAction::Abort(_)) => self.ask_abort(cx),
            Some(ToastAction::RefreshRequest) => self.ask_refresh(cx),
        }
    }

    pub(super) fn toast_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let toasts = self.toasts.get(&())?;
        let rect = views.place(&TOASTS_AREA)?.1.rect;
        let at = (at.x - rect.x, at.y - rect.y);
        let (index, spot) = with_measuring_pen(views.style(), views.fonts(), |painter| {
            toasts.layout(painter).under(at)
        })?;

        Some(match spot {
            Some(spot) => HitInfo {
                spot: HitSpot::Toast(index, spot),
                cursor_icon: CursorIcon::Pointer,
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        })
    }

    pub(super) fn toast_paint(
        &self,
        rect: Rect,
        _: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(toasts) = self.toasts.get(&()) else {
            return;
        };
        let hovered = match views.hovered_spot(&TOASTS_AREA) {
            Some(HitSpot::Toast(index, spot)) => Some((index, spot)),
            _ => None,
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let area = rect.area();
        toasts.with(|views| {
            ToastsLayout::new(painter, views).paint(painter, views, (area.left, area.top), hovered);
        });
    }
}
