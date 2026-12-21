//! Экран настроек модалкой: шесть разделов, строки с переключателями и значениями, вкладка
//! "Клавиши", поле узла GitLab, отчёт о подключениях, раздел "Окружение" по строкам `Need`.
//! Выбранное пишет `Config` в файл настроек и применяет сразу.

mod form;
mod input;
mod keys;
pub mod msg;
mod rows;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use msg::SetupMsg;
use pepe_lib::{
    config::settings::Settings, editor::list::nearest_selectable, keymap::tab::KeysTab,
};
use pepe_ui::{
    draw::{
        Area as Room, Display, FieldSpot, Input as Typed, Look,
        pen::{
            Body, Card, Field as Row, Form, FormPlace, FormSpot, KeysView, Part, Pen, Spot,
            style_cards,
        },
    },
    keys::Act as K,
    theme::Theme,
};
use rows::{Around, BARE, CONNECTIONS, Change, ENVIRONMENT, KEYS, RowAction, SECTIONS, change};
use view::{SCREEN, ScreenView, SettingsState};

use crate::registry::AreaId;
use crate::{
    config::{msg::ConfigMsg, view::CurrentSettings},
    exec::{
        Component, ComponentId as Owner, ComputeView, Cx, TrackedMap, TrackingReader, ViewId,
        ViewReader, ViewTypeId,
        input::{Button, Context, Cursor, HitInfo, Input, InputSource, PointerCapture},
        view::{
            Area, AreaKind, AreaRef, AreaView, HeldModifiers, KeyHandling, Place, PlaceId,
            PlaceView, Point, PointerTarget, Project, Rect, Window, WorkIndicator,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    need::{
        msg::NeedMsg,
        view::{self as need, Environment},
    },
    panes::view::{ShownFiles, Tabs},
    servers::view::LanguageServer,
    widget::{
        field::Field,
        list::{ListScroll, Rows},
    },
};

const GLIDE_DEADLINE: &str = "доезд колонки настроек";

/// Отчёт о подключениях.
const CONNECT: RequestSlot = RequestSlot::new("connections");

/// Поле экрана.
const TYPING: AreaRef = AreaRef {
    component: Owner::SettingsScreen,
    area: AreaId::SettingsField,
};

/// Действия экрана.
const SCREEN_ACTS: &[K] = &[
    K::CommonCancel,
    K::FocusNext,
    K::FocusPrev,
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ChoicePrev,
    K::ChoiceNext,
    K::TabsNext,
    K::TabsPrev,
];

/// Что принимает поле экрана.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Typing {
    /// Поиск вкладки "Клавиши": `strokes` - берёт все нажатия сочетаниями (запись, поиск по
    /// нажатию, поверхность записи).
    Keys { strokes: bool },
    /// Узел GitLab.
    Gitlab,
}

impl ComputeView<Area> for Typing {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let (acts, strokes) = match *self {
            Typing::Keys { strokes } => (keys::ACTS, strokes),
            Typing::Gitlab => (keys::GITLAB_ACTS, false),
        };

        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            actions: acts,
            captures_shortcuts: strokes,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for Typing {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        whole(seen)
    }
}

/// Открытый экран.
struct Open {
    section: usize,
    /// Выбранная строка раздела.
    row: usize,
    /// Колонка раздела.
    sight: ListScroll,
    keys: KeysTab<Field>,
    /// Поле узла GitLab, пока его правят.
    gitlab: Option<Field>,
    /// Прошлая точка указателя, пока экран тянут за шапку.
    moving: Option<Point>,
    /// Поле, в котором зажат указатель.
    pressed: Option<FieldSpot>,
    /// Показанный текст, когда экран открыли: показ другого его закрывает.
    under: Option<PathBuf>,
    /// Проект, когда экран открыли: смена проекта его закрывает.
    project: Option<PathBuf>,
}

impl Open {
    fn typing(&self) -> Option<Typing> {
        if self.gitlab.is_some() {
            return Some(Typing::Gitlab);
        }
        (self.section == KEYS).then(|| {
            let keys = &self.keys;
            let strokes = keys.recording() || keys.by_press().is_some() || keys.popup().is_some();

            Typing::Keys { strokes }
        })
    }
}

impl ComputeView<Area> for Open {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Settings,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            focused_child: self.typing().map(|_| TYPING),
            actions: SCREEN_ACTS,
            ..AreaView::without_keys(AreaKind::Backdrop)
        }
    }
}

