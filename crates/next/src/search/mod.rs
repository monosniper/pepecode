//! Строка поиска над редактором и предпросмотр файла.

pub mod msg;
pub mod view;

use std::{path::PathBuf, time::Instant};

use pepe_core::Snapshot;
use pepe_ui::text::{Phrase, Text as Label, t};

use pepe_ui::{
    draw::{
        self, Display, Face, FieldSpot, Fonts, Input as Typed, Look, Scale,
        pen::{FieldLook, Pen, field_at},
    },
    keys::Mods,
};

use crate::widget::{
    field::{self, Field},
    joined,
};
use crate::{
    exec::{
        Component, Cx, Family, Part, Reader, Seen, Tracked, View, feeds,
        input::{Button, Context, Cursor, Grab, Input, K, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Held, Keys, Origin, Place, PlaceId,
            PlaceView, Point, Project, Rect, Stack, Wants, Window,
        },
    },
    layout::view::PROMPT,
    panes::view::{Shown, text_area},
    status::msg::StatusMsg,
    texts::{
        msg::{Aim, Cause, How, TextsMsg},
        view::{Caret, Text},
    },
    world::Pasted,
};
use msg::SearchMsg;
use view::{Kind, PREVIEW, Prompt, PromptView};

struct Line {
    /// Которая это строка с начала работы: прочитанное из буфера - той, что просила.
    number: u64,
    kind: Kind,
    field: Field,
    origin: Origin,
}

/// Свои действия строки поиска и строки файла, кроме действий поля.
const FIND: &[K] = &[K::CommonCancel, K::FindInFile, K::FindNext, K::FindPrev];
const FILE: &[K] = &[K::CommonCancel, K::FindInFile, K::ListAccept];
const FIND_ACTS: &[K] = &joined::<{ FIND.len() + field::ACTS.len() }>(&[FIND, field::ACTS]);
const FILE_ACTS: &[K] = &joined::<{ FILE.len() + field::ACTS.len() }>(&[FILE, field::ACTS]);

/// Поле строки в `place` окна: пока вид строки упрощён, оно - вся строка.
fn field_spot(place: Rect) -> FieldSpot {
    let area = place.area();
    let rect = draw::Rect {
        left: area.left as f32,
        top: area.top as i32,
        width: area.width as f32,
        height: area.height,
    };

    FieldSpot {
        rect,
        text: (rect.left, rect.width),
        face: Face::Code,
        frame: None,
    }
}

#[derive(Default)]
pub struct Search {
    line: Tracked<Line>,
    window: Tracked<Peek>,
    peeked: Tracked<Peeked>,
    /// По найденному уже шагали: уход с места, где начали искать, - в истории.
    stepped: bool,
    /// Сколько строк открыто за всё время.
    opened: u64,
}

feeds! { Search {
    line: Line[id: ()] => {
        Prompt(id),
        Area(AreaRef { part: Part::Search, area: AreaId::Prompt }),
        Wants(AreaRef { part: Part::Search, area: AreaId::Prompt }),
    }
    window: Peek[id: ()] => {
        Area(AreaRef { part: Part::Search, area: AreaId::Preview }),
        Place(PlaceId { area: PREVIEW, by: PREVIEW }),
    }
    peeked: Peeked[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { part: Part::Texts, area: AreaId::Text(path) }, by: PREVIEW }),
    }
} }

impl View<Prompt> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> PromptView {
        let Typed {
            caret, selection, ..
        } = self.field.input();

        PromptView {
            kind: self.kind,
            text: self.field.text().to_owned(),
            caret,
            selection,
        }
    }
}

impl View<Area> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            origin: Some(self.origin.clone()),
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
                passing: false,
            }),
            take: true,
            acts: match self.kind {
                Kind::Find => FIND_ACTS,
                Kind::File => FILE_ACTS,
            },
            ..AreaView::plain(AreaKind::Line {
                dismiss: self.kind == Kind::File,
            })
        }
    }
}

impl View<Wants> for Line {
    fn view(&self, (): &(), seen: &mut Reader) -> f64 {
        seen.look().line() as f64
    }
}

/// Окошко предпросмотра: даёт место тексту файла поверх места во вкладке.
struct Peek {
    path: PathBuf,
    /// Клавиши у текста, а не у самого окошка.
    inside: bool,
}

/// Файл в предпросмотре.
struct Peeked;

