//! Список языков над строкой состояния. Язык, выбранный в нём, действует только у показанного файла
//! и до закрытия, а пункт "Всегда открывать такие файлы как…" ведёт к правилу: в меню выбирают
//! шаблон и где хранить правило, затем в том же списке - язык.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::{
    config::settings::SettingsScope,
    files::untitled::is_untitled,
    infra::util::name,
    lang::file_languages::{AssignedLanguage, FileRule, PatternScope, pattern_like},
};
use pepe_ui::{
    draw::{
        self, DrawList, Icon, UiStyle,
        parts::{
            LanguageListFoot, LanguageListLayout, LanguageListSpot, LanguageListView, Painter,
            RuleMenuLayout, RuleMenuSpot, RuleMenuView, RulePattern, StatusSlot,
        },
    },
    keys::KeyAction,
    text::{Phrase, UiText, shown},
};

use super::{SettingsScreen, SettingsScreenMsg};
use crate::{
    config::msg::ConfigMsg,
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{
            Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, PassThrough,
            PointerCapture, TextInput,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, OpenCause, Place, PlaceView,
            Point, Rect, Window, WindowView,
        },
    },
    panes::view::current_text,
    system::ClipboardRead,
    texts::view::Text,
    widget::{
        concat_actions,
        field::{self, Field, FieldOutcome},
        language_list::{
            FoundLanguages, LanguageGroup, LanguageItem, LanguageList, grouped_languages,
        },
        with_measuring_pen,
    },
};

pub(super) const LANGUAGES_AREA: AreaKey = AreaKey {
    component: ComponentId::SettingsScreen,
    area: AreaId::FileLanguages,
};

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListAccept,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + field::ACTS.len() }>(&[OWN_ACTIONS, field::ACTS]);

/// Место названия языка в строке состояния от правого нижнего угла окна: когда меняется размер окна,
/// оно остаётся у этого угла.
#[derive(Clone, Copy)]
struct ItemPlace {
    right: f64,
    bottom: f64,
    size: (f64, f64),
}

impl ItemPlace {
    fn new(rect: Rect, window: &WindowView) -> Self {
        ItemPlace {
            right: window.width - rect.x,
            bottom: window.height - rect.y,
            size: (rect.width, rect.height),
        }
    }

    fn rect(self, window: &WindowView) -> draw::Rect {
        draw::Rect {
            left: (window.width - self.right) as f32,
            top: (window.height - self.bottom) as i32,
            width: self.size.0 as f32,
            height: self.size.1 as usize,
        }
    }
}

/// Раскрытый список языков файла `path`.
pub(super) struct FileLanguageList {
    path: PathBuf,
    item: ItemPlace,
    list: LanguageList,
    stage: Stage,
    /// Где хранить правило.
    scope: SettingsScope,
}

/// Для чего выбирают язык.
enum Stage {
    /// Только для этого файла; раскрыто ли меню правила и что выбрано клавишами.
    ThisFile {
        is_menu_open: bool,
        selected: KeySelection,
    },
    /// Для правила с этим шаблоном.
    Rule(String),
}

/// Что выбрано клавишами.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KeySelection {
    /// Строка списка.
    Language,
    /// Пункт "Всегда открывать такие файлы как…".
    AlwaysOpenAs,
    /// Шаблон в меню правила.
    Pattern(usize),
}

/// Раскладка списка и меню правила, если оно раскрыто, в точках окна.
struct Layouts {
    list: LanguageListLayout,
    menu: Option<RuleMenuLayout>,
}

impl ComputeView<Area> for FileLanguageList {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            // Повторное нажатие на название языка закрывает список.
            cause: Some(OpenCause {
                action: Action::Menu,
                spot: HitSpot::StatusPart(StatusSlot::Language),
            }),
            takes_focus: true,
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: true,
                above_backdrop: true,
            })
        }
    }
}

