//! Сборка кадра: шаги анимации и раскладка перед кадром, оформление текста вкладок, отрисовка
//! окна целиком, вид нетекстовых вкладок, мигание курсора и угасание полосы прокрутки.

use std::{
    num::NonZeroU32,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Command, Cursor, Editor};

use crate::{
    app::{App, BLINK, EMPTY, Outcome, PANEL_WIDTH},
    chrome::{menu, settings_dialog},
    editor::{
        layout::layout,
        layout::{other_layout, scale},
        panes,
    },
    files::{file_moves, file_ops},
    lang::hover,
    search::{project_search, prompt::Ask},
    viewers,
    viewers::pdf_viewer,
};
use crate::{
    editor::scroll::Scroller,
    paint::{self, Canvas, Painter, Zone},
    viewers::preview::Preview,
};

/// Время после прокрутки, которое полоса прокрутки видна целиком, и время, за которое она гаснет.
pub(crate) const BAR_HOLD: Duration = Duration::from_secs(1);
const BAR_FADE: Duration = Duration::from_millis(200);

impl App {
    /// Знаки колонки номеров строк редактора `editor`: свёртки, реализации, переходы к
    /// интерфейсу. Их хватает проверке попадания указателя.
    pub(crate) fn signs(&self, editor: &Editor) -> paint::Decor {
        let parsed = self.known.get(editor.buffer().path());

        parsed.map_or_else(Default::default, |parsed| paint::Decor {
            foldable: Arc::clone(&parsed.foldable),
            contracts: Arc::clone(&parsed.contracts),
            ups: Arc::clone(&parsed.up_lines),
            docs: Arc::clone(&parsed.docs.blocks),
            ..paint::Decor::default()
        })
    }

    /// Оформление текста редактора `editor` по состоянию его файла. Вхождения поиска, подпись
    /// строки и изменённые строки есть только у показанной вкладки.
    pub(crate) fn decor(&self, editor: &Editor) -> paint::Decor {
        let path = editor.buffer().path();
        let mut decor = self.signs(editor);
        if let Some(parsed) = self.known.get(path) {
            decor.tints = parsed.plain.clone();
            decor.tokens = (parsed.tokens.as_ref())
                .filter(|known| known.fit(editor.buffer()))
                .map(|known| Arc::clone(&known.tokens));
        }
        (decor.problems, decor.starts) = (self.problems.underlined.get(path))
            .cloned()
            .unwrap_or_default();
        decor.link = (self.defs.link.as_ref())
            .filter(|(file, _)| file == path)
            .map(|(_, word)| *word);
        let shown = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.buffer().path() == path);
        if shown {
            decor.marks = Arc::clone(&self.find.found);
            decor.note = self.note();
            decor.changed = self.changed();
        }