impl ComputeView<Place> for Open {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        whole(seen)
    }
}

impl ComputeView<SettingsState> for Open {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ScreenView {
        ScreenView {
            at: (self.section, self.row),
            gitlab: self.gitlab.as_ref().map(|field| field.text().to_owned()),
            keys: self.keys.field().text().to_owned(),
        }
    }
}

/// Всё окно.
fn whole(seen: &mut TrackingReader) -> PlaceView {
    let window = seen.read::<Window>(&());

    window.map_or(PlaceView::default(), |it| {
        Rect::new(0.0, 0.0, it.width, it.height).into()
    })
}

fn window(seen: &ViewReader) -> Room {
    let window = seen.read::<Window>(&());

    window
        .map_or(Rect::default(), |it| {
            Rect::new(0.0, 0.0, it.width, it.height)
        })
        .area()
}

/// Чтение экрана: показ, место, высоты.
struct Sees<'a> {
    seen: ViewReader<'a>,
    look: &'a Look,
    settings: Arc<Settings>,
    file: Arc<str>,
}

#[derive(Default)]
pub struct Setup {
    open: TrackedMap<Open>,
    typing: TrackedMap<Typing>,
    /// Сдвиг модалки от места посреди окна: помнится между открытиями.
    shift: (f32, f32),
    /// Карточки стилей подсветки и тема, для которой они собраны.
    cards: Option<(String, Vec<Card>)>,
    /// Строки последнего отчёта о подключениях.
    report: Vec<String>,
    /// Идёт отчёт о подключениях.
    connecting: bool,
}

views_from_state! { Setup {
    open: Open[id: ()] => { Area(SCREEN), Place(PlaceId { area: SCREEN, parent: SCREEN }), SettingsState(id) }
    typing: Typing[id: ()] => { Area(TYPING), Place(PlaceId { area: TYPING, parent: SCREEN }) }
} }

