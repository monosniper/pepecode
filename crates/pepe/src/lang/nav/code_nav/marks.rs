//! Знаки у методов классов вкладки по иерархии типов от сервера: метод реализует метод
//! интерфейса, переопределяет метод ближайшего предка, его переопределяют наследники. Один
//! знак на строку, подсказка называет все смыслы, щелчок ведёт ко всем местам.

use std::{path::Path, sync::Arc};

use super::hierarchy::Step;
use crate::editor::texts::msg::Held;
use crate::lang::syntax::follow;

pub(crate) use pepe_lib::nav::marks::{MethodMark, shift};

/// Знаки у методов текста файла вкладки.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    /// Знаки у методов с родителем или наследниками, по порядку строк.
    pub(crate) method_marks: Vec<MethodMark>,
    /// Вид этих знаков для отрисовки: считается вместе с ними, а не на каждом кадре.
    pub(crate) method_signs: Arc<Vec<crate::paint::MethodSign>>,
    /// Номер текста, к которому относятся строки знаков; `None` - текста ещё не было.
    at: Option<u64>,
}

impl Marks {
    /// Знаки едут вслед за правками копии `held`: знак, начало строки которого заменено,
    /// снимается.
    pub(crate) fn follow(&mut self, held: &Held) {
        let moves = follow::since(&mut self.at, held);
        if moves.is_empty() {
            return;
        }
        shift(&mut self.method_marks, &mut self.method_signs, &moves);
    }

    /// Знаки сняты; `true` - были.
    pub(crate) fn forget(&mut self) -> bool {
        let had = !self.method_signs.is_empty();
        (self.method_marks, self.method_signs) = Default::default();

        had
    }
}

impl crate::lang::nav::Nav {
    /// Пересчитывает знаки у методов классов файла вкладки `path` (проект - `root`) по тому,
    /// что известно об иерархии; возвращает вопросы о недостающем.
    pub(crate) fn raise(&mut self, path: &Path, root: &Path) -> Vec<Step> {
        let (marks, signs, steps) = self.defs.hierarchy.signs(path, root);
        let parsed = self.marks.entry(path.to_owned()).or_default();
        parsed.method_marks = marks;
        parsed.method_signs = Arc::new(signs);

        steps
    }
}
