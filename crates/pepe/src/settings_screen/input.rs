//! Обрабатывает клавиши, щелчки, перетаскивание и колесо мыши на экране настроек.

use super::*;

impl SettingsScreen {
    /// Выполняет действие вне поля: Esc закрывает экран, Tab переключает разделы, стрелки и
    /// страницы выбирают строку, влево, вправо, Enter и пробел меняют значение или нажимают строку.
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
                KeyAction::ChoicePrev => self.apply_row((section, row), (-1, None), cx),
                KeyAction::ChoiceNext => self.apply_row((section, row), (1, None), cx),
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
            RowEffect::EditGitlab(text) => {
                if let Some(screen) = self.screen.get_mut(&(), cx) {
                    screen.gitlab = Some(Field::new(text));
                }
                self.sync_field(cx);
            }
            RowEffect::Connectors => self.check_connections(cx),
            RowEffect::CheckCode(Some(path)) => {
                self.close(cx);
                cx.send(ConfigMsg::OpenCheck(path));
            }
            RowEffect::AddCheck => {
                cx.send(ConfigMsg::AddCheck);
                self.close(cx);
            }
            RowEffect::Nothing => {}
        }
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
        let is_edited_field =
            matches!(spot, Some(SettingsSpot::Field(_))) && screen.gitlab.is_some();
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
                let change = match part {
                    Some(RowPart::Less) => (-1, None),
                    Some(RowPart::More) | None => (1, None),
                    Some(RowPart::Pick(card)) => (1, Some(card)),
                };
                self.apply_row((section, row), change, cx);
            }
            Some(SettingsSpot::Field(index)) => self.press_field((index, point, clicks), cx),
            Some(SettingsSpot::Spot(SettingsPart::Close | SettingsPart::Outside)) => self.close(cx),
            Some(SettingsSpot::Spot(SettingsPart::File)) => cx.send(ConfigMsg::OpenFile),
            Some(SettingsSpot::Spot(SettingsPart::Head)) => {
                if clicks > 1 {
                    self.dialog_offset.remove(&(), cx);
                    if let Some(screen) = self.screen.get_mut(&(), cx) {
                        screen.last_drag_point = None;
                    }
                } else if let Some(screen) = self.screen.get_mut(&(), cx) {
                    screen.last_drag_point = Some(point);
                    cx.capture_pointer(PointerCapture::MoveDialog);
                }
            }
            None => {}
        }
        self.sync_field(cx);
    }

    /// Обрабатывает щелчок в поле. Если это поле GitLab и его ещё не правят, щелчок начинает
    /// правку.
    fn press_field(&mut self, (index, point, clicks): (usize, Point, usize), cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        let (section, is_editing_gitlab) = (screen.section, screen.gitlab.is_some());
        if section != KEYS && !is_editing_gitlab {
            if let Some(screen) = self.screen.get_mut(&(), cx) {
                screen.row = index;
            }
            return self.apply_row((section, index), (1, None), cx);
        }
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
            let field = match screen.gitlab.as_mut() {
                Some(field) => field,
                None => screen.keys.field_mut(),
            };
            field.press(
                (point.x, field_layout),
                (clicks, extends_selection),
                fonts_and_scale,
            );
            screen.pressed_field = Some(field_layout);
            cx.capture_pointer(PointerCapture::FieldSelection);
        }
    }

    /// Перетаскивание меняет выделение в поле, а за шапку двигает экран в пределах окна.
    pub(super) fn drag(&mut self, point: Point, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let window = window_rect(&inputs.views);
        let fonts_and_scale = (inputs.views.fonts(), inputs.style.scale);
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        if let Some(field_layout) = screen.pressed_field {
            let field = match screen.gitlab.as_mut() {
                Some(field) => field,
                None => screen.keys.field_mut(),
            };
            return field.drag_selection((point.x, field_layout), fonts_and_scale);
        }
        let Some(last_point) = screen.last_drag_point.replace(point) else {
            return;
        };
        let offset = self.offset();
        let new_offset = (
            offset.0 + (point.x - last_point.x) as f32,
            offset.1 + (point.y - last_point.y) as f32,
        );
        let dialog_offset =
            DialogOffset(SettingsLayout::new(inputs.style, window, new_offset).shift);
        self.dialog_offset.insert((), dialog_offset, cx);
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
        let (total_height, visible_height, row_edges) = self.column_extent(screen, &inputs);
        let line_height = f64::from(pepe_ui::draw::line_height(inputs.style.scale.ui) as u32);
        let now = cx.now;
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &row_edges,
                page: 1,
                view: visible_height,
                max_top: (total_height - visible_height).max(0.0),
            };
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
