//! Раздел "Подключения": поле узла GitLab - строка `Prompt` по вопросу, набранное записывается
//! в настройки при любом закрытии строки; отчёт о подключениях - своим фоновым потоком.

use crate::app::ask::Ticket;
use crate::app::{Cx, Fx};
use crate::chrome::busy::msg::{BackgroundWork, BusyMsg};
use crate::chrome::setup::{Setup, msg::SetupMsg};
use crate::config::msg::ConfigMsg;
use crate::search::prompt::{
    Prompt,
    msg::{PromptAnswer, PromptKind, PromptMsg},
};

impl Setup {
    /// Поле узла GitLab с нынешним значением `text`: строка `Prompt` по вопросу вместо открытой.
    pub(crate) fn edit_gitlab(&mut self, text: String, fx: &mut Fx<Self>) {
        let (ticket, asker) = fx.ask::<Prompt>();
        self.editing.wait(ticket, text.clone());
        fx.to(PromptMsg::Ask {
            kind: PromptKind::Gitlab,
            text,
            select: None,
            replace: None,
            close_on_submit: true,
            asker,
        });
    }

    /// Набранное в поле узла GitLab записывается, как Enter (закрытие экрана, щелчок мимо поля).
    pub(crate) fn submit_gitlab(&mut self, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.editing.find(|_| true) {
            fx.to(PromptMsg::Submit(ticket));
        }
    }

    /// Ответ `Prompt` о поле узла GitLab: набор помнится; Enter (`Typed`) и закрытие строки
    /// любым путём (`Dismissed`) записывают набранное, отчёт о подключениях забыт - он о прежнем
    /// узле.
    pub(super) fn typed(&mut self, ticket: Ticket, answer: PromptAnswer, fx: &mut Fx<Self>) {
        let text = match answer {
            PromptAnswer::Typing { text, .. } => {
                if let Some((_, typed)) = (self.editing.iter_mut()).find(|(t, _)| **t == ticket) {
                    *typed = text;
                }
                return;
            }
            PromptAnswer::Typed { text, .. } => self.editing.take(ticket).map(|_| text),
            PromptAnswer::Dismissed => self.editing.take(ticket),
        };
        let Some(text) = text else {
            return;
        };
        let gitlab = text.trim().to_owned();
        fx.to(ConfigMsg::Store(vec![("gitlab".into(), Some(gitlab))]));
        self.dialog.report.clear();
        fx.redraw();
    }

    /// Отчёт о подключениях (git, GitHub, GitLab, ключи SSH) собирает фоновый поток: он
    /// спрашивает программы и серверы; уже идёт - ничего.
    pub(crate) fn connect(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        if self.connecting {
            return;
        }
        self.connecting = true;
        let (root, gitlab) = (cx.root.clone(), cx.settings.gitlab.clone());
        let by = fx.by();
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::Connecting,
            by,
        });
        let job = move || {
            let report = pepe_lib::vcs::connections::connectors(root.as_deref(), &gitlab);
            SetupMsg::Connections(report.lines().map(str::to_owned).collect())
        };
        fx.background("подключения", job, SetupMsg::Connections(Vec::new()));
    }

    /// Ответ потока отчёта о подключениях; после сброса - отброшен.
    pub(super) fn reported(&mut self, report: Vec<String>, fx: &mut Fx<Self>) {
        if !self.connecting {
            return log!("отчёт о подключениях после сброса отброшен");
        }
        self.connecting = false;
        let by = fx.by();
        fx.to(BusyMsg::End {
            work: BackgroundWork::Connecting,
            by,
        });
        self.dialog.report = report;
        fx.redraw();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chrome::{busy::Busy, setup::Setup};

    /// Поле узла GitLab открыто стрелкой вправо на его строке; закрытие экрана записывает
    /// набранное и закрывает строку ввода.
    #[test]
    fn closing_the_setup_stores_the_typed_gitlab() {
        let close = |h: &mut Harness| {
            h.key("Ctrl+Shift+Comma");
            h.lose(Part::Setup, "подключения");
            h.key("Right");
            h.key("Ctrl+Comma");
        };
        let scene = |s: Scene| s.settings("gitlab = git.example\n");
        let h = scenario!(Setup, scene: scene, steps: close);
        assert!(!h.view::<Setup>().setup_shown());
        assert!(h.view::<crate::search::prompt::Prompt>().line().is_none());
        let stored = h.view::<crate::config::Config>().pending().last().cloned();
        assert_eq!(stored, Some(("gitlab".into(), Some("git.example".into()))));
    }

    /// `Setup` упал на отчёте о подключениях: экран закрыт, знак работы погас.
    #[test]
    fn reset_after_panic_setup_on_connections_closes_the_screen_and_drops_the_work() {
        let fall = |h: &mut Harness| {
            h.key("Ctrl+Shift+Comma");
            h.panic_in(Part::Setup, Step::Msg("Connections"));
            h.lose(Part::Setup, "подключения");
        };
        let h = scenario!(Setup, scene: |s: Scene| s, steps: fall);
        assert!(!h.view::<Setup>().setup_shown());
        assert!(h.view::<Busy>().is_empty());
    }
}
