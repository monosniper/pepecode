//! Вход `Search`: сообщения, факты (копии текстов, показа, курсора), сроки и сброс; поиск по
//! проекту (C16) - строка у `Prompt` по вопросу, поиск своим потоком после паузы набора, выбор
//! строки списка, флажки и колесо окошка, цвета кусков у `Parse`, замена по файлам проекта своим
//! потоком и правкой открытых текстов у `Texts`; предпросмотр найденного - `peek.rs`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{Command, Cursor, Encoding, Snapshot};
use pepe_ui::keys::Act;

use super::selected_line;
use crate::app::ask::{Never, Pending, Ticket};
use crate::app::{Answer, Cx, Fact, Fx, Keep, Layer, Layers, Part, Reply};
use crate::chrome::busy::msg::{BackgroundWork, BusyMsg};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::pointer::msg::WheelInput;
use crate::editor::texts::msg::{Aim, How, On, ScrollAfter, TextsMsg};
use crate::frame::derive::finder_page;
use crate::infra::answers::Key;
use crate::lang::parse::msg::ParseMsg;
use crate::lang::syntax::Colors;
use crate::search::Search;
use crate::search::msg::{ReplaceResult, SearchKind, SearchMsg, SearchResults};
use crate::search::project_search::{Entry, flow::Typed, replace::replace_files, scan};
use crate::search::prompt::Prompt;
use crate::search::prompt::msg::{PromptAnswer, PromptKind, PromptMsg};
use crate::text::{Phrase, Text, t};
use crate::viewers::ViewKind;

/// Имя срока в трассе.
const TYPING_DEADLINE: &str = "набор";
/// Имя срока доезда списка окошка в трассе.
const GLIDE_DEADLINE: &str = "доезд списка";
/// Шаг доезда прокрутки списка: кадр за кадром.
const GLIDE_FRAME: std::time::Duration = std::time::Duration::from_millis(16);
/// Поток поиска по проекту в трассе.
const GREP_THREAD: &str = "поиск по проекту";
/// Поток замены по проекту в трассе.
const REPLACE_THREAD: &str = "замена по проекту";

impl crate::app::Component for Search {
    const PART: Part = Part::Search;
    type Msg = SearchMsg;
    type Answer = Never;

