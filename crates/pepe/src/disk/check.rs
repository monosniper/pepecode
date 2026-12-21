//! Сверка открытых файлов с диском, слежка за изменениями и чтение сменившегося.

use super::msg::{Check, DiskEvent, DiskMsg};
use super::{Asked, CHECK, Content, Disk, OWN, Own, TAKE, Watch, of};
use crate::{
    exec::{
        Cx,
        view::Project,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::view::ExpandedFolders,
    status::msg::StatusMsg,
    system::{DiskStamp, FileChange, System},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
};
use pepe_lib::{diag::COPY, files::disk::save::is_temporary, infra::guard::NOTICE};
use pepe_ui::text::Phrase;
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

/// Читает файл и сравнивает с `contents`.
pub(super) fn compare(world: &dyn System, path: &Path, contents: &[Content]) -> Check {
    let stamp = match world.stamp(path) {
        Ok(Some(stamp)) => stamp,
        Ok(None) => return Check::Gone,
        Err(_) => return Check::Unknown,
    };
    let wanted = contents.first().map(|it| it.snapshot.encoding());
    let (buffer, stamp) = match world.read(path, wanted) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Check::Gone,
        Err(error) => {
            let error = Some(error.to_string());

            return Check::Unread { stamp, error };
        }
    };
    let mut ours = contents.iter();
    match ours.find(|it| buffer.same_as(&it.snapshot)) {
        Some(Content { snapshot, state }) => Check::Ours {
            revision: snapshot.revision(),
            state: *state,
            stamp,
        },
        None => Check::Other { buffer, stamp },
    }
}

impl Disk {
    /// Нынешний текст и последнее записанное файла.
    fn contents(&self, path: &PathBuf, text: &TextView) -> Vec<Content> {
        let now = Content {
            snapshot: text.snapshot.clone(),
            state: text.state,
        };
        let own = self.own.get(path).and_then(|own| own.last.clone());

        [now].into_iter().chain(own.filter(of(text))).collect()
    }

