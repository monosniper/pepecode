//! Экран настроек модалкой: шесть разделов, строки с переключателями и значениями, вкладка
//! "Клавиши", поле узла GitLab, отчёт о подключениях, раздел "Окружение" по строкам `Need`.
//! Выбранное пишет `Config` в файл настроек и применяет сразу.

mod keys;
pub mod msg;
mod rows;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use pepe_lib::{
    config::settings::Settings, editor::list::nearest_selectable, keymap::tab::KeysTab,
};
use pepe_ui::{
    draw::base::{
        Body, Card, Field as Row, Form, Input as Typed, KeysView, Part, Spot, style_cards,
    },
    draw::{
        Area as Room, Display, FieldSpot, Look,
        pen::{FormPlace, FormSpot, Pen},
    },
    keys::Act as K,
    theme::Theme,
};

use crate::{
    config::{msg::ConfigMsg, view::Tuning},
    exec::{
        Component, Cx, Family, KeyRef, Part as Owner, Reader, Seen, Tracked, View, feeds,
        input::{Button, Context, Cursor, Grab, Input, Source, Under},
        view::{
            Area, AreaKind, AreaRef, AreaView, Held, Hot, Keys, Place, PlaceId, PlaceView, Point,
            Project, Rect, Sign, Window,
        },
        work::{Answer, Lane, Query, Slot},
    },
    need::{
        msg::NeedMsg,
        view::{self as need, Environment},
    },
    panes::view::{Shown, Tabs},
    servers::view::Served,
    widget::{
        field::Field,
        list::{Rows, Sight},
    },
};
use msg::SetupMsg;
use rows::{Around, BARE, CONNECTIONS, Change, ENVIRONMENT, KEYS, RowAction, SECTIONS, change};
use view::{SCREEN, Screen, ScreenView};

use crate::list::AreaId;

const GLIDE_DEADLINE: &str = "доезд колонки настроек";

/// Отчёт о подключениях.
const CONNECT: Slot = Slot::new("connections");

/// Поле экрана.
const TYPING: AreaRef = AreaRef {
    part: Owner::Setup,
    area: AreaId::SetupField,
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

impl View<Area> for Typing {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        let (acts, strokes) = match *self {
            Typing::Keys { strokes } => (keys::ACTS, strokes),
            Typing::Gitlab => (keys::GITLAB_ACTS, false),
        };

        AreaView {
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
                passing: false,
            }),
            acts,
            strokes,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Typing {
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        whole(seen)
    }
}

/// Открытый экран.
struct Open {
    section: usize,
    /// Выбранная строка раздела.
    row: usize,
    /// Колонка раздела.
    sight: Sight,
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

impl View<Area> for Open {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Settings,
                text: false,
                passing: false,
            }),
            take: true,
            active: self.typing().map(|_| TYPING),
            acts: SCREEN_ACTS,
            ..AreaView::plain(AreaKind::Veil)
        }
    }
}

impl View<Place> for Open {
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        whole(seen)
    }
}

impl View<Screen> for Open {
    fn view(&self, (): &(), _: &mut Reader) -> ScreenView {
        ScreenView {
            at: (self.section, self.row),
            gitlab: self.gitlab.as_ref().map(|field| field.text().to_owned()),
        }
    }
}

/// Всё окно.
fn whole(seen: &mut Reader) -> PlaceView {
    let window = seen.see::<Window>(&());

    window.map_or(PlaceView::default(), |it| {
        Rect::new(0.0, 0.0, it.width, it.height).into()
    })
}

fn window(seen: &Seen) -> Room {
    let window = seen.see::<Window>(&());

    window
        .map_or(Rect::default(), |it| {
            Rect::new(0.0, 0.0, it.width, it.height)
        })
        .area()
}

/// Чтение экрана: показ, место, высоты.
struct Sees<'a> {
    seen: Seen<'a>,
    look: &'a Look,
    settings: Arc<Settings>,
    file: Arc<str>,
}

