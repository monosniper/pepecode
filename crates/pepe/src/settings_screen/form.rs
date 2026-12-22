//! Собирает строки разделов для показа, определяет место экрана под указателем и прокручивает
//! колонку раздела.

use super::*;

impl SettingsScreen {
    /// Строки раздела `section`; у "Окружения" их даёт `Requirements`, `row_inputs` - только для
    /// остальных.
    pub(super) fn rows(
        &self,
        section: usize,
        inputs: &ScreenInputs,
        row_inputs: &RowInputs,
    ) -> Vec<SettingRow<RowAction>> {
        if section == ENVIRONMENT {
            let requirements = inputs
                .views
                .read::<Environment>(&())
                .and_then(Option::as_deref);
            let rows = requirement_rows(requirements).into_iter();

            return rows
                .map(|row| SettingRow {
                    label: row.label,
                    caption: row.caption,
                    control: row.control,
                    action: match row.action {
                        RequirementRowAction::Nothing => RowAction::Nothing,
                        _ => RowAction::Requirement,
                    },
                })
                .collect();
        }
        let cards = self.cards.as_ref();

        rows::rows(section, &inputs.settings, (cards, &self.report), row_inputs)
    }

    /// Строки открытого раздела с подписями клавиш, состоянием серверов и набранным текстом.
    pub(super) fn shown_rows(
        &self,
        screen: &OpenScreen,
        inputs: &ScreenInputs,
    ) -> Vec<SettingRow<RowAction>> {
        let key_label = |action: KeyAction| inputs.style.keys.get(action).to_owned();
        let language_server = |module: usize| inputs.views.read::<LanguageServer>(&module).cloned();
        let typed_gitlab = screen.gitlab.as_ref().map(Field::text);
        let row_inputs = RowInputs {
            key_label: &key_label,
            language_server: &language_server,
            typed_gitlab,
        };

        self.rows(screen.section, inputs, &row_inputs)
    }

    /// Пересобирает карточки стилей, если в настройках другая тема.
    pub(super) fn update_cards(&mut self, settings: &Settings) {
        if (self.cards.as_ref()).is_none_or(|(theme, _)| *theme != settings.theme_name) {
            let cards = style_cards(Theme::named(&settings.theme_name).unwrap_or(settings.theme));
            self.cards = Some((settings.theme_name.clone(), cards));
        }
    }

