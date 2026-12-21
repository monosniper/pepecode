//! Опубликованное: семейства экземпляров, их версии и чтение.

use std::{collections::BTreeMap, fmt::Debug, marker::PhantomData};

use super::{
    Component, ComponentId,
    input::{InputSource, Mods},
    panic_injection,
    view::{AreaRef, HeldModifiers, MIN_AREA_REF, Place, PlaceId, PlaceView, PointerTarget},
};
use crate::registry::Style;
use pepe_ui::draw::{Fonts, USUAL, UiStyle};

/// Семейство публикует один компонент `C`.
pub struct SinglePublisher<C>(PhantomData<fn(C)>);

/// Экземпляры семейства публикуют многие; чей экземпляр, говорит его id.
pub struct AnyPublisher;

/// Семейство публикует исполнитель.
pub struct ExecPublisher;

/// Кто публикует экземпляр `Id`; `None` - исполнитель.
pub trait PublisherKind<Id> {
    fn publisher(id: &Id) -> Option<ComponentId>;
}

impl<C: Component, Id> PublisherKind<Id> for SinglePublisher<C> {
    fn publisher(_: &Id) -> Option<ComponentId> {
        Some(C::ID)
    }
}

impl<Id: HasPublisher> PublisherKind<Id> for AnyPublisher {
    fn publisher(id: &Id) -> Option<ComponentId> {
        Some(id.publisher())
    }
}

impl<Id> PublisherKind<Id> for ExecPublisher {
    fn publisher(_: &Id) -> Option<ComponentId> {
        None
    }
}

/// Id экземпляра семейства многих публикующих.
pub trait HasPublisher {
    fn publisher(&self) -> ComponentId;
}

/// Компоненту `C` можно питать семейство.
pub trait CanBePublishedBy<C> {}

impl<C> CanBePublishedBy<C> for SinglePublisher<C> {}
impl<C> CanBePublishedBy<C> for AnyPublisher {}

pub trait ViewType: Sized + 'static {
    type Publisher: PublisherKind<Self::Id>;
    type Id: Ord + Clone + Debug;
    type Value: PartialEq + Debug;
}

/// Место семейства в опубликованном; выводит `list::families!`.
pub trait StoredView: ViewType {
    fn table(published: &Published) -> &Table<Self>;
    fn view_id(id: &Self::Id) -> ViewId;
    const VIEW_TYPE: ViewTypeId;
}

struct VersionedValue<V> {
    value: V,
    version: u64,
}

pub struct Table<K: ViewType>(BTreeMap<K::Id, VersionedValue<K::Value>>);

/// Что сделала публикация экземпляра.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum PutResult {
    Unchanged,
    Changed,
    /// Экземпляр появился или исчез: сменился и список семейства.
    AddedOrRemoved,
}

impl<K: ViewType> Table<K> {
    fn put(&mut self, id: &K::Id, value: Option<K::Value>, next: &mut u64) -> PutResult {
        let Some(value) = value else {
            if self.0.remove(id).is_none() {
                return PutResult::Unchanged;
            }
            *next += 1;

            return PutResult::AddedOrRemoved;
        };
        match self.0.get_mut(id) {
            Some(slot) if slot.value == value => return PutResult::Unchanged,
            Some(slot) => {
                *next += 1;
                (slot.value, slot.version) = (value, *next);
                return PutResult::Changed;
            }
            None => {}
        }
        *next += 1;
        let version = *next;
        self.0.insert(id.clone(), VersionedValue { value, version });

        PutResult::AddedOrRemoved
    }
}

