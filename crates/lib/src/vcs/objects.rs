//! Содержимое файлов из истории и индекса git. Его отдаёт один живой процесс `git cat-file
//! --batch`: запускать git на каждый файл дорого.

use std::{
    ffi::OsStr,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant},
};

use super::{args::GitArgs, git, path::RepoPath};
use crate::{
    infra::{
        failure::Failure,
        process::{self, LOCAL_TIMEOUT},
        process_log::ProcessLog,
    },
    text::{Phrase, shown},
};

/// Содержимое больше этого не читается: такой файл редактор не сравнивает.
pub const MAX_OBJECT_SIZE: usize = 32 << 20;

/// Что прочитать из истории или индекса.
#[derive(Clone, Debug, PartialEq)]
pub enum ObjectRef {
    /// Файл, каким он записан в ревизии.
    InCommit { revision: String, path: RepoPath },
    /// Файл в индексе: 0 - добавленный, 1, 2 и 3 - версии файла с конфликтом.
    InIndex { stage: u8, path: RepoPath },
    /// Содержимое по его хешу.
    Blob(String),
}

impl ObjectRef {
    pub fn in_commit(revision: &str, path: &RepoPath) -> Self {
        ObjectRef::InCommit {
            revision: revision.to_owned(),
            path: path.clone(),
        }
    }

    /// Имя объекта: то, что стоит перед путём, и сам путь.
    fn parts(&self) -> (String, Option<&RepoPath>) {
        match self {
            ObjectRef::InCommit { revision, path } => (format!("{revision}:"), Some(path)),
            ObjectRef::InIndex { stage, path } => (format!(":{stage}:"), Some(path)),
            ObjectRef::Blob(hash) => (hash.clone(), None),
        }
    }

    /// Имя объекта, как его читает git.
    fn name(&self) -> Vec<u8> {
        let (start, path) = self.parts();
        let mut name = start.into_bytes();
        name.extend_from_slice(path.map_or(b"", RepoPath::bytes));

        name
    }

    /// Команда, которая читает только этот объект.
    fn args(&self) -> GitArgs {
        let args = GitArgs::new("cat-file").option("blob").revisions(&[]);
        let (start, path) = self.parts();

        match path {
            Some(path) => args.word_with_path(&start, path),
            None => args.word(start),
        }
    }
}

/// Команда, которая удаётся, только если объект `name` есть в репозитории.
pub fn has_object(name: &str) -> GitArgs {
    GitArgs::new("cat-file").option("-e").revisions(&[name])
}

/// Содержимое объекта git.
#[derive(Clone, Debug, PartialEq)]
pub enum Object {
    Bytes(Vec<u8>),
    /// Такого объекта нет: файла не было в той версии.
    Missing,
    /// Объект больше `MAX_OBJECT_SIZE`.
    TooLarge,
}

type Reply = Result<Object, Failure>;

/// Живой процесс `git cat-file --batch` одного репозитория.
struct Reader {
    child: Option<Child>,
    process_log: Option<ProcessLog>,
    input: ChildStdin,
    replies: mpsc::Receiver<Reply>,
}

impl Reader {
    fn start(repository: &Path) -> Result<Self, Failure> {
        let args = GitArgs::new("cat-file").option("--batch");
        let (mut command, _) = git::command(repository, &args, LOCAL_TIMEOUT)?;
        crate::platform::own_group(&mut command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let process_log = ProcessLog::start(&command);
        let mut child = command.spawn()?;
        process_log.iter().for_each(ProcessLog::is_running);
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            process::end(child);

            return Err(Failure::new(
                Phrase::ProgramFailed(shown("git")),
                "cat-file",
            ));
        };
        let (sender, replies) = mpsc::channel();
        crate::infra::panics::spawn("содержимое из git", move || {
            let mut output = BufReader::new(output);
            while let Some(reply) = read_reply(&mut output) {
                if sender.send(reply).is_err() {
                    return;
                }
            }
        });

        Ok(Reader {
            child: Some(child),
            process_log,
            input,
            replies,
        })
    }

    fn read(&mut self, name: &[u8], limit: Duration) -> Reply {
        self.input.write_all(&[name, b"\n"].concat())?;

        (self.replies.recv_timeout(limit)).map_err(|_| {
            let seconds = shown(limit.as_secs());

            Failure::from(Phrase::NoAnswerIn(seconds))
        })?
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.child.take().into_iter().for_each(process::end);
        self.process_log
            .take()
            .into_iter()
            .for_each(ProcessLog::stopped);
    }
}

