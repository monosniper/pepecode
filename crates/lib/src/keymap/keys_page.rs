//! Вкладка "Клавиши": поиск действий по имени и по нажатию, сегменты списка, окошко записи
//! сочетания, проверка записанного и значения `key.*` для файла настроек. Неизменяемые действия и
//! жесты мыши не показываются. Вид для отрисовки собирает `keys_page_view`.

use std::sync::LazyLock;

use pepe_ui::{
    keys::{Context, Group, KeyAction, KeyName, Mods, Shortcut},
    text::{Phrase, Wording, shown},
};

use crate::{
    editor::input_field,
    keymap::{self, ActiveBinding, Bindings, changeable},
    search::fuzzy,
};

mod shortcut_check;
pub use shortcut_check::verdict;

/// Сегменты списка: все действия, изменённые, с ошибками в файле настроек.
pub const ALL: usize = 0;
pub const CHANGED: usize = 1;
pub const ERRORS: usize = 2;

/// Что записать в файл настроек: ключ и значение, `None` удаляет строку.
pub type Values = Vec<(String, Option<String>)>;

pub const ESC: Shortcut = Shortcut::new(Mods::NONE, KeyName::Esc);
pub const ENTER: Shortcut = Shortcut::new(Mods::NONE, KeyName::Enter);

/// Данные о раскладке, нужные вкладке: сама раскладка и ошибки в строках `key.*`.
#[derive(Clone, Copy)]
pub struct KeymapInfo<'a> {
    pub keymap: &'a Bindings,
    pub problems: &'a [(KeyAction, Wording)],
}

/// Строка списка: группа или действие. У действия хранятся номера букв имени, совпавших с поиском.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyLine {
    Group(Group),
    Act(KeyAction, Vec<usize>),
}

impl KeyLine {
    pub fn act(&self) -> Option<KeyAction> {
        match self {
            KeyLine::Act(action, _) => Some(*action),
            KeyLine::Group(_) => None,
        }
    }
}

/// Что нажато во время записи сочетания.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RecordedInput {
    Nothing,
    /// Клавиша, у которой не бывает сочетаний: мультимедийная или неопознанная.
    Unknown,
    Shortcut(Shortcut),
}

/// Результат проверки записанного сочетания.
#[derive(Clone, Debug, PartialEq)]
pub enum ShortcutCheck {
    Waiting,
    Unknown,
    AlreadyAssigned,
    /// Назначить нельзя; внутри - причина.
    Forbidden(String),
    /// Сочетание уже у других действий в тех же контекстах.
    Collision(Vec<KeyAction>),
    /// Сочетание есть у действия в объемлющем или вложенном контексте; внутри - пояснение, где что
    /// работает.
    Overlap(String),
    /// Сочетание свободно. Если оно есть в соседнем контексте, внутри - пояснение.
    Free(Option<String>),
}

impl ShortcutCheck {
    /// Делает ли основная кнопка что-нибудь при таком результате: назначает, заменяет или начинает
    /// запись заново.
    pub fn can_confirm(&self) -> bool {
        matches!(
            self,
            ShortcutCheck::Free(_)
                | ShortcutCheck::Overlap(_)
                | ShortcutCheck::Collision(_)
                | ShortcutCheck::Forbidden(_)
        )
    }
}

/// Запись сочетания. `slot` - номер плашки действия (длина списка - новое сочетание), `input` - что
/// нажато, `reset` - окошко открыл сброс действия, чьё сочетание по умолчанию отдано другому.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recording {
    pub slot: usize,
    pub input: RecordedInput,
    pub reset: bool,
}

/// Всплывающее окошко записи у плашки строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordPopupState {
    pub act: KeyAction,
    /// Плашка, у которой открыто окошко; `None` - окошко у "+" строки.
    pub chip: Option<usize>,
    /// Плашка, выбранная клавишами; номер, равный длине списка, означает "+".
    pub focus: usize,
    pub record: Option<Recording>,
}

/// Что вкладке нужно от поля поиска: создать пустое и прочитать набранное.
pub trait SearchInput {
    fn empty() -> Self;
    fn input(&self) -> pepe_ui::draw::InputView<'_>;
}

impl SearchInput for input_field::Field {
    fn empty() -> Self {
        input_field::Field::new(String::new())
    }

    fn input(&self) -> pepe_ui::draw::InputView<'_> {
        input_field::Field::input(self)
    }
}

