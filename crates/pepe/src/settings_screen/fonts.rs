//! Список шрифтов кода: ищет моноширинные шрифты системы в фоне, показывает найденные по имени и
//! записывает выбранный в настройки.

use pepe_ui::draw::{BUILT_IN_CODE_FONT, CodeFontInfo, parts::FontListView, parts::FontOption};

use super::{msg::PasteField, rows::font_label, *};
use crate::widget::{field::FieldOutcome, list::List};

const FONTS: RequestSlot = RequestSlot::new("code fonts");

/// Известные моноширинные шрифты.
pub(super) struct CodeFonts {
    /// Номер набора шрифтов системы, среди которых их искали.
    asked_version: Option<u32>,
    found: Vec<CodeFontInfo>,
}

/// Пока поиск идёт, известен только встроенный шрифт.
impl Default for CodeFonts {
    fn default() -> Self {
        CodeFonts {
            asked_version: None,
            found: vec![CodeFontInfo {
                family: BUILT_IN_CODE_FONT.into(),
                supports_ligatures: true,
            }],
        }
    }
}

/// Раскрытый список.
pub(super) struct FontList {
    query: Field,
    list: List,
}

impl FontList {
    pub(super) fn field_mut(&mut self) -> &mut Field {
        &mut self.query
    }

    pub(super) fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.list.animation_end(now)
    }
}

/// Список, раскрытый у строки шрифта кода из строк раздела `rows`.
pub(super) fn list_view<'a>(
    screen: &'a OpenScreen,
    rows: &[SettingRow<RowAction>],
    fonts: &'a [FontOption],
    now: Instant,
) -> Option<FontListView<'a>> {
    let font_list = screen.font_list.as_ref()?;

    Some(FontListView {
        row: (rows.iter()).position(|row| row.action == RowAction::CodeFont)?,
        input: font_list.query.input(),
        fonts,
        selected: font_list.list.selected(),
        scroll: font_list.list.drawn_top(now) as f32,
    })
}

impl SettingsScreen {
    /// Ищет моноширинные шрифты, если открыт раздел "Вид", а набор шрифтов системы новый.
    pub(super) fn find_code_fonts(&mut self, cx: &mut Cx<Self>) {
        let version = cx.fonts().system_version();
        let is_view_shown = (self.screen.get(&())).is_some_and(|screen| screen.section == VIEW);
        if !is_view_shown || self.code_fonts.asked_version == Some(version) {
            return;
        }
        self.code_fonts.asked_version = Some(version);
        let search = cx.fonts().code_font_search();
        // Очередь не та, в которой читают файлы: открытие файла не ждёт поиска шрифтов.
        let query = Query::new(WorkQueue::Programs, move |_| search.run());
        cx.query(query.in_slot(FONTS), move |answer| {
            SettingsScreenMsg::CodeFontsFound(version, answer)
        });
    }

    /// Найденное показывает и уже раскрытый список: в нём остаётся выбранной прежняя строка.
    pub(super) fn code_fonts_found(
        &mut self,
        version: u32,
        answer: Answer<Vec<CodeFontInfo>>,
        cx: &mut Cx<Self>,
    ) {
        if self.code_fonts.asked_version != Some(version) {
            return;
        }
        let selected_family = self.selected_font(cx);
        match answer {
            Answer::Fresh(fonts) | Answer::Cached(fonts) => self.code_fonts.found = fonts,
            // Непрочитанные шрифты ищутся снова, когда раздел откроют в следующий раз.
            Answer::Failed => self.code_fonts.asked_version = None,
        }
        if let Some(family) = selected_family {
            self.select_font(&family, cx);
        }
    }

    /// Шрифты, в имени которых есть набранное.
    pub(super) fn found_fonts(&self, screen: &OpenScreen, settings: &Settings) -> Vec<FontOption> {
        let Some(font_list) = &screen.font_list else {
            return Vec::new();
        };
        let query = font_list.query.text().trim().to_lowercase();
        let options = self.code_fonts.found.iter().map(|font| FontOption {
            family: font.family.clone(),
            label: font_label(&font.family),
            supports_ligatures: font.supports_ligatures,
            is_chosen: font.family == settings.code_font,
        });

        options
            .filter(|font| font.label.to_lowercase().contains(&query))
            .collect()
    }

    /// Имя выбранного клавишами шрифта в раскрытом списке.
    fn selected_font(&self, cx: &Cx<Self>) -> Option<String> {
        let inputs = self.screen_inputs(&cx.views())?;
        let screen = self.screen.get(&())?;
        let selected = screen.font_list.as_ref()?.list.selected();
        let fonts = self.found_fonts(screen, &inputs.settings);

        Some(fonts.get(selected)?.family.clone())
    }

