//! Плашка обновления в углу окна: что она говорит о каждом состоянии, где стоит и что делает
//! нажатие.

use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{
            Painter, UpdateButton, UpdateCard, UpdateCardLayout, UpdateCardSpot, UpdateTone,
            VISIBLE_CHANGES,
        },
    },
    text::{Phrase, UiText, t},
};

use super::{
    msg::UpdatesMsg,
    view::{RestartWarning, UPDATE_CARD, UpdateStatusView, megabytes},
};
use crate::{
    exec::{
        ViewReader,
        input::{CursorIcon, HitInfo, HitSpot},
        view::{Point, Rect, RunningVersion, Window},
    },
    status::view::STATUS_AREA,
    widget::with_measuring_pen,
};

/// Тексты плашки: сама она ссылается на них.
#[derive(Default)]
struct CardTexts {
    title: String,
    note: String,
    link: String,
}

fn restart_note(warning: RestartWarning) -> &'static str {
    t(match warning {
        RestartWarning::Nothing => UiText::RestartKeepsTabs,
        RestartWarning::Tabs => UiText::RestartLosesTabs,
        RestartWarning::Chat => UiText::RestartStopsClaude,
    })
}

fn texts(status: &UpdateStatusView, running_version: &str) -> CardTexts {
    match status {
        UpdateStatusView::Available {
            number,
            changes,
            change_count,
        } => {
            let hidden_count = change_count.saturating_sub(changes.len().min(VISIBLE_CHANGES));

            CardTexts {
                title: Phrase::VersionIsOut(number).to_string(),
                note: Phrase::YouHaveVersion(&running_version).to_string(),
                link: match hidden_count {
                    0 => t(UiText::WhatsNew).into(),
                    _ => Phrase::More(hidden_count).to_string(),
                },
            }
        }
        UpdateStatusView::Downloading {
            number,
            downloaded_size,
            size,
        } => CardTexts {
            title: Phrase::DownloadOf(number).to_string(),
            note: Phrase::MegabytesOf {
                done: megabytes(*downloaded_size),
                total: megabytes(*size),
            }
            .to_string(),
            ..CardTexts::default()
        },
        UpdateStatusView::Installing(number) => CardTexts {
            title: Phrase::InstallationOf(number).to_string(),
            note: t(UiText::UnpackingVersion).into(),
            ..CardTexts::default()
        },
        UpdateStatusView::Ready { number, warning } => CardTexts {
            title: Phrase::VersionInstalled(number).to_string(),
            note: restart_note(*warning).into(),
            ..CardTexts::default()
        },
        UpdateStatusView::UpdateFailed(reason) => CardTexts {
            title: t(UiText::UpdateFailed).into(),
            note: Phrase::OldVersionWorks {
                reason: &Phrase::Capitalized(reason),
                version: &running_version,
            }
            .to_string(),
            ..CardTexts::default()
        },
        UpdateStatusView::NotConfigured
        | UpdateStatusView::FromSources
        | UpdateStatusView::NotChecked
        | UpdateStatusView::Checking
        | UpdateStatusView::Latest(_)
        | UpdateStatusView::CheckFailed(_) => CardTexts::default(),
    }
}

/// Составляет плашку состояния `status` и отдаёт её в `use_card`.
fn with_card<R>(
    status: &UpdateStatusView,
    views: &ViewReader,
    use_card: impl FnOnce(&UpdateCard) -> R,
) -> R {
    let running_version = views.read::<RunningVersion>(&());
    let running = running_version.map_or("", |running_version| running_version.number.as_str());
    let texts = texts(status, running);
    let mut card = UpdateCard {
        tone: UpdateTone::News,
        title: &texts.title,
        note: &texts.note,
        changes: &[],
        progress: None,
        link: None,
        has_close: true,
        buttons: Vec::new(),
    };
    let later_button = UpdateButton::secondary(t(UiText::Later));
    let cancel = UpdateButton::secondary(t(UiText::CancelDownload));
    match status {
        UpdateStatusView::Available { changes, .. } => {
            card.changes = changes;
            card.link = Some(&texts.link);
            card.buttons = vec![later_button, UpdateButton::primary(t(UiText::Update))];
        }
        UpdateStatusView::Downloading {
            downloaded_size,
            size,
            ..
        } => {
            card.has_close = false;
            card.progress = Some(*downloaded_size as f32 / (*size).max(1) as f32);
            card.buttons = vec![cancel];
        }
        UpdateStatusView::Installing(_) => {
            card.has_close = false;
            card.progress = Some(1.0);
            card.buttons = vec![UpdateButton {
                disabled: true,
                ..cancel
            }];
        }
        UpdateStatusView::Ready { .. } => {
            card.tone = UpdateTone::Done;
            card.buttons = vec![later_button, UpdateButton::primary(t(UiText::Restart))];
        }
        UpdateStatusView::UpdateFailed(_) => {
            card.tone = UpdateTone::Failure;
            card.buttons = vec![UpdateButton::primary(t(UiText::Repeat))];
        }
        UpdateStatusView::NotConfigured
        | UpdateStatusView::FromSources
        | UpdateStatusView::NotChecked
        | UpdateStatusView::Checking
        | UpdateStatusView::Latest(_)
        | UpdateStatusView::CheckFailed(_) => {}
    }

    use_card(&card)
}

