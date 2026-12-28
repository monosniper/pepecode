//! Наблюдаемое словами для принятых итогов: записей `replay/` и таблицы клавиш.

use pepe_ui::{
    draw::parts::{DIRECTORY_FIELD, Focus, MASK_FIELD},
    text::{UiText, t},
};

use super::*;
use crate::{
    completion::view::CompletionList,
    exec::{
        ComponentId,
        view::{Area, AreaId, AreaKey, FileQuestion, Stack},
    },
    file_ops::view::NameField,
    files::view::FileTree,
    hints::view::SignatureHint,
    layout::view::FilesPanelWidth,
    panes::view::ShownFiles,
    popup::view::{Dialog, OpenMenu},
    preview::view::PreviewPane,
    search::view::SearchKind,
};

impl Harness {
    /// Строка ввода и её список словами для итогов записей. Список помнится и после закрытия
    /// строки, поэтому нужны его прежние слова `previous_list`.
    pub fn prompted(&self, previous_list: &str) -> [(&'static str, String); 2] {
        if let Some(words) = self.branch_popup_words() {
            return [("строка", words), ("список", String::new())];
        }
        if let Some(words) = self.requests_popup_words() {
            return [("строка", words), ("список", String::new())];
        }
        let Some(prompt) = self.prompt() else {
            // Поле имени в дереве для итогов - такая же строка ввода.
            let name_words = self.see::<NameField>(&()).map(|name_field| {
                let (label, text) = (t(UiText::Name), &name_field.text);

                format!("{label} {text:?} [false, false, false] замена в фокусе false")
            });
            // Поле узла GitLab - тоже.
            let screen = self.see::<crate::settings_screen::view::SettingsState>(&());
            let gitlab_words = screen.and_then(|it| it.gitlab.as_ref()).map(|text| {
                let label = t(UiText::AskGitlab);

                format!("{label} {text:?} [false, false, false] замена в фокусе false")
            });
            let words = name_words.or(gitlab_words);

            return [
                ("строка", words.unwrap_or_default()),
                ("список", previous_list.into()),
            ];
        };
        let label = t(match prompt.kind {
            SearchKind::Find => UiText::AskFind,
            SearchKind::Grep => UiText::AskGrep,
            SearchKind::File => UiText::AskFile,
            SearchKind::Symbol => UiText::AskSymbol,
            SearchKind::FileSymbol => UiText::AskSymbolInFile,
        });
        let replacement_words = prompt
            .replacement
            .as_ref()
            .map(|replacement| format!(" -> {replacement:?}"));
        let (text, switches, replace_focused) =
            (&prompt.text, prompt.switches, prompt.replace_focused);
        let replacement_words = replacement_words.unwrap_or_default();
        let scope_words = match (&*prompt.scope, prompt.focused_field) {
            ("", DIRECTORY_FIELD | MASK_FIELD) => " везде".to_owned(),
            ("", _) => String::new(),
            (scope, _) => format!(" {scope:?}"),
        };
        let words = format!(
            "{label} {text:?}{replacement_words}{scope_words} {switches:?} замена в фокусе {replace_focused}"
        );
        let rows = prompt.rows.filter(|_| prompt.kind == SearchKind::File);
        let list_words = rows.map(|rows| match rows.count {
            0 => String::new(),
            count => format!("{count} строк, выбрана {}, в панели false", rows.selected),
        });

        [
            ("строка", words),
            ("список", list_words.unwrap_or(previous_list.into())),
        ]
    }

    /// Окошко веток, описанное как строка ввода: подпись и набранное. Само оно веток без git не
    /// знает.
    pub(super) fn branch_popup_words(&self) -> Option<String> {
        let popup_area = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::InputLine,
        };
        self.see::<Area>(&popup_area)?;
        // Поле ввода - первая надпись окошка; пустое показывает подсказку вместо текста.
        let typed_text = self
            .rows(&popup_area)
            .into_iter()
            .next()
            .map(|(_, text)| text);
        let typed_text = typed_text
            .filter(|it| it != t(UiText::BranchOrAction))
            .unwrap_or_default();

        Some(format!(
            "{} {typed_text:?} [false, false, false] замена в фокусе false",
            t(UiText::AskCheckout)
        ))
    }