impl Setup {
    fn sees<'a>(&self, seen: &ViewReader<'a>) -> Option<Sees<'a>> {
        let tuning = seen.read::<CurrentSettings>(&())?;

        Some(Sees {
            seen: *seen,
            look: seen.look(),
            settings: Arc::clone(&tuning.settings),
            file: Arc::clone(&tuning.file),
        })
    }

    /// Ctrl+, : показан - закрыть, иначе открыть на разделе 0 или "Подключения".
    fn toggle(&mut self, connections: bool, cx: &mut Cx<Self>) {
        match self.open.get(&()) {
            Some(_) => self.close(cx),
            None => self.show(if connections { CONNECTIONS } else { 0 }, cx),
        }
    }

    /// Экран на разделе `section`: первая выбираемая строка, колонка с начала; "Подключения"
    /// без отчёта - отчёт; "Окружение" без итога - проверка.
    fn show(&mut self, section: usize, cx: &mut Cx<Self>) {
        let Some(sees) = self.sees(&cx.views()) else {
            return;
        };
        self.card_styles(&sees.settings);
        let rows = self.rows(section, &sees, &BARE);
        let last = rows.len().saturating_sub(1);
        let first = nearest_selectable(0, 1, last, |row| {
            rows.get(row).is_some_and(|it| it.act == RowAction::Nothing)
        });
        let under = cx
            .read::<ShownFiles>(&())
            .and_then(|it| it.active().cloned());
        let project = cx.read::<Project>(&()).cloned();
        match self.open.get_mut(&(), cx) {
            Some(open) => {
                open.section = section;
                open.row = first;
                open.sight = ListScroll::default();
                open.keys = KeysTab::default();
                open.moving = None;
            }
            None => {
                let open = Open {
                    section,
                    row: first,
                    sight: ListScroll::default(),
                    keys: KeysTab::default(),
                    gitlab: None,
                    moving: None,
                    pressed: None,
                    under,
                    project,
                };
                self.open.insert((), open, cx);
                // Клавиши под экраном и после него - у редактора.
                cx.focus(crate::exec::view::EDITOR);
            }
        }
        if section == CONNECTIONS && self.report.is_empty() {
            self.connect(cx);
        }
        if section == ENVIRONMENT {
            cx.send(NeedMsg::Survey);
        }
        self.sync(cx);
    }

    /// Экран закрыт: набранное в поле узла GitLab записано.
    fn close(&mut self, cx: &mut Cx<Self>) {
        self.submit_gitlab(cx);
        self.open.remove(&(), cx);
        self.sync(cx);
    }

    /// Поле экрана - по его состоянию.
    fn sync(&mut self, cx: &mut Cx<Self>) {
        let wanted = self.open.get(&()).and_then(Open::typing);
        match (wanted, self.typing.get(&()).copied()) {
            (None, Some(_)) => _ = self.typing.remove(&(), cx),
            (Some(wanted), None) => _ = self.typing.insert((), wanted, cx),
            (Some(wanted), Some(now)) if wanted != now => {
                if let Some(typing) = self.typing.get_mut(&(), cx) {
                    *typing = wanted;
                }
            }
            _ => {}
        }
    }

    /// Набранное в поле узла GitLab - в настройки; поле закрыто, отчёт о подключениях забыт.
    fn submit_gitlab(&mut self, cx: &mut Cx<Self>) {
        let Some(field) = self
            .open
            .get_mut(&(), cx)
            .and_then(|open| open.gitlab.take())
        else {
            return;
        };
        let gitlab = field.text().trim().to_owned();
        cx.send(ConfigMsg::Store(vec![("gitlab".into(), Some(gitlab))]));
        self.report.clear();
        self.sync(cx);
    }

    /// Отчёт о подключениях; уже идёт - ничего.
    fn connect(&mut self, cx: &mut Cx<Self>) {
        if self.connecting {
            return;
        }
        let Some(gitlab) = cx
            .read::<CurrentSettings>(&())
            .map(|it| it.settings.gitlab.clone())
        else {
            return;
        };
        self.connecting = true;
        let root = cx.read::<Project>(&()).cloned();
        let report = Query::new(WorkQueue::Programs, move |world| {
            let report = world.connections_report(root.as_deref(), &gitlab);

            report.lines().map(str::to_owned).collect::<Vec<_>>()
        });
        cx.query(
            report.in_slot(CONNECT).indicator(WorkIndicator::Connecting),
            SetupMsg::Reported,
        );
    }

    fn reported(&mut self, answer: Answer<Vec<String>>) {
        self.connecting = false;
        let report = match answer {
            Answer::Cached(report) | Answer::Fresh(report) => report,
            Answer::Failed => Vec::new(),
        };
        self.report = report;
    }
}