#[derive(Default)]
pub struct Setup {
    open: Tracked<Open>,
    typing: Tracked<Typing>,
    /// Сдвиг модалки от места посреди окна: помнится между открытиями.
    shift: (f32, f32),
    /// Карточки стилей подсветки и тема, для которой они собраны.
    cards: Option<(String, Vec<Card>)>,
    /// Строки последнего отчёта о подключениях.
    report: Vec<String>,
    /// Идёт отчёт о подключениях.
    connecting: bool,
}

feeds! { Setup {
    open: Open[id: ()] => { Area(SCREEN), Place(PlaceId { area: SCREEN, by: SCREEN }), Screen(id) }
    typing: Typing[id: ()] => { Area(TYPING), Place(PlaceId { area: TYPING, by: SCREEN }) }
} }

impl Setup {
    fn sees<'a>(&self, seen: &Seen<'a>) -> Option<Sees<'a>> {
        let tuning = seen.see::<Tuning>(&())?;

        Some(Sees {
            seen: *seen,
            look: seen.look(),
            settings: Arc::clone(&tuning.settings),
            file: Arc::clone(&tuning.file),
        })
    }

    /// Строки раздела `section` с чужим `around` (у "Окружения" - строки `Need`).
    fn rows(&self, section: usize, sees: &Sees, around: &Around) -> Vec<Row<RowAction>> {
        if section == ENVIRONMENT {
            let needs = sees.seen.see::<Environment>(&()).and_then(Option::as_deref);
            let rows = need::rows(needs).into_iter();

            return rows
                .map(|row| Row {
                    label: row.label,
                    caption: row.caption,
                    control: row.control,
                    act: match row.act {
                        need::Row::Nothing => RowAction::Nothing,
                        _ => RowAction::Need,
                    },
                })
                .collect();
        }
        let cards = self.cards.as_ref();

        rows::rows(section, &sees.settings, (cards, &self.report), around)
    }

    /// Строки раздела, какими их видит пользователь: подписи клавиш, серверы, набранное.
    fn shown_rows(&self, open: &Open, sees: &Sees) -> Vec<Row<RowAction>> {
        let label = |act: K| sees.look.keys.get(act).to_owned();
        let served = |module: usize| sees.seen.see::<Served>(&module).cloned();
        let typed = open.gitlab.as_ref().map(Field::text);
        let around = Around {
            keys: &label,
            served: &served,
            typed_gitlab: typed,
        };

        self.rows(open.section, sees, &around)
    }

    /// Карточки стилей - под тему действующих настроек.
    fn card_styles(&mut self, now: &Settings) {
        if (self.cards.as_ref()).is_none_or(|(theme, _)| *theme != now.theme_name) {
            let cards = style_cards(Theme::named(&now.theme_name).unwrap_or(now.theme));
            self.cards = Some((now.theme_name.clone(), cards));
        }
    }

    /// Экран для рисунка и попадания.
    fn form<'a, R>(
        &self,
        open: &Open,
        (sees, now): (&'a Sees, Instant),
        body: Body<'a, R>,
        editing: Option<Typed<'a>>,
    ) -> Form<'a, R> {
        Form {
            sections: &SECTIONS,
            section: open.section,
            body,
            pinned: 0,
            picked: open.row,
            scroll: open.sight.drawn(now) as f32,
            file: &sees.file,
            editing,
            shift: self.shift,
        }
    }

    /// Нарисованный экран: что под точкой `at`.
    fn spot(&self, open: &Open, (sees, now): (&Sees, Instant), at: Point) -> Option<FormSpot> {
        let fonts = sees.seen.fonts();
        let place = FormPlace::new(sees.look, window(&sees.seen), self.shift);
        let mut out = Display::default();
        let pen = Pen {
            out: &mut out,
            look: sees.look,
            fonts,
        };
        let at = (at.x, at.y);
        match open.section {
            KEYS => {
                let view = keys::view(open, sees);
                let form = self.form(open, (sees, now), Body::<()>::Keys(&view), None);

                place.under(&pen, &form, at)
            }
            _ => {
                let rows = self.shown_rows(open, sees);
                let form = self.form(open, (sees, now), Body::Rows(&rows), None);

                place.under(&pen, &form, at)
            }
        }
    }

    /// Поле строки `index` или поиска вкладки в точках окна.
    fn field_spot(
        &self,
        open: &Open,
        sees: &Sees,
        index: usize,
        now: Instant,
    ) -> Option<FieldSpot> {
        let fonts = sees.seen.fonts();
        let place = FormPlace::new(sees.look, window(&sees.seen), self.shift);
        let mut out = Display::default();
        let pen = Pen {
            out: &mut out,
            look: sees.look,
            fonts,
        };
        match open.section {
            KEYS => {
                let view = keys::view(open, sees);
                let form = self.form(open, (sees, now), Body::<()>::Keys(&view), None);

                place.field(&pen, &form, index)
            }
            _ => {
                let rows = self.shown_rows(open, sees);
                let form = self.form(open, (sees, now), Body::Rows(&rows), None);

                place.field(&pen, &form, index)
            }
        }
    }

    /// Колонка раздела: высота, видимая часть, места строк.
    fn extent(&self, open: &Open, sees: &Sees) -> (f64, f64, Vec<(f64, f64)>) {
        let (area, ui) = (
            pepe_ui::draw::base::form_area(
                {
                    let room = window(&sees.seen);
                    (room.width, room.height)
                },
                sees.look.scale.ui,
            ),
            sees.look.scale.ui,
        );
        if open.section == KEYS {
            let view = keys::view(open, sees);
            let (total, visible) = pepe_ui::draw::base::keys_extent(ui, &view, area);
            let spans = (0..view.lines.len())
                .map(|line| pepe_ui::draw::base::keys_span(ui, &view, line).unwrap_or_default())
                .map(|(from, to)| (f64::from(from), f64::from(to)))
                .collect();

            return (f64::from(total), f64::from(visible), spans);
        }
        let rows = self.rows(open.section, sees, &BARE);
        let (total, visible) = pepe_ui::draw::base::form_extent(ui, (&rows, 0), area);
        let spans = (0..rows.len())
            .map(|row| {
                pepe_ui::draw::base::form_span(ui, (&rows, 0, row), area).unwrap_or_default()
            })
            .map(|(from, to)| (f64::from(from), f64::from(to)))
            .collect();

        (f64::from(total), f64::from(visible), spans)
    }

    /// Строка `row` раздела видна.
    fn reveal(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(sees) = self.sees(&cx.seen()) else {
            return;
        };
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let (total, view, spans) = self.extent(open, &sees);
        let now = cx.now;
        if let Some(open) = self.open.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &spans,
                page: 1,
                view,
                last: (total - view).max(0.0),
            };
            if row < spans.len() {
                open.sight.show(row, rows, now);
            }
        }
    }

    /// Строк 32 в видимой части колонки: страница PgUp и PgDn.
    fn page(&self, sees: &Sees) -> usize {
        let room = window(&sees.seen);
        let ui = sees.look.scale.ui;
        let area = pepe_ui::draw::base::form_area((room.width, room.height), ui);
        let (_, view) = pepe_ui::draw::base::form_extent::<()>(ui, (&[], 0), area);

        (view / (pepe_ui::draw::base::FORM_ROW * ui)).max(1.0) as usize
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
        let Some(sees) = self.sees(&cx.seen()) else {
            return;
        };
        self.card_styles(&sees.settings);
        let rows = self.rows(section, &sees, &BARE);
        let last = rows.len().saturating_sub(1);
        let first = nearest_selectable(0, 1, last, |row| {
            rows.get(row).is_some_and(|it| it.act == RowAction::Nothing)
        });
        let under = cx.see::<Shown>(&()).and_then(|it| it.active().cloned());
        let project = cx.see::<Project>(&()).cloned();
        match self.open.get_mut(&(), cx) {
            Some(open) => {
                open.section = section;
                open.row = first;
                open.sight = Sight::default();
                open.keys = KeysTab::default();
                open.moving = None;
            }
            None => {
                let open = Open {
                    section,
                    row: first,
                    sight: Sight::default(),
                    keys: KeysTab::default(),
                    gitlab: None,
                    moving: None,
                    pressed: None,
                    under,
                    project,
                };
                self.open.insert((), open, cx);
                // Клавиши под экраном и после него - у редактора, как main.
                cx.focus(crate::exec::view::EDITOR);
            }
        }
        if section == CONNECTIONS && self.report.is_empty() {
            self.connect(cx);
        }
        if section == ENVIRONMENT {
            cx.to(NeedMsg::Survey);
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
        cx.to(ConfigMsg::Store(vec![("gitlab".into(), Some(gitlab))]));
        self.report.clear();
        self.sync(cx);
    }

    /// Отчёт о подключениях; уже идёт - ничего.
    fn connect(&mut self, cx: &mut Cx<Self>) {
        if self.connecting {
            return;
        }
        let Some(gitlab) = cx.see::<Tuning>(&()).map(|it| it.settings.gitlab.clone()) else {
            return;
        };
        self.connecting = true;
        let root = cx.see::<Project>(&()).cloned();
        let report = Query::new(Lane::Tools, move |world| {
            let report = world.connections(root.as_deref(), &gitlab);

            report.lines().map(str::to_owned).collect::<Vec<_>>()
        });
        cx.query(
            report.at(CONNECT).sign(Sign::Connecting),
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

    /// Клавиша экрана (не поля): Esc закрывает, Tab - разделы, стрелки и страницы - строки,
    /// влево и вправо, Enter, пробел - значение или действие строки.
    fn screen_key(&mut self, act: K, cx: &mut Cx<Self>) {
        let Some((section, row)) = self.open.get(&()).map(|it| (it.section, it.row)) else {
            return;
        };
        match act {
            K::CommonCancel => return self.close(cx),
            // Показ вкладки открывает текст под экраном.
            K::TabsNext | K::TabsPrev => {
                self.close(cx);
                return cx.act(
                    crate::exec::input::Act::Key(act),
                    Source::Keyboard,
                    crate::exec::view::EDITOR,
                );
            }
            K::FocusNext | K::FocusPrev => {
                let step = match act {
                    K::FocusPrev => SECTIONS.len() - 1,
                    _ => 1,
                };
                return self.show((section + step) % SECTIONS.len(), cx);
            }
            _ => {}
        }
        let Some(sees) = self.sees(&cx.seen()) else {
            return;
        };
        let rows = self.rows(section, &sees, &BARE);
        let shape = (rows.len(), self.page(&sees));
        let skip = |at: usize| rows[at].act == RowAction::Nothing;
        match pepe_lib::editor::list::pick(Some(act), row, shape, true, skip) {
            Some(row) => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.row = row;
                }
                self.reveal(row, cx);
            }
            None if section == KEYS => {}
            None => match act {
                K::ChoicePrev => self.change((section, row), (-1, None), cx),
                K::ChoiceNext => self.change((section, row), (1, None), cx),
                _ => {}
            },
        }
    }

    /// Строка `row` раздела `section`: значение на шаг `step` (или карточка `card`) дальше
    /// нынешнего либо действие строки; строку "Окружения" решает `Need`.
    fn change(
        &mut self,
        (section, row): (usize, usize),
        (step, card): (isize, Option<usize>),
        cx: &mut Cx<Self>,
    ) {
        if section == ENVIRONMENT {
            return cx.to(NeedMsg::Row(row));
        }
        let Some(sees) = self.sees(&cx.seen()) else {
            return;
        };
        let rows = self.rows(section, &sees, &BARE);
        let Some(act) = rows.get(row).map(|it| it.act) else {
            return;
        };
        match change(act, step, card, &sees.settings) {
            Change::Store(key, value) => cx.to(ConfigMsg::Store(vec![(key, Some(value))])),
            Change::OpenSettings | Change::CheckCode(None) => cx.to(ConfigMsg::OpenFile),
            Change::Edit(text) => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.gitlab = Some(Field::new(text));
                }
                self.sync(cx);
            }
            Change::Connectors => self.connect(cx),
            Change::CheckCode(Some(path)) => {
                self.close(cx);
                cx.to(ConfigMsg::OpenCheck(path));
            }
            Change::AddCheck => {
                cx.to(ConfigMsg::AddCheck);
                self.close(cx);
            }
            Change::Nothing => {}
        }
    }

    /// Нажатие по месту `spot`: идёт правка поля GitLab - набранное записывается (кроме нажатия в
    /// само поле); мимо вкладки "Клавиши" - её поверхность закрыта; раздел, строка, закрытие,
    /// файл настроек, шапка.
    fn click(&mut self, (spot, at, clicks): (Option<FormSpot>, Point, usize), cx: &mut Cx<Self>) {
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let section = open.section;
        let editing = matches!(spot, Some(FormSpot::Field(_))) && open.gitlab.is_some();
        if !editing {
            self.submit_gitlab(cx);
        }
        let keys = matches!(spot, Some(FormSpot::Spot(Spot::Keys(_))));
        if !keys && let Some(open) = self.open.get_mut(&(), cx) {
            open.keys.close_popup();
        }
        match spot {
            Some(FormSpot::Spot(Spot::Keys(spot))) => self.keys_spot(spot, cx),
            Some(FormSpot::Spot(Spot::Section(section))) => self.show(section, cx),
            Some(FormSpot::Spot(Spot::Row(row, part))) => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.row = row;
                }
                let change = match part {
                    Some(Part::Less) => (-1, None),
                    Some(Part::More) | None => (1, None),
                    Some(Part::Pick(card)) => (1, Some(card)),
                };
                self.change((section, row), change, cx);
            }
            Some(FormSpot::Field(index)) => self.field_press((index, at, clicks), cx),
            Some(FormSpot::Spot(Spot::Close | Spot::Outside)) => self.close(cx),
            Some(FormSpot::Spot(Spot::File)) => cx.to(ConfigMsg::OpenFile),
            Some(FormSpot::Spot(Spot::Head)) => {
                if clicks > 1 {
                    self.shift = (0.0, 0.0);
                    if let Some(open) = self.open.get_mut(&(), cx) {
                        open.moving = None;
                    }
                } else if let Some(open) = self.open.get_mut(&(), cx) {
                    open.moving = Some(at);
                    cx.grab(Grab::Shove);
                }
            }
            None => {}
        }
        self.sync(cx);
    }

    /// Нажатие в поле: поиск вкладки "Клавиши" или поле узла GitLab (поле не правится - строка).
    fn field_press(&mut self, (index, at, clicks): (usize, Point, usize), cx: &mut Cx<Self>) {
        let Some(sees) = self.sees(&cx.seen()) else {
            return;
        };
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let (section, editing) = (open.section, open.gitlab.is_some());
        if section != KEYS && !editing {
            if let Some(open) = self.open.get_mut(&(), cx) {
                open.row = index;
            }
            return self.change((section, index), (1, None), cx);
        }
        let Some(spot) = self.field_spot(open, &sees, index, cx.now) else {
            return;
        };
        let by = (sees.seen.fonts(), sees.look.scale);
        let extend = cx
            .see::<Held>(&())
            .is_some_and(|mods| mods.has(pepe_ui::keys::Mods::SHIFT));
        if let Some(open) = self.open.get_mut(&(), cx) {
            if section == KEYS {
                open.keys.close_popup();
            }
            let field = match open.gitlab.as_mut() {
                Some(field) => field,
                None => open.keys.field_mut(),
            };
            field.press((at.x, spot), (clicks, extend), by);
            open.pressed = Some(spot);
            cx.grab(Grab::Field);
        }
    }

    /// Протяжка: шапки - экран едет за указателем в пределах окна; поля - выделение.
    fn drag(&mut self, at: Point, cx: &mut Cx<Self>) {
        let Some(sees) = self.sees(&cx.seen()) else {
            return;
        };
        let room = window(&sees.seen);
        let by = (sees.seen.fonts(), sees.look.scale);
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        if let Some(spot) = open.pressed {
            let field = match open.gitlab.as_mut() {
                Some(field) => field,
                None => open.keys.field_mut(),
            };
            return field.pull((at.x, spot), by);
        }
        let Some(from) = open.moving.replace(at) else {
            return;
        };
        let shift = (
            self.shift.0 + (at.x - from.x) as f32,
            self.shift.1 + (at.y - from.y) as f32,
        );
        self.shift = FormPlace::new(sees.look, room, shift).shift;
    }

    /// Колесо над колонкой раздела: сдвиг с доездом до края.
    fn wheel(
        &mut self,
        wheel: (winit::event::MouseScrollDelta, winit::event::TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let Some(sees) = self.sees(&cx.seen()) else {
            return;
        };
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let (total, view, spans) = self.extent(open, &sees);
        let line = f64::from(pepe_ui::draw::base::line_height(sees.look.scale.ui) as u32);
        let now = cx.now;
        if let Some(open) = self.open.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &spans,
                page: 1,
                view,
                last: (total - view).max(0.0),
            };
            open.sight.wheel(wheel, line, rows, now);
        }
    }

    /// Зажатые модификаторы для подписи записи сочетания.
    fn held(seen: &Seen) -> pepe_ui::keys::Mods {
        seen.see::<Held>(&())
            .copied()
            .unwrap_or(pepe_ui::keys::Mods::NONE)
    }
}