    /// Окошко "Открыть MR", описанное как строка ввода.
    fn requests_popup_words(&self) -> Option<String> {
        let popup_area = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Requests,
        };
        self.see::<Area>(&popup_area)?;
        let typed_text = self.rows(&popup_area).into_iter().next();
        let typed_text = typed_text.map(|(_, text)| text);
        let typed_text = typed_text.filter(|it| it != t(UiText::AskRequest));

        Some(format!(
            "{} {:?}",
            t(UiText::OpenRequest),
            typed_text.unwrap_or_default()
        ))
    }

    /// Дерево файлов словами для итогов записей.
    pub fn tree_words(&self) -> String {
        let tree = self.see::<FileTree>(&()).expect("дерево");

        format!(
            "клавиши {}, строк {}, выбрана {:?}, отмечено {}",
            tree.has_focus, tree.count, tree.selected, tree.marked_count
        )
    }

    /// Показана ли панель файлов и есть ли справа предпросмотр.
    pub fn panel_words(&self) -> String {
        let has_preview = self.see::<PreviewPane>(&()).is_some_and(Option::is_some);

        format!(
            "{} {has_preview}",
            self.see::<FilesPanelWidth>(&()).expect("раскладка")
        )
    }

    /// Значок работы словом, которое стоит в принятых итогах.
    pub fn indicator_word(&self) -> String {
        let indicator = self.indicator();
        let word = match indicator.as_str() {
            "ChoosingFolder" => "Choosing",
            "LoadingBranches" => "Branching",
            "PreparingReview" => "Viewing",
            "SwitchingBranch" => "Switching",
            "QueryingServer" => "Defining",
            "InstallingServer" => "Providing",
            "ScanningProject" => "Indexing",
            "IndexingUsages" => "Referencing",
            "ReadingChats" => "Searching",
            other => other,
        };

        word.to_owned()
    }

    /// Подсказка параметров у показанного текста: подпись и номер перегрузки.
    pub fn signature_hint(&self) -> String {
        let active_file = self
            .see::<ShownFiles>(&())
            .and_then(|active_file| active_file.active());
        let hint = self
            .see::<SignatureHint>(&())
            .filter(|it| Some(&it.path) == active_file);

        hint.map_or(String::new(), |it| format!("{} {}", it.label, it.hint))
    }

    /// Меню, окошко и видимый вопрос о файле словами для принятых итогов; чего нет - пустая строка.
    pub fn popups(&self) -> [(&'static str, String); 3] {
        let menu = self.see::<OpenMenu>(&()).map(|menu| {
            let first = menu.items.first().map_or("", |item| &item.text);
            let (count, selected, typed_text) =
                (menu.visible_items.len(), menu.selected, &menu.typed_text);

            format!("{first:?} из {count} строк, выбрана {selected}, фильтр {typed_text:?}")
        });
        // Список дополнения для итогов - тоже меню, но набранное идёт в текст, а не в фильтр.
        let completion = self.see::<CompletionList>(&()).map(|list| {
            let first = list.rows.first().map_or("", |row| &row.label);
            let (count, selected) = (list.rows.len(), list.selected);

            format!("{first:?} из {count} строк, выбрана {selected}, фильтр \"\"")
        });
        let menu = menu.or(completion);
        let modal = self.see::<Dialog>(&AreaId::Modal).map(|dialog| {
            let checks: Vec<bool> = dialog
                .checks
                .iter()
                .map(|(.., is_checked)| *is_checked)
                .collect();

            format!("{:?} {:?} {checks:?}", dialog.title, dialog.focus)
        });
        let order = &self.see::<Stack>(&()).expect("области").order;
        let question = order.iter().find_map(|area| match &area.area {
            AreaId::FileQuestion(key) => {
                self.see::<FileQuestion>(key)?;
                self.see::<Dialog>(&area.area)
            }
            _ => None,
        });
        let question = question.map(|it| match it.focus {
            Focus::Button(index) => format!("{:?} кнопка {index}", it.title),
            Focus::Row(_) => panic!("строк у вопроса о файле нет"),
        });

        [("меню", menu), ("окошко", modal), ("вопрос", question)]
            .map(|(name, words)| (name, words.unwrap_or_default()))
    }
}
