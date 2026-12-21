//! Экран настроек: шесть разделов, строки с переключателями и значениями, вкладка
//! "Клавиши", поле узла GitLab, отчёт о подключениях, раздел "Окружение" по строкам `Requirements`.
//! Выбранное пишет `Config` в файл настроек и применяет сразу.

mod form;
mod input;
mod keys;
pub mod msg;
mod rows;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use msg::SettingsScreenMsg;
use pepe_lib::{
    config::settings::Settings, editor::list::nearest_selectable, keymap::tab::KeysTab,
};
use pepe_ui::{
    draw::{
        Area as Room, DrawList, FieldLayout, InputView, UiStyle,
        pen::{
            Body, Card, KeysView, Pen, RowPart, SettingRow, SettingsLayout, SettingsPart,
            SettingsSpot, SettingsView, style_cards,
        },
    },
    keys::KeyAction,
    theme::Theme,
};
use rows::{
    CONNECTIONS, EMPTY_INPUTS, ENVIRONMENT, KEYS, RowAction, RowEffect, RowInputs, SECTIONS,
    row_effect,
};
use view::{SCREEN, SettingsState, SettingsStateView};

use crate::registry::AreaId;
use crate::{
    config::{msg::ConfigMsg, view::CurrentSettings},
    exec::{
        Component, ComponentId, ComputeView, Cx, TrackedMap, TrackingReader, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, Context, Cursor, HitInfo, Input, InputSource, PointerCapture},
        view::{
            Area, AreaKind, AreaRef, AreaView, HeldModifiers, KeyHandling, Place, PlaceId,
            PlaceView, Point, PointerTarget, Project, Rect, Window, WorkIndicator,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::{ShownFiles, Tabs},
    requirements::{
        msg::RequirementsMsg,
        view::{self as need, Environment},
    },
    servers::view::LanguageServer,
    widget::{
        field::Field,
        list::{ListScroll, Rows},
    },
};

const SCROLL_DEADLINE: &str = "доезд колонки настроек";

/// Отчёт о подключениях.
const CONNECT: RequestSlot = RequestSlot::new("connections");

/// Поле экрана.
const FIELD_AREA: AreaRef = AreaRef {
    component: ComponentId::SettingsScreen,
    area: AreaId::SettingsField,
};

/// Действия экрана.
const SCREEN_ACTS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ChoicePrev,
    KeyAction::ChoiceNext,
    KeyAction::TabsNext,
    KeyAction::TabsPrev,
];

/// Что принимает поле экрана.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FocusedField {
    /// Поиск вкладки "Клавиши": `strokes` - берёт все нажатия сочетаниями (запись, поиск по
    /// нажатию, окошко записи).
    Keys { captures_shortcuts: bool },
    /// Узел GitLab.
    Gitlab,
}

impl ComputeView<Area> for FocusedField {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let (acts, strokes) = match *self {
            FocusedField::Keys {
                captures_shortcuts: strokes,
            } => (keys::ACTS, strokes),
            FocusedField::Gitlab => (keys::GITLAB_ACTS, false),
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

impl ComputeView<Place> for FocusedField {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        full_window_place(seen)
    }
}

/// Открытый экран.
struct OpenScreen {
    section: usize,
    /// Выбранная строка раздела.
    row: usize,
    /// Колонка раздела.
    sight: ListScroll,
    keys: KeysTab<Field>,
    /// Поле узла GitLab, пока его правят.
    gitlab: Option<Field>,
    /// Прошлая точка указателя, пока экран тянут за шапку.
    last_drag_point: Option<Point>,
    /// Поле, в котором зажат указатель.
    pressed: Option<FieldLayout>,
    /// Показанный текст, когда экран открыли: показ другого его закрывает.
    text_below: Option<PathBuf>,
    /// Проект, когда экран открыли: смена проекта его закрывает.
    project: Option<PathBuf>,
}

impl OpenScreen {
    fn focused_field(&self) -> Option<FocusedField> {
        if self.gitlab.is_some() {
            return Some(FocusedField::Gitlab);
        }
        (self.section == KEYS).then(|| {
            let keys = &self.keys;
            let strokes = keys.recording() || keys.by_press().is_some() || keys.popup().is_some();

            FocusedField::Keys {
                captures_shortcuts: strokes,
            }
        })
    }
}

impl ComputeView<Area> for OpenScreen {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Settings,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            focused_child: self.focused_field().map(|_| FIELD_AREA),
            actions: SCREEN_ACTS,
            ..AreaView::without_keys(AreaKind::Backdrop)
        }
    }
}

impl ComputeView<Place> for OpenScreen {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        full_window_place(seen)
    }
}

impl ComputeView<SettingsState> for OpenScreen {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> SettingsStateView {
        SettingsStateView {
            selected: (self.section, self.row),
            gitlab: self.gitlab.as_ref().map(|field| field.text().to_owned()),
            keys_search: self.keys.field().text().to_owned(),
        }
    }
}

/// Всё окно.
fn full_window_place(seen: &mut TrackingReader) -> PlaceView {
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
struct ScreenInputs<'a> {
    seen: ViewReader<'a>,
    look: &'a UiStyle,
    settings: Arc<Settings>,
    file: Arc<str>,
}

#[derive(Default)]
pub struct SettingsScreen {
    open: TrackedMap<OpenScreen>,
    focused_field: TrackedMap<FocusedField>,
    /// Сдвиг экрана настроек от места посреди окна: помнится между открытиями.
    dialog_offset: (f32, f32),
    /// Карточки стилей подсветки и тема, для которой они собраны.
    cards: Option<(String, Vec<Card>)>,
    /// Строки последнего отчёта о подключениях.
    report: Vec<String>,
    /// Идёт отчёт о подключениях.
    connecting: bool,
}

