//! Свои каталоги рядом с каталогами рабочего редактора; первый запуск копирует из тех настройки
//! и недавние проекты.

use std::path::PathBuf;

use pepe_lib::{
    files::disk::save::replace,
    infra::util::{STATE, read_regular},
    platform,
};

/// Имя своих каталогов.
const NAME: &str = "pepe-next";

/// Каталоги настроек и состояния.
#[derive(Debug, PartialEq)]
pub struct Dirs {
    pub config: PathBuf,
    pub state: PathBuf,
}

/// Свои каталоги; первый запуск берёт в них файлы рабочего редактора.
pub fn dirs() -> Option<Dirs> {
    let working = Dirs {
        config: platform::config()?,
        state: platform::state()?,
    };
    let own = beside(&working);
    adopt(&working, &own);

    Some(own)
}

/// Свои каталоги рядом с каталогами `working`.
fn beside(working: &Dirs) -> Dirs {
    Dirs {
        config: working.config.with_file_name(NAME),
        state: working.state.with_file_name(NAME),
    }
}

/// Берёт в каталоги `own` файлы каталогов `from`, если своего каталога настроек ещё нет. Чужое
/// только читается.
fn adopt(from: &Dirs, own: &Dirs) {
    if own.config.exists() {
        return;
    }
    let files = |dirs: &Dirs| [dirs.state.join("recent"), dirs.config.join("settings.conf")];
    for (from, path) in files(from).into_iter().zip(files(own)) {
        // Нет файла - и копировать нечего.
        let Ok(bytes) = read_regular(&from, STATE) else {
            continue;
        };
        let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
        let copied = made.and_then(|()| replace(&path, |writer| writer.write_all(&bytes)));
        if let Err(error) = copied {
            log!("не скопирован {}: {error}", path.display());
        }
    }
    // Настроек у рабочего редактора может не быть: первый запуск всё равно один.
    if let Err(error) = std::fs::create_dir_all(&own.config) {
        log!("не создан {}: {error}", own.config.display());
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use pepe_lib::infra::util::TempDir;

    use super::*;

    fn under(home: &Path, name: &str) -> Dirs {
        Dirs {
            config: home.join("config").join(name),
            state: home.join("state").join(name),
        }
    }

    #[test]
    fn first_start_without_settings_is_still_the_only_one() {
        let home = TempDir::new("adopt-bare");
        let (from, own) = (under(&home, "pepe"), under(&home, "pepe-next"));
        adopt(&from, &own);
        fs::create_dir_all(&from.state).unwrap();
        fs::write(from.state.join("recent"), "/p\n").unwrap();
        adopt(&from, &own);
        assert!(!own.state.join("recent").exists());
    }

    #[test]
    fn first_start_copies_settings_and_recent_and_the_next_one_nothing() {
        let home = TempDir::new("adopt");
        let (from, own) = (under(&home, "pepe"), beside(&under(&home, "pepe")));
        assert_eq!(own, under(&home, "pepe-next"));
        for (dir, name, text) in [
            (&from.config, "settings.conf", "theme = forest\n"),
            (&from.state, "recent", "/p\n"),
        ] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join(name), text).unwrap();
        }
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        adopt(&from, &own);
        assert_eq!(read(&own.config.join("settings.conf")), "theme = forest\n");
        assert_eq!(read(&own.state.join("recent")), "/p\n");

        // Своё после первого запуска чужим не заменяется, чужое не тронуто.
        fs::write(own.config.join("settings.conf"), "theme = light\n").unwrap();
        fs::remove_file(own.state.join("recent")).unwrap();
        adopt(&from, &own);
        assert_eq!(read(&own.config.join("settings.conf")), "theme = light\n");
        assert!(!own.state.join("recent").exists());
        assert_eq!(read(&from.config.join("settings.conf")), "theme = forest\n");
        for dir in [&from.config, &from.state] {
            assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        }
    }
}