/// Место плашки над строкой статуса у правого края окна.
pub(super) fn place(status: &UpdateStatusView, views: &ViewReader) -> Rect {
    let Some(window) = views.read::<Window>(&()) else {
        return Rect::default();
    };
    let status_top = (views.place(&STATUS_AREA)).map_or(window.height, |(_, place)| place.rect.y);
    let corner = (window.width as f32, status_top as f32);

    with_measuring_pen(views.style(), views.fonts(), |painter| {
        with_card(status, views, |card| {
            UpdateCardLayout::new(painter, card)
                .place(painter, corner)
                .into()
        })
    })
}

/// Что под точкой `at` окна.
pub(super) fn hit_info(status: &UpdateStatusView, at: Point, views: &ViewReader) -> HitInfo {
    let spot = views.place(&UPDATE_CARD).and_then(|(_, place)| {
        let at = (at.x - place.rect.x, at.y - place.rect.y);

        with_measuring_pen(views.style(), views.fonts(), |painter| {
            with_card(status, views, |card| {
                UpdateCardLayout::new(painter, card).under(card, at)
            })
        })
    });
    let cursor_icon = match spot {
        Some(_) => CursorIcon::Pointer,
        None => CursorIcon::Default,
    };
    let hit_info = HitInfo {
        spot: spot.map_or(HitSpot::Unnamed, HitSpot::UpdateCard),
        cursor_icon,
        ..HitInfo::default()
    };

    hit_info.with_wheel_to_text()
}

/// Что просит нажатие в месте `spot` плашки.
pub(super) fn press_msg(status: &UpdateStatusView, spot: UpdateCardSpot) -> Option<UpdatesMsg> {
    Some(match (status, spot) {
        (_, UpdateCardSpot::Close) => UpdatesMsg::Postpone,
        (_, UpdateCardSpot::Link) => UpdatesMsg::OpenNews,
        (UpdateStatusView::Available { .. }, UpdateCardSpot::Button(1)) => UpdatesMsg::Update,
        (UpdateStatusView::Ready { .. }, UpdateCardSpot::Button(1)) => UpdatesMsg::Restart,
        (
            UpdateStatusView::Available { .. } | UpdateStatusView::Ready { .. },
            UpdateCardSpot::Button(_),
        ) => UpdatesMsg::Postpone,
        (UpdateStatusView::Downloading { .. }, UpdateCardSpot::Button(_)) => UpdatesMsg::Cancel,
        (UpdateStatusView::UpdateFailed(_), UpdateCardSpot::Button(_)) => UpdatesMsg::Update,
        _ => return None,
    })
}

pub(super) fn paint(
    status: &UpdateStatusView,
    rect: Rect,
    (style, views): (&UiStyle, &ViewReader),
    out: &mut DrawList,
) {
    let fonts = views.fonts();
    let painter = &mut Painter { out, style, fonts };
    let area = rect.area();
    let hovered = match views.hovered_spot(&UPDATE_CARD) {
        Some(HitSpot::UpdateCard(spot)) => Some(spot),
        _ => None,
    };
    with_card(status, views, |card| {
        let layout = UpdateCardLayout::new(painter, card);
        layout.paint(painter, card, (area.left, area.top), hovered);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_its_title_and_note() {
        let number = || "1.0.1".to_owned();
        let of = |status| {
            let CardTexts { title, note, link } = texts(&status, "1.0.0");

            [title, note, link]
        };
        let available = |change_count| UpdateStatusView::Available {
            number: number(),
            changes: vec![String::new(); 5],
            change_count,
        };
        assert_eq!(
            of(available(7)),
            ["Вышла версия 1.0.1", "У вас 1.0.0", "Ещё 4"]
        );
        assert_eq!(
            of(available(3)),
            ["Вышла версия 1.0.1", "У вас 1.0.0", "Что нового"]
        );
        let downloading = UpdateStatusView::Downloading {
            number: number(),
            downloaded_size: 3 << 20,
            size: (15 << 20) + 1,
        };
        assert_eq!(of(downloading), ["Загрузка 1.0.1", "3 из 16 МБ", ""]);
        assert_eq!(
            of(UpdateStatusView::Installing(number())),
            ["Установка 1.0.1", "Распаковка и проверка", ""]
        );
        let ready = UpdateStatusView::Ready {
            number: number(),
            warning: RestartWarning::Tabs,
        };
        let warning = t(UiText::RestartLosesTabs);
        assert_eq!(of(ready), ["Версия 1.0.1 установлена", warning, ""]);
        let [title, note, link] = of(UpdateStatusView::UpdateFailed("нет места".into()));
        assert_eq!(title, "Не удалось обновить");
        assert!(note.starts_with("Нет места") && note.contains("1.0.0"));
        assert_eq!(link, "");
    }
}
