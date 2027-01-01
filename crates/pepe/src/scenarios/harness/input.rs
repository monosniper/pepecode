//! Ввод сценария: клавиши, мышь, точки окна, время, просьбы открыть и закрыть файл.

use std::{fs, time::Duration};

use pepe_lib::{
    config::settings::Settings,
    keymap::key_press::{KeyPress, press},
};
use pepe_ui::{
    draw::{
        DrawList, Item,
        parts::{ToastSpot, Tone, row_height},
    },
    keys::{KeyAction, KeyName, Mods, Shortcut},
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::*;
use crate::{
    config::msg::ConfigMsg,
    exec::{
        Exec,
        input::{self, Button, HitSpot, Preedit, TextInput},
        place_of,
        view::{AreaId, AreaKey, OpenCause, Point, PointerTarget, Rect, Window, WindowView},
    },
    file_ops::view::NAME,
    files::view::{FileTree, PANEL, TREE},
    panes::view::{Tabs, search_preview_text, tab_bar_area, text_area},
    popup::msg::{Anchor, PopupMsg},
    scenarios::probes::ObserverProbeMsg,
    search::view::{INPUT_LINE, SearchKind, TYPING_DELAY},
    status::{
        msg::{Notice, Origin, StatusMsg},
        view::TOASTS_AREA,
    },
    system::store,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Text, Viewport},
    },
    widget::scroll::{max_top, page_rows},
};

pub const ROW_HEIGHT: f64 = 20.0;

/// Высота середины заголовка окна: на ней стоят его кнопки.
pub const TITLE_BUTTON_Y: f64 = 19.0;

/// Имя закрытия окна для `Harness::act`.
pub const CLOSE: &str = "закрыть";

/// Сочетание, которое назначает `Harness::bind`.
pub const BOUND_SHORTCUT: &str = "Ctrl+Alt+K";

/// Нажатие по имени: один символ набирается, прочее - сочетание клавиш в раскладке US.
pub fn pressed(name: &str) -> KeyPress {
    match name.chars().count() {
        1 => press::text(name),
        _ => press::pressed(name),
    }
}

/// Модификаторы, названные через плюс.
pub fn mods(names: &str) -> Mods {
    let matching = Mods::NAMES
        .iter()
        .filter(|(_, name)| names.split('+').any(|it| it == *name));

    matching.fold(Mods::NONE, |all, (one, _)| all.with(*one))
}

/// Точка внутри ячейки `cell` ряда `row` области.
pub fn cell_point(exec: &Exec, area: &AreaKey, row: usize, cell: usize) -> Point {
    let place = place_of(exec, area).unwrap();
    assert!(!place.is_empty(), "область {area:?} скрыта");

    let views = exec.views();
    let width = f64::from(views.fonts().cell(views.style().scale));
    let gutter = match &area.area {
        AreaId::Text(path) => views
            .read::<Viewport>(path)
            .map_or(0.0, |it| it.grid.gutter.into()),
        _ => 0.0,
    };

    Point {
        x: place.x + gutter + (cell as f64 + 0.25) * width,
        y: place.y + (row as f64 + 0.5) * views.style().line() as f64,
    }
}

impl Harness {
    /// Применяет настройки по умолчанию, изменённые в `change`.
    pub fn configure(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = Box::new(Settings::default());
        // Подсказки в коде выключены по той же причине, что и в `scenario_settings`.
        settings.inlays = false;
        change(&mut settings);
        self.exec.send(ConfigMsg::Settings(settings));
        self.settle();
    }

    /// Назначает действию `action` сочетание `BOUND_SHORTCUT`.
    pub fn bind(&mut self, action: KeyAction) {
        let shortcut = Shortcut::new(Mods::CTRL.with(Mods::ALT), KeyName::Letter(b'K'));
        self.configure(|settings| settings.keymap.set(action, vec![shortcut]).unwrap());
    }

    /// Меняет размер окна; масштаб и фокус остаются.
    pub fn resize(&mut self, width: f64, height: f64) {
        let window = *self.see::<Window>(&()).expect("окно");
        self.exec.window(WindowView {
            width,
            height,
            ..window
        });
    }

