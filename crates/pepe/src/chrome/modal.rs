//! Модальные окошки: несохранённые правки при закрытии вкладок и окна, удаление в корзину,
//! перечитать файл с правками в другой кодировке, знак вне кодировки файла при записи; клавиши
//! и нажатия всех окошек, включая вопрос о файле на диске.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use winit::{
    dpi::PhysicalPosition,
    event_loop::ActiveEventLoop,
    keyboard::{Key, NamedKey},
};

use crate::paint::{self, Focus, ModalSpot, Role};
use crate::text::{Phrase, Text, t};
use crate::{
    app::App,
    files::{
        file_moves::{CollisionPolicy, Transfer},
        save_and_close::AfterSave,
    },
};

/// Кнопки окошка несохранённых правок.
const DISCARD: usize = 0;
const CANCEL: usize = 1;
const SAVE: usize = 2;

/// Подпись под списком, когда клавиши у флажков.
const LIST_NOTE: &str = t(Text::EnterNotButton);

/// Модалка, которую тянут за шапку.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ModalDrag {
    /// Окошко окна или вопрос о файле.
    Dialog,
    Setup,
}

/// Сдвиг `shift` модалки после шага указателя из `from` в `to`.
fn pulled(shift: (f32, f32), from: PhysicalPosition<f64>, to: PhysicalPosition<f64>) -> (f32, f32) {
    (
        shift.0 + (to.x - from.x) as f32,
        shift.1 + (to.y - from.y) as f32,
    )
}

/// О чём спрашивает окошко.
pub(crate) enum Kind {
    /// Закрытие окна (`exit`) или вкладок с несохранёнными правками: файлы и флажки "сохранить".
    Unsaved {
        exit: bool,
        files: Vec<(PathBuf, bool)>,
    },
    /// Убрать путь в корзину; `dir` - каталог.
    Trash(PathBuf, bool),
    /// Место переноса или копирования занято: заменить, пропустить или оставить оба; флажок -
    /// ответ для всех занятых.
    Taken(Transfer, bool),
    /// Несохранённые правки, найденные после сбоя: восстановить или отбросить.
    Rescued(Vec<crate::project::rescue_files::RescuedFile>),
    /// Перечитать файл с несохранёнными правками в кодировке.
    Reread(PathBuf, pepe_core::Encoding),
    /// Знака нет в кодировке файла: сохранить в UTF-8 или вернуться к правке.
    Unencodable(Unencodable),
}

/// Файл, который не записан: знака `sign` нет в его кодировке `encoding`.
pub(crate) struct Unencodable {
    pub(crate) path: PathBuf,
    pub(crate) sign: char,
    pub(crate) encoding: pepe_core::Encoding,
}

/// Кнопки окошек с отменой слева: отмена и действие.
const BACK: usize = 0;
const GO: usize = 1;

/// Кнопки окошка правок после сбоя.
const DROP_RESCUED: usize = 0;
const RESTORE: usize = 1;

/// Кнопки окошка занятого места и отмена всего переноса по Esc.
const REPLACE: usize = 0;
const SKIP: usize = 1;
const BOTH: usize = 2;
const ABORT: usize = 3;

pub(crate) struct Modal {
    pub(crate) kind: Kind,
    pub(crate) focus: Focus,
}

/// Окошко с готовыми текстами для отрисовки.
pub(crate) struct View {
    pub(crate) width: f32,
    pub(crate) warning: bool,
    pub(crate) title: String,
    pub(crate) close: bool,
    pub(crate) name: String,
    pub(crate) text: &'static str,
    /// Имя, каталог, флажок.
    pub(crate) checks: Vec<(String, String, bool)>,
    pub(crate) buttons: Vec<(String, Role)>,
    pub(crate) focus: Focus,
}

impl View {
    /// Рисует окошко на холсте `canvas` со сдвигом `shift` от места посреди; возвращает сдвиг
    /// после упора в края.
    pub(crate) fn paint(
        &self,
        painter: &mut paint::Painter,
        canvas: &mut paint::Canvas,
        scale: f32,
        shift: (f32, f32),
    ) -> (f32, f32) {
        let checks: Vec<paint::Check> = (self.checks.iter())
            .map(|(name, dir, on)| paint::Check { name, dir, on: *on })
            .collect();
        let buttons: Vec<(&str, Role)> = (self.buttons.iter())
            .map(|(label, role)| (label.as_str(), *role))
            .collect();
        let dialog = paint::Dialog {
            width: self.width,
            warning: self.warning,
            title: &self.title,
            close: self.close,
            name: &self.name,
            text: self.text,
            checks: &checks,
            note: if matches!(self.focus, Focus::Row(_)) {
                LIST_NOTE
            } else {
                ""
            },
            buttons: &buttons,
            focus: self.focus,
            shift,
        };
        painter.modal(canvas, scale, &dialog)
    }
}