/// Состояние вкладки "Клавиши"; `F` - поле поиска.
#[derive(Debug)]
pub struct KeysPage<F = input_field::Field> {
    field: F,
    selected: Option<KeyAction>,
    segment: usize,
    /// Поиск по нажатию: `None` - выключен, `Some(None)` - ждёт нажатия.
    by_press: Option<Option<Shortcut>>,
    popup: Option<RecordPopupState>,
}

impl<F: SearchInput> Default for KeysPage<F> {
    fn default() -> Self {
        Self {
            field: F::empty(),
            selected: None,
            segment: ALL,
            by_press: None,
            popup: None,
        }
    }
}

/// Значение для файла настроек, которое назначает действию `action` сочетания `shortcuts`. Если они
/// равны сочетаниям по умолчанию, строка удаляется.
pub fn value(action: KeyAction, shortcuts: &[Shortcut]) -> (String, Option<String>) {
    let is_default = changeable(action).is_some_and(|row| row.shortcuts == shortcuts);

    (
        format!("key.{}", action.id()),
        (!is_default).then(|| keymap::write(shortcuts)),
    )
}

/// Перекрытие, как его отдаёт `Bindings::overlaps`.
type Overlap = (Context, Shortcut, KeyAction, KeyAction);

/// Данные для плашек, которые собираются один раз на весь список: таблица раскладки и перекрытия,
/// которых нет в раскладке по умолчанию.
pub struct ChipData<'a> {
    keymap: &'a Bindings,
    table: Vec<keymap::ActiveBinding>,
    overlaps: Vec<Overlap>,
}

impl<'a> ChipData<'a> {
    pub fn new(keymap: &'a Bindings) -> Self {
        static DEFAULT_OVERLAPS: LazyLock<Vec<Overlap>> =
            LazyLock::new(|| Bindings::default().overlaps());
        let overlaps = (keymap.overlaps().into_iter())
            .filter(|overlap| !DEFAULT_OVERLAPS.contains(overlap))
            .collect();

        Self {
            keymap,
            table: keymap.table(),
            overlaps,
        }
    }

    /// Плашки действия: сочетание и подсказка, если оно перекрыто или занято. У неизменённого
    /// действия показываются все сочетания по умолчанию, а у отданных другому стоит подсказка
    /// "занято".
    pub fn chips(&self, action: KeyAction) -> Vec<(Shortcut, Option<String>)> {
        let active_shortcuts = keymap::shortcuts_in(&self.table, action);
        let shown_shortcuts = match (self.keymap.is_changed(action), changeable(action)) {
            (false, Some(row)) => row.shortcuts.to_vec(),
            _ => active_shortcuts.clone(),
        };
        let contexts = changeable(action).map_or(&[][..], |row| row.contexts);
        let tip = |shortcut: Shortcut| {
            if !active_shortcuts.contains(&shortcut) {
                let taker_binding = (self.table.iter()).find(|binding| {
                    binding.shortcut == shortcut
                        && binding.act != action
                        && contexts.contains(&binding.context)
                });
                return taker_binding.map(|binding| Phrase::TakenBy(binding.act).to_string());
            }
            let (context, _, inner_action, _) = (self.overlaps.iter())
                .find(|overlap| overlap.3 == action && overlap.1 == shortcut)?;
            let note = Phrase::OverlappedBy {
                context: *context,
                act: *inner_action,
            };

            Some(note.to_string())
        };

        shown_shortcuts
            .into_iter()
            .map(|shortcut| (shortcut, tip(shortcut)))
            .collect()
    }
}

impl<F: SearchInput> KeysPage<F> {
    pub fn field(&self) -> &F {
        &self.field
    }

    pub fn field_mut(&mut self) -> &mut F {
        &mut self.field
    }

    pub fn segment(&self) -> usize {
        self.segment
    }

    pub fn popup(&self) -> Option<&RecordPopupState> {
        self.popup.as_ref()
    }

    pub fn by_press(&self) -> Option<Option<Shortcut>> {
        self.by_press
    }

    /// Идёт ли запись сочетания.
    pub fn is_recording(&self) -> bool {
        self.popup.is_some_and(|popup| popup.record.is_some())
    }

