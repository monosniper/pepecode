//! Поиск: в тексте активной вкладки, файла по имени, по проекту с предпросмотром; замена.
//! Открыта одна строка, закрытая оставляет следующей переключатели, файлы проекта и найденное.

mod files;
mod find;
mod grep;
mod line;
pub mod msg;
mod paint;
mod swap;
pub mod view;

use std::{path::PathBuf, time::Instant};

use files::{Files, RANK, WALK};
use find::{Find, Found};
use grep::{Grep, Peeked, Veil};
use line::{Line, Of};
use msg::{SearchMsg, Then};
use pepe_core::Flags;
use pepe_lib::keymap::Gesture;
use pepe_ui::{
    draw::{
        Display, FieldSpot, Fonts, Look, Scale,
        hits::{FindButton, SearchToggle},
        pen::{FindSpot, FinderSpot},
    },
    keys::Mods,
    text::Phrase,
};
use view::Prompt;

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, Input, InputSource, K, PointerCapture},
        view::{
            Area, AreaId, AreaRef, HeldModifiers, Origin, Place, PlaceId, Point, Project, Rect,
        },
        views_from_state,
    },
    file_ops::msg::FileOpsEvent,
    layout::view::PROMPT,
    status::msg::StatusMsg,
    system::ClipboardRead,
    texts::{
        msg::{Cause, TextsEvent},
        view::Decorations,
    },
    widget::field::{Field, FieldOutcome},
};

#[cfg(test)]
pub(crate) use line::ACTS;

const VEIL: AreaRef = AreaRef {
    component: ComponentId::Search,
    area: AreaId::Backdrop,
};

const TYPING_DEADLINE: &str = "набор";
const GLIDE_DEADLINE: &str = "доезд списка";

/// Что закрытая строка оставляет следующей.
#[derive(Default)]
struct Kept {
    flags: Flags,
    files: Files,
    grep: Grep,
}

#[derive(Default)]
pub struct Search {
    line: TrackedMap<Line>,
    found: TrackedMap<Found>,
    peeked: TrackedMap<Peeked>,
    /// Есть, пока открыто окошко поиска по проекту.
    veil: TrackedMap<Veil>,
    kept: Kept,
    /// Проект, о котором `kept`.
    root: Option<PathBuf>,
    /// Сколько строк открыто за всё время.
    opened: u64,
}

views_from_state! { Search {
    line: Line[id: ()] => {
        Prompt(id),
        Area(AreaRef { component: ComponentId::Search, area: AreaId::InputLine }),
        Place(PlaceId { area: AreaRef { component: ComponentId::Search, area: AreaId::InputLine }, .. })
            = PlaceId::self_placed(PROMPT),
    }
    found: Found[path: PathBuf] => { Decorations((ComponentId::Search, path)) }
    veil: Veil[id: ()] => {
        Area(VEIL),
        Place(PlaceId { area: VEIL, parent: VEIL }),
    }
    peeked: Peeked[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { component: ComponentId::Texts, area: AreaId::Text(path) }, parent: PROMPT }),
    }
} }

/// Открытие и закрытие.
impl Search {
    /// Строка вместо открытой, клавиши - ей.
    fn open(
        &mut self,
        origin: Origin,
        (text, with): (String, Option<String>),
        of: Of,
        cx: &mut Cx<Self>,
    ) {
        self.opened += 1;
        let flags = self.line.get(&()).map_or(self.kept.flags, |it| it.flags);
        let line = Line::new((self.opened, origin), text, with, flags, of);
        let again = matches!(line.of, Of::Find(_));
        if matches!(line.of, Of::Grep(_)) {
            self.veil.insert((), Veil, cx);
        }
        match self.line.insert((), line, cx) {
            // Найденное стоит, пока ищут заново.
            Some(Line {
                of: Of::Find(_), ..
            }) if again => {}
            Some(former) => self.shut(former, cx),
            None => {}
        }
        cx.focus(PROMPT);
    }

    /// Открытая строка закрыта.
    fn close(&mut self, cx: &mut Cx<Self>) {
        if let Some(line) = self.line.remove(&(), cx) {
            self.shut(line, cx);
        }
    }

