//! Вкладка "Клавиши": поле поиска, выбранное действие, сегмент, поиск по нажатию, всплывающая
//! поверхность записи; список действий по поиску и сегменту, итог записанного сочетания и
//! значения `key.*` для файла настроек. Неизменяемые действия и жесты мыши во вкладке не
//! показываются. Вид для отрисовки собирает `keys_view`.

use pepe_ui::keys::{Context, Group, KeyAction, KeyName, Mods, Shortcut};
use pepe_ui::text::Phrase;

use crate::editor::input_field;
use crate::keymap::{self, Bindings};
use crate::search::fuzzy;

mod verdict;
pub use verdict::verdict;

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
pub struct Facts<'a> {
    pub keymap: &'a Bindings,
    pub problems: &'a [(KeyAction, String)],
}

/// Строка списка: группа или действие с совпавшими с поиском буквами имени.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Group(Group),
    Act(KeyAction, Vec<usize>),
}

impl Line {
    pub fn act(&self) -> Option<KeyAction> {
        match self {
            Line::Act(act, _) => Some(*act),
            Line::Group(_) => None,
        }
    }
}

/// Что услышала запись.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    Nothing,
    /// Клавиша без сочетания: мультимедиа, неопознанная.
    Unknown,
    Stroke(Shortcut),
}

/// Итог записанного сочетания.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Ждёт нажатия.
    Waiting,
    Unknown,
    /// Сочетание уже у этого действия.
    Same,
    /// Назначить нельзя: причина.
    Forbidden(String),
    /// У другого действия в том же месте.
    Collision(KeyAction),
    /// У действия выше или ниже по вложенности: пояснение, где что работает.
    Overlap(String),
    /// Свободно; у соседнего места - пояснение.
    Free(Option<String>),
}

impl Verdict {
    /// Итог, по которому основная кнопка что-то делает: назначает, заменяет или записывает
    /// заново.
    pub fn decided(&self) -> bool {
        matches!(
            self,
            Verdict::Free(_) | Verdict::Overlap(_) | Verdict::Collision(_) | Verdict::Forbidden(_)
        )
    }
}

/// Запись сочетания: место (номер плашки действия, длина списка - новое), что услышано,
/// сброс ли это действия (умолчание столкнулось с отданным другому).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    pub slot: usize,
    pub heard: Heard,
    pub reset: bool,
}

/// Всплывающая поверхность записи у плашки строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Popup {
    pub act: KeyAction,
    /// Плашка списка, у которой поверхность; `None` - у "+" строки.
    pub chip: Option<usize>,
    /// Выбранная клавишами плашка; длина списка - "+".
    pub focus: usize,
    pub record: Option<Record>,
}

/// Поле поиска вкладки: пустое и что в нём набрано.
pub trait Typed {
    fn empty() -> Self;
    fn input(&self) -> pepe_ui::draw::InputView<'_>;
}

impl Typed for input_field::Field {
    fn empty() -> Self {
        input_field::Field::new(String::new())
    }

    fn input(&self) -> pepe_ui::draw::InputView<'_> {
        input_field::Field::input(self)
    }
}

/// Состояние вкладки "Клавиши"; `F` - поле поиска.
#[derive(Debug)]
pub struct KeysTab<F = input_field::Field> {
    field: F,
    picked: Option<KeyAction>,
    segment: usize,
    /// Поиск по нажатию: нажатое сочетание, `Some(None)` - ждёт нажатия.
    by_press: Option<Option<Shortcut>>,
    popup: Option<Popup>,
}

impl<F: Typed> Default for KeysTab<F> {
    fn default() -> Self {
        Self {
            field: F::empty(),
            picked: None,
            segment: ALL,
            by_press: None,
            popup: None,
        }
    }
}

/// Перенастраиваемые умолчания действия: контексты и сочетания.
fn row(act: KeyAction) -> Option<&'static keymap::Binding> {
    keymap::DEFAULTS
        .iter()
        .find(|row| row.act == act && !row.fixed)
}

/// Строка файла настроек для сочетаний `strokes` действия `act`: равные умолчанию удаляют её.
pub fn value(act: KeyAction, strokes: &[Shortcut]) -> (String, Option<String>) {
    let default = row(act).is_some_and(|row| row.strokes == strokes);

    (
        format!("key.{}", act.id()),
        (!default).then(|| keymap::write(strokes)),
    )
}

/// Что нужно плашкам строк, один раз на список: таблица раскладки и перекрытия сверх
/// задуманных умолчаниями.
pub struct Marks<'a> {
    keymap: &'a Bindings,
    table: Vec<keymap::Bound>,
    overlaps: Vec<(Context, Shortcut, KeyAction, KeyAction)>,
}