/// Читает один ответ: заголовок `<хеш> <вид> <размер>`, содержимое и перевод строки. `None` -
/// вывод кончился.
fn read_reply(output: &mut BufReader<ChildStdout>) -> Option<Reply> {
    let mut header = Vec::new();
    output.read_until(b'\n', &mut header).ok()?;
    if header.is_empty() {
        return None;
    }
    let header = String::from_utf8_lossy(&header);
    let mut fields = header.trim_end().rsplit(' ');
    let Some(size) = fields.next().and_then(|size| size.parse::<usize>().ok()) else {
        // `<имя> missing` и `<имя> ambiguous`.
        return Some(Ok(Object::Missing));
    };
    let is_blob = fields.next() == Some("blob");
    let mut content = output.take(size as u64 + 1);
    if size > MAX_OBJECT_SIZE || !is_blob {
        std::io::copy(&mut content, &mut std::io::sink()).ok()?;

        return Some(Ok(match is_blob {
            true => Object::TooLarge,
            false => Object::Missing,
        }));
    }
    let mut bytes = Vec::with_capacity(size + 1);
    content.read_to_end(&mut bytes).ok()?;
    if bytes.pop() != Some(b'\n') || bytes.len() != size {
        return None;
    }

    Some(Ok(Object::Bytes(bytes)))
}

/// Свободные процессы чтения, не больше `MAX_READERS`. Процесс, который читает, из списка вынут,
/// поэтому чтения не ждут друг друга.
#[derive(Default)]
pub struct Objects(Mutex<Vec<(PathBuf, Reader)>>);

const MAX_READERS: usize = 2;

impl Objects {
    /// Содержимое `object` из репозитория с каталогом `repository`. Ответа ждёт не дольше `limit`.
    pub fn read_object(&self, repository: &Path, object: &ObjectRef, limit: Duration) -> Reply {
        let args = object.args();
        if let Some(refusal) = args.refusal() {
            return Err(refusal);
        }
        let arguments: Vec<&OsStr> = args.arguments().collect();

        self.read_name(repository, (&object.name(), &arguments), limit)
    }

    /// То же, что `read_object`, об объекте, названном строкой `name`: `HEAD:путь`, `:0:путь`, хеш.
    pub fn read(&self, repository: &Path, name: &str, limit: Duration) -> Reply {
        let arguments = ["cat-file", "blob", name].map(OsStr::new);

        self.read_name(repository, (name.as_bytes(), &arguments), limit)
    }

    /// Содержимое объекта по имени `name`; `arguments` - отдельная команда о нём же.
    fn read_name(
        &self,
        repository: &Path,
        (name, arguments): (&[u8], &[&OsStr]),
        limit: Duration,
    ) -> Reply {
        // Имена разделяет перевод строки, а возврат каретки перед ним git срезает: о таком файле
        // процесс не спросить.
        if name.contains(&b'\n') || name.ends_with(b"\r") {
            return Ok(
                match git::output_in_repository(repository, arguments, limit)? {
                    Some(bytes) if bytes.len() > MAX_OBJECT_SIZE => Object::TooLarge,
                    Some(bytes) => Object::Bytes(bytes),
                    None => Object::Missing,
                },
            );
        }
        let started_at = Instant::now();
        if let Some(mut reader) = self.take(repository) {
            match reader.read(name, limit) {
                Ok(object) => {
                    self.put_back(repository, reader);

                    return Ok(object);
                }
                Err(error) if started_at.elapsed() >= limit => return Err(error),
                Err(_) => {}
            }
        }
        // Свободного процесса нет, или он кончился: его могли убить.
        let mut reader = Reader::start(repository)?;
        let object = reader.read(name, limit.saturating_sub(started_at.elapsed()))?;
        self.put_back(repository, reader);

        Ok(object)
    }

    fn readers(&self) -> MutexGuard<'_, Vec<(PathBuf, Reader)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self, repository: &Path) -> Option<Reader> {
        let mut readers = self.readers();
        let index = readers.iter().position(|(it, _)| it == repository)?;

