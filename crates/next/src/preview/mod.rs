//! Предпросмотр справа от показанного текста: Markdown, таблица CSV, SVG. Разбор - работой по
//! последней ревизии показанного, по одному сразу; выделение мышью и его копия, ссылки, масштаб
//! SVG, доля места под предпросмотром.

pub mod msg;
mod paint;
pub mod view;

use std::{path::PathBuf, time::Instant};

use pepe_lib::{
    editor::scroll::wheel_of,
    viewers::{
        kind::ViewKind,
        preview::{self, LIMIT, Preview as Ready, keep_last, too_large},
        preview_images::Images,
        zoom::{PER_LINE, STEP, Spot, ZoomOp},
    },
};
use pepe_ui::{
    draw::{Display, Look, pen::AsideSpot},
    keys::Context,
    paint::{MarkdownSpot, Zoom, ZoomButton},
    text::Phrase,
};

use crate::{
    exec::{
        Component, Cx, Family, KeyRef, Part, Reader, Seen, Tracked, View, feeds,
        input::{Button, Grab, Input, K, Source, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Keys, Place, PlaceId, PlaceView,
            Point, Rect, Stack,
        },
        work::{Answer, Lane, Query, Slot},
    },
    panes::view::{Islands, Shown},
    search::view::{Kind, Prompt},
    status::msg::StatusMsg,
    texts::view::Text,
    world::Clip,
};
use msg::PreviewMsg;
use view::{ACTS, Aside, AsideView, Chosen, Previewed, PreviewedView, preview_area};

/// Доля места текста под предпросмотром: при запуске и после двойного щелчка по границе,
/// ближайшие к краям.
const SHARE: f32 = 0.5;
const SHARE_MIN: f32 = 0.15;
const SHARE_MAX: f32 = 0.85;

/// Выделение в предпросмотре.
#[derive(Debug)]
struct Selection {
    path: PathBuf,
    from: MarkdownSpot,
    to: MarkdownSpot,
    dragging: bool,
    /// Адрес ссылки под нажатием: отпускание без протяжки открывает её.
    link: Option<String>,
}

/// Общее: включён ли, доля места, идёт ли разбор, картинки разбора, выделение.
struct Board {
    on: bool,
    share: f32,
    parsing: bool,
    images: Images,
    chosen: Option<Selection>,
}

impl Default for Board {
    fn default() -> Self {
        Board {
            on: true,
            share: SHARE,
            parsing: false,
            images: Images::default(),
            chosen: None,
        }
    }
}

/// Предпросмотр открытого текста: готовое и его ревизия, спрошенная ревизия, масштаб SVG,
/// протяжка SVG.
#[derive(Debug, Default)]
struct Shot {
    ready: Option<Ready>,
    revision: Option<u64>,
    asked: Option<u64>,
    zoom: Option<Zoom>,
    pan: Option<Point>,
}

pub struct Preview {
    board: Tracked<Board>,
    shots: Tracked<Shot>,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            board: Tracked::starting([((), Board::default())]),
            shots: Tracked::default(),
        }
    }
}

feeds! { Preview {
    board: Board[id: ()] => { Aside(id), Chosen(id) }
    shots: Shot[path: PathBuf] => {
        Previewed(path),
        Area(AreaRef { part: Part::Preview, area: AreaId::Preview(path) }),
        Place(PlaceId { area: AreaRef { part: Part::Preview, area: AreaId::Preview(path) }, .. })
            = PlaceId::own(preview_area(path)),
    }
} }

/// Есть ли у текста `path` предпросмотр.
fn previewed(path: &std::path::Path, seen: &Seen) -> bool {
    preview::has(path)
        && ViewKind::of(path).edits_text()
        && seen.see::<Text>(&path.to_path_buf()).is_some()
}

/// Показанный текст активной панели с предпросмотром.
fn shown(seen: &Seen) -> Option<PathBuf> {
    let path = seen.see::<Shown>(&())?.active()?;

    previewed(path, seen).then(|| path.clone())
}

impl View<Aside> for Board {
    fn view(&self, (): &(), seen: &mut Reader) -> Option<AsideView> {
        let grepping = seen
            .see::<Prompt>(&())
            .is_some_and(|it| it.kind == Kind::Grep);
        let path = seen.see::<Shown>(&())?.active()?.clone();
        // Текст читается только у файла с предпросмотром: правка прочих вид не пересчитывает.
        let has = preview::has(&path) && ViewKind::of(&path).edits_text();
        if !has || !self.on || grepping || seen.see::<Text>(&path).is_none() {
            return None;
        }
        let apart = preview::is_table(&path);

        Some(AsideView {
            path,
            share: self.share,
            apart,
        })
    }
}

