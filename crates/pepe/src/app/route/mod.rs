//! Маршрутизация событий фоновых потоков: группа события - её компоненту. Ответ, который
//! целиком касается одного компонента, обрабатывается под его границей паник.

mod code_nav;
mod disk;
mod edit;
mod file_moves;
mod file_ops;
mod find;
mod grep;
mod hints;
mod keys;
mod keys_tab;
mod menu;
mod menu_places;
mod modal;
mod need;
mod panes;
mod pointer;
mod preview;
mod problems;
mod project;
mod prompt;
mod prompt_lists;
mod servers;
mod setup;
mod setup_rows;
mod status;
mod tabs;
mod text;
mod text_click;
mod tree;
mod viewers;

use winit::event_loop::ActiveEventLoop;

use super::{
    App, ChromeEvent, ClaudeEvent, FileEvent, LangEvent, LspEvent, ProjectEvent, SearchEvent,
    ViewEvent,
};
use crate::{
    chat::chats::Claude,
    files::save_and_close::AfterSave,
    project::{rescue::Rescue, welcome::Project},
};

impl App {
    /// Событие файлов: чтение, запись, перемены на диске.
    pub(crate) fn on_file(&mut self, event: FileEvent, event_loop: &ActiveEventLoop) {
        match event {
            FileEvent::Loaded(Ok(buffer)) => self.show(buffer),
            FileEvent::Loaded(Err((path, message))) => return self.not_loaded(&path, message),
            FileEvent::Listed(dir, Ok(entries), _) => self.dir_listed(dir, entries),
            FileEvent::Listed(_, Err(message), _) => return self.fail(message),
            FileEvent::Disk(paths, lost) => return self.disk_changed(paths, lost),
            FileEvent::Rechecked(path, state, outcome) => {
                return self.rechecked(path, state, outcome);
            }
            FileEvent::Restored(Ok(buffer), state, stamp) => {
                return self.reloaded(buffer, state, stamp, true);
            }
            FileEvent::Restored(Err(error), ..) => return self.fail(error),
            FileEvent::StampRead(path, stamp) => {
                return self.within(
                    |app| &mut app.file_ops,
                    |file_ops, _| file_ops.stamp_read(path, stamp),
                );
            }
            FileEvent::FileOp(Ok(result)) => return self.file_op_done(result),
            FileEvent::FileOp(Err(error)) => return self.refused(error),
            FileEvent::Saved(saved) => {
                let failure = self.saved(saved);
                let failed = failure.is_some();
                let next = self.guard.saved(failure, self.tabs.any_dirty());
                self.follow(next, event_loop);
                self.close_saved(failed);
            }
        }
        self.redraw();
    }

    /// Событие проекта: недавние, выбор папки, прошлый сеанс, сохранённое после сбоя.
    pub(crate) fn on_project(&mut self, event: ProjectEvent) {
        match event {
            ProjectEvent::Recent(recent) => self.project(Project::Recent(recent)),
            ProjectEvent::Chosen(chosen) => {
                let open = self.files.has_project();
                self.project(Project::Chosen { chosen, open });
            }
            ProjectEvent::SessionRead(resume) => self.resume(resume),
            ProjectEvent::RescueFound(root, found) => {
                self.project(Project::Rescue(Rescue::Found(root, found)));
            }
        }
    }

    /// Событие поиска: найденное в файле, файлы проекта, найденное по проекту, итог замены.
    pub(crate) fn on_search(&mut self, event: SearchEvent) {
        match event {
            SearchEvent::Found(id, revision, found) => self.found(id, revision, found),
            SearchEvent::FilesRanked(id, files) => self.ranked(id, files),
            SearchEvent::ProjectSearchDone(id, found) => self.search_done(id, found),
            SearchEvent::Replaced(replaced) => self.replaced(replaced),
            SearchEvent::Files(root, files, cut) => self.files(&root, files, cut),
        }
    }

    /// Событие языка текста: проверки, подсказка, подсветка, родители и наследники, предпросмотр.
    pub(crate) fn on_lang(&mut self, event: LangEvent) {
        match event {
            LangEvent::Checked(checked) => self.checked(checked),
            LangEvent::HoverReady(id, info) => self.within(
                |app| &mut app.lang,
                |lang, fx| {
                    if lang.hover_ready(id, info) {
                        fx.redraw();
                    }
                },
            ),
            LangEvent::Highlighted(path, revision, colored) => {
                self.colored(path, revision, colored)
            }
            LangEvent::FileColored(path, colors) => self.file_colored(&path, &colors),
            LangEvent::Preview(path, ready) => self.previewed(path, ready),
        }
    }

