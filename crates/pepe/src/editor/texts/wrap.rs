//! Перенос строк: включён ли он у текста (настройка, переключение Alt+Z и пунктом меню,
//! сеанс), ширина переноса по области текста перед кадром.

use std::path::{Path, PathBuf};

use pepe_core::{Command, Editor};

use super::Texts;
use crate::app::{Cx, Fx};

impl Texts {
    /// Переносятся ли строки текста файла `path`; `default` - настройка для текстов, у которых
    /// перенос не переключали.
    pub(crate) fn wraps(&self, path: &Path, default: bool) -> bool {
        self.wrapped.get(path).copied().unwrap_or(default)
    }

    /// Тексты, у которых перенос переключали, и включён ли он: для сеанса.
    pub(crate) fn wrap_states(&self) -> impl Iterator<Item = (&Path, bool)> {
        (self.list.iter()).filter_map(|editor| {
            let path = editor.buffer().path();
            Some((path, *self.wrapped.get(path)?))
        })
    }

    /// Перенос у текстов прошлого сеанса.
    pub(crate) fn resume_wraps(&mut self, wraps: impl IntoIterator<Item = (PathBuf, bool)>) {
        self.wrapped.extend(wraps);
    }
}

impl Texts {
    /// Alt+Z и пункт меню текста: перенос строк показанного текста - противоположный нынешнему
    /// (своему или `Cx.settings.wrap`); раскладка - на ближайшем `Frame`.
    pub(super) fn flip_wrap(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(path) = (self.shown.clone()).filter(|path| self.get(path).is_some()) else {
            return;
        };
        let on = self.wraps(&path, cx.settings.wrap);
        self.wrapped.insert(path, !on);
        fx.redraw();
    }

    /// Перед кадром: строки показанного текста и текста другой панели переносятся по ширине
    /// своей области, если перенос у текста включён; текст предпросмотра поиска - по ширине
    /// области предпросмотра.
    pub(super) fn lay(&mut self, cx: &mut Cx, fx: &mut Fx<Self>) {
        let peeked = self.peek.is_some() && self.peek == self.shown;
        let panes = [
            (
                self.shown.clone().filter(|_| !peeked),
                Some(cx.geometry.pane.0),
            ),
            (self.other.clone(), cx.geometry.pane.1),
        ];
        let scale = cx.geometry.scale as f32;
        for (path, pane) in panes {
            let (Some(path), Some(pane)) = (path, pane) else {
                continue;
            };
            let on = self.wraps(&path, cx.settings.wrap);
            let width = (pane.right() - pane.left) as usize;
            let cell = cx.measure.cell_width(scale);
            if let Some(editor) = self.get_mut(&path) {
                let columns = match on {
                    true => crate::paint::text_columns(width, scale, cell, editor) as usize,
                    false => 0,
                };
                fit_wrap(editor, columns);
            }
        }
        if let (true, Some(path)) = (peeked, self.shown.clone()) {
            let on = self.wraps(&path, cx.settings.wrap);
            // мост: Т11в
            fx.legacy(
                "перенос в предпросмотре поиска",
                move |app| {
                    let Some((_, width)) = app.peek_view() else {
                        return;
                    };
                    let cell = app.painter.cell_width(scale);
                    if let Some(editor) = app.parts.texts.get_mut(&path) {
                        let columns = match on {
                            true => crate::paint::text_columns(width, scale, cell, editor) as usize,
                            false => 0,
                        };
                        fit_wrap(editor, columns);
                    }
                },
            );
        }
    }
}

/// Ширина переноса `editor` - `columns` колонок (0 - без переноса); ячейка справа остаётся
/// курсору в конце ряда.
fn fit_wrap(editor: &mut Editor, columns: usize) {
    let columns = match columns {
        0 => 0,
        columns => (columns - 1).max(1),
    };
    if editor.wrap_width() != columns {
        editor.apply(Command::Wrap(columns));
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Scene, scenario};
    use crate::editor::Texts;

    /// Ширина переноса и число рядов показанного текста.
    fn laid(h: &Harness) -> (usize, usize) {
        let editor = h.view::<Texts>().iter().next().expect("текст открыт");

        (editor.wrap_width(), editor.rows())
    }

    #[test]
    fn alt_z_toggles_the_wrap_of_the_shown_text_laid_on_the_frame() {
        let line = "слово ".repeat(400);
        let scene = |s: Scene| s.project(&[("wrap.txt", line.as_str())]).open("wrap.txt");
        let steps = |h: &mut Harness| {
            h.frame();
            assert_eq!(laid(h), (0, 1));
            h.key("Alt+Z");
            h.frame();
            let (width, rows) = laid(h);
            assert!(width > 0 && rows > 1, "{width} {rows}");
            // С Ctrl перенос не переключается.
            h.key("Ctrl+Alt+Z");
            h.frame();
            assert_eq!(laid(h), (width, rows));
            h.key("Alt+Z");
            h.frame();
        };
        let h = scenario!(Texts, scene: scene, steps: steps);
        assert_eq!(laid(&h), (0, 1));
    }
}
