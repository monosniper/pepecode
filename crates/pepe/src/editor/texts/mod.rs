//! Открытые тексты: редакторы файлов вкладок, прокрутка текста и её доезды, угасание полосы
//! прокрутки, перенос строк. Какая вкладка где стоит и какая показана - `Panes`: показанные
//! тексты - копия его факта `Shown`.

use crate::app::ask::Never;
use std::{
    collections::HashMap,
    ops::{Index, IndexMut},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Editor};

use crate::app::{Cx, Fact, Fx};
use crate::editor::panes::msg::{Keys, PanesMsg};
use crate::editor::scroll::Scroller;
use crate::guard::msg::GuardMsg;
use crate::history::msg::HistoryMsg;
use msg::{Aim, Caret, CaretCause, How, Placement, TextsMsg};

mod edit;
pub(crate) mod msg;
mod scroll;
mod wrap;

/// Открытые тексты. Порядка вкладок у них нет: его держит `Panes`.
#[derive(Debug)]
pub(crate) struct Texts {
    /// Редакторы открытых файлов, по одному на путь.
    pub(super) list: Vec<Editor>,
    /// Доезд вертикальной прокрутки текста.
    pub(super) scroller: Scroller,
    /// Доезд горизонтальной прокрутки колесом, в символах.
    pub(super) horizontal_scroller: Scroller,
    /// Показанный текст другой панели, который листают доезды `scroller` и
    /// `horizontal_scroller`; `None` - текст с клавишами.
    pub(super) scroll_target: Option<PathBuf>,
    /// Верх области просмотра показанного текста в прошлом кадре: по его смене замечается
    /// прокрутка.
    pub(super) seen_top: f64,
    /// Время последней прокрутки или ухода указателя с полосы прокрутки; `None`, когда она погасла.
    pub(super) scrolled: Option<Instant>,
    /// Когда нужен кадр угасания полосы прокрутки.
    pub(super) fade_due: Option<Instant>,
    /// Переносятся ли строки текстов, у которых перенос переключали.
    pub(super) wrapped: HashMap<PathBuf, bool>,
    /// Показанный текст с клавишами и в другой панели - копия `Shown`.
    shown: Option<PathBuf>,
    other: Option<PathBuf>,
}

impl Default for Texts {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            scroller: Scroller::new(Instant::now()),
            horizontal_scroller: Scroller::new(Instant::now()),
            scroll_target: None,
            seen_top: 0.0,
            scrolled: None,
            fade_due: None,
            wrapped: HashMap::new(),
            shown: None,
            other: None,
        }
    }
}

impl Index<&Path> for Texts {
    type Output = Editor;

    fn index(&self, path: &Path) -> &Editor {
        self.get(path).expect("текст открыт")
    }
}

impl IndexMut<&Path> for Texts {
    fn index_mut(&mut self, path: &Path) -> &mut Editor {
        self.get_mut(path).expect("текст открыт")
    }
}

impl Texts {
    /// Текст файла `path`.
    pub(crate) fn get(&self, path: &Path) -> Option<&Editor> {
        self.list
            .iter()
            .find(|editor| editor.buffer().path() == path)
    }

    pub(crate) fn get_mut(&mut self, path: &Path) -> Option<&mut Editor> {
        (self.list.iter_mut()).find(|editor| editor.buffer().path() == path)
    }

    /// Текст файла `path`, если путь есть и текст открыт.
    pub(crate) fn at(&self, path: Option<&Path>) -> Option<&Editor> {
        self.get(path?)
    }

    /// Показанный текст с клавишами.
    pub(crate) fn shown(&self) -> Option<&Editor> {
        self.get(self.shown.as_deref()?)
    }

    pub(crate) fn at_mut(&mut self, path: Option<&Path>) -> Option<&mut Editor> {
        self.get_mut(path?)
    }