        decor
    }

    /// Рисуется ли курсор текста: показана вкладка с текстом, клавиши не у панели файлов, нет
    /// экрана настроек, а под окошком поиска по проекту - только у предпросмотра с фокусом.
    pub(crate) fn caret_drawn(&self) -> bool {
        let text = self
            .shown_tab()
            .is_some_and(|editor| editor.buffer().is_supported());

        text && !self.browsing && self.setup.shown.is_none() && (!self.grepping() || self.peeking())
    }

    /// Шаги анимации и производное состояние перед кадром: мигание курсора, знак работы,
    /// колонки авторов и предпросмотра, доезды прокруток. `true` - что-то ещё едет.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        self.caret = self.caret_drawn() && caret(self.focused, now - self.blinked);
        self.busy.spun = self.spin().map(|(frame, _)| frame);
        self.derive();
        let gliding = self.glide_lists(now)
            | self.pdf_step(now)
            | self.archive_step(now)
            | self.glide_tabs(now);
        // Доезды листают вкладку, которую начали листать; её панель закрылась - доезды стоят.
        if self.rolled.is_some() && self.rolled != self.panes.shown_other() {
            self.aim_glides(None);
        }
        let rolled = self.rolled.unwrap_or(self.active);
        // `slide` берёт всё приложение: доезд вбок на время шага вынут из него.
        let mut sideways = std::mem::replace(&mut self.sideways, Scroller::new(now));
        sideways.glide(now, |columns| self.slide(rolled, columns));
        self.sideways = sideways;
        let mut editor = self.tabs.get_mut(rolled);
        (self.scroller).glide(now, |lines| {
            (editor.as_deref_mut()).is_some_and(|editor| editor.apply(Command::Scroll(lines)))
        });
        if let Some(editor) = self.tabs.get(self.active)
            && std::mem::replace(&mut self.shown, editor.top()) != editor.top()
        {
            self.scrolled = Some(now);
        }
        if self.bar(now) == 0 {
            self.scrolled = None;
        }

        gliding
    }

    /// Раскладка из состояния: колонка авторов, предпросмотр, полоса просмотра, две панели,
    /// ряды вкладок.
    pub(crate) fn derive(&mut self) {
        let blamed = self.authors().is_some();
        self.split.blame = if blamed { self.split.blame_width } else { 0.0 };
        // Предпросмотр стоит справа, пока он включён и показан файл Markdown, таблица или SVG.
        let previewed = self
            .shown_tab()
            .is_some_and(|editor| crate::viewers::preview::has(editor.buffer().path()));
        self.split.preview = self.preview_shown && previewed && !self.grepping();
        self.split.viewer = self.viewing();
        self.split.island = self
            .shown_tab()
            .is_some_and(|editor| crate::viewers::preview::is_table(editor.buffer().path()));
        self.halve();
        self.slide_tabs(0, false);
    }

    /// Непрозрачность полосы прокрутки показанной вкладки: видна при прокрутке и под мышью.
    pub(crate) fn bar(&self, now: Instant) -> u32 {
        if self.shown_tab().is_none() {
            return 0;
        }
        let held = self.mouse.hovered || self.mouse.grabbed.is_some();

        bar_alpha(held, self.scrolled.map(|at| now - at))
    }

    pub(crate) fn draw(&mut self) -> Outcome {
        let now = Instant::now();
        // Высоты оформленных докблоков - по ширине области, в которой их вкладка показана.
        if let Some(surface) = &self.surface {
            let window = surface.window();
            let scale = scale(window, self.split);
            let width = layout(window, self.split).pane.width;
            let other = (other_layout(window, self.split).map(|parts| parts.pane.width))
                .zip(self.panes.shown_other());
            self.lay_docs(self.active, width, scale);
            if let Some((width, index)) = other {
                self.lay_docs(index, width, scale);
            }
        }
        let gliding = self.tick(now);
        let bar = self.bar(now);
        // Протягиваемая вкладка над правой половиной редактора: место новой панели.
        let target = (self.mouse.tab_drag)
            .filter(|drag| drag.moving)
            .and_then(|drag| drag.target);
        let drop_zone = (self.surface.as_ref())
            .filter(|_| target == Some(panes::TabDrop::Split))
            .map(|surface| {
                let pane = layout(surface.window(), self.split).pane;
                let half = pane.width / 2;
                paint::Area {
                    left: pane.left + half,
                    width: pane.width - half,
                    ..pane
                }
            });
        let branch_view = self.branch_popup().then(|| self.branch_lines());
        let (drop_row, tree_ghost) = (self.drop_row(), self.tree_ghost());
        // Другая панель: её показанная вкладка с оформлением, надписью, пилюлей и полосой вида.
        let len = self.tabs.len();
        let right = self.panes.right(self.active);
        let other_parts = (self.surface.as_ref())
            .and_then(|surface| other_layout(surface.window(), self.split))
            .zip(self.panes.shown_other())
            .filter(|(_, index)| *index < len);
        let other_scale =
            (self.surface.as_ref()).map_or(1.0, |surface| scale(surface.window(), self.split));
        let other = other_parts.as_ref().map(|(parts, index)| {
            let path = self.tabs[*index].buffer().path().to_owned();
            let frame = self.pdf_frame_of(parts.pane, other_scale);
            OtherPane {
                decor: self.decor(&self.tabs[*index]),
                notice: self.notice_of(&path),
                pill: self.pill_of(&path),
                bar: self.bar_texts(&path),
                bytes: self.file_ops.stamps.get(&path).map(|(_, bytes)| *bytes),
                frame,
            }
        });
        let own = self.panes.span(right, len);
        let other_span = self.panes.span(!right, len);
        // Граница под указателем или та, что тянут, и подпись ширины рядом с ней.
        let grip = match self.mouse.zone {
            _ if self.mouse.pane_sizing => Some((true, paint::Grip::Drag)),
            _ if self.mouse.resizing => Some((false, paint::Grip::Drag)),
            Zone::PaneGrip => Some((true, paint::Grip::Lit)),
            Zone::Grip => Some((false, paint::Grip::Lit)),
            _ => None,
        };
        let grip_tip = match grip {
            Some((true, paint::Grip::Drag)) => self.left_pane_width().map(|width| {
                (
                    format!("{width} px"),
                    "· двойной щелчок - поровну".to_owned(),
                )
            }),
            Some((false, paint::Grip::Drag)) => Some((
                format!("{} px", self.split.panel.round()),
                format!("· двойной щелчок - {}", PANEL_WIDTH),
            )),
            _ => None,
        };
        let (status, welcome) = (self.status_line(), self.is_welcome());
        let status_input = self.status_prompt().is_some();
        let setup = (self.setup.shown).map(|(section, row)| {
            (
                section,
                row,
                self.setup_rows(section),
                settings_dialog::settings_file(),
            )
        });
        let steps = self.review.viewing.map(|step| (step, self.steps(step)));
        let head = self.head();
        let authors = self.authors();
        let pdf_frame = self.pdf_frame();
        // Кадр анимации картинки показанной вкладки.
        let animated = self.shown_tab().and_then(|editor| {
            let path = editor.buffer().path();
            Some((path.to_owned(), self.frame_now(path)?.0))
        });
        let heading = self.heading();
        // Подсказка о слове и ошибка под указателем встают под начало слова.
        let word = (self.hint.info.as_ref())
            .map(|info| info.word)
            .or(self.hint.lingering);
        let info_at = word.and_then(|(line, column, _)| self.spot(Cursor { line, column }));
        let told = self.told_at();
        let question = (self.question()).map(|question| question.view(self.file_ops.answer_at));
        let window_modal = self.modal_view();
        // Закрытое окошко забывает, куда его сдвигали.
        if window_modal.is_none() && question.is_none() {
            self.dialog_shift = (0.0, 0.0);
        }
        let grepping = self.grepping();
        let modal = self.listing_modal();
        let from = (self.find.grep.peek.as_ref())
            .filter(|_| grepping)
            .and_then(|peek| peek.from.as_ref())
            .and_then(|path| self.tab_of(path));
        // Окошко поиска по файлу: набранное и счётчик найденного, без счётчика - пока пусто.
        let finding = (self.find.prompt.as_ref())
            .filter(|prompt| prompt.ask == Ask::Find)
            .map(|prompt| {
                let counter = Some(self.counter())
                    .filter(|&(_, count)| count > 0 || !prompt.field.text.is_empty());

                (prompt.field.input(), counter)
            });
        // Оформление показанной вкладки и вкладки под окошком поиска по проекту.
        let shown_decor = self
            .shown_tab()
            .map_or_else(Default::default, |editor| self.decor(editor));
        let behind_decor = match from {
            Some(index) if index != self.active => self.decor(&self.tabs[index]),
            _ => shown_decor.clone(),
        };
        // Вкладка под окошком поиска по проекту или показанная: надпись, пилюля и полоса вида.
        let behind_path = match from {
            Some(index) => self.tabs.get(index),
            None => self.shown_tab().filter(|_| !grepping),
        }
        .map(|editor| editor.buffer().path().to_owned());
        let notice = behind_path.as_deref().and_then(|path| self.notice_of(path));
        let pill = behind_path.as_deref().and_then(|path| self.pill_of(path));
        let bar_texts = behind_path.as_deref().map(|path| self.bar_texts(path));
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };
        let maximized = surface.window().is_maximized();
        let size = surface.window().inner_size();
        let scale = scale(surface.window(), self.split);
        let layout = layout(surface.window(), self.split);
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        surface.resize(width, height)?;
        // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно недоступно.
        surface.window().pre_present_notify();
        let mut frame = surface.buffer_mut()?;
        let stride = size.width as usize;
        let window_area = paint::Area {
            left: 0,
            top: 0,
            width: stride,
            height: size.height as usize,
        };
        // Карта попаданий кадра: сначала части окна, поверх них - элементы по ходу отрисовки.
        self.painter.begin();
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        self.painter.regions(&mut whole, scale, &layout, maximized);
        let editor = self.tabs.get(self.active);
        // Под окошком поиска по проекту - вкладка, показанная до него: показанная сейчас
        // вкладка - файл предпросмотра в окошке.
        let behind = match from {
            Some(index) => self.tabs.get(index),
            None => editor.filter(|_| !grepping),
        };
        self.painter.flagged(Arc::clone(&self.problems.flagged));
        let mut pane = Canvas::new(&mut frame, stride, layout.pane);
        let shown_picture =
            behind.and_then(|editor| viewers::picture_of(&self.views, editor.buffer().path()));
        let animation = animated
            .filter(|(path, _)| behind.is_some_and(|editor| editor.buffer().path() == path))
            .map(|(_, index)| index);
        self.shown_frame = animation;
        let room = (layout.pane.width, layout.pane.height);
        let shot = shown_picture.map(|view| paint::Shot {
            picture: &view.picture,
            zoom: view.zoom_in(room),
            frame: animation.unwrap_or(0),
            video: view.video.is_some(),
        });
        self.painter.pane(
            &mut pane,
            scale,
            (behind, &behind_decor, shot, notice.as_ref()),
            self.caret && !grepping,
        );
        if let Some(editor) = behind {
            let path = editor.buffer().path();
            let bytes = self.file_ops.stamps.get(path).map(|(_, bytes)| *bytes);
            paint_views(
                &mut self.painter,
                &mut pane,
                scale,
                (&self.views, path, bytes),
                pdf_frame,
            );
        }
        if let Some(pill) = &pill {
            self.painter.view_pill(&mut pane, scale, pill);
        }
        if let Some(editor) = behind
            && bar != 0
            && !grepping
        {
            self.painter.bar(&mut pane, scale, editor, bar);
        }

        if let Some(editor) = editor.filter(|editor| editor.buffer().is_supported() && !grepping) {
            self.painter.marks(&mut pane, scale, editor, &shown_decor);
        }
        if welcome {
            self.painter
                .welcome(&mut pane, scale, &self.session.recent, self.session.picked);
        } else if self.tabs.is_empty() {
            self.painter.empty_editor(&mut pane, scale);
        }
        // Поиск по файлу - окошком в правом верхнем углу редактора.
        if let Some((input, counter)) = finding {
            self.painter.findbar(&mut pane, scale, input, counter);
        }
        if let Some(menu) = self.menu.as_ref().filter(|menu| !menu.window) {
            menu::paint_menu(&mut self.painter, &mut pane, scale, menu);
        }
        let shown = editor.map(|editor| editor.buffer().path());
        let info = (self.hint.info.as_ref())
            .filter(|info| Some(info.file.as_path()) == shown && self.menu.is_none());
        let tip = (self.problems.tip.as_ref()).filter(|_| self.menu.is_none() && editor.is_some());
        hover::paint_info(&mut self.painter, &mut pane, scale, (info, tip), info_at);
        if let Some((text, at)) = told {
            self.painter.point_tip(&mut pane, scale, at, &text);
        }
        // Поиск файла - окошком посреди редактора, без предпросмотра.
        if modal {
            let root_name = (self.tree.root().file_name())
                .map_or(String::new(), |name| name.to_string_lossy().into_owned());
            let row = |index| self.find.hit_row(index, &root_name);
            let (empty, total) = self.find.hit_heading();
            let input = self
                .find
                .prompt
                .as_ref()
                .map_or(EMPTY, |prompt| prompt.field.input());
            let view = paint::FilesView {
                input,
                count: self.find.hits.len(),
                row_at: &row,
                top: self.find.hits_scroll.top(),
                picked: self.find.hit,
                empty,
                total: &total,
            };
            self.painter.files(&mut pane, scale, view);
        }
        if grepping {
            let entries = self.find.grep.entries();
            let row = |index: usize| self.find.grep.row(entries[index]);
            let typed =
                (self.find.prompt.as_ref()).is_some_and(|prompt| !prompt.field.text.is_empty());
            let status = self.find.grep.status(typed);
            let input = self
                .find
                .prompt
                .as_ref()
                .map_or(EMPTY, |prompt| prompt.field.input());
            let line = self.find.grep.lines.get(self.find.grep.picked);
            let place = line.map(|line| {
                let (dir, name) = line
                    .name
                    .rsplit_once('/')
                    .map_or(("", line.name.as_str()), |(dir, name)| (dir, name));
                (dir, name, line.line + 1)
            });
            let dir = place.map(|(dir, ..)| {
                if dir.is_empty() {
                    String::new()
                } else {
                    format!("{dir}/")
                }
            });
            let more = match self.find.grep.more {
                true => format!("показаны первые {}", self.find.grep.lines.len()),
                false => String::new(),
            };
            let view = paint::GrepView {
                input,
                focus: !(self.find.grep.peek.as_ref()).is_some_and(|peek| peek.focused),
                count: entries.len(),
                row_at: &row,
                top: self.find.grep.scroll.top(),
                picked: project_search::Grep::entry_of(&entries, self.find.grep.picked),
                status: &status,
                empty: self.find.grep.empty(typed),
                guess: self
                    .find
                    .grep
                    .guess
                    .as_deref()
                    .filter(|_| entries.is_empty()),
                more: &more,
                place: place.map(|(_, name, line)| (dir.as_deref().unwrap_or(""), name, line)),
            };
            self.painter.grep(&mut pane, scale, view);
            // Предпросмотр - редактор показанной вкладки, если это файл выбранной строки.
            let picked = self
                .find
                .grep
                .lines
                .get(self.find.grep.picked)
                .map(|line| line.path.as_path());
            if let Some(editor) = editor.filter(|editor| Some(editor.buffer().path()) == picked) {
                let caret = self.caret
                    && self
                        .find
                        .grep
                        .peek
                        .as_ref()
                        .is_some_and(|peek| peek.focused);
                self.painter
                    .peek(&mut pane, scale, (editor, &shown_decor), caret);
            }
        }
        if let Some((step, rows)) = &steps {
            let rows: Vec<_> = (rows.iter())
                .map(|(text, hint)| paint::PopRow {
                    text,
                    sub: "",
                    key: hint,
                    marks: (&[], &[]),
                    sign: paint::Sign::None,
                    code: None,
                    forget: false,
                })
                .collect();
            let at = (
                layout.pane.width as f64 * 0.25,
                layout.pane.height as f64 * 0.3,
            );
            let view = paint::PopupView {
                at,
                scrolled: 0.0,
                rows: &rows,
                picked: *step,
                look: paint::Look::Menu { tall: false },
            };
            // Шаги просмотра ветки только показывают ход работы.
            self.painter.mute(true);
            self.painter.popup(&mut pane, scale, view);
            self.painter.mute(false);
        }
        if let Some(editor) = editor.filter(|_| layout.preview.width > 0) {
            let mut aside = Canvas::new(&mut frame, stride, layout.preview);
            let ready = self.known.get(editor.buffer().path());
            match ready.and_then(|parsed| parsed.preview.clone()) {
                Some(Preview::Table(shape)) => {
                    self.painter.table(&mut aside, scale, editor, &shape)
                }
                Some(Preview::Markdown(blocks)) => {
                    self.painter.markdown(&mut aside, scale, editor, &blocks);
                }
                Some(Preview::Svg(svg)) => {
                    let room = (layout.preview.width, layout.preview.height);
                    let zoom = ready.and_then(|parsed| parsed.zoom);
                    let shot = svg.picture.as_ref().map(|picture| paint::Shot {
                        picture,
                        zoom: viewers::zoom_in(picture, zoom, room),
                        frame: 0,
                        video: false,
                    });
                    (self.painter).svg(&mut aside, scale, shot, svg.error.as_deref());
                }
                // Ещё не разобрано: пусто, без мигания чужим содержимым.
                None => self
                    .painter
                    .markdown(&mut aside, scale, editor, &Arc::default()),
            }
        }
        let mut title = Canvas::new(&mut frame, stride, layout.title);
        let heading = paint::Heading {
            project: &heading.0,
            branch: &heading.1,
            checkout: self.review.base.is_none(),
        };
        (self.painter).title(&mut title, scale, heading, maximized);
        let mut tabs = Canvas::new(&mut frame, stride, layout.tabs);
        let places = (
            self.active.saturating_sub(own.start),
            self.tab_top,
            own.start,
        );
        let marked = &self.review.reviewed;
        let shown_tabs = &self.tabs[own.clone()];
        let ghost = self.tab_glide.ghost.map(|(index, _)| index);
        let moved = |span: &std::ops::Range<usize>| {
            let shifts = self.tab_glide.shifts.get(span.clone()).unwrap_or(&[]);
            let hidden = ghost.filter(|index| span.contains(index));
            (shifts, hidden.map(|index| index - span.start))
        };
        let own_moved = moved(&own);
        let focused = !self.browsing;
        // Подсказка вкладки под указателем - путь файла; на протяжке её нет.
        let tab_tip = match self.mouse.hot {
            paint::Target::Tab(index, false) if self.mouse.tab_drag.is_none() => {
                let home = crate::platform::home().unwrap_or_default();
                (self.tabs.get(index)).map(|tab| {
                    crate::infra::util::located(tab.buffer().path(), self.tree.root(), &home)
                })
            }
            _ => None,
        };
        let (tab_tip, root) = (tab_tip.as_deref(), self.tree.root());
        (self.painter).tabs(
            &mut tabs, scale, shown_tabs, places, focused, marked, own_moved, tab_tip, root,
        );
        if let (Some((parts, index)), Some(other)) = (&other_parts, &other) {
            let editor = &self.tabs[*index];
            let path = editor.buffer().path();
            let mut sheet = Canvas::new(&mut frame, stride, parts.pane);
            let room = (parts.pane.width, parts.pane.height);
            let shot = viewers::picture_of(&self.views, path).map(|view| paint::Shot {
                picture: &view.picture,
                zoom: view.zoom_in(room),
                frame: 0,
                video: view.video.is_some(),
            });
            let parts_of = (Some(editor), &other.decor, shot, other.notice.as_ref());
            self.painter.other_pane(&mut sheet, scale, parts_of);
            let views = (&self.views, path, other.bytes);
            paint_views(
                &mut self.painter,
                &mut sheet,
                scale,
                views,
                Some(other.frame),
            );
            if let Some(pill) = &other.pill {
                self.painter.view_pill(&mut sheet, scale, pill);
            }
            let mut tabs = Canvas::new(&mut frame, stride, parts.tabs);
            let places = (
                index - other_span.start,
                self.panes.other_top,
                other_span.start,
            );
            let others = &self.tabs[other_span.clone()];
            let others_moved = moved(&other_span);
            (self.painter).tabs(
                &mut tabs,
                scale,
                others,
                places,
                false,
                marked,
                others_moved,
                tab_tip,
                root,
            );
        }
        if let Some(area) = drop_zone {
            let mut zone = Canvas::new(&mut frame, stride, area);
            self.painter.drop_zone(&mut zone);
        }
        if let (Some(editor), Some(blames), true) = (editor, &authors, layout.blame.width > 0) {
            let mut column = Canvas::new(&mut frame, stride, layout.blame);
            self.painter.authors(&mut column, scale, blames, editor);
        }
        // Дерево и список занимают панель между шапкой и подвалом.
        let above = match head.segments.is_empty() {
            true => 0,
            false => paint::footer_height(scale),
        };
        let below = paint::footer_height(scale);
        let inner = paint::Area {
            top: layout.panel.top + above,
            height: layout.panel.height.saturating_sub(above + below),
            ..layout.panel
        };
        let mut panel = Canvas::new(&mut frame, stride, inner);
        let shown = editor.map(|editor| editor.buffer().path());
        if self.find.listing {
            let rows = self
                .find
                .hits
                .iter()
                .map(|hit| (hit.label.as_str(), hit.path().unwrap_or(Path::new(""))));
            self.painter.list(
                &mut panel,
                scale,
                rows,
                self.find.hit,
                self.find.hits_scroll.top(),
            );
        } else {
            let edit = file_ops::tree_edit(self.find.prompt.as_ref(), &self.file_ops, &self.tree);
            let marks = paint::TreeMarks {
                shown,
                found: self.session.found.as_deref(),
                focused: self.browsing,
                changed: &self.review.reviewed,
                drop: drop_row,
                cut: self.file_ops.cut(),
            };
            self.painter
                .tree(&mut panel, scale, (&self.tree, edit), marks);
        }
        let mut panel = Canvas::new(&mut frame, stride, layout.panel);
        self.painter.header(&mut panel, scale, head.view());
        self.painter.footer(&mut panel, scale);
        let problems =
            (shown_decor.problems.iter()).fold((0, 0), |(errors, warnings), place| match place.3 {
                true => (errors + 1, warnings),
                false => (errors, warnings + 1),
            });
        let status = paint::Status {
            path: &status.path,
            problems,
            text: &status.text,
            notice: (status.notice.as_ref()).map(|(text, tone)| (text.as_str(), *tone)),
            notice_link: (status.notice.as_ref())
                .is_some_and(|(text, _)| text == crate::infra::guard::NOTICE),
            job: (status.job.as_ref()).map(|(label, percent, turn)| paint::Job {
                label,
                percent: *percent,
                turn: *turn,
            }),
            input: (self.find.prompt.as_ref())
                .filter(|_| status_input)
                .map(|prompt| prompt.field.input()),
            items: &status.items,
            served: status.served,
            position: &status.position,
        };
        let mut bottom = Canvas::new(&mut frame, stride, layout.status);
        self.painter.status(&mut bottom, scale, &status);
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        let other_layout = other_parts.as_ref().map(|(parts, _)| parts);
        self.painter
            .islands(&mut whole, scale, &layout, other_layout);
        self.painter.rail(&mut whole, scale, layout.rail);
        if let (Some(parts), Some(other)) =
            (other_layout.filter(|parts| parts.bar.height > 0), &other)
        {
            let facts: Vec<&str> = other.bar.facts.iter().map(String::as_str).collect();
            let bar = paint::ViewBar {
                name: &other.bar.name,
                facts: &facts,
                aside: &other.bar.aside,
                actions: &other.bar.actions,
            };
            let mut strip = Canvas::new(&mut frame, stride, parts.bar);
            self.painter.mute(true);
            self.painter.view_bar(&mut strip, scale, &bar);
            self.painter.mute(false);
        }
        if layout.bar.height > 0
            && let Some(texts) = &bar_texts
        {
            let facts: Vec<&str> = texts.facts.iter().map(String::as_str).collect();
            let bar = paint::ViewBar {
                name: &texts.name,
                facts: &facts,
                aside: &texts.aside,
                actions: &texts.actions,
            };
            let mut strip = Canvas::new(&mut frame, stride, layout.bar);
            self.painter.view_bar(&mut strip, scale, &bar);
        }
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        if grepping {
            self.painter.grep_scrim(&mut whole, scale, layout.pane);
        }
        if let Some((panes, grip)) = grip {
            let gap = match panes {
                true => paint::pane_gap(&layout),
                false => paint::panel_gap(&layout),
            };
            if let Some((left, width)) = gap {
                let place = (left, width, layout.panel.top, layout.panel.height);
                let tip = (grip_tip.as_ref()).map(|(width, hint)| (width.as_str(), hint.as_str()));
                self.painter.splitter(&mut whole, scale, place, grip, tip);
            }
        }
        self.tip_due = self.painter.button_tip(&mut whole, scale, Instant::now());
        if let Some((section, row, rows, file)) = &setup {
            let form = paint::Form {
                sections: &settings_dialog::SECTIONS,
                section: *section,
                rows,
                picked: *row,
                scroll: self.setup.scroll.top() as f32,
                file,
                editing: (self.find.prompt.as_ref())
                    .filter(|prompt| prompt.ask == Ask::Gitlab)
                    .map(|prompt| prompt.field.input()),
                shift: self.setup.shift,
            };
            self.setup.shift = self.painter.form_modal(&mut whole, scale, &form);
        }
        // Окошко веток - под кнопкой ветки, поверх всего окна.
        if let Some((left, lines)) = &branch_view {
            let lines: Vec<paint::BranchLine> = (lines.iter().zip(&self.find.hits))
                .map(|((label, branch), hit)| match branch {
                    Some(current) => paint::BranchLine::Branch(label, *current, &hit.letters),
                    None => paint::BranchLine::Group(label),
                })
                .collect();
            let count = lines
                .iter()
                .filter(|line| matches!(line, paint::BranchLine::Branch(..)))
                .count();
            let counter = format!("веток: {count}");
            let input = (self.find.prompt.as_ref()).map_or(EMPTY, |prompt| prompt.field.input());
            let view = paint::BranchesView {
                left: *left,
                input,
                lines: &lines,
                top: self.find.hits_scroll.top(),
                picked: self.find.hit,
                counter: &counter,
            };
            let height = (size.height as usize).saturating_sub(layout.title.height);
            let mut below = whole.part(0, layout.title.height, stride, height);
            self.painter.branches(&mut below, scale, view);
        }
        // Меню над панелью и вкладками - поверх всего окна.
        if let Some(menu) = self.menu.as_ref().filter(|menu| menu.window) {
            menu::paint_menu(&mut self.painter, &mut whole, scale, menu);
        }
        if let Some((index, at)) = self.tab_glide.ghost
            && let Some(editor) = self.tabs.get(index)
        {
            self.painter.tab_ghost(&mut whole, scale, editor, at);
        }
        if let Some((name, count)) = tree_ghost {
            let at = (self.mouse.window.x as f32, self.mouse.window.y as f32);
            let at = (
                at.0 + file_moves::GHOST_SHIFT * scale,
                at.1 + file_moves::GHOST_SHIFT * scale,
            );
            self.painter.tree_ghost(&mut whole, scale, &name, count, at);
        }
        // Вопрос о файле - поверх всего окна, и над настройками.
        if let Some(question) = &question {
            self.dialog_shift =
                question.paint(&mut self.painter, &mut whole, scale, self.dialog_shift);
        }
        if let Some(modal) = &window_modal {
            self.dialog_shift =
                modal.paint(&mut self.painter, &mut whole, scale, self.dialog_shift);
        }
        frame.present()?;
        // Следующий кадр нужен доезду и гаснущей полосе прокрутки.
        let moving = self.scroller.is_gliding() || self.sideways.is_gliding() || gliding;
        if moving || (1..255).contains(&bar) {
            surface.window().request_redraw();
        }

        Ok(())
    }

    /// Кадр анимации картинки `path` сейчас и сколько ему ещё стоять; `None` - не анимация.
    pub(crate) fn frame_now(&self, path: &Path) -> Option<(usize, Duration)> {
        let view = self.picture_view(path)?;

        view.picture.frame_at(view.since.elapsed())
    }

    /// Шаг доезда списков и дерева в кадре; `true` - что-то ещё едет.
    pub(crate) fn glide_lists(&mut self, now: Instant) -> bool {
        let page = self.finder_page();
        let tree_page = self.tree_page();
        let hits_page = self.hits_page();
        let mut gliding = self
            .find
            .hits_scroll
            .step(self.find.hits.len(), hits_page, now);
        gliding |= self
            .find
            .grep
            .scroll
            .step(self.find.grep.entries().len(), page, now);
        if let Some(menu) = &mut self.menu {
            gliding |= menu.scroll.step(menu.count(), menu::FEW, now);
        }
        gliding |= self.glide_setup(now);
        let tree = &mut self.tree;

        gliding
            | self
                .tree_glide
                .glide(now, |lines| tree.scroll(lines, tree_page))
    }
}