    /// Строки списка: действия, которые подходят под поиск, сегмент и поиск по нажатию, и заголовки
    /// их групп.
    pub fn lines(&self, info: KeymapInfo) -> Vec<KeyLine> {
        let search_text = self.field.input().text.trim();
        let query = fuzzy::FuzzyQuery::new(search_text);
        // Таблица раскладки нужна, только когда ищут по подписям сочетаний.
        let table = search_text.contains('+').then(|| info.keymap.table());
        let search_text = search_text.to_lowercase();
        let pressed_actions = self
            .by_press
            .flatten()
            .map(|shortcut| info.keymap.actions_for(shortcut));
        let has_errors = !info.problems.is_empty();
        let mut lines = Vec::new();
        for &action in KeyAction::ALL
            .iter()
            .filter(|action| action.group() != Group::Fixed)
        {
            let is_in_segment = match self.segment {
                CHANGED => info.keymap.is_changed(action),
                ERRORS if has_errors => info
                    .problems
                    .iter()
                    .any(|(failed_action, _)| *failed_action == action),
                _ => true,
            };
            let is_pressed_match = (pressed_actions.as_ref()).is_none_or(|actions| {
                actions
                    .iter()
                    .any(|(pressed_action, _)| *pressed_action == action)
            });
            let name_letters = match search_text.is_empty() {
                true => Some(Vec::new()),
                false => query
                    .find(action.name())
                    .map(|name_match| name_match.letters()),
            };
            let matches_label = || {
                table.as_ref().is_some_and(|table| {
                    (keymap::shortcuts_in(table, action).iter()).any(|shortcut| {
                        let label = shortcut.to_string().to_lowercase();

                        label.starts_with(&search_text)
                    })
                })
            };
            let letters = name_letters.or_else(|| matches_label().then(Vec::new));
            let (true, true, Some(letters)) = (is_in_segment, is_pressed_match, letters) else {
                continue;
            };
            if lines
                .last()
                .and_then(KeyLine::act)
                .is_none_or(|last| last.group() != action.group())
            {
                lines.push(KeyLine::Group(action.group()));
            }
            lines.push(KeyLine::Act(action, letters));
        }

        lines
    }

    /// Номер выбранной строки в `lines`; если ничего не выбрано - первого действия.
    pub fn selected_line(&self, lines: &[KeyLine]) -> Option<usize> {
        let line_of = |action: KeyAction| lines.iter().position(|line| line.act() == Some(action));

        self.selected
            .and_then(line_of)
            .or_else(|| lines.iter().position(|line| line.act().is_some()))
    }

    /// Выбирает строку `line` списка `lines`.
    pub fn pick(&mut self, lines: &[KeyLine], line: usize) {
        if let Some(action) = lines.get(line).and_then(KeyLine::act) {
            self.selected = Some(action);
        }
    }

    /// Поиск изменился: выбирается первое найденное действие.
    pub fn select_first_found(&mut self) {
        self.selected = None;
    }

    pub fn set_segment(&mut self, segment: usize) {
        self.segment = segment;
        self.selected = None;
    }

    /// Включает поиск по нажатию, который ждёт клавишу, или выключает его.
    pub fn toggle_press(&mut self) {
        self.by_press = match self.by_press {
            Some(_) => None,
            None => Some(None),
        };
        self.popup = None;
        self.selected = None;
    }

    /// Ищет по нажатому сочетанию. `None` - нажата клавиша без сочетания, поиск не меняется.
    pub fn search_by_press(&mut self, shortcut: Option<Shortcut>) {
        if let (Some(pressed), Some(_)) = (shortcut, self.by_press) {
            self.by_press = Some(Some(pressed));
            self.selected = None;
        }
    }

    /// Открывает окошко действия `action` у плашки `chip` (`None` - у "+") и сразу начинает запись
    /// на место `record`, если оно задано. Повторный вызов для той же плашки закрывает окошко.
    pub fn open(&mut self, action: KeyAction, chip: Option<usize>, record: Option<usize>) {
        let previous = self.popup.take();
        if previous.is_some_and(|popup| (popup.act, popup.chip) == (action, chip)) {
            return;
        }
        self.selected = Some(action);
        self.popup = Some(RecordPopupState {
            act: action,
            chip,
            focus: record.unwrap_or(0),
            record: record.map(|slot| Recording {
                slot,
                input: RecordedInput::Nothing,
                reset: false,
            }),
        });
    }

    /// Сбросить действие нельзя: его сочетание `shortcut` отдано другому. Открывает у "+" окошко,
    /// которое показывает это столкновение.
    pub fn reset_collides(&mut self, action: KeyAction, slot: usize, shortcut: Shortcut) {
        self.selected = Some(action);
        self.popup = Some(RecordPopupState {
            act: action,
            chip: None,
            focus: slot,
            record: Some(Recording {
                slot,
                input: RecordedInput::Shortcut(shortcut),
                reset: true,
            }),
        });
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
    }