impl View<Area> for Peek {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Prompt,
                text: false,
                passing: false,
            }),
            take: true,
            active: self.inside.then(|| text_area(self.path.clone())),
            acts: &[K::CommonCancel, K::ListAccept],
            ..AreaView::plain(AreaKind::Line { dismiss: true })
        }
    }
}

/// Левая нижняя четверть окна.
impl View<Place> for Peek {
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let Some(window) = seen.see::<Window>(&()) else {
            return PlaceView::default();
        };
        let (width, height) = (window.width / 2.0, window.height / 2.0);

        Rect::new(0.0, height, width, height).into()
    }
}

/// Под заголовком окошка.
impl View<Place> for Peeked {
    fn view(&self, _: &PathBuf, seen: &mut Reader) -> PlaceView {
        let over = true;
        let Some((_, place)) = seen.place(&PREVIEW) else {
            let rect = Rect::default();
            return PlaceView {
                rect,
                over,
                ..PlaceView::default()
            };
        };
        let (
            Rect {
                x,
                y,
                width,
                height,
            },
            head,
        ) = (place.rect, seen.look().line() as f64);

        PlaceView {
            over,
            ..Rect::new(x, y + head, width, height - head).into()
        }
    }
}

/// Найденное `what` в `text` за местом `from` или перед ним; с края - с другого края.
// ponytail: проход по всему тексту на каждый шаг; с переносом Search - его готовый список.
fn found(text: &Snapshot, what: &str, from: (usize, usize), back: bool) -> Option<(usize, usize)> {
    let mut all = Vec::new();
    for at in 0..text.line_count() {
        let line = text.line(at);
        let column = |(byte, _): (usize, &str)| (at, line[..byte].chars().count());
        all.extend(line.match_indices(what).map(column));
    }
    let next = match back {
        true => all.iter().rfind(|it| **it < from).or(all.last()),
        false => all.iter().find(|it| **it > from).or(all.first()),
    };

    next.copied()
}

/// Файл `path` - во вкладку.
fn open(path: PathBuf, cx: &mut Cx<Search>) {
    let (at, show, cause) = (None, true, Cause::Chosen);
    let how = How {
        show,
        cause,
        ..How::default()
    };
    cx.to(TextsMsg::Open { path, at, how });
}

impl Search {
    fn open(&mut self, kind: Kind, origin: Origin, cx: &mut Cx<Self>) {
        if self.line.get(&()).is_none_or(|line| line.kind != kind) {
            let field = Field::new("");
            self.opened += 1;
            let line = Line {
                number: self.opened,
                kind,
                field,
                origin,
            };
            self.line.insert((), line, cx);
            self.stepped = false;
        }
        cx.focus(PROMPT);
    }

    fn step(&mut self, back: bool, cx: &mut Cx<Self>) {
        let line = self.line.get(&()).filter(|it| it.kind == Kind::Find);
        let active = cx.see::<Shown>(&()).and_then(|shown| shown.active());
        let (Some(line), Some(path)) = (line.filter(|it| !it.field.text().is_empty()), active)
        else {
            return;
        };
        let (text, caret) = (cx.see::<Text>(path), cx.see::<Caret>(path));
        if let Some((text, caret)) = text.zip(caret)
            && let from = (caret.cursor.line, caret.cursor.column)
            && let Some(at) = found(&text.snapshot, line.field.text(), from, back)
        {
            let (path, first) = (path.clone(), !self.stepped);
            self.stepped = true;
            let cause = Cause::Found { first };
            let at = Aim {
                center: false,
                ..at.into()
            };
            cx.to(TextsMsg::Go { path, at, cause });
        }
    }

    /// Предпросмотр показывает файл `path` или закрыт.
    fn peek(&mut self, path: Option<PathBuf>, cx: &mut Cx<Self>) {
        for old in self
            .peeked
            .iter()
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>()
        {
            self.peeked.remove(&old, cx);
        }
        self.window.remove(&(), cx);
        if let Some(path) = path {
            let window = Peek {
                path: path.clone(),
                inside: false,
            };
            self.window.insert((), window, cx);
            self.peeked.insert(path.clone(), Peeked, cx);
            let (at, peek) = (None, true);
            let how = How {
                peek,
                ..How::default()
            };
            cx.to(TextsMsg::Open { path, at, how });
        }
    }

    /// Файл предпросмотра - во вкладку; предпросмотр закрывается, когда `Texts` об этом знает.
    fn choose(&mut self, cx: &mut Cx<Self>) {
        if let Some(window) = self.window.get(&()) {
            open(window.path.clone(), cx);
            cx.to(SearchMsg::Leave);
        }
    }

