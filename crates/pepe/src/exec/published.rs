//! Опубликованное компонентами: типы видов, их значения и версии, чтение видов.

use std::{collections::BTreeMap, fmt::Debug, marker::PhantomData, path::PathBuf};

use super::{
    Component, ComponentId,
    input::{HitSpot, Mods},
    panic_injection,
    view::{
        AreaKey, HeldModifiers, MIN_AREA_KEY, Place, PlaceId, PlaceView, PointerTarget, Project,
        Rect, Window,
    },
};
use crate::registry::Style;
use pepe_ui::draw::{DEFAULT_STYLE, Fonts, PixelRect, UiStyle};

/// Виды типа публикует один компонент `C`.
pub struct SinglePublisher<C>(PhantomData<fn(C)>);

/// Виды типа публикуют многие компоненты; кто именно, говорит id вида.
pub struct AnyPublisher;

/// Виды типа публикует исполнитель.
pub struct ExecPublisher;

/// Кто публикует вид с данным id; `None` - исполнитель.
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

/// Id вида, который публикуют многие компоненты.
pub trait HasPublisher {
    fn publisher(&self) -> ComponentId;
}

/// Разрешение компоненту `C` публиковать виды типа.
pub trait CanBePublishedBy<C> {}

impl<C> CanBePublishedBy<C> for SinglePublisher<C> {}
impl<C> CanBePublishedBy<C> for AnyPublisher {}

pub trait ViewType: Sized + 'static {
    type Publisher: PublisherKind<Self::Id>;
    type Id: Ord + Clone + Debug;
    type Value: PartialEq + Debug;
}

/// Связь типа вида с его таблицей в `Published`. Реализацию выводит `registry::view_types!`.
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

/// Что сделала публикация вида.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum PutResult {
    Unchanged,
    Changed,
    /// Вид появился или исчез, то есть сменился и список видов типа.
    AddedOrRemoved,
}

impl<K: ViewType> Table<K> {
    fn put(&mut self, id: &K::Id, value: Option<K::Value>, last_version: &mut u64) -> PutResult {
        let Some(value) = value else {
            if self.0.remove(id).is_none() {
                return PutResult::Unchanged;
            }
            *last_version += 1;

            return PutResult::AddedOrRemoved;
        };
        match self.0.get_mut(id) {
            Some(versioned) if versioned.value == value => return PutResult::Unchanged,
            Some(versioned) => {
                *last_version += 1;
                (versioned.value, versioned.version) = (value, *last_version);
                return PutResult::Changed;
            }
            None => {}
        }
        *last_version += 1;
        let version = *last_version;
        self.0.insert(id.clone(), VersionedValue { value, version });

        PutResult::AddedOrRemoved
    }
}

impl ViewId {
    /// Вид области, которую рисует её владелец.
    pub(super) fn is_drawn(&self) -> bool {
        matches!(self, ViewId::Area(_))
    }
}

