//! Вкладка "Клавиши": поле поиска, выбранное действие, сегмент, поиск по нажатию, всплывающее
//! окошко записи; список действий по поиску и сегменту, итог записанного сочетания и
//! значения `key.*` для файла настроек. Неизменяемые действия и жесты мыши во вкладке не
//! показываются. Вид для отрисовки собирает `keys_page_view`.

use pepe_ui::keys::{Context, Group, KeyAction, KeyName, Mods, Shortcut};
use pepe_ui::text::Phrase;

use crate::editor::input_field;
use crate::keymap::{self, Bindings, changeable};
use crate::search::fuzzy;

mod shortcut_check;
pub use shortcut_check::verdict;

/// Сегменты списка: все, изменённые, с ошибками в файле.
pub const ALL: usize = 0;
pub const CHANGED: usize = 1;
pub const ERRORS: usize = 2;

/// Строки файла настроек к записи: ключ и значение, `None` - удалить строку.
pub type Values = Vec<(String, Option<String>)>;

pub const ESC: Shortcut = Shortcut::new(Mods::NONE, KeyName::Esc);
pub const ENTER: Shortcut = Shortcut::new(Mods::NONE, KeyName::Enter);

/// Что знает вкладка о раскладке: она сама и ошибки строк `key.*` по действиям.
#[derive(Clone, Copy)]
pub struct KeymapInfo<'a> {
    pub keymap: &'a Bindings,
    pub problems: &'a [(KeyAction, String)],
}

/// Строка списка: группа или действие с совпавшими с поиском буквами имени.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyLine {
    Group(Group),
    Act(KeyAction, Vec<usize>),
}

impl KeyLine {
    pub fn act(&self) -> Option<KeyAction> {
        match self {
            KeyLine::Act(act, _) => Some(*act),
            KeyLine::Group(_) => None,
        }
    }
}

/// Что услышала запись.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RecordedInput {
    Nothing,
    /// Клавиша без сочетания: мультимедиа, неопознанная.
    Unknown,
    Shortcut(Shortcut),
}

/// Итог записанного сочетания.
#[derive(Clone, Debug, PartialEq)]
pub enum ShortcutCheck {
    /// Ждёт нажатия.
    Waiting,
    Unknown,
    /// Сочетание уже у этого действия.
    AlreadyAssigned,
    /// Назначить нельзя: причина.
    Forbidden(String),
    /// У другого действия в том же месте.
    Collision(KeyAction),
    /// У действия выше или ниже по вложенности: пояснение, где что работает.
    Overlap(String),
    /// Свободно; у соседнего места - пояснение.
    Free(Option<String>),
}

impl ShortcutCheck {
    /// Итог, по которому основная кнопка что-то делает: назначает, заменяет или записывает
    /// заново.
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

/// Запись сочетания: место (номер плашки действия, длина списка - новое), что услышано,
/// сброс ли это действия (умолчание столкнулось с отданным другому).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recording {
    pub slot: usize,
    pub heard: RecordedInput,
    pub reset: bool,
}

/// Всплывающее окошко записи у плашки строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordPopupState {
    pub act: KeyAction,
    /// Плашка списка, у которой окошко; `None` - у "+" строки.
    pub chip: Option<usize>,
    /// Выбранная клавишами плашка; длина списка - "+".
    pub focus: usize,
    pub record: Option<Recording>,
}

/// Поле поиска вкладки: пустое и что в нём набрано.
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
    /// Поиск по нажатию: нажатое сочетание, `Some(None)` - ждёт нажатия.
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

/// Строка файла настроек для сочетаний `shortcuts` действия `act`: равные умолчанию удаляют её.
pub fn value(act: KeyAction, shortcuts: &[Shortcut]) -> (String, Option<String>) {
    let default = changeable(act).is_some_and(|row| row.shortcuts == shortcuts);

    (
        format!("key.{}", act.id()),
        (!default).then(|| keymap::write(shortcuts)),
    )
}

