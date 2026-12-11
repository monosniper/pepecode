//! Маршрутизация просьб к компонентам: из представлений других компонентов собираются
//! сообщения, которые компоненту нужны целиком.

use std::path::PathBuf;

use pepe_core::{Command, Cursor};

use super::App;
use crate::editor::texts::msg::TextsMsg;
use crate::{
    app::screen, editor::texts::msg::ScrollAfter, frame::derive, search::prompt::msg::PromptKind,
    vcs::Git, vcs::lines as git_facts,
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
    pub(crate) fn welcome_key(&mut self, press: &crate::keymap::msg::Press) -> bool {
        let Some((area, scale)) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        ) else {
            return true;
        };
        let fit = crate::paint::welcome_fit(area.height, scale);
        let (act, repeat) = (press.act, press.repeat);
        self.project(crate::project::welcome::Project::WelcomeKey { act, repeat, fit });

        true
    }

    /// Нажатие на пункт пустого редактора `item`: то же, что его сочетание.
    pub(crate) fn empty_click(&mut self, item: crate::paint::EmptyItem) {
        match item {
            crate::paint::EmptyItem::File => self.ask(PromptKind::File),
            crate::paint::EmptyItem::Grep => self.send(crate::search::msg::SearchMsg::Open {
                kind: crate::search::msg::SearchKind::Grep,
                replace: false,
            }),
        }
    }

    /// Щелчок по сообщению о внутренней ошибке: журнал открывается вкладкой.
    pub(crate) fn open_log(&mut self) {
        if let Some(state) = crate::platform::state() {
            self.acted();
            let how = crate::editor::texts::msg::How::jump(self.records(), false);
            let path = state.join("pepe.log");
            self.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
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
        if git_facts::blame_missing(&self.parts.review, self.parts.texts.shown()) {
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
        let fresh = (self.parts.texts.shown())
            .is_some_and(|editor| editor.buffer().path() == path && editor.cursor() == start);
        let line = lines.first().copied().filter(|_| fresh && first);
        self.within(
            |parts| &mut parts.review,
            |review, _| review.changed_lines(path, lines),
        );
        match line {
            Some(line) => self.edit_shown(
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
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let changed = git_facts::changed(&self.parts.review, self.parts.texts.shown());
        match crate::vcs::git::next_change(&changed, editor.cursor().line, step) {
            Some(line) => {
                let at = Cursor { line, column: 0 };
                let select = TextsMsg::select(editor, at, None, self.records());
                self.acted();
                self.send(select);
            }
            None => self.show_notice(crate::text::t(crate::text::Text::NoChangedLines).into()),
        }
    }
}
