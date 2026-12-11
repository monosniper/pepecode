//! Маршрутизация к переносу файлов: протяжка в дереве, вырезание и вставка, отмена действий с файлами.

use crate::chrome::busy::msg::BusyMsg;
use crate::chrome::notice::msg::NoticeMsg;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use crate::{
    app::App,
    chrome::status::BackgroundWork,
    files::{
        commands::{Dropped, Undo},
        file_moves::{SCROLL_STEP, Transfer, check, drop_dir, plan, transfer_one},
        file_ops::FileOpResult,
        file_undo::{UndoOutcome, run},
    },
    frame::derive::{layout, scale},
    infra::util::name,
    paint,
    paint::Target,
    text::{Phrase, Text, t},
};

impl App {
    /// Нажатие строки `row` без Ctrl и Shift: строка выбирается (среди нескольких выделенных -
    /// при отпускании), выделенное можно протянуть; каталог и файл открываются при отпускании.
    pub(crate) fn press_row(&mut self, row: usize) {
        let from = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        self.parts.files.press_row(row, from);
    }

    /// Нажатые строки идут за указателем: дальше порога начинается протяжка, папка броска
    /// следует за указателем.
    pub(crate) fn pull_tree(&mut self) {
        let at = self.parts.mouse.window();
        let far = self.surface.as_ref().map_or(1.0, |surface| {
            f64::from(scale(&self.parts, surface.window())) * crate::editor::panes::TAB_DRAG_START
        });
        let copy = self.parts.mouse.modifiers().control_key();
        let dir = drop_dir(
            self.parts.files.tree(),
            self.parts.mouse.hovered_target(),
            self.parts.mouse.zone(),
        )
        .filter(|_| !self.parts.prompt.listing());
        let over = match self.parts.mouse.hovered_target() {
            Target::Row(row) => Some(row),
            _ => None,
        };
        let pulled = self
            .parts
            .files
            .pull(((at.x, at.y), far), (dir, over, copy), Instant::now());
        let Some((moving, begun)) = pulled else {
            return;
        };
        if moving {
            self.redraw();
        }
        if begun {
            self.update_cursor_icon();
        }
    }

    /// Отпускание кнопки: без протяжки нажатая строка раскрывается или открывается, после
    /// протяжки выделенное ложится в папку под указателем; с Ctrl - копией.
    pub(crate) fn drop_tree(&mut self) {
        match self.parts.files.drop_rows() {
            None => {}
            Some(Dropped::Click { row, keep }) => {
                if row < self.parts.files.tree().nodes().len() {
                    if keep {
                        self.parts.files.select(row);
                    }
                    self.enter(row);
                }
                self.redraw();
            }
            Some(Dropped::Moved { paths, target }) => {
                self.update_cursor_icon();
                self.redraw();
                if let Some(dir) = target {
                    self.transfer(paths, dir, self.parts.mouse.modifiers().control_key());
                }
            }
        }
    }

    /// Esc или уход указателя из окна: протяжка строк отменяется, ничего не переносится.
    pub(crate) fn cancel_tree_drag(&mut self) -> bool {
        let moving = self.parts.files.cancel_drag();
        if moving {
            self.update_cursor_icon();
            self.redraw();
        }

        moving
    }

    /// Шаг прокрутки дерева, пока при протяжке строк указатель у верхнего или нижнего края
    /// дерева. Возвращает, нужен ли следующий кадр.
    pub(crate) fn tree_drag_scroll(&mut self, now: Instant) -> bool {
        let Some(surface) = self
            .surface
            .as_ref()
            .filter(|_| self.parts.files.tree_dragging())
        else {
            return false;
        };
        let window = surface.window();
        let scale = scale(&self.parts, window);
        let panel = layout(&self.parts, window).panel;
        let row = f64::from(paint::row_height(scale) as u32);
        let page = self.tree_page();
        let head = match self.parts.files.has_project() {
            true => paint::footer_height(scale),
            false => 0,
        };
        let top = (panel.top + head) as f64;
        let (x, y) = (
            self.parts.mouse.window().x,
            self.parts.mouse.window().y - top,
        );
        let inside = (panel.left as f64..(panel.left + panel.width) as f64).contains(&x);
        let speed = match inside {
            true => crate::editor::pointer::drag_speed(y, row, page * row - row, row),
            false => 0.0,
        };
        self.parts
            .files
            .drag_scroll(speed, now, (SCROLL_STEP, page))
    }