/// Что сделать по клавише в окошке.
#[derive(Debug, PartialEq)]
pub(crate) enum ModalAction {
    Stay,
    /// Выбор сдвинулся.
    Moved(Focus),
    Press(usize),
    Toggle(usize),
}

/// Клавиша `key` в окошке со строками `rows` и кнопками `buttons`; `cancel` - кнопка Esc.
/// Tab ходит по списку и кнопкам, стрелки - внутри списка или ряда кнопок, Enter нажимает
/// выбранную кнопку, пробел - кнопку или флажок.
pub(crate) fn key(
    focus: Focus,
    key: &Key,
    shift: bool,
    (rows, buttons, cancel): (usize, usize, Option<usize>),
) -> ModalAction {
    let list = usize::from(rows > 0);
    let stops = buttons + list;
    let stop = match focus {
        Focus::Row(_) => 0,
        Focus::Button(index) => index + list,
    };
    let to_stop = |stop: usize| match stop < list {
        true => Focus::Row(0),
        false => Focus::Button(stop - list),
    };
    if let Focus::Row(row) = focus
        && let Some(row) = crate::editor::keys::pick(key, row, (rows, rows), true, |_| false)
    {
        return ModalAction::Moved(Focus::Row(row));
    }
    let named = match key {
        Key::Named(named) => *named,
        Key::Character(text) if text == " " => NamedKey::Space,
        _ => return ModalAction::Stay,
    };
    match (named, focus) {
        (NamedKey::Escape, _) => cancel.map_or(ModalAction::Stay, ModalAction::Press),
        (NamedKey::Tab, _) if stops > 0 => {
            let step = if shift { stops - 1 } else { 1 };
            ModalAction::Moved(to_stop((stop + step) % stops))
        }
        (NamedKey::ArrowLeft, Focus::Button(index)) if buttons > 0 => {
            ModalAction::Moved(Focus::Button((index + buttons - 1) % buttons))
        }
        (NamedKey::ArrowRight, Focus::Button(index)) if buttons > 0 => {
            ModalAction::Moved(Focus::Button((index + 1) % buttons))
        }
        (NamedKey::Space, Focus::Row(row)) => ModalAction::Toggle(row),
        (NamedKey::Space | NamedKey::Enter, Focus::Button(index)) => ModalAction::Press(index),
        _ => ModalAction::Stay,
    }
}

/// Что выбрано в окошке несохранённых правок.
#[derive(Debug, PartialEq)]
enum Decision {
    Cancel,
    /// Правки всех файлов пропадают.
    Discard,
    /// Записать отмеченные файлы, правки остальных пропадают.
    Save(Vec<PathBuf>, Vec<PathBuf>),
}

fn modal_decision(files: &[(PathBuf, bool)], button: usize) -> Decision {
    let (on, off): (Vec<_>, Vec<_>) = files.iter().partition(|(_, on)| *on);
    let paths =
        |files: Vec<&(PathBuf, bool)>| files.into_iter().map(|(path, _)| path.clone()).collect();
    match button {
        CANCEL => Decision::Cancel,
        SAVE if !on.is_empty() => Decision::Save(paths(on), paths(off)),
        DISCARD | SAVE => Decision::Discard,
        _ => Decision::Cancel,
    }
}

/// Надпись основной кнопки окошка несохранённых правок по флажкам.
fn save_label(exit: bool, files: &[(PathBuf, bool)]) -> String {
    let total = files.len();
    let on = files.iter().filter(|(_, on)| *on).count();
    match (on, total - on) {
        (0, _) if exit => t(Text::QuitWithoutSaving).into(),
        (0, _) => t(Text::CloseWithoutSaving).into(),
        (count, 0) => Phrase::SaveAnd { count, exit }.to_string(),
        (count, 1) => {
            let skipped = files.iter().find(|(_, on)| !on).map(|(path, _)| path);
            let skipped = skipped
                .map(|path| crate::infra::util::name(path))
                .unwrap_or_default();

            Phrase::SaveWithout {
                count,
                skipped: &skipped,
            }
            .to_string()
        }
        (count, _) => Phrase::SaveOf { count, total }.to_string(),
    }
}