    /// Работы закрытой строки не нужны, нужное следующей - остаётся.
    fn shut(&mut self, line: Line, cx: &mut Cx<Self>) {
        self.kept.flags = line.flags;
        match line.of {
            Of::Find(_) => {
                cx.cancel(find::FIND);
                for path in self.found.ids() {
                    self.found.remove(&path, cx);
                }
            }
            Of::File(files) => {
                cx.cancel(RANK);
                self.kept.files = files;
            }
            Of::Grep(grep) => {
                self.veil.remove(&(), cx);
                self.rest_grep(*grep, cx);
            }
        }
    }

    /// Что остаётся после падения.
    fn spared(&self) -> Kept {
        let line = self.line.get(&());
        let files = match line.map(|line| &line.of) {
            Some(Of::File(files)) => files,
            _ => &self.kept.files,
        };

        Kept {
            flags: line.map_or(self.kept.flags, |line| line.flags),
            files: files.spared(),
            ..Kept::default()
        }
    }

    /// Проект другой: строка закрыта, файлы и найденное прежнего забыты.
    fn forget_project(&mut self, cx: &mut Cx<Self>) {
        self.close(cx);
        cx.cancel(WALK);
        self.kept = Kept {
            flags: self.kept.flags,
            ..Kept::default()
        };
    }
}

