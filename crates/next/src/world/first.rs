//! Свои каталоги рядом с каталогами рабочего редактора; первый запуск копирует из тех настройки
//! и недавние проекты.

use std::path::{Path, PathBuf};

use pepe_lib::{
    files::disk::save::replace,
    infra::util::{STATE, read_regular},
    platform,
};

/// Имя своих каталогов.
const NAME: &str = "pepe-next";

/// Каталоги настроек и состояния.
type Dirs<'a> = (&'a Path, &'a Path);

/// Файлы: имя и лежит ли он в каталоге настроек.
const FILES: [(&str, bool); 2] = [("recent", false), ("settings.conf", true)];

/// Свой каталог состояния; первый запуск берёт файлы рабочего редактора.
pub fn dirs() -> Option<PathBuf> {
    let (settings, state) = (platform::config()?, platform::state()?);
    let own = |dir: &Path| dir.with_file_name(NAME);
    let (config, kept) = (own(&settings), own(&state));
    adopt((&settings, &state), (&config, &kept));

    Some(kept)
}

/// Берёт в каталоги `own` файлы каталогов `from`, если своего каталога настроек ещё нет. Чужое
/// только читается.
fn adopt(from: Dirs, own: Dirs) {
    if own.0.exists() {
        return;
    }
    for (name, config) in FILES {
        let dir = |(settings, state): Dirs<'_>| match config {
            true => settings.join(name),
            false => state.join(name),
        };
        // Нет файла - и копировать нечего.
        let Ok(bytes) = read_regular(&dir(from), STATE) else {
            continue;
        };
        let path = dir(own);
        let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
        let copied = made.and_then(|()| replace(&path, |writer| writer.write_all(&bytes)));
        if let Err(error) = copied {
            log!("не скопирован {}: {error}", path.display());
        }
    }
    // Настроек у рабочего редактора может не быть: первый запуск всё равно один.
    if let Err(error) = std::fs::create_dir_all(own.0) {
        log!("не создан {}: {error}", own.0.display());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pepe_lib::infra::util::TempDir;

    use super::*;

    #[test]
    fn first_start_without_settings_is_still_the_only_one() {
        let home = TempDir::new("adopt-bare");
        let (from, own) = (home.join("from"), home.join("own"));
        let run = || adopt((&from, &from), (&own, &own));
        run();
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join("recent"), "/p\n").unwrap();
        run();
        assert!(!own.join("recent").exists());
    }

    #[test]
    fn first_start_copies_settings_and_recent_and_the_next_one_nothing() {
        let home = TempDir::new("adopt");
        let (main, own) = ((home.join("c/pepe"), home.join("s/pepe")), {
            (home.join("c/next"), home.join("s/next"))
        });
        let run = || adopt((&main.0, &main.1), (&own.0, &own.1));
        for (dir, name, text) in [
            (&main.0, "settings.conf", "theme = forest\n"),
            (&main.1, "recent", "/p\n"),
        ] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join(name), text).unwrap();
            pepe_lib::platform::set_mode(&dir.join(name), 0o400).unwrap();
        }
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        run();
        assert_eq!(read(&own.0.join("settings.conf")), "theme = forest\n");
        assert_eq!(read(&own.1.join("recent")), "/p\n");

        // Своё после первого запуска чужим не заменяется.
        fs::write(own.0.join("settings.conf"), "theme = light\n").unwrap();
        fs::remove_file(own.1.join("recent")).unwrap();
        run();
        assert_eq!(read(&own.0.join("settings.conf")), "theme = light\n");
        assert!(!own.1.join("recent").exists());
        assert_eq!(read(&main.0.join("settings.conf")), "theme = forest\n");
        assert_eq!(fs::read_dir(&main.0).unwrap().count(), 1);
    }
}
