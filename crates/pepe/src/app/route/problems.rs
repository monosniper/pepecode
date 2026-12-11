//! Маршрутизация к замечаниям: серверов и своих проверок, исправления.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use lsp_types::{CodeAction, CodeActionOrCommand, PublishDiagnosticsParams, WorkspaceEdit};
use pepe_core::{Command, Cursor};

use crate::editor::texts::msg::TextsMsg;
use crate::{
    app::App,
    chrome::menu::{Item, Kind as MenuKind, Menu},
    editor::commands::ScrollAfter,
    lang::{
        checks,
        checks::CheckResults,
        fixes::{Fix, FixesQuery, fixes, text_edits},
        problems::problems,
    },
    lsp,
    lsp::language_servers::{Kind, Question},
    paint::Target,
    text::{Text, t},
};

impl App {
    /// Ошибки файла `file` сводятся заново.
    pub(crate) fn remap_problems(&mut self, file: &Path) {
        self.remerge_many([file]);
    }

    /// Сводит ошибки файлов `files`.
    pub(crate) fn remerge_many<'a>(&mut self, files: impl IntoIterator<Item = &'a Path>) {
        self.parts.lang.remerge_many(files, &self.parts.texts);
        self.redraw();
    }

    /// Замечания файла `file` едут вслед за правками `moves` до нового ответа о нём.
    pub(crate) fn follow_problems(&mut self, file: &Path, moves: &[pepe_core::Change]) {
        if self
            .parts
            .lang
            .follow_problems(file, moves, &self.parts.texts)
        {
            self.redraw();
        }
    }

    /// Пересобирает ошибки всех файлов: сервер остановился или сменился проект.
    pub(crate) fn remerge_all(&mut self) {
        self.parts.lang.remerge_all(&self.parts.texts);
        self.redraw();
    }

    /// Уведомление `textDocument/publishDiagnostics` сервера с номером запуска `server`: ошибки
    /// файла заменяют прежние ошибки этого сервера.
    pub(crate) fn diagnosed(&mut self, server: u64, params: PublishDiagnosticsParams) {
        let Some(file) = lsp::path(params.uri.as_str()) else {
            return;
        };
        let problems = problems(params.diagnostics);
        self.parts
            .lang
            .diagnosed(server, &file, problems, &self.parts.texts);
        self.redraw();
    }

    /// Нажатие на отметку строки с ошибкой: курсор встаёт к первой ошибке этой строки,
    /// строка - в середину экрана. `false` - отметки под указателем нет.
    pub(crate) fn mark_click(&mut self) -> bool {
        let Target::Mark(line) = self.parts.mouse.hovered_target() else {
            return false;
        };
        let editor = &self.parts.texts[&self.parts.panes[self.parts.panes.active()]];
        let last = editor.buffer().line_count().saturating_sub(1);
        let Some(start) = self
            .parts
            .lang
            .first_problem(editor.buffer().path(), line, last)
        else {
            return false;
        };
        let select = TextsMsg::select(editor, start, None, self.records());
        self.acted();
        self.send(select);

        true
    }

    /// Указатель двинулся: над подчёркнутым местом всплывает текст ошибки.
    pub(crate) fn point_problem(&mut self) {
        let over = self.pane_free() && self.parts.mouse.hovered_target() == Target::Text;
        let marked = match self.parts.mouse.tip() {
            Some(crate::paint::Tip::Problem { text, error }) => Some((text.to_string(), *error)),
            _ => None,
        };
        let tip = self
            .pointed(self.parts.mouse.at().y)
            .filter(|_| over && marked.is_none())
            .and_then(|cursor| {
                let editor = self.parts.texts.shown()?;
                // За концом строки указатель не над текстом; у пустой строки - одна ячейка,
                // там рисуется волна замечания к ней.
                if cursor.column >= editor.buffer().line_len(cursor.line).max(1) {
                    return None;
                }
                self.parts.lang.problems_at(editor.buffer().path(), cursor)
            })
            .or(marked);
        let at = (self.parts.mouse.at().x, self.parts.mouse.at().y + 4.0);
        if self.parts.lang.point_problem(tip, at) {
            self.redraw();
        }
    }
}

impl App {
    /// Текст вкладки `index` изменился или она открыта: проверка пойдёт, когда набор затихнет.
    pub(crate) fn check_soon(&mut self, index: usize) {
        let Some(editor) = self.parts.texts.at(self.parts.panes.get(index)) else {
            return;
        };
        let path = editor.buffer().path();
        (self.parts.lang).check_soon(&self.parts.config.settings().checks, path, Instant::now());
    }

    /// Набор в файлах `paths` затих: они проверяются одним заданием, правленые - по копии
    /// текста из редактора.
    pub(crate) fn check_due(&mut self, paths: Vec<PathBuf>) {
        let targets: Vec<checks::Target> = (paths.into_iter())
            .filter_map(|path| {
                let editor =
                    &self.parts.texts[&self.parts.panes[self.parts.panes.index_of(&path)?]];
                let text = editor.is_dirty().then(|| editor.buffer().snapshot());
                Some(checks::Target { path, text })
            })
            .collect();
        if !targets.is_empty() {
            self.run_checks(targets, false);
        }
    }

    /// Проверяет файлы области из настроек: изменённые в git (без git - правленые вкладки) или
    /// весь проект; правленые вкладки - по тексту из редактора. Файлы, которые выпали из
    /// области, теряют замечания.
    pub(crate) fn check_scope(&mut self) {
        if self.parts.config.settings().checks.is_empty() || !self.parts.files.has_project() {
            return;
        }
        let dirty: Vec<checks::Target> = (self
            .parts
            .texts
            .ordered(self.parts.panes.tabs())
            .into_iter())
        .filter(|editor| editor.is_dirty())
        .map(|editor| checks::Target {
            path: editor.buffer().path().to_owned(),
            text: Some(editor.buffer().snapshot()),
        })
        .collect();
        self.run_checks(dirty, true);
    }