impl View<Chosen> for Board {
    fn view(&self, (): &(), _: &mut Reader) -> Option<(PathBuf, MarkdownSpot, MarkdownSpot)> {
        let chosen = self.chosen.as_ref()?;

        Some((chosen.path.clone(), chosen.from, chosen.to))
    }
}

impl View<Previewed> for Shot {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> PreviewedView {
        PreviewedView {
            revision: self.revision,
            zoom: self.zoom,
        }
    }
}

impl View<Area> for Shot {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AreaView {
        // Клавиши - у Markdown: щелчок в нём - выделение, Ctrl+C - его копия.
        let keys = matches!(self.ready, Some(Ready::Markdown(_))).then_some(Keys {
            context: Context::Viewer,
            text: false,
            passing: false,
        });

        AreaView {
            keys,
            acts: ACTS,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Shot {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let aside = seen.see::<Aside>(&()).cloned().flatten();
        let place = (seen.see::<Islands>(&()))
            .and_then(|islands| islands.1)
            .filter(|_| aside.is_some_and(|aside| aside.path == *path));

        place
            .map_or(Rect::default(), |(area, _)| area.into())
            .into()
    }
}

/// Разбор.
impl Preview {
    /// Текст `path` появился, сменился или закрылся: предпросмотр встаёт или уходит.
    fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if previewed(path, &cx.seen()) {
            if self.shots.get(path).is_none() {
                self.shots.insert(path.clone(), Shot::default(), cx);
            }
            return;
        }
        self.shots.remove(path, cx);
        let board = self.board.get(&()).expect("одна доска");
        if board.chosen.as_ref().is_some_and(|it| it.path == *path) {
            self.board.get_mut(&(), cx).expect("одна доска").chosen = None;
        }
    }

