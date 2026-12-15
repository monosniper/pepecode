//! Настройки: владелец действующих `Settings` (с раскладкой), значения - в файл настроек
//! заданием очереди записей `Disk`, применение его текста. Все узнают о смене фактом
//! `Configured`.

use std::{io, path::Path, path::PathBuf, sync::Arc, time::Instant};

use crate::app::ask::{Never, Pending, Ticket};
use crate::app::{Answer, Component, Cx, Fact, Fx, Layers, PaintOp, Part};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::texts::msg::{Doc, How, TextsMsg};
use crate::files::disk::{
    Disk,
    msg::{DiskAnswer, DiskMsg},
};
use crate::text::{Phrase, Text, t};
use msg::{ConfigMsg, SettingsDiff};
use pepe_lib::config::settings::{self, Settings};

pub(crate) mod msg;
mod view;

/// Поток чтения файла настроек после сброса.
const READ_THREAD: &str = "чтение настроек";
/// Образец своей проверки: что она получает и что печатает.
const CHECK_TEMPLATE: &str = t(Text::CheckTemplate);

#[derive(Debug)]
pub(crate) struct Config {
    /// Настройки, которые действуют.
    settings: Arc<Settings>,
    /// Файл настроек; `None` - каталога настроек нет.
    file: Option<PathBuf>,
    /// Текст файла, применённый последним: тот же текст второй раз не применяется.
    applied: String,
    /// Сколько раз настройки сменились: чтение после сброса, которое обогнала смена, устарело.
    applies: u64,
    /// Записи значений, ждущие ответа очереди `Disk`.
    writes: Pending<()>,
    /// Открытый текст файла настроек - копия `Doc`.
    tab: Option<Doc>,
    /// Значения, отданные в запись.
    #[cfg(test)]
    stored: Vec<(String, Option<String>)>,
}

impl Config {
    pub(crate) fn new(settings: Settings, file: Option<PathBuf>) -> Self {
        Config {
            settings: Arc::new(settings),
            file,
            applied: String::new(),
            applies: 0,
            writes: Pending::default(),
            tab: None,
            #[cfg(test)]
            stored: Vec::new(),
        }
    }

    /// Значения - в файл настроек заданием очереди записей.
    fn store(&mut self, values: Vec<(String, Option<String>)>, fx: &mut Fx<Self>) {
        let Some(file) = self.file.clone() else {
            return fx.to(NoticeMsg::Fail(t(Text::NoSettingsDir).into()));
        };
        #[cfg(test)]
        self.stored.extend(values.iter().cloned());
        let (ticket, asker) = fx.ask::<Disk>();
        self.writes.wait(ticket, ());
        fx.to(DiskMsg::WriteSettings {
            file,
            values,
            asker,
        });
    }

