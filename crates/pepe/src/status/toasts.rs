//! Уведомления в углу окна: сообщения, с которыми можно что-то сделать. Уведомление стоит, пока его
//! не закроют, не выберут действие или не начнут то же дело заново.

use pepe_ui::{
    draw::{
        DrawList, Icon, UiStyle,
        parts::{Painter, Toast, ToastButton, ToastSpot, ToastsLayout},
    },
    text::{Wording, t},
};

use super::{
    Status,
    msg::{Notice, Origin, StatusEvent},
    view::{STATUS_AREA, TOASTS_AREA},
};
use crate::{
    config::view::Style,
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, CursorIcon, HitInfo, HitSpot, Input},
        view::{Area, AreaKind, AreaView, Place, PlaceView, Point, Rect},
    },
    updates::view::UPDATE_CARD,
    widget::{corner_above, with_measuring_pen},
};

/// Стопка уведомлений, новое - внизу. Есть, только пока в ней что-то стоит.
pub(super) struct Toasts(Vec<Notice>);

/// Слова уведомления: заголовок, пояснение и кнопки.
struct ToastWords {
    title: String,
    note: String,
    buttons: Vec<ToastButton>,
}

impl ToastWords {
    /// Причина становится пояснением, а подробности - последней кнопкой.
    fn of(notice: &Notice) -> Self {
        let (title, reason) = notice.text.split_reason();
        let actions = notice.actions.iter().map(|action| ToastButton {
            label: action.label.to_string(),
            icon: None,
        });
        let detail = notice.detail.as_ref().map(|detail| ToastButton {
            label: t(detail.button()).to_owned(),
            icon: Some(Icon::Terminal),
        });

        ToastWords {
            title: title.to_string(),
            note: reason.map_or_else(String::new, Wording::to_string),
            buttons: actions.chain(detail).collect(),
        }
    }
}

impl Toasts {
    fn with<R>(&self, callback: impl FnOnce(&[Toast]) -> R) -> R {
        let words: Vec<ToastWords> = self.0.iter().map(ToastWords::of).collect();
        let toasts = (self.0.iter().zip(&words)).map(|(notice, words)| Toast {
            tone: notice.tone,
            title: &words.title,
            note: &words.note,
            buttons: &words.buttons,
        });
        let toasts: Vec<Toast> = toasts.collect();

        callback(&toasts)
    }

    fn layout(&self, painter: &Painter, corner: (f32, f32)) -> ToastsLayout {
        self.with(|toasts| ToastsLayout::new(painter, toasts, corner))
    }
}

/// Угол над строкой состояния, а если в нём уже что-то стоит - над ним.
fn corner(views: &mut TrackingReader) -> (f32, f32) {
    corner_above(
        views,
        &[
            &crate::formatting::view::FORMAT_TOAST,
            &crate::vcs::view::TOASTS_AREA,
            &UPDATE_CARD,
            &STATUS_AREA,
        ],
    )
}

impl ComputeView<Area> for Toasts {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Card)
    }
}

impl ComputeView<Place> for Toasts {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Style>(&());
        let corner = corner(views);
        let rect = with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.layout(painter, corner).place(painter, corner)
        });

        Rect::from(rect).into()
    }
}

impl Status {
    pub(super) fn add_toast(&mut self, notice: Notice, cx: &mut Cx<Self>) {
        match self.toasts.get_mut(&(), cx) {
            Some(toasts) => toasts.0.push(notice),
            None => _ = self.toasts.insert((), Toasts(vec![notice]), cx),
        }
    }

    /// Убирает уведомления о делах, которые подходят под `is_dropped`.
    pub(super) fn drop_toasts(&mut self, is_dropped: impl Fn(&Origin) -> bool, cx: &mut Cx<Self>) {
        let Some(toasts) = self.toasts.get(&()) else {
            return;
        };
        let is_kept = |notice: &&Notice| !is_dropped(&notice.origin);
        let kept: Vec<Notice> = toasts.0.iter().filter(is_kept).cloned().collect();
        if kept.is_empty() {
            self.toasts.remove(&(), cx);
        } else if kept.len() < toasts.0.len() {
            self.toasts.insert((), Toasts(kept), cx);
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
        let notice = self.toasts.get(&()).and_then(|toasts| toasts.0.get(index));
        let Some(notice) = notice.cloned() else {
            return;
        };
        let is_this = |origin: &Origin| *origin == notice.origin;
        let ToastSpot::Button(button) = spot else {
            return self.drop_toasts(is_this, cx);
        };
        let Some(action) = notice.actions.get(button) else {
            if let Some(detail) = notice.detail {
                self.show_detail(notice.text, detail, cx);
            }

            return;
        };
        if !action.keeps_notice {
            self.drop_toasts(is_this, cx);
        }
        cx.emit(StatusEvent::ActionChosen {
            origin: notice.origin,
            action: button,
        });
    }

    pub(super) fn toast_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let toasts = self.toasts.get(&())?;
        let rect = views.place(&TOASTS_AREA)?.1.rect;
        let at = (at.x - rect.x, at.y - rect.y);
        let (index, spot) = with_measuring_pen(views.style(), views.fonts(), |painter| {
            toasts
                .layout(painter, corner(&mut views.as_tracking()))
                .under(at)
        })?;

        Some(spot.map_or_else(HitInfo::default, |spot| HitInfo {
            spot: HitSpot::Toast(index, spot),
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        }))
    }

    pub(super) fn toast_paint(
        &self,
        rect: Rect,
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
        toasts.with(|toasts| {
            let layout = ToastsLayout::new(painter, toasts, corner(&mut views.as_tracking()));
            layout.paint(painter, toasts, (area.left, area.top), hovered);
        });
    }
}
