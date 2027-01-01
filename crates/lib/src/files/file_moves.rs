//! Перенос и копирование файлов и директорий, общие для перетаскивания, команд "вырезать", "копировать",
//! "вставить" и переименования. О занятых именах спрашивает окошко, с диском работает фоновый
//! поток.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    files::{
        Trash,
        file_undo::{UndoStep, fingerprint},
    },
    infra::failure::Failure,
    text::{Phrase, UiText, shown},
};

/// Что делать с занятым или свободным местом назначения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CollisionPolicy {
    /// Проверка показала, что место свободно.
    Free,
    /// Место занято, нужно спросить пользователя.
    Taken,
    /// Записать под свободным именем копии ("имя копия.ext").
    Copy,
    /// Убрать занявший место файл в корзину и записать на его место.
    Replace,
    Skip,
}

/// Один путь: откуда, куда и что делать с местом назначения.
#[derive(Clone, Debug, PartialEq)]
pub struct TransferItem {
    pub from: PathBuf,
    pub to: PathBuf,
    pub policy: CollisionPolicy,
}

/// Перенос или копирование путей.
#[derive(Debug)]
pub struct Transfer {
    pub copy: bool,
    pub jobs: Vec<TransferItem>,
}

impl Transfer {
    /// Первый путь, о занятом месте которого надо спросить.
    pub fn first_collision(&self) -> Option<usize> {
        self.jobs
            .iter()
            .position(|job| job.policy == CollisionPolicy::Taken)
    }

    /// О скольких занятых местах ещё не принято решение.
    pub fn unresolved_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| job.policy == CollisionPolicy::Taken)
            .count()
    }

    /// Записывает ответ `policy` о первом занятом месте, а с `for_all` - и обо всех остальных. Путь
    /// не заменяет собой другой из этого же переноса: он получает имя копии.
    pub fn answer(&mut self, policy: CollisionPolicy, for_all: bool) {
        let mut destinations = HashSet::new();
        let mut answers_left = if for_all { usize::MAX } else { 1 };
        for job in &mut self.jobs {
            if job.policy == CollisionPolicy::Taken && answers_left > 0 {
                answers_left -= 1;
                job.policy = match policy {
                    CollisionPolicy::Replace if destinations.contains(&job.to) => {
                        CollisionPolicy::Copy
                    }
                    policy => policy,
                };
            }
            // Пропущенный путь и копия этого места не занимают.
            if !matches!(job.policy, CollisionPolicy::Skip | CollisionPolicy::Copy) {
                destinations.insert(job.to.clone());
            }
        }
    }
}

/// Отказ положить директорию в неё саму.
fn into_itself(copy: bool) -> UiText {
    match copy {
        true => UiText::CannotCopyIntoItself,
        false => UiText::CannotMoveIntoItself,
    }
}

