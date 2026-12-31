//! Обрабатывает клавиши, щелчки, перетаскивание и колесо мыши на экране настроек.

use super::*;

impl SettingsScreen {
    /// Выполняет действие вне поля: Esc закрывает экран, Tab переключает разделы, стрелки и
    /// страницы выбирают строку, влево и вправо меняют значение, Enter и пробел - ещё и нажимают
    /// кнопку.
    pub(super) fn screen_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some((section, row)) = self
            .screen
            .get(&())
            .map(|screen| (screen.section, screen.row))
        else {
            return;
        };
        match action {
            KeyAction::CommonCancel => return self.close(cx),
            // Переключение вкладок закрывает экран и передаётся редактору.
            KeyAction::TabsNext | KeyAction::TabsPrev => {
                self.close(cx);
                return cx.act(
                    crate::exec::input::Action::Key(action),
                    HitSpot::Keyboard,
                    crate::exec::view::EDITOR,
                );
            }
            KeyAction::FocusNext | KeyAction::FocusPrev => {
                let step = match action {
                    KeyAction::FocusPrev => SECTIONS.len() - 1,
                    _ => 1,
                };
                return self.show((section + step) % SECTIONS.len(), cx);
            }
            _ => {}
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let rows = self.rows(section, &inputs, &EMPTY_INPUTS);
        let list_size = (rows.len(), self.page_rows(&inputs));
        let is_skipped = |index: usize| rows[index].action == RowAction::Nothing;
        match pepe_lib::editor::list::next_selected(Some(action), row, list_size, true, is_skipped)
        {
            Some(row) => {
                if let Some(screen) = self.screen.get_mut(&(), cx) {
                    screen.row = row;
                }
                self.reveal(row, cx);
            }
            None if section == KEYS => {}
            None => match action {
                KeyAction::ChoicePrev | KeyAction::ChoiceNext if !rows[row].action.has_value() => {}
                KeyAction::ChoicePrev => self.apply_row((section, row), (-1, None), cx),
                KeyAction::ChoiceNext | KeyAction::ButtonPress => {
                    self.apply_row((section, row), (1, None), cx)
                }
                _ => {}
            },
        }
    }

