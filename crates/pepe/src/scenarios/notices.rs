//! Сообщения с действиями и подробностями: где и сколько стоят, что делают их кнопки и когда они
//! пропадают сами.

use pepe_ui::{
    draw::parts::Tone,
    text::{UiText, t},
};

use super::{
    harness::*,
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    exec::{
        ComponentId,
        input::{TOOLTIP_DELAY, TooltipText},
        view::{AreaId, AreaKey, Tooltip},
    },
    session::msg::SessionMsg,
    status::{
        msg::{Detail, Notice, NoticeAction, Origin, StatusMsg},
        view::{NOTICE_LIFETIME, STATUS_AREA, TOASTS_AREA},
    },
};

const OUTPUT: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Output,
};

/// Дело проверочного компонента.
fn origin(deed: UiText) -> Origin {
    Origin::new(ComponentId::ObserverProbe, deed)
}

/// Отказ с выводом программы.
fn failure(deed: UiText, text: UiText) -> Notice {
    Notice {
        detail: Some(Detail::Output {
            button: UiText::GitOutputButton,
            text: "fatal: первая\nвторая".into(),
        }),
        ..Notice::new(origin(deed), Tone::Error, text)
    }
}

/// Тот же отказ, с которым что-то можно сделать.
fn offer(deed: UiText, text: UiText) -> Notice {
    Notice {
        actions: vec![
            NoticeAction::new(UiText::MergeAndPush),
            NoticeAction::new(UiText::ShowServerCommits).keeping_notice(),
        ],
        ..failure(deed, text)
    }
}

fn notify(h: &mut Harness, notice: Notice) {
    h.exec.send(StatusMsg::Notify(notice));
}

fn toast_texts(h: &Harness) -> Vec<String> {
    match h.is_visible(&TOASTS_AREA) {
        true => h.rows(&TOASTS_AREA).into_iter().map(|(_, it)| it).collect(),
        false => Vec::new(),
    }
}

fn has_toast(h: &Harness, title: UiText) -> bool {
    toast_texts(h).iter().any(|text| text == t(title))
}

/// С действиями - уведомление, без них - строка, даже если есть подробности. Уведомление стоит, пока
/// его не закроют.
#[test]
fn only_a_notice_with_actions_becomes_a_toast() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        notify(h, failure(UiText::WorkFetching, UiText::FetchFailed));
        assert_eq!(h.notice(), Some((t(UiText::FetchFailed), Tone::Error)));
        assert!(!h.is_visible(&TOASTS_AREA));

        notify(h, offer(UiText::WorkPushing, UiText::PushFailed));
        assert_eq!(h.notice(), Some((t(UiText::FetchFailed), Tone::Error)));
        h.key("Down");
        h.advance_and_wake(NOTICE_LIFETIME * 3);
        assert_eq!(h.notice(), None);
        assert!(has_toast(h, UiText::PushFailed));
        assert!(
            !toast_texts(h).iter().any(|text| text.contains("fatal")),
            "сырой текст - только в подробностях"
        );
    });
}

/// Новое сообщение о том же деле заменяет прежнее, где бы оно ни стояло, а о другом - встаёт рядом.
#[test]
fn notice_replaces_the_former_about_the_same_deed() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        notify(h, offer(UiText::WorkPushing, UiText::PushFailed));
        notify(h, offer(UiText::WorkMerging, UiText::MergeFailed));
        notify(h, offer(UiText::WorkPushing, UiText::BranchUpdateFailed));
        assert!(!has_toast(h, UiText::PushFailed));
        assert!(has_toast(h, UiText::MergeFailed) && has_toast(h, UiText::BranchUpdateFailed));

        notify(h, failure(UiText::WorkMerging, UiText::MergeFailed));
        assert!(!has_toast(h, UiText::MergeFailed), "теперь в строке");
        assert_eq!(h.notice(), Some((t(UiText::MergeFailed), Tone::Error)));

        // Одно дело с разными файлами - разные сообщения.
        let about = |path: &str| Notice {
            origin: origin(UiText::WorkFormatting).about(path),
            ..offer(UiText::WorkFormatting, UiText::NotFormatted)
        };
        notify(h, about("a.txt"));
        notify(h, about("b.txt"));
        let titles = toast_texts(h);
        let titles = titles.iter().filter(|it| *it == t(UiText::NotFormatted));
        assert_eq!(titles.count(), 2);
    });
}

