//! Файлы Git LFS: указатель, который лежит на диске вместо нескачанного содержимого, и команды,
//! которые его скачивают.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read},
    ops::Range,
    path::Path,
};

use super::{args::GitArgs, path::RepoPath};

/// Программа, без которой git не знает команды `lfs`.
pub const PROGRAM: &str = "git-lfs";

/// Указатель короче этого: файл не меньше им быть не может.
const MAX_POINTER_SIZE: u64 = 1024;
const VERSION_LINE: &str = "version https://git-lfs.github.com/spec/v1";
const HASH_LEN: usize = 64;

/// Указатель LFS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pointer {
    /// Указатель, каким он записан на диске.
    pub text: String,
    /// Размер самого файла в байтах.
    pub size: u64,
}

impl Pointer {
    /// Разбирает содержимое файла; `None` - это не указатель.
    pub fn parse(bytes: &[u8]) -> Option<Pointer> {
        if bytes.len() as u64 >= MAX_POINTER_SIZE {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.lines();
        if lines.next()? != VERSION_LINE {
            return None;
        }
        let (mut has_hash, mut size) = (false, None);
        for line in lines {
            let (key, value) = line.split_once(' ')?;
            match key {
                "oid" => {
                    let hash = value.strip_prefix("sha256:")?;
                    let is_digit = |byte: u8| byte.is_ascii_hexdigit();
                    has_hash = hash.len() == HASH_LEN && hash.bytes().all(is_digit);
                }
                "size" => size = value.parse().ok(),
                // Расширения вида `ext-0-имя`.
                _ => {}
            }
        }

        Some(Pointer {
            text: text.to_owned(),
            size: size.filter(|_| has_hash)?,
        })
    }

    /// Читает указатель из файла `path`. Файл другого размера не читается, а у остальных - только
    /// начало.
    pub fn read(path: &Path) -> io::Result<Option<Pointer>> {
        let metadata = std::fs::metadata(path)?;
        let is_possible = |len: u64| (VERSION_LINE.len() as u64..MAX_POINTER_SIZE).contains(&len);
        if !metadata.is_file() || !is_possible(metadata.len()) {
            return Ok(None);
        }
        let mut file = File::open(path)?;
        let mut bytes = vec![0; VERSION_LINE.len()];
        match file.read_exact(&mut bytes) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            result => result?,
        }
        if bytes != VERSION_LINE.as_bytes() {
            return Ok(None);
        }
        file.take(MAX_POINTER_SIZE).read_to_end(&mut bytes)?;

        Ok(Pointer::parse(&bytes))
    }
}

/// Имена файлов каталога `directory`, вместо которых на диске лежат указатели, по порядку.
pub fn pointers_in(directory: &Path) -> Vec<OsString> {
    let entries = std::fs::read_dir(directory).into_iter().flatten().flatten();
    let pointers = entries.filter(|entry| {
        let is_file = entry.file_type().is_ok_and(|it| it.is_file());

        is_file && matches!(Pointer::read(&entry.path()), Ok(Some(_)))
    });
    let mut names: Vec<OsString> = pointers.map(|entry| entry.file_name()).collect();
    names.sort();

    names
}

/// Образец `git lfs` для одного файла `path`. Запятая в нём разделяет образцы, пробелы по краям
/// пропадают, прочие особые знаки значат не себя, а байты не из UTF-8 и управляющие знаки образцом
/// не передать, поэтому на их месте стоит `?`. Образец шире пути: вместе с файлом скачиваются
/// похожие на него и одноимённые из вложенных директорий.
fn include_pattern(path: &RepoPath) -> String {
    let mut pattern = String::new();
    for chunk in path.bytes().utf8_chunks() {
        let is_special = |char: char| char.is_control() || ",*?[]{}\\!".contains(char);
        let chars = chunk.valid().chars();
        pattern.extend(chars.map(|char| if is_special(char) { '?' } else { char }));
        pattern.extend(chunk.invalid().iter().map(|_| '?'));
    }
    let trimmed_pattern = pattern.trim();
    if trimmed_pattern.len() == pattern.len() {
        return pattern;
    }
    let start = pattern.len() - pattern.trim_start().len();
    let end = start + trimmed_pattern.len();
    // `?` подходит к одному байту.
    let gap = |range: Range<usize>| "?".repeat(range.len());

    [
        gap(0..start),
        trimmed_pattern.to_owned(),
        gap(end..pattern.len()),
    ]
    .concat()
}