    /// Точка на имени во вкладке файла `name`.
    pub fn tab(&self, name: &str) -> Point {
        let panes = &self.see::<Tabs>(&()).unwrap().panes;
        let tab_rows: Vec<_> = (panes.iter())
            .map(|pane| self.rows(&tab_bar_area(pane.id)))
            .collect();
        let tab_row = tab_rows.iter().flatten().find(|(_, text)| text == name);
        let (rect, _) = tab_row.unwrap_or_else(|| panic!("вкладки {name} не видно: {tab_rows:?}"));

        Point {
            x: rect.x + 2.0,
            y: rect.y + 5.0,
        }
    }

    /// Просит открыть файл в активной панели, а с `in_other_pane` - в соседней.
    pub fn ask_open(&mut self, name: &str, in_other_pane: bool) {
        let (path, at) = (self.path(name), None);
        let params = OpenParams {
            in_other_pane,
            show: true,
            ..OpenParams::default()
        };
        self.exec.send(TextsMsg::Open { path, at, params });
    }

    /// Переименовывает файл или директорию на диске и сообщает об этом событием.
    pub fn rename(&mut self, old: &str, new: &str) {
        let (old, new) = (self.path(old), self.path(new));
        fs::rename(&old, &new).unwrap();
        self.exec.send(ObserverProbeMsg::Moved { old, new });
    }

    /// Открывает файл и доводит до конца всё начатое.
    pub fn open(&mut self, name: &str, in_other_pane: bool) {
        self.ask_open(name, in_other_pane);
        self.settle();
    }

    /// Открывает файл через строку "открыть файл". Чтение файла ждёт `work`.
    pub fn open_typed(&mut self, name: &str) {
        self.key("Ctrl+Shift+N");
        self.type_in(name);
        self.work();
        self.key("Enter");
    }

    /// Набирает `text` по символу.
    pub fn type_in(&mut self, text: &str) {
        for letter in text.chars() {
            self.key(&letter.to_string());
        }
    }

    /// Метод ввода показывает неподтверждённый текст `text` с курсором перед символом `caret`.
    pub fn compose(&mut self, text: &str, caret: usize) {
        let preedit = Preedit {
            text: text.into(),
            caret: Some(caret),
        };
        self.exec.compose(TextInput::Preedit(preedit));
    }

    /// Текст подтверждён в методе ввода.
    pub fn commit(&mut self, text: &str) {
        self.exec.compose(TextInput::Composed(text.into()));
    }

    /// Ищет `text` в окошке поиска по проекту. Найденное приходит сразу, прочее начатое ждёт
    /// `work`.
    pub fn grep(&mut self, text: &str) {
        let is_open = self.prompt().is_some_and(|it| it.kind == SearchKind::Grep);
        if !is_open || self.focus() != INPUT_LINE {
            self.key("Ctrl+Shift+F");
        }
        self.key("Ctrl+A");
        self.type_in(text);
        self.advance_and_wake(TYPING_DELAY);
        let finished_works = self.run_works();
        self.finish(finished_works);
    }

    /// Показывает файл `name` в предпросмотре окошка поиска по проекту: ищет его первое слово.
    pub fn peek(&mut self, name: &str) {
        let (path, text) = (self.path(name), self.on_disk(name));
        let is_separator = |character: char| !character.is_alphanumeric();
        let word = text.split(is_separator).find(|it| !it.is_empty()).unwrap();
        self.grep(word);
        for _ in 0..self.prompt().unwrap().rows.unwrap().count {
            if search_preview_text(&self.exec.views()) == Some(&path) {
                return;
            }
            self.key("Down");
        }
        assert_eq!(
            search_preview_text(&self.exec.views()),
            Some(&path),
            "не найден"
        );
    }

    pub fn close(&mut self, name: &str) {
        let paths = vec![self.path(name)];
        self.exec.send(TextsMsg::Close { paths });
    }

