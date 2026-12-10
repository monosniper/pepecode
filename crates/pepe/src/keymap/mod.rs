//! Раскладка: умолчания и переопределения пользователя, поиск действия по сочетанию,
//! столкновения и перекрытия, запись сочетаний в файл настроек.
// Нажатие, поиск действия и жесты зовёт перевод клавиатуры и мыши на раскладку.
#![allow(dead_code)]

mod defaults;
#[cfg(test)]
mod outside;
pub(crate) mod pressed;

pub(crate) use defaults::{Binding, DEFAULTS};

use pepe_ui::keys::{Act, Context, KeyName, Labels, Mods, Stroke};

/// Значение `key.*` без сочетаний.
pub(crate) const NONE: &str = "none";

/// Раскладка: умолчания и переопределения пользователя по порядку файла настроек.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Keymap {
    own: Vec<(Act, Vec<Stroke>)>,
}

/// Почему сочетание не назначено.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Refusal {
    /// У действия нет перенастраиваемых сочетаний.
    Fixed(Act),
    /// В этом контексте сочетание у неизменяемого действия.
    Locked(Stroke, Context),
    /// Клавиша без Ctrl, Alt и Super набирает текст в этом контексте.
    Types(Stroke, Context),
    /// Сочетание уже назначено пользователем другому действию в этом контексте.
    Collision {
        stroke: Stroke,
        context: Context,
        first: Act,
    },
}

/// Сочетание действия в контексте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bound {
    pub(crate) act: Act,
    pub(crate) context: Context,
    pub(crate) stroke: Stroke,
    pub(crate) fixed: bool,
}

/// Контекст, сочетания которого работают и в `context`, если у него своего такого нет.
/// В вопросе о файле - только сочетания с Ctrl.
pub(crate) fn parent(context: Context, stroke: Stroke) -> Option<Context> {
    match context {
        Context::Completion | Context::Signature => Some(Context::Editor),
        Context::Question if stroke.mods.has(Mods::CTRL) => Some(Context::Editor),
        Context::PromptList | Context::Peek => Some(Context::Prompt),
        Context::Prompt
        | Context::Settings
        | Context::Welcome
        | Context::Opening
        | Context::Tree
        | Context::Viewer
        | Context::Editor => Some(Context::Global),
        Context::Drag | Context::Modal | Context::Menu | Context::Question | Context::Global => {
            None
        }
    }
}

/// Принимает ли контекст набор текста (сам или в потомке).
fn types_in(context: Context) -> bool {
    matches!(
        context,
        Context::Global
            | Context::Editor
            | Context::Signature
            | Context::Completion
            | Context::Prompt
            | Context::PromptList
            | Context::Menu
    )
}

/// Перенастраиваемые сочетания действия по умолчанию.
fn changeable(act: Act) -> Option<&'static Binding> {
    DEFAULTS.iter().find(|row| row.act == act && !row.fixed)
}

impl Keymap {
    fn own(&self, act: Act) -> Option<&[Stroke]> {
        let own = self.own.iter().find(|(owned, _)| *owned == act);

        own.map(|(_, strokes)| strokes.as_slice())
    }

    /// Пользовательское действие с этим сочетанием в контексте.
    fn owner(&self, context: Context, stroke: Stroke) -> Option<Act> {
        self.own
            .iter()
            .filter(|(act, strokes)| {
                strokes.contains(&stroke)
                    && changeable(*act).is_some_and(|row| row.contexts.contains(&context))
            })
            .map(|(act, _)| *act)
            .next()
    }

    /// Все сочетания по контекстам. Умолчание, которое пользователь отдал другому действию в
    /// том же контексте, с действия снимается.
    pub(crate) fn table(&self) -> Vec<Bound> {
        let mut table = Vec::new();
        for row in DEFAULTS {
            let own = (!row.fixed).then(|| self.own(row.act)).flatten();
            for &context in row.contexts {
                for &stroke in own.unwrap_or(row.strokes) {
                    let taken =
                        !row.fixed && own.is_none() && self.owner(context, stroke).is_some();
                    if !taken {
                        table.push(Bound {
                            act: row.act,
                            context,
                            stroke,
                            fixed: row.fixed,
                        });
                    }
                }
            }
        }

        table
    }

