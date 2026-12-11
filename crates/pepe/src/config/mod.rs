//! Настройки: владелец действующих `Settings` (с раскладкой), запись значений в файл настроек и
//! применение его текста. Все узнают о смене фактом `Configured`.

use std::{fs, io, path::Path, path::PathBuf, sync::Arc, time::Instant};

use crate::app::{Component, Cx, Fact, Fx, Keep, Layers, PaintOp, Part, ask::Never};
use crate::chrome::{busy::msg::BusyMsg, notice::msg::NoticeMsg, status::BackgroundWork};
use crate::text::{Phrase, Text, t};
use msg::{ConfigMsg, SettingsDiff};
use settings::Settings;

pub(crate) mod msg;
pub(crate) mod settings;
mod view;

/// Поток записи файла настроек.
const WRITE_THREAD: &str = "запись настроек";
/// Поток чтения файла настроек после сброса.
const READ_THREAD: &str = "чтение настроек";

/// Значение для записи: `None` удаляет строки ключа.
type Value = (String, Option<String>);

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
    /// Значения, ждущие записи: идёт своя запись или запись вкладок.
    pending: Vec<Value>,
    /// Номер последней записи своим потоком: ответ другой записи устарел.
    writes: u64,
    /// Свой поток пишет файл.
    writing: bool,
}

impl Config {
    pub(crate) fn new(settings: Settings, file: Option<PathBuf>) -> Self {
        Config {
            settings: Arc::new(settings),
            file,
            applied: String::new(),
            applies: 0,
            pending: Vec::new(),
            writes: 0,
            writing: false,
        }
    }

    fn store(&mut self, values: Vec<Value>, fx: &mut Fx<Self>) {
        if self.file.is_none() {
            return fx.to(NoticeMsg::Fail(t(Text::NoSettingsDir).into()));
        }
        self.pending.extend(values);
        self.ready(fx);
    }

    /// Отложенные значения пишутся, если не идёт запись: своя или вкладок (обе пишут файл
    /// настроек, когда он открыт вкладкой).
    fn ready(&self, fx: &mut Fx<Self>) {
        if self.writing || self.pending.is_empty() {
            return;
        }
        // мост: Т4а
        fx.legacy("запись вкладок", |app| {
            if !app.parts.busy.has(BackgroundWork::Saving) {
                app.send(ConfigMsg::Write);
            }
        });
    }

    fn write(&mut self, fx: &mut Fx<Self>) {
        let Some(file) = self.file.clone() else {
            return;
        };
        if self.writing || self.pending.is_empty() {
            return;
        }
        self.writing = true;
        self.writes += 1;
        let (values, serial) = (std::mem::take(&mut self.pending), self.writes);
        let by = fx.by();
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::SavingSettings,
            by,
        });
        let job = move |reply: crate::app::Reply<Config>| {
            reply.last(ConfigMsg::Written(serial, write(&file, &values)));
        };
        let lost = ConfigMsg::Written(serial, Err(crate::infra::guard::NOTICE.into()));
        fx.stream(WRITE_THREAD, job, lost, Keep::JoinOnExit);
    }

    fn written(&mut self, serial: u64, written: Result<String, String>, fx: &mut Fx<Self>) {
        if !self.writing || serial != self.writes {
            return log!("ответ записи настроек {serial} после сброса отброшен");
        }
        self.writing = false;
        let by = fx.by();
        fx.to(BusyMsg::End {
            work: BackgroundWork::SavingSettings,
            by,
        });
        self.ready(fx);
        match written {
            Ok(text) => {
                self.apply(text, fx);
                let file = self.file.clone();
                // мост: Т5
                fx.legacy("сверка вкладки настроек", move |app| {
                    let tab = file.and_then(|file| app.parts.panes.index_of(&file));
                    if let Some(index) = tab {
                        app.recheck(index);
                    }
                });
            }
            Err(error) => fx.to(NoticeMsg::Fail(error)),
        }
        // мост: Т4а
        fx.legacy("вкладки после настроек", |app| {
            if let Some(only) = app.parts.chrome.take_save_after() {
                app.follow(crate::guard::AfterSave::Save(only));
            }
        });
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
        let before = self.replace(settings, fx);
        let after = Arc::clone(&self.settings);
        // мост: Т15б
        fx.legacy("применить настройки", move |app| {
            app.apply_settings(&before, &after);
        });
        for problem in problems.iter().skip(1) {
            log!("{problem}");
        }
        match problems.into_iter().next() {
            Some(problem) => fx.to(NoticeMsg::Show(problem)),
            None => fx.redraw(),
        }
    }

    /// Действуют настройки `settings`: отрисовке и всем; возвращает прежние.
    fn replace(&mut self, settings: Settings, fx: &mut Fx<Self>) -> Arc<Settings> {
        let before = std::mem::replace(&mut self.settings, Arc::new(settings));
        self.applies += 1;
        let diff = diff(&before, &self.settings);
        fx.paint(PaintOp::Settings(Arc::clone(&self.settings)));
        fx.fact(Fact::Configured(Arc::clone(&self.settings), diff));

        before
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
        self.store(vec![("code_size".into(), Some(size.to_string()))], fx);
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

    /// Окно закрывается: отложенные значения пишутся сразу.
    fn flush(&mut self) {
        let values = std::mem::take(&mut self.pending);
        if let (false, Some(file)) = (values.is_empty(), &self.file)
            && let Err(error) = write(file, &values)
        {
            log!("{error}");
        }
    }
}

#[cfg(test)]
impl Config {
    /// Настройки меняет тест, без факта и отрисовки.
    pub(crate) fn tune(&mut self, change: impl FnOnce(&mut Settings)) {
        change(Arc::make_mut(&mut self.settings));
    }

