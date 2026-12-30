//! Команды тексту: правки, движение курсора, переходы и перенос строк.

use crate::panes::view::search_preview_text;
use std::path::{Path, PathBuf};

use pepe_core::{Command, CommentMarks, Motion, Snapshot, TextPosition};
use pepe_lib::keymap::edit;
use pepe_ui::text::UiText;

use super::{
    Texts,
    msg::{CommandKind, JumpCause, JumpTarget, TextsEvent},
    open::{OpenText, ScrollMode},
    view::LineGaps,
};
use crate::{
    changes::msg::ChangesMsg,
    config::view::Languages,
    exec::{
        Cx, ViewReader,
        input::{HitSpot, KeyAction, Preedit},
        view::{Area, AreaId, AreaKey, AreaKind, EDITOR, Stack},
    },
    hints::view::InlayHints,
    panes::view::{ShownFiles, text_area},
    symbol_rename::msg::{RestoreRequest, SymbolRenameMsg},
};

/// Текст, в котором рисуется курсор. Если открыт предпросмотр поверх вкладок, это его текст, но
/// только пока клавиши принимает он. Без предпросмотра это вкладка активной панели. Под затемнением
/// такого текста нет.
#[derive(PartialEq)]
pub(super) struct CaretTarget<'a> {
    pub(super) path: &'a PathBuf,
    pub(super) in_preview: bool,
}

pub(super) fn caret_target<'a>(views: &ViewReader<'a>) -> Option<CaretTarget<'a>> {
    if let Some(path) = search_preview_text(views) {
        let is_focused = views.read::<Stack>(&())?.focused_area == text_area(path.clone());

        return is_focused.then_some(CaretTarget {
            path,
            in_preview: true,
        });
    }
    // Затемнение кладёт окошко поиска по проекту; экран настроек лежит поверх текста и его не
    // прячет.
    let is_backdrop = |area: &AreaKey| {
        let view = views.read::<Area>(area);

        area.area == AreaId::Backdrop && view.is_some_and(|view| view.kind == AreaKind::Backdrop)
    };
    if views.read::<Stack>(&())?.order.iter().any(is_backdrop) {
        return None;
    }
    let path = views.read::<ShownFiles>(&())?.active()?;

    Some(CaretTarget {
        path,
        in_preview: false,
    })
}

/// Рисуется ли курсор в `target`: клавиши принимает он сам или строка ввода, взявшая их у
/// редактора.
pub(super) fn shows_caret(target: &CaretTarget, views: &ViewReader) -> bool {
    let stack = views.read::<Stack>(&());

    target.in_preview || stack.is_none_or(|stack| *stack.focus_without_input() == EDITOR)
}

/// Лежит ли поверх текста окошко, которое его закрывает: экран настроек или поиск по проекту.
/// Предпросмотр самого поиска виден.
pub(super) fn is_covered(views: &ViewReader) -> bool {
    let is_backdrop = |area: &AreaKey| {
        let view = views.read::<Area>(area);

        view.is_some_and(|view| view.kind == AreaKind::Backdrop)
    };
    let stack = views.read::<Stack>(&());

    stack.is_some_and(|stack| stack.order.iter().any(is_backdrop))
        && search_preview_text(views).is_none()
}

/// Знаки комментария в файле `path` с текстом `text`; они есть и при выключенном языке.
pub(super) fn comment_marks(
    path: &Path,
    text: &Snapshot,
    views: &ViewReader,
) -> Option<CommentMarks> {
    let languages = views.read::<Languages>(&())?.files().chain_of(path, text)?;

    languages.main().comment_marks()
}