    /// Сочетания действия: первые - в подписях.
    pub(crate) fn strokes(&self, act: Act) -> Vec<Stroke> {
        strokes_in(&self.table(), act)
    }

    /// Изменено ли действие пользователем.
    pub(crate) fn changed(&self, act: Act) -> bool {
        self.own(act).is_some()
    }

    /// Назначает действию сочетания `strokes` целиком; список, равный умолчанию, снимает
    /// переопределение.
    pub(crate) fn set(&mut self, act: Act, strokes: Vec<Stroke>) -> Result<(), Refusal> {
        let row = changeable(act).ok_or(Refusal::Fixed(act))?;
        let table = self.table();
        for &stroke in &strokes {
            for &context in row.contexts {
                let bare = !stroke.mods.has(Mods::CTRL)
                    && !stroke.mods.has(Mods::ALT)
                    && !stroke.mods.has(Mods::SUPER);
                if bare && stroke.key.types() && types_in(context) {
                    return Err(Refusal::Types(stroke, context));
                }
                let same = table.iter().filter(|bound| {
                    bound.context == context && bound.stroke == stroke && bound.act != act
                });
                for bound in same {
                    if bound.fixed {
                        return Err(Refusal::Locked(stroke, context));
                    }
                    if self.changed(bound.act) {
                        return Err(Refusal::Collision {
                            stroke,
                            context,
                            first: bound.act,
                        });
                    }
                }
            }
        }
        self.own.retain(|(owned, _)| *owned != act);
        if strokes != row.strokes {
            self.own.push((act, strokes));
        }

        Ok(())
    }

    /// Действие на сочетание `stroke` в цепочке контекстов `chain` (ближний к месту первым).
    /// Сначала точное совпадение; без него - сочетание с той же клавишей, модификаторы которого
    /// все зажаты, а из таких - с наибольшим их числом.
    pub(crate) fn find(&self, stroke: Stroke, chain: &[Context]) -> Option<Act> {
        let table = self.table();
        let exact = chain.iter().find_map(|&context| {
            let bound = table
                .iter()
                .find(|bound| bound.context == context && bound.stroke == stroke);
            bound.map(|bound| bound.act)
        });
        let loose = || {
            let mut best: Option<(u32, Act)> = None;
            for &context in chain {
                for bound in table.iter().filter(|bound| {
                    bound.context == context
                        && bound.stroke.key == stroke.key
                        && stroke.mods.has(bound.stroke.mods)
                }) {
                    let count = bound.stroke.mods.count();
                    if best.is_none_or(|(most, _)| count > most) {
                        best = Some((count, bound.act));
                    }
                }
            }
            best.map(|(_, act)| act)
        };

        exact.or_else(loose)
    }

    /// Действия с этим сочетанием во всех контекстах.
    pub(crate) fn same(&self, stroke: Stroke) -> Vec<(Act, Context)> {
        let table = self.table();

        table
            .iter()
            .filter(|bound| bound.stroke == stroke)
            .map(|bound| (bound.act, bound.context))
            .collect()
    }

    /// Одно сочетание у двух действий в одном контексте: (контекст, сочетание, первое, второе).
    pub(crate) fn collisions(&self) -> Vec<(Context, Stroke, Act, Act)> {
        let table = self.table();
        let mut found = Vec::new();
        for (at, first) in table.iter().enumerate() {
            for second in &table[at + 1..] {
                if (first.context, first.stroke) == (second.context, second.stroke)
                    && first.act != second.act
                {
                    found.push((first.context, first.stroke, first.act, second.act));
                }
            }
        }

        found
    }