impl Modal {
    /// Строк списка, кнопок и кнопка Esc.
    fn shape(&self) -> (usize, usize, Option<usize>) {
        match &self.kind {
            Kind::Unsaved { files, .. } => (files.len(), 3, Some(CANCEL)),
            Kind::Trash(..) => (0, 2, Some(0)),
            Kind::Taken(transfer, _) => (usize::from(transfer.left() > 1), 3, Some(ABORT)),
            Kind::Rescued(_) => (0, 2, None),
            Kind::Reread(..) | Kind::Unencodable(_) => (0, 2, Some(BACK)),
        }
    }

    pub(crate) fn view(&self, root: &Path) -> View {
        match &self.kind {
            Kind::Unsaved { exit, files } => View {
                width: 560.0,
                warning: false,
                title: match exit {
                    true => t(Text::SaveBeforeQuit),
                    false => t(Text::SaveBeforeClose),
                }
                .into(),
                close: true,
                name: String::new(),
                text: t(Text::UnsavedWillBeLost),
                checks: (files.iter())
                    .map(|(path, on)| {
                        (
                            crate::infra::util::name(path),
                            crate::infra::util::folder(path, root),
                            *on,
                        )
                    })
                    .collect(),
                buttons: vec![
                    (t(Text::DontSave).into(), Role::Danger),
                    (t(Text::Cancel).into(), Role::Secondary),
                    (save_label(*exit, files), Role::Primary),
                ],
                focus: self.focus,
            },
            Kind::Trash(path, dir) => View {
                width: 480.0,
                warning: false,
                title: t(Text::TrashQuestion).into(),
                close: true,
                name: crate::infra::util::name(path),
                text: match dir {
                    true => t(Text::TrashGoesWithContents),
                    false => t(Text::TrashGoes),
                },
                checks: Vec::new(),
                buttons: vec![
                    (t(Text::Cancel).into(), Role::Secondary),
                    (t(Text::ToTrash).into(), Role::Primary),
                ],
                focus: self.focus,
            },
            Kind::Taken(transfer, all) => {
                let job = transfer.taken().map(|at| &transfer.jobs[at]);
                let left = transfer.left();
                View {
                    width: 520.0,
                    warning: true,
                    title: t(Text::NameTaken).into(),
                    close: true,
                    name: job.map_or_else(String::new, |job| crate::infra::util::name(&job.to)),
                    text: match transfer.copy {
                        true => t(Text::TakenWhereCopied),
                        false => t(Text::TakenWhereMoved),
                    },
                    checks: match left > 1 {
                        true => vec![(Phrase::ForAllTaken(left).to_string(), String::new(), *all)],
                        false => Vec::new(),
                    },
                    buttons: vec![
                        (t(Text::Replace).into(), Role::Danger),
                        (t(Text::Skip).into(), Role::Secondary),
                        (t(Text::KeepBoth).into(), Role::Primary),
                    ],
                    focus: self.focus,
                }
            }
            Kind::Reread(path, encoding) => View {
                width: 480.0,
                warning: true,
                title: Phrase::RereadIn(&encoding.name()).to_string(),
                close: true,
                name: crate::infra::util::name(path),
                text: t(Text::RereadLosesEdits),
                checks: Vec::new(),
                buttons: vec![
                    (t(Text::Cancel).into(), Role::Secondary),
                    (t(Text::Reread).into(), Role::Primary),
                ],
                focus: self.focus,
            },
            Kind::Unencodable(asked) => View {
                width: 520.0,
                warning: true,
                title: Phrase::NotInEncoding {
                    sign: asked.sign,
                    encoding: &asked.encoding.name(),
                }
                .to_string(),
                close: true,
                name: crate::infra::util::name(&asked.path),
                text: t(Text::UnencodableHint),
                checks: Vec::new(),
                buttons: vec![
                    (t(Text::Cancel).into(), Role::Secondary),
                    (t(Text::SaveInUtf8).into(), Role::Primary),
                ],
                focus: self.focus,
            },
            Kind::Rescued(found) => {
                let count = found.len();
                let names: Vec<String> = (found.iter())
                    .map(|rescued| crate::infra::util::name(&rescued.path))
                    .collect();
                View {
                    width: 520.0,
                    warning: true,
                    title: Phrase::RescueFound(count).to_string(),
                    close: true,
                    name: names.join(", "),
                    text: t(Text::RestoreHint),
                    checks: Vec::new(),
                    buttons: vec![
                        (t(Text::Discard).into(), Role::Danger),
                        (t(Text::Restore).into(), Role::Primary),
                    ],
                    focus: self.focus,
                }
            }
        }
    }
}

