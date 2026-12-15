//! Меню проекта (кнопка проекта в заголовке) и меню недавнего проекта стартового экрана: строки,
//! ответы и строки вслед за списком недавних.

use std::path::{Path, PathBuf};

use pepe_ui::keys::Act;

use crate::app::ask::Ticket;
use crate::app::{Answer, Cx, Fx};
use crate::chrome::popup::modal::{DROP_RESCUED, RESTORE};
use crate::chrome::popup::{
    Popup,
    msg::{Anchor, Item, MenuView, PopupAnswer, PopupMsg, RowSign},
};
use crate::session::{
    msg::{Rescue, SessionMsg},
    state::Session,
};
use crate::text::{Text, t};

/// Открытое меню или окошко сеанса: что за строки у него.
#[derive(Debug)]
pub(crate) enum Asked {
    /// Меню проекта: пути недавних по порядку строк и клавиша "Открыть папку...".
    Projects { roots: Vec<PathBuf>, open: String },
    /// Меню недавнего проекта стартового экрана.
    Recent(PathBuf),
    /// Окошко правок, найденных после сбоя.
    Rescued(Vec<pepe_lib::session::rescue_files::RescuedFile>),
}

impl Session {
    /// Кнопка проекта в заголовке, указатель у точки окна `at`: недавние проекты (открываются в
    /// этом окне) и выбор папки (она открывается в новом окне), меню - под заголовком.
    pub(super) fn project_menu(&mut self, at: (f64, f64), cx: &Cx, fx: &mut Fx<Self>) {
        let open = cx.measure.key(Act::ProjectOpen);
        let (items, roots) = rows(&self.recent, &self.root, &open);
        let title = cx.geometry.title;
        let top = f64::from(title.top) + title.height as f64;
        let menu = MenuView {
            at: Anchor::Point((at.0, top)),
            over_window: true,
            tall: true,
            places: None,
            filter: None,
            completing: None,
        };
        let (ticket, asker) = fx.ask::<Popup>();
        self.asked.wait(ticket, Asked::Projects { roots, open });
        fx.to(PopupMsg::Show { menu, items, asker });
    }

    /// Правая кнопка на недавнем проекте `index` стартового экрана: строка выбирается, меню у
    /// точки окна `at`.
    pub(super) fn recent_menu(&mut self, index: usize, at: (f64, f64), cx: &Cx, fx: &mut Fx<Self>) {
        let Some((root, _)) = self.recent.get(index) else {
            return;
        };
        let root = root.clone();
        self.picked = index + 1;
        let items = vec![Item::plain(
            t(Text::ForgetRecent),
            cx.measure.key(Act::RecentForget),
        )];
        let (ticket, asker) = fx.ask::<Popup>();
        self.asked.wait(ticket, Asked::Recent(root));
        fx.to(PopupMsg::Show {
            menu: MenuView::window(at),
            items,
            asker,
        });
        fx.redraw();
    }

    /// Ответ меню сеанса: проект открывается, выбор папки, проект убирается из недавних.
    pub(super) fn answered(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let Answer::Popup(answer) = answer else {
            return;
        };
        let current = self.root.clone();
        match *answer {
            PopupAnswer::Chosen { item, .. } => match self.asked.take(ticket) {
                Some(Asked::Projects { roots, .. }) => match roots.get(item) {
                    Some(root) => self.switch(root.clone(), cx, fx),
                    None => self.receive(SessionMsg::Choose, cx, fx),
                },
                Some(Asked::Recent(root)) => self.forget(&root, &current, fx),
                Some(Asked::Rescued(_)) | None => {}
            },
            PopupAnswer::Forget(item) => {
                let (root, recent) = match self.asked.get(ticket) {
                    Some(Asked::Projects { roots, .. }) => (roots.get(item).cloned(), false),
                    Some(Asked::Recent(root)) => (Some(root.clone()), true),
                    Some(Asked::Rescued(_)) | None => (None, false),
                };
                if let Some(root) = root {
                    self.forget(&root, &current, fx);
                }
                // Меню недавнего проекта - о нём одном: убранный проект его закрывает.
                if recent {
                    fx.to(PopupMsg::Close);
                }
            }
            PopupAnswer::Filter(_) => {
                self.asked.get(ticket);
            }
            PopupAnswer::Pressed { button, .. } => {
                if let Some(Asked::Rescued(found)) = self.asked.take(ticket) {
                    match button {
                        RESTORE => self.rescued(Rescue::Restore(found), fx),
                        DROP_RESCUED => self.rescued(Rescue::Discard, fx),
                        _ => {}
                    }
                }
            }
            PopupAnswer::Dismissed => {
                self.asked.take(ticket);
            }
        }
    }

    /// Список недавних сменился: открытое меню проекта - с новыми строками.
    pub(super) fn reload_menus(&mut self, fx: &mut Fx<Self>) {
        for (ticket, asked) in self.asked.iter_mut() {
            if let Asked::Projects { roots, open } = asked {
                let (items, now) = rows(&self.recent, &self.root, open);
                *roots = now;
                fx.to(PopupMsg::Reload {
                    ticket: *ticket,
                    items,
                });
            }
        }
    }
}

/// Строки меню проекта: недавние проекты `recent`, кроме открытого `root`, и выбор папки
/// с клавишей `open`; пути недавних по порядку строк.
fn rows(recent: &[(PathBuf, String)], root: &Path, open: &str) -> (Vec<Item>, Vec<PathBuf>) {
    let recent = (recent.iter()).filter(|(path, _)| path != root);
    let (mut rows, projects): (Vec<_>, Vec<_>) = (recent.take(crate::paint::POPUP_ROWS))
        .map(|(path, label)| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            let item = Item {
                text: name.unwrap_or_else(|| label.clone()),
                sub: label.clone(),
                sign: Some(RowSign::Folder),
                forget: true,
                ..Item::default()
            };

            (item, path.clone())
        })
        .unzip();
    rows.push(Item {
        sub: t(Text::InNewWindow).into(),
        sign: Some(RowSign::FolderOpen),
        ..Item::plain(t(Text::OpenFolderDots), open)
    });

    (rows, projects)
}