/// Команда git для программы, выбранной в настройках: команду `lfs` git ищет в `PATH` раньше, чем
/// среди псевдонимов.
const CHOSEN_PROGRAM: &str = "chosen-lfs";
const DEFAULT_PROGRAM: &str = "lfs";

/// Запускает ли команда git с аргументом `argument` программу `git-lfs`.
pub(super) fn is_lfs(argument: &OsStr) -> bool {
    argument == DEFAULT_PROGRAM || argument == CHOSEN_PROGRAM
}

/// Скачивает содержимое файла `path` в хранилище LFS; рабочая копия не меняется. Вместе с `checkout`
/// это `git lfs pull`. `program` - путь `git-lfs` из настроек, с ним работают и фильтры файлов;
/// пустой - программа из `PATH`.
pub fn fetch(path: &RepoPath, program: &str) -> GitArgs {
    let args = lfs(program).option("fetch");

    args.word(format!("--include={}", include_pattern(path)))
}

/// Ставит скачанное содержимое файла `path` на место указателя.
pub fn checkout(path: &RepoPath, program: &str) -> GitArgs {
    let args = lfs(program).option("checkout").without_paths();

    args.word(include_pattern(path))
}

/// Команда программы `program`.
fn lfs(program: &str) -> GitArgs {
    if program.is_empty() {
        return GitArgs::new(DEFAULT_PROGRAM);
    }
    let quoted = format!("'{}'", program.replace('\'', r"'\''"));
    let settings = [
        format!("alias.{CHOSEN_PROGRAM}=!{quoted}"),
        format!("filter.lfs.process={quoted} filter-process"),
        format!("filter.lfs.smudge={quoted} smudge -- %f"),
        format!("filter.lfs.clean={quoted} clean -- %f"),
    ];

    (settings.into_iter()).fold(GitArgs::new(CHOSEN_PROGRAM), GitArgs::setting)
}

/// Команда скачивания файла `path`, какой её набрали бы в терминале.
pub fn pull_command(path: &RepoPath) -> String {
    let pattern = include_pattern(path);
    let is_plain = |char: char| char.is_alphanumeric() || "/._-+@%:=".contains(char);
    let pattern = match pattern.chars().all(is_plain) {
        true => pattern,
        false => crate::platform::shell::quoted(&pattern),
    };

    format!("git lfs pull --include={pattern}")
}

/// Ход скачивания по строке `download 1/1 148000/421806 путь`: такие строки `git-lfs` пишет в файл
/// из `GIT_LFS_PROGRESS`. `None` - строка о другом.
pub(super) fn percent(line: &str) -> Option<usize> {
    let mut fields = line.strip_prefix("download ")?.split(' ');
    let (_, total_files) = fields.next()?.split_once('/')?;
    let (done, total) = fields.next()?.split_once('/')?;
    let (done, total): (u64, u64) = (done.parse().ok()?, total.parse().ok()?);
    total_files.parse::<u64>().ok()?;

    Some((done.min(total) * 100).checked_div(total).unwrap_or(100) as usize)
}

