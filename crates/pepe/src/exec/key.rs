//! Опубликованное: семейства экземпляров, их версии и чтение.

use std::{collections::BTreeMap, fmt::Debug, marker::PhantomData};

use super::{
    Component, Part, fuse,
    input::{Mods, Source},
    view::{AreaRef, FIRST, Held, Hot, Place, PlaceId, PlaceView},
};
use crate::list::Style;
use pepe_ui::draw::{Fonts, Look, USUAL};

/// Семейство публикует один компонент `C`.
pub struct One<C>(PhantomData<fn(C)>);

/// Экземпляры семейства публикуют многие; чей экземпляр, говорит его id.
pub struct Many;

/// Семейство публикует исполнитель.
pub struct ByExec;

/// Кто публикует экземпляр `Id`; `None` - исполнитель.
pub trait Publisher<Id> {
    fn part(id: &Id) -> Option<Part>;
}

impl<C: Component, Id> Publisher<Id> for One<C> {
    fn part(_: &Id) -> Option<Part> {
        Some(C::PART)
    }
}

impl<Id: Owned> Publisher<Id> for Many {
    fn part(id: &Id) -> Option<Part> {
        Some(id.part())
    }
}

impl<Id> Publisher<Id> for ByExec {
    fn part(_: &Id) -> Option<Part> {
        None
    }
}

/// Id экземпляра семейства многих публикующих.
pub trait Owned {
    fn part(&self) -> Part;
}

/// Компоненту `C` можно питать семейство.
pub trait Permits<C> {}

impl<C> Permits<C> for One<C> {}
impl<C> Permits<C> for Many {}

pub trait Key: Sized + 'static {
    type Pub: Publisher<Self::Id>;
    type Id: Ord + Clone + Debug;
    type Value: PartialEq + Debug;
}

/// Место семейства в опубликованном; выводит `list::families!`.
pub trait Stored: Key {
    fn table(published: &Published) -> &Table<Self>;
    fn key(id: &Self::Id) -> KeyRef;
    const FAMILY: Family;
}

struct Slot<V> {
    value: V,
    version: u64,
}

pub struct Table<K: Key>(BTreeMap<K::Id, Slot<K::Value>>);

/// Что сделала публикация экземпляра.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Put {
    Same,
    Changed,
    /// Экземпляр появился или исчез: сменился и список семейства.
    Listed,
}

impl<K: Key> Table<K> {
    fn put(&mut self, id: &K::Id, value: Option<K::Value>, next: &mut u64) -> Put {
        let Some(value) = value else {
            if self.0.remove(id).is_none() {
                return Put::Same;
            }
            *next += 1;

            return Put::Listed;
        };
        match self.0.get_mut(id) {
            Some(slot) if slot.value == value => return Put::Same,
            Some(slot) => {
                *next += 1;
                (slot.value, slot.version) = (value, *next);
                return Put::Changed;
            }
            None => {}
        }
        *next += 1;
        let version = *next;
        self.0.insert(id.clone(), Slot { value, version });

        Put::Listed
    }
}