/// Поля и кнопки.
impl Search {
    /// Действие строки или окошка.
    fn act(&mut self, act: K, cx: &mut Cx<Self>) {
        let Some(line) = self.line.get(&()) else {
            return;
        };
        let (finds, files) = (
            matches!(line.of, Of::Find(_)),
            matches!(line.of, Of::File(_)),
        );
        let aside = act == K::ListOpenAside || cx.views().modifiers_held(Gesture::Aside.mods());
        match act {
            K::CommonCancel | K::FindInFile | K::FindProject | K::FindFile => self.close(cx),
            K::ReplaceInFile | K::ReplaceProject => self.flip_replace(cx),
            K::FindCase => self.switch(SearchToggle::Case, cx),
            K::FindWord => self.switch(SearchToggle::Word, cx),
            K::FindRegex => self.switch(SearchToggle::Regex, cx),
            K::FocusNext | K::FocusPrev => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.on_replace = line.with.is_some() && !line.on_replace;
                }
            }
            K::ListAccept | K::ListOpenAside | K::FindSelectFound if finds => match act {
                _ if line.on_replace => self.replace_one(cx),
                K::FindSelectFound => self.select_found(cx),
                _ => self.jump(if aside { -1 } else { 1 }, cx),
            },
            K::ListAccept | K::ListOpenAside | K::FindSelectFound if files => {
                self.open_file(aside, cx);
            }
            K::ListAccept | K::ListOpenAside | K::FindSelectFound => self.accept(aside, cx),
            K::FindNext | K::ListDown if finds => self.jump(1, cx),
            K::FindPrev | K::ListUp if finds => self.jump(-1, cx),
            _ if self.step(act, cx) => {}
            _ => self.edit(cx, |field, number, cx| {
                let pasted = move |pasted| SearchMsg::Pasted(number, pasted);

                field.act_with_clipboard(act, pasted, cx)
            }),
        }
    }

    /// Действие списка под строкой; `false` - оно не списка.
    fn step(&mut self, act: K, cx: &mut Cx<Self>) -> bool {
        let (rows, now) = (self.file_rows(cx), cx.now);
        match self.line.get(&()).map(|line| &line.of) {
            Some(Of::Grep(_)) => return self.grep_step(act, cx),
            Some(Of::File(files)) => {
                let Some(row) = files.list.step(act, rows, false, |_| false) else {
                    return false;
                };
                if row != files.list.selected()
                    && let Some(line) = self.line.get_mut(&(), cx)
                    && let Of::File(files) = &mut line.of
                {
                    files.list.select(row, rows, now);
                }
            }
            _ => return false,
        }

        true
    }

    /// Правка поля, у которого клавиши; другое искомое ищется.
    fn edit(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, u64, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        let (number, before) = (line.number, line.query.text().to_owned());
        let edited = edit(line.typing(), number, cx) == FieldOutcome::Edited;
        // Файлы ранжируются на каждую правку.
        if line.query.text() != before || edited && matches!(line.of, Of::File(_)) {
            self.retyped(cx);
        }
    }

    /// Искомое другое.
    fn retyped(&mut self, cx: &mut Cx<Self>) {
        match self.line.get(&()).map(|line| &line.of) {
            Some(Of::Find(_)) => self.seek(Then::Select, cx),
            Some(Of::Grep(_)) => self.retype(cx),
            Some(Of::File(_)) => self.rank(cx),
            None => {}
        }
    }

    fn switch(&mut self, switch: SearchToggle, cx: &mut Cx<Self>) {
        if let Some(line) = self.line.get_mut(&(), cx) {
            line.flip(switch);
            self.retyped(cx);
        }
    }

    fn flip_replace(&mut self, cx: &mut Cx<Self>) {
        if let Some(line) = self.line.get_mut(&(), cx) {
            line.flip_replace();
        }
    }

    /// Указатель в точке `at` - полю `id`.
    fn aim_field(
        &mut self,
        (id, at): (usize, Point),
        cx: &mut Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldSpot), (&Fonts, Scale)),
    ) {
        let Some((spot, left)) = self.field_spot(id, &cx.views()) else {
            return;
        };
        let by = (cx.fonts(), cx.look().scale);
        if let Some(line) = self.line.get_mut(&(), cx) {
            give(line.field(id), (at.x - left, spot), by);
        }
    }

    /// Нажатие в место `source`, `clicks`-е подряд.
    fn press(&mut self, at: Point, (source, clicks): (InputSource, usize), cx: &mut Cx<Self>) {
        let shift = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|held| held.has(Mods::SHIFT));
        let spot = match source {
            InputSource::Finder(spot) => Some(spot),
            _ => None,
        };
        let button = match spot {
            Some(FinderSpot::Find(FindSpot::Button(button))) => Some(button),
            _ => None,
        };
        // Кнопки клавиш не берут: они остаются у поля или у предпросмотра.
        let still = matches!(
            spot,
            Some(
                FinderSpot::Find(FindSpot::Button(_) | FindSpot::Switch(_)) | FinderSpot::Check(_)
            )
        );
        if !still && let Some(grep) = self.grep_mut(cx) {
            grep.inside = None;
        }
        match button {
            Some(FindButton::Close) => return self.close(cx),
            Some(FindButton::Expand) => return self.flip_replace(cx),
            Some(FindButton::Previous) => return self.jump(-1, cx),
            Some(FindButton::Next) => return self.jump(1, cx),
            Some(FindButton::Replace) => return self.replace_one(cx),
            Some(FindButton::ReplaceAll) if self.grep().is_some() => {
                return self.replace_project(cx);
            }
            Some(FindButton::ReplaceAll) => return self.replace_all(cx),
            None => {}
        }
        match spot {
            Some(FinderSpot::Find(FindSpot::Field(id))) => {
                self.aim_field((id, at), cx, |field, at, by| {
                    field.press(at, (clicks, shift), by);
                });
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.on_replace = id == 1;
                }
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Some(FinderSpot::Find(FindSpot::Switch(switch))) => self.switch(switch, cx),
            Some(FinderSpot::Check(row)) => self.flip_check(row, cx),
            Some(FinderSpot::Line(row)) if self.grep().is_some() => {
                self.press_row(row, (clicks, shift), cx);
            }
            Some(FinderSpot::Line(row)) => {
                if let Some(line) = self.line.get_mut(&(), cx)
                    && let Of::File(files) = &mut line.of
                {
                    files.list.select_in_place(row);
                }
                self.open_file(shift, cx);
            }
            _ => {}
        }
    }

    /// Прочитанное из буфера обмена - строке `number`, если она ещё открыта.
    fn pasted(&mut self, number: u64, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.line.get(&()).is_some_and(|it| it.number == number) => {
                self.edit(cx, |field, _, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                });
            }
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}

