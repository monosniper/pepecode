//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту (у обоих -
//! поле замены и переключатели по Alt+C, Alt+W, Alt+R), быстрое открытие файла, символы, ветки;
//! список найденного в панели. Компонент `Prompt` - строка ввода и списки под ней.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use crate::app::ask::{Asker, Pending, Ticket};
use crate::app::{Fx, Part};
use crate::editor::input_field::Field;
use crate::editor::scroll::{List, WheelInput};
use crate::paint;
use crate::text::{Phrase, Text, t};
use keys::PromptStep;
use msg::{Hit, PromptAnswer, PromptKind, PromptMsg, RowTarget};

pub(crate) mod branches;
pub(crate) mod files;
pub(crate) mod keys;
pub(crate) mod msg;

pub(crate) use files::walk;

/// Строка ввода на месте строки статуса.
#[derive(Debug)]
pub(crate) struct Line {
    pub(crate) ask: PromptKind,
    pub(crate) field: Field,
    /// Поле замены у поиска в файле и по проекту, если строка замены открыта.
    pub(crate) replace: Option<Field>,
    /// Клавиши у поля замены, а не у поля поиска.
    pub(crate) on_replace: bool,
    /// Клавиши у текста редактора, строка поиска в файле открыта: меняет `PromptMsg::KeysTo`.
    pub(crate) in_text: bool,
    /// Номер строки ввода, свой у каждой открытой: по нему ответ буфера обмена находит ту,
    /// что его просила.
    pub(crate) id: u64,
    /// Право ответа спросившему строку; без него - строка старого пути.
    asker: Option<Asker<Prompt>>,
    /// Enter закрывает строку.
    close_on_submit: bool,
    /// Номер последнего набора, ушедшего спросившему.
    seq: u64,
    /// Номер набора, по которому предложен список.
    offered: Option<u64>,
}

impl Line {
    /// Строка ввода вопроса `ask` с текстом `text`; курсор - в конце.
    pub(crate) fn new(ask: PromptKind, text: String) -> Self {
        Self {
            ask,
            field: Field::new(text),
            replace: None,
            on_replace: false,
            in_text: false,
            id: 0,
            asker: None,
            close_on_submit: false,
            seq: 0,
            offered: None,
        }
    }

    /// Поле с номером `id` в карте кадра: при открытой строке замены 1 - поле замены, иначе
    /// поле строки ввода (на экране настроек номер - строка настройки).
    pub(crate) fn field(&self, id: usize) -> &Field {
        match (id, &self.replace) {
            (1, Some(replace)) => replace,
            _ => &self.field,
        }
    }

    pub(in crate::search) fn field_mut(&mut self, id: usize) -> &mut Field {
        match (id, &mut self.replace) {
            (1, Some(replace)) => replace,
            _ => &mut self.field,
        }
    }

    /// Поле, у которого клавиши.
    pub(in crate::search) fn typing(&mut self) -> &mut Field {
        match (self.on_replace, &mut self.replace) {
            (true, Some(replace)) => replace,
            _ => &mut self.field,
        }
    }

    /// Текст замены; без строки замены - `None`.
    pub(crate) fn with(&self) -> Option<&str> {
        self.replace.as_ref().map(|field| field.text.as_str())
    }
}

/// Строка ввода, которую открывает действие `act`.
pub(crate) fn asked(act: pepe_ui::keys::Act) -> Option<PromptKind> {
    use pepe_ui::keys::Act;
    match act {
        Act::FindInFile => Some(PromptKind::Find),
        Act::FindProject => Some(PromptKind::Grep),
        Act::FindFile => Some(PromptKind::File),
        Act::GitBranches => Some(PromptKind::Branch),
        Act::GitCheckout => Some(PromptKind::Checkout),
        Act::GitReview => Some(PromptKind::Review),
        _ => None,
    }
}

/// Строка ввода и список под ней: в окошке, во всплывающем списке веток, в панели файлов.
#[derive(Debug, Default)]
pub(crate) struct Prompt {
    /// Строка ввода, открытая на месте строки статуса или в окошке.
    pub(super) line: Option<Line>,
    /// Список в панели файлов, окошке поиска файла или списке веток.
    pub(super) hits: Vec<Hit>,
    /// Выбранная строка списка и позиция его области просмотра в строках.
    pub(super) hit: usize,
    pub(super) hits_scroll: List,
    /// Панель файлов показывает список, а не дерево.
    pub(super) listing: bool,
    /// Номер следующей открытой строки ввода.
    next: u64,
    /// Вопросы `Board`: копия из поля строки `id` (`cut` - вырезание) или вставка в него.
    clips: Pending<keys::Clip>,
}