    /// Указатель в точке `at` строки - её полю.
    fn point(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldSpot), (&Fonts, Scale)),
    ) {
        let place = cx.seen().place(&PROMPT).map(|(_, place)| place.at(cx.now));
        let by = (cx.fonts(), cx.look().scale);
        if let Some((line, place)) = self.line.get_mut(&(), cx).zip(place) {
            give(&mut line.field, (at.x, field_spot(place)), by);
        }
    }

    /// Прочитанное из буфера обмена - строке `number`, если она ещё открыта.
    fn pasted(&mut self, number: u64, pasted: Pasted, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) => {
                let line = self.line.get_mut(&(), cx);
                if let Some(line) = line.filter(|line| line.number == number) {
                    line.field.paste(&clip.text);
                }
            }
            Ok(None) => {}
            Err(error) => cx.to(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    /// Открывает файл проекта, чьё имя набрано в строке.
    fn enter(&mut self, cx: &mut Cx<Self>) {
        let Some(line) = self.line.remove(&(), cx) else {
            return;
        };
        if let Some(root) = cx.see::<Project>(&()) {
            open(root.join(line.field.text()), cx);
        }
    }
}

impl Component for Search {
    const PART: Part = Part::Search;
    const WATCHES: &'static [Family] = &[];
    type Msg = SearchMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SearchMsg, cx: &mut Cx<Self>) {
        match msg {
            SearchMsg::Find(origin) => self.open(Kind::Find, origin, cx),
            SearchMsg::File(origin) => self.open(Kind::File, origin, cx),
            SearchMsg::Cancel => _ = self.line.remove(&(), cx),
            SearchMsg::Step { back } => self.step(back, cx),
            SearchMsg::Peek(path) => self.peek(Some(path), cx),
            SearchMsg::Leave => self.peek(None, cx),
            SearchMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(K::CommonCancel, _) | Input::Close if *area == AreaId::Preview => {
                self.peek(None, cx);
            }
            Input::Act(K::ListAccept, _) if *area == AreaId::Preview => self.choose(cx),
            Input::Activate(_) => {
                if let Some(window) = self.window.get_mut(&(), cx) {
                    window.inside = true;
                }
            }
            Input::Text(text) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.typed(&text);
                }
            }
            Input::Act(act @ (K::FindNext | K::FindPrev), _) => self.step(act == K::FindPrev, cx),
            Input::Act(K::ListAccept, _) => self.enter(cx),
            Input::Act(K::CommonCancel | K::FindInFile, _) | Input::Close => {
                self.line.remove(&(), cx);
            }
            Input::Act(act, _) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    let line_number = line.number;
                    let pasted = move |pasted| SearchMsg::Pasted(line_number, pasted);
                    line.field.serve(act, pasted, cx);
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                clicks,
                ..
            } if *area == AreaId::Prompt => {
                let extend = cx.see::<Held>(&()).is_some_and(|it| it.has(Mods::SHIFT));
                self.point(at, cx, |field, at, by| {
                    field.press(at, (clicks, extend), by)
                });
                cx.grab(Grab::Hold);
            }
            Input::Drag { at, .. } => self.point(at, cx, Field::pull),
            _ => {}
        }
    }

    /// Нажатия подряд считаются в одно место поля.
    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let line = self.line.get(&()).filter(|_| *area == AreaId::Prompt);
        let sign = line.map_or(0, |line| {
            let place = seen.place(&PROMPT).map(|(_, place)| place.at(now));
            let by = (seen.fonts(), seen.look().scale);

            field_at(
                by,
                field_spot(place.unwrap_or_default()),
                line.field.input(),
                at.x,
            )
        });

        Some(Under {
            cursor: Cursor::Text,
            spot: (0, sign),
            ..Under::default()
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let (area, title) = (rect.area(), *area == AreaId::Preview);
        let place = field_spot(rect).rect;
        let edges = (place.left, place.right());
        out.fill(edges, place.top, area.height, look.theme.raised);
        let fonts = seen.fonts();
        let mut pen = Pen { out, look, fonts };
        if title {
            let at = (place.left, place.top);
            pen.write(Face::Code, t(Label::FindFile), at, look.theme.text);
        } else if let Some(line) = self.line.get(&()) {
            let focus = seen.see::<Stack>(&()).is_some_and(|it| it.focus == PROMPT);
            let state = FieldLook {
                focus,
                ..FieldLook::default()
            };
            pen.field(field_spot(rect), line.field.input(), state);
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Search {
            opened: self.opened,
            ..Search::default()
        };
    }
}