impl<'a> Marks<'a> {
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
        let now = keymap::strokes_in(&self.table, act);
        let shown = match (self.keymap.changed(act), row(act)) {
            (false, Some(row)) => row.strokes.to_vec(),
            _ => now.clone(),
        };
        let contexts = row(act).map_or(&[][..], |row| row.contexts);
        let tip = |stroke: Shortcut| {
            if !now.contains(&stroke) {
                let taker = (self.table.iter()).find(|bound| {
                    bound.stroke == stroke && bound.act != act && contexts.contains(&bound.context)
                });
                return taker.map(|bound| Phrase::TakenBy(&bound.act.name()).to_string());
            }
            let (context, _, near, _) =
                (self.overlaps.iter()).find(|overlap| overlap.3 == act && overlap.1 == stroke)?;
            let overlapped = Phrase::OverlappedBy {
                context: &context.name(),
                act: &near.name(),
            };

            Some(overlapped.to_string())
        };

        shown
            .into_iter()
            .map(|stroke| (stroke, tip(stroke)))
            .collect()
    }
}

impl<F: Typed> KeysTab<F> {
    pub fn field(&self) -> &F {
        &self.field
    }

    pub fn field_mut(&mut self) -> &mut F {
        &mut self.field
    }

    pub fn segment(&self) -> usize {
        self.segment
    }

    pub fn popup(&self) -> Option<&Popup> {
        self.popup.as_ref()
    }

    pub fn by_press(&self) -> Option<Option<Shortcut>> {
        self.by_press
    }

    /// Идёт запись сочетания.
    pub fn recording(&self) -> bool {
        self.popup.is_some_and(|popup| popup.record.is_some())
    }

    /// Строки списка: действия по поиску, сегменту и поиску по нажатию, группы с ними.
    pub fn lines(&self, facts: Facts) -> Vec<Line> {
        let typed = self.field.input().text.trim();
        let query = fuzzy::Query::new(typed);
        let by_label = typed.contains('+');
        let typed = typed.to_lowercase();
        let pressed = self
            .by_press
            .flatten()
            .map(|stroke| facts.keymap.same(stroke));
        let errors = !facts.problems.is_empty();
        let mut lines = Vec::new();
        for &act in KeyAction::ALL
            .iter()
            .filter(|act| act.group() != Group::Fixed)
        {
            let shown = match self.segment {
                CHANGED => facts.keymap.changed(act),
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
                    && (facts.keymap.strokes(act).iter())
                        .any(|stroke| stroke.to_string().to_lowercase().starts_with(&typed))
            };
            let letters = found.or_else(|| labelled().then(Vec::new));
            let (true, true, Some(letters)) = (shown, pressed, letters) else {
                continue;
            };
            if lines
                .last()
                .and_then(Line::act)
                .is_none_or(|last| last.group() != act.group())
            {
                lines.push(Line::Group(act.group()));
            }
            lines.push(Line::Act(act, letters));
        }

        lines
    }

    /// Выбранная строка в `lines`: выбранное действие, а без него - первое.
    pub fn picked(&self, lines: &[Line]) -> Option<usize> {
        let at = |act: KeyAction| lines.iter().position(|line| line.act() == Some(act));

        self.picked
            .and_then(at)
            .or_else(|| lines.iter().position(|line| line.act().is_some()))
    }

    /// Выбирает строку `line` списка `lines`.
    pub fn pick(&mut self, lines: &[Line], line: usize) {
        if let Some(act) = lines.get(line).and_then(Line::act) {
            self.picked = Some(act);
        }
    }

    /// Поиск изменился: выбрано первое найденное.
    pub fn searched(&mut self) {
        self.picked = None;
    }

    pub fn set_segment(&mut self, segment: usize) {
        self.segment = segment;
        self.picked = None;
    }

    /// Переключатель поиска по нажатию: включает (ждёт нажатия) или выключает.
    pub fn toggle_press(&mut self) {
        self.by_press = match self.by_press {
            Some(_) => None,
            None => Some(None),
        };
        self.popup = None;
        self.picked = None;
    }

    /// Поиск по нажатию услышал сочетание (`None` - клавишу без сочетания: не ищется).
    pub fn press_heard(&mut self, stroke: Option<Shortcut>) {
        if let (Some(stroke), Some(_)) = (stroke, self.by_press) {
            self.by_press = Some(Some(stroke));
            self.picked = None;
        }
    }

    /// Открывает поверхность действия `act` у плашки `chip` (`None` - у "+"): с записью на месте
    /// `record` или без неё. Повторное открытие у того же места закрывает поверхность.
    pub fn open(&mut self, act: KeyAction, chip: Option<usize>, record: Option<usize>) {
        let again = self.popup.take();
        if again.is_some_and(|popup| (popup.act, popup.chip) == (act, chip)) {
            return;
        }
        self.picked = Some(act);
        self.popup = Some(Popup {
            act,
            chip,
            focus: record.unwrap_or(0),
            record: record.map(|slot| Record {
                slot,
                heard: Heard::Nothing,
                reset: false,
            }),
        });
    }

