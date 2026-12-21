//! Отслеживаемое состояние: `&mut` к единице метит экземпляры, которые она питает.

use std::collections::BTreeMap;

use super::{
    Component, Cx, panic_injection,
    published::{TrackingReader, ViewId, ViewType, ViewValue},
};

/// Единица состояния: чья она и какие экземпляры питает; выводит `feeds!`.
pub trait TrackedState: Sized + 'static {
    type Owner: Component;
    type Id: Ord + Clone;

    fn affected_views(id: &Self::Id, out: &mut dyn FnMut(ViewId));
}

/// Вид экземпляра семейства `K`: функция единицы и прочитанного чужого.
pub trait ComputeView<K: ViewType>: TrackedState {
    fn compute_view(&self, id: &Self::Id, seen: &mut TrackingReader) -> K::Value;
}

/// Виды компонента по экземпляру; выводит `feeds!`.
pub trait ViewSource {
    /// Вид экземпляра `key`; `None` - единицы нет.
    fn compute_view(&self, key: &ViewId, seen: &mut TrackingReader) -> Option<ViewValue>;
    /// Экземпляры всех единиц.
    fn view_ids(&self, out: &mut dyn FnMut(ViewId));
}

pub struct TrackedMap<T: TrackedState>(BTreeMap<T::Id, T>);

impl<T: TrackedState> Default for TrackedMap<T> {
    fn default() -> Self {
        TrackedMap(BTreeMap::new())
    }
}

impl<T: TrackedState> TrackedMap<T> {
    /// Единицы, которые есть у компонента с начала: их экземпляры публикует старт исполнителя.
    pub fn with_initial(units: impl IntoIterator<Item = (T::Id, T)>) -> Self {
        TrackedMap(units.into_iter().collect())
    }

    pub fn get(&self, id: &T::Id) -> Option<&T> {
        self.0.get(id)
    }

    /// Id всех единиц - копией: перебор с правкой.
    pub fn ids(&self) -> Vec<T::Id> {
        self.0.keys().cloned().collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&T::Id, &T)> {
        self.0.iter()
    }

    pub fn get_mut(&mut self, id: &T::Id, cx: &mut Cx<T::Owner>) -> Option<&mut T> {
        panic_injection::checkpoint();
        let unit = self.0.get_mut(id)?;
        T::affected_views(id, &mut |key| cx.touch(key));

        Some(unit)
    }

    pub fn insert(&mut self, id: T::Id, unit: T, cx: &mut Cx<T::Owner>) -> Option<T> {
        panic_injection::checkpoint();
        T::affected_views(&id, &mut |key| cx.touch(key));

        self.0.insert(id, unit)
    }

    pub fn remove(&mut self, id: &T::Id, cx: &mut Cx<T::Owner>) -> Option<T> {
        panic_injection::checkpoint();
        let unit = self.0.remove(id)?;
        T::affected_views(id, &mut |key| cx.touch(key));

        Some(unit)
    }

    /// Та же единица под id `new`; прежняя единица `new` выброшена. `None` - единицы `old` нет.
    pub fn rename(&mut self, old: &T::Id, new: T::Id, cx: &mut Cx<T::Owner>) -> Option<&mut T> {
        panic_injection::checkpoint();
        let unit = self.0.remove(old)?;
        T::affected_views(old, &mut |key| cx.touch(key));
        T::affected_views(&new, &mut |key| cx.touch(key));

        Some(self.0.entry(new).insert_entry(unit).into_mut())
    }
}

/// Какие единицы компонента какие экземпляры питают. Запись экземпляра - и образец, и значение:
/// `id` в ней - id единицы; значение, которое образцом не написать, - после `=`.
macro_rules! views_from_state {
    (@value ($($shape:tt)+) $value:expr) => { $value };
    (@value ($($shape:tt)+)) => { $($shape)+ };
    ($owner:ident { $(
        $field:ident: $unit:ident[$id:ident: $idty:ty] => { $($family:ident($($shape:tt)+) $(= $value:expr)?),+ $(,)? }
    )* }) => {
        $(
            impl $crate::exec::TrackedState for $unit {
                type Owner = $owner;
                type Id = $idty;

                fn affected_views(id: &$idty, out: &mut dyn FnMut($crate::exec::ViewId)) {
                    $({
                        let $id = id.clone();
                        let _ = &$id;
                        out($crate::exec::ViewId::$family(
                            $crate::exec::views_from_state!(@value ($($shape)+) $($value)?)
                        ));
                    })+
                }
            }

            $(const _: () = {
                const fn permitted<K: $crate::exec::ViewType, C>()
                where
                    K::Publisher: $crate::exec::CanBePublishedBy<C>,
                {
                }
                permitted::<$family, $owner>();
            };)+
        )*

        impl $crate::exec::ViewSource for $owner {
            fn compute_view(
                &self,
                key: &$crate::exec::ViewId,
                seen: &mut $crate::exec::TrackingReader,
            ) -> Option<$crate::exec::ViewValue> {
                let _ = &seen;
                // Экземпляру с id `()` образец его не даёт.
                $(
                    let $id = &();
                    let _ = $id;
                )*
                match key {
                    $($(
                        $crate::exec::ViewId::$family($($shape)+) => {
                            let unit = self.$field.get($id)?;
                            let view = <$unit as $crate::exec::ComputeView<$family>>::compute_view(unit, $id, seen);

                            Some($crate::exec::ViewValue::$family(view))
                        }
                    )+)*
                    _ => None,
                }
            }

            fn view_ids(&self, out: &mut dyn FnMut($crate::exec::ViewId)) {
                let _ = &out;
                $(for (id, _) in self.$field.iter() {
                    <$unit as $crate::exec::TrackedState>::affected_views(id, out);
                })*
            }
        }
    };
}

pub(crate) use views_from_state;