    /// Меняет значение строки `row` раздела `section` на `step` шагов (или на карточку `card`) либо
    /// выполняет её действие. Строки "Окружения" передаёт `Requirements`.
    fn apply_row(
        &mut self,
        (section, row): (usize, usize),
        (step, card): (isize, Option<usize>),
        cx: &mut Cx<Self>,
    ) {
        if section == ENVIRONMENT {
            return cx.send(RequirementsMsg::Row(row));
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let rows = self.rows(section, &inputs, &EMPTY_INPUTS);
        let Some(action) = rows.get(row).map(|it| it.action) else {
            return;
        };
        match row_effect(action, step, card, &inputs.settings) {
            RowEffect::Store(key, value) => cx.send(ConfigMsg::Store(vec![(key, Some(value))])),
            RowEffect::OpenSettings | RowEffect::CheckCode(None) => cx.send(ConfigMsg::OpenFile),
            RowEffect::ChooseCodeFont => self.open_font_list(cx),
            RowEffect::ToggleFormat(module) => self.toggle_format(module, cx),
            RowEffect::EditGitlab => {
                let text = self.gitlab_host(cx).unwrap_or_default();
                if let Some(screen) = self.screen.get_mut(&(), cx) {
                    (screen.gitlab, screen.token_host) = (Some(Field::new(text)), None);
                }
                self.sync_field(cx);
            }
            RowEffect::EditToken => {
                let Some(host) = self.gitlab_host(cx) else {
                    return;
                };
                let typed_text = (self.unsaved_token.as_ref())
                    .filter(|token| token.host == host)
                    .map(|token| token.typed_text.clone())
                    .unwrap_or_default();
                if let Some(screen) = self.screen.get_mut(&(), cx) {
                    (screen.gitlab, screen.token_host) = (Some(Field::new(typed_text)), Some(host));
                }
                self.sync_field(cx);
            }
            RowEffect::Disconnect => self.disconnect(cx),
            RowEffect::CheckGitlab => self.check_gitlab(cx),
            RowEffect::CheckGithub => self.check_github(cx),
            RowEffect::InstallKeyring => self.install_keyring(cx),
            RowEffect::CreateToken => {
                let address = format!(
                    "https://{}/-/user_settings/personal_access_tokens?name=PepeCode&scopes=read_api",
                    self.gitlab_host(cx).unwrap_or_default()
                );
                let query =
                    Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
                cx.query(query, SettingsScreenMsg::LinkOpened);
            }
            RowEffect::CheckCode(Some(path)) => {
                self.close(cx);
                cx.send(ConfigMsg::OpenCheck(path));
            }
            RowEffect::AddCheck => {
                cx.send(ConfigMsg::AddCheck);
                self.close(cx);
            }
            RowEffect::Update => {
                let status = cx.read::<UpdateStatus>(&());
                if let Some(msg) = status.and_then(about::update_msg) {
                    cx.send(msg);
                }
            }
            RowEffect::Changelog => self.open_page(UpdatesMsg::OpenChangelog, cx),
            RowEffect::SourceCode => {
                let query = Query::new(WorkQueue::Programs, |system| {
                    system.open_url(about::SOURCE_URL)
                });
                cx.query(query, SettingsScreenMsg::LinkOpened);
            }
            RowEffect::SwitchRules(scope) => self.switch_rules(scope, cx),
            RowEffect::EditRule(id) => self.edit_pattern(id, cx),
            RowEffect::AddRule => self.add_rule(cx),
            RowEffect::OpenRulesFile => cx.send(match self.shows_project_rules(cx) {
                true => ConfigMsg::OpenProjectFile,
                false => ConfigMsg::OpenFile,
            }),
            RowEffect::Nothing => {}
        }
    }

    /// Действие строки `row` раздела "Языки".
    fn language_action_at(&self, row: usize, cx: &Cx<Self>) -> Option<RowAction> {
        let inputs = self.screen_inputs(&cx.views())?;
        let rows = self.rows(LANGUAGES, &inputs, &EMPTY_INPUTS);

        rows.get(row).map(|row| row.action)
    }

    /// Щелчок в разделе "Языки" кончает правку шаблона, если он не в том же поле. Строки от этого
    /// сдвигаются, поэтому возвращает место, где теперь то, по чему щёлкнули.
    fn leave_pattern(
        &mut self,
        spot: Option<SettingsSpot>,
        cx: &mut Cx<Self>,
    ) -> Option<SettingsSpot> {
        let row = match spot {
            Some(SettingsSpot::Field(row) | SettingsSpot::Spot(SettingsPart::Row(row, _))) => row,
            _ => {
                self.submit_pattern(cx);
                self.drop_empty_rule(cx);

                return spot;
            }
        };
        let action = self.language_action_at(row, cx);
        let active_row = (self.screen.get(&()))
            .filter(|screen| screen.rules.is_pattern_edited())
            .map(|screen| screen.row);
        match spot {
            Some(SettingsSpot::Field(_)) if active_row == Some(row) => return spot,
            // Стираемое правило не записывают.
            Some(SettingsSpot::Spot(SettingsPart::Row(_, Some(RowPart::Delete))))
                if active_row == Some(row) =>
            {
                return spot;
            }
            _ => self.submit_pattern(cx),
        }
        if action != Some(RowAction::Rule(None)) {
            self.drop_empty_rule(cx);
        }
        let inputs = self.screen_inputs(&cx.views())?;
        let rows = self.rows(LANGUAGES, &inputs, &EMPTY_INPUTS);
        let row = rows.iter().position(|row| Some(row.action) == action)?;

        spot.map(|spot| match spot {
            SettingsSpot::Spot(SettingsPart::Row(_, part)) => {
                SettingsSpot::Spot(SettingsPart::Row(row, part))
            }
            _ => SettingsSpot::Field(row),
        })
    }

    /// Закрывает экран и просит `Updates` показать вкладку со списком изменений.
    fn open_page(&mut self, msg: UpdatesMsg, cx: &mut Cx<Self>) {
        self.close(cx);
        cx.send(msg);
    }

    /// Обрабатывает щелчок по месту `spot`. Щелчок вне поля GitLab записывает набранное в нём, а
    /// щелчок вне мест вкладки "Клавиши" закрывает её окошко записи.
    pub(super) fn click(
        &mut self,
        (spot, point, clicks): (Option<SettingsSpot>, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        let section = screen.section;
        if screen.font_list.is_some() {
            return self.click_with_font_list((spot, point, clicks), cx);
        }
        if screen.rules.is_list_open() {
            return self.click_with_language_list((spot, point, clicks), cx);
        }
        let spot = match section {
            LANGUAGES => self.leave_pattern(spot, cx),
            _ => spot,
        };
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        let is_edited_field = screen.gitlab.is_some()
            && matches!(spot, Some(SettingsSpot::Field(index)) if index == screen.row);
        if !is_edited_field {
            self.submit_gitlab(cx);
        }
        let is_keys_spot = matches!(spot, Some(SettingsSpot::Spot(SettingsPart::Keys(_))));
        if !is_keys_spot && let Some(screen) = self.screen.get_mut(&(), cx) {
            screen.keys.close_popup();
        }
        match spot {
            Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) => self.press_key_spot(spot, cx),
            Some(SettingsSpot::Spot(SettingsPart::Section(section))) => self.show(section, cx),
            Some(SettingsSpot::Spot(SettingsPart::Row(row, part))) => {
                if let Some(screen) = self.screen.get_mut(&(), cx) {
                    screen.row = row;
                }
                if section == LANGUAGES
                    && let Some(part) = part
                    && let Some(RowAction::Rule(id)) = self.language_action_at(row, cx)
                {
                    self.press_rule((id, part), cx);
                    return self.sync_field(cx);
                }
                if part == Some(RowPart::Link) {
                    return self.open_page(UpdatesMsg::OpenNews, cx);
                }
                let change = match part {
                    Some(RowPart::Less) => (-1, None),
                    Some(
                        RowPart::More
                        | RowPart::Link
                        | RowPart::Grip
                        | RowPart::Language
                        | RowPart::Result
                        | RowPart::Delete
                        | RowPart::Blank,
                    )
                    | None => (1, None),
                    Some(RowPart::Pick(card)) => (1, Some(card)),
                };
                self.apply_row((section, row), change, cx);
            }
            Some(SettingsSpot::Field(index)) => self.press_field((index, point, clicks), cx),
            Some(SettingsSpot::Spot(SettingsPart::Close | SettingsPart::Outside)) => self.close(cx),
            Some(SettingsSpot::Spot(SettingsPart::File)) => cx.send(ConfigMsg::OpenFile),
            Some(SettingsSpot::Spot(SettingsPart::Head)) => {
                let window = self.window_mut(cx);
                if let Some(capture) = window.and_then(|it| it.press_header(point, clicks)) {
                    cx.capture_pointer(capture);
                }
            }
            Some(SettingsSpot::Spot(
                SettingsPart::Font(_) | SettingsPart::FontList | SettingsPart::Languages(_),
            ))
            | None => {}
        }
        self.sync_field(cx);
    }

    /// Обрабатывает щелчок в поле. Если это поле GitLab и его ещё не правят, щелчок начинает
    /// правку.
    pub(super) fn press_field(
        &mut self,
        (index, point, clicks): (usize, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        let section = screen.section;
        if screen.focused_field().is_none() {
            if let Some(screen) = self.screen.get_mut(&(), cx) {
                screen.row = index;
            }
            self.apply_row((section, index), (1, None), cx);
            // Поле шаблона стоит на месте: курсор сразу встаёт туда, куда щёлкнули.
            if section != LANGUAGES {
                return;
            }
        }
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        let Some(field_layout) = self.field_layout(screen, &inputs, index, cx.now) else {
            return;
        };
        let fonts_and_scale = (inputs.views.fonts(), inputs.style.scale);
        let extends_selection = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|mods| mods.has(pepe_ui::keys::Mods::SHIFT));
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            if section == KEYS {
                screen.keys.close_popup();
            }
            screen.field_mut().press(
                (point.x, field_layout),
                (clicks, extends_selection),
                fonts_and_scale,
            );
            screen.pressed_field = Some(field_layout);
            cx.capture_pointer(PointerCapture::FieldSelection);
        }
    }

