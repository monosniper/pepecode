//! Маршрутизация просьб к компонентам: из представлений других компонентов собираются
//! сообщения, которые компоненту нужны целиком.

use std::path::{Path, PathBuf};

use pepe_core::{Command, Cursor};

use super::App;
use crate::{
    app::screen,
    chat::chats::Claude,
    editor::commands::ScrollAfter,
    frame::derive,
    lang::git_facts,
    lang::syntax::{Colors, Language},
    search::prompt::PromptKind,
    vcs::Git,
};

impl App {
    /// Сообщение компоненту git.
    pub(crate) fn git(&mut self, message: Git) {
        self.send(message);
    }

    /// Сообщение компоненту сеанса.
    pub(crate) fn project(&mut self, message: crate::project::welcome::Project) {
        self.send(message);
    }

    /// Клавиша на стартовом экране: видно столько строк недавних, сколько входит в область
    /// редактора.
    pub(crate) fn welcome_key(&mut self, key: winit::keyboard::Key, repeat: bool) {
        let Some((area, scale)) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        ) else {
            return;
        };
        let fit = crate::paint::welcome_fit(area.height, scale);
        self.project(crate::project::welcome::Project::WelcomeKey { key, repeat, fit });
    }

    /// Убирает проект `root` из списка недавних; открытый проект остаётся.
    pub(crate) fn forget_recent(&mut self, root: PathBuf) {
        let current = self.parts.files.tree().root().to_owned();
        self.project(crate::project::welcome::Project::Forget { root, current });
    }

    /// Нажатие на пункт пустого редактора `item`: то же, что его сочетание.
    pub(crate) fn empty_click(&mut self, item: crate::paint::EmptyItem) {
        match item {
            crate::paint::EmptyItem::File => self.ask(PromptKind::File),
            crate::paint::EmptyItem::Grep => self.ask(PromptKind::Grep),
        }
    }

    /// Файл вкладки `index` только что открыт: курсоры, прокрутка и свёрнутое встают, как
    /// были при закрытии.
    pub(crate) fn recall_placement(&mut self, index: usize) {
        let path = self.parts.texts[&self.parts.panes[index]].buffer().path();
        if let Some(placement) = self.parts.session.placement(path) {
            self.parts.texts.place(&self.parts.panes[index], placement);
        }
    }

    /// Щелчок по сообщению о внутренней ошибке: журнал открывается вкладкой.
    pub(crate) fn open_log(&mut self) {
        if let Some(state) = crate::platform::state() {
            self.open_file(state.join("pepe.log"));
        }
    }

    /// Восстановленный текст файла `path` встаёт во вкладку вместо прочитанного.
    pub(super) fn put_rescued(&mut self, path: &std::path::Path, text: String) {
        let Some(index) = self.parts.panes.index_of(path) else {
            return;
        };
        if !self
            .parts
            .texts
            .replace_text(&self.parts.panes[index], text)
        {
            return;
        }
        self.text_changed(index);
        self.redraw();
    }

    /// Сообщение компоненту чатов.
    pub(crate) fn claude(&mut self, message: Claude) {
        self.send(message);
    }

    /// Enter в строке сообщения: текст - чату показанной стенограммы или новому чату в
    /// каталоге проекта.
    pub(crate) fn tell(&mut self) {
        let text = (self.take_prompt())
            .map(|prompt| prompt.field.text)
            .unwrap_or_default();
        self.redraw();
        let shown = self.parts.texts.at(self.parts.panes.shown()).map(|editor| {
            let buffer = editor.buffer();
            let first = buffer.line(0, 0..buffer.line_len(0)).into_owned();

            (buffer.path().to_owned(), first)
        });
        let root = self.parts.files.tree().root().to_owned();
        let command = self.parts.config.settings().claude.clone();
        self.claude(Claude::Tell {
            text,
            shown,
            root,
            command,
        });
    }

    /// Список сохранённых чатов прочитан. Открытая за это время строка ввода важнее списка.
    pub(crate) fn chats_listed(&mut self, chats: Vec<crate::search::prompt::Hit>) {
        if self.parts.prompt.line().is_some() {
            return;
        }
        if chats.is_empty() {
            return self.show_notice(crate::text::t(crate::text::Text::NoSavedChats).into());
        }
        self.offer(chats);
        self.focus(true);
        self.redraw();
    }

    /// Дописывает текст во вкладку стенограммы `script`. Вид, в котором был виден её конец,
    /// идёт за текстом; курсор и выделение остаются на местах.
    pub(super) fn transcribe(&mut self, script: &std::path::Path, text: String) {
        let Some(index) = self.parts.panes.index_of(script) else {
            return;
        };
        let shown = index == self.parts.panes.active();
        let page = (self.surface.as_ref())
            .filter(|_| shown)
            .map(|surface| derive::rows(&self.parts, surface.window()) as f64);
        self.parts
            .texts
            .append(&self.parts.panes[index], text, page);
        if page.is_some() {
            self.redraw();
        }
    }

    /// Авторы строк файла вкладки `index`. О тексте с несохранёнными правками git не
    /// спрашивают: он знает только записанный.
    pub(crate) fn ask_blame(&mut self, index: usize) {
        let editor = &self.parts.texts[&self.parts.panes[index]];
        if !editor.buffer().is_supported() || editor.is_dirty() {
            return;
        }
        let (path, revision) = (
            editor.buffer().path().to_owned(),
            editor.buffer().revision(),
        );
        let shown = index == self.parts.panes.active();
        self.git(Git::Blame {
            path,
            revision,
            shown,
        });
    }

    /// Строки файла вкладки `index`, изменённые от ревизии просмотра.
    pub(crate) fn ask_diff(&mut self, index: usize) {
        let path = self.parts.panes[index].to_owned();
        self.git(Git::Diff(path));
    }

    /// Показанная вкладка, у которой нет авторов строк, спрашивает их.
    pub(crate) fn blame_shown(&mut self) {
        if git_facts::blame_missing(
            self.parts.texts.at(self.parts.panes.shown()),
            &self.parts.lang,
        ) {
            self.ask_blame(self.parts.panes.active());
        }
    }

    /// Ветки origin сменились: открытый выбор ветки пересобирает список, выбор остаётся на
    /// той же ветке.
    pub(super) fn branches_changed(&mut self) {
        if !self
            .parts
            .prompt
            .asking(&[PromptKind::Branch, PromptKind::Checkout])
        {
            return;
        }
        let hits = self.parts.prompt.hits();
        let picked = hits
            .get(self.parts.prompt.hit())
            .map(|hit| hit.label.clone());
        self.refresh();
        let kept = picked.and_then(|picked| {
            (self.parts.prompt.hits().iter()).position(|hit| hit.label == picked)
        });
        self.parts.prompt.pick_hit(kept.unwrap_or(0));
        self.skip_group_header();
    }

    /// Строки файла `path`, изменённые от ревизии просмотра; `first` - курсор только что
    /// открытого файла встаёт на первую из них.
    pub(super) fn changed_lines(&mut self, path: PathBuf, lines: Vec<usize>, first: bool) {
        if self.parts.panes.index_of(&path).is_none() {
            return;
        }
        let start = Cursor { line: 0, column: 0 };
        let fresh = (self.parts.texts.at(self.parts.panes.shown()))
            .is_some_and(|editor| editor.buffer().path() == path && editor.cursor() == start);
        let line = lines.first().copied().filter(|_| fresh && first);
        self.within(
            |parts| &mut parts.lang,
            |lang, _| lang.changed_lines(path, lines),
        );
        match line {
            Some(line) => self.apply_silently(
                Command::Place {
                    cursor: Cursor { line, column: 0 },
                    select: false,
                },
                ScrollAfter::Reveal,
            ),
            None => self.redraw(),
        }
    }

    /// Список веток для строки выбора ветки по набранному.
    pub(crate) fn offer_branches(&mut self) {
        let typed = (self.parts.prompt.line())
            .map(|prompt| prompt.field.text.clone())
            .unwrap_or_default();
        let (hits, first) = self.parts.review.branch_list(&typed);
        self.offer(hits);
        self.parts.prompt.pick_hit(first);
    }

    /// F7 и Shift+F7: курсор к началу следующего (`step` 1) или предыдущего (-1) изменённого
    /// места показанного файла, по кругу.
    pub(crate) fn jump_to_change(&mut self, step: isize) {
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        let changed = git_facts::changed(
            self.parts.texts.at(self.parts.panes.shown()),
            &self.parts.lang,
        );
        match crate::vcs::git::next_change(&changed, editor.cursor().line, step) {
            Some(line) => self.reach(Cursor { line, column: 0 }, None, true),
            None => self.show_notice(crate::text::t(crate::text::Text::NoChangedLines).into()),
        }
    }

    /// Кускам кода файлов `files` вне файла (строки поиска по проекту, списка мест) нужны
    /// цвета разбора всего файла: из подсветки вкладки - сразу, иначе - разбора файла с диска
    /// по приходу (`file_colored`). Вкладка с правками годится, только если куски взяты из
    /// текста вкладок (`from_tabs`), а не с диска. Файл без включённого языка - без цветов.
    pub(crate) fn color_pieces(
        &mut self,
        files: impl IntoIterator<Item = PathBuf>,
        from_tabs: bool,
    ) {
        let enabled = self.parts.config.settings().languages;
        let mut seen = std::collections::HashSet::new();
        for file in files.into_iter().filter(|file| seen.insert(file.clone())) {
            let Some(language) = Language::of(&file).filter(|language| enabled[language.module()])
            else {
                continue;
            };
            let clean = (self.parts.panes.index_of(&file))
                .is_some_and(|index| !self.parts.texts[&self.parts.panes[index]].is_dirty());
            if let Some(colors) = self
                .parts
                .lang
                .file_colors(&file, language, from_tabs || clean)
            {
                self.file_colored(&file, &colors);
            }
        }
    }

    /// Цвета строк файла `file` готовы: куски его кода в строках поиска по проекту и списка
    /// мест перекрашиваются.
    pub(crate) fn file_colored(&mut self, file: &Path, colors: &Colors) {
        self.within(
            |parts| &mut parts.search,
            |search, fx| {
                if search.recolor(file, colors) {
                    fx.redraw();
                }
            },
        );
        self.within(
            |parts| &mut parts.chrome,
            |chrome, fx| {
                if chrome.recolor(file, colors) {
                    fx.redraw();
                }
            },
        );
    }
}