impl Prompt {
    /// Открыта строка ввода одного из видов `asks`.
    pub(crate) fn asking(&self, asks: &[PromptKind]) -> bool {
        (self.line.as_ref()).is_some_and(|line| asks.contains(&line.ask))
    }

    /// Строка ввода на месте строки статуса: все, кроме окошек поиска в файле, по проекту,
    /// файлов и символов и поля имени в дереве; `setup_shown` - открыт экран настроек.
    pub(crate) fn status_prompt(&self, setup_shown: bool) -> Option<&Line> {
        let modal = self.asking(&[
            PromptKind::Grep,
            PromptKind::Find,
            PromptKind::File,
            PromptKind::Checkout,
            PromptKind::Branch,
        ]);
        // Имя нового и новое имя правятся в строке дерева.
        let tree = self.asking(&[PromptKind::Create, PromptKind::Rename]);

        // Значение настройки правится в поле на экране настроек.
        let inline = setup_shown && self.asking(&[PromptKind::Gitlab]);

        self.line().filter(|_| !modal && !inline && !tree)
    }

    /// Клавиши у поля открытой строки ввода, а не у текста редактора; предпросмотр поиска по
    /// проекту - у `Search::peeking`.
    pub(crate) fn typing(&self) -> bool {
        (self.line.as_ref()).is_some_and(|line| !line.in_text)
    }

    /// Проект сменился: список найденного прежнего проекта забывается.
    pub(crate) fn forget_project(&mut self) {
        self.hits.clear();
        self.hit = 0;
        self.hits_scroll.reset();
        self.listing = false;
    }

    /// Строка `index` окна поиска файла: имя, каталог, куски набранного в имени, место перехода.
    pub(crate) fn hit_row<'a>(&'a self, index: usize, root_name: &'a str) -> paint::FileRow<'a> {
        let hit = &self.hits[index];
        let (name, dir) = hit.parts(root_name);
        let place = match hit.aim {
            RowTarget::File { place, .. } => place,
            _ => None,
        };

        paint::FileRow {
            path: hit.path().unwrap_or(std::path::Path::new("")),
            name,
            dir,
            letters: &hit.letters,
            place,
        }
    }

    /// Надпись на месте пустого списка окна поиска файла и сводка в его подвале; `files` -
    /// число файлов проекта.
    pub(crate) fn hit_heading(&self, files: usize) -> (&'static str, String) {
        let typed = (self.line.as_ref()).is_some_and(|line| !line.field.text.is_empty());
        let empty = match (files == 0, typed) {
            (true, _) => t(Text::ReadingFileList),
            (false, false) => t(Text::FileNameHint),
            (false, true) => t(Text::NothingFound),
        };
        let total = Phrase::OfFiles {
            found: self.hits.len(),
            files,
        }
        .to_string();

        (empty, total)
    }

    /// Открыто окошко поиска по проекту.
    pub(crate) fn grepping(&self) -> bool {
        self.asking(&[PromptKind::Grep])
    }
    /// Открыт выбор ветки: список - в окошке под кнопкой ветки.
    pub(crate) fn branch_popup(&self) -> bool {
        self.asking(&[PromptKind::Checkout, PromptKind::Branch])
    }
    /// Открыт поиск файла по имени: его список - в окошке посреди редактора.
    pub(crate) fn listing_modal(&self) -> bool {
        self.asking(&[PromptKind::File])
    }

    /// Открытая строка ввода.
    pub(crate) fn line(&self) -> Option<&Line> {
        self.line.as_ref()
    }

    /// Открытая строка ввода для правки её поля.
    pub(super) fn line_mut(&mut self) -> Option<&mut Line> {
        self.line.as_mut()
    }

    /// Текст поля открытой строки ввода становится `text`.
    pub(crate) fn set_text(&mut self, text: String) {
        if let Some(line) = &mut self.line {
            line.field.set(text);
        }
    }

    /// Список найденного показан в панели файлов.
    pub(crate) fn listing(&self) -> bool {
        self.listing
    }

    pub(crate) fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// Выбранная строка списка найденного.
    pub(crate) fn hit(&self) -> usize {
        self.hit
    }

    /// Выбрана строка `hit` списка найденного.
    pub(crate) fn pick_hit(&mut self, hit: usize) {
        self.hit = hit;
    }

    /// Верхняя строка прокрутки списка найденного.
    pub(crate) fn hits_top(&self) -> f64 {
        self.hits_scroll.top()
    }

