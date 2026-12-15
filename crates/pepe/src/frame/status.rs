//! Тексты строки статуса и шапки панели файлов для кадра.

use crate::paint::Tone;

/// Шапка панели файлов: надписи переключателя со счётчиками, включённый, есть ли кнопка
/// нового файла.
#[derive(Default)]
pub(crate) struct PanelHead {
    pub(crate) segments: Vec<(String, Option<usize>)>,
    pub(crate) on: usize,
    pub(crate) add: bool,
}

impl PanelHead {
    pub(crate) fn view(&self) -> crate::paint::Head<'_> {
        crate::paint::Head {
            segments: &self.segments,
            on: self.on,
            add: self.add,
        }
    }
}

/// Тексты строки статуса, из которых рисуется `paint::Status`.
#[derive(Default)]
pub(crate) struct StatusLine {
    pub(crate) path: String,
    pub(crate) text: String,
    pub(crate) notice: Option<(String, Tone)>,
    /// Сообщение нажимается: открывает журнал или раздел окружения.
    pub(crate) link: bool,
    /// Фоновая работа: подпись, проценты, кадр кольца.
    pub(crate) job: Option<(String, Option<u64>, usize)>,
    pub(crate) items: Vec<String>,
    /// Номер пункта с кодировкой: он нажимается.
    pub(crate) encoding: Option<usize>,
    pub(crate) served: bool,
    pub(crate) position: String,
}

/// Имя языкового сервера по команде запуска: имя файла последнего слова не ключа.
pub(crate) fn server_name(command: &[std::ffi::OsString]) -> Option<String> {
    let word = command
        .iter()
        .rev()
        .find(|word| !word.to_string_lossy().starts_with('-'))?;
    let name = std::path::Path::new(word).file_name()?;

    Some(name.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::busy::msg::{BackgroundWork, BusyMsg};
    use crate::chrome::notice::msg::NoticeMsg;

    /// Команда готового сервера модуля `module`.
    fn servers_command(h: &crate::app::harness::Harness, module: usize) -> pepe_lib::lsp::Program {
        let servers = h.view::<crate::lsp::language_servers::Servers>();

        servers.command(module).expect("сервер готов").clone()
    }

    #[test]
    fn status_tells_messages_by_their_tone_and_work_by_a_short_label() {
        use crate::app::harness::{Order, Scene, fake::Replies};
        use crate::lsp::language_servers::tests::servers;
        // Окружение проверено (ничего не стоит): работы в строке статуса нет.
        let ready = Replies::new().on("initialize", serde_json::json!({"capabilities": {}}));
        let scene = (Scene::new().project(&[("tone.php", "<?php\n")]))
            .settings("server.php = intelephense --stdio\ninlay_hints = off\n")
            .server("php", ready)
            .tools(&[])
            .open("tone.php");
        let mut h = scene.build(Order::Forward);
        let php = crate::lang::syntax::Language::Php.module();
        let command = servers_command(&h, php);
        h.with_app(|app| {
            app.send(NoticeMsg::Fail("не распаковано: нет места".into()));
            let line = app.status_line();
            assert_eq!(
                line.notice,
                Some(("не распаковано: нет места".into(), Tone::Error))
            );
            assert_eq!(line.job, None);
            app.send(NoticeMsg::Done("распаковано: a/".into()));
            assert_eq!(
                app.status_line().notice.map(|(_, tone)| tone),
                Some(Tone::Done)
            );
            app.send(NoticeMsg::Clear);
            app.parts.guard.failed("нет прав".into());
            assert_eq!(
                app.status_line().notice,
                Some(("нет прав".into(), Tone::Error))
            );
            let by = crate::app::tests::by(crate::app::Part::Servers);
            let indexing = |on| BusyMsg::Set {
                work: BackgroundWork::Indexing,
                on,
                by,
            };
            app.send(indexing(true));
            // Сервер сообщил долю индексации.
            let server = servers(app).service(&command).unwrap().server.id;
            for (kind, share) in [("begin", 0), ("report", 72)] {
                let value = serde_json::json!({"kind": kind, "title": "t", "percentage": share});
                let params = serde_json::json!({"token": 1, "value": value});
                let progress = serde_json::json!({"method": "$/progress", "params": params});
                app.server_replied(server, progress);
            }
            let (label, percent, _) = app.status_line().job.unwrap();
            assert_eq!((label.as_str(), percent), ("Индексация", Some(72)));
            let by = crate::app::tests::by(crate::app::Part::Disk);
            app.send(BusyMsg::Begin {
                work: BackgroundWork::Saving,
                by,
            });
            app.send(indexing(false));
            assert_eq!(
                app.status_line().job.map(|job| (job.0, job.1)),
                Some(("Запись".into(), None))
            );
        });
    }
}