macro_rules! declare {
    ($($(#[$on:meta])? $name:ident: $field:ident = $path:path;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum ViewTypeId { $($(#[$on])? $name,)+ }

        impl ViewTypeId {
            pub const ALL: &[ViewTypeId] = &[$($(#[$on])? ViewTypeId::$name,)+];
        }

        /// Экземпляр семейства.
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum ViewId { $($(#[$on])? $name(<$path as ViewType>::Id),)+ }

        /// Посчитанный вид экземпляра.
        #[derive(Debug)]
        pub enum ViewValue { $($(#[$on])? $name(<$path as ViewType>::Value),)+ }

        /// Всё опубликованное; версии всех экземпляров - из одного счётчика.
        pub struct Published {
            $($(#[$on])? $field: Table<$path>,)+
            version: u64,
        }

        impl Published {
            pub(super) fn new() -> Self {
                Published { $($(#[$on])? $field: Table(BTreeMap::new()),)+ version: 0 }
            }

            pub(super) fn put(&mut self, key: &ViewId, value: Option<ViewValue>) -> PutResult {
                match (key, value) {
                    $(
                        $(#[$on])?
                        (ViewId::$name(id), None) => self.$field.put(id, None, &mut self.version),
                        $(#[$on])?
                        (ViewId::$name(id), Some(ViewValue::$name(value))) => {
                            self.$field.put(id, Some(value), &mut self.version)
                        }
                    )+
                    (key, _) => unreachable!("вид другого семейства у {key:?}"),
                }
            }

            /// Живые экземпляры семейства.
            pub(super) fn all(&self, family: ViewTypeId) -> Vec<ViewId> {
                match family {
                    $($(#[$on])? ViewTypeId::$name => self.$field.0.keys().cloned().map(ViewId::$name).collect(),)+
                }
            }

            /// Живые экземпляры, которые опубликовал `part`.
            pub(super) fn published_by(&self, part: ComponentId) -> Vec<ViewId> {
                let mut all = Vec::new();
                $($(#[$on])? all.extend(self.$field.0.keys().cloned().map(ViewId::$name));)+
                all.retain(|key| key.publisher() == Some(part));

                all
            }
        }

        impl ViewId {
            pub fn view_type(&self) -> ViewTypeId {
                match self { $($(#[$on])? ViewId::$name(_) => ViewTypeId::$name,)+ }
            }

            /// Кто публикует экземпляр.
            pub fn publisher(&self) -> Option<ComponentId> {
                match self {
                    $($(#[$on])? ViewId::$name(id) => <<$path as ViewType>::Publisher as PublisherKind<_>>::publisher(id),)+
                }
            }
        }

        $($(#[$on])?
        impl StoredView for $path {
            const VIEW_TYPE: ViewTypeId = ViewTypeId::$name;

            fn table(published: &Published) -> &Table<Self> {
                &published.$field
            }

            fn view_id(id: &Self::Id) -> ViewId {
                ViewId::$name(id.clone())
            }
        })+
    };
}

crate::registry::view_types!(declare);

impl Published {
    /// Номер последней публикации: сменился - что-то опубликовано.
    pub(super) fn version(&self) -> u64 {
        self.version
    }
}

/// Чтение опубликованного. Ссылки живут столько, сколько доставка, а не столько, сколько `Seen`.
#[derive(Clone, Copy)]
pub struct ViewReader<'a> {
    pub(super) published: &'a Published,
    pub(super) fonts: &'a Fonts,
}

impl<'a> ViewReader<'a> {
    pub fn read<K: StoredView>(&self, id: &K::Id) -> Option<&'a K::Value> {
        panic_injection::checkpoint();

        K::table(self.published).0.get(id).map(|slot| &slot.value)
    }

    pub fn ids<K: StoredView>(&self) -> impl Iterator<Item = &'a K::Id> + use<'a, K> {
        panic_injection::checkpoint();

        K::table(self.published).0.keys()
    }

    pub fn version<K: StoredView>(&self, id: &K::Id) -> Option<u64> {
        panic_injection::checkpoint();

        K::table(self.published).0.get(id).map(|slot| slot.version)
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.fonts
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn look(&self) -> &'a UiStyle {
        self.read::<Style>(&()).map_or(&USUAL, |look| look)
    }

    /// Место области `area` под указателем.
    pub fn hovered_source(&self, area: &AreaRef) -> Option<InputSource> {
        let (over, source) = self.read::<PointerTarget>(&())?.hovered.as_ref()?;

        (over == area).then_some(*source)
    }

    /// Место области `area`, за которое её держит указатель.
    pub fn captured_source(&self, area: &AreaRef) -> Option<InputSource> {
        let (held, source) = self.read::<PointerTarget>(&())?.captured.as_ref()?;

        (held == area).then_some(*source)
    }

    /// Зажаты ли модификаторы `mods`.
    pub fn modifiers_held(&self, mods: Mods) -> bool {
        self.read::<HeldModifiers>(&())
            .is_some_and(|held| held.has(mods))
    }

    /// Непустое место области `area` и кто его дал; из нескольких - то, что поверх.
    pub fn place(&self, area: &AreaRef) -> Option<(&'a AreaRef, &'a PlaceView)> {
        panic_injection::checkpoint();
        let from = PlaceId {
            area: area.clone(),
            parent: MIN_AREA_REF,
        };
        let mut places = Place::table(self.published).0.range(from..);
        let mut found = None;
        while let Some((id, slot)) = places.next().filter(|(id, _)| id.area == *area) {
            if slot.value.rect.is_empty() {
                continue;
            }
            if slot.value.on_top {
                return Some((&id.parent, &slot.value));
            }
            found = found.or(Some((&id.parent, &slot.value)));
        }

        found
    }
}

/// Что прочёл вид экземпляра.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Dependency {
    View(ViewId),
    ViewList(ViewTypeId),
    /// Место области, кто бы его ни дал.
    AreaPlace(AreaRef),
}

/// Чтение опубликованного видом: прочитанное записано.
pub struct TrackingReader<'a> {
    pub(super) views: ViewReader<'a>,
    pub(super) dependencies: Vec<Dependency>,
}

impl<'a> TrackingReader<'a> {
    /// Чтение без записи: для того, что уже прочитано через `self`.
    pub fn views(&self) -> ViewReader<'a> {
        self.views
    }

    pub fn read<K: StoredView>(&mut self, id: &K::Id) -> Option<&'a K::Value> {
        self.dependencies.push(Dependency::View(K::view_id(id)));

        self.views.read::<K>(id)
    }

    pub fn ids<K: StoredView>(&mut self) -> impl Iterator<Item = &'a K::Id> + use<'a, K> {
        self.dependencies.push(Dependency::ViewList(K::VIEW_TYPE));

        self.views.ids::<K>()
    }

    pub fn place(&mut self, area: &AreaRef) -> Option<(&'a AreaRef, &'a PlaceView)> {
        self.dependencies.push(Dependency::AreaPlace(area.clone()));

        self.views.place(area)
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.views.fonts
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn look(&mut self) -> &'a UiStyle {
        self.read::<Style>(&()).map_or(&USUAL, |look| look)
    }
}
