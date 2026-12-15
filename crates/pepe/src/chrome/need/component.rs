//! Обработка вопросов и проверки окружения `Need`: очередь вопросов, окошко, установка,
//! копии языков открытых текстов.

use std::{
    collections::{HashSet, VecDeque},
    ffi::OsStr,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_ui::keys::Act;

use super::msg::{Installed, NeedAnswer, NeedMsg, Purpose};
use super::{
    Ask, BACK, CLAUDE_SETUP, GO, Lack, Missing, Need, Verdict, Wait, answer_dropped,
    answer_installed, answer_present, lacking, lacking_grammar, question,
};
use crate::app::ask::{Asker, Pending, Ticket};
use crate::app::{Answer, Component, Cx, Fact, Fx, Layers, Part};
use crate::chrome::busy::msg::{BackgroundWork, BusyMsg};
use crate::chrome::notice::msg::NoticeMsg;
use crate::chrome::popup::{
    Popup,
    msg::{PopupAnswer, PopupMsg},
};
use crate::chrome::setup::settings_dialog::RowAction;
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::editor::scroll::WheelInput;
use crate::keymap::msg::Press;
use crate::lang::{parse::msg::ParseMsg, syntax::Language};
use crate::paint::{self, Focus};
use crate::platform::environment::{self, Kind, Requirement};
use crate::text::{Phrase, Text, t};
use pepe_lib::lsp::registry::{self, Install};

impl Need {
    /// Вопрос в очередь; ответ - по очереди.
    fn ask(&mut self, ask: Ask, asker: Option<Asker<Need>>, cx: &Cx, fx: &mut Fx<Self>) {
        self.pending.push_back(Wait { ask, asker });
        self.next(cx, fx);
    }

    /// Ждущие вопросы по порядку: отменённое - отказ, ничего не недостаёт - ответ сразу,
    /// недостаёт - окошко, одно за раз; без проверки окружения все ждут.
    fn next(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let mut waiting = VecDeque::new();
        while let Some(wait) = self.pending.pop_front() {
            match self.verdict(&wait.ask, cx) {
                Verdict::Wait => waiting.push_back(wait),
                Verdict::Present => answer_present(wait.asker, fx),
                Verdict::Lack(lack) if self.declined.contains(&lack) => {
                    answer_dropped(wait.asker, fx);
                }
                Verdict::Lack(lack) if self.asking.asks().next().is_none() => {
                    self.show(lack, wait, fx);
                }
                Verdict::Lack(_) => waiting.push_back(wait),
            }
        }
        self.pending = waiting;
    }

    fn verdict(&self, ask: &Ask, cx: &Cx) -> Verdict {
        if let Ask::Terminal(lack, _) = ask {
            return Verdict::Lack(*lack);
        }
        let Some(needs) = self.needs.as_deref() else {
            return Verdict::Wait;
        };
        let lack = match ask {
            Ask::Lacking { programs, purpose } => lacking(needs, programs, *purpose, cx),
            Ask::Server(language) => self.server(needs, *language, cx),
            Ask::Grammar(language) => lacking_grammar(needs, *language).map(|name| Lack {
                missing: Missing::Grammar(name),
                purpose: Purpose::Highlight(language.title()),
            }),
            Ask::Terminal(..) => None,
        };

        lack.map_or(Verdict::Present, Verdict::Lack)
    }

    /// Чего недостаёт языковому серверу языка `language`: системного пакета, разрешения ставить
    /// или инструментов установки.
    fn server(&self, needs: &[Requirement], language: Language, cx: &Cx) -> Option<Lack> {
        let module = language.module();
        let entry = registry::entry(module, &cx.settings.servers)
            .filter(|entry| entry.install != Install::Nothing)?;
        let missing = (needs.iter()).any(|need| {
            need.kind == Kind::Server
                && need.found.is_none()
                && need.name == entry.name
                && need.modules.contains(&module)
        });
        if !missing {
            return None;
        }
        let (name, purpose) = (
            registry::interned(&entry.name),
            Purpose::Server(language.title()),
        );
        if let Install::Package(package) = &entry.install {
            let program = entry.command.split_whitespace().next().unwrap_or_default();
            let missing = Missing::Package {
                program: registry::interned(program),
                package: registry::interned(package),
            };
            return Some(Lack { missing, purpose });
        }
        if !self.allowed.contains(name) {
            let missing = Missing::Server(name);
            return Some(Lack { missing, purpose });
        }
        let purpose = match entry.install {
            Install::Download { .. } => Purpose::Download,
            _ => purpose,
        };

        lacking(needs, entry.install.tools(), purpose, cx)
    }

    /// Установку сервера `name` разрешили раньше (обстановка сценария).
    #[cfg(test)]
    pub(crate) fn allow(&mut self, name: &'static str) {
        self.allowed.insert(name);
    }

    /// Окошко нехватки `lack` вопроса `wait`.
    fn show(&mut self, lack: Lack, wait: Wait, fx: &mut Fx<Self>) {
        let terminal = match &wait.ask {
            Ask::Terminal(_, command) => Some(command.as_str()),
            _ => None,
        };
        let question = Box::new(question(lack, terminal));
        let focus = Focus::Button(if terminal.is_some() { BACK } else { GO });
        let (ticket, asker) = fx.ask::<Popup>();
        self.asking.wait(ticket, (lack, wait));
        fx.to(PopupMsg::Ask {
            question,
            focus,
            asker,
        });
    }

    /// Ответ окошка: снятое другим - вопрос снова ждёт в начале очереди.
    fn answered(&mut self, ticket: Ticket, said: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let Some((lack, wait)) = self.asking.take(ticket) else {
            return;
        };
        let pressed = match said {
            Answer::Popup(said) => match *said {
                PopupAnswer::Pressed { button, .. } => Some(button),
                _ => None,
            },
            _ => None,
        };
        match pressed {
            Some(button) => self.pressed(ticket, lack, wait, button, cx, fx),
            None => self.pending.push_front(wait),
        }
    }

    /// Нажата кнопка `button` окошка `ticket`: отмена и окошко команды для терминала больше не
    /// спрашивают то же до перезапуска; следом спрашивается следующая нехватка.
    fn pressed(
        &mut self,
        ticket: Ticket,
        lack: Lack,
        wait: Wait,
        button: usize,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let terminal = matches!(wait.ask, Ask::Terminal(..));
        match (button, terminal, lack.missing) {
            (GO, false, Missing::Claude) => {
                if let Err(error) = crate::platform::open(OsStr::new(CLAUDE_SETUP)) {
                    fx.to(NoticeMsg::Fail(error));
                }
                answer_dropped(wait.asker, fx);
            }
            (GO, false, Missing::Server(name)) => {
                self.allowed.insert(name);
                self.pending.push_front(wait);
            }
            (GO, false, missing) => {
                let install = self.install;
                fx.to(BusyMsg::Begin {
                    work: BackgroundWork::Installing,
                    by: fx.by(),
                });
                let lost = Installed::Failed(t(Text::InstallerFailed).into());
                fx.background(
                    "установка",
                    move || NeedMsg::Installed {
                        ticket,
                        installed: install(missing),
                    },
                    NeedMsg::Installed {
                        ticket,
                        installed: lost,
                    },
                );
                self.installing.insert(ticket, (lack, wait));
            }
            _ => {
                self.declined.insert(lack);
                answer_dropped(wait.asker, fx);
            }
        }
        self.next(cx, fx);
    }

    /// Установка по окошку `ticket` кончилась: поставленное найдено до следующей проверки,
    /// окружение проверяется заново; без `pkexec` - команда для терминала в буфер обмена и
    /// окошко с ней.
    fn finished(&mut self, ticket: Ticket, installed: Installed, cx: &Cx, fx: &mut Fx<Self>) {
        let Some((lack, wait)) = self.installing.remove(&ticket) else {
            return;
        };
        fx.to(BusyMsg::End {
            work: BackgroundWork::Installing,
            by: fx.by(),
        });
        match installed {
            Installed::Done => {
                self.found(lack.missing);
                self.survey(cx, fx);
                if let Missing::Grammar(_) = lack.missing {
                    fx.to(ParseMsg::Restart);
                }
                answer_installed(wait.asker, fx);
            }
            Installed::Failed(error) => {
                let failed = Phrase::NotInstalledBecause(&error).to_string();
                fx.to(NoticeMsg::Fail(failed));
                answer_dropped(wait.asker, fx);
            }
            Installed::Terminal(command) => {
                self.copy(command.clone(), None, fx);
                let ask = Ask::Terminal(lack, command);
                self.pending.push_front(Wait {
                    ask,
                    asker: wait.asker,
                });
            }
        }
        self.next(cx, fx);
    }

    /// Поставлено `missing`: в итоге проверки оно найдено до следующей проверки.
    fn found(&mut self, missing: Missing) {
        let Some(needs) = &mut self.needs else {
            return;
        };
        for need in needs {
            let installed = match missing {
                Missing::Package { package, .. } => need.install == environment::apt(package),
                Missing::Grammar(_) => need.kind == Kind::Grammar,
                Missing::Server(name) => need.name == name,
                Missing::Claude => false,
            };
            if installed {
                need.found.get_or_insert_with(|| PathBuf::from(&need.name));
            }
        }
    }

    /// Проверка окружения своим потоком; уже идёт - ничего.
    fn survey(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        if std::mem::replace(&mut self.surveying, true) {
            return;
        }
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::CheckingEnvironment,
            by: fx.by(),
        });
        let claude = cx.settings.claude.clone();
        let servers = registry::entries(&cx.settings.servers);
        let survey = move || {
            let home = crate::platform::home().unwrap_or_default();
            let data = crate::platform::data().unwrap_or_default();
            let look = |name: &str| crate::infra::process::tool(name, &home);
            let needs =
                environment::check_environment(&claude, &servers, look, Path::is_file, &data);

            NeedMsg::Surveyed(needs)
        };
        fx.background("проверка окружения", survey, NeedMsg::Surveyed(Vec::new()));
    }

    /// Итог проверки окружения пришёл: ждущие и грамматики открытых текстов спрашиваются по нему.
    fn survey_done(&mut self, needs: Vec<Requirement>, cx: &Cx, fx: &mut Fx<Self>) {
        if !std::mem::replace(&mut self.surveying, false) {
            return;
        }
        fx.to(BusyMsg::End {
            work: BackgroundWork::CheckingEnvironment,
            by: fx.by(),
        });
        if !needs.is_empty() {
            self.needs = Some(needs);
            self.picked = self.first_row();
        }
        self.ask_grammars();
        self.next(cx, fx);
        fx.redraw();
    }

    /// Грамматики языков открытых текстов - в очередь, кроме уже спрошенных.
    fn ask_grammars(&mut self) {
        let open: HashSet<Language> = self.languages.values().copied().collect();
        for language in open {
            let asked = |wait: &Wait| matches!(wait.ask, Ask::Grammar(known) if known == language);
            let waits = (self.pending.iter())
                .chain(self.asking.asks().map(|(_, wait)| wait))
                .chain(self.installing.values().map(|(_, wait)| wait));
            if !waits.into_iter().any(asked) {
                let ask = Ask::Grammar(language);
                self.pending.push_back(Wait { ask, asker: None });
            }
        }
    }

    /// Строка `row` раздела "Окружение" нажата: "Проверить снова" - проверка заново, строка
    /// нужного - в буфер обмена найденный путь или команда установки (issues И9).
    fn row(&mut self, row: usize, cx: &Cx, fx: &mut Fx<Self>) {
        let need = match self.rows().get(row).map(|field| field.act) {
            Some(RowAction::Survey) => return self.survey(cx, fx),
            Some(RowAction::Copy(need)) => need,
            _ => return,
        };
        let Some(need) = self.needs.as_ref().and_then(|needs| needs.get(need)) else {
            return;
        };
        let text = match &need.found {
            Some(path) => path.display().to_string(),
            None => need.install.clone(),
        };
        let done = Phrase::CopiedText(&text).to_string();
        self.copy(text, Some(done), fx);
    }

    /// Текст в буфер обмена; `done` - строка статуса, когда скопировано.
    fn copy(&mut self, text: String, done: Option<String>, fx: &mut Fx<Self>) {
        let (ticket, asker) = fx.ask::<Board>();
        self.copying.wait(ticket, done);
        let lines = false;
        fx.to(BoardMsg::Copy { text, lines, asker });
    }

    /// Ответ `Board`: скопировано - строка статуса, если она задана; отказ - молча.
    fn copied(&mut self, ticket: Ticket, said: BoardAnswer, fx: &mut Fx<Self>) {
        if let (BoardAnswer::Copied, Some(Some(done))) = (said, self.copying.take(ticket)) {
            fx.to(NoticeMsg::Done(done));
        }
    }

    /// Сброшен `part`: его вопросы забыты (его окошко снимается), окошко сброшенного `Popup`
    /// - вопрос снова ждёт; установки идут, их ответ некому.
    fn forget(&mut self, part: Part, fx: &mut Fx<Self>) {
        self.copying.forget(part);
        self.pending.retain(|wait| !wait.from(part));
        for (_, wait) in self.installing.values_mut() {
            if wait.from(part) {
                wait.asker = None;
            }
        }
        let shown = self
            .asking
            .find(|(_, wait)| part == Part::Popup || wait.from(part));
        let Some((ticket, (_, wait))) =
            shown.and_then(|ticket| Some((ticket, self.asking.take(ticket)?)))
        else {
            return;
        };
        match part {
            Part::Popup => self.pending.push_front(wait),
            _ => fx.to(PopupMsg::Dismiss(ticket)),
        }
    }
}