/// Что нужно для кадра другой панели, кроме её вкладок.
struct OtherPane {
    decor: paint::Decor,
    notice: Option<paint::Notice>,
    pill: Option<String>,
    bar: viewers::BarTexts,
    bytes: Option<u64>,
    frame: pdf_viewer::Frame,
}

/// Рисует на холсте редактора `pane` вид файла `path` не с текстом: страницы PDF в рамке
/// `frame` или архив с карточкой (`bytes` - размер файла).
pub(crate) fn paint_views(
    painter: &mut Painter,
    pane: &mut Canvas,
    scale: f32,
    (views, path, bytes): (&viewers::Views, &Path, Option<u64>),
    frame: Option<pdf_viewer::Frame>,
) {
    if let (Some(view), Some(frame)) = (viewers::pdf_of(views, path), frame) {
        let placed = view.pages(frame);
        let pages = paint::PdfPages {
            placed: &placed,
            drawn: &view.drawn,
            left: frame.left,
            width: frame.width,
            top: view.scroll.top() * frame.line as f64,
        };
        painter.pdf(pane, scale, pages);
        let thumbs = view.thumbs_placed(frame);
        let strip = paint::PdfStrip {
            placed: &thumbs,
            thumbs: &view.thumbs,
            left: frame.strip,
            width: frame.thumb,
            pad: frame.pad,
            top: view.strip.top() * frame.line as f64,
            current: view.current,
        };
        painter.pdf_strip(pane, scale, strip);
    }
    if let Some(view) = viewers::archive_of(views, path) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let (summary, button, notice) = (view.summary(bytes), view.button(), view.notice());
        let sheet = paint::ArchiveSheet {
            name: &name,
            summary: &summary,
            button: &button,
            busy: view.unpacking,
            entries: view.entries(),
            top: view.scroll.top(),
            notice: notice.as_ref(),
        };
        painter.archive(pane, scale, sheet);
    }
}