    /// Начинает запись на место выбранной плашки; на "+" записывается новое сочетание.
    pub fn record_focused(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.record = Some(Recording {
                slot: popup.focus,
                input: RecordedInput::Nothing,
                reset: false,
            });
        }
    }

    /// Начинает запись на место `slot` в открытом окошке.
    pub fn record_at(&mut self, slot: usize) {
        if let Some(popup) = &mut self.popup {
            popup.focus = slot;
        }
        self.record_focused();
    }

    /// Отменяет запись; окошко остаётся открытым, плашки не меняются.
    pub fn stop_recording(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.record = None;
        }
    }

    /// Запоминает нажатое во время записи.
    pub fn record_input(&mut self, input: RecordedInput) {
        if let Some(record) = self.popup.as_mut().and_then(|popup| popup.record.as_mut()) {
            (record.input, record.reset) = (input, false);
        }
    }

    /// Сдвигает выбор плашки в окошке на `step`; `count` - сколько плашек у действия.
    pub fn focus_step(&mut self, step: isize, count: usize) {
        if let Some(popup) = &mut self.popup {
            popup.focus = popup.focus.saturating_add_signed(step).min(count);
        }
    }

    /// Результат проверки сочетания, которое сейчас записывается.
    pub fn verdict(&self, keymap: &Bindings) -> Option<ShortcutCheck> {
        let popup = self.popup?;
        let record = popup.record?;

        Some(match record.input {
            RecordedInput::Nothing => ShortcutCheck::Waiting,
            RecordedInput::Unknown => ShortcutCheck::Unknown,
            // Сброс забирает у других действий все сочетания по умолчанию, а не одно.
            RecordedInput::Shortcut(_) if record.reset => {
                let shortcuts = taken_defaults(keymap, popup.act);

                ShortcutCheck::Collision(holders(keymap, popup.act, &shortcuts))
            }
            RecordedInput::Shortcut(shortcut) => verdict(keymap, popup.act, record.slot, shortcut),
        })
    }

    /// Нажимает основную кнопку окошка: назначает записанное сочетание. Возвращает значения для
    /// файла настроек и сообщение, если сочетание снято с другого действия. Если сочетание
    /// запрещено, начинает запись заново.
    pub fn confirm(&mut self, keymap: &Bindings) -> Option<(Values, Option<Phrase>)> {
        let popup = self.popup?;
        let record = popup.record?;
        let RecordedInput::Shortcut(shortcut) = record.input else {
            return None;
        };
        let verdict = self.verdict(keymap)?;
        let action = popup.act;
        // Сброс возвращает все сочетания по умолчанию, поэтому снимает их разом.
        let freed_shortcuts = match record.reset {
            true => taken_defaults(keymap, action),
            false => vec![shortcut],
        };
        let mut values = Vec::new();
        let mut notice = None;
        match verdict {
            ShortcutCheck::Waiting | ShortcutCheck::Unknown | ShortcutCheck::AlreadyAssigned => {
                return None;
            }
            ShortcutCheck::Forbidden(_) => {
                self.record_input(RecordedInput::Nothing);
                return None;
            }
            ShortcutCheck::Collision(conflicting_actions) => {
                // Сочетание по умолчанию соперник теряет сам и только там, где оно понадобилось, а
                // строка в файле отняла бы его во всех контекстах и после сброса не вернула.
                let assigned_actions =
                    (conflicting_actions.iter()).filter(|action| keymap.is_assigned(**action));
                for &conflicting_action in assigned_actions {
                    let remaining_shortcuts: Vec<Shortcut> =
                        (keymap.shortcuts(conflicting_action).into_iter())
                            .filter(|other_shortcut| !freed_shortcuts.contains(other_shortcut))
                            .collect();
                    values.push(own_value(
                        keymap,
                        conflicting_action,
                        remaining_shortcuts,
                        &[],
                    ));
                }
                let shortcuts: Vec<String> =
                    freed_shortcuts.iter().map(ToString::to_string).collect();
                let notice_text = Phrase::TakenFrom {
                    shortcut: shown(shortcuts.join(", ")),
                    acts: conflicting_actions.into(),
                };
                notice = Some(notice_text);
            }
            ShortcutCheck::Overlap(_) | ShortcutCheck::Free(_) => {}
        }
        values.push(match record.reset {
            true => (format!("key.{}", action.id()), None),
            false => {
                let mut shortcuts = keymap.shortcuts(action);
                // Плашка этого же сочетания бывает и на другом месте: там оно действовало не везде.
                let old_slot = shortcuts.iter().position(|&it| it == shortcut);
                match shortcuts.get_mut(record.slot) {
                    Some(assigned) => *assigned = shortcut,
                    None => shortcuts.push(shortcut),
                }
                if let Some(old_slot) = old_slot.filter(|&slot| slot != record.slot) {
                    shortcuts.remove(old_slot);
                }
                own_value(keymap, action, shortcuts, &freed_shortcuts)
            }
        });
        self.popup = None;

        Some((values, notice))
    }
}