/// Места назначения для `paths` при переносе или копировании (`copy`) в директорию `dir`. Путь внутри
/// другого из `paths` идёт вместе с ним. Перенос в ту же директорию пропускается, а копия в той же директории
/// получает имя копии. `Err` - директорию пытаются положить в неё саму или в её поддиректорию.
pub fn plan(paths: &[PathBuf], dir: &Path, copy: bool) -> Result<Vec<TransferItem>, UiText> {
    let top_paths = paths.iter().filter(|path| {
        !paths
            .iter()
            .any(|other| other != *path && path.starts_with(other))
    });
    let mut jobs = Vec::new();
    for path in top_paths {
        if dir.starts_with(path) {
            return Err(into_itself(copy));
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        let destination = dir.join(name);
        let policy = match (destination == *path, copy) {
            (true, false) => continue,
            (true, true) => CollisionPolicy::Copy,
            (false, _) => CollisionPolicy::Free,
        };
        jobs.push(TransferItem {
            from: path.clone(),
            to: destination,
            policy,
        });
    }

    Ok(jobs)
}

/// Имя `number`-й копии файла или директории `name`: "имя копия.ext", "имя копия 2.ext". Байты имени,
/// которые не складываются в UTF-8, остаются прежними.
fn copy_name(name: &OsStr, is_dir: bool, number: usize) -> OsString {
    let name = crate::platform::bytes(name);
    let stem_end = name
        .iter()
        .rposition(|&byte| byte == b'.')
        .filter(|&dot| dot > 0 && !is_dir)
        .unwrap_or(name.len());
    let (stem, ext) = name.split_at(stem_end);
    let suffix = Phrase::CopyName(number).to_string();

    crate::platform::os_string([stem, suffix.as_bytes(), ext].concat())
}

/// Первое свободное на диске имя копии для `destination`.
fn free_copy(destination: &Path, is_dir: bool) -> PathBuf {
    let name = destination.file_name().unwrap_or_default();
    (1..)
        .map(|number| destination.with_file_name(copy_name(name, is_dir, number)))
        .find(|path| path.symlink_metadata().is_err())
        .expect("имена копий не кончаются")
}

/// Занято ли место `to` чем-то, кроме самого `from`: там, где регистр имён не различается, файл
/// находится и под именем `to`, которое отличается только регистром.
pub(crate) fn is_taken(from: &Path, to: &Path) -> bool {
    is_taken_among(from, to, |directory| {
        let entries = fs::read_dir(directory).into_iter().flatten().flatten();

        entries.map(|entry| entry.file_name()).collect()
    })
}

/// `is_taken`, которому имена каталога перечисляет `names_in`.
fn is_taken_among(from: &Path, to: &Path, names_in: impl Fn(&Path) -> Vec<OsString>) -> bool {
    let Ok(to_metadata) = to.symlink_metadata() else {
        return false;
    };
    let is_itself = from.parent() == to.parent()
        && (from.symlink_metadata())
            .is_ok_and(|metadata| crate::platform::is_same_file(&metadata, &to_metadata));
    // У жёсткой ссылки то же содержимое, но имя в каталоге своё.
    let is_listed = || {
        let name = to.file_name().unwrap_or_default();

        (to.parent()).is_some_and(|directory| names_in(directory).iter().any(|it| it == name))
    };

    !is_itself || from == to || is_listed()
}

/// Проверяет места назначения на диске: о занятом нужно будет спросить. Место занимает и более
/// ранний путь из `jobs`.
pub fn check(mut jobs: Vec<TransferItem>) -> Vec<TransferItem> {
    let mut destinations = HashSet::new();
    for job in &mut jobs {
        let is_repeated = !destinations.insert(job.to.clone());
        if job.policy == CollisionPolicy::Free && (is_repeated || is_taken(&job.from, &job.to)) {
            job.policy = CollisionPolicy::Taken;
        }
    }

    jobs
}

/// Копирует `from` в свободное место `to` со всем содержимым и правами; ссылка копируется ссылкой.
/// При переносе (`is_move`) файлы и каталоги сохраняют и время правки с атрибутами. При ошибке созданное в `to`
/// удаляется.
fn copy_all(from: &Path, to: &Path, is_move: bool) -> io::Result<()> {
    let mut directories = Vec::new();
    copy_contents(from, to, is_move, &mut directories)?;
    // Время и права каталогов ставятся последними: время сменило бы всё, что в каталог кладут, а в
    // закрытый для записи ничего бы не положить.
    let finish = |CopiedDirectory { from, metadata, to }: CopiedDirectory| {
        if is_move {
            try_keep_time_and_attributes(&from, &metadata, &to);
        }

        fs::set_permissions(&to, metadata.permissions())
    };

    (directories.into_iter().rev().try_for_each(finish)).inspect_err(|_| _ = fs::remove_dir_all(to))
}

/// Каталог, чьё содержимое скопировано, а время и права ещё нет.
struct CopiedDirectory {
    from: PathBuf,
    metadata: fs::Metadata,
    to: PathBuf,
}

/// То же, что `copy_all`, но каталоги только собираются в `directories`, внешние раньше вложенных.
fn copy_contents(
    from: &Path,
    to: &Path,
    is_move: bool,
    directories: &mut Vec<CopiedDirectory>,
) -> io::Result<()> {
    let metadata = from.symlink_metadata()?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        return crate::platform::symlink(fs::read_link(from)?, to);
    }
    if !file_type.is_dir() && !file_type.is_file() {
        // Канал, сокет или устройство: чтение канала могло бы не кончиться.
        let name = crate::infra::util::name(from);
        let failure = Failure::from(Phrase::NotRegularFile(name.into()));

        return Err(io::Error::other(failure));
    }
    if !file_type.is_dir() {
        // Занятое место не затирается: удалить при ошибке можно только созданное здесь.
        fs::File::create_new(to)?;

        fs::copy(from, to).inspect_err(|_| _ = fs::remove_file(to))?;
        if is_move {
            try_keep_time_and_attributes(from, &metadata, to);
        }

        return Ok(());
    }
    crate::platform::create_private_dir(to)?;
    directories.push(CopiedDirectory {
        from: from.to_owned(),
        metadata,
        to: to.to_owned(),
    });
    let mut copy_entries = || {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let destination = to.join(entry.file_name());
            copy_contents(&entry.path(), &destination, is_move, directories)?;
        }

        Ok(())
    };

    copy_entries().inspect_err(|_| _ = fs::remove_dir_all(to))
}

/// `keep_time_and_attributes`, неудача которой остаётся в журнале: копия уже полная.
fn try_keep_time_and_attributes(from: &Path, metadata: &fs::Metadata, to: &Path) {
    if let Err(error) = keep_time_and_attributes(from, metadata, to) {
        log!("время правки {} не сохранено: {error}", to.display());
    }
}

