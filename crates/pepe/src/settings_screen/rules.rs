//! Группа "Привязка файлов" раздела "Языки": правила "шаблон пути → язык" проекта и общие. Правит
//! шаблон в его строке, выбирает язык в списке с поиском, переставляет правила за ручку. Сами правила
//! хранит `Config`, а здесь - набираемое и новое правило, пока оно не полно.

use pepe_lib::{
    config::settings::SettingsScope,
    lang::{
        file_languages::{FileRule, RuleEdit, pattern_problem},
        syntax::Language,
    },
};
use pepe_ui::{
    draw::{
        language_icon,
        parts::{Control, LanguageListFoot, LanguageListSpot, RuleSelect, RuleSwitch, RuleView},
    },
    text::t,
};

use super::{msg::PasteField, rows::row, *};
use crate::widget::{
    field::FieldOutcome,
    language_list::{FoundLanguages, LanguageGroup, LanguageItem, LanguageList, grouped_languages},
};

/// Какое правило показанного списка: записанное с этим номером или новое (`None`).
pub(super) type RuleId = Option<usize>;

/// Состояние группы на открытом экране.
#[derive(Default)]
pub(super) struct RulesPage {
    /// Чьи правила показаны; `None` - не выбирали: правила проекта, а без него - общие.
    scope: Option<SettingsScope>,
    edited: Option<EditedPattern>,
    /// Новое правило: оно записывается, когда у него есть и шаблон, и язык.
    new_rule: Option<FileRule>,
    list: Option<RuleLanguages>,
    drag: Option<RuleDrag>,
    /// Правило, которое последним записали вместо прежнего: когда оно появится в списке, это будет
    /// своя перемена, а не чужая.
    written: Option<FileRule>,
}

/// Шаблон, который набирают.
struct EditedPattern {
    rule: RuleId,
    /// Само правило: номер у него меняется, когда файл настроек меняют снаружи.
    value: FileRule,
    field: Field,
}

/// Список языков, раскрытый у правила.
struct RuleLanguages {
    rule: RuleId,
    /// Само правило, как у `EditedPattern`.
    value: FileRule,
    /// Язык или язык результата.
    part: RowPart,
    list: LanguageList,
}

/// Правило `from`, которое тянут за ручку: отпущенное, оно станет номером `to`. Номера верны, пока
/// список правил - `rules`.
struct RuleDrag {
    from: usize,
    to: usize,
    rules: Vec<FileRule>,
}

impl RulesPage {
    pub(super) fn is_pattern_edited(&self) -> bool {
        self.edited.is_some()
    }

    pub(super) fn is_list_open(&self) -> bool {
        self.list.is_some()
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Поле, в которое идёт набор: поиск в списке языков или шаблон.
    pub(super) fn field_mut(&mut self) -> Option<&mut Field> {
        match (&mut self.list, &mut self.edited) {
            (Some(languages), _) => Some(languages.list.field_mut()),
            (None, Some(edited)) => Some(&mut edited.field),
            (None, None) => None,
        }
    }

    pub(super) fn pattern_input(&self) -> Option<InputView<'_>> {
        self.edited.as_ref().map(|edited| edited.field.input())
    }

    pub(super) fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.list.as_ref()?.list.animation_end(now)
    }

    /// Правило, у которого правят шаблон или раскрыт список.
    fn active_rule(&self) -> Option<RuleId> {
        let of_list = self.list.as_ref().map(|languages| languages.rule);

        of_list.or_else(|| self.edited.as_ref().map(|edited| edited.rule))
    }

    /// Правила `rules` показанного списка сменились: работа с правилом следует за ним, если оно
    /// стоит теперь под другим номером, а если его больше нет, кончается. Перетаскивание кончается
    /// с любой переменой.
    fn follow(&mut self, rules: &[FileRule]) {
        self.drag.take_if(|drag| drag.rules != rules);
        let written = &self.written;
        let place_of = |id: usize, value: &mut FileRule| {
            let current = rules.get(id);
            if current.is_some_and(|current| *current == *value) {
                return Some(id);
            }
            if let Some(own) = current.filter(|current| written.as_ref() == Some(current)) {
                value.clone_from(own);

                return Some(id);
            }

            rules.iter().position(|rule| rule == value)
        };
        // Нового правила в списке ещё нет.
        let is_kept = |id: &mut RuleId, value: &mut FileRule| match *id {
            Some(index) => {
                *id = place_of(index, value);

                id.is_some()
            }
            None => true,
        };
        self.list
            .take_if(|list| !is_kept(&mut list.rule, &mut list.value));
        self.edited
            .take_if(|edited| !is_kept(&mut edited.rule, &mut edited.value));
    }

    fn shown_scope(&self, inputs: &ScreenInputs) -> SettingsScope {
        match (self.scope, &inputs.project) {
            (_, None) => SettingsScope::User,
            (scope, Some(_)) => scope.unwrap_or(SettingsScope::Project),
        }
    }
}