    /// Описание экрана, по которому он рисуется и ищется место под указателем.
    pub(super) fn settings_view<'a, R>(
        &self,
        screen: &OpenScreen,
        (inputs, now): (&'a ScreenInputs, Instant),
        body: Body<'a, R>,
        edited_input: Option<InputView<'a>>,
    ) -> SettingsView<'a, R> {
        SettingsView {
            sections: &SECTIONS,
            section: screen.section,
            body,
            pinned: 0,
            selected: screen.row,
            scroll: screen.list_scroll.drawn_top(now) as f32,
            file: &inputs.file,
            editing: edited_input,
            shift: self.offset(),
        }
    }

    /// Место экрана под точкой `point`.
    pub(super) fn spot_at(
        &self,
        screen: &OpenScreen,
        (inputs, now): (&ScreenInputs, Instant),
        point: Point,
    ) -> Option<SettingsSpot> {
        let fonts = inputs.views.fonts();
        let layout = SettingsLayout::new(inputs.style, window_rect(&inputs.views), self.offset());
        let mut out = DrawList::default();
        let painter = Painter {
            out: &mut out,
            style: inputs.style,
            fonts,
        };
        let point = (point.x, point.y);
        match screen.section {
            KEYS => {
                let view = keys::view(screen, inputs);
                let settings_view =
                    self.settings_view(screen, (inputs, now), Body::<()>::Keys(&view), None);

                layout.under(&painter, &settings_view, point)
            }
            _ => {
                let rows = self.shown_rows(screen, inputs);
                let settings_view =
                    self.settings_view(screen, (inputs, now), Body::Rows(&rows), None);

                layout.under(&painter, &settings_view, point)
            }
        }
    }

    /// Раскладка поля строки `index` или поиска вкладки "Клавиши".
    pub(super) fn field_layout(
        &self,
        screen: &OpenScreen,
        inputs: &ScreenInputs,
        index: usize,
        now: Instant,
    ) -> Option<FieldLayout> {
        let fonts = inputs.views.fonts();
        let layout = SettingsLayout::new(inputs.style, window_rect(&inputs.views), self.offset());
        let mut out = DrawList::default();
        let painter = Painter {
            out: &mut out,
            style: inputs.style,
            fonts,
        };
        match screen.section {
            KEYS => {
                let view = keys::view(screen, inputs);
                let settings_view =
                    self.settings_view(screen, (inputs, now), Body::<()>::Keys(&view), None);

                layout.field(&painter, &settings_view, index)
            }
            _ => {
                let rows = self.shown_rows(screen, inputs);
                let settings_view =
                    self.settings_view(screen, (inputs, now), Body::Rows(&rows), None);

                layout.field(&painter, &settings_view, index)
            }
        }
    }

    /// Полная высота колонки раздела, высота её видимой части, верх и низ каждой строки.
    pub(super) fn column_extent(
        &self,
        screen: &OpenScreen,
        inputs: &ScreenInputs,
    ) -> (f64, f64, Vec<(f64, f64)>) {
        let (area, ui) = (
            pepe_ui::draw::parts::settings_area(
                {
                    let window = window_rect(&inputs.views);
                    (window.width, window.height)
                },
                inputs.style.scale.ui,
            ),
            inputs.style.scale.ui,
        );
        if screen.section == KEYS {
            let view = keys::view(screen, inputs);
            let (total_height, visible_height) = pepe_ui::draw::parts::keys_extent(ui, &view, area);
            let row_edges = (0..view.lines.len())
                .map(|line| pepe_ui::draw::parts::keys_span(ui, &view, line).unwrap_or_default())
                .map(|(top, bottom)| (f64::from(top), f64::from(bottom)))
                .collect();

            return (
                f64::from(total_height),
                f64::from(visible_height),
                row_edges,
            );
        }
        let rows = self.rows(screen.section, inputs, &EMPTY_INPUTS);
        let (total_height, visible_height) =
            pepe_ui::draw::parts::form_extent(ui, (&rows, 0), area);
        let row_edges = (0..rows.len())
            .map(|row| {
                pepe_ui::draw::parts::form_span(ui, (&rows, 0, row), area).unwrap_or_default()
            })
            .map(|(top, bottom)| (f64::from(top), f64::from(bottom)))
            .collect();

        (
            f64::from(total_height),
            f64::from(visible_height),
            row_edges,
        )
    }

    /// Прокручивает колонку к строке `row`.
    pub(super) fn reveal(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        let (total_height, visible_height, row_edges) = self.column_extent(screen, &inputs);
        let now = cx.now;
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &row_edges,
                page: 1,
                view: visible_height,
                max_top: (total_height - visible_height).max(0.0),
            };
            if row < row_edges.len() {
                screen.list_scroll.show(row, rows, now);
            }
        }
    }

    /// На сколько строк PgUp и PgDn сдвигают выбор в разделе.
    pub(super) fn page_rows(&self, inputs: &ScreenInputs) -> usize {
        let window = window_rect(&inputs.views);
        let ui = inputs.style.scale.ui;
        let area = pepe_ui::draw::parts::settings_area((window.width, window.height), ui);
        let (_, visible_height) = pepe_ui::draw::parts::form_extent::<()>(ui, (&[], 0), area);

        (visible_height / (pepe_ui::draw::parts::SETTING_ROW_HEIGHT * ui)).max(1.0) as usize
    }
}