    fn handle(&mut self, msg: SearchMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            SearchMsg::Open {
                kind: SearchKind::Grep,
                replace,
            } => self.open_grep(replace, cx, fx),
            msg @ (SearchMsg::Open {
                kind: SearchKind::File,
                ..
            }
            | SearchMsg::Files { .. }
            | SearchMsg::Ranked { .. }) => self.file_msg(msg, cx, fx),
            SearchMsg::Open { kind, replace } => {
                if kind == SearchKind::Find && self.grep.peek.is_some() {
                    self.dismiss_grep(fx);
                }
                self.open(kind, replace, fx);
            }
            SearchMsg::Found {
                id,
                revision,
                found,
            } => self.arrived((id, revision), found, fx),
            SearchMsg::Jump(step) => self.jump(step, fx),
            SearchMsg::Switch(switch) => self.switched(switch, cx, fx),
            SearchMsg::ReplaceOne => self.replace_one(fx),
            SearchMsg::ReplaceAll if self.grepping() => self.replace_project(cx, fx),
            SearchMsg::ReplaceAll => self.replace_all(fx),
            SearchMsg::GrepDone { id, found } => self.grep_arrived(id, found, cx, fx),
            SearchMsg::Replaced(replaced) => self.replaced(replaced, cx, fx),
            SearchMsg::Line(act) => self.line_key(act, cx, fx),
            SearchMsg::LinePress { row, shift } => self.line_press(row, shift, cx, fx),
            SearchMsg::Check(row) => self.check(row, fx),
            SearchMsg::Leave { at } => self.leave(at, fx),
            SearchMsg::Colored { path, colors } => self.colored(&path, &colors, fx),
            SearchMsg::WheelGrep(wheel) => self.wheel(wheel, cx, fx),
            SearchMsg::Answered(ticket, Answer::Prompt(answer))
                if self.find.asked.get(ticket) == Some(&SearchKind::Grep) =>
            {
                self.grep_answered(ticket, *answer, cx, fx);
            }
            msg @ SearchMsg::Answered(ticket, Answer::Prompt(_))
                if self.find.asked.get(ticket) == Some(&SearchKind::File) =>
            {
                self.file_msg(msg, cx, fx);
            }
            SearchMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Копии текстов, показа и курсора; правка показанного при открытой строке - поиск заново;
    /// показ сменился - строка поиска в файле закрыта; кадр - шаг доезда списка окошка (едет -
    /// свой срок); сброшен `Prompt` - билет забыт; всё на диске могло смениться - найденное по
    /// проекту устарело.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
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
                if let Some(path) = path {
                    self.place_peek(path, cx, fx);
                }
                self.find.replacing = None;
                if self.finding() && *path != self.find.path {
                    self.close_find(fx);
                }
            }
            Fact::Caret(caret) => {
                self.find.caret = Some(caret.clone());
                self.find.replacing = None;
            }
            Fact::Frame => {
                let gliding = self.animate_grep(cx.now, finder_page(&cx.geometry));
                self.grep.glide = gliding.then(|| cx.now + GLIDE_FRAME);
            }
            Fact::Reset(part) if self.find.asked.waits_on(*part) => {
                self.find.asked.forget(*part);
                self.forget_find(fx);
            }
            // Ветка сменилась, файлы изменили вне редактора: найденное по проекту устарело.
            Fact::Resync => self.mark_stale(),
            Fact::DiskChanged(batch, lost) if *lost || !batch.foreign.is_empty() => {
                self.mark_stale();
                self.files_moved(batch, cx, fx);
            }
            Fact::ProjectClosing => self.forget_project(),
            _ => {}
        }
    }

    fn layers(&self) -> Layers {
        let layers = [
            (self.grepping(), Layer::Peek),
            (self.finding(), Layer::Search),
        ];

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
        let typing = self.grep.due.map(|at| (at, TYPING_DEADLINE));
        let glide = self.grep.glide.map(|at| (at, GLIDE_DEADLINE));

        typing.into_iter().chain(glide).min()
    }

    /// Набор затих - поиск по проекту; список едет - кадр.
    fn on_deadline(&mut self, now: Instant, cx: &mut Cx, fx: &mut Fx<Self>) {
        if self.grep.due.is_some_and(|at| at <= now) {
            self.grep_due(cx, fx);
        }
        if self.grep.glide.take_if(|at| *at <= now).is_some() {
            fx.redraw();
        }
    }

    /// Ответы на начатые поиски отбрасываются, строки поиска в файле и по проекту забыты,
    /// найденное по проекту и предпросмотр сброшены; копии сводит повтор владельцев.
    fn reset_after_panic(&mut self) {
        self.grep.clear();
        (self.peek_at, self.grep.peek, self.grep.glide) = (None, None, None);
        self.find.searched.next();
        (self.ranked, self.typed_file) = (self.ranked + 1, Default::default());
        self.find.asked = Pending::default();
        self.find.found = Arc::default();
        (self.find.select, self.find.searching) = (None, false);
        (self.find.typed, self.find.replacing, self.find.path) = Default::default();
    }
}

impl Search {
    /// Переключатель поиска сменился: поиск в файле и по проекту - заново.
    fn switched(&mut self, switch: crate::paint::SearchToggle, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.switch(switch);
        if self.finding() {
            self.seek(true, fx);
        }
        if self.grepping() {
            self.retype(self.grep.typed.0.clone(), cx, fx);
        }
        fx.redraw();
    }

    /// Билет открытого окошка поиска по проекту.
    fn grep_ticket(&self) -> Option<Ticket> {
        self.find.asked.find(|kind| *kind == SearchKind::Grep)
    }

    /// Окошко поиска по проекту открыто.
    fn grepping(&self) -> bool {
        self.grep_ticket().is_some()
    }

    /// Ctrl+Shift+F, Ctrl+Shift+R (`replace` - с полем замены): окошко поиска по проекту с
    /// выделенным в одну строку показанного текста, без него - с прежним искомым и его списком;
    /// строка поиска в файле закрывается. Без проекта - ничего.
    fn open_grep(&mut self, replace: bool, cx: &mut Cx, fx: &mut Fx<Self>) {
        if cx.root.is_none() {
            return;
        }
        let shown = self.find.shown.clone();
        let caret = (self.find.caret.as_ref()).filter(|caret| Some(&caret.path) == shown.as_ref());
        let text = (self.text(shown.as_ref()))
            .and_then(|text| selected_line(caret, &text.snapshot))
            .unwrap_or_else(|| self.grep.query.clone());
        if self.finding() {
            self.close_find(fx);
        }
        self.ask_grep(text.clone(), replace.then(String::new), fx);
        self.start_peek(shown);
        self.retype(text, cx, fx);
    }

