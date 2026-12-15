//! Опубликованное серверов языка и вопросы к ним с фактами, от которых зависит ответ.

use std::path::{Path, PathBuf};

use crate::{
    config::view::Language,
    disk::view::{Changes, Stamp},
    exec::{
        Key, One, Seen,
        view::Project,
        work::{CacheKey, Fact, Lane, Query, SubId},
    },
    texts::view::Text,
};

/// Ответ сервера; `None` - сказать нечего.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerReply(pub Option<String>);

/// Процесс сервера языка: его полоса.
pub struct Server;

impl Key for Server {
    type Pub = One<super::Servers>;
    type Id = Language;
    type Value = SubId;
}

/// Замечания к нынешнему тексту файла.
pub struct Problems;

impl Key for Problems {
    type Pub = One<super::Servers>;
    type Id = PathBuf;
    type Value = Vec<(usize, String)>;
}

/// Строение файла.
pub struct Outline;

impl Key for Outline {
    type Pub = One<super::Servers>;
    type Id = PathBuf;
    type Value = Option<String>;
}

/// Вопрос о месте `at` файла `path`; ответ зависит от всего проекта.
pub fn hover(
    seen: &Seen,
    path: &Path,
    at: (usize, usize),
) -> Option<(Query<ServerReply>, CacheKey)> {
    let language = seen.see::<Text>(&path.to_owned())?.language?;
    let server = *seen.see::<Server>(&language)?;
    let edited = |path: &PathBuf| {
        let edited = seen.see::<Text>(path)?.edited?;

        Some(Fact::Revision(path.clone(), edited))
    };
    let mut facts: Vec<Fact> = seen.ids::<Text>().filter_map(edited).collect();
    facts.push(Fact::version::<Changes>(seen, seen.see::<Project>(&())?)?);
    let question = format!("hover {} {}:{}", path.display(), at.0, at.1);
    let file = path.to_owned();
    let query = Query::new(Lane::Server(server), move |world| {
        ServerReply(world.hover(server, &file, at))
    });

    Some((query, CacheKey { question, facts }))
}

/// Вопрос о строении файла `path`; ответ зависит только от него.
pub(super) fn outline(
    seen: &Seen,
    server: SubId,
    path: &Path,
) -> Option<(Query<ServerReply>, CacheKey)> {
    let file = path.to_owned();
    let fact = match seen.see::<Text>(&file)?.edited {
        Some(revision) => Fact::Revision(file.clone(), revision),
        None => Fact::OnDisk(file.clone(), (*seen.see::<Stamp>(&file)?)?),
    };
    let question = format!("outline {}", path.display());
    let query = Query::new(Lane::Server(server), move |world| {
        ServerReply(world.outline(server, &file))
    });

    Some((
        query,
        CacheKey {
            question,
            facts: vec![fact],
        },
    ))
}