    /// Событие просмотрщиков: картинки, видео, PDF, архивы.
    pub(crate) fn on_view(&mut self, event: ViewEvent) {
        match event {
            ViewEvent::PictureDecoded(path, pictured) => self.within(
                |app| &mut app.viewers,
                |viewers, fx| fx.report(viewers.picture_decoded(path, pictured)),
            ),
            ViewEvent::PdfOpened(path, opened) => self.within(
                |app| &mut app.viewers,
                |viewers, fx| fx.report(viewers.pdf_opened(path, opened)),
            ),
            ViewEvent::PdfPage(path, job, picture) => self.within(
                |app| &mut app.viewers,
                |viewers, fx| {
                    if viewers.pdf_page(&path, job, picture) {
                        fx.redraw();
                    }
                },
            ),
            ViewEvent::ArchiveOpened(path, format) => self.within(
                |app| &mut app.viewers,
                |viewers, fx| {
                    viewers.archive_opened(path, format);
                    fx.redraw();
                },
            ),
            ViewEvent::ArchiveListed(path, listing, target) => {
                self.archive_listed(path, listing, target);
            }
            ViewEvent::Unpacked(path, done, next) => self.unpacked(path, done, next),
            ViewEvent::Video(path, frame, info) => self.video(path, frame, info),
        }
    }

    /// Событие языковых серверов: команда готова, ответ, сервер завершился.
    pub(crate) fn on_lsp(&mut self, event: LspEvent) {
        match event {
            LspEvent::CommandReady(module, command) => self.provided(module, command),
            LspEvent::Reply(id, message) => self.server_replied(id, message),
            LspEvent::Stopped(id) => self.stopped(id),
        }
    }

    /// Событие чатов Claude: сохранённые чаты, событие чата, запуск.
    pub(crate) fn on_claude(&mut self, event: ClaudeEvent) {
        match event {
            ClaudeEvent::Chats(chats) => self.chats_listed(chats),
            ClaudeEvent::Chat(script, told) => self.claude(Claude::Update(script, told)),
            ClaudeEvent::Launched(script, launch) => {
                let open = self.tabs.index_of(&script).is_some();
                self.claude(Claude::Launched {
                    script,
                    launch,
                    open,
                });
            }
        }
    }

    /// Событие обвязки окна: вставка, настройки, окружение, значок, места, ошибки потоков.
    pub(crate) fn on_chrome(&mut self, event: ChromeEvent, event_loop: &ActiveEventLoop) {
        match event {
            ChromeEvent::PasteReply(pasted) => self.pasted(pasted),
            ChromeEvent::SettingsWritten(written) => {
                self.settings_written(written);
                if let Some(only) = self.chrome.take_save_after() {
                    self.follow(AfterSave::Save(only), event_loop);
                }
            }
            ChromeEvent::ConnectionsReport(report) => self.within(
                |app| &mut app.chrome,
                |chrome, fx| {
                    chrome.connections_reported(&report);
                    fx.redraw();
                },
            ),
            ChromeEvent::EnvironmentChecked(needs) => self.environment_checked(needs),
            ChromeEvent::Installed(lack, again, installed) => {
                self.installed(lack, again, installed);
            }
            ChromeEvent::Favicon(picture) => {
                self.painter.favicon(picture);
                self.redraw();
            }
            ChromeEvent::Fonts(fonts) => {
                self.painter.system_fonts(fonts);
                self.redraw();
            }
            ChromeEvent::PlaceLines(id, lines) => {
                let files = (self.chrome.menu()).map_or_else(Vec::new, |menu| menu.files(id));
                self.within(
                    |app| &mut app.chrome,
                    |chrome, fx| {
                        if chrome.place_lines(id, lines) {
                            fx.redraw();
                        }
                    },
                );
                // Строки мест открытых файлов читаются из текста вкладок.
                self.color_pieces(files, true);
            }
            ChromeEvent::Failed(message) => self.fail(message),
            ChromeEvent::ThreadPanicked(thread) => {
                log!("паника фонового потока {thread}");
                self.fail(crate::infra::guard::NOTICE.into());
            }
        }
    }
}
