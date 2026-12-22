//! Строки разделов и экран: рисунок, попадание, колонка раздела.

use super::*;

impl SettingsScreen {
    /// Строки раздела `section` с чужим `around` (у "Окружения" - строки `Requirements`).
    pub(super) fn rows(
        &self,
        section: usize,
        inputs: &ScreenInputs,
        around: &RowInputs,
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

        rows::rows(section, &inputs.settings, (cards, &self.report), around)
    }

    /// Строки раздела, какими их видит пользователь: подписи клавиш, серверы, набранное.
    pub(super) fn shown_rows(
        &self,
        open: &OpenScreen,
        inputs: &ScreenInputs,
    ) -> Vec<SettingRow<RowAction>> {
        let label = |act: KeyAction| inputs.style.keys.get(act).to_owned();
        let served = |module: usize| inputs.views.read::<LanguageServer>(&module).cloned();
        let typed = open.gitlab.as_ref().map(Field::text);
        let around = RowInputs {
            keys: &label,
            served: &served,
            typed_gitlab: typed,
        };

        self.rows(open.section, inputs, &around)
    }

    /// Карточки стилей - под тему действующих настроек.
    pub(super) fn update_cards(&mut self, now: &Settings) {
        if (self.cards.as_ref()).is_none_or(|(theme, _)| *theme != now.theme_name) {
            let cards = style_cards(Theme::named(&now.theme_name).unwrap_or(now.theme));
            self.cards = Some((now.theme_name.clone(), cards));
        }
    }

    /// Экран для рисунка и попадания.
    pub(super) fn form<'a, R>(
        &self,
        open: &OpenScreen,
        (inputs, now): (&'a ScreenInputs, Instant),
        body: Body<'a, R>,
        editing: Option<InputView<'a>>,
    ) -> SettingsView<'a, R> {
        SettingsView {
            sections: &SECTIONS,
            section: open.section,
            body,
            pinned: 0,
            selected: open.row,
            scroll: open.list_scroll.drawn_top(now) as f32,
            file: &inputs.file,
            editing,
            shift: self.dialog_offset,
        }
    }

    /// Нарисованный экран: что под точкой `at`.
    pub(super) fn spot_at(
        &self,
        open: &OpenScreen,
        (inputs, now): (&ScreenInputs, Instant),
        at: Point,
    ) -> Option<SettingsSpot> {
        let fonts = inputs.views.fonts();
        let place = SettingsLayout::new(inputs.style, window(&inputs.views), self.dialog_offset);
        let mut out = DrawList::default();
        let painter = Painter {
            out: &mut out,
            style: inputs.style,
            fonts,
        };
        let at = (at.x, at.y);
        match open.section {
            KEYS => {
                let view = keys::view(open, inputs);
                let form = self.form(open, (inputs, now), Body::<()>::Keys(&view), None);

                place.under(&painter, &form, at)
            }
            _ => {
                let rows = self.shown_rows(open, inputs);
                let form = self.form(open, (inputs, now), Body::Rows(&rows), None);

                place.under(&painter, &form, at)
            }
        }
    }

    /// Поле строки `index` или поиска вкладки в точках окна.
    pub(super) fn field_layout(
        &self,
        open: &OpenScreen,
        inputs: &ScreenInputs,
        index: usize,
        now: Instant,
    ) -> Option<FieldLayout> {
        let fonts = inputs.views.fonts();
        let place = SettingsLayout::new(inputs.style, window(&inputs.views), self.dialog_offset);
        let mut out = DrawList::default();
        let painter = Painter {
            out: &mut out,
            style: inputs.style,
            fonts,
        };
        match open.section {
            KEYS => {
                let view = keys::view(open, inputs);
                let form = self.form(open, (inputs, now), Body::<()>::Keys(&view), None);

                place.field(&painter, &form, index)
            }
            _ => {
                let rows = self.shown_rows(open, inputs);
                let form = self.form(open, (inputs, now), Body::Rows(&rows), None);

                place.field(&painter, &form, index)
            }
        }
    }

    /// Колонка раздела: высота, видимая часть, места строк.
    pub(super) fn extent(
        &self,
        open: &OpenScreen,
        inputs: &ScreenInputs,
    ) -> (f64, f64, Vec<(f64, f64)>) {
        let (area, ui) = (
            pepe_ui::draw::parts::settings_area(
                {
                    let room = window(&inputs.views);
                    (room.width, room.height)
                },
                inputs.style.scale.ui,
            ),
            inputs.style.scale.ui,
        );
        if open.section == KEYS {
            let view = keys::view(open, inputs);
            let (total, visible) = pepe_ui::draw::parts::keys_extent(ui, &view, area);
            let spans = (0..view.lines.len())
                .map(|line| pepe_ui::draw::parts::keys_span(ui, &view, line).unwrap_or_default())
                .map(|(from, to)| (f64::from(from), f64::from(to)))
                .collect();

            return (f64::from(total), f64::from(visible), spans);
        }
        let rows = self.rows(open.section, inputs, &EMPTY_INPUTS);
        let (total, visible) = pepe_ui::draw::parts::form_extent(ui, (&rows, 0), area);
        let spans = (0..rows.len())
            .map(|row| {
                pepe_ui::draw::parts::form_span(ui, (&rows, 0, row), area).unwrap_or_default()
            })
            .map(|(from, to)| (f64::from(from), f64::from(to)))
            .collect();

        (f64::from(total), f64::from(visible), spans)
    }

    /// Строка `row` раздела видна.
    pub(super) fn reveal(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let (total, view, spans) = self.extent(open, &inputs);
        let now = cx.now;
        if let Some(open) = self.open.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &spans,
                page: 1,
                view,
                max_top: (total - view).max(0.0),
            };
            if row < spans.len() {
                open.list_scroll.show(row, rows, now);
            }
        }
    }

    /// Строк 32 в видимой части колонки: страница PgUp и PgDn.
    pub(super) fn page(&self, inputs: &ScreenInputs) -> usize {
        let room = window(&inputs.views);
        let ui = inputs.style.scale.ui;
        let area = pepe_ui::draw::parts::settings_area((room.width, room.height), ui);
        let (_, view) = pepe_ui::draw::parts::form_extent::<()>(ui, (&[], 0), area);

        (view / (pepe_ui::draw::parts::SETTING_ROW_HEIGHT * ui)).max(1.0) as usize
    }
}