    /// Строка поиска по проекту с текстом `text` и полем замены `with` вместо своей прежней.
    fn ask_grep(&mut self, text: String, with: Option<String>, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.grep_ticket() {
            self.find.asked.take(ticket);
            fx.to(PromptMsg::Close(ticket));
        }
        let (ticket, asker) = fx.ask::<Prompt>();
        fx.to(PromptMsg::Ask {
            kind: PromptKind::Grep,
            text,
            select: None,
            replace: with.clone(),
            close_on_submit: false,
            asker,
        });
        self.find.asked.wait(ticket, SearchKind::Grep);
        self.grep.typed.1 = with;
    }

    /// Набрано искомое `text`: то же с найденным - предпросмотр выбранной строки, новое -
    /// поиск после паузы набора.
    fn retype(&mut self, text: String, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.grep.typed.0 = text.clone();
        if let Typed::Same = self.grep_typed(text, cx.now)
            && !self.grep.lines.is_empty()
        {
            self.peek(cx, fx);
        }
        fx.redraw();
    }

    /// Ответ строки окошка: набранное - поиск заново, если искомое сменилось; Enter - открыть
    /// выбранную строку (с Shift - в соседней панели); закрыта - предпросмотр уходит.
    fn grep_answered(
        &mut self,
        ticket: Ticket,
        answer: PromptAnswer,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        match answer {
            PromptAnswer::Typing { text, with, .. } => {
                self.grep.typed.1 = with;
                match text != self.grep.typed.0 {
                    true => self.retype(text, cx, fx),
                    false => fx.redraw(),
                }
            }
            PromptAnswer::Typed { back, .. } => self.accept(back, cx, fx),
            PromptAnswer::Dismissed => {
                self.find.asked.take(ticket);
                self.end_peek(false, fx);
                self.grep.reset();
                fx.redraw();
            }
        }
    }

    /// Строка поиска в файле открывается вместо окошка: оно закрыто без ответа, предпросмотр
    /// уходит.
    fn dismiss_grep(&mut self, fx: &mut Fx<Self>) {
        self.end_peek(false, fx);
        self.close_grep(fx);
    }

    /// Окошко закрыто без ответа строки, поиск в работе остаётся без получателя.
    fn close_grep(&mut self, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.grep_ticket() {
            self.find.asked.take(ticket);
            fx.to(PromptMsg::Close(ticket));
        }
        self.grep.reset();
        fx.redraw();
    }

    /// Набор затих: поиск набранного своим потоком (кодировки не UTF-8 - по копиям открытых);
    /// ответ из общего кэша - сразу, свежий - следом, если он другой. Не нашлось ничего -
    /// близкое имя из проекта.
    fn grep_due(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        self.grep.due = None;
        let Some(root) = cx.root.as_deref().map(PathBuf::from) else {
            return;
        };
        let Some((query, (text, flags), id, searches, latest)) = self.grep_job(self.grepping())
        else {
            return;
        };
        let encodings: scan::Encodings = (self.find.docs.iter())
            .filter(|(_, held)| held.encoding != Encoding::UTF8)
            .map(|(path, held)| (path.clone(), held.encoding))
            .collect();
        let key = Key::project(format!("grep {} {flags:?} {text}", root.display()));
        let lost = SearchMsg::GrepDone {
            id,
            found: SearchResults {
                query: text.clone(),
                flags,
                lines: Arc::default(),
                more: false,
                guess: None,
            },
        };
        let job = move |reply: Reply<Search>| {
            // Набрано новое искомое: этот поиск бросает работу на любом шаге.
            let stale = || !latest.is_current(id);
            let fetch = || {
                let (lines, more) = scan::search(&root, &query, &encodings, &stale);
                let guess = (lines.is_empty() && !stale() && !query.flags().regex)
                    .then(|| scan::guess(&root, &text, &stale))
                    .flatten();

                (!stale()).then(|| SearchResults {
                    query: text.clone(),
                    flags,
                    lines: lines.into(),
                    more,
                    guess,
                })
            };
            searches.answer(key, fetch, |found| {
                reply.send(SearchMsg::GrepDone { id, found });
            });
            reply.end();
        };
        fx.stream(GREP_THREAD, job, lost, Keep::Detach);
    }

