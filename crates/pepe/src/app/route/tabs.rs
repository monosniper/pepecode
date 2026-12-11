//! Маршрутизация к вкладкам: открытие, показ, закрытие, порядок, прокрутка полосы.

use std::path::{Path, PathBuf};

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    app::{App, Event, FileEvent, screen},
    chrome::status::BackgroundWork,
    config::settings,
    editor::{
        panes::msg::{Closing, PanesMsg, Pick},
        tabs::{read_frame, read_view, tab_row, tab_top},
        texts::msg::{How, TextsMsg},
    },
    files::disk::save::stamp,
    frame::derive::{layout, other_layout, scale},
    paint,
    text::{Text, t},
    viewers::ViewKind,
};

impl App {
    /// Ctrl+запятая: файл настроек открывается вкладкой; если его нет, он создаётся с образцом.
    pub(crate) fn open_settings(&mut self) {
        let Some(path) = settings::path() else {
            return self.fail(t(Text::NoSettingsDir).into());
        };
        let how = How {
            template: Some(settings::TEMPLATE.into()),
            ..How::jump(self.records(), false)
        };
        self.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }

    /// Файл вкладки картинки, видео, PDF или архива `path` изменился на диске: вид читается
    /// заново тем же путём, что при открытии.
    pub(crate) fn reread_view(&mut self, path: PathBuf) {
        if matches!(ViewKind::of(&path), ViewKind::Pdf | ViewKind::Archive(_)) {
            let again = path.clone();
            self.within(
                |parts| &mut parts.viewers,
                |viewers, fx| viewers.read(again, fx),
            );
        }
        let video = ViewKind::of(&path) == ViewKind::Video;
        if video {
            self.begin(BackgroundWork::ReadingVideoFrame);
        }
        let proxy = self.proxy.clone();
        crate::infra::guard::spawn("чтение вида", move || {
            let _ = proxy.send_event(Event::File(FileEvent::StampRead(
                path.clone(),
                stamp(&path),
            )));
            read_view(&path, &proxy);
            if video {
                read_frame(path, true, &proxy);
            }
        });
    }

    /// Запись завершена: закрываются ждавшие её вкладки, файлы которых записаны; после отказа
    /// записи вкладки остаются.
    pub(crate) fn close_saved(&mut self, failed: bool) {
        let closing = self.parts.guard.take_closing();
        if failed {
            return;
        }
        let (clean, dirty): (Vec<PathBuf>, Vec<PathBuf>) = closing.into_iter().partition(|path| {
            self.parts
                .panes
                .index_of(path)
                .is_some_and(|index| !self.parts.texts[&self.parts.panes[index]].is_dirty())
        });
        self.parts.guard.close_after(dirty);
        if !clean.is_empty() {
            self.send(TextsMsg::Drop(clean));
        }
    }

    /// Раскладывает вкладки по рядам под ширину окна и прокручивает ряды своей панели на `shift`;
    /// `show` - ещё и настолько, чтобы показанная вкладка была видна. Показанная вкладка другой
    /// панели видна всегда. Возвращает, сдвинулись ли ряды своей панели.
    pub(crate) fn slide_tabs(&mut self, shift: isize, show: bool) -> bool {
        let Some(window) = screen(&self.surface) else {
            return false;
        };
        let scale = scale(&self.parts, window);
        let len = self.parts.panes.len();
        let tabs = self.parts.texts.ordered(self.parts.panes.tabs());
        // Ширина полосы вкладок от числа их рядов не зависит.
        if let Some(other) = other_layout(&self.parts, window) {
            let panes = self.parts.panes.sides();
            let span = panes.span(!panes.right(self.parts.panes.active()), len);
            let shown = panes.other.saturating_sub(span.start);
            let (rows, row) = tab_row(
                &mut self.painter,
                scale,
                &tabs[span],
                other.tabs.width,
                shown,
            );
            let page = rows.min(paint::TAB_ROWS);
            let top = tab_top(self.parts.panes.sides().other_top, 0, rows, page, row);
            self.parts.panes.set_other_top(top, page);
        }
        let width = layout(&self.parts, window).tabs.width;
        let own = self.parts.panes.sides().own(self.parts.panes.active(), len);
        let shown = self.parts.panes.active().saturating_sub(own.start);
        let (rows, row) = tab_row(&mut self.painter, scale, &tabs[own], width, shown);
        let page = rows.min(paint::TAB_ROWS);
        let top = tab_top(
            self.parts.panes.top(),
            shift,
            rows,
            page,
            row.filter(|_| show),
        );

        self.parts.panes.set_top(top, page)
    }

    /// Нажатие в полосе вкладок: вкладка показывается, нажатие на её знак закрытия закрывает её.
    pub(crate) fn tab(&mut self) {
        match self.parts.mouse.tab_hit() {
            Some((index, true)) => {
                self.focus(false);
                if let Some(path) = self.parts.panes.get(index).map(Path::to_owned) {
                    self.send(PanesMsg::Close(Closing::Tab(path)));
                }
            }
            Some((index, false)) => {
                let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
                // Призрак идёт от места вкладки при нажатии.
                let spot = (self.painter.hits())
                    .find(paint::Target::Tab(index, false))
                    .map_or((at.0 as f32, at.1 as f32), |hit| {
                        (hit.rect.left, hit.rect.top as f32)
                    });
                if let Some(path) = self.parts.panes.get(index).map(Path::to_owned) {
                    self.pick_tab(Pick::Path(path));
                }
                let index = self.parts.panes.active();
                self.parts
                    .panes
                    .set_tab_drag(Some(crate::editor::panes::TabDrag {
                        index,
                        from: at,
                        spot,
                        moving: false,
                        target: None,
                    }));
            }
            None => self.focus(false),
        }
    }

    /// Колесо или тачпад над вкладками прокручивают их по рядам: путь пальцев копится, пока
    /// не наберётся на ряд.
    pub(crate) fn scroll_tabs(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let rows = match self.wheel(delta, phase) {
            // Колесо вбок даёт нулевой путь: вкладки от него не листаются.
            crate::editor::scroll::WheelInput::Push(lines) if lines != 0.0 => lines.signum(),
            crate::editor::scroll::WheelInput::Push(_) => 0.0,
            crate::editor::scroll::WheelInput::Drag(lines) => self.parts.panes.swipe(lines),
            crate::editor::scroll::WheelInput::Release => {
                self.parts.panes.swipe_end();
                0.0
            }
        };
        if rows != 0.0 && self.slide_tabs(rows as isize, false) {
            self.redraw();
        }
    }
}