    /// Одно сочетание в контексте и в его предке: (контекст, сочетание, действие в нём,
    /// действие предка). Работает действие контекста.
    pub(crate) fn overlaps(&self) -> Vec<(Context, Stroke, Act, Act)> {
        let table = self.table();
        let mut found = Vec::new();
        for near in &table {
            let mut context = parent(near.context, near.stroke);
            while let Some(above) = context {
                let far = table.iter().filter(|far| {
                    far.context == above && far.stroke == near.stroke && far.act != near.act
                });
                found.extend(far.map(|far| (near.context, near.stroke, near.act, far.act)));
                context = parent(above, near.stroke);
            }
        }

        found
    }

    /// Подписи первых сочетаний действий.
    pub(crate) fn labels(&self) -> Labels {
        Labels::new(Act::ALL.iter().filter_map(|&act| {
            let first = match changeable(act) {
                Some(_) => self.strokes(act).first().copied(),
                None => DEFAULTS
                    .iter()
                    .find(|row| row.act == act)
                    .and_then(|row| row.strokes.first().copied()),
            };
            first.map(|stroke| (act, stroke))
        }))
    }
}

/// Сочетания действия по таблице раскладки (`Keymap::table`): в первом его перенастраиваемом
/// контексте.
pub(crate) fn strokes_in(table: &[Bound], act: Act) -> Vec<Stroke> {
    let first = table.iter().find(|bound| bound.act == act && !bound.fixed);
    let context = first.map(|bound| bound.context);

    table
        .iter()
        .filter(|bound| bound.act == act && Some(bound.context) == context)
        .map(|bound| bound.stroke)
        .collect()
}

/// Действие по id файла настроек.
pub(crate) fn act(id: &str) -> Option<Act> {
    Act::ALL.iter().copied().find(|act| act.id() == id)
}

/// Значение `key.*`: сочетания через ", " в каноническом виде; `none` - без сочетаний.
pub(crate) fn write(strokes: &[Stroke]) -> String {
    if strokes.is_empty() {
        return NONE.to_owned();
    }
    let names: Vec<String> = strokes.iter().map(|stroke| stroke.file_name()).collect();

    names.join(", ")
}

/// Разбирает значение `key.*`; ошибка - часть, которую не удалось понять. Регистр и порядок
/// модификаторов не важны.
pub(crate) fn parse(value: &str) -> Result<Vec<Stroke>, String> {
    if value.trim().eq_ignore_ascii_case(NONE) {
        return Ok(Vec::new());
    }
    let mut strokes = Vec::new();
    for piece in value.split(',').map(str::trim) {
        let stroke = stroke(piece).ok_or_else(|| piece.to_owned())?;
        if !strokes.contains(&stroke) {
            strokes.push(stroke);
        }
    }

    Ok(strokes)
}