macro_rules! declare {
    ($($(#[$on:meta])? $name:ident: $field:ident = $path:path;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Family { $($(#[$on])? $name,)+ }

        impl Family {
            pub const ALL: &[Family] = &[$($(#[$on])? Family::$name,)+];
        }

        /// Экземпляр семейства.
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum KeyRef { $($(#[$on])? $name(<$path as Key>::Id),)+ }

        /// Посчитанный вид экземпляра.
        #[derive(Debug)]
        pub enum Value { $($(#[$on])? $name(<$path as Key>::Value),)+ }

        /// Всё опубликованное; версии всех экземпляров - из одного счётчика.
        pub struct Published {
            $($(#[$on])? $field: Table<$path>,)+
            version: u64,
        }

        impl Published {
            pub(super) fn new() -> Self {
                Published { $($(#[$on])? $field: Table(BTreeMap::new()),)+ version: 0 }
            }

            pub(super) fn put(&mut self, key: &KeyRef, value: Option<Value>) -> Put {
                match (key, value) {
                    $(
                        $(#[$on])?
                        (KeyRef::$name(id), None) => self.$field.put(id, None, &mut self.version),
                        $(#[$on])?
                        (KeyRef::$name(id), Some(Value::$name(value))) => {
                            self.$field.put(id, Some(value), &mut self.version)
                        }
                    )+
                    (key, _) => unreachable!("вид другого семейства у {key:?}"),
                }
            }

            /// Живые экземпляры семейства.
            pub(super) fn all(&self, family: Family) -> Vec<KeyRef> {
                match family {
                    $($(#[$on])? Family::$name => self.$field.0.keys().cloned().map(KeyRef::$name).collect(),)+
                }
            }

            /// Живые экземпляры, которые опубликовал `part`.
            pub(super) fn of(&self, part: Part) -> Vec<KeyRef> {
                let mut all = Vec::new();
                $($(#[$on])? all.extend(self.$field.0.keys().cloned().map(KeyRef::$name));)+
                all.retain(|key| key.part() == Some(part));

                all
            }
        }

        impl KeyRef {
            pub fn family(&self) -> Family {
                match self { $($(#[$on])? KeyRef::$name(_) => Family::$name,)+ }
            }

            /// Кто публикует экземпляр.
            pub fn part(&self) -> Option<Part> {
                match self {
                    $($(#[$on])? KeyRef::$name(id) => <<$path as Key>::Pub as Publisher<_>>::part(id),)+
                }
            }
        }

        $($(#[$on])?
        impl Stored for $path {
            const FAMILY: Family = Family::$name;

            fn table(published: &Published) -> &Table<Self> {
                &published.$field
            }

            fn key(id: &Self::Id) -> KeyRef {
                KeyRef::$name(id.clone())
            }
        })+
    };
}

crate::list::families!(declare);

impl Published {
    /// Номер последней публикации: сменился - что-то опубликовано.
    pub(super) fn last(&self) -> u64 {
        self.version
    }
}

/// Чтение опубликованного. Ссылки живут столько, сколько доставка, а не столько, сколько `Seen`.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub(super) published: &'a Published,
    pub(super) fonts: &'a Fonts,
}

impl<'a> Seen<'a> {
    pub fn see<K: Stored>(&self, id: &K::Id) -> Option<&'a K::Value> {
        fuse::tick();

        K::table(self.published).0.get(id).map(|slot| &slot.value)
    }

    pub fn ids<K: Stored>(&self) -> impl Iterator<Item = &'a K::Id> + use<'a, K> {
        fuse::tick();

        K::table(self.published).0.keys()
    }

    pub fn version<K: Stored>(&self, id: &K::Id) -> Option<u64> {
        fuse::tick();

        K::table(self.published).0.get(id).map(|slot| slot.version)
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.fonts
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn look(&self) -> &'a Look {
        self.see::<Style>(&()).map_or(&USUAL, |look| look)
    }

    /// Место области `area` под указателем.
    pub fn hot(&self, area: &AreaRef) -> Option<Source> {
        let (over, source) = self.see::<Hot>(&())?.over.as_ref()?;

        (over == area).then_some(*source)
    }

    /// Место области `area`, за которое её держит указатель.
    pub fn grabbed(&self, area: &AreaRef) -> Option<Source> {
        let (held, source) = self.see::<Hot>(&())?.held.as_ref()?;

        (held == area).then_some(*source)
    }

    /// Зажаты ли модификаторы `mods`.
    pub fn held(&self, mods: Mods) -> bool {
        self.see::<Held>(&()).is_some_and(|held| held.has(mods))
    }

    /// Непустое место области `area` и кто его дал; из нескольких - то, что поверх.
    pub fn place(&self, area: &AreaRef) -> Option<(&'a AreaRef, &'a PlaceView)> {
        fuse::tick();
        let from = PlaceId {
            area: area.clone(),
            by: FIRST,
        };
        let mut places = Place::table(self.published).0.range(from..);
        let mut found = None;
        while let Some((id, slot)) = places.next().filter(|(id, _)| id.area == *area) {
            if slot.value.rect.is_empty() {
                continue;
            }
            if slot.value.over {
                return Some((&id.by, &slot.value));
            }
            found = found.or(Some((&id.by, &slot.value)));
        }

        found
    }
}

/// Что прочёл вид экземпляра.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Read {
    One(KeyRef),
    List(Family),
    /// Место области, кто бы его ни дал.
    Place(AreaRef),
}

/// Чтение опубликованного видом: прочитанное записано.
pub struct Reader<'a> {
    pub(super) seen: Seen<'a>,
    pub(super) reads: Vec<Read>,
}

impl<'a> Reader<'a> {
    /// Чтение без записи: для того, что уже прочитано через `self`.
    pub fn seen(&self) -> Seen<'a> {
        self.seen
    }

    pub fn see<K: Stored>(&mut self, id: &K::Id) -> Option<&'a K::Value> {
        self.reads.push(Read::One(K::key(id)));

        self.seen.see::<K>(id)
    }

    pub fn ids<K: Stored>(&mut self) -> impl Iterator<Item = &'a K::Id> + use<'a, K> {
        self.reads.push(Read::List(K::FAMILY));

        self.seen.ids::<K>()
    }

    pub fn place(&mut self, area: &AreaRef) -> Option<(&'a AreaRef, &'a PlaceView)> {
        self.reads.push(Read::Place(area.clone()));

        self.seen.place(area)
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.seen.fonts
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn look(&mut self) -> &'a Look {
        self.see::<Style>(&()).map_or(&USUAL, |look| look)
    }
}