/// Что нужно плашкам строк, один раз на список: таблица раскладки и перекрытия сверх
/// задуманных умолчаниями.
pub struct ChipData<'a> {
    keymap: &'a Bindings,
    table: Vec<keymap::ActiveBinding>,
    overlaps: Vec<(Context, Shortcut, KeyAction, KeyAction)>,
}

impl<'a> ChipData<'a> {
    pub fn new(keymap: &'a Bindings) -> Self {
        let designed = Bindings::default().overlaps();
        let overlaps = (keymap.overlaps().into_iter())
            .filter(|overlap| !designed.contains(overlap))
            .collect();

        Self {
            keymap,
            table: keymap.table(),
            overlaps,
        }
    }

    /// Плашки действия: сочетания и подсказка у перекрытого или занятого. У неизменённого
    /// действия - все умолчания, отданные другому - с подсказкой "занято".
    pub fn chips(&self, act: KeyAction) -> Vec<(Shortcut, Option<String>)> {
        let now = keymap::shortcuts_in(&self.table, act);
        let shown = match (self.keymap.is_changed(act), changeable(act)) {
            (false, Some(row)) => row.shortcuts.to_vec(),
            _ => now.clone(),
        };
        let contexts = changeable(act).map_or(&[][..], |row| row.contexts);
        let tip = |shortcut: Shortcut| {
            if !now.contains(&shortcut) {
                let taker = (self.table.iter()).find(|bound| {
                    bound.shortcut == shortcut
                        && bound.act != act
                        && contexts.contains(&bound.context)
                });
                return taker.map(|bound| Phrase::TakenBy(&bound.act.name()).to_string());
            }
            let (context, _, near, _) =
                (self.overlaps.iter()).find(|overlap| overlap.3 == act && overlap.1 == shortcut)?;
            let overlapped = Phrase::OverlappedBy {
                context: &context.name(),
                act: &near.name(),
            };

            Some(overlapped.to_string())
        };

        shown
            .into_iter()
            .map(|recorded| (recorded, tip(recorded)))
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

    /// Идёт запись сочетания.
    pub fn is_recording(&self) -> bool {
        self.popup.is_some_and(|popup| popup.record.is_some())
    }

    /// Строки списка: действия по поиску, сегменту и поиску по нажатию, группы с ними.
    pub fn lines(&self, facts: KeymapInfo) -> Vec<KeyLine> {
        let typed = self.field.input().text.trim();
        let query = fuzzy::FuzzyQuery::new(typed);
        let by_label = typed.contains('+');
        let typed = typed.to_lowercase();
        let pressed = self
            .by_press
            .flatten()
            .map(|shortcut| facts.keymap.actions_for(shortcut));
        let errors = !facts.problems.is_empty();
        let mut lines = Vec::new();
        for &act in KeyAction::ALL
            .iter()
            .filter(|act| act.group() != Group::Fixed)
        {
            let shown = match self.segment {
                CHANGED => facts.keymap.is_changed(act),
                ERRORS if errors => facts.problems.iter().any(|(wrong, _)| *wrong == act),
                _ => true,
            };
            let pressed =
                (pressed.as_ref()).is_none_or(|same| same.iter().any(|(found, _)| *found == act));
            let found = match typed.is_empty() {
                true => Some(Vec::new()),
                false => query.find(act.name()).map(|found| found.letters()),
            };
            let labelled = || {
                by_label
                    && (facts.keymap.shortcuts(act).iter())
                        .any(|recorded| recorded.to_string().to_lowercase().starts_with(&typed))
            };
            let letters = found.or_else(|| labelled().then(Vec::new));
            let (true, true, Some(letters)) = (shown, pressed, letters) else {
                continue;
            };
            if lines
                .last()
                .and_then(KeyLine::act)
                .is_none_or(|last| last.group() != act.group())
            {
                lines.push(KeyLine::Group(act.group()));
            }
            lines.push(KeyLine::Act(act, letters));
        }

        lines
    }

    /// Выбранная строка в `lines`: выбранное действие, а без него - первое.
    pub fn selected_line(&self, lines: &[KeyLine]) -> Option<usize> {
        let at = |act: KeyAction| lines.iter().position(|line| line.act() == Some(act));

        self.selected
            .and_then(at)
            .or_else(|| lines.iter().position(|line| line.act().is_some()))
    }

    /// Выбирает строку `line` списка `lines`.
    pub fn pick(&mut self, lines: &[KeyLine], line: usize) {
        if let Some(act) = lines.get(line).and_then(KeyLine::act) {
            self.selected = Some(act);
        }
    }

    /// Поиск изменился: выбрано первое найденное.
    pub fn select_first_found(&mut self) {
        self.selected = None;
    }

    pub fn set_segment(&mut self, segment: usize) {
        self.segment = segment;
        self.selected = None;
    }

    /// Переключатель поиска по нажатию: включает (ждёт нажатия) или выключает.
    pub fn toggle_press(&mut self) {
        self.by_press = match self.by_press {
            Some(_) => None,
            None => Some(None),
        };
        self.popup = None;
        self.selected = None;
    }

    /// Поиск по нажатию услышал сочетание (`None` - клавишу без сочетания: не ищется).
    pub fn search_by_press(&mut self, shortcut: Option<Shortcut>) {
        if let (Some(recorded), Some(_)) = (shortcut, self.by_press) {
            self.by_press = Some(Some(recorded));
            self.selected = None;
        }
    }

    /// Открывает окошко записи действия `act` у плашки `chip` (`None` - у "+"): с записью на месте
    /// `record` или без неё. Повторное открытие у того же места закрывает окошко.
    pub fn open(&mut self, act: KeyAction, chip: Option<usize>, record: Option<usize>) {
        let again = self.popup.take();
        if again.is_some_and(|popup| (popup.act, popup.chip) == (act, chip)) {
            return;
        }
        self.selected = Some(act);
        self.popup = Some(RecordPopupState {
            act,
            chip,
            focus: record.unwrap_or(0),
            record: record.map(|slot| Recording {
                slot,
                heard: RecordedInput::Nothing,
                reset: false,
            }),
        });
    }

    /// Сброс действия упёрся в сочетание `shortcut`, отданное другому: окошко с итогом
    /// столкновения у "+" строки.
    pub fn reset_collides(&mut self, act: KeyAction, slot: usize, shortcut: Shortcut) {
        self.selected = Some(act);
        self.popup = Some(RecordPopupState {
            act,
            chip: None,
            focus: slot,
            record: Some(Recording {
                slot,
                heard: RecordedInput::Shortcut(shortcut),
                reset: true,
            }),
        });
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
    }

    /// Запись на месте выбранной плашки (на "+" - новое сочетание).
    pub fn record_focused(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.record = Some(Recording {
                slot: popup.focus,
                heard: RecordedInput::Nothing,
                reset: false,
            });
        }
    }