    /// Окошко поиска по файлу для кадра: `counter` - номер выделенного вхождения и число
    /// вхождений (`App::counter`), `bad` - ошибка в выражении для показа, `switches` -
    /// переключатели поиска.
    pub(crate) fn findbar_view<'a>(
        &'a self,
        counter: (Option<usize>, usize),
        bad: Option<&'a str>,
        switches: [bool; 3],
    ) -> Option<paint::FindView<'a>> {
        let line = self.line().filter(|line| line.ask == PromptKind::Find)?;
        let counter = Some(counter).filter(|&(_, count)| count > 0 || !line.field.text.is_empty());

        Some(paint::FindView {
            input: line.field.input(),
            replace: line.replace.as_ref().map(|field| field.input()),
            on_replace: line.on_replace,
            focus: !line.in_text,
            switches,
            counter,
            bad,
        })
    }

    #[cfg(test)]
    pub(crate) fn push_hit(&mut self, hit: Hit) {
        self.hits.push(hit);
    }

    /// Шаг доезда прокрутки списка найденного; `true` - доезд идёт.
    pub(crate) fn animate_hits(&mut self, now: Instant, page: usize) -> bool {
        self.hits_scroll.step(self.hits.len(), page, now)
    }

    /// Колесо над списком найденного; `true` - список сдвинулся.
    pub(crate) fn wheel_hits(&mut self, wheel: WheelInput, now: Instant, page: usize) -> bool {
        self.hits_scroll.wheel(wheel, now, self.hits.len(), page)
    }

    /// Список найденного в панели прячется, клавиши остаются, где были.
    pub(crate) fn hide_listing(&mut self) {
        self.listing = false;
    }

    /// Файлы переехали: строки найденного ведут к новым путям; `moved` - новый путь старого.
    pub(crate) fn hits_moved(&mut self, moved: impl Fn(&Path) -> Option<PathBuf>) {
        for hit in &mut self.hits {
            if let RowTarget::File { path, .. } = &mut hit.aim
                && let Some(new) = moved(path)
            {
                *path = new;
            }
        }
    }

    /// Открывает строку ввода `line` вместо открытой; прежняя - в ответе.
    pub(crate) fn replace_line(&mut self, mut line: Line) -> Option<Line> {
        (line.id, self.next) = (self.next, self.next + 1);
        self.line.replace(line)
    }

    /// Список найденного `hits` с выбором на первой строке; `listing` - в панели файлов.
    pub(crate) fn offer_hits(&mut self, hits: Vec<Hit>, listing: bool) {
        (self.hits, self.hit, self.listing) = (hits, 0, listing);
        self.hits_scroll.reset();
    }

    /// Список найденного прокручивается к выбранной строке среди `page` видимых.
    pub(crate) fn reveal_hit(&mut self, page: usize) {
        self.hits_scroll.show(self.hit, page);
    }

    /// Закрывает строку ввода и отдаёт её.
    pub(crate) fn take_line(&mut self) -> Option<Line> {
        self.line.take()
    }
}

impl crate::app::Component for Prompt {
    const PART: crate::app::Part = crate::app::Part::Prompt;
    type Msg = PromptMsg;
    type Answer = PromptAnswer;

    fn handle(&mut self, msg: PromptMsg, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.handle_msg(msg, fx);
    }

    /// Строка сброшенного спросившего закрывается без ответа.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        if let crate::app::Fact::Reset(part) = fact {
            self.clips.forget(*part);
            self.forget_asker(*part, fx);
        }
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let layers = [
            (self.typing(), Layer::Prompt),
            (self.listing, Layer::PromptList),
        ];

        (layers.into_iter())
            .filter(|(on, _)| *on)
            .fold(Layers::default(), |all, (_, layer)| all.with(layer))
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.clips.waits_on(part)
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {}

    /// Строка ввода закрывается без ответа, вопросы `Board` забываются; список в панели
    /// остаётся.
    fn reset_after_panic(&mut self) {
        self.line = None;
        self.clips = Pending::default();
    }
}