impl Component for Setup {
    const PART: Owner = Owner::Setup;
    const WATCHES: &'static [Family] = &[
        Family::Tuning,
        Family::Shown,
        Family::Project,
        Family::Window,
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

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Tuning(()) => {
                if let Some(settings) = cx.see::<Tuning>(&()).map(|it| Arc::clone(&it.settings))
                    && self.open.get(&()).is_some()
                {
                    self.card_styles(&settings);
                }
            }
            // Показ другой вкладки и смена проекта закрывают экран; закрытие вкладки под ним - нет,
            // он остаётся над соседней, как у main.
            KeyRef::Shown(()) => {
                let shown = cx.see::<Shown>(&()).and_then(|it| it.active().cloned());
                let under = self.open.get(&()).map(|open| open.under.clone());
                let tabs = cx.see::<Tabs>(&());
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
            KeyRef::Project(()) => {
                let project = cx.see::<Project>(&()).cloned();
                if self
                    .open
                    .get(&())
                    .is_some_and(|open| open.project != project)
                {
                    self.close(cx);
                }
            }
            KeyRef::Window(()) => {
                let focused = cx.see::<Window>(&()).is_some_and(|it| it.focused);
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
        let typing = *area == AreaId::SetupField;
        match input {
            Input::Act(act, _) if typing => self.field_act(act, cx),
            Input::Act(act, _) => self.screen_key(act, cx),
            Input::Text(text) if typing => self.typed(&text, cx),
            Input::Stroke(stroke) => self.stroke(stroke, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source,
                clicks,
            } => {
                let spot = match source {
                    Source::Form(spot) => Some(spot),
                    _ => None,
                };
                self.click((spot, at, clicks), cx);
            }
            Input::Drag { at, .. } => self.drag(at, cx),
            Input::Drop { .. } | Input::Cancel(_) => {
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

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        if !matches!(area, AreaId::Setup | AreaId::SetupField) {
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

        Some(Under {
            source: spot.map_or(Source::Nowhere, Source::Form),
            cursor,
            // Нажатия подряд по шапке и по полю - свои.
            spot: match spot {
                Some(FormSpot::Spot(Spot::Head)) => (1, 0),
                Some(FormSpot::Field(index)) => (2, index),
                _ => (0, 0),
            },
            ..Under::default()
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        if *area != AreaId::Setup {
            return;
        }
        let (Some(open), Some(sees)) = (self.open.get(&()), self.sees(seen)) else {
            return;
        };
        let lit = seen.see::<Hot>(&()).and_then(|hot| hot.over.as_ref());
        let lit = lit.and_then(|(over, source)| match source {
            Source::Form(spot) if over.part == Owner::Setup => Some(*spot),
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

    fn next_deadline(&self, now: Instant, _: &Seen) -> Option<crate::exec::Due> {
        let due = self.open.get(&())?.sight.due(now)?;

        Some(crate::exec::Due {
            at: due,
            frames: crate::exec::Frames::Until,
            why: GLIDE_DEADLINE,
        })
    }

    /// Экран закрыт, вкладка "Клавиши" покинута, отчёт о подключениях не ждётся; сдвиг, карточки
    /// и последний отчёт остаются, как main.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Setup {
            shift: self.shift,
            cards: self.cards.take(),
            report: std::mem::take(&mut self.report),
            ..Setup::default()
        };
    }
}