impl App {
    /// Окошко о несохранённых правках файлов `paths` при закрытии окна (`exit`) или вкладок.
    pub(crate) fn ask_unsaved(&mut self, exit: bool, paths: Vec<PathBuf>) {
        // Повторное закрытие окна не сбрасывает уже отмеченное.
        if exit
            && matches!(
                &self.chrome.modal,
                Some(Modal {
                    kind: Kind::Unsaved { exit: true, .. },
                    ..
                })
            )
        {
            return;
        }
        let files = paths.into_iter().map(|path| (path, true)).collect();
        self.open_modal(Kind::Unsaved { exit, files }, Focus::Button(SAVE));
    }

    /// Окошко удаления `path` в корзину.
    pub(crate) fn ask_trash(&mut self, path: PathBuf, dir: bool) {
        self.open_modal(Kind::Trash(path, dir), Focus::Button(1));
    }

    /// Окошко о первом занятом месте переноса или копирования `transfer`.
    pub(crate) fn ask_taken(&mut self, transfer: Transfer) {
        self.open_modal(Kind::Taken(transfer, false), Focus::Button(BOTH));
    }

    /// Окошко: перечитать файл `path` с правками в кодировке `encoding`.
    pub(crate) fn ask_reread(&mut self, path: PathBuf, encoding: pepe_core::Encoding) {
        self.open_modal(Kind::Reread(path, encoding), Focus::Button(GO));
    }

    /// Окошко о знаке, которого нет в кодировке файла.
    pub(crate) fn ask_unencodable(&mut self, asked: Unencodable) {
        self.open_modal(Kind::Unencodable(asked), Focus::Button(GO));
    }

    /// Окошко правок, найденных после сбоя.
    pub(crate) fn ask_rescued(&mut self, found: Vec<crate::project::rescue_files::RescuedFile>) {
        self.open_modal(Kind::Rescued(found), Focus::Button(RESTORE));
    }

    fn open_modal(&mut self, kind: Kind, focus: Focus) {
        self.close_menu();
        self.chrome.modal = Some(Modal { kind, focus });
        self.redraw();
    }

    /// Закрывает окошко окна любым путём и отдаёт его.
    fn close_modal(&mut self) -> Option<Modal> {
        let modal = self.chrome.modal.take()?;
        self.redraw();

        Some(modal)
    }

    /// Окошко для отрисовки: окна либо вопрос о файле показанной вкладки.
    pub(crate) fn modal_view(&self) -> Option<View> {
        self.chrome
            .modal
            .as_ref()
            .map(|modal| modal.view(self.files.tree().root()))
    }