/// Начавшаяся работа убирает сообщения о своём деле, а о чужих - нет. Отозванное пропадает само.
#[test]
fn started_work_withdraws_its_notice() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        notify(h, offer(UiText::WorkPushing, UiText::PushFailed));
        notify(h, offer(UiText::WorkMerging, UiText::MergeFailed));
        h.exec
            .send(ObserverProbeMsg::StartWork(UiText::WorkPushing, "отправка"));
        assert!(!has_toast(h, UiText::PushFailed) && has_toast(h, UiText::MergeFailed));
        h.exec
            .send(StatusMsg::Withdraw(origin(UiText::WorkMerging)));
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// Выбранное действие возвращается тому, чьё уведомление. Решённое закрывается, а показывающее -
/// нет, как и подробности.
#[test]
fn chosen_action_returns_to_its_component() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        notify(h, offer(UiText::WorkPushing, UiText::PushFailed));
        h.click_label(&TOASTS_AREA, t(UiText::ShowServerCommits));
        assert!(has_toast(h, UiText::PushFailed));
        h.click_label(&TOASTS_AREA, t(UiText::GitOutputButton));
        assert!(has_toast(h, UiText::PushFailed));
        let rows: Vec<String> = h.rows(&OUTPUT).into_iter().map(|(_, it)| it).collect();
        assert!(rows.contains(&t(UiText::PushFailed).to_owned()));
        assert!(rows.contains(&"вторая".to_owned()));
        h.key("Esc");
        assert!(!h.is_visible(&OUTPUT));
        h.click_label(&TOASTS_AREA, t(UiText::MergeAndPush));
        assert!(!h.is_visible(&TOASTS_AREA));
        let chosen = [(UiText::WorkPushing, 1), (UiText::WorkPushing, 0)];
        assert_eq!(h.see::<ObserverLog>(&()).unwrap().chosen_actions, chosen);
    });
}

/// Подробности ошибки открывает нажатие на сообщение, а когда его уже нет - команда.
#[test]
fn details_outlive_the_message() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Alt+E");
        assert_eq!(h.notice(), Some((t(UiText::NoErrorDetails), Tone::Plain)));

        notify(h, failure(UiText::WorkFetching, UiText::FetchFailed));
        let point = h.label(&STATUS_AREA, t(UiText::FetchFailed));
        h.exec.move_pointer(point);
        h.advance_and_wake(TOOLTIP_DELAY);
        let tooltip = h.see::<Tooltip>(&()).cloned().flatten().unwrap();
        let label = t(UiText::GitOutputButton).into();
        assert_eq!(
            tooltip.text,
            TooltipText::Text(label),
            "что откроет нажатие"
        );
        h.click_label(&STATUS_AREA, t(UiText::FetchFailed));
        assert!(h.is_visible(&OUTPUT));
        h.key("Esc");
        assert!(!h.is_visible(&OUTPUT));
        h.key("Down");
        assert_eq!(h.notice(), None);
        h.key("Ctrl+Alt+E");
        assert!(h.is_visible(&OUTPUT));
    });
}

/// В другом проекте прежним сообщениям делать нечего: их действия достались бы ему.
#[test]
fn another_project_starts_without_messages() {
    in_both_orders(&[("a.txt", "раз\n"), ("other/b.txt", "два\n")], |h| {
        notify(h, offer(UiText::WorkPushing, UiText::PushFailed));
        notify(h, failure(UiText::WorkFetching, UiText::FetchFailed));
        h.key("Ctrl+Alt+E");
        assert!(h.is_visible(&OUTPUT));
        h.exec.send(SessionMsg::Open(h.path("other")));
        h.settle();
        assert!(!h.is_visible(&TOASTS_AREA) && !h.is_visible(&OUTPUT));
        assert_eq!(h.notice(), None);
        h.key("Ctrl+Alt+E");
        assert_eq!(h.notice(), Some((t(UiText::NoErrorDetails), Tone::Plain)));
    });
}
