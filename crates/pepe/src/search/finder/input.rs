//! Вход `Search`: сообщения, факты (копии текстов, показа, курсора), сроки и сброс; замена
//! найденного и курсоры на всё найденное.

use std::{sync::Arc, time::Instant};

use pepe_core::{Command, Cursor, Query, Snapshot};

use super::{Shown, next};
use crate::app::ask::{Never, Pending};
use crate::app::{Cx, Fact, Fx, Layer, Layers, Part};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};
use crate::search::Search;
use crate::search::msg::SearchMsg;
use crate::text::Phrase;

/// Имя срока в трассе.
const TYPING_DEADLINE: &str = "набор";

impl crate::app::Component for Search {
    const PART: Part = Part::Search;
    type Msg = SearchMsg;
    type Answer = Never;

    fn handle(&mut self, msg: SearchMsg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            SearchMsg::Open { kind, replace } => self.open(kind, replace, fx),
            SearchMsg::Found {
                id,
                revision,
                found,
            } => self.arrived((id, revision), found, fx),
            SearchMsg::Jump(step) => self.jump(step, fx),
            SearchMsg::Switch(switch) => {
                self.switch(switch);
                if self.finding() {
                    self.seek(true, fx);
                }
                fx.redraw();
            }
            SearchMsg::ReplaceOne => self.replace_one(fx),
            SearchMsg::ReplaceAll => self.replace_all(fx),
            SearchMsg::SelectFound => self.select_found(fx),
            SearchMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Копии текстов, показа и курсора; правка показанного при открытой строке - поиск заново;
    /// показ сменился - строка поиска в файле закрыта; сброшен `Prompt` - билет забыт; всё на
    /// диске могло смениться - найденное по проекту устарело.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => {
                self.took(doc);
            }
            Fact::Edited { doc, changes } => {
                let before = self.took(doc);
                if self.find.path.as_ref() == Some(&doc.path) {
                    let before = before.unwrap_or_default();
                    self.find_edited(before, !changes.is_empty(), fx);
                }
            }
            Fact::Resynced(state) => {
                let shown = self.shown_text().map(|shown| shown.revision);
                self.find.docs.clear();
                state.docs.iter().for_each(|doc| _ = self.took(doc));
                self.find.caret = state.caret.clone();
                if self.shown_text().map(|shown| shown.revision) != shown {
                    self.find.replacing = None;
                    if self.finding() {
                        self.seek(false, fx);
                    }
                }
            }
            Fact::Closed { path, .. } => {
                self.find.docs.remove(path);
            }
            Fact::Shown { path, .. } => {
                self.find.shown = path.clone();
                self.find.replacing = None;
                if self.finding() && *path != self.find.path {
                    self.close_find(fx);
                }
            }
            Fact::Caret(caret) => {
                self.find.caret = Some(caret.clone());
                self.find.replacing = None;
            }
            Fact::Reset(part) if self.find.asked.waits_on(*part) => {
                self.find.asked.forget(*part);
                self.forget_find(fx);
            }
            // Ветка сменилась: найденное по проекту устарело.
            Fact::Resync => self.mark_stale(),
            _ => {}
        }
    }

    fn layers(&self) -> Layers {
        let peek = (self.grep.peek.as_ref()).is_some_and(|peek| peek.focused);
        let layers = [(peek, Layer::Peek), (self.finding(), Layer::Search)];

        (layers.into_iter())
            .filter(|(on, _)| *on)
            .fold(Layers::default(), |all, (_, layer)| all.with(layer))
    }

    fn waits_on(&self, part: Part) -> bool {
        self.find.asked.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Поиск по проекту после паузы набора.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.grep.due.map(|at| (at, TYPING_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        self.typing_paused(fx);
    }

    /// Ответы на начатые поиски отбрасываются, строка поиска в файле забыта; копии сводит
    /// повтор владельцев.
    fn reset_after_panic(&mut self) {
        (self.peek_at, self.grep.due) = (None, None);
        self.find.searched.next();
        self.ranked += 1;
        self.find.asked = Pending::default();
        self.find.found = Arc::default();
        (self.find.select, self.find.searching) = (None, false);
        (self.find.typed, self.find.replacing, self.find.path) = Default::default();
    }
}

impl Search {
    /// Номер вхождения, которое выделено в показанном тексте.
    fn selected_found(&self) -> Option<usize> {
        let (start, _) = self.shown_caret()?.selection?;

        (self.find.found)
            .binary_search_by_key(&(start.line, start.column), |&(line, column, _)| {
                (line, column)
            })
            .ok()
    }

    /// Найденное можно заменять: строка замены открыта, вхождения найдены в нынешнем тексте
    /// показанного. Искомое, замена и показанный.
    fn swap_with(&mut self) -> Option<(Query, String, Shown)> {
        let shown = self
            .shown_text()
            .filter(|shown| shown.revision == self.find.found_in)?;
        let (typed, with) = self.find.typed.clone();

        Some((self.query(Some(&typed))?, with?, shown))
    }

    /// Заменяет выделенное вхождение; после правки поиск заново выделит следующее. Без
    /// выделенного вхождения выделяет ближайшее.
    fn replace_one(&mut self, fx: &mut Fx<Self>) {
        let Some(at) = self.selected_found() else {
            return self.jump(0, fx);
        };
        let Some((query, with, shown)) = self.swap_with() else {
            return;
        };
        let (line, start, end) = self.find.found[at];
        let mut swaps = swaps_in_line(&shown.snapshot, (&query, &with), line);
        swaps.retain(|(from, to, _)| (from.column, to.column) == (start, end));
        self.replace(shown, swaps, None, fx);
    }

    /// Заменяет все вхождения в показанном файле одной правкой: одна запись отмены; итог - в
    /// строке статуса после правки.
    fn replace_all(&mut self, fx: &mut Fx<Self>) {
        let Some((query, with, shown)) = self.swap_with() else {
            return;
        };
        let mut lines: Vec<usize> = self.find.found.iter().map(|&(line, ..)| line).collect();
        lines.dedup();
        let mut swaps: Vec<_> = (lines.into_iter())
            .flat_map(|line| swaps_in_line(&shown.snapshot, (&query, &with), line))
            .collect();
        swaps.reverse();
        let count = swaps.len();
        self.replace(shown, swaps, Some(count), fx);
    }

    /// Замена `swaps` в показанном `shown`; ждёт своего `Edited` (`all` - сколько замен всех).
    fn replace(
        &mut self,
        shown: Shown,
        swaps: Vec<(Cursor, Cursor, String)>,
        all: Option<usize>,
        fx: &mut Fx<Self>,
    ) {
        self.find.replacing = Some((shown.revision, all));
        fx.to(TextsMsg::Apply {
            on: On::At {
                path: shown.path,
                revision: shown.revision,
            },
            command: Command::Replace(swaps),
            scroll: ScrollAfter::Reveal,
        });
    }

    /// Показанный текст `path` правлен, прежний номер - `before`: своя замена прошла - поиск
    /// заново выделит следующее (у замены всех - итог в строке статуса), чужая правка - поиск
    /// заново без выбора.
    fn find_edited(&mut self, before: u64, changed: bool, fx: &mut Fx<Self>) {
        let ours =
            (self.find.replacing.take()).filter(|&(revision, _)| revision == before && changed);
        if !self.finding() {
            return;
        }
        if let Some((_, Some(count))) = ours {
            fx.to(NoticeMsg::Done(
                Phrase::Replaced { count, files: 1 }.to_string(),
            ));
        }
        self.seek(ours.is_some(), fx);
    }

    /// Alt+Enter: курсоры с выделением на все найденные, главный - на ближайшем от курсора;
    /// строка поиска закрывается.
    fn select_found(&mut self, fx: &mut Fx<Self>) {
        let Some(shown) = self.shown_text().filter(|_| !self.find.found.is_empty()) else {
            return;
        };
        let found = Arc::clone(&self.find.found);
        let main = next(&found, self.at(), 0);
        let spot = |&(line, start, end): &(usize, usize, usize)| {
            let at = |column| Cursor { line, column };
            (at(start), at(end))
        };
        let mut spots: Vec<_> = (found.iter().enumerate())
            .filter(|&(index, _)| index != main)
            .map(|(_, place)| spot(place))
            .collect();
        spots.push(spot(&found[main]));
        self.close_find(fx);
        fx.to(TextsMsg::Apply {
            on: On::At {
                path: shown.path,
                revision: shown.revision,
            },
            command: Command::Carets(spots),
            scroll: ScrollAfter::Reveal,
        });
    }
}

/// Замены вхождений строки `line` текста `snapshot`: места и тексты.
fn swaps_in_line(
    snapshot: &Snapshot,
    (query, with): (&Query, &str),
    line: usize,
) -> Vec<(Cursor, Cursor, String)> {
    let at = |column| Cursor { line, column };

    (query.swaps(&snapshot.line(line), with).into_iter())
        .map(|(start, end, swap)| (at(start), at(end), swap))
        .collect()
}