    /// Ответ очереди записей: новый текст файла применяется, открытая вкладка файла сверяется
    /// с диском; ошибка - в строке статуса.
    fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        if self.writes.take(ticket).is_none() {
            return;
        }
        let Answer::Disk(answer) = answer else {
            return;
        };
        let DiskAnswer::SettingsWritten(written) = *answer;
        match written {
            Ok(text) => {
                self.apply(text, fx);
                if let Some(tab) = &self.tab {
                    fx.to(DiskMsg::Recheck(tab.path.clone()));
                }
            }
            Err(error) => fx.to(NoticeMsg::Fail(error)),
        }
    }

    /// Текст файла настроек `text` применяется, если он не тот же, что применён последним.
    fn on_disk(&mut self, text: String, fx: &mut Fx<Self>) {
        if text != self.applied {
            self.apply(text, fx);
        }
    }

    /// Настройки из текста `text`; первая строка о том, что в нём не разобрано, - в строке
    /// статуса, остальные - в журнале.
    fn apply(&mut self, text: String, fx: &mut Fx<Self>) {
        let (settings, problems) = settings::parse(&text);
        self.applied = text;
        self.replace(settings, fx);
        for problem in problems.iter().skip(1) {
            log!("{problem}");
        }
        match problems.into_iter().next() {
            Some(problem) => fx.to(NoticeMsg::Show(problem)),
            None => fx.redraw(),
        }
    }

    /// Действуют настройки `settings`: отрисовке и всем.
    fn replace(&mut self, settings: Settings, fx: &mut Fx<Self>) {
        let before = std::mem::replace(&mut self.settings, Arc::new(settings));
        self.applies += 1;
        let diff = diff(&before, &self.settings);
        fx.paint(PaintOp::Settings(Arc::clone(&self.settings)));
        fx.fact(Fact::Configured(Arc::clone(&self.settings), diff));
    }

    /// Вкладка файла настроек; файла нет - с образцом, каталога настроек нет - отказ.
    fn open_file(&self, fx: &mut Fx<Self>) {
        let Some(path) = self.file.clone() else {
            return fx.to(NoticeMsg::Fail(t(Text::NoSettingsDir).into()));
        };
        let how = How {
            template: Some(settings::TEMPLATE.into()),
            ..How::jump(true, false)
        };
        fx.to(TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }

    /// Вкладка кода своей проверки по пути `path` из её команды: проверка запускается в
    /// каталоге проекта, относительный путь - от него.
    fn open_check(path: &str, cx: &Cx, fx: &mut Fx<Self>) {
        let home = crate::platform::home().unwrap_or_default();
        let path = crate::infra::dirs::expand_home(path, &home);
        let path = cx
            .root
            .as_deref()
            .map_or_else(|| path.clone().into(), |root| root.join(&path));
        fx.to(TextsMsg::Open {
            path,
            at: None,
            how: How::jump(true, false),
        });
    }

    /// Новая своя проверка `check-N` с первым свободным `N`: две её строки - в запись, образец
    /// её кода - во вкладке (каталог проверок создаёт поток, который пишет образец).
    fn add_check(&self, cx: &Cx, fx: &mut Fx<Self>) {
        let taken = |name: &str| cx.settings.checks.iter().any(|check| check.name == name);
        let name = (1..)
            .map(|number| format!("check-{number}"))
            .find(|name| !taken(name))
            .unwrap_or_default();
        let Some(folder) =
            (self.file.as_deref()).and_then(|file| Some(file.parent()?.join("checks")))
        else {
            return;
        };
        let script = folder.join(format!("{name}.sh"));
        let home = crate::platform::home().unwrap_or_default();
        let shown = crate::infra::dirs::shorten_home(&script, &home);
        fx.to(ConfigMsg::Store(vec![
            (
                format!("check.{name}"),
                Some(format!("sh {shown} {{files}}")),
            ),
            (format!("check.{name}.files"), Some("php".into())),
        ]));
        let how = How {
            template: Some(CHECK_TEMPLATE.into()),
            ..How::jump(true, false)
        };
        fx.to(TextsMsg::Open {
            path: script,
            at: None,
            how,
        });
    }

    fn code_size(&mut self, step: Option<i32>, fx: &mut Fx<Self>) {
        let now = self.settings.code_size();
        let ui = (self.settings.zoom * crate::paint::FONT_SIZE).round();
        let size = step.map_or(ui, |step| settings::code_size(now, step));
        if size == now.round() && step.is_some() {
            return;
        }
        let mut next = Settings::clone(&self.settings);
        next.code_size = Some(size);
        self.replace(next, fx);
        fx.to(NoticeMsg::Show(Phrase::CodeSizeIs(&size).to_string()));
        fx.to(ConfigMsg::Store(vec![(
            "code_size".into(),
            Some(size.to_string()),
        )]));
    }

    /// Файл перечитывается после сброса.
    fn reread(&self, fx: &mut Fx<Self>) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let applies = self.applies;
        let job = move || ConfigMsg::Reread(applies, read(&file));
        fx.background(READ_THREAD, job, ConfigMsg::Reread(applies, None));
    }

    /// Копия открытого текста файла настроек; записанный без правок после снимка - применить.
    fn tab(&mut self, fact: &Fact, fx: &mut Fx<Self>) {
        let own = |path: &Path| self.file.as_deref() == Some(path);
        match fact {
            Fact::Opened(doc) if own(&doc.path) => self.tab = Some(doc.clone()),
            Fact::Edited { doc, changes } if own(&doc.path) => {
                self.tab = Some(doc.clone());
                // Разрыв без правок: текст перечитан с диска - применить.
                if changes.is_empty() && !doc.dirty {
                    self.on_disk(doc.snapshot.text(), fx);
                }
            }
            Fact::Closed { path, .. } if own(path) => self.tab = None,
            Fact::Resynced(state) => {
                self.tab = state.docs.iter().find(|doc| own(&doc.path)).cloned();
            }
            Fact::Saved { path, clean, .. } if own(path) => {
                if let Some(tab) = &mut self.tab {
                    tab.dirty = !clean;
                }
                if let Some(text) = (self.tab.as_ref())
                    .filter(|_| *clean)
                    .map(|tab| tab.snapshot.text())
                {
                    self.on_disk(text, fx);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
impl Config {
    /// Настройки меняет тест, без факта и отрисовки.
    pub(crate) fn tune(&mut self, change: impl FnOnce(&mut Settings)) {
        change(Arc::make_mut(&mut self.settings));
    }

    /// Текст файла настроек на диске, как перечитанный вкладкой: не тот, что применён, -
    /// применить.
    pub(crate) fn took_from_disk(&mut self, text: &str, fx: &mut Fx<Self>) {
        self.on_disk(text.to_owned(), fx);
    }

    /// Значения, отданные в запись файла настроек.
    pub(crate) fn pending(&self) -> &[(String, Option<String>)] {
        &self.stored
    }
}

/// Что сменилось от `before` к `after`.
fn diff(before: &Settings, after: &Settings) -> SettingsDiff {
    let theme = |s: &Settings| (s.theme, s.theme_name.clone(), s.syntax_name.clone());
    SettingsDiff {
        checks: (&before.checks, before.whole_project) != (&after.checks, after.whole_project),
        inlays: before.inlays != after.inlays,
        languages: before.languages != after.languages,
        servers: before.servers != after.servers,
        theme: theme(before) != theme(after),
        keymap: (&before.keymap, &before.key_problems) != (&after.keymap, &after.key_problems),
        zoom: before.zoom != after.zoom,
        code_zoom: before.code_zoom() != after.code_zoom(),
    }
}

/// Текст файла настроек; файла нет - пустой, не читается - `None`.
fn read(path: &Path) -> Option<String> {
    match crate::infra::util::read_regular(path, crate::infra::util::STATE) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(String::new()),
        read => read.ok().and_then(|bytes| String::from_utf8(bytes).ok()),
    }
}

impl Component for Config {
    const PART: Part = Part::Config;
    type Msg = ConfigMsg;
    type Answer = Never;

    fn handle(&mut self, msg: ConfigMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            ConfigMsg::Store(values) => self.store(values, fx),
            ConfigMsg::CodeSize { step } => self.code_size(step, fx),
            ConfigMsg::OpenFile => self.open_file(fx),
            ConfigMsg::OpenCheck(path) => Self::open_check(&path, cx, fx),
            ConfigMsg::AddCheck => self.add_check(cx, fx),
            ConfigMsg::Reread(applies, Some(text)) if applies == self.applies => {
                self.on_disk(text, fx);
            }
            ConfigMsg::Reread(..) => {}
            ConfigMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Копия вкладки файла настроек; вопросы к сброшенному забыты.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        self.tab(fact, fx);
        if let Fact::Reset(part) = fact {
            self.writes.forget(*part);
        }
    }

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, part: Part) -> bool {
        self.writes.waits_on(part)
    }

    /// Настройки остаются; применённый текст и ждущие записи забыты: перечитанный файл
    /// применяется заново, `Disk` на `Reset(Config)` записи допишет без ответа.
    fn reset_after_panic(&mut self) {
        self.applied.clear();
        self.writes = Pending::default();
    }

    fn replay(&self, fx: &mut Fx<Self>) {
        let all = SettingsDiff {
            checks: true,
            inlays: true,
            languages: true,
            servers: true,
            theme: true,
            keymap: true,
            zoom: true,
            code_zoom: true,
        };
        fx.fact(Fact::Configured(Arc::clone(&self.settings), all));
        // Работа повтора: исполнитель исполняет её только после своего сброса (3.10) -
        // отрисовка с действующими настройками, файл перечитывается.
        fx.paint(PaintOp::Settings(Arc::clone(&self.settings)));
        self.reread(fx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Part, Scene, Source, Step, scenario};
    use crate::chrome::busy::msg::BackgroundWork;
    use crate::chrome::notice::Notice;
    use crate::lang::syntax::Language;

    #[test]
    fn changed_server_command_keeps_other_languages() {
        use crate::app::harness::{Order, fake::Replies};
        use crate::lsp::language_servers::Servers;
        let ready = || Replies::new().on("initialize", serde_json::json!({"capabilities": {}}));
        let commands = "server.php = intelephense --stdio\nserver.rust = rust-analyzer\n";
        let scene = (Scene::new().project(&[("a.php", "<?php\n"), ("a.rs", "fn a() {}\n")]))
            .settings(&format!("{commands}inlay_hints = off\n"))
            .server("php", ready())
            .server("rust", ready())
            .open("a.php")
            .open("a.rs");
        let mut h = scene.build(Order::Forward);
        let (php, rust) = (Language::Php.module(), Language::Rust.module());
        let known = |h: &Harness, module| h.view::<Servers>().command(module).is_some();
        assert!(known(&h, php) && known(&h, rust));
        let changed = "server.php = intelephense --stdio\nserver.rust = ra-custom\n";
        h.with_app(|app| crate::app::tests::settings_on_disk(app, changed));
        assert!(known(&h, php));
        assert!(!known(&h, rust));
    }

    #[test]
    fn applied_keys_relabel_the_interface() {
        use pepe_ui::keys::Act;

        let (mut app, _events) = crate::app::tests::headless();
        assert_eq!(app.painter.key(Act::FindFile), "Ctrl+Shift+N");
        let text = "key.find.file = Ctrl+P\nkey.project.open = none\n";
        crate::app::tests::settings_on_disk(&mut app, text);
        assert_eq!(app.painter.key(Act::FindFile), "Ctrl+P");
        assert_eq!(app.painter.key(Act::ProjectOpen), "");
    }

    #[test]
    fn same_settings_text_is_applied_once() {
        let text = "theme = нет-такой\n";
        let (mut app, _events) = crate::app::tests::headless();
        crate::app::tests::settings_on_disk(&mut app, text);
        assert!(crate::app::tests::notice(&app).is_some());
        app.send(crate::chrome::notice::msg::NoticeMsg::Clear);
        crate::app::tests::settings_on_disk(&mut app, text);
        assert_eq!(crate::app::tests::notice(&app), None);
        crate::app::tests::settings_on_disk(&mut app, &format!("{text}wrap = on\n"));
        assert!(crate::app::tests::notice(&app).is_some());
    }

    #[test]
    fn code_size_changes_at_once_and_is_stored() {
        let (mut app, _events) = crate::app::tests::headless();
        let before = app.parts.config.settings().code_size();
        app.send(ConfigMsg::CodeSize { step: Some(2) });
        let config = &app.parts.config;
        let size = config.settings().code_size();
        assert_eq!(size, before + 2.0);
        let stored = ("code_size".to_owned(), Some(size.to_string()));
        assert_eq!(config.pending(), [stored]);
    }

    /// Файл настроек в обстановке.
    fn scene(s: Scene) -> Scene {
        s.settings("theme = forest\n")
    }

    #[test]
    fn reset_after_panic_keeps_the_settings_and_rereads_the_file() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Config, Step::Msg("CodeSize"));
            h.send(Source::Loop, ConfigMsg::CodeSize { step: Some(1) });
        };
        let mut h = scenario!(Config, scene: scene, steps: fall);
        assert_eq!(h.view::<Config>().settings().theme_name, "forest");
        assert!(h.view::<Notice>().text().is_some());
        // Перечитанный файл применяется заново: тот же текст, что был.
        h.run(Part::Config, READ_THREAD);
        assert_eq!(h.view::<Config>().settings().theme_name, "forest");
    }

    #[test]
    fn lost_write_fails_into_the_status_and_ends_its_work() {
        let store = |h: &mut Harness| {
            h.send(
                Source::Loop,
                ConfigMsg::Store(vec![("wrap".into(), Some("on".into()))]),
            );
            h.lose(Part::Disk, "запись настроек");
        };
        let h = scenario!(Config, scene: scene, steps: store);
        let busy = h.view::<crate::chrome::busy::Busy>();
        assert!(!busy.has(BackgroundWork::SavingSettings));
        let notice = h.view::<Notice>().text();
        assert_eq!(notice, Some(crate::infra::guard::NOTICE));
    }
}