    /// Ответ поиска `id`: устаревший отброшен; иначе список, предпросмотр выбранной строки и
    /// цвета кусков кода найденного - поиск читал файлы с диска.
    fn grep_arrived(&mut self, id: u64, found: SearchResults, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some(files) = self.grep_done(id, found) else {
            return;
        };
        self.peek(cx, fx);
        fx.redraw();
        if !files.is_empty() {
            fx.to(ParseMsg::Color {
                files,
                from_tabs: false,
            });
        }
    }

    /// Клавиша окошка: стрелки и страницы списка выбирают строку, Enter открывает её; страница
    /// предпросмотра листает его.
    fn line_key(&mut self, act: Act, cx: &mut Cx, fx: &mut Fx<Self>) {
        let page = finder_page(&cx.geometry);
        let (count, picked) = (self.grep.lines.len(), self.grep.picked);
        match crate::editor::keys::pick(Some(act), picked, (count, page), false, |_| false) {
            Some(index) => self.pick(index, page, cx, fx),
            None if matches!(act, Act::ListAccept | Act::FindSelectFound) => {
                self.accept(false, cx, fx);
            }
            None if act == Act::ListOpenAside => self.accept(true, cx, fx),
            None if matches!(
                act,
                Act::CaretPageUp
                    | Act::CaretPageDown
                    | Act::CaretPageUpSelect
                    | Act::CaretPageDownSelect
            ) =>
            {
                self.page_peek(act, cx, fx);
            }
            None => {}
        }
    }

    /// Нажатие на строку `row` списка: строка файла - его первая найденная; второе нажатие
    /// подряд открывает её (`shift` - в соседней панели). В пустом списке стоит подсказка о
    /// близком имени: нажатие ищет его.
    fn line_press(&mut self, row: usize, shift: bool, cx: &mut Cx, fx: &mut Fx<Self>) {
        if self.grep.lines.is_empty() && self.grep.guess.is_some() {
            return self.guess(cx, fx);
        }
        let index = match self.grep.entries().get(row) {
            Some(Entry::File(first, _) | Entry::Hit(first)) => *first,
            None => return,
        };
        match self.grep_press(index, cx.now) {
            true => self.open_line(index, shift, fx),
            false => self.pick(index, finder_page(&cx.geometry), cx, fx),
        }
    }

    /// Выбрана строка `index`; список прокручен, чтобы она была видна среди `page` видимых.
    fn pick(&mut self, index: usize, page: usize, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.pick_line(index, page);
        self.peek(cx, fx);
        fx.redraw();
    }

    /// Enter: в пустом списке с подсказкой - искать её, иначе открыть выбранную строку.
    fn accept(&mut self, aside: bool, cx: &mut Cx, fx: &mut Fx<Self>) {
        match self.grep.lines.is_empty() && self.grep.guess.is_some() {
            true => self.guess(cx, fx),
            false => self.open_line(self.grep.picked, aside, fx),
        }
    }

    /// Подсказанное близкое имя встаёт в строку вместо набранного и ищется.
    fn guess(&mut self, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some(guess) = self.take_guess() else {
            return;
        };
        self.ask_grep(guess.clone(), self.grep.typed.1.clone(), fx);
        self.retype(guess, cx, fx);
    }

    /// Найденная строка `index` открывается насовсем (`aside` - в соседней панели), окошко
    /// закрывается; временная вкладка предпросмотра остаётся обычной.
    fn open_line(&mut self, index: usize, aside: bool, fx: &mut Fx<Self>) {
        let Some(line) = self.grep.lines.get(index) else {
            return;
        };
        let (path, start) = (
            line.path.clone(),
            Cursor {
                line: line.line,
                column: line.column,
            },
        );
        self.end_peek(true, fx);
        self.close_grep(fx);
        fx.to(TextsMsg::Open {
            path,
            at: Some(Aim::center(start, false)),
            how: How::jump(true, aside),
        });
    }