/// Передаёт копии `to` время правки пути `from` с метаданными `metadata` и, если файловая система
/// их хранит, владельца и расширенные атрибуты.
fn keep_time_and_attributes(from: &Path, metadata: &fs::Metadata, to: &Path) -> io::Result<()> {
    // Время ставит владелец файла, даже если открыл его только для чтения.
    let copy = fs::File::options().read(true).open(to)?;
    if let Err(error) = crate::platform::copy_attributes(from, metadata, &copy)
        && !matches!(
            error.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
        )
    {
        log!("атрибуты {} не сохранены: {error}", to.display());
    }

    copy.set_modified(metadata.modified()?)
}

/// Путь `path` без символьных ссылок в каталогах, которые к нему ведут; ссылка в самом конце пути
/// не раскрывается.
fn real_path(path: &Path) -> Option<PathBuf> {
    Some(
        fs::canonicalize(path.parent()?)
            .ok()?
            .join(path.file_name()?),
    )
}

/// Почему путь не перенесён.
#[derive(Debug)]
pub(crate) enum MoveError {
    /// Всё осталось на месте.
    NotMoved(io::Error),
    /// Копия на новом месте полная, а прежнее удалено не до конца.
    SourceRemains(io::Error),
}

impl MoveError {
    /// Неудача переноса пути `from`.
    pub(crate) fn failure(self, from: &Path) -> Failure {
        let name: Arc<str> = crate::infra::util::name(from).into();
        match self {
            Self::NotMoved(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                Failure::new(Phrase::NoRights(name), error)
            }
            Self::NotMoved(error) => Failure::from(error).of(Phrase::OfFile(name)),
            Self::SourceRemains(error) => Failure::from(error).of(Phrase::SourceRemains(name)),
        }
    }
}

/// Переносит `from` в `to` переименованием, а между файловыми системами - копированием и удалением.
/// Место, которое заняли после проверки, не затирается: ошибка - `AlreadyExists`.
pub(crate) fn move_one(from: &Path, to: &Path) -> Result<(), MoveError> {
    let result = match crate::platform::rename_new(from, to) {
        // Имя меняет только регистр: место занимает сам переносимый файл.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && !is_taken(from, to) => {
            fs::rename(from, to)
        }
        result => result,
    };
    match result {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_and_remove(from, to, |from| match from.symlink_metadata()?.is_dir() {
                true => fs::remove_dir_all(from),
                false => fs::remove_file(from),
            })
        }
        result => result.map_err(MoveError::NotMoved),
    }
}

/// Переносит `from` в `to` копией; прежнее место очищает `remove`.
fn copy_and_remove(
    from: &Path,
    to: &Path,
    remove: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), MoveError> {
    copy_all(from, to, true).map_err(MoveError::NotMoved)?;
    // Источник удаляется, только когда копия на диске: иначе при сбое питания не осталось бы ни
    // того, ни другого.
    if let Err(error) = crate::platform::sync_volume(to.parent().unwrap_or(to)) {
        let _ = match to.is_dir() {
            true => fs::remove_dir_all(to),
            false => fs::remove_file(to),
        };

        return Err(MoveError::NotMoved(error));
    }

    remove(from).map_err(MoveError::SourceRemains)
}

/// Путь, который лежит на новом месте целиком.
#[derive(Debug, PartialEq)]
pub struct TransferredPath {
    pub destination: PathBuf,
    /// Почему прежнее место перенесённого очищено не до конца.
    pub remains: Option<Failure>,
}

/// Есть ли в `path` всё, что лежит в его копии `copy`.
fn has_all_of(path: &Path, copy: &Path) -> bool {
    let is_there = |path: &Path| path.symlink_metadata().is_ok();
    if copy.is_symlink() || !copy.is_dir() {
        return is_there(path);
    }
    let Ok(entries) = fs::read_dir(copy) else {
        return false;
    };

    is_there(path)
        && entries.into_iter().all(|entry| {
            entry.is_ok_and(|entry| has_all_of(&path.join(entry.file_name()), &entry.path()))
        })
}

/// Переносит или копирует путь `job`; `Ok(None)` - путь пропущен. Шаги отмены дописываются в `undo`
/// в обратном порядке, возвраты из корзины - без меток: их даёт `label_restores`.
pub fn transfer_one(
    job: &TransferItem,
    copy: bool,
    undo: &mut Vec<UndoStep>,
    trash: &dyn Trash,
) -> Result<Option<TransferredPath>, Failure> {
    let place = |from: &Path, to: &Path| match copy {
        true => copy_all(from, to, false).map_err(MoveError::NotMoved),
        false => move_one(from, to),
    };

    transfer_with(job, copy, (undo, trash), place)
}

