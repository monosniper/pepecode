//! Открытые тексты: редакторы файлов вкладок, прокрутка текста и её доезды, угасание полосы
//! прокрутки, перенос строк, подсказки в коде и вид докблоков. Какая вкладка где стоит и какая
//! показана - `Panes`: показанные тексты - копия его факта `Shown`.

use std::{
    collections::HashMap,
    ops::{Index, IndexMut},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{Change, Command, Cursor, Editor, Encoding, Inlay};
use pepe_ui::keys::{Act, Context};
use pepe_ui::paint::DocBlock;

use crate::app::ask::By;
use crate::app::{Cx, Fact, Fx};
use crate::chrome::popup::msg::{Anchor, MenuView, PopupMsg};
use crate::editor::scroll::Scroller;
use crate::files::disk::msg::DiskMsg;
use crate::guard::msg::{GuardMsg, Scope};
use crate::lang::syntax::Language;
use msg::{Aim, Caret, CaretCause, Doc, How, On, Placement, ScrollAfter, Shape};
use view::rendered;

mod edit;
pub(crate) mod msg;
mod open;
mod scroll;
mod view;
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
    /// Открытия, которые ждут поток чтения.
    opening: HashMap<PathBuf, Opening>,
    /// Восстановленные после сбоя тексты, которые встанут вместо прочитанного.
    rescued: HashMap<PathBuf, String>,
    /// Кодировки вкладок прошлого сеанса: файл читается в ней.
    encodings: HashMap<PathBuf, Encoding>,
    /// Только что открытый текст, номер и цель перехода: ему встаёт место прошлого закрытия.
    fresh: Option<(PathBuf, u64, Option<Aim>)>,
    /// Текст, область которого встанет к курсору цели, когда его покажут; `true` - в середину.
    reveal: Option<(PathBuf, bool)>,
    /// Последний факт `Caret`: его повторяет `Resynced`.
    last_caret: Option<Caret>,
    /// Какие языки включены в настройках - копия `Cx.settings` для языка `Doc`.
    languages: [bool; Language::MODULES.len()],
    /// Номер текста в прошлом факте о нём (`Opened`, `Edited`): от него - правки `Edited`.
    told: HashMap<PathBuf, u64>,
    /// Основная область закрыта экраном настроек - копия `Shown.covered`.
    covered: bool,
    /// Пути под вопросом `Disk` о диске (`Hold`).
    held: HashMap<PathBuf, By>,
    /// Тексты с докблоками (`Blocks`): показаны ли они исходным текстом - для меню текста.
    docs: HashMap<PathBuf, bool>,
}

/// Открытие, которое ждёт поток чтения: куда встанет курсор и как показать.
#[derive(Debug)]
struct Opening {
    at: Option<Aim>,
    how: How,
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
            opening: HashMap::new(),
            rescued: HashMap::new(),
            encodings: HashMap::new(),
            fresh: None,
            reveal: None,
            last_caret: None,
            languages: [true; Language::MODULES.len()],
            told: HashMap::new(),
            covered: false,
            held: HashMap::new(),
            docs: HashMap::new(),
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