    /// Ставит проверку файлов `targets` (при `whole` - ещё и всей области) в очередь рабочего
    /// потока; итог приходит событием `Checked`.
    pub(crate) fn run_checks(&mut self, targets: Vec<checks::Target>, whole: bool) {
        let settings = self.parts.config.settings();
        let scope = (
            self.parts.files.tree().root().to_owned(),
            settings.checks.clone(),
            !settings.whole_project,
        );
        self.parts
            .lang
            .run_checks(scope, (targets, whole), &self.proxy);
    }

    /// Замечания проверок пришли: файлы, чьи замечания сменились, сводятся заново.
    pub(crate) fn checked(&mut self, checked: CheckResults) {
        let touched = self.parts.lang.checked(checked, &self.parts.texts);
        self.remerge_many(touched.iter().map(PathBuf::as_path));
    }
}

impl App {
    /// Alt+Enter: спрашивает у сервера быстрые исправления у курсора показанной вкладки с
    /// замечаниями сервера под курсором. Сервер их не даёт - подсказка у курсора.
    pub(crate) fn offer_fixes(&mut self) {
        let index = self.parts.panes.active();
        let Some(editor) = self
            .parts
            .texts
            .at(self.parts.panes.get(index))
            .filter(|editor| editor.buffer().is_supported())
        else {
            return;
        };
        let language =
            (self.language(index)).filter(|&language| self.parts.lsp.fixes_offered(language));
        let Some(language) = language else {
            return self.nav_tip(t(Text::NothingToFix));
        };
        let mut question = Question::at(editor, language, Kind::Fixes(Vec::new()), editor.cursor());
        let (line, column) = question.position;
        let problems = self
            .parts
            .lang
            .served_at(&question.file, Cursor { line, column });
        question.kind = Kind::Fixes(problems);
        self.parts.lsp.put(question, editor.buffer(), false);
    }

    /// Ответ об исправлениях у места `at` файла `file` с номером текста `revision`: список
    /// выбора у курсора, даже из одного. Ответ о другом месте или тексте отбрасывается.
    pub(crate) fn answered_fixes(
        &mut self,
        (file, revision, at): FixesQuery,
        result: Vec<CodeActionOrCommand>,
    ) {
        if !self.still_at(&file, revision, Some(at)) {
            return;
        }
        let list = fixes(result);
        if list.is_empty() {
            return self.nav_tip(t(Text::NothingToFix));
        }
        // Даже одно исправление - пунктом списка: применяет его Enter, а не само нажатие.
        let Some(spot) = self.spot(at) else {
            return;
        };
        let rows = (list.iter())
            .map(|fix| Item {
                sign: Some(crate::paint::Sign::Warm(crate::paint::Icon::Bulb)),
                ..Item::plain(fix.title.clone(), "")
            })
            .collect();
        let kind = MenuKind::Fixes((file, revision, at), list);
        self.show_menu(Menu::new(spot, rows, kind));
    }

    /// Применяет исправление `fix`, спрошенное о месте `asking`; действие без правки сервер
    /// достраивает (`codeAction/resolve`).
    pub(crate) fn fix(&mut self, asking: FixesQuery, fix: Fix) {
        if let Some(edit) = &fix.action.edit {
            return self.apply_edit(&asking.0, asking.1, edit);
        }
        if let Some(language) = self.language(self.parts.panes.active()) {
            self.parts
                .lsp
                .resolve_fix(language, fix.action, (asking.0, asking.1));
        }
    }

    /// Достроенное сервером действие для файла `file` с номером текста `revision`.
    pub(crate) fn resolved(&mut self, file: PathBuf, revision: u64, action: Option<CodeAction>) {
        if let Some(edit) = action.and_then(|action| action.edit) {
            self.apply_edit(&file, revision, &edit);
        }
    }

    /// Показан файл `file` с текстом `revision`, а курсор (если `at`) - на том же месте.
    pub(crate) fn still_at(&self, file: &Path, revision: u64, at: Option<Cursor>) -> bool {
        self.parts.texts.shown().is_some_and(|editor| {
            let buffer = editor.buffer();

            buffer.path() == file
                && buffer.revision() == revision
                && at.is_none_or(|at| editor.cursor() == at)
        })
    }

    /// Правки `edit` показанного файла `file` с текстом `revision` - одним шагом отмены; правки
    /// других файлов не применяются.
    pub(crate) fn apply_edit(&mut self, file: &Path, revision: u64, edit: &WorkspaceEdit) {
        if !self.still_at(file, revision, None) {
            return;
        }
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let chars = |at: Cursor| lsp::cursor(editor.buffer(), at.line, at.column);
        let mut edits: Vec<(usize, (Cursor, Cursor, String))> = (text_edits(edit, &lsp::uri(file)))
            .into_iter()
            .map(|(start, end, text)| (chars(start), chars(end), text))
            .enumerate()
            .collect();
        // С конца к началу: правки на одном месте идут в порядке сервера.
        edits.sort_by_key(|(order, (start, ..))| std::cmp::Reverse((*start, *order)));
        let edits = edits.into_iter().map(|(_, edit)| edit).collect();
        self.apply_silently(Command::Amend(edits), ScrollAfter::Stay);
        self.redraw();
    }
}