    /// Точка строки дерева с путём `name` от корня.
    pub fn row(&self, name: &str) -> Point {
        let (tree, path) = (self.see::<FileTree>(&()).expect("дерево"), self.path(name));
        let place = place_of(&self.exec, &TREE).expect("место дерева");
        let index = tree.lines.iter().position(|line| line.path == path);
        let index = index.unwrap_or_else(|| panic!("{name}: {:?}", self.tree()));
        let height = row_height(self.exec.views().style().scale.ui) as f64;

        Point {
            x: place.x + 100.0,
            y: place.y + (index as f64 - tree.top.fract() + 0.5) * height,
        }
    }

    /// Щёлкает по строке дерева и доводит до конца всё начатое.
    pub fn click_row(&mut self, name: &str) {
        self.click_at(self.row(name), Button::Left);
        self.settle();
    }

    /// Выделяет одну строку дерева и отдаёт ему фокус: каталог не раскрывается, файл не
    /// открывается.
    pub fn choose(&mut self, name: &str) {
        let at = self.row(name);
        self.exec.press(at, Button::Right);
        self.exec.release(at, Button::Right);
        self.key("Esc");
        assert_eq!(self.focus(), TREE);
    }

    /// Перетаскивает строку дерева `from` в точку `to` и отпускает.
    pub fn drag_row(&mut self, from: &str, to: Point) {
        self.exec.press(self.row(from), Button::Left);
        self.exec.move_pointer(to);
        self.exec.release(to, Button::Left);
    }

    /// Нажимает клавишу или сочетание: "Ctrl+Z", "Alt+Enter", "F3", "x". Начатая работа ждёт
    /// `work`.
    pub fn key(&mut self, name: &str) {
        self.exec.key(&pressed(name));
    }

    /// Повтор нажатия, который посылает удержанная клавиша.
    pub fn repeat(&mut self, name: &str) {
        let mut press = pressed(name);
        press.repeat = true;
        self.exec.key(&press);
    }

    /// Зажимает модификаторы, например "Ctrl+Shift"; с пустой строкой отпускает все.
    pub fn hold(&mut self, names: &str) {
        self.exec.modifiers(mods(names));
    }

    /// Верх области текста `name` в окне.
    pub fn area_y(&self, name: &str) -> f64 {
        crate::exec::place_of(&self.exec, &self.text_area(name)).map_or(0.0, |place| place.y)
    }

    /// Точка внутри ячейки `cell` ряда `row` области.
    pub fn at(&self, area: &AreaKey, row: usize, cell: usize) -> Point {
        cell_point(&self.exec, area, row, cell)
    }

    /// Точка внутри символа показанного текста `name`: строка и столбец с нуля.
    pub fn code(&self, name: &str, (line, column): (usize, usize)) -> Point {
        let place = place_of(&self.exec, &self.text_area(name)).expect("место текста");
        let viewport = self.see::<Viewport>(&self.path(name)).expect("текст");
        let corner = viewport.find((line, column));
        let corner = corner.unwrap_or_else(|| panic!("{name} {line}:{column} не видно"));

        Point {
            x: place.x + corner.x + f64::from(viewport.grid.cell) / 4.0,
            y: place.y + corner.y + viewport.grid.line as f64 / 2.0,
        }
    }

    /// Середина подписи `text`, нарисованной в области.
    pub fn label(&self, area: &AreaKey, text: &str) -> Point {
        let rows = self.rows(area);
        let row = rows.iter().find(|(_, label)| label == text);
        let (
            Rect {
                x,
                y,
                width,
                height,
            },
            _,
        ) = row.unwrap_or_else(|| panic!("{text}: {rows:?}"));

        Point {
            x: x + width / 2.0,
            y: y + height / 2.0,
        }
    }

    /// Лежит ли под точкой `point` области подложка одной строки: выбранной, под указателем.
    pub fn is_row_lit(&self, area: &AreaKey, point: Point) -> bool {
        let is_under = |((left, top), item): ((usize, usize), &Item)| match item {
            Item::Fill {
                edges,
                top: item_top,
                height,
                ..
            }
            | Item::Round {
                edges,
                top: item_top,
                height,
                ..
            } => {
                let (x, y) = (point.x - left as f64, point.y - top as f64);
                let rows = f64::from(*item_top)..f64::from(*item_top) + *height as f64;
                let is_row = *height as f64 <= 2.0 * ROW_HEIGHT;

                is_row && rows.contains(&y) && (f64::from(edges.0)..f64::from(edges.1)).contains(&x)
            }
            _ => false,
        };

        self.exec
            .drawn(area)
            .flat_map(DrawList::placed)
            .any(is_under)
    }