    fn get_mut(&mut self, path: &Path) -> Option<&mut Editor> {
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

    fn at_mut(&mut self, path: Option<&Path>) -> Option<&mut Editor> {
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
    fn add(&mut self, editor: Editor) {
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

    /// Текст `path` - держателям копий, как после открытия.
    #[cfg(test)]
    pub(crate) fn tell_opened(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let doc = self.doc(&self[path]);
        self.told.insert(path.to_owned(), doc.revision);
        fx.fact(Fact::Opened(doc));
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
    /// за ним; `Edited` нового пути - разрывом (язык нового пути).
    pub(crate) fn retarget(&mut self, from: &Path, to: PathBuf, fx: &mut Fx<Self>) {
        for path in [&mut self.scroll_target, &mut self.shown, &mut self.other] {
            if path.as_deref() == Some(from) {
                *path = Some(to.clone());
            }
        }
        self.told.remove(from);
        self.held.remove(from);
        if let Some(raw) = self.docs.remove(from) {
            self.docs.insert(to.clone(), raw);
        }
        if let Some(editor) = self.at_mut(Some(from)) {
            editor.apply(Command::Retarget(to.clone()));
        }
        self.announce(&[to], fx);
    }

    /// Тексты `paths`, сменившиеся с прошлого факта о них: `Edited` с правками от него.
    pub(crate) fn announce(&mut self, paths: &[PathBuf], fx: &mut Fx<Self>) {
        for path in paths {
            let Some(editor) = self.get(path) else {
                continue;
            };
            let (buffer, told) = (editor.buffer(), self.told.get(path).copied());
            if told == Some(buffer.revision()) {
                continue;
            }
            let changes = told.and_then(|told| buffer.changes_since(told));
            let changes: Arc<[Change]> = changes.into_iter().flatten().copied().collect();
            let doc = self.doc(editor);
            self.told.insert(path.clone(), doc.revision);
            fx.fact(Fact::Edited { doc, changes });
        }
    }

    /// Открытый текст: язык - включённый в настройках язык файла.
    fn doc(&self, editor: &Editor) -> Doc {
        let buffer = editor.buffer();
        let language = Language::of(buffer.path())
            .filter(|language| self.languages.get(language.module()).copied() == Some(true));

        Doc {
            path: buffer.path().to_owned(),
            revision: buffer.revision(),
            snapshot: buffer.snapshot(),
            language,
            supported: buffer.is_supported(),
            dirty: editor.is_dirty(),
            encoding: buffer.encoding(),
        }
    }

    pub(crate) fn any_dirty(&self) -> bool {
        self.iter().any(Editor::is_dirty)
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

    /// Снимки текстов с правками из `scope` (`None` - всех) - заданием записи `Disk`; пустой
    /// список - тоже: итог придёт пустым.
    fn write(&mut self, scope: Scope, fx: &mut Fx<Self>) {
        let chosen = |editor: &Editor| {
            (scope.as_ref())
                .is_none_or(|paths| paths.iter().any(|path| editor.buffer().path() == path))
        };
        let jobs = self.dirty_snapshots(chosen);
        fx.to(DiskMsg::Write { jobs });
    }

    /// Записаны состояния `done`: отметка записанного и `Saved` (`clean` - правок после снимка
    /// нет); текст, закрытый за время записи, пропускается.
    fn saved(&mut self, done: Vec<(PathBuf, u64)>, fx: &mut Fx<Self>) {
        for (path, state) in done {
            let Some(editor) = self.get_mut(&path) else {
                continue;
            };
            editor.apply(Command::Saved(state));
            let clean = !editor.is_dirty();
            fx.fact(Fact::Saved { path, state, clean });
        }
        fx.redraw();
    }

    /// Перечитанный `buffer` вместо текста `path` (без `force` - если номер всё ещё `revision`):
    /// новый номер, `Edited` с разрывом.
    fn reload(
        &mut self,
        path: &Path,
        revision: u64,
        buffer: pepe_core::Buffer,
        force: bool,
        fx: &mut Fx<Self>,
    ) {
        let Some(editor) = self.get_mut(path) else {
            return;
        };
        if !force && editor.buffer().revision() != revision {
            return;
        }
        editor.apply(Command::Reload(buffer));
        self.announce(&[path.to_owned()], fx);
        fx.redraw();
    }

    /// Текст `path` закрыт, если открыт: факт `Closed`.
    fn close(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let Some(closed) = self.remove(path) else {
            return;
        };
        self.told.remove(path);
        self.held.remove(path);
        self.docs.remove(path);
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
    /// Кодировки вкладок прошлого сеанса.
    pub(crate) fn resume_encodings(&mut self, encodings: HashMap<PathBuf, Encoding>) {
        self.encodings = encodings;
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

    /// Курсор, выделение или видимые строки показанного текста сменились с прошлого факта
    /// `Caret` - он пишется с причиной `cause`.
    pub(crate) fn tell_caret(&mut self, cause: CaretCause, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(caret) = self.caret(cx, cause) else {
            self.last_caret = None;
            return;
        };
        if (self.last_caret.as_ref()).is_some_and(|last| last.same(&caret)) {
            return;
        }
        self.last_caret = Some(caret.clone());
        fx.fact(Fact::Caret(caret));
    }

    /// Правится ли текст `path`: открыт, вид файла - текст, не стенограмма чата, не под
    /// вопросом о диске.
    fn edits(&self, path: &Path) -> bool {
        self.get(path).is_some()
            && !self.held.contains_key(path)
            && !crate::chat::view::is_script(path)
            && crate::viewers::ViewKind::of(path).edits_text()
    }

    /// Прокрутка текста останавливается: доезд, вбок и цель.
    fn stop_scrolling(&mut self) {
        self.scroller.stop();
        self.horizontal_scroller.stop();
        self.scroll_target = None;
    }

    /// Правая кнопка в показанном тексте у точки области `at`: под вопросом о файле и не у
    /// текста - ничего; одинокий курсор без выделения встаёт на `pointed`; меню действий у
    /// `at`, пункт вида докблоков - по тому, как они показаны.
    fn context_menu(
        &mut self,
        at: (f64, f64),
        pointed: Option<Cursor>,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        let Some(path) = self.shown.clone() else {
            return;
        };
        let text = self
            .get(&path)
            .is_some_and(|editor| editor.buffer().is_supported());
        if !text || self.held.contains_key(&path) {
            return;
        }
        let lone = (self.get(&path)).is_some_and(|e| !e.has_selection() && e.caret_count() == 1);
        if let (true, Some(cursor)) = (lone, pointed) {
            let place = Command::Place {
                cursor,
                select: false,
            };
            self.edit(On::Shown, place, ScrollAfter::Stay, cx, fx);
        }
        let Some(editor) = self.get(&path) else {
            return;
        };
        let (selected, many) = (editor.has_selection(), editor.caret_count() > 1);
        let (editable, docs) = (self.editable(), self.docs_raw());
        let acts = [
            (Act::GitBlame, true),
            (Act::EditCut, selected && editable),
            (Act::EditCopy, selected),
            (Act::EditPaste, editable),
            (Act::CaretSelectNext, true),
            (Act::CaretSelectEvery, true),
            (Act::CaretSingle, many),
            (Act::DocsRaw, docs == Some(false)),
            (Act::DocsRendered, docs == Some(true)),
            (Act::ViewWrap, true),
        ];
        let acts = acts.into_iter().filter(|(_, on)| *on).map(|(act, _)| act);
        let menu = MenuView {
            at: Anchor::Point(at),
            over_window: false,
            tall: false,
        };
        let on = match self.wraps(&path, cx.settings.wrap) {
            true => vec![Act::ViewWrap],
            false => Vec::new(),
        };
        fx.to(PopupMsg::Offer {
            menu,
            acts: acts.collect(),
            on,
            context: Context::Editor,
        });
    }
}

impl Texts {
    /// Подсказки в коде `list` текста `path` номера `revision` (C11 шаг 20); сменились - кадр.
    fn inlays(&mut self, path: PathBuf, revision: u64, list: Vec<Inlay>, fx: &mut Fx<Self>) {
        let editor = (self.get_mut(&path)).filter(|editor| editor.buffer().revision() == revision);
        if editor.is_some_and(|editor| editor.apply(Command::Inlays(list))) {
            fx.redraw();
        }
    }

    /// Докблоки `blocks` текста `path` номера `revision` (C11 шаг 22): разложить оформленные
    /// (после открытия - все, кроме блока под курсором), переключить блок, все - исходным
    /// текстом или оформленными.
    fn blocks(
        &mut self,
        (path, revision): (PathBuf, u64),
        blocks: Arc<Vec<DocBlock>>,
        shape: Shape,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        let Some(editor) =
            (self.get(&path)).filter(|editor| editor.buffer().revision() == revision)
        else {
            return;
        };
        match shape {
            Shape::Lay { start } => {
                let cursor = editor.cursor().line;
                let tall: Vec<DocBlock> = (blocks.iter())
                    .filter(|block| {
                        let open = (block.head + 1..=block.last).contains(&cursor);
                        (start && !open) || rendered(editor, block)
                    })
                    .cloned()
                    .collect();
                match blocks.is_empty() {
                    true => _ = self.docs.remove(&path),
                    false => _ = self.docs.entry(path.clone()).or_insert(false),
                }
                self.tall(path, tall, cx, fx);
            }
            Shape::Toggle(head) => {
                let Some(block) = blocks.iter().find(|block| block.head == head) else {
                    return;
                };
                let (shown, block) = (rendered(editor, block), block.clone());
                self.docs.insert(path.clone(), false);
                match shown {
                    true => {
                        let fold = Command::Fold(block.head, block.last);
                        let on = On::At { path, revision };
                        self.edit(on, fold, ScrollAfter::Stay, cx, fx);
                    }
                    false => {
                        self.tall(path, vec![block], cx, fx);
                        fx.redraw();
                    }
                }
            }
            Shape::Raw(raw) => {
                let folds: Vec<Command> = (blocks.iter())
                    .filter(|block| raw && rendered(editor, block))
                    .map(|block| Command::Fold(block.head, block.last))
                    .collect();
                self.docs.insert(path.clone(), raw);
                for fold in folds {
                    self.run(Some(&path), fold, ScrollAfter::Stay, None, fx);
                }
                fx.redraw();
            }
        }
    }

    /// Блоки `tall` текста `path` - оформленными: высота каждого - ряды его отрисовки по ширине
    /// области текста и масштабу.
    fn tall(&mut self, path: PathBuf, tall: Vec<DocBlock>, cx: &Cx, fx: &mut Fx<Self>) {
        let pane = match self.other.as_ref() == Some(&path) {
            true => cx.geometry.pane.1,
            false => Some(cx.geometry.pane.0),
        };
        let (Some(pane), false) = (pane, tall.is_empty()) else {
            return;
        };
        let (width, scale) = (
            (pane.right() - pane.left) as usize,
            cx.geometry.scale as f32,
        );
        // мост: Т22а
        fx.legacy("высоты докблоков", move |app| {
            let Some(editor) = app.parts.texts.get(&path) else {
                return;
            };
            let talls: Vec<Command> = (tall.iter())
                .map(|block| Command::Tall {
                    head: block.head,
                    last: block.last,
                    rows: app.painter.doc_rows(editor, block, width, scale),
                })
                .collect();
            for tall in talls {
                app.parts.texts.apply(Some(&path), tall);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chrome::notice::Notice;
    use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};
    use crate::editor::{Panes, Texts};
    use crate::text::{Text, t};

    /// Правка извне текста под вопросом о диске отклонена с причиной в строке статуса.
    #[test]
    fn held_text_refuses_an_outside_edit_with_a_reason() {
        let edit = |h: &mut Harness| {
            let path = h.path("a.txt");
            let hold = TextsMsg::Hold {
                path: path.clone(),
                hold: true,
                by: h.by(Part::Disk),
            };
            h.send(Part::Disk, hold);
            let revision = h.view::<Texts>()[path.as_path()].buffer().revision();
            let on = On::At { path, revision };
            let command = pepe_core::Command::Type("x".into());
            let scroll = ScrollAfter::Stay;
            h.send(
                Part::Hints,
                TextsMsg::Apply {
                    on,
                    command,
                    scroll,
                },
            );
        };
        let h = scenario!(
            Texts,
            scene: |s: Scene| s.project(&[("a.txt", "а")]).open("a.txt"),
            steps: edit,
        );
        assert_eq!(h.view::<Notice>().text(), Some(t(Text::EditNotEditable)));
        let texts = h.view::<Texts>();
        assert_eq!(
            texts.iter().next().map(|e| e.buffer().snapshot().text()),
            Some("а".into())
        );
    }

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
