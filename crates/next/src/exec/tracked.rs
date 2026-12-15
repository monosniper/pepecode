//! Отслеживаемое состояние: `&mut` к единице метит экземпляры, которые она питает.

use std::collections::BTreeMap;

use super::{
    Component, Cx, fuse,
    key::{Key, KeyRef, Reader, Value},
};

/// Единица состояния: чья она и какие экземпляры питает; выводит `feeds!`.
pub trait Unit: Sized + 'static {
    type Owner: Component;
    type Id: Ord + Clone;

    fn feeds(id: &Self::Id, out: &mut dyn FnMut(KeyRef));
}

/// Вид экземпляра семейства `K`: функция единицы и прочитанного чужого.
pub trait View<K: Key>: Unit {
    fn view(&self, id: &Self::Id, seen: &mut Reader) -> K::Value;
}

/// Виды компонента по экземпляру; выводит `feeds!`.
pub trait Publishes {
    /// Вид экземпляра `key`; `None` - единицы нет.
    fn view(&self, key: &KeyRef, seen: &mut Reader) -> Option<Value>;
    /// Экземпляры всех единиц.
    fn keys(&self, out: &mut dyn FnMut(KeyRef));
}

pub struct Tracked<T: Unit>(BTreeMap<T::Id, T>);

impl<T: Unit> Default for Tracked<T> {
    fn default() -> Self {
        Tracked(BTreeMap::new())
    }
}

impl<T: Unit> Tracked<T> {
    /// Единицы, которые есть у компонента с начала: их экземпляры публикует старт исполнителя.
    pub fn starting(units: impl IntoIterator<Item = (T::Id, T)>) -> Self {
        Tracked(units.into_iter().collect())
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
        fuse::tick();
        let unit = self.0.get_mut(id)?;
        T::feeds(id, &mut |key| cx.touch(key));

        Some(unit)
    }

    pub fn insert(&mut self, id: T::Id, unit: T, cx: &mut Cx<T::Owner>) -> Option<T> {
        fuse::tick();
        T::feeds(&id, &mut |key| cx.touch(key));

        self.0.insert(id, unit)
    }

    pub fn remove(&mut self, id: &T::Id, cx: &mut Cx<T::Owner>) -> Option<T> {
        fuse::tick();
        let unit = self.0.remove(id)?;
        T::feeds(id, &mut |key| cx.touch(key));

        Some(unit)
    }

    /// Та же единица под id `new`; прежняя единица `new` выброшена. `None` - единицы `old` нет.
    pub fn rename(&mut self, old: &T::Id, new: T::Id, cx: &mut Cx<T::Owner>) -> Option<&mut T> {
        fuse::tick();
        let unit = self.0.remove(old)?;
        T::feeds(old, &mut |key| cx.touch(key));
        T::feeds(&new, &mut |key| cx.touch(key));

        Some(self.0.entry(new).insert_entry(unit).into_mut())
    }
}

/// Какие единицы компонента какие экземпляры питают. Запись экземпляра - и образец, и значение:
/// `id` в ней - id единицы; значение, которое образцом не написать, - после `=`.
macro_rules! feeds {
    (@value ($($shape:tt)+) $value:expr) => { $value };
    (@value ($($shape:tt)+)) => { $($shape)+ };
    ($owner:ident { $(
        $field:ident: $unit:ident[$id:ident: $idty:ty] => { $($family:ident($($shape:tt)+) $(= $value:expr)?),+ $(,)? }
    )* }) => {
        $(
            impl $crate::exec::Unit for $unit {
                type Owner = $owner;
                type Id = $idty;

                fn feeds(id: &$idty, out: &mut dyn FnMut($crate::exec::KeyRef)) {
                    $({
                        let $id = id.clone();
                        let _ = &$id;
                        out($crate::exec::KeyRef::$family(
                            $crate::exec::feeds!(@value ($($shape)+) $($value)?)
                        ));
                    })+
                }
            }

            $(const _: () = {
                const fn permitted<K: $crate::exec::Key, C>()
                where
                    K::Pub: $crate::exec::Permits<C>,
                {
                }
                permitted::<$family, $owner>();
            };)+
        )*

        impl $crate::exec::Publishes for $owner {
            fn view(
                &self,
                key: &$crate::exec::KeyRef,
                seen: &mut $crate::exec::Reader,
            ) -> Option<$crate::exec::Value> {
                let _ = &seen;
                // Экземпляру с id `()` образец его не даёт.
                $(
                    let $id = &();
                    let _ = $id;
                )*
                match key {
                    $($(
                        $crate::exec::KeyRef::$family($($shape)+) => {
                            let unit = self.$field.get($id)?;
                            let view = <$unit as $crate::exec::View<$family>>::view(unit, $id, seen);

                            Some($crate::exec::Value::$family(view))
                        }
                    )+)*
                    _ => None,
                }
            }

            fn keys(&self, out: &mut dyn FnMut($crate::exec::KeyRef)) {
                let _ = &out;
                $(for (id, _) in self.$field.iter() {
                    <$unit as $crate::exec::Unit>::feeds(id, out);
                })*
            }
        }
    };
}

pub(crate) use feeds;