    /// Сверяет открытый файл с диском; пишущийся сверит конец записи. Файл, который с этой
    /// отметкой не прочесть, снова не читается.
    pub(super) fn check(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        if self.writing_now.get(path).is_some() || self.live.contains(path) {
            return;
        }
        let (known, unread) = (text.disk, self.unread.get(path).copied());
        let (contents, revision) = (self.contents(path, text), text.revision());
        let (path, file) = (path.clone(), path.clone());
        let slot = RequestSlot::for_file(CHECK, &path);
        let query = Query::new(WorkQueue::Reads, move |world| match world.stamp(&file) {
            Ok(stamp) if stamp == known => Check::Same(stamp),
            Ok(Some(stamp)) if Some(stamp) == unread => Check::Unread { stamp, error: None },
            _ => compare(world, &file, &contents),
        });
        cx.query(query.in_slot(slot), move |answer| DiskMsg::Checked {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Пути сменились: о чужих - событие; сверка открытых.
    pub(super) fn seen(&mut self, mut changes: Vec<FileChange>, cx: &mut Cx<Self>) {
        let transient = |name: &std::ffi::OsStr| {
            is_temporary(name) || name.as_encoded_bytes().starts_with(COPY.as_bytes())
        };
        changes.retain(|it| !it.path.file_name().is_some_and(transient));
        let now = cx.now;
        let recent = |own: &Own| now - own.at < OWN;
        self.own.retain(|_, own| recent(own) || own.last.is_some());
        let foreign = |it: &&FileChange| !self.own.get(&it.path).is_some_and(recent);
        let foreign: Vec<&FileChange> = changes.iter().filter(foreign).collect();
        if !foreign.is_empty() {
            let moved = foreign.iter().filter(|it| it.presence);
            cx.emit(DiskEvent::Changed {
                paths: foreign.iter().map(|it| it.path.clone()).collect(),
                moved: moved.map(|it| it.path.clone()).collect(),
                all: false,
            });
        }
        for change in &changes {
            self.check(&change.path, cx);
        }
    }

    /// Слежка - за каждым каталогом, чьё содержимое показано или открыто. Прежние не
    /// перезапускаются: сказанное ими и ещё не услышанное не теряется.
    pub(super) fn listen(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&());
        let folders = cx.read::<ExpandedFolders>(&()).into_iter().flatten();
        let parents = cx.ids::<Text>().filter_map(|path| path.parent());
        let dirs = root.into_iter().chain(folders).map(PathBuf::as_path);
        let dirs = dirs
            .chain(parents)
            .filter(|dir| !dir.as_os_str().is_empty());
        let wanted: BTreeSet<&Path> = dirs.collect();
        self.watch.retain(|dir, _| wanted.contains(&**dir));
        for dir in wanted {
            if !self.watch.contains_key(dir) {
                let sub = cx.subscribe(Watch(dir.to_owned()), DiskMsg::Seen);
                self.watch.insert(dir.to_owned(), sub);
            }
        }
    }

    /// Сменилось что угодно: об этом - событие; сверка всех открытых.
    pub(super) fn sweep(&mut self, cx: &mut Cx<Self>) {
        cx.emit(DiskEvent::Changed {
            paths: Vec::new(),
            moved: Vec::new(),
            all: true,
        });
        self.check_all(cx);
    }

    pub(super) fn check_all(&mut self, cx: &mut Cx<Self>) {
        for path in cx.ids::<Text>() {
            self.check(path, cx);
        }
    }

    /// Итог сверки - против нынешней отметки текста, а не той, с которой сверяли. Не узнать,
    /// есть ли файл, - всё остаётся как есть.
    pub(super) fn checked(
        &mut self,
        path: PathBuf,
        revision: u64,
        check: Check,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if self.writing_now.get(&path).is_some() {
            return;
        }
        let seen = match &check {
            Check::Unknown => return,
            Check::Same(stamp) => *stamp,
            Check::Gone => None,
            Check::Ours { stamp, .. }
            | Check::Other { stamp, .. }
            | Check::Unread { stamp, .. } => Some(*stamp),
        };
        if seen == text.disk {
            self.asked.remove(&path, cx);
            return;
        }
        if let Some(asked) = self.asked.get_mut(&path, cx) {
            asked.seen = seen;
        }
        match check {
            // Текст с тех пор взял другую отметку.
            Check::Same(_) => self.check(&path, cx),
            Check::Unknown => {}
            Check::Gone => self.ask(path, seen, cx),
            Check::Other { .. } if text.dirty => self.ask(path, seen, cx),
            Check::Ours { .. } | Check::Other { .. } => self.accept(path, revision, check, cx),
            Check::Unread { stamp, error } => {
                self.unread.insert(path.clone(), stamp);
                if text.dirty {
                    return self.ask(path, seen, cx);
                }
                self.asked.remove(&path, cx);
                if let Some(error) = error {
                    let (path, error) = (&path.display(), &error);
                    cx.send(StatusMsg::Fail(Phrase::NotRead { path, error }.to_string()));
                }
            }
        }
    }

    /// Прочитанное - тексту; о другом тексте - сверка заново, как и о том, чего не прочесть.
    fn accept(&mut self, path: PathBuf, asked: u64, check: Check, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        match check {
            Check::Ours {
                revision,
                state,
                stamp,
            } if revision >= text.loaded => cx.send(TextsMsg::Saved {
                path,
                revision,
                state,
                stamp: Some(stamp),
            }),
            // Текст остаётся: в файле больше не текст.
            Check::Other { buffer, stamp } if text.supported && !buffer.is_supported() => {
                let said = Phrase::NoLongerText(&path.display()).to_string();
                self.unread.insert(path, stamp);
                cx.send(StatusMsg::Show(said));
            }
            Check::Other { buffer, stamp } if text.revision() == asked => {
                cx.send(TextsMsg::Reload {
                    path,
                    revision: asked,
                    buffer,
                    stamp: Some(stamp),
                });
            }
            _ => self.check(&path, cx),
        }
    }

    /// Вопрос о файле есть.
    fn ask(&mut self, path: PathBuf, seen: Option<DiskStamp>, cx: &mut Cx<Self>) {
        if self.asked.get(&path).is_none() {
            let taking = None;
            self.asked.insert(path, Asked { seen, taking }, cx);
        }
    }

    /// Читает файл, чтобы заменить им текст; вопрос стоит, пока текст не взял прочитанное, а
    /// чтение одно.
    pub(super) fn take(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let (contents, revision) = (self.contents(&path, text), text.revision());
        let Some(asked) = self.asked.get_mut(&path, cx) else {
            return;
        };
        if asked.taking.is_some() {
            return;
        }
        asked.taking = Some(revision);
        let file = path.clone();
        let slot = RequestSlot::for_file(TAKE, &path);
        let query = Query::new(WorkQueue::Reads, move |world| {
            compare(world, &file, &contents)
        });
        cx.query(query.in_slot(slot), move |answer| DiskMsg::Taken {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Чтение вместо текста кончилось, чем бы ни кончилось.
    pub(super) fn taken(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<Check>,
        cx: &mut Cx<Self>,
    ) {
        let Some(asked) = self.asked.get_mut(&path, cx) else {
            return;
        };
        if asked.taking.take() != Some(revision) || self.writing_now.get(&path).is_some() {
            return;
        }
        let Answer::Fresh(check) = answer else {
            return cx.send(StatusMsg::Fail(NOTICE.into()));
        };
        if let Check::Unread {
            error: Some(error), ..
        } = &check
        {
            cx.send(StatusMsg::Fail(format!("{}: {error}", path.display())));
        }
        self.accept(path, revision, check, cx);
    }

    /// Прочитанного вместо текста никто не ждёт.
    pub(super) fn forget_taking(&mut self, cx: &mut Cx<Self>) {
        for path in self.asked.ids() {
            if let Some(asked) = self.asked.get_mut(&path, cx) {
                asked.taking = None;
            }
        }
    }
}