    /// Запись на месте `slot` в открытом окошке.
    pub fn record_at(&mut self, slot: usize) {
        if let Some(popup) = &mut self.popup {
            popup.focus = slot;
        }
        self.record_focused();
    }

    /// Запись отменена: плашки без изменений, окошко остаётся.
    pub fn stop_recording(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.record = None;
        }
    }

    /// Запись услышала нажатие.
    pub fn record_input(&mut self, heard: RecordedInput) {
        if let Some(record) = self.popup.as_mut().and_then(|popup| popup.record.as_mut()) {
            (record.heard, record.reset) = (heard, false);
        }
    }

    /// Выбор клавишами плашки в окошке на шаг `step`; `count` - плашек у действия.
    pub fn focus_step(&mut self, step: isize, count: usize) {
        if let Some(popup) = &mut self.popup {
            popup.focus = popup.focus.saturating_add_signed(step).min(count);
        }
    }

    /// Итог идущей записи.
    pub fn verdict(&self, keymap: &Bindings) -> Option<ShortcutCheck> {
        let popup = self.popup?;
        let record = popup.record?;

        Some(match record.heard {
            RecordedInput::Nothing => ShortcutCheck::Waiting,
            RecordedInput::Unknown => ShortcutCheck::Unknown,
            RecordedInput::Shortcut(shortcut) => verdict(keymap, popup.act, record.slot, shortcut),
        })
    }

    /// Основная кнопка окошка: назначить (заменить) записанное. Возвращает значения для
    /// файла настроек и сообщение о снятом с другого действия; запрет начинает запись заново.
    pub fn confirm(&mut self, keymap: &Bindings) -> Option<(Values, Option<String>)> {
        let popup = self.popup?;
        let record = popup.record?;
        let RecordedInput::Shortcut(shortcut) = record.heard else {
            return None;
        };
        let verdict = self.verdict(keymap)?;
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
            ShortcutCheck::Collision(other) => {
                let rest: Vec<Shortcut> = (keymap.shortcuts(other).into_iter())
                    .filter(|&taken| taken != shortcut)
                    .collect();
                values.push(value(other, &rest));
                let taken = Phrase::TakenFrom {
                    shortcut: &shortcut,
                    act: &other.name(),
                };
                notice = Some(taken.to_string());
            }
            ShortcutCheck::Overlap(_) | ShortcutCheck::Free(_) => {}
        }
        let act = popup.act;
        values.push(match record.reset {
            true => (format!("key.{}", act.id()), None),
            false => {
                let mut shortcuts = keymap.shortcuts(act);
                match shortcuts.get_mut(record.slot) {
                    Some(place) => *place = shortcut,
                    None => shortcuts.push(shortcut),
                }
                value(act, &shortcuts)
            }
        });
        self.popup = None;

        Some((values, notice))
    }
}