/// Строка ввода по вопросу (`PromptMsg`): открыть вместо прежней, закрыть, клавиши - полю или
/// тексту, поле замены; ответы спросившему - набранное, Enter, закрытие.
impl Prompt {
    fn handle_msg(&mut self, msg: PromptMsg, fx: &mut Fx<Self>) {
        match msg {
            PromptMsg::Ask {
                kind,
                text,
                select,
                replace,
                close_on_submit,
                asker,
            } => {
                // Поле имени встаёт в строку дерева: список найденного уступает дереву.
                if matches!(kind, PromptKind::Create | PromptKind::Rename) {
                    self.listing = false;
                }
                let mut line = Line::new(kind, text);
                if let Some((from, to)) = select {
                    line.field.place(from, false);
                    line.field.place(to, true);
                }
                if let Some(with) = replace {
                    line.on_replace = with.is_empty();
                    line.replace = Some(Field::new(with));
                }
                (line.asker, line.close_on_submit) = (Some(asker), close_on_submit);
                if let Some(old) = self.replace_line(line) {
                    dropped(old, kind, fx);
                }
            }
            PromptMsg::Offer { to, seq, hits } => {
                if !self.offered(to, seq, hits) {
                    return;
                }
            }
            PromptMsg::HitPress { row, shift } => {
                if !self.by_question() || row >= self.hits.len() {
                    return;
                }
                self.hit = row;
                self.typed(shift, fx);
            }
            PromptMsg::Close(ticket) => {
                if (self.line.as_ref())
                    .is_some_and(|line| line.asker.as_ref().is_some_and(|a| a.of(ticket)))
                {
                    self.line = None;
                }
            }
            PromptMsg::Dismiss => self.dismiss(fx),
            PromptMsg::KeysTo { field } => {
                if !self.keys_in_text(!field) {
                    return;
                }
            }
            PromptMsg::ToggleReplace => {
                if !self.toggle_replace() {
                    return;
                }
                self.retyped(fx);
            }
            PromptMsg::Answered(ticket, answer) => return self.clipped(ticket, answer, fx),
        }
        fx.redraw();
    }

    /// Открыта строка по вопросу.
    pub(crate) fn by_question(&self) -> bool {
        (self.line.as_ref()).is_some_and(|line| line.asker.is_some())
    }

    /// Строка по вопросу закрыта: спросившему - `Dismissed`.
    fn dismiss(&mut self, fx: &mut Fx<Self>) {
        if !self.by_question() {
            return;
        }
        if let Some(asker) = self.line.take().and_then(|line| line.asker) {
            fx.answer(asker, PromptAnswer::Dismissed);
        }
    }

    /// Сброшен `part`: его строка закрывается без ответа.
    fn forget_asker(&mut self, part: Part, fx: &mut Fx<Self>) {
        let asked = |line: &Line| line.asker.as_ref().is_some_and(|a| a.is_from(part));
        if self.line.as_ref().is_some_and(asked) {
            self.line = None;
            fx.redraw();
        }
    }

    /// Список `hits` строки с билетом `to` по набору `seq`; `false` - отброшен. В окошке веток
    /// буквы набранного отмечены в именах; выбор - на той же строке по подписи, если набор тот
    /// же, иначе на первой; заголовок группы не выбирается.
    fn offered(&mut self, to: Ticket, seq: u64, mut hits: Vec<Hit>) -> bool {
        let Some(line) = self.line.as_mut() else {
            return false;
        };
        if !line.asker.as_ref().is_some_and(|asker| asker.of(to)) || line.seq != seq {
            return false;
        }
        if matches!(line.ask, PromptKind::Branch | PromptKind::Checkout) {
            let query = crate::search::fuzzy::Query::new(&line.field.text);
            for hit in &mut hits {
                hit.letters = (query.find(&hit.label)).map_or(Vec::new(), |found| found.letters());
            }
        }
        let kept = (line.offered == Some(seq))
            .then(|| self.hits.get(self.hit).map(|hit| hit.label.clone()))
            .flatten();
        line.offered = Some(seq);
        let title = |hit: &Hit| matches!(hit.aim, RowTarget::Title);
        let kept = kept.and_then(|label| hits.iter().position(|hit| hit.label == label));
        let first = hits.iter().position(|hit| !title(hit));
        self.offer_hits(hits, false);
        self.hit = kept.or(first).unwrap_or(0);

        true
    }

    /// Набранное строки по вопросу изменилось: спросившему - `Typing`.
    pub(crate) fn retyped(&mut self, fx: &mut Fx<Self>) {
        let Some(line) = self.line.as_mut() else {
            return;
        };
        let Some(asker) = &line.asker else {
            return;
        };
        line.seq += 1;
        let (text, with) = (line.field.text.clone(), line.with().map(str::to_owned));
        fx.update(
            asker,
            PromptAnswer::Typing {
                text,
                with,
                seq: line.seq,
            },
        );
    }