    /// Открытые тексты; порядок - не порядок вкладок.
    pub(crate) fn iter(&self) -> std::slice::Iter<'_, Editor> {
        self.list.iter()
    }

    /// Тексты вкладок `paths` в их порядке.
    pub(crate) fn ordered<'a>(&'a self, paths: &[PathBuf]) -> Vec<&'a Editor> {
        paths.iter().filter_map(|path| self.get(path)).collect()
    }

    /// Новый открытый текст.
    pub(crate) fn add(&mut self, editor: Editor) {
        self.list.push(editor);
    }

    /// Текст файла `path` закрыт.
    pub(crate) fn remove(&mut self, path: &Path) -> Option<Editor> {
        let at = (self.list.iter()).position(|editor| editor.buffer().path() == path)?;

        Some(self.list.remove(at))
    }

    #[cfg(test)]
    pub(crate) fn push(&mut self, editor: Editor) -> PathBuf {
        let path = editor.buffer().path().to_owned();
        self.list.push(editor);

        path
    }

    #[cfg(test)]
    pub(crate) fn put(&mut self, path: &Path, editor: Editor) {
        self[path] = editor;
    }

    /// Команда `command` тексту `path`; `true` - она что-то изменила.
    pub(crate) fn apply(&mut self, path: Option<&Path>, command: Command) -> bool {
        self.at_mut(path)
            .is_some_and(|editor| editor.apply(command))
    }

    /// Файл текста `from` переехал в `to`: текст, прокрутка, которая его листала, и показ идут
    /// за ним.
    pub(crate) fn retarget(&mut self, from: &Path, to: PathBuf) {
        for path in [&mut self.scroll_target, &mut self.shown, &mut self.other] {
            if path.as_deref() == Some(from) {
                *path = Some(to.clone());
            }
        }
        self.apply(Some(from), Command::Retarget(to));
    }

    pub(crate) fn any_dirty(&self) -> bool {
        self.iter().any(Editor::is_dirty)
    }

    /// Замены вхождений строки `line` показанного текста: места и тексты.
    pub(crate) fn swaps_in_line(
        &self,
        (query, with): (&pepe_core::Query, &str),
        line: usize,
    ) -> Vec<(pepe_core::Cursor, pepe_core::Cursor, String)> {
        let Some(editor) = self.shown() else {
            return Vec::new();
        };
        let buffer = editor.buffer();
        let text = buffer.line(line, 0..buffer.line_len(line));
        let at = |column| pepe_core::Cursor { line, column };

        (query.swaps(&text, with).into_iter())
            .map(|(start, end, swap)| (at(start), at(end), swap))
            .collect()
    }

    /// Строки кода мест `places` из открытых текстов; `None` - файл не открыт или строки в нём
    /// нет.
    pub(crate) fn known_lines(
        &self,
        places: &[(PathBuf, pepe_core::Cursor)],
    ) -> Vec<Option<String>> {
        (places.iter())
            .map(|(file, place)| {
                let buffer = self.get(file)?.buffer();
                (place.line < buffer.line_count()).then(|| {
                    buffer
                        .line(place.line, 0..buffer.line_len(place.line))
                        .into_owned()
                })
            })
            .collect()
    }
}

impl Texts {
    /// Закрыть тексты `paths`: без правок - сразу, о текстах с правками - вопрос `Guard`.
    fn close_asking(&mut self, paths: Vec<PathBuf>, fx: &mut Fx<Self>) {
        let dirty = |path: &PathBuf| self.get(path).is_some_and(Editor::is_dirty);
        let (dirty, clean): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(dirty);
        for path in &clean {
            self.close(path, fx);
        }
        if !dirty.is_empty() {
            fx.to(GuardMsg::Unsaved { paths: dirty });
        }
    }

    /// Текст `path` закрыт, если открыт: факт `Closed`.
    fn close(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let Some(closed) = self.remove(path) else {
            return;
        };
        let dir = path.parent();
        let dir_still_open = self
            .iter()
            .any(|editor| editor.buffer().path().parent() == dir);
        fx.fact(Fact::Closed {
            path: path.to_owned(),
            dir_still_open,
            placement: Placement::of(&closed),
        });
    }
}