fn stored_rules<'a>(scope: SettingsScope, inputs: &'a ScreenInputs) -> &'a [FileRule] {
    match (scope, &inputs.project) {
        (SettingsScope::User, _) => &inputs.settings.file_rules,
        (SettingsScope::Project, Some(project)) => &project.settings.file_rules,
        (SettingsScope::Project, None) => &[],
    }
}

/// Языки, которые предлагает список: внешние или - у части "результат" - языки результата.
fn groups_of(part: RowPart) -> Vec<LanguageGroup> {
    if part != RowPart::Result {
        return grouped_languages().into();
    }
    // Внутри шаблона разбирается только язык с грамматикой.
    let is_result =
        |language: &Language| language.grammar().is_some() && language.template().is_none();
    let languages = Language::ALL.into_iter().filter(is_result);

    vec![
        LanguageGroup {
            title: String::new(),
            items: vec![LanguageItem::ResultByFile],
            aside: "",
        },
        LanguageGroup {
            title: t(UiText::SectionLanguages).to_owned(),
            items: languages.map(LanguageItem::Language).collect(),
            aside: "",
        },
    ]
}

/// Что сейчас выбрано у части `part` правила.
fn chosen_item(rule: &FileRule, part: RowPart) -> Option<LanguageItem> {
    match part {
        RowPart::Result => Some(
            (rule.result_language()).map_or(LanguageItem::ResultByFile, LanguageItem::Language),
        ),
        _ => rule.language().map(LanguageItem::Language),
    }
}

fn language_select(name: &str, placeholder: UiText) -> RuleSelect {
    let language = Language::named(name);

    RuleSelect {
        icon: language.map(|language| language_icon(language.name())),
        text: match (language, name) {
            (Some(language), _) => language.title().to_owned(),
            (None, "") => t(placeholder).to_owned(),
            (None, name) => name.to_owned(),
        },
        is_empty: name.is_empty(),
    }
}

impl RulesPage {
    /// Строки группы: заголовок, правила, кнопка нового, пояснения и путь файла.
    fn rows(&self, inputs: &ScreenInputs) -> Vec<SettingRow<RowAction>> {
        let scope = self.shown_scope(inputs);
        let rules = stored_rules(scope, inputs);
        let switch = RuleSwitch {
            counts: [SettingsScope::Project, SettingsScope::User]
                .map(|scope| stored_rules(scope, inputs).len()),
            chosen: usize::from(scope == SettingsScope::User),
            has_project: inputs.project.is_some(),
        };
        let mut rows = vec![row(
            t(UiText::FileRules),
            t(UiText::FileRulesNote),
            Control::RuleSwitch(switch),
            RowAction::RuleScope,
        )];
        let stored = rules.iter().enumerate();
        let stored = stored.map(|(index, rule)| (Some(index), rule));
        let shown = stored.chain(self.new_rule.iter().map(|rule| (None, rule)));
        for (id, rule) in shown {
            if rows.len() == 1 {
                rows.push(row("", "", Control::RuleHeads, RowAction::Nothing));
            }
            let view = Control::Rule(self.rule_view(id, rule));
            rows.push(row("", "", view, RowAction::Rule(id)));
        }
        let file = match (scope, &inputs.project) {
            (SettingsScope::Project, Some(project)) => &project.file,
            _ => &inputs.file,
        };
        rows.extend([
            row(t(UiText::AddRule), "", Control::AddRow, RowAction::AddRule),
            rows::note(t(UiText::RulesOrderNote)),
            rows::note(t(UiText::RulesPatternNote)),
            row(
                "",
                "",
                Control::FilePath(file.to_string()),
                RowAction::RulesFile,
            ),
        ]);

        rows
    }

