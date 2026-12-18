//! Вход `Texts`: обработчик сообщений и фактов, повтор и сброс; открытие текста - цель перехода,
//! поток чтения, восстановленный после сбоя текст, место прошлого закрытия, курсор на цели;
//! команда тексту и отказ в ней, переход к месту показанного, копия показа.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Buffer, Command, Cursor, Editor};

use crate::app::ask::PartAnswer;
use crate::app::{Cx, Fact, Fx, Layer, Layers, Part};
use crate::chrome::busy::msg::{BackgroundWork, BusyMsg};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::commands::{follow_cursor, reveal};
use crate::editor::panes::msg::{Keys, PanesMsg, PanesResume};
use crate::editor::texts::{Opening, Texts, msg};
use crate::files::disk::msg::DiskMsg;
use crate::history::msg::HistoryMsg;
use crate::text::Phrase;
use crate::viewers::ViewKind;
use msg::{Aim, CaretCause, How, TextsMsg, TextsResume, TextsState};
use pepe_lib::editor::jump::landing_top;
use pepe_lib::files::disk::save::{Stamp, stamp};
use pepe_lib::session::places::Placement;

impl Texts {
    /// Показать файл `path`: уход с показанного - в историю (`how.record`), клавиши - редактору
    /// (кроме предпросмотра поиска); открытый показывается вкладкой с курсором на `at`, иначе
    /// читается потоком. Цель перехода одна: прежнее недочитанное открытие её теряет.
    fn open(&mut self, path: PathBuf, at: Option<Aim>, how: How, cx: &mut Cx, fx: &mut Fx<Self>) {
        if how.record
            && let Some(editor) = self.shown()
        {
            let from = editor.buffer().path().to_owned();
            fx.to(HistoryMsg::Left(from, editor.cursor()));
        }
        if !how.peek {
            fx.to(PanesMsg::Focus(Keys::Editor));
        }
        self.peek = how.peek.then(|| path.clone());
        for (other, opening) in &mut self.opening {
            if *other != path {
                (opening.at, opening.how.aside) = (None, false);
            }
        }
        if self.get(&path).is_none() {
            return self.read(path, at, how, fx);
        }
        if let Some(aim) = at {
            self.aim(&path, aim);
            match self.shown.as_ref() == Some(&path) && !how.aside {
                true => {
                    self.show_caret(&path, aim.center, cx);
                    self.tell_caret(CaretCause::Command, cx, fx);
                }
                false => self.reveal = Some((path.clone(), aim.center)),
            }
        }
        fx.to(PanesMsg::Put {
            path,
            aside: how.aside,
            peek: how.peek,
            show: true,
            record: false,
            settled: self.opening.is_empty(),
        });
    }