/// То же, что `transfer_one`; переносит или копирует `place`.
fn transfer_with(
    job: &TransferItem,
    copy: bool,
    (undo, trash): (&mut Vec<UndoStep>, &dyn Trash),
    place: impl FnOnce(&Path, &Path) -> Result<(), MoveError>,
) -> Result<Option<TransferredPath>, Failure> {
    let is_dir = job.from.is_dir();
    let (real_from, real_to) = (real_path(&job.from), real_path(&job.to));
    // Директория назначения может лежать внутри копируемой и под другим именем, через ссылку.
    let is_into_itself = real_from
        .as_ref()
        .zip(real_to.as_ref())
        .is_some_and(|(from, to)| to.parent().is_some_and(|dir| dir.starts_with(from)));
    if is_into_itself && job.policy != CollisionPolicy::Skip {
        return Err(into_itself(copy).into());
    }
    // Переносимое лежит внутри того, что занимает место: вместе с ним оно ушло бы в корзину.
    let is_inside_taken = job.from.starts_with(&job.to)
        || real_from
            .zip(real_to)
            .is_some_and(|(from, to)| from.starts_with(to));
    if job.policy == CollisionPolicy::Replace && is_inside_taken {
        return Err(Phrase::Exists(shown(crate::infra::util::name(&job.to))).into());
    }
    let mut is_replaced = false;
    let destination = match job.policy {
        CollisionPolicy::Skip | CollisionPolicy::Taken => return Ok(None),
        CollisionPolicy::Copy => free_copy(&job.to, is_dir),
        CollisionPolicy::Replace => {
            trash.discard(&job.to)?;
            is_replaced = true;
            undo.push(UndoStep::unlabelled_restore(&job.to));
            job.to.clone()
        }
        CollisionPolicy::Free => job.to.clone(),
    };
    // Место могли занять уже после проверки: затирать его нельзя.
    if is_taken(&job.from, &destination) {
        return Err(Phrase::Exists(shown(crate::infra::util::name(&destination))).into());
    }
    let result = place(&job.from, &destination);
    match (&result, copy) {
        (Err(MoveError::NotMoved(_)), _) => {
            // Место осталось свободным: заменённый файл возвращается сразу, без отмены.
            if is_replaced
                && let Some(label) = trash.labels(std::slice::from_ref(&job.to)).pop().flatten()
                && trash.restorer()(&label).is_ok()
            {
                undo.pop();
            }
        }
        (Ok(()), false) => undo.push(UndoStep::Move {
            from: destination.clone(),
            to: job.from.clone(),
        }),
        // От прежнего места осталась часть: остальное есть только в копии, и убирать её нельзя.
        // Заменённый файл возвращать тоже некуда, он остаётся в корзине.
        (Err(MoveError::SourceRemains(_)), _) if !has_all_of(&job.from, &destination) => {
            if is_replaced {
                undo.pop();
            }
        }
        // Прежнее место цело: лишней стала копия.
        (Ok(()), true) | (Err(MoveError::SourceRemains(_)), _) => undo.push(UndoStep::Trash {
            path: destination.clone(),
            mark: fingerprint(&destination),
        }),
    }

    let transferred = |remains| {
        Ok(Some(TransferredPath {
            destination: destination.clone(),
            remains,
        }))
    };
    match result {
        Ok(()) => transferred(None),
        Err(error @ MoveError::SourceRemains(_)) => transferred(Some(error.failure(&job.from))),
        Err(MoveError::NotMoved(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
            Err(Phrase::Exists(shown(crate::infra::util::name(&destination))).into())
        }
        Err(error) => Err(error.failure(&job.from)),
    }
}

/// Директория, в которую попадёт перетаскиваемое: директория строки `row` (для файла - его директория), а над
/// остальной панелью (`is_over_panel`) - корень проекта.
pub fn drop_dir(
    tree: &pepe_core::Tree,
    row: Option<usize>,
    is_over_panel: bool,
) -> Option<PathBuf> {
    match row {
        Some(row) => {
            let node = tree.nodes().get(row)?;
            match node.dir {
                true => Some(node.path.clone()),
                false => node.path.parent().map(Path::to_owned),
            }
        }
        None if is_over_panel => Some(tree.root().to_owned()),
        None => None,
    }
}

/// Изменит ли что-нибудь перетаскивание `paths` в директорию `dir`.
pub fn can_drop(paths: &[PathBuf], dir: &Path, copy: bool) -> bool {
    plan(paths, dir, copy).is_ok_and(|jobs| !jobs.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        files::{RestoreError, Restorer, tests::NoTrash},
        infra::util::TempDir,
    };

    /// Итог удавшегося переноса или копирования.
    fn placed(destination: PathBuf) -> Result<Option<TransferredPath>, Failure> {
        Ok(Some(TransferredPath {
            destination,
            remains: None,
        }))
    }

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn plan_refuses_a_folder_into_itself_and_skips_what_is_already_there() {
        let into_self = plan(&paths(&["/p/src"]), Path::new("/p/src/app"), false);
        assert_eq!(into_self, Err(UiText::CannotMoveIntoItself));
        assert!(plan(&paths(&["/p/src"]), Path::new("/p/src"), true).is_err());
        // Перенос в ту же директорию ничего не делает, а копия в ней получает имя копии.
        assert_eq!(
            plan(&paths(&["/p/a.rs"]), Path::new("/p"), false),
            Ok(vec![])
        );
        let copied = plan(&paths(&["/p/a.rs"]), Path::new("/p"), true).unwrap();
        assert_eq!(copied[0].policy, CollisionPolicy::Copy);
        // Путь внутри другого выделенного идёт вместе с ним; похожее имя - не внутри.
        let jobs = plan(
            &paths(&["/p/src", "/p/src/a.rs", "/p/srcx"]),
            Path::new("/q"),
            false,
        );
        let destinations: Vec<PathBuf> = jobs.unwrap().into_iter().map(|job| job.to).collect();
        assert_eq!(destinations, paths(&["/q/src", "/q/srcx"]));
    }

    #[test]
    fn copy_names_go_before_the_extension() {
        let name = |name: &str, is_dir, number| copy_name(name.as_ref(), is_dir, number);
        assert_eq!(name("a.rs", false, 1), "a копия.rs");
        assert_eq!(name("a.tar.gz", false, 2), "a.tar копия 2.gz");
        assert_eq!(name(".env", false, 1), ".env копия");
        assert_eq!(name("v1.2", true, 3), "v1.2 копия 3");
    }

    #[test]
    fn copy_keeps_the_bytes_of_a_name_not_in_utf8() {
        let dir = TempDir::new("moves-bytes");
        let source = dir.join(crate::platform::os_str(b"a\xff.rs").unwrap());
        fs::write(&source, "a").unwrap();
        let jobs = check(plan(&[source], &dir, true).unwrap());
        let copy = transfer_one(&jobs[0], true, &mut Vec::new(), &NoTrash);
        let name = [b"a\xff", " копия".as_bytes(), b".rs"].concat();
        assert_eq!(
            copy,
            placed(dir.join(crate::platform::os_str(&name).unwrap()))
        );
        assert_eq!(fs::read_dir(&*dir).unwrap().count(), 2);
    }

    #[test]
    fn answers_go_to_one_or_all_taken_places() {
        let job = |to: &str, policy| TransferItem {
            from: "/a".into(),
            to: to.into(),
            policy,
        };
        let mut transfer = Transfer {
            copy: false,
            jobs: vec![
                job("/b", CollisionPolicy::Free),
                job("/c", CollisionPolicy::Taken),
                job("/d", CollisionPolicy::Taken),
            ],
        };
        assert_eq!(
            (transfer.first_collision(), transfer.unresolved_count()),
            (Some(1), 2)
        );
        transfer.answer(CollisionPolicy::Skip, false);
        assert_eq!(
            (transfer.first_collision(), transfer.unresolved_count()),
            (Some(2), 1)
        );
        transfer.answer(CollisionPolicy::Replace, true);
        assert_eq!(transfer.first_collision(), None);
        assert_eq!(transfer.jobs[2].policy, CollisionPolicy::Replace);
    }

    /// Копия ложится под другим именем и места не занимает: следующий одноимённый путь заменяет
    /// прежний файл, как и велено.
    #[test]
    fn copy_does_not_take_the_place_of_the_next_path() {
        for (first_answer, second_policy) in [
            (CollisionPolicy::Copy, CollisionPolicy::Replace),
            (CollisionPolicy::Skip, CollisionPolicy::Replace),
            (CollisionPolicy::Replace, CollisionPolicy::Copy),
        ] {
            let job = |from: &str| TransferItem {
                from: from.into(),
                to: "/d/a".into(),
                policy: CollisionPolicy::Taken,
            };
            let mut transfer = Transfer {
                copy: false,
                jobs: vec![job("/x/a"), job("/y/a")],
            };
            transfer.answer(first_answer, false);
            transfer.answer(CollisionPolicy::Replace, false);
            let policies = [transfer.jobs[0].policy, transfer.jobs[1].policy];
            assert_eq!(policies, [first_answer, second_policy]);
        }
    }

    /// Корзина-каталог: метка заменённого файла - его имя в ней.
    struct FolderTrash {
        folder: TempDir,
        replaced_name: &'static str,
        place: PathBuf,
    }

    impl Trash for FolderTrash {
        fn discard(&self, path: &Path) -> Result<(), Failure> {
            fs::rename(path, self.folder.join(path.file_name().unwrap())).unwrap();

            Ok(())
        }

        fn labels(&self, paths: &[PathBuf]) -> Vec<Option<std::ffi::OsString>> {
            vec![Some(self.replaced_name.into()); paths.len()]
        }

        fn restorer(&self) -> Restorer<'_> {
            Box::new(|id| {
                fs::rename(self.folder.join(id), &self.place)
                    .map_err(|error| RestoreError::Failed(error.into()))
            })
        }
    }

    /// Директория, которую переносят на место файла `dst` с текстом "old", и корзина для него.
    fn replacing(name: &str) -> (TempDir, TransferItem, FolderTrash) {
        let dir = TempDir::new(name);
        let (from, to) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(from.join("inner")).unwrap();
        fs::write(from.join("inner/a.rs"), "a").unwrap();
        fs::write(&to, "old").unwrap();
        let trash = FolderTrash {
            folder: TempDir::new(&format!("{name}-trash")),
            replaced_name: "dst",
            place: to.clone(),
        };
        let job = TransferItem {
            from,
            to,
            policy: CollisionPolicy::Replace,
        };

        (dir, job, trash)
    }

    /// Выполняет шаги отмены в том порядке, в каком их выполняет история.
    fn undo(mut steps: Vec<UndoStep>, trash: &FolderTrash) {
        crate::files::file_undo::label_restores(&mut steps, trash);
        steps.reverse();
        let operation_name = UiText::ActMoving.into();
        let record = crate::files::file_undo::UndoRecord {
            operation_name,
            steps,
        };
        let outcome = crate::files::file_undo::run(record, true, trash);
        assert_eq!(outcome.error, None);
    }

    #[test]
    fn copy_whose_source_remains_can_be_undone() {
        let (_dir, job, trash) = replacing("moves-remains");
        let mut steps = Vec::new();
        let place = |from: &Path, to: &Path| {
            copy_and_remove(from, to, |_| Err(io::Error::other("источник занят")))
        };
        let result = transfer_with(&job, false, (&mut steps, &trash), place);
        let transferred = result.unwrap().unwrap();
        assert_eq!(transferred.destination, job.to);
        let error = transferred.remains.unwrap();
        assert!(error.full_text().contains("не до конца"), "{error}");
        assert!(job.to.join("inner/a.rs").exists(), "копия полная");
        // Корзина хранит убранное по имени: копия ложится рядом с прежним файлом.
        fs::rename(trash.folder.join("dst"), trash.folder.join("old")).unwrap();
        let trash = FolderTrash {
            replaced_name: "old",
            ..trash
        };
        undo(steps, &trash);
        assert_eq!(fs::read_to_string(&job.to).unwrap(), "old");
        assert!(job.from.join("inner/a.rs").exists());
    }

    /// Часть прежнего места уже стёрта: отмена не трогает единственную полную копию.
    #[test]
    fn only_full_copy_is_not_undone_away() {
        for policy in [CollisionPolicy::Replace, CollisionPolicy::Copy] {
            let (_dir, mut job, trash) = replacing("moves-lost");
            job.policy = policy;
            fs::write(job.from.join("b.rs"), "b").unwrap();
            let mut steps = Vec::new();
            let place = |from: &Path, to: &Path| {
                copy_and_remove(from, to, |from| {
                    fs::remove_file(from.join("b.rs"))?;

                    Err(io::Error::other("источник занят"))
                })
            };
            let result = transfer_with(&job, false, (&mut steps, &trash), place);
            let transferred = result.unwrap().unwrap();
            assert!(transferred.remains.is_some());
            assert!(transferred.destination.join("b.rs").exists());
            assert!(transferred.destination.join("inner/a.rs").exists());
            assert_eq!(steps, [], "{policy:?}");
        }
    }

    #[test]
    fn copied_folder_keeps_its_modes() {
        let dir = TempDir::new("moves-modes");
        let (source, copy) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(source.join("inner")).unwrap();
        fs::write(source.join("inner/a.rs"), "a").unwrap();
        let modes = [("", 0o700), ("inner", 0o555), ("inner/a.rs", 0o640)];
        for (name, mode) in modes.iter().rev() {
            crate::platform::set_mode(&source.join(name), *mode).unwrap();
        }
        let result = copy_all(&source, &copy, false);
        let copied = modes.map(|(name, _)| {
            let mode = crate::platform::mode(&copy.join(name));

            (name, mode.unwrap_or_default() & 0o777)
        });
        // Иначе временный каталог не удалить. У неудавшейся копии директории может и не быть.
        for directory in [&source, &copy] {
            let _ = crate::platform::set_mode(&directory.join("inner"), 0o755);
        }
        result.unwrap();
        assert_eq!(copied, modes);
    }

    #[test]
    fn paths_of_one_batch_do_not_replace_each_other() {
        let dir = TempDir::new("moves-same-names");
        for name in ["a", "b", "c"] {
            fs::create_dir(dir.join(name)).unwrap();
            fs::write(dir.join(name).join("x.rs"), name).unwrap();
        }
        let sources = [dir.join("a/x.rs"), dir.join("b/x.rs")];
        let mut transfer = Transfer {
            copy: false,
            jobs: check(plan(&sources, &dir.join("c"), false).unwrap()),
        };
        assert_eq!(transfer.unresolved_count(), 2);
        transfer.answer(CollisionPolicy::Replace, true);
        let policies = [CollisionPolicy::Replace, CollisionPolicy::Copy];
        assert_eq!([transfer.jobs[0].policy, transfer.jobs[1].policy], policies);
        // На свободное место из двух одноимённых путей без вопроса встаёт только первый.
        let jobs = check(plan(&sources, &dir.join("a/.."), false).unwrap());
        let policies = [CollisionPolicy::Free, CollisionPolicy::Taken];
        assert_eq!([jobs[0].policy, jobs[1].policy], policies);
    }

    /// Сокет или канал среди файлов директории скопировать нельзя.
    #[test]
    fn failed_copy_leaves_nothing_and_the_replaced_file_comes_back() {
        const ERROR: &str = "src: s: не обычный файл";
        for make_special in [crate::platform::socket, crate::platform::fifo] {
            let (_dir, job, trash) = replacing("moves-failed");
            make_special(&job.from.join("inner/s")).unwrap();
            let mut steps = Vec::new();
            let error = transfer_one(&job, true, &mut steps, &trash).unwrap_err();
            assert_eq!(error.to_string(), ERROR);
            assert_eq!(fs::read_to_string(&job.to).unwrap(), "old");
            assert_eq!(steps, []);
            // Корзина не вернула файл сразу: его вернёт отмена.
            let closed_trash = FolderTrash {
                place: job.to.join("нет такой директории"),
                ..trash
            };
            let error = transfer_one(&job, true, &mut steps, &closed_trash).unwrap_err();
            assert_eq!(error.to_string(), ERROR);
            assert!(!job.to.exists(), "остаток копии удалён");
            let trash = FolderTrash {
                place: job.to.clone(),
                ..closed_trash
            };
            undo(steps, &trash);
            assert_eq!(fs::read_to_string(&job.to).unwrap(), "old");
        }
    }

    #[test]
    fn move_by_a_copy_keeps_the_time_and_the_attributes() {
        let dir = TempDir::new("moves-time");
        let (source, destination) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(source.join("inner")).unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        for (name, mode) in [("a.rs", 0o644), ("inner/read-only.rs", 0o444)] {
            let file = fs::File::create_new(source.join(name)).unwrap();
            file.set_modified(time).unwrap();
            crate::platform::set_mode(&source.join(name), mode).unwrap();
        }
        // Время каталогов ставится после их содержимого.
        for name in ["inner", ""] {
            let directory = fs::File::open(source.join(name)).unwrap();
            directory.set_modified(time).unwrap();
        }
        let modified = |path: PathBuf| fs::metadata(path).unwrap().modified().unwrap();
        // У копии, а не переноса, время своё.
        let copy = dir.join("copy");
        copy_all(&source, &copy, false).unwrap();
        assert_ne!(modified(copy.join("a.rs")), time);
        let has_attribute = match crate::platform::set_attribute(&source.join("a.rs"), "v") {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::Unsupported => false,
            Err(error) => panic!("атрибут не записан: {error}"),
        };
        copy_and_remove(&source, &destination, |from| fs::remove_dir_all(from)).unwrap();
        assert!(!source.exists());
        for name in ["a.rs", "inner/read-only.rs", "inner", ""] {
            assert_eq!(modified(destination.join(name)), time, "{name}");
        }
        if has_attribute {
            let value = crate::platform::attribute_value(&destination.join("a.rs"));
            assert_eq!(value.unwrap(), "v");
        }
    }

    #[test]
    fn folder_does_not_go_into_itself_through_a_link() {
        let dir = TempDir::new("moves-link");
        let (source, link) = (dir.join("src"), dir.join("link"));
        fs::create_dir_all(source.join("inner")).unwrap();
        fs::write(source.join("a.rs"), "a").unwrap();
        crate::platform::symlink(source.join("inner"), &link).unwrap();
        for copy in [true, false] {
            let jobs = check(plan(std::slice::from_ref(&source), &link, copy).unwrap());
            let result = transfer_one(&jobs[0], copy, &mut Vec::new(), &NoTrash);
            assert_eq!(result, Err(into_itself(copy).into()));
            assert_eq!(fs::read_dir(source.join("inner")).unwrap().count(), 0);
        }
        // Ссылку на директорию можно положить в саму директорию: копируется ссылка, а не содержимое.
        let jobs = check(plan(std::slice::from_ref(&link), &source, true).unwrap());
        assert!(transfer_one(&jobs[0], true, &mut Vec::new(), &NoTrash).is_ok());
        assert!(
            fs::symlink_metadata(source.join("link"))
                .unwrap()
                .is_symlink()
        );
        // Файл, который занимает своё же место под другим именем, в корзину не уходит.
        crate::platform::symlink(&source, dir.join("alias")).unwrap();
        let itself = TransferItem {
            from: source.join("a.rs"),
            to: dir.join("alias/a.rs"),
            policy: CollisionPolicy::Replace,
        };
        assert!(transfer_one(&itself, true, &mut Vec::new(), &NoTrash).is_err());
        assert_eq!(fs::read_to_string(source.join("a.rs")).unwrap(), "a");
    }

    #[test]
    fn disk_work_moves_copies_and_keeps_both() {
        let dir = TempDir::new("moves");
        let (source, destination) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(source.join("inner")).unwrap();
        fs::write(source.join("inner/a.rs"), "a").unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("a.rs"), "old").unwrap();
        // Копия директории со всем содержимым.
        let jobs = check(plan(std::slice::from_ref(&source), &destination, true).unwrap());
        assert_eq!(jobs[0].policy, CollisionPolicy::Free);
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new(), &NoTrash),
            placed(destination.join("src"))
        );
        assert_eq!(
            fs::read_to_string(destination.join("src/inner/a.rs")).unwrap(),
            "a"
        );
        // О переносе на занятое место спрашивают; ответ "оставить оба" даёт имя копии.
        let moved_file = source.join("inner/a.rs");
        let mut jobs = check(plan(std::slice::from_ref(&moved_file), &destination, false).unwrap());
        assert_eq!(jobs[0].policy, CollisionPolicy::Taken);
        jobs[0].policy = CollisionPolicy::Copy;
        assert_eq!(
            transfer_one(&jobs[0], false, &mut Vec::new(), &NoTrash),
            placed(destination.join("a копия.rs"))
        );
        assert!(!moved_file.exists());
        assert_eq!(fs::read_to_string(destination.join("a.rs")).unwrap(), "old");
        // Следующая копия в ту же директорию получает следующее свободное имя.
        let jobs = check(plan(&[destination.join("a.rs")], &destination, true).unwrap());
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new(), &NoTrash),
            placed(destination.join("a копия 2.rs"))
        );
        // Пропущенный путь не трогается: ни сам файл, ни занятое место.
        let contents = |directory: &Path| {
            let entries = fs::read_dir(directory).unwrap();
            let mut names: Vec<_> = entries.map(|entry| entry.unwrap().file_name()).collect();
            names.sort();

            names
        };
        let names_before = contents(&destination);
        let skipped = TransferItem {
            policy: CollisionPolicy::Skip,
            ..jobs[0].clone()
        };
        assert_eq!(
            transfer_one(&skipped, true, &mut Vec::new(), &NoTrash),
            Ok(None)
        );
        assert_eq!(contents(&destination), names_before);
    }

    /// Место заняли после проверки: чужой файл остаётся.
    #[test]
    fn place_taken_after_the_check_is_not_overwritten() {
        let dir = TempDir::new("moves-raced");
        let (from, to) = (dir.join("a"), dir.join("b"));
        fs::write(&from, "свой").unwrap();
        let job = TransferItem {
            from: from.clone(),
            to: to.clone(),
            policy: CollisionPolicy::Free,
        };
        let mut undo = Vec::new();
        let result = transfer_with(&job, false, (&mut undo, &NoTrash), |from, to| {
            fs::write(to, "чужой").unwrap();

            move_one(from, to)
        });
        assert_eq!(result, Err(Phrase::Exists("b".into()).into()));
        assert_eq!(undo, []);
        assert_eq!(fs::read_to_string(&to).unwrap(), "чужой");
        assert_eq!(fs::read_to_string(&from).unwrap(), "свой");
    }

    #[test]
    fn name_that_differs_only_by_case_is_free_when_it_is_the_file_itself() {
        let dir = TempDir::new("moves-case");
        let (from, to) = (dir.join("a.rs"), dir.join("A.rs"));
        fs::write(&from, "").unwrap();
        // Жёсткая ссылка - тот же файл под двумя именами, как там, где регистр не различается; не
        // хватает только второго имени в списке каталога.
        fs::hard_link(&from, &to).unwrap();
        assert!(!is_taken_among(&from, &to, |_| vec!["a.rs".into()]));
        assert!(is_taken(&from, &to), "отдельная жёсткая ссылка");
        assert!(is_taken(&from, &from));
        assert!(!is_taken(&from, &dir.join("b.rs")));
        fs::remove_file(&to).unwrap();
        fs::write(&to, "").unwrap();
        assert!(
            is_taken_among(&from, &to, |_| vec!["a.rs".into()]),
            "другой файл"
        );
    }
}