    /// Ctrl+нажатие в предпросмотре: показанный файл - насовсем на месте `at`, окошко закрыто.
    fn leave(&mut self, at: Cursor, fx: &mut Fx<Self>) {
        let Some(path) = self.find.shown.clone().filter(|_| self.grepping()) else {
            return;
        };
        self.end_peek(true, fx);
        self.close_grep(fx);
        fx.to(TextsMsg::Open {
            path,
            at: Some(Aim::center(at, false)),
            how: How::jump(true, false),
        });
    }

    /// Флажок замены у строки `row` списка.
    fn check(&mut self, row: usize, fx: &mut Fx<Self>) {
        if self.check_file(row) {
            fx.redraw();
        }
    }

    /// Колесо над списком окошка.
    fn wheel(&mut self, wheel: WheelInput, cx: &Cx, fx: &mut Fx<Self>) {
        if self.wheel_grep(wheel, cx.now, finder_page(&cx.geometry)) {
            fx.redraw();
        }
    }

    /// Цвета строк файла `path` готовы: его строки в списке перекрашиваются.
    fn colored(&mut self, path: &Path, colors: &Colors, fx: &mut Fx<Self>) {
        if self.recolor(path, colors) {
            fx.redraw();
        }
    }

    /// "Заменить все" в окошке: искомое заменяется шаблоном во всех файлах проекта, кроме
    /// снятых флажком, своим потоком; открытые тексты - по своим копиям, правкой `Texts` по
    /// ответу. Поиск идёт или список пуст - ничего.
    fn replace_project(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let (Some((query, skipped)), Some(with), Some(root)) = (
            self.replace_job(),
            self.grep.typed.1.clone(),
            cx.root.as_deref().map(PathBuf::from),
        ) else {
            return;
        };
        let open: HashMap<PathBuf, Snapshot> = (self.find.docs.iter())
            .filter(|(path, held)| held.supported && ViewKind::of(path).edits_text())
            .map(|(path, held)| (path.clone(), held.snapshot.clone()))
            .collect();
        let by = fx.by();
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::Replacing,
            by,
        });
        let job = move || {
            let files = scan::project_files(&root, &|| false);
            let replaced = replace_files(&root, &files, (&query, &with), (&open, &skipped));

            SearchMsg::Replaced(replaced)
        };
        let lost = ReplaceResult {
            failed: vec![crate::infra::guard::NOTICE.into()],
            ..ReplaceResult::default()
        };
        fx.background(REPLACE_THREAD, job, SearchMsg::Replaced(lost));
    }

    /// Итог замены по проекту: правки открытых текстов - `Texts`, если их текст с тех пор не
    /// менялся (иначе - в отказы); найденное устарело и ищется заново; итог - в строке статуса.
    fn replaced(&mut self, replaced: ReplaceResult, cx: &mut Cx, fx: &mut Fx<Self>) {
        let by = fx.by();
        fx.to(BusyMsg::End {
            work: BackgroundWork::Replacing,
            by,
        });
        let ReplaceResult {
            tabs,
            written,
            mut failed,
        } = replaced;
        let (mut count, mut files) = (written.iter().sum::<usize>(), written.len());
        for (path, revision, swaps) in tabs {
            if self.find.docs.get(&path).map(|held| held.revision) != Some(revision) {
                let name = (cx.root.as_deref()).map_or(path.as_path(), |root| {
                    crate::infra::util::relative(&path, root)
                });
                failed.push(format!("{}: {}", name.display(), t(Text::ChangedMeanwhile)));
                continue;
            }
            (count, files) = (count + swaps.len(), files + 1);
            fx.to(TextsMsg::Apply {
                on: On::At { path, revision },
                command: Command::Replace(swaps),
                scroll: ScrollAfter::Stay,
            });
        }
        self.mark_stale();
        if self.grepping() {
            self.retype(self.grep.typed.0.clone(), cx, fx);
        }
        let done = Phrase::Replaced { count, files }.to_string();
        if failed.is_empty() {
            return fx.to(NoticeMsg::Done(done));
        }
        let failed = failed.join(", ");
        let failed = Phrase::NotReplaced {
            done: &done,
            failed: &failed,
        };
        fx.to(NoticeMsg::Fail(failed.to_string()));
    }
}