    /// Enter в строке по вопросу (`back` - с Shift): спросившему - `Typed`; строка, которую
    /// Enter закрывает, закрыта.
    fn typed(&mut self, back: bool, fx: &mut Fx<Self>) {
        let Some(line) = self.line.as_ref() else {
            return;
        };
        let text = line.field.text.clone();
        let listed = matches!(
            line.ask,
            PromptKind::File | PromptKind::Branch | PromptKind::Checkout
        );
        let picked = (self.hits.get(self.hit)).filter(|_| listed).cloned();
        match line.close_on_submit {
            true => {
                if let Some(asker) = self.line.take().and_then(|line| line.asker) {
                    fx.answer(asker, PromptAnswer::Typed { text, picked, back });
                }
            }
            false => {
                if let Some(asker) = &line.asker {
                    fx.update(asker, PromptAnswer::Typed { text, picked, back });
                }
            }
        }
    }

    /// Шаг клавиши строки по вопросу - ответом спросившему; остальное - старым путём
    /// (`App::prompt_key`). Стрелки и F3 в поле поиска в файле - Enter вперёд или назад.
    fn answer_step(&mut self, step: PromptStep, fx: &mut Fx<Self>) -> PromptStep {
        if !self.by_question() {
            return step;
        }
        match step {
            PromptStep::Refresh => self.retyped(fx),
            PromptStep::ToggleReplace => {
                self.toggle_replace();
                self.retyped(fx);
            }
            PromptStep::Submit(back) => self.typed(back, fx),
            PromptStep::Jump(step) => self.typed(step < 0, fx),
            PromptStep::Dismiss => self.dismiss(fx),
            step => return step,
        }

        PromptStep::Redraw
    }
}

/// Строка закрыта строкой `new` вместо неё: спросившему - `Dismissed`; у строки старого пути
/// другого вида забывается место, открывшее её.
fn dropped(old: Line, new: PromptKind, fx: &mut Fx<Prompt>) {
    let kind = old.ask;
    match old.asker {
        Some(asker) => fx.answer(asker, PromptAnswer::Dismissed),
        None if kind != new => {
            // мост: Т12а
            fx.legacy("строка старого пути", move |app| {
                let opened = crate::chrome::toggle_buttons::OpenOverlay::Prompt(kind);
                app.parts.chrome.forget_opener(opened);
                app.left_prompt(kind);
            });
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{press, press_ru};

    #[test]
    fn undo_in_the_prompt_leaves_the_tab_alone() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        crate::app::tests::opened(&mut app, 0);
        app.parts
            .texts
            .apply(app.parts.panes.get(0), pepe_core::Command::Type("b".into()));
        press(&mut app, "Ctrl+F");
        press(&mut app, "X");
        // Ctrl+Z в русской раскладке: Я на месте Z.
        press_ru(&mut app, "Ctrl+я");
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "");
        press(&mut app, "Ctrl+Z");
        assert_eq!(crate::app::tests::text(&app), "ba");
        press(&mut app, "Ctrl+Y");
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "x");
        assert_eq!(crate::app::tests::text(&app), "ba");
    }

    #[test]
    fn alt_letters_flip_switches_and_ctrl_r_toggles_the_replace_row() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        crate::app::tests::opened(&mut app, 0);
        press(&mut app, "Ctrl+F");
        // Буква по месту клавиши: Ц в русской раскладке - на месте W.
        press(&mut app, "Alt+C");
        press_ru(&mut app, "Alt+ц");
        press(&mut app, "Alt+R");
        assert_eq!(app.parts.search.switches(), [true, true, true]);
        press(&mut app, "Alt+C");
        assert_eq!(app.parts.search.switches(), [false, true, true]);
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "");
        press(&mut app, "Ctrl+R");
        assert!(app.parts.prompt.line().unwrap().on_replace);
        press(&mut app, "X");
        press(&mut app, "Tab");
        press(&mut app, "Y");
        let prompt = app.parts.prompt.line().unwrap();
        assert_eq!(
            (prompt.field.text.as_str(), prompt.with()),
            ("y", Some("x"))
        );
        press(&mut app, "Ctrl+R");
        assert!(app.parts.prompt.line().unwrap().replace.is_none());
    }

    #[test]
    fn reset_after_panic_prompt_on_ask_forgets_the_question_and_the_next_opens() {
        use crate::app::harness::{Harness, Part, Scene, Step, scenario};
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Prompt, Step::Msg("Ask"));
            h.key("Ctrl+F");
            h.key("Ctrl+F");
        };
        let scene = |s: Scene| s.project(&[("a.txt", "а")]).open("a.txt");
        let h = scenario!(Prompt, scene: scene, steps: fall);
        assert!(h.view::<Prompt>().by_question());
        h.copies_agree();
    }
}
