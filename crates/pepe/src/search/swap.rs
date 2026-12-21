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
        ComponentId, Cx,
        view::{FileQuestion, Project, WorkIndicator},
        work::{Answer, CancelToken, Query, RequestSlot, WorkQueue},
    },
    system::{Replacement, System},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
};

const SWAP: RequestSlot = RequestSlot::new("swap");

/// Обходит проект: правки открытых текстов `open` и файлы, в которых есть что менять.
fn plan(
    world: &dyn System,
    swap: Arc<Replacement>,
    open: &HashMap<PathBuf, Snapshot>,
    skipped: &dyn Fn(&PathBuf) -> bool,
    wanted: &CancelToken,
) -> Plan {
    let (mut changed, mut texts) = (Vec::new(), Vec::new());
    let (files, _) = world.list_project_files(&swap.root, &|| wanted.is_needed());
    let files = files.into_iter().map(|file| swap.root.join(file));
    let (query, with) = swap.query_and_replacement();
    for path in files.filter(|path| !skipped(path)) {
        if !wanted.is_needed() {
            break;
        }
        let Some(snapshot) = open.get(&path) else {
            if world.has_matches(&path, &swap) {
                changed.push(path);
            }
            continue;
        };
        let swaps = snapshot.swaps(query, with, || wanted.is_needed());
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
            (&line.wanted, &line.with, cx.read::<Project>(&()))
        else {
            return;
        };
        let swap = Arc::new(Replacement {
            root: root.clone(),
            query: query.clone(),
            new_text: with.text().to_owned(),
        });
        let skipped = grep.skipped.clone();
        let open = cx.ids::<Text>().filter_map(|path| {
            let text = cx.read::<Text>(path)?;

            text.supported
                .then(|| (path.clone(), text.snapshot.clone()))
        });
        let open: HashMap<PathBuf, Snapshot> = open.collect();
        let query = Query::cancellable(WorkQueue::Search, move |world, wanted| {
            plan(world, swap, &open, &|path| skipped.contains(path), wanted)
        });
        cx.query(
            query.in_slot(SWAP).indicator(WorkIndicator::Replacing),
            SearchMsg::Planned,
        );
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
            cx.send(done.said());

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
            let now = cx.read::<Text>(&path).map(TextView::revision);
            let held = cx
                .read::<FileQuestion>(&(ComponentId::Disk, path.clone()))
                .is_some();
            let why = match now == Some(revision) {
                false => Some(Label::ChangedMeanwhile),
                true => held.then_some(Label::EditNotEditable),
            };
            if let Some(why) = why {
                done.failed.push(swap.failure_message(&path, t(why)));
                continue;
            }
            done.count += swaps.len();
            done.files += 1;
            cx.send(TextsMsg::Edit {
                path,
                revision,
                command: Command::Replace(swaps),
                reveal: false,
            });
        }
        cx.send(DiskMsg::Swap { files, swap, done });
    }

    /// Замена кончилась: найденное устарело, открытое окошко ищет заново.
    pub(super) fn swapped(&mut self, cx: &mut Cx<Self>) {
        self.outdate(cx);
        if self.grep().is_some() {
            self.retype(cx);
        }
    }
}