    /// Файл `path` читается потоком; тот же путь уже читается - запоминается новое `how`.
    fn read(&mut self, path: PathBuf, at: Option<Aim>, how: How, fx: &mut Fx<Self>) {
        let (template, encoding) = (how.template.clone(), self.encodings.remove(&path));
        if (self.opening.insert(path.clone(), Opening { at, how })).is_some() {
            return;
        }
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::Opening,
            by: fx.by(),
        });
        let lost = TextsMsg::Loaded {
            path: path.clone(),
            read: Err(Phrase::ReadFailed(&path.display()).to_string()),
        };
        fx.background(
            "открытие файла",
            move || read(path, template, encoding),
            lost,
        );
    }

    /// Поток чтения ответил: нет открытия - ответ устарел; есть - текст встаёт (восстановленный
    /// после сбоя - вместо прочитанного), курсор - на цель, `Opened`, вкладка показывается.
    fn loaded(
        &mut self,
        path: PathBuf,
        read: Result<(Buffer, Option<Stamp>), String>,
        fx: &mut Fx<Self>,
    ) {
        let Some(Opening { at, how }) = self.opening.remove(&path) else {
            return;
        };
        fx.to(BusyMsg::End {
            work: BackgroundWork::Opening,
            by: fx.by(),
        });
        let (buffer, stamp) = match read {
            Ok(read) => read,
            Err(message) => return self.not_loaded(path, message, fx),
        };
        fx.to(DiskMsg::Stamp {
            path: path.clone(),
            stamp,
        });
        if self.get(&path).is_some() {
            return fx.to(PanesMsg::Put {
                path,
                aside: how.aside,
                peek: how.peek,
                show: true,
                record: !how.skip_history,
                settled: self.opening.is_empty(),
            });
        }
        log!(
            "открыт {}{}",
            path.display(),
            if buffer.is_supported() {
                ""
            } else {
                " (не текст)"
            }
        );
        self.add(Editor::new(buffer));
        if let Some(text) = self.rescued.remove(&path) {
            self.replace_text(&path, text);
        }
        if let Some(aim) = at {
            self.aim(&path, aim);
            self.reveal = Some((path.clone(), aim.center));
        }
        let doc = self.doc(&self[path.as_path()]);
        self.told.insert(path.clone(), doc.revision);
        self.fresh = Some((path.clone(), doc.revision, at));
        fx.fact(Fact::Opened(doc));
        fx.to(PanesMsg::Put {
            path: path.clone(),
            aside: how.aside,
            peek: how.peek,
            show: true,
            record: !how.skip_history,
            settled: self.opening.is_empty(),
        });
    }

    /// Файл `path` не открылся: `OpenFailed`, ошибка - в строку статуса.
    fn not_loaded(&mut self, path: PathBuf, message: String, fx: &mut Fx<Self>) {
        self.rescued.remove(&path);
        fx.fact(Fact::OpenFailed(path));
        fx.to(NoticeMsg::Fail(message));
    }

    /// Вкладки прошлого сеанса: окно пустое (текстов нет, ничего не открывается) - раскладка
    /// панелей, показанная и доля сеанса, иначе только порядок; кодировки и перенос - свои;
    /// каждый файл открывается без истории.
    fn resume(&mut self, resume: TextsResume, cx: &mut Cx, fx: &mut Fx<Self>) {
        let TextsResume { tabs, sides, .. } = &resume;
        let all: Vec<PathBuf> = tabs.iter().chain(sides).cloned().collect();
        let panes = match self.list.is_empty() && self.opening.is_empty() {
            true => PanesResume {
                tabs: resume.tabs,
                sides: resume.sides,
                shown: resume.shown,
                other: resume.other,
                share: resume.share,
            },
            false => PanesResume {
                tabs: all.clone(),
                sides: Vec::new(),
                shown: None,
                other: None,
                share: None,
            },
        };
        if !all.is_empty() {
            fx.to(PanesMsg::Resume(panes));
        }
        self.encodings = resume.encodings;
        self.wrapped.extend(resume.wraps);
        for path in all {
            self.open(path, None, How::quiet(), cx, fx);
        }
    }

    /// Восстановленный после сбоя текст `text` файла `path`: открытый - заменяется, иначе ждёт
    /// чтения.
    fn rescue(&mut self, path: PathBuf, text: String, cx: &Cx, fx: &mut Fx<Self>) {
        if self.get(&path).is_none() {
            self.rescued.insert(path, text);
            return;
        }
        if self.replace_text(&path, text) {
            self.announce(&[path], fx);
            self.tell_caret(CaretCause::Command, cx, fx);
            fx.redraw();
        }
    }

    /// Место прошлого закрытия только что открытого текста; цель перехода важнее его курсора.
    fn place(
        &mut self,
        path: &Path,
        revision: u64,
        placement: &Placement,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let Some((_, _, at)) =
            (self.fresh).take_if(|(fresh, known, _)| fresh == path && *known == revision)
        else {
            return;
        };
        let Some(editor) = self
            .get_mut(path)
            .filter(|editor| editor.buffer().revision() == revision)
        else {
            return;
        };
        placement.put(editor);
        if let Some(aim) = at {
            self.aim(path, aim);
        }
        self.tell_caret(CaretCause::Command, cx, fx);
    }

    /// Проект закрывается: открытия отменены, все тексты закрыты, показанные - последними.
    fn close_all(&mut self, fx: &mut Fx<Self>) {
        for _ in self.opening.drain() {
            fx.to(BusyMsg::End {
                work: BackgroundWork::Opening,
                by: fx.by(),
            });
        }
        self.rescued.clear();
        (self.fresh, self.reveal) = (None, None);
        let shown = [self.shown.clone(), self.other.clone()];
        let mut paths: Vec<PathBuf> = (self.iter())
            .map(|editor| editor.buffer().path().to_owned())
            .filter(|path| !shown.contains(&Some(path.clone())))
            .collect();
        paths.extend(shown.into_iter().flatten());
        for path in &paths {
            self.close(path, fx);
        }
    }

    /// Открытие предпросмотра поиска с путём `under` или под ним (`None` - любое) отменено.
    fn drop_peek(&mut self, under: Option<&Path>, fx: &mut Fx<Self>) {
        let before = self.opening.len();
        let dropped = |path: &Path| under.is_none_or(|under| path.starts_with(under));
        (self.opening).retain(|path, opening| !(opening.how.peek && dropped(path)));
        for _ in self.opening.len()..before {
            fx.to(BusyMsg::End {
                work: BackgroundWork::Opening,
                by: fx.by(),
            });
        }
    }

    /// Сброшен `Search`: текст, открытый предпросмотром поиска, без правок закрывается, с правками
    /// остаётся обычным; открытия предпросмотра отменяются.
    fn drop_search_peek(&mut self, fx: &mut Fx<Self>) {
        if let Some(path) = self.peek.take()
            && self.get(&path).is_some_and(|editor| !editor.is_dirty())
        {
            self.close(&path, fx);
        }
        self.drop_peek(None, fx);
    }

    /// Переход к месту показанного текста `path` номера `revision`.
    fn select(&mut self, select: TextsMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        let TextsMsg::Select {
            path,
            revision,
            from,
            to,
            center,
            record,
            row,
        } = select
        else {
            return;
        };
        let Some(editor) = (self.shown()).filter(|editor| {
            editor.buffer().path() == path && editor.buffer().revision() == revision
        }) else {
            return;
        };
        if record {
            fx.to(HistoryMsg::Left(path.clone(), editor.cursor()));
        }
        self.stop_scrolling();
        let editor = &mut self[path.as_path()];
        editor.apply(Command::Place {
            cursor: from,
            select: false,
        });
        if let Some(to) = to {
            editor.apply(Command::Place {
                cursor: to,
                select: true,
            });
        }
        match row {
            Some(row) => {
                let start = editor.row_at(from) as f64;
                editor.apply(Command::Scroll(start - row as f64 - editor.top()));
                editor.apply(Command::Shift(-editor.left()));
            }
            None => self.show_caret(&path, center, cx),
        }
        self.tell_caret(CaretCause::Command, cx, fx);
        fx.redraw();
    }

    /// Курсор текста `path` - на цель `aim` (`utf16` - позиция от языкового сервера).
    fn aim(&mut self, path: &Path, aim: Aim) {
        let Some(editor) = self.get_mut(path) else {
            return;
        };
        let at = |cursor: Cursor| match aim.utf16 {
            true => pepe_lib::lsp::cursor(editor.buffer(), cursor.line, cursor.column),
            false => cursor,
        };
        let (start, end) = (at(aim.start), aim.end.map(at));
        editor.apply(Command::Place {
            cursor: start,
            select: false,
        });
        if let Some(end) = end {
            editor.apply(Command::Place {
                cursor: end,
                select: true,
            });
        }
    }

    /// Область показанного текста `path` - к курсору: строка - в середину при `center`, иначе
    /// только если её не видно; по горизонтали - к курсору.
    fn show_caret(&mut self, path: &Path, center: bool, cx: &mut Cx) {
        let (scale, pane) = (cx.geometry.scale as f32, cx.geometry.pane.0);
        let cell = cx.measure.cell_width(scale);
        let page = crate::paint::page(pane.height, scale);
        let Some(editor) = self.get_mut(path) else {
            return;
        };
        let last = editor.rows().saturating_sub(1) as f64;
        let row = editor.row_at(editor.cursor());
        let follow = follow_cursor(row as f64, editor.top(), last, page as f64, 0.0);
        editor.apply(Command::Scroll(follow));
        if let Some(top) = landing_top(row, editor.rows(), page, editor.top(), center) {
            editor.apply(Command::Scroll(top - editor.top()));
        }
        let width = (pane.right() - pane.left) as usize;
        let columns = crate::paint::text_columns(width, scale, cell, editor);
        let column = crate::paint::cursor_column(editor);
        editor.apply(Command::Shift(reveal(
            column,
            column + 1.0,
            editor.left(),
            columns,
        )));
    }

    /// Текст `path` целиком заменяется на `text`, курсор - в начало; `false` - файл не текста.
    fn replace_text(&mut self, path: &Path, text: String) -> bool {
        let Some(editor) = (self.get_mut(path)).filter(|editor| editor.buffer().is_supported())
        else {
            return false;
        };
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert(text));
        let cursor = Cursor { line: 0, column: 0 };
        editor.apply(Command::Place {
            cursor,
            select: false,
        });

        true
    }
}