    /// Своя запись идёт: новые значения ждут её конца.
    pub(crate) fn hold_writes(&mut self) {
        self.writing = true;
    }

    /// Значения, ждущие записи.
    pub(crate) fn pending(&self) -> &[Value] {
        &self.pending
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

/// Пишет значения `values` в файл настроек `path` (`None` удаляет строки ключа); возвращает
/// новый текст файла.
fn write(path: &Path, values: &[Value]) -> Result<String, String> {
    let read = crate::infra::util::read_regular(path, crate::infra::util::STATE);
    let text = match read.and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(settings::TEMPLATE.to_owned()),
        read => read,
    };
    let written = text.and_then(|text| {
        let text = values.iter().fold(text, |text, (key, value)| match value {
            Some(value) => settings::set(&text, key, value),
            None => settings::unset(&text, key),
        });
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        crate::files::disk::save::replace(path, |writer| writer.write_all(text.as_bytes()))?;

        Ok(text)
    });

    written.map_err(|error| Phrase::SettingsNotWritten(&error).to_string())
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

    fn handle(&mut self, msg: ConfigMsg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            ConfigMsg::Store(values) => self.store(values, fx),
            ConfigMsg::CodeSize { step } => self.code_size(step, fx),
            ConfigMsg::OnDisk(text) => self.on_disk(text, fx),
            ConfigMsg::Write => self.write(fx),
            ConfigMsg::Written(serial, written) => self.written(serial, written, fx),
            ConfigMsg::Reread(applies, Some(text)) if applies == self.applies => {
                self.on_disk(text, fx);
            }
            ConfigMsg::Reread(..) => {}
            ConfigMsg::Flush => self.flush(),
        }
    }

    /// Свой сброс: отрисовка - с действующими настройками, файл перечитывается, отложенные
    /// значения пишутся.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        if let Fact::Reset(Part::Config) = fact {
            fx.paint(PaintOp::Settings(Arc::clone(&self.settings)));
            self.reread(fx);
            self.ready(fx);
        }
    }

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    /// Настройки и отложенные значения остаются; применённый текст и идущая запись забыты:
    /// перечитанный файл применяется заново, ответ прежней записи устарел.
    fn reset_after_panic(&mut self) {
        self.applied.clear();
        self.writing = false;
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Part, Scene, Source, Step, scenario};
    use crate::chrome::notice::Notice;
    use crate::lang::syntax::Language;

    #[test]
    fn settings_are_written_over_the_template() {
        let dir = crate::infra::util::TempDir::new("tune");
        let path = dir.join("settings.conf");
        let values = [
            ("theme".to_owned(), Some("forest".to_owned())),
            ("key.edit.duplicate".to_owned(), Some("Alt+D".to_owned())),
        ];
        let written = write(&path, &values).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
        let (read, problems) = settings::parse(&written);
        assert_eq!((read.theme_name.as_str(), problems), ("forest", Vec::new()));
        assert!(read.keymap.changed(pepe_ui::keys::Act::EditDuplicate));
        let reset = [("key.edit.duplicate".to_owned(), None)];
        let written = write(&path, &reset).unwrap();
        assert!(!written.contains("key.edit.duplicate ="));
        assert_eq!(settings::parse(&written).0.theme_name, "forest");
    }

    #[test]
    fn changed_server_command_keeps_other_languages() {
        let (mut app, _events) = crate::app::tests::headless();
        let (php, rust) = (Language::Php.module(), Language::Rust.module());
        app.parts.lsp.provide(php, vec!["phpantom".into()]);
        app.parts.lsp.provide(rust, vec!["rust-analyzer".into()]);
        app.send(ConfigMsg::OnDisk("server.rust = ra-custom\n".into()));
        assert!(app.parts.lsp.server_command(php).is_some());
        assert!(app.parts.lsp.server_command(rust).is_none());
    }

    #[test]
    fn applied_keys_relabel_the_interface() {
        use pepe_ui::keys::Act;

        let (mut app, _events) = crate::app::tests::headless();
        assert_eq!(app.painter.key(Act::FindFile), "Ctrl+Shift+N");
        let text = "key.find.file = Ctrl+P\nkey.project.open = none\n";
        app.send(ConfigMsg::OnDisk(text.into()));
        assert_eq!(app.painter.key(Act::FindFile), "Ctrl+P");
        assert_eq!(app.painter.key(Act::ProjectOpen), "");
    }

    #[test]
    fn same_settings_text_is_applied_once() {
        let text = "theme = нет-такой\n";
        let (mut app, _events) = crate::app::tests::headless();
        app.send(ConfigMsg::OnDisk(text.into()));
        assert!(app.parts.notice.text().is_some());
        app.parts.notice.clear();
        app.send(ConfigMsg::OnDisk(text.into()));
        assert_eq!(app.parts.notice.text(), None);
        app.send(ConfigMsg::OnDisk(format!("{text}wrap = on\n")));
        assert!(app.parts.notice.text().is_some());
    }

    #[test]
    fn code_size_changes_at_once_and_is_stored() {
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.config.hold_writes();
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
            h.panic_in(Part::Config, Step::Msg("OnDisk"));
            h.send(Source::Loop, ConfigMsg::OnDisk("theme = nord\n".into()));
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
            h.lose(Part::Config, WRITE_THREAD);
        };
        let h = scenario!(Config, scene: scene, steps: store);
        let busy = h.view::<crate::chrome::busy::Busy>();
        assert!(!busy.has(BackgroundWork::SavingSettings));
        let notice = h.view::<Notice>().text();
        assert_eq!(notice, Some(crate::infra::guard::NOTICE));
    }
}
