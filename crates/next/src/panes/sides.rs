//! Две панели: ряды вкладок, показанное, активная. Правая без вкладок не стоит, левая пустеет
//! последней; в панели с вкладками одна показана.

use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Sides {
    pub(super) rows: [Vec<PathBuf>; 2],
    pub(super) shown: [Option<PathBuf>; 2],
    pub(super) right: bool,
}

impl Sides {
    /// Файл активной панели.
    pub(super) fn active(&self) -> Option<&PathBuf> {
        self.shown[usize::from(self.right)].as_ref()
    }

    /// Панель и место вкладки в ней.
    fn find(&self, path: &PathBuf) -> Option<(usize, usize)> {
        let at = |side: usize| self.rows[side].iter().position(|it| it == path);

        [0, 1].into_iter().find_map(|side| Some((side, at(side)?)))
    }

    /// Вкладка появилась - в конце активной панели.
    pub(super) fn add(&mut self, path: PathBuf) {
        if self.find(&path).is_none() {
            self.rows[usize::from(self.right)].push(path);
            self.settle();
        }
    }

    /// Вкладка снята; показанная уступает место соседке.
    fn take(&mut self, path: &PathBuf) {
        let Some((side, at)) = self.find(path) else {
            return;
        };
        let row = &mut self.rows[side];
        row.remove(at);
        if self.shown[side].as_ref() == Some(path) {
            self.shown[side] = row.get(at).or(row.last()).cloned();
        }
    }

    pub(super) fn close(&mut self, path: &PathBuf) {
        self.take(path);
        self.settle();
    }

    /// Файл вкладки зовётся иначе.
    pub(super) fn rename(&mut self, old: &PathBuf, new: &PathBuf) {
        if let Some((side, at)) = self.find(old) {
            self.rows[side][at].clone_from(new);
            if self.shown[side].as_ref() == Some(old) {
                self.shown[side] = Some(new.clone());
            }
        }
    }

    /// Вкладка, которую ещё не ставили: конец активной панели или соседней (`aside`).
    pub(super) fn put(&mut self, path: &PathBuf, aside: bool) {
        self.take(path);
        self.rows[usize::from(self.right != aside)].push(path.clone());
        self.settle();
    }

    /// Вкладка активной панели - в конец соседней, показана и с клавишами; единственная остаётся.
    pub(super) fn carry(&mut self, path: &PathBuf) {
        let here = usize::from(self.right);
        let alone = self.rows.iter().map(Vec::len).sum::<usize>() < 2;
        if alone || self.find(path).is_none_or(|(side, _)| side != here) {
            return;
        }
        self.put(path, true);
        self.show(path);
    }

    /// Показывает вкладку вместе с переходом клавиш в её панель.
    pub(super) fn show(&mut self, path: &PathBuf) {
        if let Some((side, _)) = self.find(path) {
            self.shown[side] = Some(path.clone());
            self.right = side == 1;
        }
    }

    pub(super) fn select(&mut self, right: bool) {
        self.right = right && !self.rows[1].is_empty();
    }

    /// Следующая за показанной вкладка активной панели.
    pub(super) fn next(&self) -> Option<PathBuf> {
        let row = &self.rows[usize::from(self.right)];
        let at = row.iter().position(|it| Some(it) == self.active())?;

        row.get((at + 1) % row.len()).cloned()
    }

    /// Опустевшая панель закрыта: остаётся одна, она и активна.
    fn settle(&mut self) {
        if self.rows[0].is_empty() {
            self.rows.swap(0, 1);
            self.shown.swap(0, 1);
            self.right = false;
        }
        self.right &= !self.rows[1].is_empty();
        for (row, shown) in self.rows.iter().zip(&mut self.shown) {
            if shown.is_none() {
                *shown = row.last().cloned();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ряды "a b | c", показанное в скобках, активная - со звёздочкой.
    fn picture(sides: &Sides) -> String {
        let row = |side: usize| {
            let tabs = sides.rows[side].iter().map(|path| {
                let shown = sides.shown[side].as_ref() == Some(path);
                let name = path.display();

                if shown {
                    format!("[{name}]")
                } else {
                    name.to_string()
                }
            });
            let star = if usize::from(sides.right) == side {
                "*"
            } else {
                ""
            };

            format!("{star}{}", tabs.collect::<Vec<_>>().join(" "))
        };

        [row(0), row(1)].join("|")
    }

    fn opened(names: &[(&str, bool)]) -> Sides {
        let mut sides = Sides::default();
        for (name, aside) in names {
            let path = PathBuf::from(name);
            sides.add(path.clone());
            sides.put(&path, *aside);
            sides.show(&path);
        }

        sides
    }

    #[test]
    fn single_tab_has_no_neighbour_panel() {
        assert_eq!(picture(&opened(&[("a", true)])), "*[a]|");
        let mut sides = opened(&[("a", false)]);
        sides.carry(&"a".into());
        assert_eq!(picture(&sides), "*[a]|");
    }

    #[test]
    fn aside_is_the_neighbour_of_the_active_panel() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", true)]);
        assert_eq!(picture(&sides), "a [b]|*[c]");
        sides.carry(&"c".into());
        assert_eq!(picture(&sides), "*a b [c]|");
        sides.show(&"a".into());
        sides.carry(&"a".into());
        assert_eq!(picture(&sides), "[b] c|*[a]");
        sides.add("d".into());
        sides.put(&"d".into(), true);
        assert_eq!(picture(&sides), "[b] c d|*[a]");
    }

    #[test]
    fn closed_tab_gives_way_to_the_next_one_and_an_empty_panel_is_closed() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", false), ("d", true)]);
        sides.show(&"b".into());
        sides.close(&"b".into());
        assert_eq!(picture(&sides), "*a [c]|[d]");
        sides.close(&"c".into());
        assert_eq!(picture(&sides), "*[a]|[d]");
        sides.close(&"a".into());
        assert_eq!(picture(&sides), "*[d]|");
        let mut sides = opened(&[("a", false), ("b", true)]);
        sides.close(&"a".into());
        assert_eq!(picture(&sides), "*[b]|");
    }
}