impl Texts {
    /// Показать файл `path`: уход с показанного - в историю (`how.record`), клавиши - редактору;
    /// открытый показывается вкладкой, курсор встаёт на `at`.
    fn open(&mut self, path: PathBuf, at: Option<Aim>, how: How, fx: &mut Fx<Self>) {
        if how.record
            && let Some(editor) = self.shown()
        {
            let from = editor.buffer().path().to_owned();
            fx.to(HistoryMsg::Left(from, editor.cursor()));
        }
        fx.to(PanesMsg::Focus(Keys::Editor));
        if self.get(&path).is_none() {
            // мост: Т2б
            fx.legacy("открытие", move |app| app.load_aimed(path, at, how));
            return;
        }
        fx.to(PanesMsg::Put {
            path: path.clone(),
            aside: how.aside,
            peek: how.peek,
            show: true,
            record: false,
        });
        if let Some(aim) = at {
            // мост: Т2б
            fx.legacy("курсор на цель", move |app| {
                app.put_aimed(&path, aim)
            });
        }
    }

    /// Показ сменился (`Shown`): копия; другой показанный текст - доезды стоят, прокрутка полосы
    /// считается от него, его курсор - факт `Caret`.
    fn shown_changed(
        &mut self,
        shown: &Option<PathBuf>,
        other: &Option<PathBuf>,
        cx: &Cx,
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
        self.seen_top = self.shown().map_or(0.0, Editor::top);
        self.scrolled = None;
        if let Some(caret) = self.caret(cx, CaretCause::Command) {
            fx.fact(Fact::Caret(caret));
        }
    }

    /// Курсор показанного текста и видимые строки обеих панелей.
    fn caret(&self, cx: &Cx, cause: CaretCause) -> Option<Caret> {
        let editor = self.shown()?;
        let scale = cx.geometry.scale as f32;
        let line = cx.measure.line_height(scale).max(1);
        let visible = |editor: &Editor, height: usize| {
            let end = editor.rows().saturating_sub(1);
            let first = (editor.top().max(0.0) as usize).min(end);
            let last = (first + (height / line).max(1) - 1).min(end);

            editor.line_at(first)..editor.line_at(last) + 1
        };
        let other = (self.other.as_deref())
            .and_then(|path| self.get(path))
            .zip(cx.geometry.pane.1)
            .map(|(editor, pane)| visible(editor, pane.height));

        Some(Caret {
            path: editor.buffer().path().to_owned(),
            revision: editor.buffer().revision(),
            caret: editor.cursor(),
            selection: editor.selection(),
            visible: visible(editor, cx.geometry.pane.0.height),
            other_visible: other,
            cause,
            peek: false,
        })
    }
}

/// Имя срока в трассе.
const FADE_DEADLINE: &str = "угасание полосы прокрутки";

impl crate::app::Component for Texts {
    const PART: crate::app::Part = crate::app::Part::Texts;
    type Msg = TextsMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            TextsMsg::Open { path, at, how } => self.open(path, at, how, fx),
            TextsMsg::Close { paths } => self.close_asking(paths, fx),
            TextsMsg::Drop(paths) => {
                for path in &paths {
                    self.close(path, fx);
                }
            }
            TextsMsg::DropClean { under } => {
                let clean: Vec<PathBuf> = (self.iter())
                    .filter(|editor| !editor.is_dirty())
                    .map(|editor| editor.buffer().path().to_owned())
                    .filter(|path| path.starts_with(&under))
                    .collect();
                for path in &clean {
                    self.close(path, fx);
                }
            }
        }
    }

    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        if let Fact::Shown { path, other, .. } = fact {
            self.shown_changed(path, other, cx, fx);
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Начало угасания полосы прокрутки.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.fade_due.map(|at| (at, FADE_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.fade_due = None;
        fx.redraw();
    }

    /// Доезды прокрутки останавливаются; тексты с отменой остаются.
    fn reset_after_panic(&mut self) {
        (self.scroll_target, self.fade_due) = (None, None);
        self.scroller.stop();
        self.horizontal_scroller.stop();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::{Panes, Texts};

    #[test]
    fn reset_after_panic_on_close_keeps_the_texts_and_their_tabs() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Texts, Step::Msg("Close"));
            h.key("Ctrl+W");
        };
        let h = scenario!(
            Texts,
            scene: |s: Scene| s.project(&[("a.txt", "а"), ("b.txt", "б")]).open("a.txt").open("b.txt"),
            steps: fall,
        );
        assert_eq!(h.view::<Texts>().iter().count(), 2);
        assert_eq!(h.view::<Panes>().len(), 2);
        h.copies_agree();
    }
}
