//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту (у обоих -
//! поле замены и переключатели по Alt+C, Alt+W, Alt+R), быстрое открытие файла, символы, ветки;
//! список найденного в панели. Компонент `Prompt` - строка ввода и списки под ней.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use crate::app::Fx;
use crate::app::ask::{Asker, Pending, Ticket};
use crate::editor::input_field::Field;
use crate::editor::scroll::List;
use crate::paint;
use crate::text::{Phrase, Text, t};
use msg::{Entered, Hit, PromptAnswer, PromptKind, RowTarget};

pub(crate) mod branches;
mod handle;
pub(crate) mod keys;
pub(crate) mod msg;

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
    /// Право ответа спросившему список в панели.
    listed: Option<Asker<Prompt>>,
    /// Корень открытого проекта (копия `ProjectOpened`).
    project: Option<PathBuf>,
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

    /// Список найденного `hits` с выбором на первой строке.
    fn offer_hits(&mut self, hits: Vec<Hit>) {
        (self.hits, self.hit) = (hits, 0);
        self.hits_scroll.reset();
    }

    /// Закрывает строку ввода значения настройки и отдаёт набранное в ней.
    pub(crate) fn take_setting(&mut self) -> Option<String> {
        let line = self.line.take_if(|line| line.ask == PromptKind::Gitlab)?;

        Some(line.field.text)
    }
}

/// Строка ввода по вопросу: ответы спросившему - набранное, Enter, закрытие.
impl Prompt {
    /// Открыта строка по вопросу.
    #[cfg(test)]
    pub(crate) fn by_question(&self) -> bool {
        (self.line.as_ref()).is_some_and(|line| line.asker.is_some())
    }

    /// Строка закрыта: спросившему - `Dismissed`.
    fn dismiss(&mut self, fx: &mut Fx<Self>) {
        if let Some(asker) = self.line.take().and_then(|line| line.asker) {
            fx.answer(asker, PromptAnswer::Dismissed);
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
        self.offer_hits(hits);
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

    /// Enter в строке по вопросу (`back` - с Shift) в поле `entered`: спросившему - `Typed`;
    /// строка, которую Enter закрывает, закрыта.
    fn typed(&mut self, back: bool, entered: Entered, fx: &mut Fx<Self>) {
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
                    fx.answer(
                        asker,
                        PromptAnswer::Typed {
                            text,
                            picked,
                            back,
                            entered,
                        },
                    );
                }
            }
            false => {
                if let Some(asker) = &line.asker {
                    fx.update(
                        asker,
                        PromptAnswer::Typed {
                            text,
                            picked,
                            back,
                            entered,
                        },
                    );
                }
            }
        }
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