    /// Показывает в строке состояния сообщение `text`.
    pub fn tell(&mut self, tone: Tone, text: &str) {
        let origin = Origin::new(ComponentId::Status, UiText::Settings);
        let words = Phrase::OfFile(text.into());
        self.exec
            .send(StatusMsg::Notify(Notice::new(origin, tone, words)));
    }

    /// Закрывает верхнее уведомление крестиком в его правом верхнем углу.
    pub fn close_toast(&mut self) {
        let place = place_of(&self.exec, &TOASTS_AREA).unwrap();
        let points = (0..60).flat_map(|x| (0..60).map(move |y| (f64::from(x), f64::from(y))));
        for (x, y) in points.step_by(7) {
            let at = Point {
                x: place.x + place.width - x,
                y: place.y + y,
            };
            self.exec.move_pointer(at);
            let target = self.see::<PointerTarget>(&()).unwrap().hovered.clone();
            if target.is_some_and(|(_, spot)| spot == HitSpot::Toast(0, ToastSpot::Close)) {
                return self.click_at(at, Button::Left);
            }
        }
        panic!("крестика нет");
    }

    /// Щёлкает по подписи `text` области.
    pub fn click_label(&mut self, area: &AreaKey, text: &str) {
        let at = self.label(area, text);
        self.click_at(at, Button::Left);
    }

    pub fn click(&mut self, area: &AreaKey, row: usize, cell: usize) {
        let at = self.at(area, row, cell);
        self.click_at(at, Button::Left);
    }

    /// Щелчком в текст `name` под строкой поиска отдаёт ему фокус и ставит курсор в начало.
    pub fn focus_text_below(&mut self, name: &str) {
        let area = self.text_area(name);
        self.click(&area, 12, 0);
        assert_eq!(self.focus(), area);
        self.key("Ctrl+Home");
    }

    /// Щёлкает. Чтобы повторный щелчок в той же точке не стал двойным, перед ним проходит время.
    pub fn click_at(&mut self, at: Point, button: Button) {
        if self.last_press == Some(at) {
            self.advance_and_wake(Duration::from_secs(1));
        }
        self.last_press = Some(at);
        self.click_times(at, button, 1);
    }

    /// Щёлкает `times` раз подряд.
    pub fn click_times(&mut self, at: Point, button: Button, times: usize) {
        for _ in 0..times {
            self.exec.press(at, button);
            self.exec.release(at, button);
        }
    }

    /// Нажимает клавишу `name`, а для `CLOSE` просит закрыть окно.
    pub fn act(&mut self, name: &str) {
        match name {
            CLOSE => self.quit(),
            key => self.key(key),
        }
    }

    /// Просит закрыть окно.
    pub fn quit(&mut self) {
        self.exec.close_requested();
    }