impl Component for Search {
    const ID: ComponentId = ComponentId::Search;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
        ViewTypeId::Project,
    ];
    type Msg = SearchMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SearchMsg, cx: &mut Cx<Self>) {
        match msg {
            SearchMsg::Find { origin, replace } => self.open_find(origin, replace, cx),
            SearchMsg::Grep { origin, replace } => self.open_grep(origin, replace, cx),
            SearchMsg::File(origin) => self.open_files(origin, cx),
            SearchMsg::Cancel => self.close(cx),
            SearchMsg::Step { back } => self.jump(if back { -1 } else { 1 }, cx),
            SearchMsg::Found {
                revision,
                then,
                answer,
            } => self.sought(revision, then, answer, cx),
            SearchMsg::Replaced { revision, all } => self.replaced(revision, all, cx),
            SearchMsg::Walked { root, answer } => self.walked(root, answer, cx),
            SearchMsg::Ranked(answer) => self.ranked(answer, cx),
            SearchMsg::Grepped(answer) => self.grepped(answer, cx),
            SearchMsg::Tinted { path, reply } => self.tinted(&path, reply, cx),
            SearchMsg::Planned(answer) => self.planned(answer, cx),
            SearchMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
        }
    }

    /// Файл предпросмотра открыт насовсем - окошко закрыто; диск сменился - найденное устарело.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Jumped {
                path,
                cause: Cause::Chosen,
                ..
            }) if self.grep().is_some() && self.peeked.get(path).is_some() => self.close(cx),
            // Список файлов - заново, только если файлы появились или пропали.
            Event::Disk(DiskEvent::Changed { moved, .. }) => {
                self.outdate(cx);
                if !moved.is_empty() {
                    self.files_moved(cx);
                }
            }
            Event::Disk(DiskEvent::Swapped) => self.swapped(cx),
            Event::FileOps(FileOpsEvent::Moved { old, new }) => {
                self.grep_moved((old, new), cx);
                self.files_moved(cx);
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.text_changed(path, cx),
            ViewId::ShownFiles(()) => self.shown_changed(cx),
            ViewId::Project(()) => {
                let root = cx.read::<Project>(&()).cloned();
                if root != self.root {
                    self.root = root;
                    self.forget_project(cx);
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(act, _) => self.act(act, cx),
            Input::Text(text) => self.edit(cx, |field, _, _| field.insert_typed(&text)),
            Input::Close => self.close(cx),
            Input::FocusChild(child) => {
                if let Some(grep) = self.grep_mut(cx) {
                    grep.inside = Some(child);
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                source,
                clicks,
            } => self.press(at, (source, clicks), cx),
            Input::Drag {
                at,
                source: InputSource::Finder(FinderSpot::Find(FindSpot::Field(id))),
                ..
            } => self.aim_field((id, at), cx, Field::drag_selection),
            Input::Wheel { delta, phase, .. } => self.wheel((delta, phase), cx),
            _ => {}
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        seen: &ViewReader,
    ) -> Option<HitInfo> {
        (*area == AreaId::InputLine).then(|| self.point(at, now, seen))
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        look: &Look,
        seen: &ViewReader,
        out: &mut Display,
    ) {
        match area {
            AreaId::Backdrop => self.shade((look, seen), out),
            _ => self.draw(now, (look, seen), out),
        }
    }

    /// Поиск по проекту после паузы набора; список едет - кадры.
    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let (list, due) = match &self.line.get(&())?.of {
            Of::Find(_) => return None,
            Of::File(files) => (&files.list, None),
            Of::Grep(grep) => (&grep.list, grep.due),
        };
        let glide = list.due(now).map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: GLIDE_DEADLINE,
        });

        glide.or(due.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: TYPING_DEADLINE,
        }))
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.grep_due(cx);
    }

    /// Строка закрыта, найденное забыто; переключатели и файлы проекта остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Self {
            kept: self.spared(),
            root: self.root.take(),
            opened: self.opened,
            ..Self::default()
        };
    }
}