    /// Ctrl+C и Ctrl+X (`cut`) в дереве: выделенное запоминается до вставки.
    pub(crate) fn clip_files(&mut self, cut: bool) {
        let paths: Vec<PathBuf> = (self.parts.files.tree().marked().iter())
            .map(|node| node.path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        self.parts.file_ops.clip(paths, cut);
        let paste = self.painter.key(pepe_ui::keys::Act::EditPaste);
        let clipped = Phrase::Clipped {
            cut,
            count,
            paste: &paste,
        };
        self.send(NoticeMsg::Show(clipped.to_string()));
    }

    /// Ctrl+V в дереве: скопированное ложится копией, вырезанное переносится в выбранную
    /// папку (папку выбранного файла, корень).
    pub(crate) fn paste_files(&mut self) {
        let Some((paths, cut)) = self.parts.file_ops.take_clip() else {
            let nothing = Phrase::NothingToPaste {
                copy: &self.painter.key(pepe_ui::keys::Act::EditCopy),
                cut: &self.painter.key(pepe_ui::keys::Act::EditCut),
            };
            return self.send(NoticeMsg::Show(nothing.to_string()));
        };
        let dir = self.parts.files.base();
        self.transfer(paths, dir, !cut);
    }

    /// Переносит или копирует (`copy`) пути `from` в папку `dir`: перетаскивание, вставка и
    /// пункты меню.
    pub(crate) fn transfer(&mut self, from: Vec<PathBuf>, dir: PathBuf, copy: bool) {
        match plan(&from, &dir, copy) {
            Err(refusal) => self.send(NoticeMsg::Show(refusal.into())),
            Ok(jobs) if jobs.is_empty() => {}
            Ok(jobs) => self.relocate(Transfer { copy, jobs }),
        }
    }

    /// Проверяет места назначения в фоне; итог приходит событием `FileOpResult::DestinationsChecked`.
    pub(crate) fn relocate(&mut self, transfer: Transfer) {
        let Transfer { copy, jobs } = transfer;
        self.file(move || {
            Ok(FileOpResult::DestinationsChecked(Transfer {
                copy,
                jobs: check(jobs),
            }))
        });
    }

    /// Места проверены или о занятом ответили: следующий вопрос о занятом месте, когда
    /// вопросов нет - работа в фоне.
    pub(crate) fn proceed(&mut self, transfer: Transfer) {
        if transfer.taken().is_some() {
            let question = crate::chrome::modal::taken(&transfer);
            let ask = crate::chrome::modal::Ask::Taken(transfer);
            let focus = crate::paint::Focus::Button(crate::chrome::modal::BOTH);
            return self.within(
                |parts| &mut parts.popup,
                |popup, fx| popup.ask(question, focus, ask, fx),
            );
        }
        let work = match transfer.copy {
            true => BackgroundWork::Copying,
            false => BackgroundWork::Moving,
        };
        let by = crate::app::ask::by(crate::app::Part::FileOps);
        self.send(BusyMsg::Begin { work, by });
        let Transfer { copy, jobs } = transfer;
        self.file(move || {
            let (mut pairs, mut failed, mut undo) = (Vec::new(), Vec::new(), Vec::new());
            for job in &jobs {
                match transfer_one(job, copy, &mut undo) {
                    Ok(Some(to)) => pairs.push((job.from.clone(), to)),
                    Ok(None) => {}
                    Err(error) => failed.push(error),
                }
            }

            undo.reverse();
            Ok(FileOpResult::Transferred {
                copy,
                pairs,
                failed,
                undo,
            })
        });
    }
}

impl App {
    /// Ctrl+Z (`back`) и Ctrl+Shift+Z в дереве.
    pub(crate) fn undo_files(&mut self, back: bool) {
        let texts = &self.parts.texts;
        let dirty = |path: &Path| {
            (texts.iter())
                .any(|editor| editor.is_dirty() && editor.buffer().path().starts_with(path))
        };
        let record = match self.parts.file_ops.pick_undo(back, dirty) {
            Undo::Busy => return self.send(NoticeMsg::Show(t(Text::UndoBusy).into())),
            Undo::Empty => {
                return self.send(NoticeMsg::Show(match back {
                    true => t(Text::NothingToUndo).into(),
                    false => t(Text::NothingToRedo).into(),
                }));
            }
            Undo::Dirty(path) => {
                return self.send(NoticeMsg::Show(Phrase::UnsavedIn(&name(&path)).to_string()));
            }
            Undo::Run(record) => record,
        };
        self.file(move || Ok(FileOpResult::Undone(run(record, back))));
    }

    /// Отмена или повтор сделаны на диске: дерево и вкладки следуют за каждым шагом, обратные
    /// шаги ложатся в другую историю, несделанные остаются.
    pub(crate) fn undone(&mut self, ran: UndoOutcome) {
        for effect in ran.effects {
            self.file_op_done(effect);
        }
        let what = ran.what;
        (self.parts.file_ops).undone(&what, ran.back, (ran.left, ran.inverse));
        let back = ran.back;
        match ran.failed {
            Some(reason) => self.send(NoticeMsg::Fail(
                Phrase::NotDone {
                    back,
                    what: &what,
                    reason: &reason,
                }
                .to_string(),
            )),
            None => self.send(NoticeMsg::Show(
                Phrase::Done { back, what: &what }.to_string(),
            )),
        }
    }
}