        Some(readers.remove(index).1)
    }

    fn put_back(&self, repository: &Path, reader: Reader) {
        let mut readers = self.readers();
        let same = readers.iter().position(|(it, _)| it == repository);
        let extra = same.or((readers.len() >= MAX_READERS).then_some(0));
        let old_reader = extra.map(|index| readers.remove(index));
        readers.push((repository.to_owned(), reader));
        drop(readers);
        // Процесс завершается уже без замка.
        drop(old_reader);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{
        infra::util::TempDir,
        vcs::{
            test_repository::{ODD_NAMES, OddRepository, git_line, odd_path, text_of},
            user_command::call_for_user,
        },
    };

    fn repository(name: &str) -> TempDir {
        let root = TempDir::new(name);
        let run = |arguments: &[&str]| call_for_user(&root, arguments, LOCAL_TIMEOUT).unwrap();
        run(&["init", "-q"]);
        fs::create_dir(root.join("директория")).unwrap();
        fs::write(root.join("директория/с пробелом"), "раз\nдва").unwrap();
        fs::write(root.join("пусто"), "").unwrap();
        fs::write(root.join("две\nстроки"), "x").unwrap();
        run(&["add", "-A"]);
        let author = ["-c", "user.name=t", "-c", "user.email=t@t"];
        run(&[&author[..], &["commit", "-q", "-m", "a"]].concat());

        root
    }

    fn text(text: &str) -> Reply {
        Ok(Object::Bytes(text.into()))
    }

    #[test]
    fn one_process_answers_about_many_files() {
        let root = repository("objects");
        let objects = Objects::default();
        let read = |name| objects.read(&root, name, LOCAL_TIMEOUT);
        assert_eq!(read("HEAD:директория/с пробелом"), text("раз\nдва"));
        let first_id = objects.0.lock().unwrap()[0].1.child.as_ref().unwrap().id();
        assert_eq!(read("HEAD:пусто"), text(""));
        assert_eq!(read("HEAD:нет такого"), Ok(Object::Missing));
        assert_eq!(read("HEAD:директория"), Ok(Object::Missing), "каталог");
        assert_eq!(read("HEAD:две\nстроки"), text("x"));
        fs::write(root.join("пусто"), "полно").unwrap();
        call_for_user(&root, &["add", "-A"], LOCAL_TIMEOUT).unwrap();
        assert_eq!(read(":0:пусто"), text("полно"), "индекс читается заново");
        let last_id = objects.0.lock().unwrap()[0].1.child.as_ref().unwrap().id();
        assert_eq!(first_id, last_id);
    }

    /// У каждого имени читается его файл, а не соседний, в каком бы порядке их ни спрашивали.
    #[test]
    fn every_name_has_its_own_content() {
        let repository = OddRepository::new("objects-odd");
        let objects = Objects::default();
        let read = |object| objects.read_object(&repository.root, &object, LOCAL_TIMEOUT);
        for name in ODD_NAMES {
            let path = odd_path(name);
            let content = Ok(Object::Bytes(text_of(name)));
            assert_eq!(
                read(ObjectRef::in_commit("HEAD", &path)),
                content,
                "{path:?}"
            );
            let in_index = ObjectRef::InIndex { stage: 0, path };
            assert_eq!(read(in_index), content);
        }
        let missing = ObjectRef::in_commit("HEAD", &"нет\nтакого".into());
        assert_eq!(read(missing), Ok(Object::Missing));
        let hash = git_line(&repository.root, &["rev-parse", "HEAD:f"]);
        let blob = Object::Bytes(text_of(b"f"));
        assert_eq!(read(ObjectRef::Blob(hash)), Ok(blob));
    }

    /// Имя, которое кончается на возврат каретки, - другой файл, а не соседний без него.
    #[test]
    fn name_with_a_trailing_carriage_return_is_its_own_file() {
        let root = repository("objects-return");
        for (name, text) in [
            ("f", "без возврата"),
            ("f\r", "с возвратом"),
            ("g\rh", "внутри"),
        ] {
            fs::write(root.join(name), text).unwrap();
        }
        call_for_user(&root, &["add", "-A"], LOCAL_TIMEOUT).unwrap();
        let objects = Objects::default();
        let read = |name| objects.read(&root, name, LOCAL_TIMEOUT);
        assert_eq!(read(":0:f"), text("без возврата"));
        assert_eq!(read(":0:f\r"), text("с возвратом"));
        assert_eq!(read(":0:g\rh"), text("внутри"));
        assert_eq!(read("HEAD:f\r"), Ok(Object::Missing));
    }

    #[test]
    fn dead_process_is_replaced() {
        let root = repository("objects-dead");
        let objects = Objects::default();
        assert_eq!(objects.read(&root, "HEAD:пусто", LOCAL_TIMEOUT), text(""));
        {
            let mut readers = objects.0.lock().unwrap();
            let child = readers[0].1.child.as_mut().unwrap();
            child.kill().unwrap();
            child.wait().unwrap();
        }
        let result = objects.read(&root, "HEAD:пусто", LOCAL_TIMEOUT);
        assert_eq!(result, text(""));
    }

    /// Процесс одного репозитория молчит: чтение другого его не ждёт.
    #[test]
    fn silent_repository_does_not_delay_another_one() {
        let (silent, root) = (Path::new("/silent"), repository("objects-parallel"));
        let objects = Objects::default();
        let mut reader = Reader::start(&root).unwrap();
        let (_sender, replies) = mpsc::channel();
        reader.replies = replies;
        objects.put_back(silent, reader);
        let limit = Duration::from_secs(5);
        let started_at = std::time::Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| objects.read(silent, "HEAD:пусто", limit));
            while !objects.readers().is_empty() {
                std::thread::yield_now();
            }
            assert_eq!(objects.read(&root, "HEAD:пусто", LOCAL_TIMEOUT), text(""));
            assert!(started_at.elapsed() < limit);
        });
    }

    #[test]
    fn folder_without_a_repository_is_refused() {
        let root = TempDir::new("objects-none");
        let objects = Objects::default();
        assert!(objects.read(&root, "HEAD:a", LOCAL_TIMEOUT).is_err());
        assert!(objects.0.lock().unwrap().is_empty());
    }

    /// Живой процесс молчит весь срок: новый не запускается, и ждать дольше срока не приходится.
    #[test]
    fn silence_is_not_waited_out_twice() {
        let root = repository("objects-silent");
        let objects = Objects::default();
        let mut reader = Reader::start(&root).unwrap();
        let (_sender, replies) = mpsc::channel();
        reader.replies = replies;
        objects.put_back(&root, reader);
        let limit = Duration::from_millis(300);
        assert!(objects.read(&root, "HEAD:пусто", limit).is_err());
        assert!(objects.readers().is_empty(), "молчавший процесс завершён");
    }
}