    /// Предпросмотр показанного текста: ревизия ещё не спрошена - разбор работой (идёт разбор
    /// другого - по его ответу), крупный файл - надпись вместо разбора.
    fn ask(&mut self, cx: &mut Cx<Self>) {
        let board = self.board.get(&()).expect("одна доска");
        let seen = cx.seen();
        let Some(path) = shown(&seen).filter(|_| board.on) else {
            return;
        };
        let Some(snapshot) = seen.see::<Text>(&path).map(|text| text.snapshot.clone()) else {
            return;
        };
        let revision = snapshot.revision();
        let parsing = board.parsing;
        let images = board.images.clone();
        let Some(shot) = self.shots.get(&path) else {
            return;
        };
        if shot.asked == Some(revision) || parsing {
            return;
        }
        let shot = self.shots.get_mut(&path, cx).expect("предпросмотр есть");
        shot.asked = Some(revision);
        if snapshot.len_bytes() > LIMIT {
            (shot.ready, shot.revision) = (Some(too_large()), Some(revision));
            return;
        }
        self.board.get_mut(&(), cx).expect("одна доска").parsing = true;
        let owned = path.clone();
        let query = Query::new(Lane::Highlight, move |world| {
            world.preview(&owned, &snapshot.text(), images)
        });
        let query = query.at(Slot::new("preview"));
        cx.query(query, move |answer| PreviewMsg::Parsed {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Разобран текст номер `revision` файла `path`: текста нет или ревизия не последняя
    /// спрошенная - отброшен; дальше - разбор показанного, если он новее.
    fn parsed(
        &mut self,
        (path, revision): (PathBuf, u64),
        answer: Answer<(Ready, Images)>,
        cx: &mut Cx<Self>,
    ) {
        let (ready, images) = match answer {
            Answer::Fresh(it) | Answer::Cached(it) => (Some(it.0), it.1),
            Answer::Failed => (None, Images::default()),
        };
        let board = self.board.get_mut(&(), cx).expect("одна доска");
        (board.parsing, board.images) = (false, images);
        let asked = self
            .shots
            .get(&path)
            .is_some_and(|it| it.asked == Some(revision));
        if let (true, Some(ready)) = (asked, ready) {
            let shot = self.shots.get_mut(&path, cx).expect("предпросмотр есть");
            shot.ready = Some(keep_last(shot.ready.as_ref(), ready));
            shot.revision = Some(revision);
        }
        self.ask(cx);
    }

    /// Ctrl+Shift+V: предпросмотр справа включается или выключается.
    fn toggle(&mut self, cx: &mut Cx<Self>) {
        let board = self.board.get_mut(&(), cx).expect("одна доска");
        board.on = !board.on;
        self.ask(cx);
    }
}

/// Выделение, копия, ссылки.
impl Preview {
    /// Нажатие в Markdown в точке `at`: место по раскладке, слово (второе нажатие подряд) или
    /// абзац (третье); с одиночного начинается протяжка, и ссылка под ним запоминается. Мимо
    /// текста - как нажатие мимо предпросмотра: клавиши редактору.
    fn select(
        &mut self,
        path: &PathBuf,
        (at, clicks, link): (Point, usize, bool),
        cx: &mut Cx<Self>,
    ) {
        let seen = cx.seen();
        let laid = self
            .shots
            .get(path)
            .and_then(|shot| paint::laid(path, shot, (&seen, cx.now)));
        let picked = laid.and_then(|laid| {
            let spot = laid.spot(at, &seen)?;
            let (from, to) = match clicks {
                1 => (spot, spot),
                2 => laid.document.word(spot),
                _ => laid.document.paragraph(spot),
            };
            let link = laid.link(at, &seen).filter(|_| link && clicks == 1);

            Some((from, to, link))
        });
        let board = self.board.get_mut(&(), cx).expect("одна доска");
        let Some((from, to, link)) = picked else {
            board.chosen = None;
            return cx.focus(EDITOR);
        };
        board.chosen = Some(Selection {
            path: path.clone(),
            from,
            to,
            dragging: clicks == 1,
            link,
        });
        if clicks == 1 {
            cx.grab(Grab::Hold);
        }
    }

    /// Протяжка: конец выделения идёт за указателем, ссылка под нажатием уже не откроется.
    fn drag_to(&mut self, path: &PathBuf, at: Point, cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let laid = self
            .shots
            .get(path)
            .and_then(|shot| paint::laid(path, shot, (&seen, cx.now)));
        let Some(spot) = laid.and_then(|laid| laid.spot(at, &seen)) else {
            return;
        };
        let board = self.board.get(&()).expect("одна доска");
        let moves = board
            .chosen
            .as_ref()
            .is_some_and(|it| it.dragging && it.to != spot);
        if !moves {
            return;
        }
        let board = self.board.get_mut(&(), cx).expect("одна доска");
        let chosen = board.chosen.as_mut().expect("выделение есть");
        chosen.to = spot;
        if chosen.from != spot {
            chosen.link = None;
        }
    }

    /// Кнопка отпущена: нажатие на ссылке без протяжки открывает её браузером.
    fn release(&mut self, cx: &mut Cx<Self>) {
        let board = self.board.get(&()).expect("одна доска");
        if !board.chosen.as_ref().is_some_and(|it| it.dragging) {
            return;
        }
        let board = self.board.get_mut(&(), cx).expect("одна доска");
        let chosen = board.chosen.as_mut().expect("выделение есть");
        chosen.dragging = false;
        let Some(url) = chosen.link.take() else {
            return;
        };
        let address = url.clone();
        let query = Query::new(Lane::Tools, move |world| world.browse(&address));
        cx.query(query, move |answer| PreviewMsg::Browsed {
            url: url.clone(),
            answer,
        });
    }

    /// Ctrl+C: выделенное у показанного текста - в буфер обмена; без выделения - ничего.
    fn copy(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let board = self.board.get(&()).expect("одна доска");
        let chosen = board.chosen.as_ref().filter(|it| it.path == *path);
        let laid = self
            .shots
            .get(path)
            .and_then(|shot| paint::laid(path, shot, (&seen, cx.now)));
        let text = chosen
            .zip(laid)
            .map(|(chosen, laid)| laid.document.text(chosen.from, chosen.to));
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            cx.copy(Clip { text, lines: false });
        }
    }

    /// Клавиши ушли из предпросмотра: выделение снято.
    fn left(&mut self, cx: &mut Cx<Self>) {
        let focus = cx.seen().see::<Stack>(&()).map(|stack| stack.focus.clone());
        let board = self.board.get(&()).expect("одна доска");
        let gone = board
            .chosen
            .as_ref()
            .is_some_and(|it| focus != Some(preview_area(it.path.clone())));
        if gone {
            self.board.get_mut(&(), cx).expect("одна доска").chosen = None;
        }
    }
}

/// Масштаб SVG и граница.
impl Preview {
    /// Масштаб SVG текста `path` после `op` в его месте.
    fn zoom(&mut self, path: &PathBuf, op: ZoomOp, cx: &mut Cx<Self>) {
        let Some(room) = paint::room(path, &cx.seen()) else {
            return;
        };
        let Some(shot) = self.shots.get_mut(path, cx) else {
            return;
        };
        let Some(Ready::Svg(svg)) = &shot.ready else {
            return;
        };
        let Some(picture) = &svg.picture else {
            return;
        };
        let room = (room.width as usize, room.height as usize);
        shot.zoom = Spot::new(picture, shot.zoom, room, (0.0, 0.0)).apply(op);
    }

    fn press(
        &mut self,
        path: &PathBuf,
        (spot, at, clicks): (AsideSpot, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            AsideSpot::Text | AsideSpot::Link => {
                self.select(path, (at, clicks, spot == AsideSpot::Link), cx)
            }
            AsideSpot::Grip if clicks > 1 => {
                self.board.get_mut(&(), cx).expect("одна доска").share = SHARE;
            }
            AsideSpot::Grip => cx.grab(Grab::Hold),
            AsideSpot::Zoom(button) => {
                let op = match button {
                    ZoomButton::Out => ZoomOp::By(1.0 / STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx);
            }
            AsideSpot::Picture => {
                if let Some(shot) = self.shots.get_mut(path, cx) {
                    shot.pan = Some(at);
                    cx.grab(Grab::Hold);
                }
            }
        }
    }

    /// Протяжка: граница, картинка SVG или выделение.
    fn pull(&mut self, path: &PathBuf, (at, source): (Point, Source), cx: &mut Cx<Self>) {
        match source {
            Source::Aside(AsideSpot::Grip) => self.pull_grip(path, at.x, cx),
            Source::Aside(AsideSpot::Picture) => {
                let from = (self.shots.get_mut(path, cx)).and_then(|shot| shot.pan.replace(at));
                if let Some(from) = from {
                    self.zoom(path, ZoomOp::Pan((at.x - from.x, at.y - from.y)), cx);
                }
            }
            _ => self.drag_to(path, at, cx),
        }
    }

    /// Границу ведут к точке `x` окна: доля от неё до правого края предпросмотра.
    fn pull_grip(&mut self, path: &std::path::Path, x: f64, cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let Some((left, right)) = paint::span(path, &seen) else {
            return;
        };
        let share = (right - x) / (right - left).max(1.0);
        let board = self.board.get_mut(&(), cx).expect("одна доска");
        board.share = (share as f32).clamp(SHARE_MIN, SHARE_MAX);
    }

    /// Колесо над SVG - его масштаб вокруг точки `at`.
    fn wheel(&mut self, path: &PathBuf, (at, wheel): (Point, WheelOf), cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let (Some(room), line) = (paint::room(path, &seen), seen.look().line() as f64) else {
            return;
        };
        use pepe_lib::editor::scroll::WheelInput::{Drag, Push};
        if let Push(lines) | Drag(lines) = wheel_of(wheel.0, wheel.1, line) {
            let at = (at.x - room.x, at.y - room.y);
            self.zoom(path, ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at)), cx);
        }
    }
}

type WheelOf = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

impl Component for Preview {
    const PART: Part = Part::Preview;
    const WATCHES: &'static [Family] = &[Family::Text, Family::Shown, Family::Stack];
    type Msg = PreviewMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PreviewMsg, cx: &mut Cx<Self>) {
        match msg {
            PreviewMsg::Toggle => self.toggle(cx),
            PreviewMsg::Parsed {
                path,
                revision,
                answer,
            } => self.parsed((path, revision), answer, cx),
            PreviewMsg::Browsed { url, answer } => match answer {
                Answer::Fresh(Ok(())) | Answer::Cached(Ok(())) => {
                    cx.to(StatusMsg::Show(Phrase::Opening(&url).to_string()));
                }
                Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                    cx.to(StatusMsg::Fail(error));
                }
                Answer::Failed => {}
            },
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Text(path) => self.follow(path, cx),
            KeyRef::Stack(()) => return self.left(cx),
            _ => {}
        }
        self.ask(cx);
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let AreaId::Preview(path) = area else {
            return;
        };
        match input {
            Input::Act(K::EditCopy, _) => self.copy(path, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source: Source::Aside(spot),
                clicks,
            } => self.press(path, (spot, at, clicks), cx),
            Input::Drag { at, source, .. } => self.pull(path, (at, source), cx),
            Input::Drop { .. } | Input::Cancel(_) => {
                if let Some(shot) = self.shots.get_mut(path, cx) {
                    shot.pan = None;
                }
                self.release(cx);
            }
            Input::Wheel { at, delta, phase } => self.wheel(path, (at, (delta, phase)), cx),
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let AreaId::Preview(path) = area else {
            return None;
        };
        let shot = self.shots.get(path)?;

        Some(paint::under(path, shot, (at, now), seen))
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let AreaId::Preview(path) = area else {
            return;
        };
        let (Some(shot), Some(board)) = (self.shots.get(path), self.board.get(&())) else {
            return;
        };
        let chosen = (board.chosen.as_ref())
            .filter(|it| it.path == *path)
            .map(|it| (it.from, it.to));
        paint::paint(path, (shot, chosen), (rect, now), (look, seen), out);
    }

    /// Разбор, протяжки и выделение забыты, готовое и масштаб остались: разбор показанного -
    /// заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Self {
            board: std::mem::take(&mut self.board),
            shots: std::mem::take(&mut self.shots),
        };
        if let Some(board) = self.board.get_mut(&(), cx) {
            (board.parsing, board.images, board.chosen) = (false, Images::default(), None);
        }
        for path in self.shots.ids() {
            if let Some(shot) = self.shots.get_mut(&path, cx) {
                (shot.asked, shot.pan) = (None, None);
            }
        }
    }
}
