//! Отслеживаемое состояние: `&mut` к нему метит виды, которые от него зависят.

use std::collections::BTreeMap;

use super::{
    Component, Cx, panic_injection,
    published::{TrackingReader, ViewId, ViewType, ViewValue},
};

/// Чьё состояние и какие виды от него зависят; выводит `views_from_state!`.
pub trait TrackedState: Sized + 'static {
    type Owner: Component;
    type Id: Ord + Clone;

    fn affected_views(id: &Self::Id, out: &mut dyn FnMut(ViewId));
}

/// Значение вида рода `K`: функция отслеживаемого состояния и прочитанного чужого.
pub trait ComputeView<K: ViewType>: TrackedState {
    fn compute_view(&self, id: &Self::Id, views: &mut TrackingReader) -> K::Value;
}

/// Значения видов компонента по `ViewId`; выводит `views_from_state!`.
pub trait ViewSource {
    /// Значение вида `key`; `None` - такого отслеживаемого состояния нет.
    fn compute_view(&self, key: &ViewId, views: &mut TrackingReader) -> Option<ViewValue>;
    /// Виды всех отслеживаемых состояний.
    fn view_ids(&self, out: &mut dyn FnMut(ViewId));
}

pub struct TrackedMap<T: TrackedState>(BTreeMap<T::Id, T>);

impl<T: TrackedState> Default for TrackedMap<T> {
    fn default() -> Self {
        TrackedMap(BTreeMap::new())
    }
}

impl<T: TrackedState> TrackedMap<T> {
    /// Отслеживаемые состояния, которые есть у компонента с начала: их виды публикует старт
    /// исполнителя.
    pub fn with_initial(entries: impl IntoIterator<Item = (T::Id, T)>) -> Self {
        TrackedMap(entries.into_iter().collect())
    }

    pub fn get(&self, id: &T::Id) -> Option<&T> {
        self.0.get(id)
    }

    /// Id всех отслеживаемых состояний - копией: перебор с правкой.
    pub fn ids(&self) -> Vec<T::Id> {
        self.0.keys().cloned().collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&T::Id, &T)> {
        self.0.iter()
    }

    pub fn get_mut(&mut self, id: &T::Id, cx: &mut Cx<T::Owner>) -> Option<&mut T> {
        panic_injection::checkpoint();
        let state = self.0.get_mut(id)?;
        T::affected_views(id, &mut |key| cx.touch(key));

        Some(state)
    }

    pub fn insert(&mut self, id: T::Id, state: T, cx: &mut Cx<T::Owner>) -> Option<T> {
        panic_injection::checkpoint();
        T::affected_views(&id, &mut |key| cx.touch(key));

        self.0.insert(id, state)
    }

    pub fn remove(&mut self, id: &T::Id, cx: &mut Cx<T::Owner>) -> Option<T> {
        panic_injection::checkpoint();
        let state = self.0.remove(id)?;
        T::affected_views(id, &mut |key| cx.touch(key));

        Some(state)
    }

    /// То же состояние под id `new`; прежнее состояние `new` выброшено. `None` - состояния `old`
    /// нет.
    pub fn rename(&mut self, old: &T::Id, new: T::Id, cx: &mut Cx<T::Owner>) -> Option<&mut T> {
        panic_injection::checkpoint();
        let state = self.0.remove(old)?;
        T::affected_views(old, &mut |key| cx.touch(key));
        T::affected_views(&new, &mut |key| cx.touch(key));

        Some(self.0.entry(new).insert_entry(state).into_mut())
    }
}

/// От каких отслеживаемых состояний компонента зависят какие виды. Запись вида - и образец, и
/// значение: `id` в ней - id состояния; значение, которое образцом не написать, - после `=`.
macro_rules! views_from_state {
    (@value ($($shape:tt)+) $value:expr) => { $value };
    (@value ($($shape:tt)+)) => { $($shape)+ };
    ($owner:ident { $(
        $field:ident: $state:ident[$id:ident: $idty:ty] => { $($view_type:ident($($shape:tt)+) $(= $value:expr)?),+ $(,)? }
    )* }) => {
        $(
            impl $crate::exec::TrackedState for $state {
                type Owner = $owner;
                type Id = $idty;

                fn affected_views(id: &$idty, out: &mut dyn FnMut($crate::exec::ViewId)) {
                    $({
                        let $id = id.clone();
                        let _ = &$id;
                        out($crate::exec::ViewId::$view_type(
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
                permitted::<$view_type, $owner>();
            };)+
        )*

        impl $crate::exec::ViewSource for $owner {
            fn compute_view(
                &self,
                key: &$crate::exec::ViewId,
                views: &mut $crate::exec::TrackingReader,
            ) -> Option<$crate::exec::ViewValue> {
                let _ = &views;
                // Виду с id `()` образец его не даёт.
                $(
                    let $id = &();
                    let _ = $id;
                )*
                match key {
                    $($(
                        $crate::exec::ViewId::$view_type($($shape)+) => {
                            let state = self.$field.get($id)?;
                            let view = <$state as $crate::exec::ComputeView<$view_type>>::compute_view(state, $id, views);

                            Some($crate::exec::ViewValue::$view_type(view))
                        }
                    )+)*
                    _ => None,
                }
            }

            fn view_ids(&self, out: &mut dyn FnMut($crate::exec::ViewId)) {
                let _ = &out;
                $(for (id, _) in self.$field.iter() {
                    <$state as $crate::exec::TrackedState>::affected_views(id, out);
                })*
            }
        }
    };
}

pub(crate) use views_from_state;