/// Команда тексту для действия и прокрутка после неё; `page` - рядов на странице.
pub(super) fn command_for(action: KeyAction, page: f64) -> Option<(Command, ScrollMode)> {
    let turn_page = |row_count: f64, select| {
        let motion = Motion::Lines(row_count as isize);

        Some((
            Command::Move { motion, select },
            ScrollMode::Page(row_count),
        ))
    };
    match action {
        KeyAction::CommonCancel => Some((Command::SingleCaret, ScrollMode::Reveal)),
        KeyAction::CaretPageUp => turn_page(-page, false),
        KeyAction::CaretPageDown => turn_page(page, false),
        KeyAction::CaretPageUpSelect => turn_page(-page, true),
        KeyAction::CaretPageDownSelect => turn_page(page, true),
        KeyAction::EditSelectAll => Some((Command::SelectAll, ScrollMode::Stay)),
        _ => Some((edit(action)?, ScrollMode::Reveal)),
    }
}

impl Texts {
    /// Выполняет команду и прерывает плавную прокрутку. Текст, о котором открыт вопрос о диске, не
    /// правится.
    pub(super) fn run(
        &mut self,
        path: &PathBuf,
        command: Command,
        scroll_mode: ScrollMode,
        cx: &mut Cx<Self>,
    ) {
        self.run_command(path, command, (scroll_mode, false), cx);
    }

    /// Выполняет команду; `is_jump` - она ставит курсор на место перехода.
    fn run_command(
        &mut self,
        path: &PathBuf,
        command: Command,
        (scroll_mode, is_jump): (ScrollMode, bool),
        cx: &mut Cx<Self>,
    ) {
        if command.changes_text() && Self::refuse_edit(path, UiText::EditNotEditable, cx) {
            return;
        }
        let is_redo = matches!(command, Command::Redo);
        if (is_redo || matches!(command, Command::Undo))
            && let Some(group) = (self.open_texts.get(path)).and_then(|it| it.shared_edit(is_redo))
        {
            return cx.send(SymbolRenameMsg::Restore(RestoreRequest {
                group,
                path: path.clone(),
                is_redo,
            }));
        }
        self.apply_command(path, command, (scroll_mode, is_jump), cx);
    }

    /// Правит текст, если его ревизия всё ещё `revision`, и запоминает, что правка общая.
    pub(super) fn edit_together(
        &mut self,
        path: &PathBuf,
        (revision, command): (u64, Command),
        group: u64,
        cx: &mut Cx<Self>,
    ) {
        let is_current = |it: &OpenText| it.editor().buffer().revision() == revision;
        if !self.open_texts.get(path).is_some_and(is_current) {
            return;
        }
        self.apply_command(path, command, (ScrollMode::Stay, false), cx);
        if let Some(open_text) = self.open_texts.get_mut(path, cx)
            && open_text.editor().buffer().revision() != revision
        {
            let state = open_text.editor().state();
            open_text.shared_edits.push((group, state));
        }
    }

    /// Отменяет или возвращает свою часть общей правки. Если после неё текст правили, история её
    /// не вернёт, и об этом узнаёт `SymbolRename`.
    pub(super) fn undo_together(&mut self, request: RestoreRequest, cx: &mut Cx<Self>) {
        let Some(open_text) = self.open_texts.get(&request.path) else {
            return;
        };
        let is_next = open_text.shared_edit(request.is_redo) == Some(request.group);
        if !is_next || Self::is_read_only(&request.path, cx) {
            return cx.send(SymbolRenameMsg::RestoreEdited(request));
        }
        let command = match request.is_redo {
            true => Command::Redo,
            false => Command::Undo,
        };
        self.apply_command(&request.path, command, (ScrollMode::Reveal, false), cx);
    }