    /// Клавиша при открытом окошке окна.
    pub(crate) fn modal_key(&mut self, pressed: &Key, event_loop: &ActiveEventLoop) {
        let Some(modal) = &self.chrome.modal else {
            return;
        };
        let shift = self.mouse.modifiers().shift_key();
        match key(modal.focus, pressed, shift, modal.shape()) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => {
                if let Some(modal) = &mut self.chrome.modal {
                    modal.focus = focus;
                }
                self.redraw();
            }
            ModalAction::Press(button) => self.modal_press(button, event_loop),
            ModalAction::Toggle(row) => self.modal_toggle(row),
        }
    }

    /// Нажатие в шапке модалки `which`: начало протяжки; двойное возвращает её посреди окна.
    pub(crate) fn head_press(&mut self, which: ModalDrag) {
        if self.chrome.head_clicks.press(Instant::now(), which) > 1 {
            self.chrome.head_clicks.reset();
            *self.chrome.shift_of(which) = (0.0, 0.0);
            return self.redraw();
        }
        self.chrome.moving = Some((which, self.mouse.window()));
        self.update_cursor_icon();
    }

    /// Указатель перешёл в `to`: модалка, которую тянут, едет за ним.
    pub(crate) fn head_pull(&mut self, to: PhysicalPosition<f64>) {
        let Some((which, from)) = self.chrome.moving else {
            return;
        };
        self.chrome.moving = Some((which, to));
        let shift = self.chrome.shift_of(which);
        *shift = pulled(*shift, from, to);
        self.redraw();
    }

    /// Нажатие в окошке: окна, если оно открыто, иначе вопроса о файле.
    pub(crate) fn modal_click(&mut self, spot: ModalSpot, event_loop: &ActiveEventLoop) {
        if spot == ModalSpot::Head {
            return self.head_press(ModalDrag::Dialog);
        }
        if self.chrome.modal.is_none() {
            if let ModalSpot::Button(button) = spot {
                self.answer(button, event_loop);
            }
            return;
        }
        match spot {
            ModalSpot::Button(button) => self.modal_press(button, event_loop),
            ModalSpot::Check(row) => self.modal_toggle(row),
            ModalSpot::Close => {
                self.close_modal();
            }
            ModalSpot::Head => {}
        }
    }

    fn modal_toggle(&mut self, row: usize) {
        match &mut self.chrome.modal {
            Some(Modal {
                kind: Kind::Unsaved { files, .. },
                ..
            }) => {
                if let Some((_, on)) = files.get_mut(row) {
                    *on = !*on;
                }
            }
            Some(Modal {
                kind: Kind::Taken(_, all),
                ..
            }) => *all = !*all,
            _ => {}
        }
        self.redraw();
    }

    fn modal_press(&mut self, button: usize, event_loop: &ActiveEventLoop) {
        let Some(modal) = self.close_modal() else {
            return;
        };
        match modal.kind {
            Kind::Trash(path, _) if button == 1 => self.trash_now(path),
            Kind::Trash(..) => {}
            Kind::Rescued(found) if button == RESTORE => self.restore(found),
            Kind::Rescued(_) if button == DROP_RESCUED => self.discard_rescued(),
            Kind::Rescued(_) => {}
            Kind::Reread(path, encoding) if button == GO => self.reread(path, encoding),
            Kind::Unencodable(asked) if button == GO => {
                self.save_in(asked.path, pepe_core::Encoding::UTF8);
            }
            Kind::Reread(..) | Kind::Unencodable(_) => {}
            Kind::Taken(mut transfer, all) => {
                let take = match button {
                    REPLACE => CollisionPolicy::Replace,
                    SKIP => CollisionPolicy::Skip,
                    BOTH => CollisionPolicy::Copy,
                    _ => return,
                };
                transfer.answer(take, all);
                self.proceed(transfer);
            }
            Kind::Unsaved { exit, files } => match (modal_decision(&files, button), exit) {
                (Decision::Cancel, _) => {}
                (Decision::Discard, true) => self.follow(AfterSave::Exit, event_loop),
                (Decision::Discard, false) => {
                    let paths: Vec<PathBuf> = files.into_iter().map(|(path, _)| path).collect();
                    self.drop_tabs(&paths);
                }
                (Decision::Save(on, _), true) => {
                    let next = self.guard.quit(on);
                    self.follow(next, event_loop);
                }
                (Decision::Save(on, off), false) => {
                    self.drop_tabs(&off);
                    self.tabs.close_after_save(&on);
                    let next = self.guard.save(Some(on));
                    self.follow(next, event_loop);
                }
            },
        }
    }
}