    /// Раскрывает список, в котором выбран действующий шрифт.
    pub(super) fn open_font_list(&mut self, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        self.find_code_fonts(cx);
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            screen.font_list = Some(FontList {
                query: Field::new(""),
                list: List::default(),
            });
        }
        self.select_font(&inputs.settings.code_font, cx);
        self.sync_field(cx);
    }

    pub(super) fn close_font_list(&mut self, cx: &mut Cx<Self>) {
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            screen.font_list = None;
            screen.pressed_field = None;
        }
        self.sync_field(cx);
    }

    /// Строки списка: сколько их и сколько видно.
    fn font_rows(&self, cx: &Cx<Self>) -> Option<Rows<'static>> {
        let inputs = self.screen_inputs(&cx.views())?;
        let screen = self.screen.get(&())?;
        let rows = self.shown_rows(screen, &inputs);
        let fonts = self.found_fonts(screen, &inputs.settings);
        let mut settings_view =
            self.settings_view(screen, (&inputs, cx.now), Body::Rows(&rows), None);
        settings_view.font_list = list_view(screen, &rows, &fonts, cx.now);
        let painter = Painter {
            out: &mut DrawList::default(),
            style: inputs.style,
            fonts: inputs.views.fonts(),
        };

        Some(Rows::Even {
            count: fonts.len(),
            page: self
                .layout(&inputs.views)
                .font_page(&painter, &settings_view),
        })
    }

    /// Выбирает в списке шрифт `family`, а если его там нет - первый.
    fn select_font(&mut self, family: &str, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        let fonts = self.found_fonts(screen, &inputs.settings);
        let index = fonts.iter().position(|font| font.family == family);
        self.select_font_row(index.unwrap_or(0), cx);
    }

    fn select_font_row(&mut self, row: usize, cx: &mut Cx<Self>) {
        let (Some(rows), now) = (self.font_rows(cx), cx.now) else {
            return;
        };
        if let Some(screen) = self.screen.get_mut(&(), cx)
            && let Some(font_list) = &mut screen.font_list
        {
            font_list.list.select(row, rows, now);
        }
    }

    /// Набрано другое: выбран первый из найденных.
    pub(super) fn font_query_changed(&mut self, cx: &mut Cx<Self>) {
        if let Some(screen) = self.screen.get_mut(&(), cx)
            && let Some(font_list) = &mut screen.font_list
        {
            font_list.list = List::default();
        }
    }

    /// Выполняет действие в раскрытом списке: стрелки выбирают шрифт, Enter делает его шрифтом
    /// кода, Esc и Tab закрывают список, остальное - правка набранного.
    pub(super) fn font_list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(rows) = self.font_rows(cx) else {
            return;
        };
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        let Some(font_list) = &mut screen.font_list else {
            return;
        };
        if let Some(row) = font_list.list.step(action, rows, false, |_| false) {
            return self.select_font_row(row, cx);
        }
        match action {
            KeyAction::ListAccept => {
                if let Some(family) = self.selected_font(cx) {
                    self.choose_font(family, cx);
                }
            }
            KeyAction::CommonCancel | KeyAction::FocusNext | KeyAction::FocusPrev => {
                self.close_font_list(cx);
            }
            action => {
                let on_paste =
                    |clipboard| SettingsScreenMsg::Pasted(PasteField::FontSearch, clipboard);
                let outcome = font_list.query.act_with_clipboard(action, on_paste, cx);
                if outcome == FieldOutcome::Edited {
                    self.font_query_changed(cx);
                }
            }
        }
    }

    /// Записывает шрифт `family` в настройки и закрывает список.
    fn choose_font(&mut self, family: String, cx: &mut Cx<Self>) {
        self.close_font_list(cx);
        let current_settings = cx.read::<CurrentSettings>(&());
        if current_settings.is_none_or(|current| current.settings.code_font != family) {
            let value = ("code_font".into(), Some(family));
            cx.send(ConfigMsg::Store(vec![value]));
        }
    }

    /// Обрабатывает щелчок, пока список раскрыт. Щелчок мимо него только закрывает его.
    pub(super) fn click_with_font_list(
        &mut self,
        (spot, point, clicks): (Option<SettingsSpot>, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            Some(SettingsSpot::Spot(SettingsPart::Font(row))) => {
                let Some(inputs) = self.screen_inputs(&cx.views()) else {
                    return;
                };
                let fonts = (self.screen.get(&()))
                    .map_or_else(Vec::new, |it| self.found_fonts(it, &inputs.settings));
                if let Some(font) = fonts.into_iter().nth(row) {
                    self.choose_font(font.family, cx);
                }
            }
            Some(SettingsSpot::Spot(SettingsPart::FontList)) => {}
            Some(SettingsSpot::Field(index)) => self.press_field((index, point, clicks), cx),
            _ => self.close_font_list(cx),
        }
    }

    pub(super) fn scroll_font_list(
        &mut self,
        wheel: (winit::event::MouseScrollDelta, winit::event::TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let (Some(rows), now) = (self.font_rows(cx), cx.now) else {
            return;
        };
        let line_height = cx.style().line() as f64;
        if let Some(screen) = self.screen.get_mut(&(), cx)
            && let Some(font_list) = &mut screen.font_list
        {
            font_list.list.wheel(wheel, line_height, rows, now);
        }
    }
}
