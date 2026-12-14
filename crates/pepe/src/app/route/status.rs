//! Маршрутизация к кнопкам-переключателям, меню правой кнопки и нажатиям на экране настроек.

use crate::{
    app::{App, component::Has},
    chrome::setup::Setup,
    chrome::setup::msg::{HeadDrag, SetupMsg},
    chrome::setup::toggle_buttons::{OpenOverlay, Source, closes, source_under},
    editor::{
        panes::msg::{Keys, PanesMsg},
        texts::msg::TextsMsg,
    },
    files::msg::FilesMsg,
    frame::derive,
    paint::WelcomeSpot,
    paint::{self, Sheet, Spot, Target, Zone},
    session::msg::SessionMsg,
};

impl App {
    /// Что открыто сейчас: меню, строка ввода или окошко, экран настроек, список в панели.
    pub(crate) fn opened_now(&self) -> Option<OpenOverlay> {
        match () {
            _ if let (Some(menu), Some(opened)) =
                (self.parts.popup.menu(), self.parts.popup.opened()) =>
            {
                match menu.completing() {
                    true => Some(OpenOverlay::Completion(opened)),
                    false => Some(OpenOverlay::Menu(opened)),
                }
            }
            _ if let Some(prompt) = self.parts.prompt.line() => {
                Some(OpenOverlay::Prompt(prompt.ask))
            }
            _ if derive::setup_shown(&self.parts) => Some(OpenOverlay::Setup),
            _ if self.parts.prompt.listing() => Some(OpenOverlay::Listing),
            _ => None,
        }
    }

    /// Нажатие `act` по месту под указателем: если это место открыло то, что открыто сейчас,
    /// оно закрывается вместо нажатия; если нажатие что-то открыло - место запоминается.
    pub(crate) fn toggling(&mut self, act: impl FnOnce(&mut Self)) {
        self.toggling_from(source_under(self.parts.mouse.hovered_target()), act);
    }

    /// Правая кнопка: меню вкладки, дерева, текста или недавнего проекта; повторное нажатие на то же место
    /// закрывает открытое им меню. В другой панели - сначала клавиши ей, меню - уже в ней.
    pub(crate) fn right_press(&mut self) {
        if self.parts.mouse.zone() == Zone::Other {
            self.refocus();
            if self.parts.mouse.zone() == Zone::Other {
                return;
            }
        }
        let window = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        let hovered = self.parts.mouse.hovered_target();
        match self.parts.mouse.zone() {
            Zone::Tabs => self.toggling(|app| {
                if let Some((index, _)) = app.parts.mouse.tab_hit() {
                    app.send(PanesMsg::Focus(Keys::Editor));
                    app.send(PanesMsg::TabMenu { index, at: window });
                }
            }),
            Zone::Panel => self.toggling(|app| {
                if let Target::Row(row) = hovered
                    && !app.parts.prompt.listing()
                {
                    app.send(PanesMsg::Focus(Keys::Tree));
                    app.send(FilesMsg::Menu { row, at: window });
                }
            }),
            Zone::Pane
                if crate::session::welcome::is_welcome(
                    crate::app::component::Has::<crate::files::Files>::part(&self.parts),
                    &self.parts.panes,
                ) =>
            {
                if let Target::Welcome(WelcomeSpot::Recent(index) | WelcomeSpot::Forget(index)) =
                    hovered
                {
                    self.send(SessionMsg::RecentMenu { index, at: window });
                }
            }
            Zone::Pane if !derive::setup_shown(&self.parts) => {
                // Место в тексте не важно: повторное нажатие в текст закрывает меню.
                let source = (hovered == Target::Text).then_some(Source::Text);
                self.toggling_from(source, |app| {
                    app.send(PanesMsg::Focus(Keys::Editor));
                    let point = app.parts.mouse.at();
                    let pointed = (app.painter.locate_at(window))
                        .and_then(|(sheet, cursor)| (sheet == Sheet::Own).then_some(cursor));
                    let at = (point.x, point.y);
                    app.send(TextsMsg::ContextMenu { at, pointed });
                });
            }
            _ => {}
        }
    }

    /// `toggling` для нажатия на место `source`.
    pub(crate) fn toggling_from(&mut self, source: Option<Source>, act: impl FnOnce(&mut Self)) {
        let before = self.opened_now();
        if closes(self.parts.mouse.opener, source, before) {
            self.parts.mouse.opener = None;
            if let Some(opened) = before {
                self.close_opened(opened);
            }
            return;
        }
        let opener = self.parts.mouse.opener;
        act(self);
        let after = self.opened_now();
        // Открытое заменили тем же видом (другое меню): прежнее место забыто при замене.
        let replaced = self.parts.mouse.opener != opener;
        let opener = match (source, after) {
            (Some(source), Some(after)) if Some(after) != before || replaced => {
                Some((source, after))
            }
            (_, after) if after == before => self.parts.mouse.opener,
            _ => None,
        };
        self.parts.mouse.opener = opener;
    }

    /// Закрывает открытое `opened`.
    pub(crate) fn close_opened(&mut self, opened: OpenOverlay) {
        use crate::search::prompt::msg::PromptMsg;
        let msg: crate::app::Msg = match opened {
            OpenOverlay::Menu(_) | OpenOverlay::Completion(_) => {
                crate::chrome::popup::msg::PopupMsg::Close.into()
            }
            OpenOverlay::Prompt(_) => PromptMsg::Dismiss.into(),
            OpenOverlay::Setup => SetupMsg::Close.into(),
            OpenOverlay::Listing => PromptMsg::CloseListing.into(),
        };
        self.send(msg);
        self.redraw();
    }
}

impl App {
    /// Нажатие на экране настроек: место под указателем - `Setup`, шапка - протяжка.
    pub(super) fn setup_press(&mut self) {
        let float = self.parts.mouse.zone() == Zone::Float;
        let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        let msg = match self.parts.mouse.hovered_target() {
            paint::Target::Form(Spot::Head) => SetupMsg::Head(HeadDrag::Press { at }),
            paint::Target::Form(spot) => SetupMsg::Click(Some(spot)),
            paint::Target::Field(row) => SetupMsg::Click(Some(Spot::Row(row, None))),
            _ if float => return,
            _ => SetupMsg::Click(None),
        };
        self.send(msg);
        self.update_cursor_icon();
    }

    /// Экран настроек тянут за шапку.
    pub(super) fn setup_moving(&self) -> bool {
        Has::<Setup>::part(&self.parts).moving()
    }
}
