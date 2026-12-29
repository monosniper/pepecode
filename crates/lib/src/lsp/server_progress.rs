//! Учёт работ языкового сервера: какие метки он вправе показывать и что говорят его уведомления
//! `$/progress`.

use std::collections::HashSet;

use lsp_types::request::{Request, WorkDoneProgressCreate};
use serde_json::{Value, json};

use super::Progress;

/// Код отказа `RequestFailed` из протокола: запрос верен, но не выполнен.
const REQUEST_FAILED: i32 = -32803;

/// Метки работ одного сервера. По протоколу сервер сообщает о ходе только по метке, которую
/// передал ему редактор или завёл он сам запросом `window/workDoneProgress/create`. Редактор меток
/// не передаёт, поэтому ход по незаведённой метке не учитывается.
#[derive(Debug, Default)]
pub struct WorkTokens {
    /// Начала меток, в которых сервер получает отказ: это работы ради фоновых вопросов редактора.
    background_works: &'static [&'static str],
    /// Заведённые метки, работа по которым не закончена.
    created: HashSet<String>,
}

impl WorkTokens {
    pub fn new(background_works: &'static [&'static str]) -> Self {
        WorkTokens {
            background_works,
            created: HashSet::new(),
        }
    }

    /// Сообщение с ответом на запрос сервера `request`. Метку новой работы запоминает, а метке
    /// фоновой отказывает: после отказа сервер не вправе сообщать о её ходе.
    pub fn reply(&mut self, request: &Value) -> Value {
        let id = &request["id"];
        if request["method"] == WorkDoneProgressCreate::METHOD {
            let token = super::progress_token(request);
            let mut background_works = self.background_works.iter();
            if background_works.any(|start| token.starts_with(start)) {
                let error = json!({"code": REQUEST_FAILED, "message": "background work"});

                return json!({"jsonrpc": "2.0", "id": id, "error": error});
            }
            self.created.insert(token);
        }

        json!({"jsonrpc": "2.0", "id": id, "result": super::empty_reply(request)})
    }

    /// Учитывать ли уведомление `message`: `false` - это ход работы, метку которой не заводили.
    /// После конца работы её метка недействительна.
    pub fn accepts(&mut self, message: &Value) -> bool {
        let Some((kind, _)) = super::progress(message) else {
            return true;
        };
        let token = super::progress_token(message);
        match kind {
            Progress::End => self.created.remove(&token),
            Progress::Begin | Progress::Report => self.created.contains(&token),
        }
    }
}

/// Работы, о которых сервер сообщил в `$/progress`, например индексация проекта.
#[derive(Debug, Default)]
pub struct ServerProgress {
    /// Сколько работ сервер начал и не закончил.
    active_count: usize,
    /// Закончена ли первая работа сервера. Это быстрый просмотр классов, без которого ответы были
    /// бы неполными, поэтому вопросы ждут её конца. Следующие работы (полная индексация для поиска
    /// использований) идут минутами, и их вопросы не ждут.
    pub project_indexed: bool,
    /// Метка и доля сделанного у каждой идущей работы, которая её назвала; по порядку первых долей.
    shares: Vec<(String, u64)>,
}

/// Что уведомление сделало с работами сервера.
#[derive(Debug, PartialEq)]
pub enum ProgressUpdate {
    /// Работа началась или закончилась.
    Changed,
    /// У работы изменилась только доля сделанного.
    Report,
    /// Уведомление о другом.
    Other,
}

impl ServerProgress {
    /// Занят ли сервер работой.
    pub fn busy(&self) -> bool {
        self.active_count > 0
    }

    /// Доля сделанного у той идущей работы, которая назвала её раньше других. Доли разных работ не
    /// смешиваются: новая работа не сдвигает показанную назад.
    pub fn share(&self) -> Option<u64> {
        self.shares.first().map(|(_, share)| *share)
    }

    /// Запоминает, что работа с меткой `token` сделана на `percent` процентов; `kind` - вид
    /// уведомления. Доля работы не убывает. Законченную работу забывает.
    pub fn note_share(&mut self, kind: Option<&Progress>, token: String, percent: Option<u64>) {
        match (kind, percent) {
            (Some(Progress::End), _) => {
                self.shares.retain(|(known_token, _)| *known_token != token);
            }
            (Some(_), Some(percent)) => {
                let percent = percent.min(100);
                let mut known = self.shares.iter_mut();
                match known.find(|(known_token, _)| *known_token == token) {
                    Some((_, share)) => *share = percent.max(*share),
                    None => self.shares.push((token, percent)),
                }
            }
            _ => {}
        }
        if self.active_count == 0 {
            self.shares.clear();
        }
    }