/// Значения для файла настроек, которые убирают у действия `action` сочетание номер `slot`.
pub fn without(keymap: &Bindings, action: KeyAction, slot: usize) -> Values {
    let mut shortcuts = keymap.shortcuts(action);
    if slot < shortcuts.len() {
        shortcuts.remove(slot);
    }

    vec![own_value(keymap, action, shortcuts, &[])]
}

/// Значение для файла настроек с теми из `shortcuts`, которые не отданы другому действию. Действие
/// теряет сочетание только в контекстах соперника, а в файле список один на все контексты: с
/// отданным сочетанием строка была бы отвергнута целиком. `freed_shortcuts` соперники отдают вместе
/// с этой записью.
fn own_value(
    keymap: &Bindings,
    action: KeyAction,
    mut shortcuts: Vec<Shortcut>,
    freed_shortcuts: &[Shortcut],
) -> (String, Option<String>) {
    let table = keymap.table();
    let current_shortcuts = keymap.shortcuts(action);
    shortcuts.retain(|shortcut| {
        !current_shortcuts.contains(shortcut)
            || freed_shortcuts.contains(shortcut)
            || holders_in(&table, keymap, action, &[*shortcut]).is_empty()
    });

    value(action, &shortcuts)
}

/// Значения для файла настроек, которые сбрасывают действие `action`. Если его сочетание по
/// умолчанию отдано другому изменённому действию, возвращает `Err` с этим сочетанием.
pub fn reset(keymap: &Bindings, action: KeyAction) -> Result<Values, Shortcut> {
    if changeable(action).is_none() {
        return Ok(Vec::new());
    }
    match taken_defaults(keymap, action).first() {
        Some(&shortcut) => Err(shortcut),
        None => Ok(vec![(format!("key.{}", action.id()), None)]),
    }
}

/// Сочетания действия `action` по умолчанию, которые отданы другим изменённым действиям.
pub(super) fn taken_defaults(keymap: &Bindings, action: KeyAction) -> Vec<Shortcut> {
    let shortcuts = changeable(action).map_or(&[][..], |row| row.shortcuts);
    let table = keymap.table();
    let is_taken =
        |shortcut: &Shortcut| !holders_in(&table, keymap, action, &[*shortcut]).is_empty();

    shortcuts.iter().copied().filter(is_taken).collect()
}

/// Действия, которым пользователь назначил сочетания `shortcuts` в контекстах действия `action`.
fn holders(keymap: &Bindings, action: KeyAction, shortcuts: &[Shortcut]) -> Vec<KeyAction> {
    holders_in(&keymap.table(), keymap, action, shortcuts)
}

/// То же по готовой таблице `table` раскладки `keymap`.
fn holders_in(
    table: &[ActiveBinding],
    keymap: &Bindings,
    action: KeyAction,
    shortcuts: &[Shortcut],
) -> Vec<KeyAction> {
    let contexts = changeable(action).map_or(&[][..], |row| row.contexts);
    let mut actions = Vec::new();
    for binding in table {
        if shortcuts.contains(&binding.shortcut)
            && binding.act != action
            && keymap.is_assigned(binding.act)
            && contexts.contains(&binding.context)
            && !actions.contains(&binding.act)
        {
            actions.push(binding.act);
        }
    }

    actions
}

/// Значения для файла настроек, которые сбрасывают все изменённые действия и действия с ошибками.
pub fn reset_all(info: KeymapInfo) -> Values {
    let has_problem = |action: &KeyAction| {
        info.problems
            .iter()
            .any(|(failed_action, _)| failed_action == action)
    };

    (KeyAction::ALL.iter())
        .filter(|action| info.keymap.is_assigned(**action) || has_problem(action))
        .map(|action| (format!("key.{}", action.id()), None))
        .collect()
}