/// Строка хода любого действия `git-lfs`: в сообщениях команды ей не место.
pub(super) fn is_progress(line: &str) -> bool {
    let mut words = line.splitn(4, ' ');
    let action = words.next().unwrap_or_default();
    let is_ratio = |word: Option<&str>| {
        let numbers = word.and_then(|word| word.split_once('/'));

        numbers
            .is_some_and(|(one, other)| one.parse::<u64>().is_ok() && other.parse::<u64>().is_ok())
    };

    matches!(
        action,
        "download" | "upload" | "checkout" | "clean" | "smudge"
    ) && is_ratio(words.next())
        && is_ratio(words.next())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{infra::util::TempDir, vcs::test_repository::odd_path};

    fn pointer_text(size: &str) -> String {
        format!(
            "{VERSION_LINE}\noid sha256:{}\nsize {size}\n",
            "4d".repeat(32)
        )
    }

    #[test]
    fn pointer_is_known_by_its_content() {
        let pointer = Pointer::parse(pointer_text("421806").as_bytes()).unwrap();
        assert_eq!(pointer.size, 421_806);
        assert!(pointer.text.ends_with("size 421806\n"));
        let extended = pointer_text("5").replace("oid", "ext-0-foo sha256:00\noid");
        assert_eq!(Pointer::parse(extended.as_bytes()).unwrap().size, 5);
        for text in [
            String::new(),
            VERSION_LINE.into(),
            pointer_text("много"),
            pointer_text("5").replace("sha256:4d", "sha256:"),
            pointer_text("5").replace("sha256", "md5"),
            pointer_text("5").replace("spec/v1", "spec/v2"),
            format!("\n{}", pointer_text("5")),
            format!("{}{}", pointer_text("5"), "x 1\n".repeat(300)),
        ] {
            assert_eq!(Pointer::parse(text.as_bytes()), None, "{text}");
        }
    }

    #[test]
    fn only_pointers_of_the_folder_are_listed() {
        let directory = TempDir::new("lfs-pointers");
        let write = |name: &str, text: &str| std::fs::write(directory.join(name), text).unwrap();
        write("b.png", &pointer_text("7"));
        write("a.bin", &pointer_text("8"));
        write("короткий", "version");
        write("длинный", &"x".repeat(5000));
        write("похожий", &"x".repeat(200));
        std::fs::create_dir(directory.join("папка")).unwrap();
        assert_eq!(pointers_in(&directory), ["a.bin", "b.png"]);
        assert!(pointers_in(&directory.join("нет")).is_empty());
    }

    fn words(args: &GitArgs) -> Vec<&str> {
        args.arguments()
            .map(|word| word.to_str().unwrap())
            .collect()
    }

    #[test]
    fn command_names_one_file() {
        assert_eq!(
            pull_command(&"img/pipeline-empty.png".into()),
            "git lfs pull --include=img/pipeline-empty.png"
        );
        assert_eq!(
            pull_command(&"img/a, [1].png".into()),
            "git lfs pull --include='img/a? ?1?.png'"
        );
        for (name, pattern) in [
            (&b"a,b.bin"[..], "a?b.bin"),
            (b"big\n.bin", "big?.bin"),
            (b"\xff\xfe/\xd1\x84?.txt", "??/ф?.txt"),
            (b" a b  ", "?a b??"),
            (b"-n", "-n"),
        ] {
            assert_eq!(include_pattern(&odd_path(name)), pattern);
        }
        let odd_path = "-a*.png".into();
        assert_eq!(
            words(&fetch(&odd_path, "")),
            ["lfs", "fetch", "--include=-a?.png"]
        );
        assert_eq!(
            words(&checkout(&odd_path, "")),
            ["lfs", "checkout", "--", "-a?.png"]
        );
        let args = fetch(&"a.png".into(), "/o'x/git-lfs");
        let words = words(&args);
        assert_eq!(words[1], r"alias.chosen-lfs=!'/o'\''x/git-lfs'");
        assert_eq!(words[7], r"filter.lfs.clean='/o'\''x/git-lfs' clean -- %f");
        assert_eq!(words[8..], ["chosen-lfs", "fetch", "--include=a.png"]);
    }

    #[test]
    fn progress_is_read_and_told_from_messages() {
        assert_eq!(percent("download 1/1 148000/411111 img/a b.png"), Some(36));
        assert_eq!(percent("download 1/1 0/0 пустой"), Some(100));
        assert_eq!(percent("checkout 1/1 5/5 a"), None);
        assert_eq!(percent("download failed"), None);
        assert!(is_progress("checkout 1/1 5/5 a"));
        assert!(!is_progress("download of a/b 1/2 failed"));
        assert!(!is_progress("batch response: 404"));
    }
}