    fn rule_view(&self, id: RuleId, rule: &FileRule) -> RuleView {
        let edited = self.edited.as_ref().filter(|edited| edited.rule == id);
        let typed_text = edited.map(|edited| edited.field.text());
        let problem = match (typed_text, id) {
            // Новое правило ещё набирают: пустой шаблон - не ошибка.
            (Some(""), None) => None,
            (None, None) if rule.pattern.is_empty() => None,
            (Some(typed_text), _) => pattern_problem(typed_text.trim()),
            (None, None) => pattern_problem(&rule.pattern),
            (None, Some(_)) => rule.problem(),
        };
        let has_result = (rule.language()).is_some_and(|language| language.template().is_some());
        let result = has_result.then(|| {
            let name = rule.result.as_deref().unwrap_or_default();

            language_select(name, UiText::ResultPlaceholder)
        });
        let drag = self.drag.as_ref().filter(|drag| drag.from != drag.to);

        RuleView {
            pattern: rule.pattern.clone(),
            problem: problem
                .map(|problem| Phrase::RuleSkipped(problem.wording().into()).to_string()),
            language: language_select(&rule.language, UiText::RuleLanguage),
            result,
            is_movable: id.is_some(),
            is_dragged: (self.drag.as_ref()).is_some_and(|drag| Some(drag.from) == id),
            drop_line: drag
                .filter(|drag| Some(drag.to) == id)
                .map(|drag| drag.to > drag.from),
        }
    }

    /// Нынешнее правило `id` вместе с набранным шаблоном.
    fn rule(&self, id: RuleId, inputs: &ScreenInputs) -> Option<FileRule> {
        match id {
            None => self.new_rule.clone(),
            Some(index) => {
                let rules = stored_rules(self.shown_scope(inputs), inputs);

                rules.get(index).cloned()
            }
        }
    }
}

/// Найденное в раскрытом списке языков.
pub(super) fn found_languages(
    screen: &OpenScreen,
    inputs: &ScreenInputs,
) -> Option<FoundLanguages> {
    let languages = screen.rules.list.as_ref()?;
    let rule = screen.rules.rule(languages.rule, inputs)?;
    let chosen = chosen_item(&rule, languages.part);

    Some(languages.list.found(&groups_of(languages.part), chosen))
}

/// Раскрытый список языков: строка правила среди `rows`, её часть и сам список.
pub(super) fn list_view<'a>(
    screen: &'a OpenScreen,
    rows: &[SettingRow<RowAction>],
    found: Option<&'a FoundLanguages>,
    now: Instant,
) -> Option<(usize, RowPart, LanguageListView<'a>)> {
    let languages = screen.rules.list.as_ref()?;
    let action = RowAction::Rule(languages.rule);
    let row = rows.iter().position(|row| row.action == action)?;
    let look = (Some(languages.list.selected()), LanguageListFoot::Keys);

    Some((row, languages.part, languages.list.view(found?, look, now)))
}

impl SettingsScreen {
    pub(super) fn rule_rows(&self, inputs: &ScreenInputs) -> Vec<SettingRow<RowAction>> {
        let page = self.screen.get(&()).map(|screen| &screen.rules);

        page.map_or_else(
            || RulesPage::default().rows(inputs),
            |page| page.rows(inputs),
        )
    }

    fn rules_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut RulesPage> {
        self.screen.get_mut(&(), cx).map(|screen| &mut screen.rules)
    }

    fn shown_rule_scope(&self, cx: &Cx<Self>) -> Option<SettingsScope> {
        let inputs = self.screen_inputs(&cx.views())?;

        Some(self.screen.get(&())?.rules.shown_scope(&inputs))
    }

    pub(super) fn shows_project_rules(&self, cx: &Cx<Self>) -> bool {
        self.shown_rule_scope(cx) == Some(SettingsScope::Project)
    }

    fn rule(&self, id: RuleId, cx: &Cx<Self>) -> Option<FileRule> {
        let inputs = self.screen_inputs(&cx.views())?;

        self.screen.get(&())?.rules.rule(id, &inputs)
    }