/// Сколько действий изменено.
pub fn changed_count(keymap: &Bindings) -> usize {
    (KeyAction::ALL.iter())
        .filter(|action| keymap.is_changed(**action))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::settings::parse;
    use pepe_ui::keys::KeyName::*;

    fn ctrl(letter: u8) -> Shortcut {
        Shortcut::new(Mods::CTRL, Letter(letter))
    }

    fn acts(
        page: &KeysPage,
        keymap: &Bindings,
        problems: &[(KeyAction, Wording)],
    ) -> Vec<KeyAction> {
        let info = KeymapInfo { keymap, problems };

        page.lines(info).iter().filter_map(KeyLine::act).collect()
    }

    #[test]
    fn list_follows_the_search_the_press_and_the_segment() {
        let keymap = Bindings::default();
        let mut page: KeysPage = KeysPage::default();
        let all = acts(&page, &keymap, &[]);
        assert!(all.contains(&KeyAction::EditDuplicate) && !all.contains(&KeyAction::ListUp));
        assert!(all.iter().all(|action| action.group() != Group::Fixed));
        page.field_mut().set("дубл".into());
        assert_eq!(acts(&page, &keymap, &[]), [KeyAction::EditDuplicate]);
        let info = KeymapInfo {
            keymap: &keymap,
            problems: &[],
        };
        assert_eq!(page.lines(info)[0], KeyLine::Group(Group::Text));
        // Текст с плюсом ищется и в подписях сочетаний.
        page.field_mut().set("ctrl+shift+n".into());
        assert_eq!(acts(&page, &keymap, &[]), [KeyAction::FindFile]);
        page.field_mut().set(String::new());
        // Пока клавиша не нажата, видны все действия, после нажатия - только действия с этим
        // сочетанием.
        page.toggle_press();
        assert_eq!(acts(&page, &keymap, &[]), all);
        page.search_by_press(Some(ctrl(b'D')));
        assert_eq!(acts(&page, &keymap, &[]), [KeyAction::EditDuplicate]);
        page.search_by_press(Some(Shortcut::new(Mods::CTRL, Semicolon)));
        assert_eq!(acts(&page, &keymap, &[]), []);
        // Неизменяемое действие с этим сочетанием во вкладке не показывается.
        page.search_by_press(Some(Shortcut::new(Mods::NONE, Esc)));
        assert_eq!(acts(&page, &keymap, &[]), []);
        page.toggle_press();
        assert_eq!(page.by_press(), None);
        let (settings, _) = parse("key.edit.duplicate = Alt+D\nkey.view.wrap = Alt+D\n");
        let problems = &settings.key_problems;
        assert_eq!(problems.len(), 1);
        page.set_segment(CHANGED);
        assert_eq!(
            acts(&page, &settings.keymap, problems),
            [KeyAction::EditDuplicate]
        );
        page.set_segment(ERRORS);
        assert_eq!(
            acts(&page, &settings.keymap, problems),
            [KeyAction::ViewWrap]
        );
        // Когда ошибок нет, сегмент ошибок показывает все действия.
        assert_eq!(acts(&page, &settings.keymap, &[]).len(), all.len());
    }

    #[test]
    fn verdict_tells_collision_overlap_neighbour_and_refusal() {
        let keymap = Bindings::default();
        let verdict = |action: KeyAction, shortcut| verdict(&keymap, action, 9, shortcut);
        assert_eq!(
            verdict(KeyAction::EditDuplicate, ctrl(b'D')),
            ShortcutCheck::AlreadyAssigned
        );
        assert_eq!(
            verdict(KeyAction::CodeSignature, ctrl(b'B')),
            ShortcutCheck::Collision(vec![KeyAction::CodeDefinition])
        );
        assert_eq!(
            verdict(KeyAction::EditDuplicate, ctrl(b'W')),
            ShortcutCheck::Overlap(
                "в редакторе работает это, в остальных местах - \"Закрыть вкладку\"".into()
            )
        );
        assert_eq!(
            verdict(KeyAction::FileSave, ctrl(b'D')),
            ShortcutCheck::Overlap(
                "в редакторе работает \"Дублировать строку\", в остальных местах - это".into()
            )
        );
        assert_eq!(
            verdict(
                KeyAction::TreeNewFolder,
                Shortcut::new(Mods::ALT, Letter(b'J'))
            ),
            ShortcutCheck::Free(Some("в редакторе: \"Выделить следующее вхождение\"".into()))
        );
        assert_eq!(
            verdict(
                KeyAction::EditDuplicate,
                Shortcut::new(Mods::ALT, Letter(b'Y'))
            ),
            ShortcutCheck::Free(None)
        );
        assert_eq!(
            verdict(
                KeyAction::FindFile,
                Shortcut::new(Mods::SHIFT, Letter(b'Q'))
            ),
            ShortcutCheck::Forbidden(
                "Shift+Q набирает текст везде: нужен Ctrl, Alt или Super".into()
            )
        );
        assert_eq!(
            verdict(KeyAction::FindCase, Shortcut::new(Mods::CTRL, Left)),
            ShortcutCheck::Forbidden("Ctrl+← в строке ввода неизменяемо".into())
        );
        assert_eq!(
            verdict(KeyAction::ViewZoomIn, ESC),
            ShortcutCheck::Forbidden("Esc в просмотре неизменяемо".into())
        );
    }

    /// Действие работает в двух контекстах, и в каждом сочетание занято своим соперником.
    #[test]
    fn replaced_shortcut_is_taken_from_every_rival() {
        let taken_shortcut = Shortcut::new(Mods::CTRL.with(Mods::ALT), Letter(b'K'));
        let conflicting_actions = [KeyAction::EditDuplicate, KeyAction::FindCase];
        let line = |(key, text): (String, Option<String>)| format!("{key} = {}\n", text.unwrap());
        let text: String = conflicting_actions
            .map(|conflicting_action| line(value(conflicting_action, &[taken_shortcut])))
            .concat();
        let (settings, problems) = parse(&text);
        assert_eq!(problems, Vec::<Wording>::new());
        let mut page: KeysPage = KeysPage::default();
        page.open(KeyAction::FindNext, None, None);
        page.record_at(9);
        page.record_input(RecordedInput::Shortcut(taken_shortcut));
        assert_eq!(
            page.verdict(&settings.keymap),
            Some(ShortcutCheck::Collision(conflicting_actions.into()))
        );
        let (values, notice) = page.confirm(&settings.keymap).unwrap();
        assert_eq!(
            notice.unwrap().to_string(),
            "Ctrl+Alt+K снято с \"Дублировать строку\", \"Учитывать регистр\""
        );
        let replaced = values
            .into_iter()
            .fold(text, |text, (key, value)| match value {
                Some(value) => crate::config::settings::set(&text, &key, &value),
                None => crate::config::settings::unset(&text, &key),
            });
        let (settings, problems) = parse(&replaced);
        assert_eq!(problems, Vec::<Wording>::new());
        assert!(
            settings
                .keymap
                .shortcuts(KeyAction::FindNext)
                .contains(&taken_shortcut)
        );
        for conflicting_action in conflicting_actions {
            assert!(
                !settings
                    .keymap
                    .shortcuts(conflicting_action)
                    .contains(&taken_shortcut)
            );
        }
    }

    #[test]
    fn chips_show_taken_and_overlapped_strokes_and_reset_meets_the_taker() {
        let (settings, _) = parse("key.code.signature = Ctrl+B\nkey.edit.duplicate = Ctrl+W\n");
        let keymap = &settings.keymap;
        let chip_data = ChipData::new(keymap);
        assert_eq!(
            chip_data.chips(KeyAction::CodeDefinition),
            [(ctrl(b'B'), Some("занято: \"Подсказка параметров\"".into()))]
        );
        assert_eq!(
            chip_data.chips(KeyAction::TabsClose),
            [(
                ctrl(b'W'),
                Some("в редакторе перекрыто: \"Дублировать строку\"".into())
            )]
        );
        // Перекрытия, которые есть и в раскладке по умолчанию, не помечаются.
        assert_eq!(
            chip_data.chips(KeyAction::CaretUp),
            [(Shortcut::new(Mods::NONE, Up), None)]
        );
        assert_eq!(reset(keymap, KeyAction::CodeDefinition), Err(ctrl(b'B')));
        assert_eq!(
            reset(keymap, KeyAction::CodeSignature),
            Ok(vec![("key.code.signature".to_owned(), None)])
        );
        assert_eq!(changed_count(keymap), 2);
        let info = KeymapInfo {
            keymap,
            problems: &[],
        };
        assert_eq!(reset_all(info).len(), 2);
    }

    /// Сочетание по умолчанию отдано сопернику в одном из контекстов действия, а в другом осталось:
    /// новое сочетание всё равно записывается так, что строка настроек действует.
    #[test]
    fn shortcut_lost_in_one_context_is_not_written_back() {
        let action = KeyAction::EditSelectAll;
        let text = "key.edit.duplicate = Ctrl+A\n";
        let (settings, _) = parse(text);
        assert_eq!(settings.keymap.shortcuts(action), [ctrl(b'A')], "в дереве");
        let new_shortcut = Shortcut::new(Mods::CTRL.with(Mods::ALT), Letter(b'K'));
        let mut page: KeysPage = KeysPage::default();
        page.open(action, None, None);
        page.record_at(1);
        page.record_input(RecordedInput::Shortcut(new_shortcut));
        let (values, _) = page.confirm(&settings.keymap).unwrap();
        let [(key, Some(value))] = &values[..] else {
            panic!("{values:?}");
        };
        let (settings, problems) = parse(&crate::config::settings::set(text, key, value));
        assert_eq!(problems, Vec::<Wording>::new());
        assert_eq!(settings.keymap.shortcuts(action), [new_shortcut]);
    }

    /// Сочетание по умолчанию отдано в редакторе другому действию: в дереве оно остаётся, сброс
    /// нового действия возвращает его и в редакторе, а записать его заново можно прямо на плашку.
    #[test]
    fn default_shortcut_is_taken_only_where_it_is_needed() {
        let (action, rival) = (KeyAction::EditDuplicate, KeyAction::EditSelectAll);
        let in_context = |keymap: &Bindings, context| keymap.find(ctrl(b'A'), &[context]);
        let confirm = |keymap: &Bindings, action, slot| {
            let mut page: KeysPage = KeysPage::default();
            page.open(action, None, None);
            page.record_at(slot);
            page.record_input(RecordedInput::Shortcut(ctrl(b'A')));
            let verdict = page.verdict(keymap);
            let (values, notice) = page.confirm(keymap).expect("сочетание назначено");

            (verdict, values, notice.unwrap().to_string())
        };
        let (verdict, values, notice) = confirm(&Bindings::default(), action, 0);
        assert_eq!(verdict, Some(ShortcutCheck::Collision(vec![rival])));
        assert_eq!(notice, "Ctrl+A снято с \"Выделить всё\"");
        let assigned = ("key.edit.duplicate".to_owned(), Some("Ctrl+A".to_owned()));
        assert_eq!(values, [assigned]);

        let text = "key.edit.duplicate = Ctrl+A\n";
        let (settings, _) = parse(text);
        let keymap = &settings.keymap;
        assert_eq!(in_context(keymap, Context::Editor), Some(action));
        assert_eq!(in_context(keymap, Context::Tree), Some(rival));
        for slot in [0, 1] {
            let (verdict, values, _) = confirm(keymap, rival, slot);
            assert_eq!(verdict, Some(ShortcutCheck::Collision(vec![action])));
            let text = (values.iter()).fold(text.to_owned(), |text, (key, value)| match value {
                Some(value) => crate::config::settings::set(&text, key, value),
                None => crate::config::settings::unset(&text, key),
            });
            let (settings, problems) = parse(&text);
            assert_eq!(problems, Vec::<Wording>::new());
            assert_eq!(settings.keymap.shortcuts(rival), [ctrl(b'A')]);
            for context in [Context::Editor, Context::Tree] {
                assert_eq!(in_context(&settings.keymap, context), Some(rival));
            }
        }
    }

    /// Оба сочетания по умолчанию отданы другим действиям: одно согласие возвращает оба.
    #[test]
    fn reset_takes_back_every_default_shortcut() {
        let mut keymap = Bindings::default();
        let action = KeyAction::EditRedo;
        let defaults = keymap.shortcuts(action);
        assert_eq!(defaults.len(), 2);
        let others = [KeyAction::EditDuplicate, KeyAction::CodeFormat];
        keymap.set(action, Vec::new()).unwrap();
        for (other, shortcut) in others.into_iter().zip(&defaults) {
            keymap.set(other, vec![*shortcut]).unwrap();
        }
        let collision = reset(&keymap, action).unwrap_err();
        let mut page: KeysPage = KeysPage::default();
        page.reset_collides(action, 0, collision);
        let verdict = page.verdict(&keymap);
        assert_eq!(verdict, Some(ShortcutCheck::Collision(others.into())));
        let (values, notice) = page.confirm(&keymap).unwrap();
        for other in others {
            let cleared = (format!("key.{}", other.id()), Some("none".to_owned()));
            assert!(values.contains(&cleared), "{values:?}");
        }
        assert!(values.contains(&(format!("key.{}", action.id()), None)));
        let notice = notice.unwrap();
        for shortcut in defaults {
            let notice = notice.to_string();
            assert!(notice.contains(&shortcut.to_string()), "{notice}");
        }
    }
}
