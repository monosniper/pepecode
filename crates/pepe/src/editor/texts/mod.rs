//! Открытые тексты: редакторы файлов вкладок, прокрутка текста и её доезды, угасание полосы
//! прокрутки, перенос строк. Какая вкладка где стоит и какая показана - `Panes`: команды о
//! показанном тексте получают его путь аргументом.

use crate::app::ask::Never;
use std::{
    collections::HashMap,
    ops::{Index, IndexMut},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Editor};

use crate::app::{Fact, Fx};
use crate::editor::scroll::Scroller;
use crate::guard::msg::GuardMsg;
use msg::{Placement, TextsMsg};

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

    /// Файл текста `from` переехал в `to`: текст и прокрутка, которая его листала, идут за ним.
    pub(crate) fn retarget(&mut self, from: &Path, to: PathBuf) {
        if self.scroll_target.as_deref() == Some(from) {
            self.scroll_target = Some(to.clone());
        }
        self.apply(Some(from), Command::Retarget(to));
    }

    pub(crate) fn any_dirty(&self) -> bool {
        self.iter().any(Editor::is_dirty)
    }

    /// Замены вхождений строки `line` текста `shown`: места и тексты.
    pub(crate) fn swaps_in_line(
        &self,
        shown: Option<&Path>,
        (query, with): (&pepe_core::Query, &str),
        line: usize,
    ) -> Vec<(pepe_core::Cursor, pepe_core::Cursor, String)> {
        let Some(editor) = self.at(shown) else {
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

/// Имя срока в трассе.
const FADE_DEADLINE: &str = "угасание полосы прокрутки";

impl crate::app::Component for Texts {
    const PART: crate::app::Part = crate::app::Part::Texts;
    type Msg = TextsMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        match msg {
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

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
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