    fn apply_command(
        &mut self,
        path: &PathBuf,
        command: Command,
        (scroll_mode, is_jump): (ScrollMode, bool),
        cx: &mut Cx<Self>,
    ) {
        let (rect, command_kind) = (Self::text_rect(path, cx), CommandKind::from(&command));
        let mut is_rewrapped = false;
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            let old_revision = open_text.editor().buffer().revision();
            open_text.stop_animations(cx.now);
            open_text.apply(command);
            // От числа строк зависит ширина колонки номеров, а от неё - ширина переноса.
            let visible_size = rect.map(|rect| open_text.visible_size(rect, &cx.views()));
            if let Some(visible_size) = visible_size
                .filter(|visible_size| visible_size.wrap_width != open_text.editor().wrap_width())
            {
                open_text.apply(visible_size.wrap_command());
                is_rewrapped = true;
            }
            open_text.apply_scroll_mode(scroll_mode, visible_size, cx.now);
            for head in open_text.take_unfolded() {
                cx.send(ChangesMsg::Unfolded(path.clone(), head));
            }
            open_text.temporary &= open_text.editor().buffer().revision() == old_revision;
            // Предпросмотр сам показывает нужное место: команды пользователя тут не было.
            if !matches!(scroll_mode, ScrollMode::UpperThird) {
                let path = path.clone();
                cx.emit(TextsEvent::CommandDone {
                    path,
                    command_kind,
                    is_jump,
                });
            }
        }
        if is_rewrapped {
            self.wrap_rest(path, cx);
        }
    }

    /// Показывает у курсора неподтверждённый текст IME; пустой - перестаёт показывать. В тексте,
    /// который не правится, его нет.
    pub(super) fn compose(&mut self, path: &PathBuf, preedit: Preedit, cx: &mut Cx<Self>) {
        let is_shown = !preedit.text.is_empty() && !Self::is_read_only(path, cx);
        let rect = Self::text_rect(path, cx);
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            open_text.preedit = is_shown.then_some(preedit);
            if open_text.preedit.is_some() {
                let visible_size = rect.map(|rect| open_text.visible_size(rect, &cx.views()));
                open_text.stop_animations(cx.now);
                open_text.apply_scroll_mode(ScrollMode::Reveal, visible_size, cx.now);
            }
        }
    }

    /// Берёт опубликованные подсказки в коде, если они посчитаны для нынешнего текста. Если их не
    /// публикуют, убирает.
    pub(super) fn update_inlays(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(revision) = self
            .open_texts
            .get(path)
            .map(|it| it.editor().buffer().revision())
        else {
            return;
        };
        let inlays = match cx.read::<InlayHints>(path) {
            Some(hints) if hints.revision != revision => return,
            Some(hints) => hints.list.to_vec(),
            None => Vec::new(),
        };
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            open_text.apply(Command::Inlays(inlays));
        }
    }

    /// Берёт опубликованные промежутки между строками, если они посчитаны для нынешнего текста.
    pub(super) fn update_gaps(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(open_text) = self.open_texts.get(path) else {
            return;
        };
        let revision = open_text.editor().buffer().revision();
        let views = cx.views();
        let ids = views.ids::<LineGaps>().filter(|(_, it)| it == path);
        let line_gaps: Vec<_> = ids.filter_map(|id| views.read::<LineGaps>(id)).collect();
        if line_gaps.iter().any(|it| it.revision != revision) {
            return;
        }
        let revealed = line_gaps.iter().find(|it| it.is_revealed);
        let revealed = revealed.and_then(|it| it.gaps.first()).copied();
        let gaps = line_gaps.iter().flat_map(|it| it.gaps.iter().copied());
        let (gaps, now) = (gaps.collect(), cx.now);
        let folds: Vec<_> = (line_gaps.iter())
            .flat_map(|it| it.folds.iter().copied())
            .collect();
        let old_line_count = line_gaps.iter().find_map(|it| it.old_line_count);
        let gap_columns = line_gaps.iter().map(|it| it.columns).max();
        // Окошко изменения показывает себя само, а сравнение раздвигает и сворачивает строки вокруг
        // места, на которое уже перешли.
        let is_around_landing = line_gaps.iter().any(|it| !it.is_revealed);
        let is_new = revealed.is_some_and(|gap| !open_text.editor().gaps().contains(&gap));
        let visible_size = self.visible_size(path, cx);
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            let is_changed = open_text.set_line_gaps(old_line_count, folds, gaps, now);
            open_text.gap_columns = gap_columns.unwrap_or(0);
            if let Some((gap, visible_size)) = revealed.filter(|_| is_new).zip(visible_size) {
                open_text.reveal_gap(gap, visible_size, now);
            }
            if is_changed && is_around_landing {
                open_text.land_again(visible_size, now);
            }
        }
    }

    /// Выполняет команду от клавиши. Выделение мышью прерывается: курсор ушёл из-под указателя.
    pub(super) fn run_key_command(
        &mut self,
        path: &PathBuf,
        command: Command,
        scroll_mode: ScrollMode,
        cx: &mut Cx<Self>,
    ) {
        let captured_spot = cx.views().captured_source(&text_area(path.clone()));
        if captured_spot.is_some_and(HitSpot::is_text) {
            cx.release_pointer();
        }
        self.run(path, command, scroll_mode, cx);
    }

    /// Выделяет строку `line` целиком, не прокручивая текст.
    pub(super) fn select_line(&mut self, path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(open_text) = self.open_texts.get(path) else {
            return;
        };
        let line_len = open_text.editor().buffer().line_len(line);
        for (column, select) in [(0, false), (line_len, true)] {
            let caret_position = TextPosition { line, column };
            self.run(
                path,
                Command::SetCaret {
                    caret_position,
                    select,
                },
                ScrollMode::Stay,
                cx,
            );
        }
    }

    /// Переключает перенос строк у текста с курсором.
    pub(super) fn toggle_wrap(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = caret_target(&cx.views()).map(|target| target.path.clone()) else {
            return;
        };
        if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
            open_text.wraps = Some(!open_text.is_wrapped(&cx.views()));
            // Без переноса рядов меньше: у конца текста верх сдвигается, и курсор не должен уйти.
            self.update_layout(&path, true, cx);
        }
    }

    /// Файл активной вкладки и курсор в нём.
    fn current_location(&self, cx: &Cx<Self>) -> Option<(PathBuf, TextPosition)> {
        let path = cx.read::<ShownFiles>(&())?.active()?;

        Some((
            path.clone(),
            self.open_texts.get(path)?.editor().caret_position(),
        ))
    }

    /// Переходит к файлу `path`, а если есть `target` - к месту в нём. Предпросмотр (`for_preview`)
    /// показывает это место на трети высоты.
    pub(super) fn jump(
        &mut self,
        path: &PathBuf,
        (target, for_preview): (Option<JumpTarget>, bool),
        cause: JumpCause,
        cx: &mut Cx<Self>,
    ) {
        let from = self.current_location(cx);
        let to = target.and_then(|target| {
            let center = target.center;
            let scroll_mode = match for_preview {
                true => ScrollMode::UpperThird,
                false => ScrollMode::JumpTo { center },
            };

            self.go_to(path, target, scroll_mode, cx)
        });
        cx.emit(TextsEvent::Jumped {
            path: path.clone(),
            from,
            to,
            cause,
        });
    }

    /// Ставит курсор на место `target`; возвращает это место в тексте.
    fn go_to(
        &mut self,
        path: &PathBuf,
        target: JumpTarget,
        scroll_mode: ScrollMode,
        cx: &mut Cx<Self>,
    ) -> Option<TextPosition> {
        let buffer = self.open_texts.get(path)?.editor().buffer();
        let to_buffer_position = |at: TextPosition| match target.utf16 {
            true => pepe_lib::lsp::position_in_buffer(buffer, at.line, at.column),
            false => at,
        };
        let (position, end) = (
            to_buffer_position(target.at),
            target.end.map(to_buffer_position),
        );
        let set_caret = |caret_position, select| Command::SetCaret {
            caret_position,
            select,
        };
        match end {
            Some(end) => {
                let start_scroll_mode = match scroll_mode {
                    ScrollMode::UpperThird => scroll_mode,
                    _ => ScrollMode::Stay,
                };
                self.run_command(
                    path,
                    set_caret(position, false),
                    (start_scroll_mode, true),
                    cx,
                );
                self.run_command(path, set_caret(end, true), (scroll_mode, true), cx);
            }
            None => self.run_command(path, set_caret(position, false), (scroll_mode, true), cx),
        }

        Some(position)
    }
}
