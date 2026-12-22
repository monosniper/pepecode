//! Отслеживаемое состояние: взятый на изменение `&mut` помечает виды, которые от состояния зависят,
//! на пересчёт.

use std::collections::BTreeMap;

use super::{
    Component, Cx, panic_injection,
    published::{TrackingReader, ViewId, ViewType, ViewValue},
};

/// Состояние компонента, от которого зависят его виды. Реализацию выводит `views_from_state!`.
pub trait TrackedState: Sized + 'static {
    type Owner: Component;
    type Id: Ord + Clone;

    fn affected_views(id: &Self::Id, out: &mut dyn FnMut(ViewId));
}

/// Вычисляет вид типа `K` по отслеживаемому состоянию и чужим видам.
pub trait ComputeView<K: ViewType>: TrackedState {
    fn compute_view(&self, id: &Self::Id, views: &mut TrackingReader) -> K::Value;
}

/// Вычисляет виды компонента по их `ViewId`. Реализацию выводит `views_from_state!`.
pub trait ViewSource {
    /// Значение вида `view_id`; `None` - состояния для него нет.
    fn compute_view(&self, view_id: &ViewId, views: &mut TrackingReader) -> Option<ViewValue>;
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
    /// Таблица с начальными состояниями. Их виды публикует запуск исполнителя.
    pub fn with_initial(entries: impl IntoIterator<Item = (T::Id, T)>) -> Self {
        TrackedMap(entries.into_iter().collect())
    }

    pub fn get(&self, id: &T::Id) -> Option<&T> {
        self.0.get(id)
    }

    /// Копия всех id: по ней можно идти и менять таблицу.
    pub fn ids(&self) -> Vec<T::Id> {
        self.0.keys().cloned().collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&T::Id, &T)> {
        self.0.iter()
    }

    pub fn get_mut(&mut self, id: &T::Id, cx: &mut Cx<T::Owner>) -> Option<&mut T> {
        panic_injection::checkpoint();
        let state = self.0.get_mut(id)?;
        T::affected_views(id, &mut |view_id| cx.touch(view_id));

        Some(state)
    }

    pub fn insert(&mut self, id: T::Id, state: T, cx: &mut Cx<T::Owner>) -> Option<T> {
        panic_injection::checkpoint();
        T::affected_views(&id, &mut |view_id| cx.touch(view_id));

        self.0.insert(id, state)
    }

    pub fn remove(&mut self, id: &T::Id, cx: &mut Cx<T::Owner>) -> Option<T> {
        panic_injection::checkpoint();
        let state = self.0.remove(id)?;
        T::affected_views(id, &mut |view_id| cx.touch(view_id));

        Some(state)
    }

    /// Переносит состояние под id `new`, а то, что там было, выбрасывает. `None` - состояния `old`
    /// нет.
    pub fn rename(&mut self, old: &T::Id, new: T::Id, cx: &mut Cx<T::Owner>) -> Option<&mut T> {
        panic_injection::checkpoint();
        let state = self.0.remove(old)?;
        T::affected_views(old, &mut |view_id| cx.touch(view_id));
        T::affected_views(&new, &mut |view_id| cx.touch(view_id));

        Some(self.0.entry(new).insert_entry(state).into_mut())
    }
}

/// Объявляет, какие виды от какого состояния компонента зависят. Запись вида служит и образцом, и
/// значением: `id` в ней - id состояния. Если значение образцом не записать, оно пишется после `=`.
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
                view_id: &$crate::exec::ViewId,
                views: &mut $crate::exec::TrackingReader,
            ) -> Option<$crate::exec::ViewValue> {
                let _ = &views;
                // Если id вида `()`, образец ниже не связывает `$id`.
                $(
                    let $id = &();
                    let _ = $id;
                )*
                match view_id {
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