/// Виден ли курсор спустя `elapsed` после последнего действия с ним:
/// в окне без фокуса он не мигает.
pub(crate) fn caret(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
}

/// Видимость полосы прокрутки от 0 до 255: полная, пока её держит указатель (`held`)
/// и `BAR_HOLD` после прокрутки, затем гаснет за `BAR_FADE`; `idle` - время с прокрутки.
pub(crate) fn bar_alpha(held: bool, idle: Option<Duration>) -> u32 {
    match idle {
        _ if held => 255,
        None => 0,
        Some(idle) => {
            let faded = idle.saturating_sub(BAR_HOLD).as_secs_f64() / BAR_FADE.as_secs_f64();

            (255.0 * (1.0 - faded.min(1.0))) as u32
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{tests::with_tab, wake},
        search::prompt::Prompt,
    };

    #[test]
    fn caret_blinks_only_where_it_is_drawn() {
        let (mut app, _events) = with_tab("blink.txt", "x");
        assert!(app.caret_drawn());
        app.setup.shown = Some((0, 0));
        assert!(!app.caret_drawn());
        app.setup.shown = None;
        app.find.prompt = Some(Prompt::new(Ask::Grep, String::new()));
        assert!(app.grepping() && !app.caret_drawn());
        let now = Instant::now();
        let later = now + Duration::from_secs(5);
        assert_eq!(wake(now, None, None, Some(later)), Some(later));
        assert_eq!(wake(now, None, Some(now), None), None);
        assert_eq!(wake(now, Some(now), None, Some(later)), Some(now + BLINK));
    }

    #[test]
    fn caret_blinks_only_in_a_focused_window() {
        assert!(caret(true, Duration::ZERO));
        assert!(caret(true, BLINK - Duration::from_millis(1)));
        assert!(!caret(true, BLINK));
        assert!(caret(true, BLINK * 2));
        assert!(caret(false, BLINK));
    }

    #[test]
    fn bar_is_shown_while_held_and_fades_after_the_scroll() {
        assert_eq!(bar_alpha(false, None), 0);
        assert_eq!(bar_alpha(true, None), 255);
        assert_eq!(bar_alpha(true, Some(BAR_HOLD * 9)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE / 2)), 127);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE)), 0);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD * 9)), 0);
    }
}