    /// Учитывает уведомление `progress` о ходе работы; `None` - уведомление о другом.
    pub fn note(&mut self, progress: Option<Progress>) -> ProgressUpdate {
        match progress {
            Some(Progress::Begin) => self.active_count += 1,
            Some(Progress::End) => {
                self.active_count = self.active_count.saturating_sub(1);
                self.project_indexed = true;
            }
            Some(Progress::Report) => return ProgressUpdate::Report,
            None => return ProgressUpdate::Other,
        }

        ProgressUpdate::Changed
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// Показана одна работа, и её доля не идёт назад: ни от начала другой, ни от её отчётов, ни от
    /// меньшего числа в собственном отчёте.
    #[test]
    fn share_is_of_the_earliest_work_and_never_goes_back() {
        let mut indexing = ServerProgress::default();
        let mut note = |kind, token: &str, percent| {
            indexing.note(Some(kind));
            indexing.note_share(Some(&kind), token.into(), percent);

            indexing.share()
        };
        assert_eq!(note(Progress::Begin, "без доли", None), None);
        assert_eq!(note(Progress::Begin, "a", Some(40)), Some(40));
        assert_eq!(note(Progress::Begin, "b", Some(0)), Some(40));
        assert_eq!(note(Progress::Report, "b", Some(90)), Some(40));
        assert_eq!(note(Progress::Report, "без доли", Some(5)), Some(40));
        assert_eq!(note(Progress::Report, "a", Some(30)), Some(40));
        assert_eq!(note(Progress::Report, "a", Some(140)), Some(100));
        assert_eq!(note(Progress::End, "a", None), Some(90));
        assert_eq!(note(Progress::End, "b", None), Some(5));
        assert_eq!(note(Progress::End, "без доли", None), None);
    }

    /// Ход учитывается от запроса метки до конца работы; фоновой работе отказано.
    #[test]
    fn progress_counts_only_for_a_token_the_server_created() {
        let mut tokens = WorkTokens::new(&["types/"]);
        let create = |token: Value| json!({"id": 7, "method": "window/workDoneProgress/create", "params": {"token": token}});
        let work = |token: Value, kind: &str| json!({"method": "$/progress", "params": {"token": token, "value": {"kind": kind, "title": "t"}}});
        assert!(!tokens.accepts(&work(json!("scan"), "begin")));
        for token in [json!("scan"), json!(3)] {
            let reply = tokens.reply(&create(token.clone()));
            assert_eq!(reply, json!({"jsonrpc": "2.0", "id": 7, "result": null}));
            for kind in ["begin", "report", "end"] {
                assert!(tokens.accepts(&work(token.clone(), kind)), "{kind}");
            }
            assert!(
                !tokens.accepts(&work(token, "begin")),
                "метка на одну работу"
            );
        }
        let refusal = tokens.reply(&create(json!("types/1")));
        assert_eq!(refusal["error"]["code"], json!(REQUEST_FAILED));
        assert!(refusal.get("result").is_none());
        assert!(!tokens.accepts(&work(json!("types/1"), "begin")));
        assert!(tokens.accepts(&json!({"method": "window/logMessage"})));
        let request =
            json!({"id": 8, "method": "workspace/configuration", "params": {"items": [{}, {}]}});
        assert_eq!(tokens.reply(&request)["result"], json!([null, null]));
    }

    #[test]
    fn first_finished_work_ends_the_scan_later_works_only_keep_busy() {
        let mut indexing = ServerProgress::default();
        let is_scanning = |indexing: &ServerProgress| indexing.busy() && !indexing.project_indexed;
        let note = |indexing: &mut ServerProgress, message: Value| {
            indexing.note(crate::lsp::progress(&message).map(|(kind, _)| kind))
        };
        let work = |kind: &str| json!({"method": "$/progress", "params": {"token": 1, "value": {"kind": kind, "title": "t"}}});
        assert_eq!(note(&mut indexing, work("begin")), ProgressUpdate::Changed);
        assert!(is_scanning(&indexing));
        assert_eq!(note(&mut indexing, work("report")), ProgressUpdate::Report);
        let log = json!({"method": "window/logMessage"});
        assert_eq!(note(&mut indexing, log), ProgressUpdate::Other);
        assert_eq!(note(&mut indexing, work("end")), ProgressUpdate::Changed);
        assert!(!indexing.busy() && indexing.project_indexed);
        // Работа после первого просмотра: сервер занят, но вопросы её не ждут.
        note(&mut indexing, work("begin"));
        assert!(indexing.busy() && !is_scanning(&indexing));
        note(&mut indexing, work("end"));
        note(&mut indexing, work("end"));
        assert!(!indexing.busy());
    }
}