/// Значения файла настроек без сочетания номер `at` у действия `act`.
pub fn without(keymap: &Bindings, act: KeyAction, at: usize) -> Values {
    let mut shortcuts = keymap.shortcuts(act);
    if at < shortcuts.len() {
        shortcuts.remove(at);
    }

    vec![value(act, &shortcuts)]
}

/// Сброс действия `act`: строка файла удаляется; если его умолчание отдано другому изменённому
/// действию - `Err` с этим сочетанием.
pub fn reset(keymap: &Bindings, act: KeyAction) -> Result<Values, Shortcut> {
    let Some(row) = changeable(act) else {
        return Ok(Vec::new());
    };
    let table = keymap.table();
    let taken = row.shortcuts.iter().find(|&&shortcut| {
        (table.iter()).any(|bound| {
            bound.shortcut == shortcut
                && bound.act != act
                && keymap.is_changed(bound.act)
                && row.contexts.contains(&bound.context)
        })
    });
    match taken {
        Some(&recorded) => Err(recorded),
        None => Ok(vec![(format!("key.{}", act.id()), None)]),
    }
}

/// Сброс всех: строки изменённых действий и действий с ошибками удаляются.
pub fn reset_all(facts: KeymapInfo) -> Values {
    let wrong = |act: &KeyAction| facts.problems.iter().any(|(bad, _)| bad == act);

    (KeyAction::ALL.iter())
        .filter(|act| facts.keymap.is_changed(**act) || wrong(act))
        .map(|act| (format!("key.{}", act.id()), None))
        .collect()
}