views_from_state! { SettingsScreen {
    open: OpenScreen[id: ()] => { Area(SCREEN), Place(PlaceId { area: SCREEN, parent: SCREEN }), SettingsState(id) }
    focused_field: FocusedField[id: ()] => { Area(FIELD_AREA), Place(PlaceId { area: FIELD_AREA, parent: SCREEN }) }
} }

impl SettingsScreen {
    fn screen_inputs<'a>(&self, seen: &ViewReader<'a>) -> Option<ScreenInputs<'a>> {
        let tuning = seen.read::<CurrentSettings>(&())?;

        Some(ScreenInputs {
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
        let Some(sees) = self.screen_inputs(&cx.views()) else {
            return;
        };
        self.update_cards(&sees.settings);
        let rows = self.rows(section, &sees, &EMPTY_INPUTS);
        let last = rows.len().saturating_sub(1);
        let first = nearest_selectable(0, 1, last, |row| {
            rows.get(row)
                .is_some_and(|it| it.action == RowAction::Nothing)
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
                open.last_drag_point = None;
            }
            None => {
                let open = OpenScreen {
                    section,
                    row: first,
                    sight: ListScroll::default(),
                    keys: KeysTab::default(),
                    gitlab: None,
                    last_drag_point: None,
                    pressed: None,
                    text_below: under,
                    project,
                };
                self.open.insert((), open, cx);
                // Клавиши под экраном и после него - у редактора.
                cx.focus(crate::exec::view::EDITOR);
            }
        }
        if section == CONNECTIONS && self.report.is_empty() {
            self.check_connections(cx);
        }
        if section == ENVIRONMENT {
            cx.send(RequirementsMsg::ShowReport);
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
        let wanted = self.open.get(&()).and_then(OpenScreen::focused_field);
        match (wanted, self.focused_field.get(&()).copied()) {
            (None, Some(_)) => _ = self.focused_field.remove(&(), cx),
            (Some(wanted), None) => _ = self.focused_field.insert((), wanted, cx),
            (Some(wanted), Some(now)) if wanted != now => {
                if let Some(typing) = self.focused_field.get_mut(&(), cx) {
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
    fn check_connections(&mut self, cx: &mut Cx<Self>) {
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
            SettingsScreenMsg::Reported,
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

impl Component for SettingsScreen {
    const ID: ComponentId = ComponentId::SettingsScreen;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::CurrentSettings,
        ViewTypeId::ShownFiles,
        ViewTypeId::Project,
        ViewTypeId::Window,
    ];
    type Msg = SettingsScreenMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SettingsScreenMsg, cx: &mut Cx<Self>) {
        match msg {
            SettingsScreenMsg::Toggle { connections } => self.toggle(connections, cx),
            SettingsScreenMsg::Reported(answer) => self.reported(answer),
            SettingsScreenMsg::Pasted(pasted) => self.pasted(pasted, cx),
            SettingsScreenMsg::Reset(reply) => self.reset_answered(reply, cx),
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
                    self.update_cards(&settings);
                }
            }
            // Показ другой вкладки и смена проекта закрывают экран; закрытие вкладки под ним - нет,
            // он остаётся над соседней.
            ViewId::ShownFiles(()) => {
                let shown = cx
                    .read::<ShownFiles>(&())
                    .and_then(|it| it.active().cloned());
                let under = self.open.get(&()).map(|open| open.text_below.clone());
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
                                open.text_below = Some(shown);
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
            Input::Shortcut(stroke) => self.handle_shortcut(stroke, cx),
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
                    (open.last_drag_point, open.pressed) = (None, None);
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
        let sees = self.screen_inputs(seen)?;
        let spot = self.spot(open, (&sees, now), at);
        let cursor = match spot {
            None | Some(SettingsSpot::Spot(SettingsPart::Outside)) => Cursor::Default,
            Some(SettingsSpot::Spot(SettingsPart::Head)) => Cursor::Grab,
            Some(SettingsSpot::Field(_)) if open.section == KEYS || open.gitlab.is_some() => {
                Cursor::Text
            }
            Some(_) => Cursor::Pointer,
        };

        Some(HitInfo {
            source: spot.map_or(InputSource::Unnamed, InputSource::Settings),
            cursor,
            // Нажатия подряд по шапке и по полю - свои.
            click_group: match spot {
                Some(SettingsSpot::Spot(SettingsPart::Head)) => (1, 0),
                Some(SettingsSpot::Field(index)) => (2, index),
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
        look: &UiStyle,
        seen: &ViewReader,
        out: &mut DrawList,
    ) {
        if *area != AreaId::Settings {
            return;
        }
        let (Some(open), Some(sees)) = (self.open.get(&()), self.screen_inputs(seen)) else {
            return;
        };
        let lit = seen
            .read::<PointerTarget>(&())
            .and_then(|hot| hot.hovered.as_ref());
        let lit = lit.and_then(|(over, source)| match source {
            InputSource::Settings(spot) if over.component == ComponentId::SettingsScreen => {
                Some(*spot)
            }
            _ => None,
        });
        let fonts = seen.fonts();
        let place = SettingsLayout::new(look, window(seen), self.dialog_offset);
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
            name: SCROLL_DEADLINE,
        })
    }

    /// Экран закрыт, вкладка "Клавиши" покинута, отчёт о подключениях не ждётся; сдвиг, карточки
    /// и последний отчёт остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = SettingsScreen {
            dialog_offset: self.dialog_offset,
            cards: self.cards.take(),
            report: std::mem::take(&mut self.report),
            ..SettingsScreen::default()
        };
    }
}