impl crate::chrome::Chrome {
    pub(crate) fn shift_of(&mut self, which: ModalDrag) -> &mut (f32, f32) {
        match which {
            ModalDrag::Dialog => &mut self.dialog_shift,
            ModalDrag::Setup => &mut self.setup.shift,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(marks: &[bool]) -> Vec<(PathBuf, bool)> {
        let names = ["a.php", "b.php", "sessions.md"];
        (names.iter().zip(marks))
            .map(|(name, on)| (PathBuf::from(name), *on))
            .collect()
    }

    #[test]
    fn unsaved_buttons_follow_the_checks() {
        let all = files(&[true, true, true]);
        assert_eq!(modal_decision(&all, CANCEL), Decision::Cancel);
        assert_eq!(modal_decision(&all, DISCARD), Decision::Discard);
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            modal_decision(&all, SAVE),
            Decision::Save(paths(&["a.php", "b.php", "sessions.md"]), vec![])
        );
        let some = files(&[true, false, true]);
        assert_eq!(
            modal_decision(&some, SAVE),
            Decision::Save(paths(&["a.php", "sessions.md"]), paths(&["b.php"]))
        );
        // Без флажков основная кнопка - то же, что "Не сохранять".
        assert_eq!(
            modal_decision(&files(&[false, false]), SAVE),
            Decision::Discard
        );
    }

    #[test]
    fn save_label_tells_what_will_be_saved() {
        assert_eq!(
            save_label(true, &files(&[true, true, true])),
            "Сохранить 3 и выйти"
        );
        assert_eq!(save_label(false, &files(&[true])), "Сохранить и закрыть");
        assert_eq!(
            save_label(true, &files(&[true, true, false])),
            "Сохранить 2, без sessions.md"
        );
        assert_eq!(
            save_label(true, &files(&[true, false, false])),
            "Сохранить 1 из 3"
        );
        assert_eq!(
            save_label(true, &files(&[false, false])),
            "Выйти без сохранения"
        );
        assert_eq!(
            save_label(false, &files(&[false])),
            "Закрыть без сохранения"
        );
    }

    #[test]
    fn keys_walk_the_list_and_buttons() {
        let tab = Key::Named(NamedKey::Tab);
        let enter = Key::Named(NamedKey::Enter);
        let escape = Key::Named(NamedKey::Escape);
        let space = Key::Character(" ".into());
        let shape = (3, 3, Some(CANCEL));
        // Enter нажимает выбранную кнопку, Esc - отмену.
        assert_eq!(
            key(Focus::Button(SAVE), &enter, false, shape),
            ModalAction::Press(SAVE)
        );
        assert_eq!(
            key(Focus::Row(1), &escape, false, shape),
            ModalAction::Press(CANCEL)
        );
        // Tab: последняя кнопка - к списку, список - к первой кнопке; Shift+Tab - обратно.
        assert_eq!(
            key(Focus::Button(SAVE), &tab, false, shape),
            ModalAction::Moved(Focus::Row(0))
        );
        assert_eq!(
            key(Focus::Row(2), &tab, false, shape),
            ModalAction::Moved(Focus::Button(0))
        );
        assert_eq!(
            key(Focus::Row(0), &tab, true, shape),
            ModalAction::Moved(Focus::Button(SAVE))
        );
        // В списке Enter кнопку не нажимает, пробел переключает флажок.
        assert_eq!(key(Focus::Row(1), &enter, false, shape), ModalAction::Stay);
        assert_eq!(
            key(Focus::Row(1), &space, false, shape),
            ModalAction::Toggle(1)
        );
        // Без списка Tab ходит по кнопкам по кругу, без кнопки отмены Esc ничего не делает.
        let shape = (0, 2, None);
        assert_eq!(
            key(Focus::Button(1), &tab, false, shape),
            ModalAction::Moved(Focus::Button(0))
        );
        assert_eq!(
            key(Focus::Button(1), &escape, false, shape),
            ModalAction::Stay
        );
        let left = Key::Named(NamedKey::ArrowLeft);
        assert_eq!(
            key(Focus::Button(0), &left, false, shape),
            ModalAction::Moved(Focus::Button(1))
        );
    }

    #[test]
    fn head_drag_moves_the_modal_and_double_press_brings_it_back() {
        let (mut app, _events) = crate::app::tests::headless();
        let at = |x, y| PhysicalPosition::new(x, y);
        app.mouse.moved_to(at(100.0, 50.0));
        app.head_press(ModalDrag::Setup);
        app.head_pull(at(130.0, 40.0));
        app.head_pull(at(160.0, 45.0));
        assert_eq!(app.chrome.setup.shift, (60.0, -5.0));
        assert_eq!(app.chrome.dialog_shift, (0.0, 0.0));
        app.left_release();
        assert!(app.chrome.moving.is_none());
        // После отпускания указатель модалку не тянет.
        app.head_pull(at(400.0, 400.0));
        assert_eq!(app.chrome.setup.shift, (60.0, -5.0));
        app.head_press(ModalDrag::Setup);
        app.left_release();
        app.head_press(ModalDrag::Setup);
        assert_eq!(app.chrome.setup.shift, (0.0, 0.0));
    }
}