/// Имя срока доезда колонки раздела "Окружение".
const GLIDE_DEADLINE: &str = "доезд колонки окружения";
/// Шаг доезда колонки: кадр.
const GLIDE_FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// Раздел "Окружение" экрана настроек: выбор строки и прокрутка колонки по своим строкам (issues
/// И9, И110); клавиши и колесо раздела пересылает `Setup`.
impl Need {
    /// Раздел показан: выбор - первая выбираемая строка, колонка с начала; итога нет - проверка.
    fn section_shown(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        self.picked = self.first_row();
        self.scroll.reset();
        (self.rolling, self.glide) = (false, None);
        if self.needs.is_none() {
            self.survey(cx, fx);
        }
    }

    /// Клавиша раздела: стрелки и страницы - выбор строки и колонка к ней; влево, вправо, Enter
    /// и пробел - действие выбранной строки.
    fn section_key(&mut self, pressed: &Press, cx: &Cx, fx: &mut Fx<Self>) {
        let rows = self.rows();
        let shape = (rows.len(), page(cx));
        let skip = |at: usize| rows[at].act == RowAction::Nothing;
        match crate::editor::keys::pick(pressed.act, self.picked, shape, true, skip) {
            Some(row) => {
                self.picked = row;
                self.reveal(cx);
                fx.redraw();
            }
            None if matches!(pressed.act, Some(Act::ChoicePrev | Act::ChoiceNext)) => {
                self.row(self.picked, cx, fx);
            }
            None => {}
        }
    }

