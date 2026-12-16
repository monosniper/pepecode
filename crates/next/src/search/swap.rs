//! Замена по проекту: что менять, решает работа по снимкам открытых текстов и файлам на диске;
//! тексты правит их владелец, файлы пишет `Disk`.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use pepe_core::{Command, Snapshot};
use pepe_lib::infra::guard::NOTICE;
use pepe_ui::text::{Text as Label, t};

use super::{
    Search,
    msg::{Edits, Plan, SearchMsg},
};
use crate::{
    disk::msg::{DiskMsg, Tally},
    exec::{
        Cx, Part,
        view::{Project, Sign, Standing},
        work::{Answer, Lane, Query, Slot, Wanted},
    },
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
    world::{Swap, World},
};

const SWAP: Slot = Slot::new("swap");

/// Обходит проект: правки открытых текстов `open` и файлы, в которых есть что менять.
fn plan(
    world: &dyn World,
    swap: Arc<Swap>,
    open: &HashMap<PathBuf, Snapshot>,
    skipped: &dyn Fn(&PathBuf) -> bool,
    wanted: &Wanted,
) -> Plan {
    let (mut changed, mut texts) = (Vec::new(), Vec::new());
    let (files, _) = world.files(&swap.root, &|| wanted.still());
    let files = files.into_iter().map(|file| swap.root.join(file));
    let (query, with) = swap.by();
    for path in files.filter(|path| !skipped(path)) {
        if !wanted.still() {
            break;
        }
        let Some(snapshot) = open.get(&path) else {
            if world.fits(&path, &swap) {
                changed.push(path);
            }
            continue;
        };
        let swaps = snapshot.swaps(query, with, || wanted.still());
        if let Some(swaps) = swaps.filter(|swaps| !swaps.is_empty()) {
            let revision = snapshot.revision();
            texts.push(Edits {
                path,
                revision,
                swaps,
            });
        }
    }

    Plan {
        files: changed,
        texts,
        swap,
    }
}

impl Search {
    /// "Заменить все": во всех файлах проекта, кроме снятых с замены. Поиск идёт или список пуст -
    /// ничего.
    pub(super) fn replace_project(&mut self, cx: &mut Cx<Self>) {
        let Some((line, grep)) = self.grep() else {
            return;
        };
        if grep.busy || grep.lines.is_empty() {
            return;
        }
        let (Some(query), Some(with), Some(root)) =
            (&line.wanted, &line.with, cx.see::<Project>(&()))
        else {
            return;
        };
        let swap = Arc::new(Swap {
            root: root.clone(),
            query: query.clone(),
            with: with.text().to_owned(),
        });
        let skipped = grep.skipped.clone();
        let open = cx.ids::<Text>().filter_map(|path| {
            let text = cx.see::<Text>(path)?;

            text.supported
                .then(|| (path.clone(), text.snapshot.clone()))
        });
        let open: HashMap<PathBuf, Snapshot> = open.collect();
        let query = Query::droppable(Lane::Search, move |world, wanted| {
            plan(world, swap, &open, &|path| skipped.contains(path), wanted)
        });
        cx.query(query.at(SWAP).sign(Sign::Replacing), SearchMsg::Planned);
    }

    /// Что менять, известно: тексты правятся, если они с тех пор те же, файлы пишутся по одному;
    /// общий итог говорит `Disk`.
    pub(super) fn planned(&mut self, answer: Answer<Plan>, cx: &mut Cx<Self>) {
        let (Answer::Fresh(plan) | Answer::Cached(plan)) = answer else {
            let failed = vec![NOTICE.into()];
            let done = Tally {
                failed,
                ..Tally::default()
            };
            cx.to(done.said());

            return self.swapped(cx);
        };
        let Plan { files, texts, swap } = plan;
        let mut done = Tally::default();
        for Edits {
            path,
            revision,
            swaps,
        } in texts
        {
            let now = cx.see::<Text>(&path).map(TextView::revision);
            let held = cx.see::<Standing>(&(Part::Disk, path.clone())).is_some();
            let why = match now == Some(revision) {
                false => Some(Label::ChangedMeanwhile),
                true => held.then_some(Label::EditNotEditable),
            };
            if let Some(why) = why {
                done.failed.push(swap.refused(&path, t(why)));
                continue;
            }
            done.count += swaps.len();
            done.files += 1;
            cx.to(TextsMsg::Edit {
                path,
                revision,
                command: Command::Replace(swaps),
                reveal: false,
            });
        }
        cx.to(DiskMsg::Swap { files, swap, done });
    }

    /// Замена кончилась: найденное устарело, открытое окошко ищет заново.
    pub(super) fn swapped(&mut self, cx: &mut Cx<Self>) {
        self.outdate(cx);
        if self.grep().is_some() {
            self.retype(cx);
        }
    }
}