    /// Поле, в котором зажат указатель.
    pub(super) fn pressed_field(&self) -> Option<FieldLayout> {
        self.screen.get(&())?.pressed_field
    }

    /// Перетаскивание меняет выделение в поле, за шапку двигает экран, а за край меняет его размер.
    pub(super) fn drag(&mut self, point: Point, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        if self
            .screen
            .get(&())
            .is_some_and(|it| it.rules.is_dragging())
        {
            return self.drag_rule(point, cx);
        }
        let fonts_and_scale = (inputs.views.fonts(), inputs.style.scale);
        if let Some(field_layout) = self.pressed_field()
            && let Some(screen) = self.screen.get_mut(&(), cx)
        {
            return screen
                .field_mut()
                .drag_selection((point.x, field_layout), fonts_and_scale);
        }
        // Содержимое от места и размера экрана не зависит, поэтому состояние экрана не трогается.
        if self.screen.get(&()).is_some()
            && let Some(window) = self.window.get_mut(&(), cx)
        {
            window.drag(point, &window_bounds(&inputs.views));
        }
    }

    /// Прокручивает колонку раздела колесом мыши.
    pub(super) fn wheel(
        &mut self,
        wheel: (winit::event::MouseScrollDelta, winit::event::TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        if screen.font_list.is_some() {
            return self.scroll_font_list(wheel, cx);
        }
        if screen.rules.is_list_open() {
            return self.scroll_language_list(wheel, cx);
        }
        let (total_height, visible_height, row_edges) = self.column_extent(screen, &inputs);
        let line_height = inputs.style.line() as f64;
        let now = cx.now;
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &row_edges,
                page: 1,
                view: visible_height,
                max_top: (total_height - visible_height).max(0.0),
            };
            // После увеличения экрана запомненное место ниже конца колонки.
            if screen.list_scroll.top() > (total_height - visible_height).max(0.0) {
                screen.list_scroll.scroll_by(0.0, rows, now);
            }
            screen.list_scroll.wheel(wheel, line_height, rows, now);
        }
    }

    /// Зажатые модификаторы для подписи записи сочетания.
    pub(super) fn held_modifiers(views: &ViewReader) -> pepe_ui::keys::Mods {
        views
            .read::<HeldModifiers>(&())
            .copied()
            .unwrap_or(pepe_ui::keys::Mods::NONE)
    }
}