    /// Выбирает строку, действие которой - `action`, и показывает её.
    fn select_action(&mut self, action: RowAction, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let rows = self.rows(LANGUAGES, &inputs, &EMPTY_INPUTS);
        let Some(row) = rows.iter().position(|row| row.action == action) else {
            return;
        };
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            screen.row = row;
        }
        self.reveal(row, cx);
    }

    /// Показывает группу с правилами `scope`; выбрано последнее из них.
    pub(super) fn show_rules(&mut self, scope: SettingsScope, cx: &mut Cx<Self>) {
        self.show(LANGUAGES, cx);
        self.switch_rules(Some(scope), cx);
        let count = (self.screen_inputs(&cx.views()))
            .map_or(0, |inputs| stored_rules(scope, &inputs).len());
        self.select_action(RowAction::RulesFile, cx);
        self.select_action(RowAction::RuleScope, cx);
        if let Some(last) = count.checked_sub(1) {
            self.select_action(RowAction::Rule(Some(last)), cx);
        }
    }

    /// Показывает правила `scope`; `None` - другие.
    pub(super) fn switch_rules(&mut self, scope: Option<SettingsScope>, cx: &mut Cx<Self>) {
        self.submit_pattern(cx);
        let Some(shown) = self.shown_rule_scope(cx) else {
            return;
        };
        let other = match shown {
            SettingsScope::User => SettingsScope::Project,
            SettingsScope::Project => SettingsScope::User,
        };
        if let Some(rules) = self.rules_mut(cx) {
            *rules = RulesPage {
                scope: Some(scope.unwrap_or(other)),
                ..RulesPage::default()
            };
        }
    }

    /// Ставит в конец списка новое пустое правило с курсором в поле шаблона.
    pub(super) fn add_rule(&mut self, cx: &mut Cx<Self>) {
        self.submit_pattern(cx);
        if let Some(rules) = self.rules_mut(cx) {
            rules.new_rule = Some(FileRule::default());
        }
        self.edit_pattern(None, cx);
    }

    /// Начинает правку шаблона правила `id`.
    pub(super) fn edit_pattern(&mut self, id: RuleId, cx: &mut Cx<Self>) {
        let Some(rule) = self.rule(id, cx) else {
            return;
        };
        self.select_action(RowAction::Rule(id), cx);
        if let Some(rules) = self.rules_mut(cx) {
            rules.edited = Some(EditedPattern {
                rule: id,
                field: Field::new(rule.pattern.clone()),
                value: rule,
            });
        }
        self.sync_field(cx);
    }

    /// Кончает правку шаблона и записывает набранное.
    pub(super) fn submit_pattern(&mut self, cx: &mut Cx<Self>) {
        let is_edited = (self.screen.get(&())).is_some_and(|it| it.rules.is_pattern_edited());
        if !is_edited {
            return;
        }
        let edited = self.rules_mut(cx).and_then(|rules| rules.edited.take());
        let Some(edited) = edited else {
            return;
        };
        if let Some(rule) = self.rule(edited.rule, cx) {
            let pattern = edited.field.text().trim().to_owned();
            self.store_rule(edited.rule, FileRule { pattern, ..rule }, cx);
        }
        self.sync_field(cx);
    }

    /// Записывает правило `id` таким, как `rule`. Новое ждёт, пока у него есть и шаблон, и язык.
    fn store_rule(&mut self, id: RuleId, rule: FileRule, cx: &mut Cx<Self>) {
        let Some(scope) = self.shown_rule_scope(cx) else {
            return;
        };
        let edit = match id {
            Some(index) => {
                if let Some(rules) = self.rules_mut(cx) {
                    rules.written = Some(rule.clone());
                }

                RuleEdit::Replace(index, rule)
            }
            None => {
                let is_complete = !rule.pattern.is_empty() && !rule.language.is_empty();
                if let Some(rules) = self.rules_mut(cx) {
                    rules.new_rule = (!is_complete).then(|| rule.clone());
                }
                if !is_complete {
                    return;
                }

                RuleEdit::Add(rule)
            }
        };
        cx.send(ConfigMsg::EditFileRules(scope, edit));
    }

    /// Правку `edit` списка `scope` не приняли: набранное новое правило возвращается в поля.
    pub(super) fn rules_refused(
        &mut self,
        scope: SettingsScope,
        edit: RuleEdit,
        cx: &mut Cx<Self>,
    ) {
        let is_shown = self.shown_rule_scope(cx) == Some(scope);
        if let (RuleEdit::Add(rule), true, Some(rules)) = (edit, is_shown, self.rules_mut(cx)) {
            rules.new_rule.get_or_insert(rule);
        }
    }

    /// Новое правило без шаблона пропадает, когда от него уходят.
    pub(super) fn drop_empty_rule(&mut self, cx: &mut Cx<Self>) {
        let is_empty = |rules: &RulesPage| {
            let rule = rules.new_rule.as_ref();

            rules.active_rule() != Some(None) && rule.is_some_and(|rule| rule.pattern.is_empty())
        };
        if self.screen.get(&()).is_some_and(|it| is_empty(&it.rules))
            && let Some(rules) = self.rules_mut(cx)
        {
            rules.new_rule = None;
        }
    }

    fn remove_rule(&mut self, id: RuleId, cx: &mut Cx<Self>) {
        let scope = self.shown_rule_scope(cx);
        if let Some(rules) = self.rules_mut(cx) {
            (rules.edited, rules.list) = (None, None);
        }
        match (id, scope) {
            (Some(index), Some(scope)) => {
                cx.send(ConfigMsg::EditFileRules(scope, RuleEdit::Remove(index)));
            }
            _ => {
                if let Some(rules) = self.rules_mut(cx) {
                    rules.new_rule = None;
                }
            }
        }
        self.sync_field(cx);
    }

    /// Раскрывает список языков у части `part` правила `id`.
    pub(super) fn open_rule_languages(&mut self, (id, part): (RuleId, RowPart), cx: &mut Cx<Self>) {
        self.submit_pattern(cx);
        let Some(rule) = self.rule(id, cx) else {
            return;
        };
        self.select_action(RowAction::Rule(id), cx);
        let (groups, item) = (groups_of(part), chosen_item(&rule, part));
        let now = cx.now;
        // Сколько строк видно, известно только у раскрытого списка.
        for page in [None, Some(())] {
            let page = page.map_or(1, |()| self.language_page(cx));
            if let Some(rules) = self.rules_mut(cx) {
                rules.list = Some(RuleLanguages {
                    rule: id,
                    value: rule.clone(),
                    part,
                    list: LanguageList::new(&groups, item, (page, now)),
                });
            }
        }
        self.sync_field(cx);
    }

    fn close_rule_languages(&mut self, cx: &mut Cx<Self>) {
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            (screen.rules.list, screen.pressed_field) = (None, None);
        }
        self.drop_empty_rule(cx);
        self.sync_field(cx);
    }

    /// Сколько строк раскрытого списка видно.
    fn language_page(&self, cx: &Cx<Self>) -> usize {
        let page = || {
            let inputs = self.screen_inputs(&cx.views())?;
            let screen = self.screen.get(&())?;

            Some(
                self.with_rows_view(screen, (&inputs, cx.now), |painter, view| {
                    (self.layout(&inputs.views)).language_page(painter, view)
                }),
            )
        };

        page().unwrap_or(1)
    }

    fn found_languages(&self, cx: &Cx<Self>) -> Option<FoundLanguages> {
        let inputs = self.screen_inputs(&cx.views())?;

        found_languages(self.screen.get(&())?, &inputs)
    }

    /// Набрано другое: выбрана первая из найденных строк.
    pub(super) fn language_query_changed(&mut self, cx: &mut Cx<Self>) {
        let found = self.found_languages(cx);
        let languages = self.rules_mut(cx).and_then(|rules| rules.list.as_mut());
        if let Some((languages, found)) = languages.zip(found) {
            languages.list.query_changed(&found);
        }
    }

    /// Выбирает для правила то, что стоит в строке `row` раскрытого списка.
    fn choose_language(&mut self, row: usize, cx: &mut Cx<Self>) {
        let item = self.found_languages(cx).and_then(|found| found.item(row));
        let languages = self.screen.get(&()).and_then(|it| it.rules.list.as_ref());
        let target = languages.map(|languages| (languages.rule, languages.part));
        let Some((item, (id, part))) = item.zip(target) else {
            return;
        };
        let rule = self.rule(id, cx);
        if let Some(rules) = self.rules_mut(cx) {
            rules.list = None;
        }
        let Some(mut rule) = rule else {
            return self.sync_field(cx);
        };
        let language = match item {
            LanguageItem::Language(language) => Some(language),
            LanguageItem::PlainText | LanguageItem::ResultByFile => None,
        };
        match part {
            RowPart::Result => rule.result = language.map(|language| language.name().to_owned()),
            _ => {
                rule.language = language.map_or("", Language::name).to_owned();
                if language.is_none_or(|language| language.template().is_none()) {
                    rule.result = None;
                }
            }
        }
        let needs_pattern = id.is_none() && rule.pattern.is_empty();
        self.store_rule(id, rule, cx);
        match needs_pattern {
            true => self.edit_pattern(None, cx),
            false => self.sync_field(cx),
        }
    }

    /// Выполняет действие в поле шаблона: Enter и Tab записывают его и ведут к выбору языка, если
    /// тот не выбран, Esc возвращает прежний, стрелки уходят к соседней строке.
    pub(super) fn pattern_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let edited = self.screen.get(&()).and_then(|it| it.rules.edited.as_ref());
        let Some(id) = edited.map(|edited| edited.rule) else {
            return;
        };
        match action {
            KeyAction::ListAccept | KeyAction::FocusNext => {
                self.submit_pattern(cx);
                let rule = self.rule(id, cx);
                let lacks_language = rule.as_ref().is_some_and(|rule| rule.language.is_empty());
                let has_pattern = rule.is_some_and(|rule| !rule.pattern.is_empty());
                if has_pattern && (action == KeyAction::FocusNext || lacks_language) {
                    self.open_rule_languages((id, RowPart::Language), cx);
                }
                self.drop_empty_rule(cx);
            }
            KeyAction::CommonCancel => {
                if let Some(rules) = self.rules_mut(cx) {
                    rules.edited = None;
                }
                self.drop_empty_rule(cx);
            }
            KeyAction::FocusPrev | KeyAction::ListUp | KeyAction::ListDown => {
                self.submit_pattern(cx);
                self.drop_empty_rule(cx);
                if action != KeyAction::FocusPrev {
                    self.screen_action(action, cx);
                }
            }
            action => {
                let on_paste =
                    |clipboard| SettingsScreenMsg::Pasted(PasteField::RulePattern, clipboard);
                if let Some(field) = self.rules_mut(cx).and_then(RulesPage::field_mut) {
                    field.act_with_clipboard(action, on_paste, cx);
                }
            }
        }
    }

    /// Выполняет действие в раскрытом списке языков: стрелки выбирают строку, Enter - язык, Esc и
    /// Tab закрывают список, остальное - правка набранного.
    pub(super) fn language_list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let (Some(found), page, now) = (self.found_languages(cx), self.language_page(cx), cx.now)
        else {
            return;
        };
        let Some(languages) = self.rules_mut(cx).and_then(|rules| rules.list.as_mut()) else {
            return;
        };
        let list = &mut languages.list;
        if let Some(row) = list.step(action, &found, page) {
            return list.select(row, found.count(), (page, now));
        }
        match action {
            KeyAction::ListAccept => {
                let row = list.selected();
                self.choose_language(row, cx);
            }
            KeyAction::CommonCancel | KeyAction::FocusNext | KeyAction::FocusPrev => {
                self.close_rule_languages(cx);
            }
            action => {
                let on_paste =
                    |clipboard| SettingsScreenMsg::Pasted(PasteField::LanguageSearch, clipboard);
                let outcome = (list.field_mut()).act_with_clipboard(action, on_paste, cx);
                if outcome == FieldOutcome::Edited {
                    self.language_query_changed(cx);
                }
            }
        }
    }

    /// Обрабатывает щелчок, пока раскрыт список языков. Щелчок мимо него только закрывает его.
    pub(super) fn click_with_language_list(
        &mut self,
        (spot, point, clicks): (Option<SettingsSpot>, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            Some(SettingsSpot::Spot(SettingsPart::Languages(LanguageListSpot::Row(row)))) => {
                self.choose_language(row, cx);
            }
            Some(SettingsSpot::Spot(SettingsPart::Languages(_))) => {}
            Some(SettingsSpot::Field(index)) => self.press_field((index, point, clicks), cx),
            _ => self.close_rule_languages(cx),
        }
    }

    pub(super) fn scroll_language_list(
        &mut self,
        wheel: (winit::event::MouseScrollDelta, winit::event::TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let count = (self.found_languages(cx)).map_or(0, |found| found.count());
        let (page, now) = (self.language_page(cx), cx.now);
        let line_height = cx.style().line() as f64;
        if let Some(languages) = self.rules_mut(cx).and_then(|rules| rules.list.as_mut()) {
            (languages.list).wheel(wheel, line_height, count, (page, now));
        }
    }

    /// Обрабатывает щелчок по части `part` правила `id`.
    pub(super) fn press_rule(&mut self, (id, part): (RuleId, RowPart), cx: &mut Cx<Self>) {
        match (part, id) {
            (RowPart::Delete, _) => self.remove_rule(id, cx),
            (RowPart::Language | RowPart::Result, _) => self.open_rule_languages((id, part), cx),
            (RowPart::Grip, Some(index)) => {
                let shown_rules = self.shown_rules(cx);
                if let Some(rules) = self.rules_mut(cx) {
                    rules.drag = Some(RuleDrag {
                        from: index,
                        to: index,
                        rules: shown_rules,
                    });
                    cx.capture_pointer(PointerCapture::DragItem);
                }
            }
            _ => {}
        }
    }

    /// Правило тянут: оно встанет туда, где указатель.
    pub(super) fn drag_rule(&mut self, point: Point, cx: &mut Cx<Self>) {
        let target = || {
            let inputs = self.screen_inputs(&cx.views())?;
            let screen = self.screen.get(&())?;
            let from = screen.rules.drag.as_ref()?.from;
            let rows = self.rows(LANGUAGES, &inputs, &EMPTY_INPUTS);
            let (_, _, edges) = self.column_extent(screen, &inputs);
            let first = (rows.iter()).position(|row| row.action == RowAction::Rule(Some(0)))?;
            let count = stored_rules(screen.rules.shown_scope(&inputs), &inputs).len();
            let y = self.column_y(screen, (&inputs, cx.now), point);
            // Правило встаёт после тех, чью середину указатель прошёл.
            let others = (0..count).filter(|&index| index != from);
            let passed = others.filter(|index| {
                let (top, bottom) = edges[first + index];

                (top + bottom) / 2.0 < y
            });

            Some(passed.count())
        };
        let target = target();
        if let Some(to) = target
            && let Some(drag) = self.rules_mut(cx).and_then(|rules| rules.drag.as_mut())
        {
            drag.to = to;
        }
    }

    /// Правило отпустили; `is_cancelled` - перетаскивание отменено, и порядок прежний.
    pub(super) fn drop_rule(&mut self, is_cancelled: bool, cx: &mut Cx<Self>) {
        let scope = self.shown_rule_scope(cx);
        let drag = self.rules_mut(cx).and_then(|rules| rules.drag.take());
        if let Some((RuleDrag { from, to, .. }, scope)) = drag.zip(scope)
            && !is_cancelled
            && from != to
        {
            cx.send(ConfigMsg::EditFileRules(scope, RuleEdit::Move { from, to }));
        }
    }

    /// Правила показанного списка.
    fn shown_rules(&self, cx: &Cx<Self>) -> Vec<FileRule> {
        let (inputs, screen) = (self.screen_inputs(&cx.views()), self.screen.get(&()));
        let rules = inputs.as_ref().zip(screen);

        rules.map_or_else(Vec::new, |(inputs, screen)| {
            stored_rules(screen.rules.shown_scope(inputs), inputs).to_vec()
        })
    }

    /// Правила сменились: выбранной остаётся строка того, с которым работают, а если его больше нет,
    /// работа с ним кончается.
    pub(super) fn sync_rules(&mut self, cx: &mut Cx<Self>) {
        let is_busy = |rules: &RulesPage| rules.is_dragging() || rules.active_rule().is_some();
        if !self.screen.get(&()).is_some_and(|it| is_busy(&it.rules)) {
            return;
        }
        let shown_rules = self.shown_rules(cx);
        if let Some(rules) = self.rules_mut(cx) {
            rules.follow(&shown_rules);
        }
        let active = self.screen.get(&()).and_then(|it| it.rules.active_rule());
        let Some(id) = active else {
            return self.sync_field(cx);
        };
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let rows = self.rows(LANGUAGES, &inputs, &EMPTY_INPUTS);
        let row = rows
            .iter()
            .position(|row| row.action == RowAction::Rule(id));
        if let Some(row) = row.filter(|&row| self.screen.get(&()).is_some_and(|it| it.row != row))
            && let Some(screen) = self.screen.get_mut(&(), cx)
        {
            screen.row = row;
        }
    }
}