impl Component for Setup {
    const ID: Owner = Owner::SettingsScreen;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::CurrentSettings,
        ViewTypeId::ShownFiles,
        ViewTypeId::Project,
        ViewTypeId::Window,
    ];
    type Msg = SetupMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SetupMsg, cx: &mut Cx<Self>) {
        match msg {
            SetupMsg::Toggle { connections } => self.toggle(connections, cx),
            SetupMsg::Reported(answer) => self.reported(answer),
            SetupMsg::Pasted(pasted) => self.pasted(pasted, cx),
            SetupMsg::Reset(reply) => self.reset_answered(reply, cx),
        }
        self.sync(cx);
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::CurrentSettings(()) => {
                if let Some(settings) = cx
                    .read::<CurrentSettings>(&())
                    .map(|it| Arc::clone(&it.settings))
                    && self.open.get(&()).is_some()
                {
                    self.card_styles(&settings);
                }
            }
            // Показ другой вкладки и смена проекта закрывают экран; закрытие вкладки под ним - нет,
            // он остаётся над соседней.
            ViewId::ShownFiles(()) => {
                let shown = cx
                    .read::<ShownFiles>(&())
                    .and_then(|it| it.active().cloned());
                let under = self.open.get(&()).map(|open| open.under.clone());
                let tabs = cx.read::<Tabs>(&());
                let open = |path: &PathBuf| {
                    tabs.is_some_and(|it| it.rows.iter().flatten().any(|tab| tab == path))
                };
                if let (Some(shown), Some(under)) = (shown, under)
                    && Some(&shown) != under.as_ref()
                {
                    match under.as_ref().is_none_or(open) {
                        true => self.close(cx),
                        false => {
                            if let Some(open) = self.open.get_mut(&(), cx) {
                                open.under = Some(shown);
                            }
                        }
                    }
                }
            }
            ViewId::Project(()) => {
                let project = cx.read::<Project>(&()).cloned();
                if self
                    .open
                    .get(&())
                    .is_some_and(|open| open.project != project)
                {
                    self.close(cx);
                }
            }
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|it| it.focused);
                if !focused
                    && let Some(open) = self.open.get_mut(&(), cx)
                    && open.keys.recording()
                {
                    open.keys.stop_recording();
                }
            }
            _ => {}
        }
        self.sync(cx);
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let typing = *area == AreaId::SettingsField;
        match input {
            Input::Action(act, _) if typing => self.field_act(act, cx),
            Input::Action(act, _) => self.screen_key(act, cx),
            Input::Text(text) if typing => self.typed(&text, cx),
            Input::Shortcut(stroke) => self.stroke(stroke, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source,
                clicks,
            } => {
                let spot = match source {
                    InputSource::Settings(spot) => Some(spot),
                    _ => None,
                };
                self.click((spot, at, clicks), cx);
            }
            Input::Drag { at, .. } => self.drag(at, cx),
            Input::Release { .. } | Input::Cancel(_) => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    (open.moving, open.pressed) = (None, None);
                }
            }
            Input::Wheel { delta, phase, .. } => self.wheel((delta, phase), cx),
            Input::Close => self.close(cx),
            _ => {}
        }
        self.sync(cx);
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        seen: &ViewReader,
    ) -> Option<HitInfo> {
        if !matches!(area, AreaId::Settings | AreaId::SettingsField) {
            return None;
        }
        let open = self.open.get(&())?;
        let sees = self.sees(seen)?;
        let spot = self.spot(open, (&sees, now), at);
        let cursor = match spot {
            None | Some(FormSpot::Spot(Spot::Outside)) => Cursor::Default,
            Some(FormSpot::Spot(Spot::Head)) => Cursor::Grab,
            Some(FormSpot::Field(_)) if open.section == KEYS || open.gitlab.is_some() => {
                Cursor::Text
            }
            Some(_) => Cursor::Pointer,
        };

        Some(HitInfo {
            source: spot.map_or(InputSource::Unnamed, InputSource::Settings),
            cursor,
            // Нажатия подряд по шапке и по полю - свои.
            click_group: match spot {
                Some(FormSpot::Spot(Spot::Head)) => (1, 0),
                Some(FormSpot::Field(index)) => (2, index),
                _ => (0, 0),
            },
            ..HitInfo::default()
        })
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
        if *area != AreaId::Settings {
            return;
        }
        let (Some(open), Some(sees)) = (self.open.get(&()), self.sees(seen)) else {
            return;
        };
        let lit = seen
            .read::<PointerTarget>(&())
            .and_then(|hot| hot.hovered.as_ref());
        let lit = lit.and_then(|(over, source)| match source {
            InputSource::Settings(spot) if over.component == Owner::SettingsScreen => Some(*spot),
            _ => None,
        });
        let fonts = seen.fonts();
        let place = FormPlace::new(look, window(seen), self.shift);
        let mut pen = Pen { out, look, fonts };
        match open.section {
            KEYS => {
                let view: KeysView = keys::view(open, &sees);
                let form = self.form(open, (&sees, now), Body::<()>::Keys(&view), None);
                place.paint(&mut pen, &form, lit);
            }
            _ => {
                let rows = self.shown_rows(open, &sees);
                let editing = open.gitlab.as_ref().map(Field::input);
                let form = self.form(open, (&sees, now), Body::Rows(&rows), editing);
                place.paint(&mut pen, &form, lit);
            }
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<crate::exec::Deadline> {
        let due = self.open.get(&())?.sight.animation_end(now)?;

        Some(crate::exec::Deadline {
            at: due,
            redraw: crate::exec::RedrawNeed::UntilDeadline,
            name: GLIDE_DEADLINE,
        })
    }

    /// Экран закрыт, вкладка "Клавиши" покинута, отчёт о подключениях не ждётся; сдвиг, карточки
    /// и последний отчёт остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Setup {
            shift: self.shift,
            cards: self.cards.take(),
            report: std::mem::take(&mut self.report),
            ..Setup::default()
        };
    }
}