    /// Колесо над колонкой раздела: сдвиг с доездом до края.
    fn section_wheel(&mut self, wheel: WheelInput, cx: &Cx, fx: &mut Fx<Self>) {
        if self.scroll.wheel_to(wheel, cx.now, self.last(cx)) {
            self.rolling = true;
            fx.redraw();
        }
    }

    /// Кадр: шаг доезда колонки; едет - срок следующего шага.
    fn section_frame(&mut self, cx: &Cx) {
        let gliding = self.scroll.step_to(self.last(cx), cx.now);
        self.rolling = gliding;
        self.glide = gliding.then(|| cx.now + GLIDE_FRAME);
    }

    /// Срок доезда колонки: нужен кадр.
    fn section_due(&mut self, now: Instant, fx: &mut Fx<Self>) {
        if self.glide.take_if(|at| *at <= now).is_some() {
            fx.redraw();
        }
    }

    /// Первая выбираемая строка раздела.
    fn first_row(&self) -> usize {
        let rows = self.rows();
        let last = rows.len().saturating_sub(1);

        crate::editor::keys::nearest_selectable(0, 1, last, |row| {
            rows.get(row)
                .is_some_and(|field| field.act == RowAction::Nothing)
        })
    }

    /// Колонка сдвигается так, чтобы выбранная строка была видна.
    fn reveal(&mut self, cx: &Cx) {
        let (area, scale) = frame(cx);
        let rows = self.rows();
        let (_, view) = paint::form_extent(scale, (&rows, 0), area);
        if let Some((from, to)) = paint::form_span(scale, (&rows, 0, self.picked), area) {
            let (from, to, view) = (f64::from(from), f64::from(to), f64::from(view));
            self.scroll.reveal(from, to, view);
        }
    }