/// Одно сочетание вида `Ctrl+Shift+D`.
fn stroke(piece: &str) -> Option<Stroke> {
    let mut parts: Vec<&str> = piece.split('+').map(str::trim).collect();
    let key = KeyName::from_file_name(parts.pop()?)?;
    let mut mods = Mods::NONE;
    for part in parts {
        let (named, _) = Mods::NAMES
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(part))?;
        mods = mods.with(*named);
    }

    Some(Stroke::new(mods, key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_ui::keys::{Group, KeyName::*};

    fn ctrl(letter: u8) -> Stroke {
        Stroke::new(Mods::CTRL, Letter(letter))
    }

    #[test]
    fn registry_is_consistent() {
        let mut ids: Vec<&str> = Act::ALL.iter().map(|act| act.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), Act::ALL.len());
        for &act in Act::ALL {
            let (group, name) = act.id().split_once('.').unwrap();
            assert!(!group.is_empty() && !name.is_empty(), "{act:?}");
            assert!(!act.name().is_empty() && !act.group().name().is_empty());
            assert!(
                DEFAULTS.iter().any(|row| row.act == act),
                "{act:?} без строки"
            );
            let rows = DEFAULTS.iter().filter(|row| row.act == act && !row.fixed);
            assert!(rows.count() <= 1, "{act:?}");
            assert_eq!(
                act.group() == Group::Fixed,
                changeable(act).is_none(),
                "{act:?}"
            );
        }
        let keymap = Keymap::default();
        assert_eq!(keymap.collisions(), []);
        // Умолчания не нарушают запретов назначения: каждое назначается заново.
        for row in DEFAULTS.iter().filter(|row| !row.fixed) {
            let mut fresh = Keymap::default();
            assert_eq!(
                fresh.set(row.act, row.strokes.to_vec()),
                Ok(()),
                "{:?}",
                row.act
            );
        }
        // Перекрытия в умолчаниях - только подсказка параметров и дополнение над редактором.
        for (context, stroke, near, far) in keymap.overlaps() {
            let allowed = matches!(context, Context::Signature | Context::Completion)
                && matches!(
                    far,
                    Act::CaretUp
                        | Act::CaretDown
                        | Act::CaretPageUp
                        | Act::CaretPageDown
                        | Act::EditIndent
                        | Act::EditNewline
                );
            assert!(allowed, "{context:?} {stroke}: {near:?} над {far:?}");
        }
    }

    #[test]
    fn values_are_written_and_read_back() {
        for key in KeyName::all() {
            let strokes = vec![
                Stroke::new(Mods::CTRL.with(Mods::SUPER), key),
                Stroke::new(Mods::NONE, key),
            ];
            assert_eq!(parse(&write(&strokes)), Ok(strokes), "{key:?}");
        }
        assert_eq!(
            write(&[ctrl(b'D'), Stroke::new(Mods::ALT, Comma)]),
            "Ctrl+D, Alt+Comma"
        );
        assert_eq!(
            write(&[Stroke::new(Mods(15), F(5))]),
            "Ctrl+Alt+Shift+Super+F5"
        );
        assert_eq!(
            parse("shift+CTRL+d, alt+s"),
            Ok(vec![
                Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D')),
                Stroke::new(Mods::ALT, Letter(b'S'))
            ])
        );
        assert_eq!(parse("Ctrl+Comma, Alt+S").unwrap().len(), 2);
        assert_eq!(parse("None"), Ok(Vec::new()));
        assert_eq!(parse("Ctrl+,"), Err("Ctrl+".into()));
        assert_eq!(parse("Ctrl+Д"), Err("Ctrl+Д".into()));
        assert_eq!(parse("Hyper+D"), Err("Hyper+D".into()));
        assert_eq!(parse("Ctrl+D,"), Err(String::new()));
        assert_eq!(Stroke::new(Mods::CTRL, Comma).to_string(), "Ctrl+,");
        assert_eq!(
            Stroke::new(Mods::ALT.with(Mods::SHIFT), Left).to_string(),
            "Alt+Shift+←"
        );
        assert_eq!(Stroke::new(Mods::NONE, NumAdd).to_string(), "Num+");
    }

    #[test]
    fn find_prefers_exact_strokes_then_the_closest_held_modifiers() {
        let keymap = Keymap::default();
        let editor = [Context::Editor, Context::Global];
        assert_eq!(keymap.find(ctrl(b'D'), &editor), Some(Act::EditDuplicate));
        // Лишние модификаторы не мешают: Ctrl+Shift+D дублирует, Shift+Enter - новая строка.
        let shifted = Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D'));
        assert_eq!(keymap.find(shifted, &editor), Some(Act::EditDuplicate));
        assert_eq!(
            keymap.find(Stroke::new(Mods::SHIFT, Enter), &editor),
            Some(Act::EditNewline)
        );
        // Точное совпадение важнее: Ctrl+Shift+Z - повтор, а не отмена.
        let redo = Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'Z'));
        assert_eq!(keymap.find(redo, &editor), Some(Act::EditRedo));
        // Из нестрогих - с наибольшим числом совпавших: Ctrl+Alt+Shift+Z - повтор.
        let all = Stroke::new(Mods(7), Letter(b'Z'));
        assert_eq!(keymap.find(all, &editor), Some(Act::EditRedo));
        assert_eq!(keymap.find(ctrl(b'Q'), &editor), None);
        // Ближний контекст важнее: ↑ при подсказке параметров - перегрузка.
        let up = Stroke::new(Mods::NONE, Up);
        let signature = [Context::Signature, Context::Editor, Context::Global];
        assert_eq!(keymap.find(up, &signature), Some(Act::SignaturePrev));
        assert_eq!(keymap.find(up, &editor), Some(Act::CaretUp));
        assert!(
            keymap
                .same(Stroke::new(Mods::NONE, Enter))
                .contains(&(Act::ListAccept, Context::Tree))
        );
    }

    #[test]
    fn overrides_take_strokes_from_defaults_and_refuse_what_they_cannot() {
        let mut keymap = Keymap::default();
        let alt_d = Stroke::new(Mods::ALT, Letter(b'D'));
        assert_eq!(keymap.set(Act::EditDuplicate, vec![alt_d]), Ok(()));
        let editor = [Context::Editor, Context::Global];
        assert_eq!(keymap.find(ctrl(b'D'), &editor), None);
        assert_eq!(keymap.find(alt_d, &editor), Some(Act::EditDuplicate));
        assert!(keymap.changed(Act::EditDuplicate));
        // Пользовательское снимает умолчание другого действия в том же контексте.
        assert_eq!(keymap.set(Act::CodeSignature, vec![ctrl(b'B')]), Ok(()));
        assert_eq!(keymap.strokes(Act::CodeDefinition), []);
        assert_eq!(keymap.labels().get(Act::CodeDefinition), "");
        assert_eq!(keymap.labels().get(Act::CodeSignature), "Ctrl+B");
        assert_eq!(keymap.collisions(), []);
        // Два пользовательских в одном контексте - столкновение, работает первое.
        assert_eq!(
            keymap.set(Act::ViewWrap, vec![alt_d]),
            Err(Refusal::Collision {
                stroke: alt_d,
                context: Context::Editor,
                first: Act::EditDuplicate
            })
        );
        // Соседние контексты не мешают друг другу: Alt+D в дереве свободно.
        assert_eq!(keymap.set(Act::TreeNewFolder, vec![alt_d]), Ok(()));
        // Неизменяемое в том же контексте - отказ, во вложенном - перекрытие.
        let ctrl_left = Stroke::new(Mods::CTRL, Left);
        assert_eq!(
            keymap.set(Act::TreeNewFile, vec![Stroke::new(Mods::NONE, Left)]),
            Err(Refusal::Locked(
                Stroke::new(Mods::NONE, Left),
                Context::Tree
            ))
        );
        assert_eq!(keymap.set(Act::FileSave, vec![ctrl_left]), Ok(()));
        let overlap = (
            Context::Prompt,
            ctrl_left,
            Act::CaretWordLeft,
            Act::FileSave,
        );
        assert!(keymap.overlaps().contains(&overlap));
        assert!(keymap.overlaps().contains(&(
            Context::Editor,
            ctrl_left,
            Act::CaretWordLeft,
            Act::FileSave
        )));
        // Esc - всегда отмена; буква без Ctrl набирает текст; неизменяемое не назначается.
        let esc = Stroke::new(Mods::NONE, Esc);
        assert_eq!(
            keymap.set(Act::ViewZoomIn, vec![esc]),
            Err(Refusal::Locked(esc, Context::Viewer))
        );
        let q = Stroke::new(Mods::SHIFT, Letter(b'Q'));
        assert_eq!(
            keymap.set(Act::FindFile, vec![q]),
            Err(Refusal::Types(q, Context::Global))
        );
        assert_eq!(keymap.set(Act::ViewZoomIn, vec![q]), Ok(()));
        assert_eq!(
            keymap.set(Act::ListUp, vec![q]),
            Err(Refusal::Fixed(Act::ListUp))
        );
        // Список, равный умолчанию, снимает переопределение.
        assert_eq!(keymap.set(Act::EditDuplicate, vec![ctrl(b'D')]), Ok(()));
        assert!(!keymap.changed(Act::EditDuplicate));
        assert_eq!(act("edit.duplicate"), Some(Act::EditDuplicate));
        assert_eq!(act("edit.nope"), None);
    }
}