impl Texts {
    /// Показ сменился (`Shown`): копия; другой показанный текст - доезды стоят, прокрутка полосы
    /// считается от него, его курсор - факт `Caret`.
    fn shown_changed(
        &mut self,
        shown: &Option<PathBuf>,
        other: &Option<PathBuf>,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        if (&self.shown, &self.other) == (shown, other) {
            return;
        }
        let moved = self.shown != *shown;
        (self.shown, self.other) = (shown.clone(), other.clone());
        self.stop_scrolling();
        if !moved {
            return;
        }
        if let Some((path, center)) = self.reveal.take()
            && Some(&path) == shown.as_ref()
        {
            self.show_caret(&path, center, cx);
        }
        self.seen_top = self.shown().map_or(0.0, Editor::top);
        (self.scrolled, self.grip) = (None, None);
        self.tell_caret(CaretCause::Command, cx, fx);
    }

    /// Все открытые тексты и курсор показанного.
    fn state(&self) -> TextsState {
        let caret =
            (self.last_caret.clone()).filter(|caret| Some(&caret.path) == self.shown.as_ref());

        TextsState {
            docs: self.iter().map(|editor| self.doc(editor)).collect(),
            caret,
        }
    }
}

/// Имя срока в трассе.
const FADE_DEADLINE: &str = "угасание полосы прокрутки";