macro_rules! declare {
    ($($(#[$on:meta])? $name:ident: $field:ident = $path:path;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum ViewTypeId { $($(#[$on])? $name,)+ }

        impl ViewTypeId {
            pub const ALL: &[ViewTypeId] = &[$($(#[$on])? ViewTypeId::$name,)+];
        }

        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum ViewId { $($(#[$on])? $name(<$path as ViewType>::Id),)+ }

        /// Значение вида любого типа.
        #[derive(Debug)]
        pub enum ViewValue { $($(#[$on])? $name(<$path as ViewType>::Value),)+ }

        /// Всё опубликованное. Версии всех видов берутся из одного счётчика.
        pub struct Published {
            $($(#[$on])? $field: Table<$path>,)+
            version: u64,
        }

        impl Published {
            pub(super) fn new() -> Self {
                Published { $($(#[$on])? $field: Table(BTreeMap::new()),)+ version: 0 }
            }

            pub(super) fn put(&mut self, view_id: &ViewId, value: Option<ViewValue>) -> PutResult {
                match (view_id, value) {
                    $(
                        $(#[$on])?
                        (ViewId::$name(id), None) => self.$field.put(id, None, &mut self.version),
                        $(#[$on])?
                        (ViewId::$name(id), Some(ViewValue::$name(value))) => {
                            self.$field.put(id, Some(value), &mut self.version)
                        }
                    )+
                    (view_id, _) => unreachable!("вид другого типа у {view_id:?}"),
                }
            }

            /// Все опубликованные виды типа.
            pub(super) fn all(&self, view_type: ViewTypeId) -> Vec<ViewId> {
                match view_type {
                    $($(#[$on])? ViewTypeId::$name => self.$field.0.keys().cloned().map(ViewId::$name).collect(),)+
                }
            }

            pub(super) fn published_by(&self, component: ComponentId) -> Vec<ViewId> {
                let mut view_ids = Vec::new();
                $($(#[$on])? view_ids.extend(self.$field.0.keys().cloned().map(ViewId::$name));)+
                view_ids.retain(|view_id| view_id.publisher() == Some(component));

                view_ids
            }
        }

        impl ViewId {
            pub fn view_type(&self) -> ViewTypeId {
                match self { $($(#[$on])? ViewId::$name(_) => ViewTypeId::$name,)+ }
            }

            /// Компонент, который публикует вид; `None` - исполнитель.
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
    /// Номер последней перемены в опубликованном.
    pub(super) fn version(&self) -> u64 {
        self.version
    }
}

/// Чтение опубликованного. Ссылки действуют до конца доставки, а не пока жив сам `ViewReader`.
#[derive(Clone, Copy)]
pub struct ViewReader<'a> {
    pub(super) published: &'a Published,
    pub(super) fonts: &'a Fonts,
}

impl<'a> ViewReader<'a> {
    pub fn read<K: StoredView>(&self, id: &K::Id) -> Option<&'a K::Value> {
        panic_injection::checkpoint();

        K::table(self.published)
            .0
            .get(id)
            .map(|versioned| &versioned.value)
    }

    pub fn ids<K: StoredView>(&self) -> impl Iterator<Item = &'a K::Id> + use<'a, K> {
        panic_injection::checkpoint();

        K::table(self.published).0.keys()
    }

    pub fn version<K: StoredView>(&self, id: &K::Id) -> Option<u64> {
        panic_injection::checkpoint();

        K::table(self.published)
            .0
            .get(id)
            .map(|versioned| versioned.version)
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.fonts
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn style(&self) -> &'a UiStyle {
        self.read::<Style>(&())
            .map_or(&DEFAULT_STYLE, |style| style)
    }

    /// Корень открытого проекта; `None` - окно без проекта.
    pub fn project(&self) -> Option<&'a PathBuf> {
        self.read::<Project>(&())
            .filter(|root| !root.as_os_str().is_empty())
    }

    /// Что в области `area` под указателем.
    pub fn hovered_spot(&self, area: &AreaKey) -> Option<HitSpot> {
        let (hovered_area, spot) = self.read::<PointerTarget>(&())?.hovered.as_ref()?;

        (hovered_area == area).then_some(*spot)
    }

    /// Место области `area`, за которое указатель её держит.
    pub fn captured_source(&self, area: &AreaKey) -> Option<HitSpot> {
        let (captured_area, spot) = self.read::<PointerTarget>(&())?.captured.as_ref()?;

        (captured_area == area).then_some(*spot)
    }

    pub fn are_modifiers_held(&self, mods: Mods) -> bool {
        self.read::<HeldModifiers>(&())
            .is_some_and(|held_modifiers| held_modifiers.has(mods))
    }

    /// Непустое место области `area` и кто его дал. Из нескольких берётся то, у которого `on_top`,
    /// а без него - первое по порядку.
    pub fn place(&self, area: &AreaKey) -> Option<(&'a AreaKey, &'a PlaceView)> {
        panic_injection::checkpoint();
        let first_id = PlaceId {
            area: area.clone(),
            parent: MIN_AREA_KEY,
        };
        let mut places = Place::table(self.published).0.range(first_id..);
        let mut first_place = None;
        while let Some((id, versioned)) = places.next().filter(|(id, _)| id.area == *area) {
            if versioned.value.rect.is_empty() {
                continue;
            }
            if versioned.value.on_top {
                return Some((&id.parent, &versioned.value));
            }
            first_place = first_place.or(Some((&id.parent, &versioned.value)));
        }

        first_place
    }
}

impl<'a> ViewReader<'a> {
    /// Всё окно; пустой прямоугольник, пока его нет.
    pub fn window_area(&self) -> PixelRect {
        let window = self.read::<Window>(&());

        window.map_or(PixelRect::default(), |window| {
            Rect::new(0.0, 0.0, window.width, window.height).area()
        })
    }

    /// Чтение для расчёта, общего с вычислением вида; прочитанного здесь никто не запоминает.
    pub fn as_tracking(self) -> TrackingReader<'a> {
        TrackingReader {
            views: self,
            dependencies: Vec::new(),
        }
    }
}

/// Что вид прочёл при вычислении: когда оно сменится, вид надо вычислить заново.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Dependency {
    View(ViewId),
    ViewList(ViewTypeId),
    /// Место области, кто бы его ни дал.
    AreaPlace(AreaKey),
}

/// Чтение опубликованного при вычислении вида: запоминает прочитанное.
pub struct TrackingReader<'a> {
    pub(super) views: ViewReader<'a>,
    pub(super) dependencies: Vec<Dependency>,
}

impl<'a> TrackingReader<'a> {
    /// Чтение теми же функциями, которыми вычисляются виды, вне вычисления: запомненное никому не
    /// нужно.
    pub fn untracked(views: ViewReader<'a>) -> Self {
        TrackingReader {
            views,
            dependencies: Vec::new(),
        }
    }

    /// Чтение без запоминания: для того, что уже прочитано через `self`.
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

    pub fn place(&mut self, area: &AreaKey) -> Option<(&'a AreaKey, &'a PlaceView)> {
        self.dependencies.push(Dependency::AreaPlace(area.clone()));

        self.views.place(area)
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.views.fonts
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn style(&mut self) -> &'a UiStyle {
        self.read::<Style>(&())
            .map_or(&DEFAULT_STYLE, |style| style)
    }
}