    /// Сброс действия упёрся в сочетание `stroke`, отданное другому: поверхность с итогом
    /// столкновения у "+" строки.
    pub fn reset_collides(&mut self, act: KeyAction, slot: usize, stroke: Shortcut) {
        self.picked = Some(act);
        self.popup = Some(Popup {
            act,
            chip: None,
            focus: slot,
            record: Some(Record {
                slot,
                heard: Heard::Stroke(stroke),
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
            popup.record = Some(Record {
                slot: popup.focus,
                heard: Heard::Nothing,
                reset: false,
            });
        }
    }

    /// Запись на месте `slot` в открытой поверхности.
    pub fn record_at(&mut self, slot: usize) {
        if let Some(popup) = &mut self.popup {
            popup.focus = slot;
        }
        self.record_focused();
    }

    /// Запись отменена: плашки без изменений, поверхность остаётся.
    pub fn stop_recording(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.record = None;
        }
    }

    /// Запись услышала нажатие.
    pub fn hear(&mut self, heard: Heard) {
        if let Some(record) = self.popup.as_mut().and_then(|popup| popup.record.as_mut()) {
            (record.heard, record.reset) = (heard, false);
        }
    }

    /// Выбор клавишами плашки в поверхности на шаг `step`; `count` - плашек у действия.
    pub fn focus_step(&mut self, step: isize, count: usize) {
        if let Some(popup) = &mut self.popup {
            popup.focus = popup.focus.saturating_add_signed(step).min(count);
        }
    }

    /// Итог идущей записи.
    pub fn verdict(&self, keymap: &Bindings) -> Option<Verdict> {
        let popup = self.popup?;
        let record = popup.record?;

        Some(match record.heard {
            Heard::Nothing => Verdict::Waiting,
            Heard::Unknown => Verdict::Unknown,
            Heard::Stroke(stroke) => verdict(keymap, popup.act, record.slot, stroke),
        })
    }

    /// Основная кнопка поверхности: назначить (заменить) записанное. Возвращает значения для
    /// файла настроек и сообщение о снятом с другого действия; запрет начинает запись заново.
    pub fn confirm(&mut self, keymap: &Bindings) -> Option<(Values, Option<String>)> {
        let popup = self.popup?;
        let record = popup.record?;
        let Heard::Stroke(stroke) = record.heard else {
            return None;
        };
        let verdict = self.verdict(keymap)?;
        let mut values = Vec::new();
        let mut notice = None;
        match verdict {
            Verdict::Waiting | Verdict::Unknown | Verdict::Same => return None,
            Verdict::Forbidden(_) => {
                self.hear(Heard::Nothing);
                return None;
            }
            Verdict::Collision(other) => {
                let rest: Vec<Shortcut> = (keymap.strokes(other).into_iter())
                    .filter(|&taken| taken != stroke)
                    .collect();
                values.push(value(other, &rest));
                let taken = Phrase::TakenFrom {
                    stroke: &stroke,
                    act: &other.name(),
                };
                notice = Some(taken.to_string());
            }
            Verdict::Overlap(_) | Verdict::Free(_) => {}
        }
        let act = popup.act;
        values.push(match record.reset {
            true => (format!("key.{}", act.id()), None),
            false => {
                let mut strokes = keymap.strokes(act);
                match strokes.get_mut(record.slot) {
                    Some(place) => *place = stroke,
                    None => strokes.push(stroke),
                }
                value(act, &strokes)
            }
        });
        self.popup = None;

        Some((values, notice))
    }
}

/// Значения файла настроек без сочетания номер `at` у действия `act`.
pub fn without(keymap: &Bindings, act: KeyAction, at: usize) -> Values {
    let mut strokes = keymap.strokes(act);
    if at < strokes.len() {
        strokes.remove(at);
    }

    vec![value(act, &strokes)]
}

/// Сброс действия `act`: строка файла удаляется; если его умолчание отдано другому изменённому
/// действию - `Err` с этим сочетанием.
pub fn reset(keymap: &Bindings, act: KeyAction) -> Result<Values, Shortcut> {
    let Some(row) = row(act) else {
        return Ok(Vec::new());
    };
    let table = keymap.table();
    let taken = row.strokes.iter().find(|&&stroke| {
        (table.iter()).any(|bound| {
            bound.stroke == stroke
                && bound.act != act
                && keymap.changed(bound.act)
                && row.contexts.contains(&bound.context)
        })
    });
    match taken {
        Some(&stroke) => Err(stroke),
        None => Ok(vec![(format!("key.{}", act.id()), None)]),
    }
}

/// Сброс всех: строки изменённых действий и действий с ошибками удаляются.
pub fn reset_all(facts: Facts) -> Values {
    let wrong = |act: &KeyAction| facts.problems.iter().any(|(bad, _)| bad == act);

    (KeyAction::ALL.iter())
        .filter(|act| facts.keymap.changed(**act) || wrong(act))
        .map(|act| (format!("key.{}", act.id()), None))
        .collect()
}

/// Сколько действий изменено.
pub fn changed(keymap: &Bindings) -> usize {
    (KeyAction::ALL.iter())
        .filter(|act| keymap.changed(**act))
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

    fn acts(tab: &KeysTab, keymap: &Bindings, problems: &[(KeyAction, String)]) -> Vec<KeyAction> {
        let facts = Facts { keymap, problems };

        tab.lines(facts).iter().filter_map(Line::act).collect()
    }

    #[test]
    fn list_follows_the_search_the_press_and_the_segment() {
        let keymap = Bindings::default();
        let mut tab: KeysTab = KeysTab::default();
        let all = acts(&tab, &keymap, &[]);
        assert!(all.contains(&KeyAction::EditDuplicate) && !all.contains(&KeyAction::ListUp));
        assert!(all.iter().all(|act| act.group() != Group::Fixed));
        tab.field_mut().set("дубл".into());
        assert_eq!(acts(&tab, &keymap, &[]), [KeyAction::EditDuplicate]);
        let facts = Facts {
            keymap: &keymap,
            problems: &[],
        };
        assert_eq!(tab.lines(facts)[0], Line::Group(Group::Text));
        // Набранное с плюсом ищет и по подписям сочетаний.
        tab.field_mut().set("ctrl+shift+n".into());
        assert_eq!(acts(&tab, &keymap, &[]), [KeyAction::FindFile]);
        tab.field_mut().set(String::new());
        // Поиск по нажатию: пока не нажато - все, нажатое оставляет свои действия.
        tab.toggle_press();
        assert_eq!(acts(&tab, &keymap, &[]), all);
        tab.press_heard(Some(ctrl(b'D')));
        assert_eq!(acts(&tab, &keymap, &[]), [KeyAction::EditDuplicate]);
        tab.press_heard(Some(Shortcut::new(Mods::CTRL, Semicolon)));
        assert_eq!(acts(&tab, &keymap, &[]), []);
        // Неизменяемое на нажатии во вкладке не показывается.
        tab.press_heard(Some(Shortcut::new(Mods::NONE, Esc)));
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
        let verdict = |act: KeyAction, stroke| verdict(&keymap, act, 9, stroke);
        assert_eq!(verdict(KeyAction::EditDuplicate, ctrl(b'D')), Verdict::Same);
        assert_eq!(
            verdict(KeyAction::CodeSignature, ctrl(b'B')),
            Verdict::Collision(KeyAction::CodeDefinition)
        );
        assert_eq!(
            verdict(KeyAction::EditDuplicate, ctrl(b'W')),
            Verdict::Overlap(
                "в редакторе работает это, в остальных местах - \"Закрыть вкладку\"".into()
            )
        );
        assert_eq!(
            verdict(KeyAction::FileSave, ctrl(b'D')),
            Verdict::Overlap(
                "в редакторе работает \"Дублировать строку\", в остальных местах - это".into()
            )
        );
        assert_eq!(
            verdict(
                KeyAction::TreeNewFolder,
                Shortcut::new(Mods::ALT, Letter(b'J'))
            ),
            Verdict::Free(Some("в редакторе: \"Выделить следующее вхождение\"".into()))
        );
        assert_eq!(
            verdict(
                KeyAction::EditDuplicate,
                Shortcut::new(Mods::ALT, Letter(b'D'))
            ),
            Verdict::Free(None)
        );
        assert_eq!(
            verdict(
                KeyAction::FindFile,
                Shortcut::new(Mods::SHIFT, Letter(b'Q'))
            ),
            Verdict::Forbidden("Без Ctrl или Alt клавиша набирает текст".into())
        );
        assert_eq!(
            verdict(KeyAction::FindCase, Shortcut::new(Mods::CTRL, Left)),
            Verdict::Forbidden("Ctrl+← в строке ввода неизменяемо".into())
        );
        assert_eq!(
            verdict(KeyAction::ViewZoomIn, ESC),
            Verdict::Forbidden("Esc в просмотре неизменяемо".into())
        );
    }

    #[test]
    fn chips_show_taken_and_overlapped_strokes_and_reset_meets_the_taker() {
        let (settings, _) = parse("key.code.signature = Ctrl+B\nkey.edit.duplicate = Ctrl+W\n");
        let keymap = &settings.keymap;
        let marks = Marks::new(keymap);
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
        assert_eq!(changed(keymap), 2);
        let facts = Facts {
            keymap,
            problems: &[],
        };
        assert_eq!(reset_all(facts).len(), 2);
    }
}