    /// Наибольший сдвиг колонки раздела в пикселях.
    fn last(&self, cx: &Cx) -> f64 {
        let (area, scale) = frame(cx);
        let (total, view) = paint::form_extent(scale, (&self.rows(), 0), area);

        f64::from(total - view)
    }
}

/// Модалка экрана настроек в окне и масштаб.
fn frame(cx: &Cx) -> (paint::Area, f32) {
    let scale = cx.geometry.scale as f32;
    let window = (cx.screen.width as usize, cx.screen.height as usize);

    (paint::form_area(window, scale), scale)
}

/// Строк 32 в видимой части колонки: страница PgUp и PgDn.
fn page(cx: &Cx) -> usize {
    let (area, scale) = frame(cx);
    let (_, view) = paint::form_extent::<()>(scale, (&[], 0), area);

    (view / (paint::FORM_ROW * scale)).max(1.0) as usize
}

impl Component for Need {
    const PART: Part = Part::Need;
    type Msg = NeedMsg;
    type Answer = NeedAnswer;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            NeedMsg::Lacking {
                programs,
                purpose,
                asker,
            } => self.ask(Ask::Lacking { programs, purpose }, Some(asker), cx, fx),
            NeedMsg::Server { language, asker } => {
                self.ask(Ask::Server(language), Some(asker), cx, fx);
            }
            NeedMsg::Survey => self.section_shown(cx, fx),
            NeedMsg::Key(pressed) => self.section_key(&pressed, cx, fx),
            NeedMsg::Wheel(wheel) => self.section_wheel(wheel, cx, fx),
            NeedMsg::Surveyed(needs) => self.survey_done(needs, cx, fx),
            NeedMsg::Row { row } => {
                self.picked = row;
                self.row(row, cx, fx);
            }
            NeedMsg::Installed { ticket, installed } => self.finished(ticket, installed, cx, fx),
            NeedMsg::Answered(ticket, Answer::Board(said)) => self.copied(ticket, *said, fx),
            NeedMsg::Answered(ticket, said) => self.answered(ticket, said, cx, fx),
        }
    }

    /// Языки открытых текстов: у открытого без грамматики - вопрос о ней (после проверки);
    /// открыт проект - проверка окружения, если её не было; сброшенный - его вопросы забыты.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => {
                let Some(language) = doc.language else {
                    return;
                };
                self.languages.insert(doc.path.clone(), language);
                if self.needs.is_some() {
                    self.ask_grammars();
                    self.next(cx, fx);
                }
            }
            Fact::Closed { path, .. } => {
                self.languages.remove(path);
            }
            Fact::Moved(old, _) => self.languages.retain(|path, _| !path.starts_with(old)),
            // Язык переехавшего текста - по разрыву.
            Fact::Edited { doc, changes } if changes.is_empty() => match doc.language {
                Some(language) => _ = self.languages.insert(doc.path.clone(), language),
                None => _ = self.languages.remove(&doc.path),
            },
            Fact::Resynced(state) => {
                let docs = state.docs.iter();
                let open = docs.filter_map(|doc| Some((doc.path.clone(), doc.language?)));
                self.languages = open.collect();
            }
            Fact::ProjectOpened(_) => match self.needs.is_some() {
                true => {
                    self.ask_grammars();
                    self.next(cx, fx);
                }
                false => self.survey(cx, fx),
            },
            Fact::Reset(part) => self.forget(*part, fx),
            Fact::Frame if self.rolling => self.section_frame(cx),
            _ => {}
        }
    }

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, part: Part) -> bool {
        self.asking.waits_on(part) || self.copying.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.glide.map(|at| (at, GLIDE_DEADLINE))
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        self.section_due(now, fx);
    }

    /// Итог проверки, отменённое и разрешённое остаются; вопросы, окошко, установки, проверка
    /// и языки открытых забыты: языки вернёт повтор `Resynced`, проверку - `ProjectOpened`.
    fn reset_after_panic(&mut self) {
        self.pending.clear();
        self.asking = Pending::default();
        self.installing.clear();
        self.surveying = false;
        self.languages.clear();
        self.copying = Pending::default();
        (self.rolling, self.glide) = (false, None);
    }
}