    /// Крутит колесо в точке `at`; каждый щелчок - три ряда вниз.
    pub fn wheel(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(0.0, -clicks);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Крутит колесо вбок; каждый щелчок - три ячейки вправо.
    pub fn wheel_sideways(&mut self, at: Point, clicks: f32) {
        let delta = MouseScrollDelta::LineDelta(-clicks, 0.0);
        self.exec.wheel(at, delta, TouchPhase::Moved);
    }

    /// Ведёт пальцы по тачпаду на `offset` точек; `None` - пальцы отрывают.
    pub fn touch(&mut self, at: Point, offset: Option<(f64, f64)>) {
        let phase = match offset {
            Some(_) => TouchPhase::Moved,
            None => TouchPhase::Ended,
        };
        let delta = MouseScrollDelta::PixelDelta(offset.unwrap_or_default().into());
        self.exec.wheel(at, delta, phase);
    }

    /// Наводит указатель на место текста и держит его там, пока не появится подсказка о слове.
    pub fn point(&mut self, name: &str, row: usize, cell: usize) {
        let at = self.at(&self.text_area(name), row, cell);
        self.exec.move_pointer(at);
        self.advance_and_wake(pepe_lib::hints::hover::HOVER_DELAY);
    }

    pub fn close_button(&mut self) {
        self.click_at(
            Point {
                x: WIDTH - 16.0,
                y: TITLE_BUTTON_Y,
            },
            Button::Left,
        );
    }

    /// Середина отметки у строки с замечанием: `line` - номер строки в тексте без свёрток и
    /// переноса.
    pub fn problem_mark(&self, name: &str, line: usize) -> Point {
        let place = place_of(&self.exec, &self.text_area(name)).unwrap();
        let rows = self
            .see::<Text>(&self.path(name))
            .unwrap()
            .snapshot
            .line_count();
        let views = self.exec.views();
        let style = views.style();
        let height = place.area().height;
        let page = page_rows(height, style.line());
        let top_count = max_top(rows, page) + 1;
        let top = pepe_ui::draw::scrollbar::mark_at(
            (line, top_count),
            (height, style.line()),
            style.scale.ui,
        );
        let thickness = style.scale.size(pepe_ui::draw::scrollbar::MARK_THICK) as f64;

        Point {
            x: place.x + place.width - 1.0,
            y: place.y + f64::from(top) + thickness / 2.0,
        }
    }

    /// Открывает меню из двух действий у курсора текста `name`, как с клавиатуры.
    pub fn menu_at_caret(&mut self, name: &str) {
        let path = self.path(name);
        let caret = self.see::<Caret>(&path).unwrap().position;
        let cause = OpenCause {
            action: input::Action::Key(KeyAction::CodeFixes),
            spot: input::HitSpot::Keyboard,
        };
        self.exec.send(PopupMsg::Menu {
            cause,
            area: text_area(path.clone()),
            anchor: Anchor::Text(path, (caret.line, caret.column)),
            actions: vec![KeyAction::EditUndo, KeyAction::FindInFile],
            enabled: Vec::new(),
            labels: Vec::new(),
        });
        self.settle();
    }

    /// Точка на кнопке "+" в шапке панели файлов.
    pub fn files_add_button(&self) -> Point {
        let panel = place_of(&self.exec, &PANEL).unwrap();

        Point {
            x: panel.x + panel.width - 48.0,
            y: panel.y + 18.0,
        }
    }

    /// Выбирает пункт `item` меню кнопки "+" панели файлов.
    pub fn add_from_files_panel(&mut self, item: UiText) {
        self.click_at(self.files_add_button(), Button::Left);
        let menu = AreaKey {
            component: ComponentId::Popup,
            area: AreaId::Menu,
        };
        self.click_label(&menu, t(item));
        self.settle();
    }

    /// Открывает поле имени новой директории в выбранной строке дерева назначенным сочетанием.
    pub fn start_new_folder(&mut self) {
        self.bind(KeyAction::TreeNewFolder);
        self.key(BOUND_SHORTCUT);
        self.settle();
        assert_eq!(self.focus(), NAME);
    }

    pub fn menu_button(&mut self) {
        self.click_at(
            Point {
                x: 5.0,
                y: TITLE_BUTTON_Y,
            },
            Button::Left,
        );
    }

    /// Переводит часы системы вперёд, но исполнителя не будит.
    pub fn advance_clock(&self, time: Duration) {
        *store::lock(&self.system.now) += time;
    }

    pub fn advance_and_wake(&mut self, time: Duration) {
        self.advance_clock(time);
        self.exec.wake();
    }

    /// Проходит `ms` миллисекунд, и исполнитель просыпается.
    pub fn wait(&mut self, ms: u64) {
        self.advance_and_wake(Duration::from_millis(ms));
    }

    /// Пользователь уходил в другое окно и вернулся.
    pub fn return_to_window(&mut self) {
        self.focus_window(false);
        self.focus_window(true);
    }

    /// Окно получает фокус или теряет его.
    pub fn focus_window(&mut self, focused: bool) {
        let window = *self.see::<Window>(&()).expect("окно");
        self.exec.window(WindowView { focused, ..window });
    }
}
