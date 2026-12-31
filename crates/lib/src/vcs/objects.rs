//! Содержимое файлов из истории и индекса git. Его отдаёт один живой процесс `git cat-file
//! --batch`: запускать git на каждый файл дорого.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant},
};

use super::git;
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
        let arguments = ["cat-file", "--batch"];
        let (mut command, _) = git::command(repository, &arguments, LOCAL_TIMEOUT)?;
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

    fn read(&mut self, name: &str, limit: Duration) -> Reply {
        writeln!(self.input, "{name}")?;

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
    /// Содержимое `name` (`HEAD:путь`, `:0:путь`, хеш) из репозитория с каталогом `repository`.
    /// Ответа ждёт не дольше `limit`.
    pub fn read(&self, repository: &Path, name: &str, limit: Duration) -> Reply {
        // Имена разделяет перевод строки, а возврат каретки перед ним git срезает: о таком файле
        // процесс не спросить.
        if name.contains('\n') || name.ends_with('\r') {
            return Ok(
                match git::output_in_repository(repository, &["cat-file", "blob", name], limit)? {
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
    use crate::{infra::util::TempDir, vcs::user_command::call_for_user};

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