/// Сколько действий изменено.
pub fn changed_count(keymap: &Bindings) -> usize {
    (KeyAction::ALL.iter())
        .filter(|act| keymap.is_changed(**act))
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

    fn acts(tab: &KeysPage, keymap: &Bindings, problems: &[(KeyAction, String)]) -> Vec<KeyAction> {
        let facts = KeymapInfo { keymap, problems };

        tab.lines(facts).iter().filter_map(KeyLine::act).collect()
    }

    #[test]
    fn list_follows_the_search_the_press_and_the_segment() {
        let keymap = Bindings::default();
        let mut tab: KeysPage = KeysPage::default();
        let all = acts(&tab, &keymap, &[]);
        assert!(all.contains(&KeyAction::EditDuplicate) && !all.contains(&KeyAction::ListUp));
        assert!(all.iter().all(|act| act.group() != Group::Fixed));
        tab.field_mut().set("дубл".into());
        assert_eq!(acts(&tab, &keymap, &[]), [KeyAction::EditDuplicate]);
        let facts = KeymapInfo {
            keymap: &keymap,
            problems: &[],
        };
        assert_eq!(tab.lines(facts)[0], KeyLine::Group(Group::Text));
        // Набранное с плюсом ищет и по подписям сочетаний.
        tab.field_mut().set("ctrl+shift+n".into());
        assert_eq!(acts(&tab, &keymap, &[]), [KeyAction::FindFile]);
        tab.field_mut().set(String::new());
        // Поиск по нажатию: пока не нажато - все, нажатое оставляет свои действия.
        tab.toggle_press();
        assert_eq!(acts(&tab, &keymap, &[]), all);
        tab.search_by_press(Some(ctrl(b'D')));
        assert_eq!(acts(&tab, &keymap, &[]), [KeyAction::EditDuplicate]);
        tab.search_by_press(Some(Shortcut::new(Mods::CTRL, Semicolon)));
        assert_eq!(acts(&tab, &keymap, &[]), []);
        // Неизменяемое на нажатии во вкладке не показывается.
        tab.search_by_press(Some(Shortcut::new(Mods::NONE, Esc)));
        assert_eq!(acts(&tab, &keymap, &[]), []);
        tab.toggle_press();
        assert_eq!(tab.by_press(), None);
        let (settings, _) = parse("key.edit.duplicate = Alt+D\nkey.view.wrap = Alt+D\n");
        let problems = &settings.key_problems;
        assert_eq!(problems.len(), 1);
        tab.set_segment(CHANGED);
        assert_eq!(
            acts(&tab, &settings.keymap, problems),
            [KeyAction::EditDuplicate]
        );
        tab.set_segment(ERRORS);
        assert_eq!(
            acts(&tab, &settings.keymap, problems),
            [KeyAction::ViewWrap]
        );
        // Без ошибок сегмент ошибок - все.
        assert_eq!(acts(&tab, &settings.keymap, &[]).len(), all.len());
    }

    #[test]
    fn verdict_tells_collision_overlap_neighbour_and_refusal() {
        let keymap = Bindings::default();
        let verdict = |act: KeyAction, shortcut| verdict(&keymap, act, 9, shortcut);
        assert_eq!(
            verdict(KeyAction::EditDuplicate, ctrl(b'D')),
            ShortcutCheck::AlreadyAssigned
        );
        assert_eq!(
            verdict(KeyAction::CodeSignature, ctrl(b'B')),
            ShortcutCheck::Collision(KeyAction::CodeDefinition)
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
                Shortcut::new(Mods::ALT, Letter(b'D'))
            ),
            ShortcutCheck::Free(None)
        );
        assert_eq!(
            verdict(
                KeyAction::FindFile,
                Shortcut::new(Mods::SHIFT, Letter(b'Q'))
            ),
            ShortcutCheck::Forbidden("Без Ctrl или Alt клавиша набирает текст".into())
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

    #[test]
    fn chips_show_taken_and_overlapped_strokes_and_reset_meets_the_taker() {
        let (settings, _) = parse("key.code.signature = Ctrl+B\nkey.edit.duplicate = Ctrl+W\n");
        let keymap = &settings.keymap;
        let marks = ChipData::new(keymap);
        assert_eq!(
            marks.chips(KeyAction::CodeDefinition),
            [(ctrl(b'B'), Some("занято: \"Подсказка параметров\"".into()))]
        );
        assert_eq!(
            marks.chips(KeyAction::TabsClose),
            [(
                ctrl(b'W'),
                Some("в редакторе перекрыто: \"Дублировать строку\"".into())
            )]
        );
        // Перекрытия, задуманные умолчаниями, не помечаются.
        assert_eq!(
            marks.chips(KeyAction::CaretUp),
            [(Shortcut::new(Mods::NONE, Up), None)]
        );
        assert_eq!(reset(keymap, KeyAction::CodeDefinition), Err(ctrl(b'B')));
        assert_eq!(
            reset(keymap, KeyAction::CodeSignature),
            Ok(vec![("key.code.signature".to_owned(), None)])
        );
        assert_eq!(changed_count(keymap), 2);
        let facts = KeymapInfo {
            keymap,
            problems: &[],
        };
        assert_eq!(reset_all(facts).len(), 2);
    }
}
