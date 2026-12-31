//! Имена в подсказке о слове: под указателем ищет объявление имени и открывает его по щелчку. Ищется
//! только имя, на которое навели, а найденное помнит сама подсказка и кэш вопросов серверу.

use std::{collections::BTreeMap, path::PathBuf};

use pepe_core::Snapshot;
use pepe_lib::{
    hints::hover_names::{self, HoverName, HoverTarget},
    nav::declarations::{declarations, linked_file},
};

use super::{
    Hints,
    card::CardLayout,
    msg::{HintsMsg, HoveredWord},
    view::{Declarations, HOVER_CARD, Hover},
};
use crate::{
    diag::msg::DiagMsg,
    exec::{
        Cx, Reply, ViewReader,
        input::{CursorIcon, HitInfo, HitSpot, Mods},
        view::Point,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    nav::msg::{FoundDeclarations, NavMsg},
    servers::{
        Servers,
        msg::{QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::view::Text,
};

const NAME_REQUEST: RequestSlot = RequestSlot::new("hover name");
const NAME_LOCATION_REQUEST: RequestSlot = RequestSlot::new("hover name location");

/// Куда ведёт слово карточки с номером `index`.
fn target(layout: &CardLayout, index: usize, views: &ViewReader) -> Option<HoverTarget> {
    let hover = views.read::<Hover>(&())?;
    let words = layout.card.words(views.style().scale);
    let language = (views.read::<Text>(&hover.path)).and_then(|text| text.language());

    hover_names::target(
        &words.get(index)?.source,
        (&hover.lines, &hover.text),
        &hover.word,
        language,
    )
}

/// Ведёт ли `target` куда-нибудь: у имени нашлось объявление.
fn is_link(target: &HoverTarget, views: &ViewReader) -> bool {
    match target {
        HoverTarget::Page(_) => true,
        HoverTarget::Name(name) => views
            .read::<Hover>(&())
            .and_then(|hover| hover.declarations.get(name))
            .is_some_and(|locations| !locations.is_empty()),
    }
}

impl Hints {
    /// Что в карточке под точкой `at` окна: ссылка, имя, которое может быть переходом, или ничего.
    pub(super) fn name_hit(&self, at: Point, views: &ViewReader) -> HitInfo {
        let hit = || {
            let layout = self.card_layout(views)?;
            let text_rect = layout.text_rect;
            let point = ((at.x - text_rect.x) as f32, (at.y - text_rect.y) as i32);
            let rect = layout.rect_in_text;
            let index = (layout.card).word_at(point, rect, views.style(), views.fonts())?;
            let target = target(&layout, index, views)?;

            Some(HitInfo {
                spot: HitSpot::Row(index),
                cursor_icon: match is_link(&target, views) {
                    true => CursorIcon::Pointer,
                    false => CursorIcon::Default,
                },
                ..HitInfo::default()
            })
        };

        hit().unwrap_or_default()
    }

    /// Номер имени под указателем, у которого есть объявление. Ссылки на страницы подчёркнуты и без
    /// наведения.
    pub(super) fn hovered_declaration(
        &self,
        layout: &CardLayout,
        views: &ViewReader,
    ) -> Option<usize> {
        let Some(HitSpot::Row(index)) = views.hovered_spot(&HOVER_CARD) else {
            return None;
        };
        let target = target(layout, index, views)?;
        let is_name = matches!(target, HoverTarget::Name(_));

        (is_name && is_link(&target, views)).then_some(index)
    }

    /// Ищет объявление имени под указателем, если ещё не искал.
    pub(super) fn search_hovered_name(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let Some(HitSpot::Row(index)) = views.hovered_spot(&HOVER_CARD) else {
            return;
        };
        let layout = self.card_layout(&views);
        let target = layout.and_then(|layout| target(&layout, index, &views));
        let (Some(HoverTarget::Name(name)), Some(hover)) = (target, views.read::<Hover>(&()))
        else {
            return;
        };
        if hover.declarations.contains_key(&name) || self.searched_name.as_ref() == Some(&name) {
            return;
        }
        let path = hover.path.clone();
        let Some(revision) = views.read::<Text>(&path).map(|text| text.revision()) else {
            return;
        };
        self.forget_searched_name(cx);
        self.searched_name = Some(name.clone());
        // Сервер уже назвал место объявления ссылкой.
        if name.address.is_some() {
            return self.locate_name(name, None, cx);
        }
        let question = ServerQuestion {
            path,
            revision,
            kind: QuestionKind::Symbols(name.name.clone()),
        };
        cx.ask::<Servers>(question, NAME_REQUEST, move |reply| {
            HintsMsg::NameFound(name.clone(), reply)
        });
    }

    pub(super) fn forget_searched_name(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(NAME_REQUEST);
        cx.cancel(NAME_LOCATION_REQUEST);
        self.searched_name = None;
    }

    /// Сервер ответил об имени под указателем: среди символов ищутся его объявления. После отказа
    /// имя спрашивают заново, когда на него наведут снова.
    pub(super) fn name_found(
        &mut self,
        name: HoverName,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let is_searched = self.searched_name.as_ref() == Some(&name);
        if let Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) =
            reply
            && is_searched
        {
            self.locate_name(name, Some(answer.answer), cx);
        }
    }

    /// Выбирает объявления имени среди символов из ответа `answer` и уточняет места: полное имя
    /// зависит от всего файла, поэтому не в потоке окна.
    fn locate_name(
        &mut self,
        name: HoverName,
        answer: Option<std::sync::Arc<ServerAnswer>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(hover) = cx.read::<Hover>(&()) else {
            return;
        };
        let Some(text) = cx.read::<Text>(&hover.path) else {
            return;
        };
        let (snapshot, language) = (text.snapshot.clone(), text.language());
        let markup = hover.text.clone();
        let symbol_files = match answer.as_deref() {
            Some(ServerAnswer::ProjectSymbols(symbols)) => symbols.as_slice(),
            _ => &[],
        };
        let symbol_files = symbol_files.iter().map(|symbol| symbol.path.clone());
        let linked_file = name.address.as_deref().and_then(linked_file);
        // Место называют по тексту вкладки, а не по файлу: в нём бывают несохранённые правки.
        let open_texts: BTreeMap<PathBuf, Snapshot> = (symbol_files.chain(linked_file))
            .filter_map(|path| {
                let open_text = cx.read::<Text>(&path)?;

                Some((path, open_text.snapshot.clone()))
            })
            .collect();
        let searched_name = name.clone();
        let query = Query::new(WorkQueue::Reads, move |system| {
            let symbols = match answer.as_deref() {
                Some(ServerAnswer::ProjectSymbols(symbols)) => symbols.as_slice(),
                _ => &[],
            };
            let read = |path: &PathBuf| match open_texts.get(path) {
                Some(snapshot) => Some(snapshot.clone()),
                None => Some(system.read(path, None).ok()?.0.snapshot()),
            };
            let context = (&snapshot, &*markup, language);

            declarations(&searched_name, symbols, context, read)
        });
        cx.query(query.in_slot(NAME_LOCATION_REQUEST), move |answer| {
            HintsMsg::NameLocated(name.clone(), answer)
        });
    }

    /// Запоминает объявления имени: если они есть, имя под указателем становится переходом.
    pub(super) fn name_located(
        &mut self,
        name: HoverName,
        answer: Answer<Declarations>,
        cx: &mut Cx<Self>,
    ) {
        if self.searched_name.as_ref() != Some(&name) {
            return;
        }
        let (Answer::Cached(locations) | Answer::Fresh(locations)) = answer else {
            return;
        };
        if let Some(hover) = self.hover.get_mut(&(), cx) {
            hover.0.declarations.insert(name, locations);
        }
    }

    /// Щелчок по слову карточки с номером `index`: страница открывается в браузере, а объявление - в
    /// редакторе, с Ctrl в соседней панели, и подсказка закрывается.
    pub(super) fn follow_name(&mut self, index: usize, cx: &mut Cx<Self>) {
        let views = cx.views();
        let Some(layout) = self.card_layout(&views) else {
            return;
        };
        let name = match target(&layout, index, &views) {
            Some(HoverTarget::Page(url)) => return Self::browse(url, cx),
            Some(HoverTarget::Name(name)) => name,
            None => return,
        };
        let Some(hover) = views.read::<Hover>(&()) else {
            return;
        };
        let locations = hover.declarations.get(&name).cloned().unwrap_or_default();
        if locations.is_empty() {
            return;
        }
        let found = FoundDeclarations {
            name: name.name,
            locations,
            path: hover.path.clone(),
            at: hover.at,
            in_other_pane: views.are_modifiers_held(Mods::CTRL),
        };
        self.clear_hover(cx);
        cx.send(DiagMsg::HideHoveredProblem);
        cx.send(NavMsg::OpenDeclarations(found));
    }

    /// Уже найденные объявления имён подсказки о том же слове: к ней дописалось описание или пришёл
    /// свежий ответ.
    pub(super) fn known_declarations(
        &self,
        word: &HoveredWord,
    ) -> BTreeMap<HoverName, Declarations> {
        let shown = (self.hover.get(&()))
            .filter(|shown| (&shown.0.path, shown.0.at) == (&word.path, (word.line, word.column)));

        shown.map_or_else(BTreeMap::new, |shown| shown.0.declarations.clone())
    }

    /// Само слово, о котором подсказка.
    pub(super) fn word_text(word: &HoveredWord, cx: &Cx<Self>) -> String {
        let snapshot = cx.read::<Text>(&word.path).map(|text| &text.snapshot);
        let edges = snapshot.and_then(|text| Some((text, text.word_at(word.line, word.column)?)));

        edges.map_or_else(String::new, |(text, (start, end))| {
            let line = text.line(word.line);

            line.chars().skip(start).take(end - start).collect()
        })
    }
}
