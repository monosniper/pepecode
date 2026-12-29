//! Собирает строки разделов для показа, определяет место экрана под указателем и прокручивает
//! колонку раздела.

use pepe_ui::{
    draw::parts::{
        ConnectionsView, about_extent, about_span, connections_extent, connections_span,
        form_extent, keys_extent,
    },
    text::t,
};

use crate::widget::with_measuring_pen;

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
        if section == ABOUT {
            return about::rows(inputs);
        }
        if section == CONNECTIONS {
            return connections::rows(&self.gitlab_state(inputs));
        }

        let expanded_format = self
            .screen
            .get(&())
            .and_then(|screen| screen.expanded_format);

        let mut rows = rows::rows(
            (section, expanded_format),
            (&inputs.settings, inputs.views.fonts().code_font_status()),
            self.cards.as_ref(),
            row_inputs,
        );
        if section == LANGUAGES {
            rows.extend(self.rule_rows(inputs));
        }

        rows
    }

    /// Даёт `show` описание экрана с разделом из строк: с полем, которое правят, и раскрытым списком.
    pub(super) fn with_rows_view<R>(
        &self,
        screen: &OpenScreen,
        (inputs, now): (&ScreenInputs, Instant),
        show: impl FnOnce(&Painter, &SettingsView<RowAction>) -> R,
    ) -> R {
        let rows = self.shown_rows(screen, inputs);
        let gitlab_input = screen.gitlab.as_ref().map(Field::input);
        let edited_input = gitlab_input.or_else(|| screen.rules.pattern_input());
        let fonts = self.found_fonts(screen, &inputs.settings);
        let languages = rules::found_languages(screen, inputs);
        let mut settings_view =
            self.settings_view(screen, (inputs, now), Body::Rows(&rows), edited_input);
        settings_view.font_list = fonts::list_view(screen, &rows, fonts.as_deref(), now);
        settings_view.languages = rules::list_view(screen, &rows, languages.as_ref(), now);

        with_measuring_pen(inputs.style, inputs.views.fonts(), |painter| {
            show(painter, &settings_view)
        })
    }

    /// Высота точки `point` от верха колонки раздела вместе с прокрученным.
    pub(super) fn column_y(
        &self,
        screen: &OpenScreen,
        (inputs, now): (&ScreenInputs, Instant),
        point: Point,
    ) -> f64 {
        let rect = self.screen_rect(&inputs.views);
        let (_, visible_height, _) = self.column_extent(screen, inputs);
        let body_top = (rect.top + rect.height) as f64 - visible_height;

        point.y - body_top + screen.list_scroll.drawn_top(now)
    }

    /// Подсказка у кнопки удаления правила в строке `row`.
    pub(super) fn delete_tooltip(
        &self,
        screen: &OpenScreen,
        (inputs, now): (&ScreenInputs, Instant),
        row: usize,
    ) -> Option<TooltipContent> {
        let rect = self.with_rows_view(screen, (inputs, now), |painter, view| {
            (self.layout(&inputs.views)).rule_part(painter, view, (row, RowPart::Delete))
        })?;

        Some(TooltipContent {
            text: TooltipText::Button {
                name: t(UiText::DeleteRule),
                action: None,
            },
            anchor: Rect::new(
                rect.left.into(),
                rect.top.into(),
                rect.width.into(),
                rect.height as f64,
            ),
        })
    }

    /// Что известно о подключении к GitLab узла из настроек или из адреса удалённого проекта.
    pub(super) fn gitlab_state<'a>(&'a self, inputs: &'a ScreenInputs) -> GitlabState<'a> {
        let stored_host = Some(inputs.settings.gitlab.as_str()).filter(|host| !host.is_empty());
        let host = stored_host.or_else(|| self.remote_host(inputs.views.read::<Project>(&())));

        let requirements = inputs.views.read::<Environment>(&());
        let lacking_program = (requirements
            .and_then(Option::as_deref)
            .into_iter()
            .flatten())
        .find(|it| Some(it.name.as_str()) == secrets::PROGRAM && it.path.is_none());
        let error = self.token_error.as_ref();

        GitlabState {
            host,
            is_stored: stored_host.is_some(),
            check: (self.gitlab_status.as_ref())
                .filter(|(checked_host, _)| Some(checked_host.as_str()) == host)
                .map(|(_, check)| check),
            unsaved_token: (self.unsaved_token.as_ref())
                .filter(|token| Some(token.host.as_str()) == host)
                .map(|token| &*token.typed_text),
            notice: connections::token_notice(
                self.keyring_install.as_ref(),
                lacking_program,
                error,
            ),
        }
    }

    pub(super) fn connections_view(&self, inputs: &ScreenInputs) -> ConnectionsView {
        connections::view(&self.gitlab_state(inputs), self.github_status.as_ref())
    }

    /// Строки открытого раздела с подписями клавиш, состоянием серверов и набранным текстом.
    pub(super) fn shown_rows(
        &self,
        screen: &OpenScreen,
        inputs: &ScreenInputs,
    ) -> Vec<SettingRow<RowAction>> {
        let key_label = |action: KeyAction| inputs.style.keys.get(action).to_owned();
        let language_server = |module: usize| inputs.views.read::<LanguageServer>(&module).cloned();
        let row_inputs = RowInputs {
            key_label: &key_label,
            language_server: &language_server,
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
        // Прокрутка запомнена для прежней высоты и ширины: ниже конца колонка не уходит.
        let (ui, rect) = (inputs.style.scale.ui, self.screen_rect(&inputs.views));
        let (total_height, visible_height) = match &body {
            Body::Keys(view) => keys_extent(ui, view, rect),
            Body::About(view) => about_extent(ui, view.rows.len(), rect),
            Body::Connections(view) => connections_extent(ui, view, rect),
            Body::Rows(rows) => form_extent(ui, rows, rect),
        };
        let max_scroll = (total_height - visible_height).max(0.0);

        SettingsView {
            sections: &SECTIONS,
            section: screen.section,
            body,
            selected: screen.row,
            focus_visible: screen.focus_visible,
            scroll: (screen.list_scroll.drawn_top(now) as f32).min(max_scroll),
            file: &inputs.file,
            editing: edited_input,
            font_list: None,
            languages: None,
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
        let layout = self.layout(&inputs.views);
        let mut out = DrawList::default();
        let painter = Painter {
            out: &mut out,
            style: inputs.style,
            fonts,
        };
        let point = (point.x, point.y);
        match screen.section {
            KEYS => {
                let body = Body::<()>::Keys(shown_keys(&inputs.views)?);
                let settings_view = self.settings_view(screen, (inputs, now), body, None);

                layout.under(&painter, &settings_view, point)
            }
            ABOUT => {
                let view = about::view(inputs);
                let body = Body::<()>::About(&view);
                let settings_view = self.settings_view(screen, (inputs, now), body, None);

                layout.under(&painter, &settings_view, point)
            }
            CONNECTIONS => {
                let view = self.connections_view(inputs);
                let body = Body::<()>::Connections(&view);
                let settings_view = self.settings_view(screen, (inputs, now), body, None);

                layout.under(&painter, &settings_view, point)
            }
            _ => self.with_rows_view(screen, (inputs, now), |painter, settings_view| {
                layout.under(painter, settings_view, point)
            }),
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
        let layout = self.layout(&inputs.views);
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
            CONNECTIONS => {
                let view = self.connections_view(inputs);
                let body = Body::<()>::Connections(&view);
                let settings_view = self.settings_view(screen, (inputs, now), body, None);

                layout.field(&painter, &settings_view, index)
            }
            _ => self.with_rows_view(screen, (inputs, now), |painter, settings_view| {
                layout.field(painter, settings_view, index)
            }),
        }
    }

    /// Полная высота колонки раздела, высота её видимой части, верх и низ каждой строки.
    pub(super) fn column_extent(
        &self,
        screen: &OpenScreen,
        inputs: &ScreenInputs,
    ) -> (f64, f64, Vec<(f64, f64)>) {
        let (area, ui) = (self.screen_rect(&inputs.views), inputs.style.scale.ui);
        if screen.section == KEYS {
            let view = keys::view(screen, inputs);
            let (total_height, visible_height) = keys_extent(ui, &view, area);
            let row_edges = pepe_ui::draw::parts::keys_spans(ui, &view)
                .map(|(top, bottom)| (f64::from(top), f64::from(bottom)))
                .collect();

            return (
                f64::from(total_height),
                f64::from(visible_height),
                row_edges,
            );
        }
        if screen.section == CONNECTIONS {
            let view = self.connections_view(inputs);
            let (total_height, visible_height) = connections_extent(ui, &view, area);
            let row_edges = (0..pepe_ui::draw::parts::ConnectionPart::ALL.len())
                .map(|part| connections_span(ui, &view, part))
                .map(|(top, bottom)| (f64::from(top), f64::from(bottom)))
                .collect();

            return (
                f64::from(total_height),
                f64::from(visible_height),
                row_edges,
            );
        }
        let rows = self.rows(screen.section, inputs, &EMPTY_INPUTS);
        if screen.section == ABOUT {
            // Первая строка - обновление, остальные стоят под ней.
            let (total_height, visible_height) = about_extent(ui, rows.len() - 1, area);
            let row_edges = (0..rows.len())
                .map(|row| about_span(ui, row))
                .map(|(top, bottom)| (f64::from(top), f64::from(bottom)))
                .collect();

            return (
                f64::from(total_height),
                f64::from(visible_height),
                row_edges,
            );
        }
        let (total_height, visible_height) = form_extent(ui, &rows, area);
        let row_edges = pepe_ui::draw::parts::form_spans(ui, &rows, area)
            .map(|(top, bottom)| (f64::from(top), f64::from(bottom)))
            .collect();

        (
            f64::from(total_height),
            f64::from(visible_height),
            row_edges,
        )
    }

    /// Раскрывает форматирование модуля языка `module`, а раскрытое сворачивает. Строка модуля
    /// становится выбранной.
    pub(super) fn toggle_format(&mut self, module: usize, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        let is_expanded = screen.expanded_format == Some(module);
        screen.expanded_format = (!is_expanded).then_some(module);
        let rows = self.rows(LANGUAGES, &inputs, &EMPTY_INPUTS);
        let of_module = |row: &SettingRow<RowAction>| row.action == RowAction::Format(module);
        let Some(row) = rows.iter().position(of_module) else {
            return;
        };
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            screen.row = row;
        }
        // Раскрытое видно целиком: сначала его низ, потом сама строка.
        let last = (rows.iter())
            .rposition(|row| row.action == RowAction::FormatOnSave(module))
            .unwrap_or(row);
        self.reveal(last, cx);
        self.reveal(row, cx);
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
        let (area, ui) = (self.screen_rect(&inputs.views), inputs.style.scale.ui);
        let (_, visible_height) = form_extent::<()>(ui, &[], area);

        (visible_height / (pepe_ui::draw::parts::SETTING_ROW_HEIGHT * ui)).max(1.0) as usize
    }
}