impl ComputeView<Place> for FileLanguageList {
    /// Место охватывает и список, и меню правила слева от него.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Window>(&());
        views.read::<Text>(&self.path);
        let views = views.views();
        let Some(layouts) = self.layouts(&views) else {
            return PlaceView::default();
        };
        let list = layouts.list.rect;
        let menu = layouts.menu.map_or(list, |menu| menu.rect);
        let (left, top) = (list.left.min(menu.left), list.top.min(menu.top));
        let bottom = |rect: draw::Rect| rect.top + rect.height as i32;

        Rect::new(
            left.into(),
            top.into(),
            (list.right().max(menu.right()) - left).into(),
            (bottom(list).max(bottom(menu)) - top).into(),
        )
        .into()
    }
}

impl FileLanguageList {
    /// Шаблоны файлов, похожих на этот; у безымянного текста их нет.
    fn patterns(&self, views: &ViewReader) -> Vec<RulePattern> {
        if is_untitled(&self.path) {
            return Vec::new();
        }
        let label = match self.path.extension() {
            Some(_) => UiText::ByExtension,
            None => UiText::ByFileName,
        };
        let root = views.project().map(PathBuf::as_path);
        let pattern = |icon, label, scope| {
            let pattern = pattern_like(&self.path, root, scope)?;

            Some(RulePattern {
                icon,
                label,
                pattern,
            })
        };

        [
            pattern(Icon::File, label, PatternScope::Extension),
            pattern(Icon::Folder, UiText::ByPath, PatternScope::Directory),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn groups(&self) -> Vec<LanguageGroup> {
        let languages = grouped_languages()
            .into_iter()
            .flat_map(|group| group.items);
        let (title, plain_text) = match &self.stage {
            Stage::ThisFile { .. } => (
                Phrase::OnlyThisFile(shown(name(&self.path))).to_string(),
                Some(LanguageItem::PlainText),
            ),
            Stage::Rule(pattern) => (Phrase::AlwaysOpen(shown(pattern)).to_string(), None),
        };

        vec![LanguageGroup {
            title,
            items: plain_text.into_iter().chain(languages).collect(),
            aside: "",
        }]
    }

    /// Нынешний язык файла.
    fn chosen(&self, views: &ViewReader) -> Option<LanguageItem> {
        if let Stage::Rule(_) = self.stage {
            return None;
        }
        let language = views.read::<Text>(&self.path)?.language();

        Some(language.map_or(LanguageItem::PlainText, LanguageItem::Language))
    }

    fn found(&self, views: &ViewReader) -> FoundLanguages {
        self.list.found(&self.groups(), self.chosen(views))
    }

    fn foot(&self, views: &ViewReader) -> LanguageListFoot {
        match self.stage {
            Stage::ThisFile { is_menu_open, .. } if !self.patterns(views).is_empty() => {
                LanguageListFoot::AlwaysOpenAs {
                    is_open: is_menu_open,
                }
            }
            _ => LanguageListFoot::Keys,
        }
    }

    fn layouts(&self, views: &ViewReader) -> Option<Layouts> {
        let item = self.item.rect(views.read::<Window>(&())?);
        let count = self.found(views).count();
        let has_menu = matches!(
            self.stage,
            Stage::ThisFile {
                is_menu_open: true,
                ..
            }
        );

        Some(with_measuring_pen(
            views.style(),
            views.fonts(),
            |painter| {
                let list = LanguageListLayout::above(painter, item, count);
                let patterns = (self.patterns(views).len(), self.selected_pattern());
                let menu = has_menu.then(|| RuleMenuLayout::new(painter, list.rect, patterns));

                Layouts { list, menu }
            },
        ))
    }

    /// Даёт `show` содержимое списка и меню правила.
    fn with_views<R>(
        &self,
        now: Instant,
        views: &ViewReader,
        show: impl FnOnce(&LanguageListView, &RuleMenuView) -> R,
    ) -> R {
        let (found, patterns) = (self.found(views), self.patterns(views));
        let selection = match self.stage {
            Stage::ThisFile { selected, .. } => selected,
            Stage::Rule(_) => KeySelection::Language,
        };
        let selected = (selection == KeySelection::Language).then(|| self.list.selected());
        let mut list = (self.list).view(&found, (selected, self.foot(views)), now);
        list.has_checks = matches!(self.stage, Stage::ThisFile { .. });
        let menu = RuleMenuView {
            patterns: &patterns,
            selected: match selection {
                KeySelection::Pattern(index) => Some(index),
                _ => None,
            },
            is_for_project: (views.project()).map(|_| self.scope == SettingsScope::Project),
        };

        show(&list, &menu)
    }

    /// Выбранный клавишами шаблон меню правила.
    fn selected_pattern(&self) -> Option<usize> {
        match self.stage {
            Stage::ThisFile {
                selected: KeySelection::Pattern(index),
                ..
            } => Some(index),
            _ => None,
        }
    }

    /// Чьим будет правило: без проекта - только общим.
    fn rule_scope(&self, views: &ViewReader) -> SettingsScope {
        match views.project() {
            Some(_) => self.scope,
            None => SettingsScope::User,
        }
    }
}

impl SettingsScreen {
    /// Открывает список языков показанного файла `path` над его языком в строке состояния, который
    /// стоит на месте `item`.
    pub(super) fn open_languages(&mut self, path: PathBuf, item: Rect, cx: &mut Cx<Self>) {
        let Some(window) = cx.read::<Window>(&()) else {
            return;
        };
        let mut list = FileLanguageList {
            path,
            item: ItemPlace::new(item, window),
            list: LanguageList::default(),
            stage: Stage::ThisFile {
                is_menu_open: false,
                selected: KeySelection::Language,
            },
            scope: SettingsScope::Project,
        };
        self.reset_list(&mut list, cx);
        self.file_language.insert((), list, cx);
    }

    /// Начинает список заново: поиск пуст, выбран нынешний язык.
    fn reset_list(&self, list: &mut FileLanguageList, cx: &Cx<Self>) {
        let views = cx.views();
        let (groups, chosen) = (list.groups(), list.chosen(&views));
        list.list = LanguageList::default();
        let page = list.layouts(&views).map_or(1, |layouts| layouts.list.page);
        list.list = LanguageList::new(&groups, chosen, (page, cx.now));
    }

    fn close_languages(&mut self, cx: &mut Cx<Self>) {
        self.file_language.remove(&(), cx);
    }

    /// Файл, для которого открыт список, больше не показан: выбирать не для чего.
    pub(super) fn sync_languages(&mut self, cx: &mut Cx<Self>) {
        let shown = current_text(&cx.views());
        if (self.file_language.get(&())).is_some_and(|list| shown != Some(&list.path)) {
            self.close_languages(cx);
        }
    }

    /// Выбирает язык в строке `row`: для файла или для правила.
    fn choose_file_language(&mut self, row: usize, cx: &mut Cx<Self>) {
        let views = cx.views();
        let Some(list) = self.file_language.get(&()) else {
            return;
        };
        let Some(item) = list.found(&views).item(row) else {
            return;
        };
        let path = list.path.clone();
        let msg = match (&list.stage, item) {
            (Stage::ThisFile { .. }, LanguageItem::Language(language)) => {
                ConfigMsg::ChooseLanguage(path, AssignedLanguage::Language(language, None))
            }
            (Stage::ThisFile { .. }, _) => {
                ConfigMsg::ChooseLanguage(path, AssignedLanguage::PlainText)
            }
            (Stage::Rule(pattern), LanguageItem::Language(language)) => ConfigMsg::AddRuleForFile {
                scope: list.rule_scope(&views),
                rule: FileRule::new(pattern, language, None),
                path,
            },
            (Stage::Rule(_), _) => return,
        };
        self.close_languages(cx);
        cx.send(msg);
    }

    /// Шаблон правила выбран: дальше в том же списке выбирают язык.
    fn choose_pattern(&mut self, index: usize, cx: &mut Cx<Self>) {
        let patterns = (self.file_language.get(&())).map(|list| list.patterns(&cx.views()));
        let Some(pattern) = patterns.and_then(|patterns| patterns.into_iter().nth(index)) else {
            return;
        };
        if let Some(mut list) = self.file_language.remove(&(), cx) {
            list.stage = Stage::Rule(pattern.pattern);
            self.reset_list(&mut list, cx);
            self.file_language.insert((), list, cx);
        }
    }

    fn set_rule_menu(&mut self, is_open: bool, selection: KeySelection, cx: &mut Cx<Self>) {
        if let Some(list) = self.file_language.get_mut(&(), cx)
            && let Stage::ThisFile {
                is_menu_open,
                selected,
            } = &mut list.stage
        {
            (*is_menu_open, *selected) = (is_open, selection);
        }
    }

    fn query_changed(&mut self, cx: &mut Cx<Self>) {
        self.set_rule_menu(false, KeySelection::Language, cx);
        let views = cx.views();
        if let Some(list) = self.file_language.get_mut(&(), cx) {
            let found = list.found(&views);
            list.list.query_changed(&found);
        }
    }

    pub(super) fn languages_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.languages_action(action, cx),
            Input::Text(text) => self.type_in_languages(&text, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => self.press_languages(spot, (at, clicks), cx),
            Input::Drag { at, .. } => self.drag_in_languages(at, cx),
            Input::Wheel { delta, phase, .. } => {
                let (views, now) = (cx.views(), cx.now);
                let line_height = cx.style().line() as f64;
                if let Some(list) = self.file_language.get_mut(&(), cx) {
                    let page = list.layouts(&views).map_or(1, |layouts| layouts.list.page);
                    let count = list.found(&views).count();
                    (list.list).wheel((delta, phase), line_height, count, (page, now));
                }
            }
            Input::Close => self.close_languages(cx),
            _ => {}
        }
    }

    fn type_in_languages(&mut self, text: &TextInput, cx: &mut Cx<Self>) {
        let list = self.file_language.get_mut(&(), cx);
        let outcome = list.map(|list| list.list.field_mut().insert_typed(text));
        if outcome == Some(FieldOutcome::Edited) {
            self.query_changed(cx);
        }
    }

    /// Вставляет в поле прочитанное из буфера обмена, если список ещё открыт у файла `path`.
    pub(super) fn language_pasted(
        &mut self,
        path: &Path,
        clipboard: ClipboardRead,
        cx: &mut Cx<Self>,
    ) {
        if (self.file_language.get(&())).is_none_or(|list| list.path != path) {
            return;
        }
        match clipboard {
            Ok(Some(content)) => {
                if let Some(list) = self.file_language.get_mut(&(), cx) {
                    list.list.field_mut().paste(&content.text);
                }
                self.query_changed(cx);
            }
            Ok(None) => {}
            Err(error) => {
                cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard));
            }
        }
    }

    /// Выполняет действие клавиши. Под последним языком выбирается пункт "Всегда открывать…"; Enter
    /// и "вправо" раскрывают его меню, в нём Tab меняет, где хранить правило, а Esc и "влево"
    /// возвращают к списку.
    fn languages_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let (views, now) = (cx.views(), cx.now);
        let Some(list) = self.file_language.get(&()) else {
            return;
        };
        let selection = match list.stage {
            Stage::ThisFile { selected, .. } => selected,
            Stage::Rule(_) => KeySelection::Language,
        };
        let has_foot = list.foot(&views) != LanguageListFoot::Keys;
        let pattern_count = list.patterns(&views).len();
        match (selection, action) {
            (KeySelection::Pattern(index), KeyAction::ListUp | KeyAction::ListDown) => {
                let step = if action == KeyAction::ListUp {
                    pattern_count - 1
                } else {
                    1
                };
                let next = KeySelection::Pattern((index + step) % pattern_count);
                self.set_rule_menu(true, next, cx);
            }
            (KeySelection::Pattern(index), KeyAction::ListAccept) => self.choose_pattern(index, cx),
            (KeySelection::Pattern(_), KeyAction::FocusNext | KeyAction::FocusPrev) => {
                self.switch_scope(None, cx);
            }
            (KeySelection::Pattern(_), KeyAction::CommonCancel | KeyAction::CaretLeft) => {
                self.set_rule_menu(false, KeySelection::AlwaysOpenAs, cx);
            }
            (KeySelection::AlwaysOpenAs, KeyAction::ListAccept | KeyAction::CaretRight) => {
                self.set_rule_menu(true, KeySelection::Pattern(0), cx);
            }
            (KeySelection::AlwaysOpenAs, KeyAction::ListUp) => {
                self.set_rule_menu(false, KeySelection::Language, cx);
            }
            // Из-под списка страница вверх считается от его последней строки.
            (KeySelection::AlwaysOpenAs, KeyAction::ListPageUp) => {
                self.set_rule_menu(false, KeySelection::Language, cx);
                self.languages_action(action, cx);
            }
            (KeySelection::AlwaysOpenAs, KeyAction::ListDown | KeyAction::ListPageDown)
            | (KeySelection::Pattern(_), KeyAction::ListPageUp | KeyAction::ListPageDown) => {}
            (_, KeyAction::CommonCancel) => self.close_languages(cx),
            (KeySelection::Language, KeyAction::ListAccept) => {
                let row = list.list.selected();
                self.choose_file_language(row, cx);
            }
            _ => {
                let found = list.found(&views);
                let page = list.layouts(&views).map_or(1, |layouts| layouts.list.page);
                let row = list.list.step(action, &found, page);
                let is_last = row == Some(list.list.selected()) || found.count() == 0;
                if action == KeyAction::ListDown && has_foot && is_last {
                    return self.set_rule_menu(false, KeySelection::AlwaysOpenAs, cx);
                }
                let Some(list) = self.file_language.get_mut(&(), cx) else {
                    return;
                };
                if let Some(row) = row {
                    return list.list.select(row, found.count(), (page, now));
                }
                let path = list.path.clone();
                let make_msg = move |it| SettingsScreenMsg::FileLanguagePasted(path.clone(), it);
                let outcome = (list.list.field_mut()).act_with_clipboard(action, make_msg, cx);
                if outcome == FieldOutcome::Edited {
                    self.query_changed(cx);
                }
            }
        }
    }

    /// Меняет, где хранить правило; `None` - на другое место.
    fn switch_scope(&mut self, scope: Option<SettingsScope>, cx: &mut Cx<Self>) {
        if cx.views().project().is_none() {
            return;
        }
        if let Some(list) = self.file_language.get_mut(&(), cx) {
            list.scope = scope.unwrap_or(match list.scope {
                SettingsScope::User => SettingsScope::Project,
                SettingsScope::Project => SettingsScope::User,
            });
        }
    }

    fn press_languages(&mut self, spot: HitSpot, (at, clicks): (Point, usize), cx: &mut Cx<Self>) {
        match spot {
            HitSpot::LanguageList(LanguageListSpot::Row(row)) => self.choose_file_language(row, cx),
            HitSpot::LanguageList(LanguageListSpot::AlwaysOpenAs) => {
                let list = self.file_language.get(&());
                let is_open = list.is_some_and(|list| {
                    matches!(
                        list.stage,
                        Stage::ThisFile {
                            is_menu_open: true,
                            ..
                        }
                    )
                });
                // Клавиши дальше действуют в открытом меню, как после Enter.
                let selection = match is_open {
                    true => KeySelection::AlwaysOpenAs,
                    false => KeySelection::Pattern(0),
                };
                self.set_rule_menu(!is_open, selection, cx);
            }
            HitSpot::LanguageList(LanguageListSpot::Field) => {
                self.press_language_field(at, Some(clicks), cx);
            }
            HitSpot::RuleMenu(RuleMenuSpot::Pattern(index)) => {
                self.choose_pattern(index, cx);
            }
            HitSpot::RuleMenu(RuleMenuSpot::Scope(is_for_project)) => {
                let scope = match is_for_project {
                    true => SettingsScope::Project,
                    false => SettingsScope::User,
                };
                self.switch_scope(Some(scope), cx);
            }
            _ => {}
        }
    }

    /// Нажатие в поле поиска, а без `clicks` - движение зажатого указателя.
    fn press_language_field(&mut self, at: Point, clicks: Option<usize>, cx: &mut Cx<Self>) {
        let (views, style) = (cx.views(), cx.style());
        let fonts_and_scale = (views.fonts(), style.scale);
        let Some(list) = self.file_language.get_mut(&(), cx) else {
            return;
        };
        let Some(layouts) = list.layouts(&views) else {
            return;
        };
        let layout =
            with_measuring_pen(style, views.fonts(), |painter| layouts.list.field(painter));
        let field: &mut Field = list.list.field_mut();
        match clicks {
            Some(clicks) => {
                field.press((at.x, layout), (clicks, false), fonts_and_scale);
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            None => field.drag_selection((at.x, layout), fonts_and_scale),
        }
    }

    fn drag_in_languages(&mut self, at: Point, cx: &mut Cx<Self>) {
        self.press_language_field(at, None, cx);
    }

    pub(super) fn languages_hit_test(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let list = self.file_language.get(&())?;
        let layouts = list.layouts(views)?;
        let point = (at.x, at.y);
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            list.with_views(now, views, |list_view, menu_view| {
                let on_menu = (layouts.menu.as_ref())
                    .and_then(|menu| menu.under(painter, menu_view, point))
                    .map(HitSpot::RuleMenu);

                on_menu.or_else(|| {
                    let spot = layouts.list.under(painter, list_view, point)?;

                    Some(HitSpot::LanguageList(spot))
                })
            })
        });
        let Some(spot) = spot else {
            // Угол между списком и меню - не их место.
            return Some(HitInfo {
                passes_through: PassThrough {
                    press: true,
                    right_press: true,
                    hover: true,
                    wheel: true,
                    wheel_to_text: false,
                },
                ..HitInfo::default()
            });
        };

        Some(HitInfo {
            spot,
            cursor_icon: match spot {
                HitSpot::LanguageList(LanguageListSpot::Field) => CursorIcon::Text,
                HitSpot::LanguageList(LanguageListSpot::Inside)
                | HitSpot::RuleMenu(RuleMenuSpot::Inside) => CursorIcon::Default,
                _ => CursorIcon::Pointer,
            },
            ..HitInfo::default()
        })
    }

    pub(super) fn languages_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let list = self.file_language.get(&());
        let Some((list, layouts)) = list.and_then(|list| Some((list, list.layouts(views)?))) else {
            return;
        };
        let (list_spot, menu_spot) = match views.hovered_spot(&LANGUAGES_AREA) {
            Some(HitSpot::LanguageList(spot)) => (Some(spot), None),
            Some(HitSpot::RuleMenu(spot)) => (None, Some(spot)),
            _ => (None, None),
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        list.with_views(now, views, |list_view, menu_view| {
            layouts.list.paint(painter, list_view, list_spot);
            if let Some(menu) = &layouts.menu {
                menu.paint(painter, menu_view, menu_spot);
            }
        });
    }

    pub(super) fn languages_animation_end(&self, now: Instant) -> Option<Instant> {
        self.file_language.get(&())?.list.animation_end(now)
    }
}
