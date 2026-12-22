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
    config::settings::Settings, editor::list::nearest_selectable, keymap::keys_page::KeysPage,
};
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, InputView, PixelRect, UiStyle,
        parts::{
            Body, Card, KeysView, Painter, RowPart, SettingRow, SettingsLayout, SettingsPart,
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
use view::{SCREEN, SettingsOffset, SettingsState, SettingsStateView};

use crate::registry::AreaId;
use crate::{
    config::{msg::ConfigMsg, view::CurrentSettings},
    exec::{
        Component, ComponentId, ComputeView, Cx, TrackedMap, TrackingReader, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, PointerCapture},
        view::{
            Area, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, Place, PlaceId,
            PlaceView, Point, PointerTarget, Project, Rect, Window, WorkIndicator,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::{ShownFiles, Tabs},
    requirements::{
        msg::RequirementsMsg,
        view::{Environment, RequirementRowAction, requirement_rows},
    },
    servers::view::LanguageServer,
    widget::{
        field::Field,
        list::{ListScroll, Rows},
    },
};

const SCROLL_DEADLINE: &str = "движение колонки настроек";

/// Отчёт о подключениях.
const CONNECT: RequestSlot = RequestSlot::new("connections");

/// Поле экрана.
const FIELD_AREA: AreaKey = AreaKey {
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
    /// Поиск вкладки "Клавиши": `captures_shortcuts` - берёт все нажатия сочетаниями (запись, поиск по
    /// нажатию, окошко записи).
    Keys { captures_shortcuts: bool },
    /// Узел GitLab.
    Gitlab,
}

impl ComputeView<Area> for FocusedField {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let (acts, captures_shortcuts) = match *self {
            FocusedField::Keys { captures_shortcuts } => (keys::ACTS, captures_shortcuts),
            FocusedField::Gitlab => (keys::GITLAB_ACTS, false),
        };

        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            actions: acts,
            captures_shortcuts,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for FocusedField {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        full_window_place(views)
    }
}

/// Открытый экран.
struct OpenScreen {
    section: usize,
    /// Выбранная строка раздела.
    row: usize,
    /// Колонка раздела.
    list_scroll: ListScroll,
    keys: KeysPage<Field>,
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
            let captures_shortcuts =
                keys.is_recording() || keys.by_press().is_some() || keys.popup().is_some();

            FocusedField::Keys { captures_shortcuts }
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
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        full_window_place(views)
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

/// Сдвиг экрана от места посреди окна.
struct DialogOffset((f32, f32));

impl ComputeView<SettingsOffset> for DialogOffset {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> (f32, f32) {
        self.0
    }
}

/// Всё окно.
fn full_window_place(views: &mut TrackingReader) -> PlaceView {
    let window = views.read::<Window>(&());

    window.map_or(PlaceView::default(), |it| {
        Rect::new(0.0, 0.0, it.width, it.height).into()
    })
}

fn window(views: &ViewReader) -> PixelRect {
    let window = views.read::<Window>(&());

    window
        .map_or(Rect::default(), |it| {
            Rect::new(0.0, 0.0, it.width, it.height)
        })
        .area()
}

/// Чтение экрана: показ, место, высоты.
struct ScreenInputs<'a> {
    views: ViewReader<'a>,
    style: &'a UiStyle,
    settings: Arc<Settings>,
    file: Arc<str>,
}

#[derive(Default)]
pub struct SettingsScreen {
    open: TrackedMap<OpenScreen>,
    focused_field: TrackedMap<FocusedField>,
    /// Помнится между открытиями.
    dialog_offset: TrackedMap<DialogOffset>,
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
    dialog_offset: DialogOffset[id: ()] => { SettingsOffset(id) }
} }

impl SettingsScreen {
    fn offset(&self) -> (f32, f32) {
        self.dialog_offset
            .get(&())
            .map_or((0.0, 0.0), |offset| offset.0)
    }

    fn screen_inputs<'a>(&self, views: &ViewReader<'a>) -> Option<ScreenInputs<'a>> {
        let tuning = views.read::<CurrentSettings>(&())?;

        Some(ScreenInputs {
            views: *views,
            style: views.style(),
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
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        self.update_cards(&inputs.settings);
        let rows = self.rows(section, &inputs, &EMPTY_INPUTS);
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
                open.list_scroll = ListScroll::default();
                open.keys = KeysPage::default();
                open.last_drag_point = None;
            }
            None => {
                let open = OpenScreen {
                    section,
                    row: first,
                    list_scroll: ListScroll::default(),
                    keys: KeysPage::default(),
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
        let report = Query::new(WorkQueue::Programs, move |system| {
            let report = system.connections_report(root.as_deref(), &gitlab);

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
            SettingsScreenMsg::ResetAnswered(reply) => self.reset_answered(reply, cx),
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
                    tabs.is_some_and(|it| it.tabs.iter().flatten().any(|tab| tab == path))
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
                    && open.keys.is_recording()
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
            Input::Shortcut(shortcut) => self.handle_shortcut(shortcut, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => {
                let spot = match spot {
                    HitSpot::Settings(spot) => Some(spot),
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
        views: &ViewReader,
    ) -> Option<HitInfo> {
        if !matches!(area, AreaId::Settings | AreaId::SettingsField) {
            return None;
        }
        let open = self.open.get(&())?;
        let inputs = self.screen_inputs(views)?;
        let spot = self.spot_at(open, (&inputs, now), at);
        let cursor_icon = match spot {
            None | Some(SettingsSpot::Spot(SettingsPart::Outside)) => CursorIcon::Default,
            Some(SettingsSpot::Spot(SettingsPart::Head)) => CursorIcon::Grab,
            Some(SettingsSpot::Field(_)) if open.section == KEYS || open.gitlab.is_some() => {
                CursorIcon::Text
            }
            Some(_) => CursorIcon::Pointer,
        };

        Some(HitInfo {
            spot: spot.map_or(HitSpot::Unnamed, HitSpot::Settings),
            cursor_icon,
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
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        if *area != AreaId::Settings {
            return;
        }
        let (Some(open), Some(inputs)) = (self.open.get(&()), self.screen_inputs(views)) else {
            return;
        };
        let hovered = views
            .read::<PointerTarget>(&())
            .and_then(|target| target.hovered.as_ref());
        let hovered_spot = hovered.and_then(|(over, hit_spot)| match hit_spot {
            HitSpot::Settings(spot) if over.component == ComponentId::SettingsScreen => Some(*spot),
            _ => None,
        });
        let fonts = views.fonts();
        let place = SettingsLayout::new(style, window(views), self.offset());
        let mut painter = Painter { out, style, fonts };
        match open.section {
            KEYS => {
                let view: KeysView = keys::view(open, &inputs);
                let form = self.form(open, (&inputs, now), Body::<()>::Keys(&view), None);
                place.paint(&mut painter, &form, hovered_spot);
            }
            _ => {
                let rows = self.shown_rows(open, &inputs);
                let editing = open.gitlab.as_ref().map(Field::input);
                let form = self.form(open, (&inputs, now), Body::Rows(&rows), editing);
                place.paint(&mut painter, &form, hovered_spot);
            }
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<crate::exec::Deadline> {
        let due = self.open.get(&())?.list_scroll.animation_end(now)?;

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
            dialog_offset: std::mem::take(&mut self.dialog_offset),
            cards: self.cards.take(),
            report: std::mem::take(&mut self.report),
            ..SettingsScreen::default()
        };
    }
}