impl crate::app::Component for Texts {
    const PART: crate::app::Part = crate::app::Part::Texts;
    type Msg = TextsMsg;
    type Answer = PartAnswer;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.languages = cx.settings.languages;
        match msg {
            TextsMsg::Open { path, at, how } => self.open(path, at, how, cx, fx),
            TextsMsg::Loaded { path, read } => self.loaded(path, read, fx),
            TextsMsg::Place {
                path,
                revision,
                placement,
            } => self.place(&path, revision, &placement, cx, fx),
            TextsMsg::Rescued { path, text } => self.rescue(path, text, cx, fx),
            TextsMsg::Apply {
                on,
                command,
                scroll,
            } => self.edit(on, command, scroll, cx, fx),
            press @ (TextsMsg::Press { .. } | TextsMsg::DragTo { .. }) => self.press(press, cx, fx),
            TextsMsg::Thumb { y, grab } => self.thumb(y, grab, cx, fx),
            TextsMsg::ContextMenu { at, pointed } => self.context_menu(at, pointed, cx, fx),
            TextsMsg::Inlays {
                path,
                revision,
                list,
            } => self.inlays(path, revision, list, fx),
            TextsMsg::Blocks {
                path,
                revision,
                blocks,
                shape,
            } => self.blocks((path, revision), blocks, shape, cx, fx),
            TextsMsg::Reload {
                path,
                revision,
                buffer,
                force,
            } => self.reload(&path, revision, buffer, force, fx),
            TextsMsg::Hold { path, hold, by } => match hold {
                true => _ = self.held.insert(path, by),
                false => _ = self.held.remove(&path),
            },
            TextsMsg::Write(scope) => self.write(scope, fx),
            TextsMsg::Saved(done) => self.saved(done, fx),
            TextsMsg::Append { path, text } => self.append(&path, text, cx, fx),
            TextsMsg::Slide { path, columns } => self.slide(&path, columns, cx, fx),
            select @ TextsMsg::Select { .. } => self.select(select, cx, fx),
            TextsMsg::Close { paths } => self.close_asking(paths, fx),
            TextsMsg::Drop(paths) => paths.iter().for_each(|path| self.close(path, fx)),
            TextsMsg::DropClean { under } => {
                let clean: Vec<PathBuf> = (self.iter())
                    .filter(|editor| !editor.is_dirty())
                    .map(|editor| editor.buffer().path().to_owned())
                    .filter(|path| path.starts_with(&under))
                    .collect();
                for path in &clean {
                    self.close(path, fx);
                }
                self.drop_peek(Some(&under), fx);
            }
            TextsMsg::Exchange(exchange) => self.exchange(exchange, cx, fx),
            TextsMsg::Wrap => self.flip_wrap(cx, fx),
            TextsMsg::Answered(ticket, answer) => self.answered(ticket, answer, cx, fx),
            TextsMsg::Keep { asker } => fx.answer(asker, PartAnswer::Part(self.session_part())),
            TextsMsg::Resume(resume) => self.resume(resume, cx, fx),
        }
    }

    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.languages = cx.settings.languages;
        match fact {
            Fact::Shown {
                path,
                other,
                covered,
            } => {
                self.covered = *covered;
                self.shown_changed(path, other, cx, fx);
            }
            Fact::Frame => self.lay(cx),
            Fact::Moved(old, new) => self.moved(old, new, fx),
            Fact::ProjectClosing => self.close_all(fx),
            Fact::Reset(part) => {
                self.forget(*part);
                if *part == Part::Search {
                    self.drop_search_peek(fx);
                }
                self.grip = self.grip.filter(|_| *part != Part::Mouse);
            }
            _ => {}
        }
    }

    /// Файл читается - клавиши правки ждут; показан текст - редактор, у него несколько
    /// курсоров - слой курсоров.
    fn layers(&self) -> Layers {
        let carets = (self.shown.as_ref()).is_some_and(|path| {
            self.get(path)
                .is_some_and(|editor| editor.caret_count() > 1)
        });
        let layers = [
            (!self.opening.is_empty(), Layer::Opening),
            (self.shown.is_some(), Layer::Editor),
            (carets, Layer::Carets),
        ];

        (layers.into_iter())
            .filter(|(on, _)| *on)
            .fold(Layers::default(), |all, (_, layer)| all.with(layer))
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, fx: &mut Fx<Self>) {
        fx.fact(Fact::Resynced(self.state()));
    }

    /// Начало угасания полосы прокрутки.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.fade_due.map(|at| (at, FADE_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.fade_due = None;
        fx.redraw();
    }

    /// Доезды прокрутки останавливаются, открытия и вопросы `Board` забываются; тексты с
    /// отменой остаются.
    fn reset_after_panic(&mut self) {
        (self.scroll_target, self.fade_due) = (None, None);
        (self.asked, self.peek) = (Default::default(), None);
        self.opening.clear();
        self.rescued.clear();
        (self.fresh, self.reveal) = (None, None);
        self.scroller.stop();
        self.horizontal_scroller.stop();
    }
}

/// Тело потока чтения: несуществующий файл создаётся с `template`; отметка диска - до чтения:
/// изменение за время чтения будет замечено позже.
fn read(
    path: PathBuf,
    template: Option<String>,
    encoding: Option<pepe_core::Encoding>,
) -> TextsMsg {
    let created = template.map_or(Ok(()), |template| {
        pepe_lib::editor::tabs::create(&path, &template)
    });
    let known = stamp(&path);
    let read = created
        .and_then(|()| ViewKind::read(&path, encoding))
        .map(|buffer| (buffer, known))
        .map_err(|error| format!("{}: {error}", path.display()));

    TextsMsg::Loaded { path, read }
}
