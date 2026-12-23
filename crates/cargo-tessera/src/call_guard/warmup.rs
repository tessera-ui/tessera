use std::{
    collections::{BinaryHeap, HashMap, HashSet},
    panic::{self, AssertUnwindSafe},
    sync::{Condvar, Mutex},
    thread,
};

use ra_ap_base_db::{Crate, SourceDatabase};
use ra_ap_hir::{TraitImpls, crate_def_map};
use ra_ap_ide::RootDatabase;

struct Schedule {
    // Schedule crates on the longest critical path first so heavy foundations
    // like `core`, `std`, and `ash` start immediately rather than tailing.
    ready: BinaryHeap<(usize, usize, Crate)>,
    waiting: HashMap<Crate, usize>,
    running: usize,
}

fn collect_non_proc_macro_scope(db: &RootDatabase, roots: &[Crate]) -> HashSet<Crate> {
    let mut visited = HashSet::new();
    let mut stack: Vec<Crate> = roots
        .iter()
        .copied()
        .filter(|krate| {
            let data = krate.data(db);
            !data.is_proc_macro && !db.file_text(data.root_file_id).text(db).is_empty()
        })
        .collect();
    while let Some(krate) = stack.pop() {
        if !visited.insert(krate) {
            continue;
        }
        for dependency in &krate.data(db).dependencies {
            let dep = dependency.crate_id;
            let data = dep.data(db);
            if !data.is_proc_macro
                && !visited.contains(&dep)
                && !db.file_text(data.root_file_id).text(db).is_empty()
            {
                stack.push(dep);
            }
        }
    }
    visited
}

fn critical_heights(
    scope: &HashSet<Crate>,
    dependents: &HashMap<Crate, Vec<Crate>>,
) -> HashMap<Crate, usize> {
    fn visit(
        krate: Crate,
        dependents: &HashMap<Crate, Vec<Crate>>,
        memo: &mut HashMap<Crate, usize>,
    ) -> usize {
        if let Some(&height) = memo.get(&krate) {
            return height;
        }
        let height = dependents
            .get(&krate)
            .into_iter()
            .flatten()
            .map(|&dep| 1 + visit(dep, dependents, memo))
            .max()
            .unwrap_or(0);
        memo.insert(krate, height);
        height
    }
    let mut memo = HashMap::with_capacity(scope.len());
    for &krate in scope {
        visit(krate, dependents, &mut memo);
    }
    memo
}

pub(super) fn prime(db: &RootDatabase, crates: &[Crate], workers: usize) {
    let scope = collect_non_proc_macro_scope(db, crates);
    let mut dependents = HashMap::<Crate, Vec<Crate>>::new();
    let mut in_degree = HashMap::<Crate, usize>::with_capacity(scope.len());
    for &krate in &scope {
        let dependencies = krate
            .data(db)
            .dependencies
            .iter()
            .map(|dependency| dependency.crate_id)
            .filter(|dependency| scope.contains(dependency))
            .collect::<HashSet<_>>();
        for &dependency in &dependencies {
            dependents.entry(dependency).or_default().push(krate);
        }
        in_degree.insert(krate, dependencies.len());
    }
    let heights = critical_heights(&scope, &dependents);
    let priority = |krate: Crate| {
        let height = heights.get(&krate).copied().unwrap_or(0);
        let fanout = dependents.get(&krate).map_or(0, Vec::len);
        (height, fanout, krate)
    };
    let mut schedule = Schedule {
        ready: BinaryHeap::new(),
        waiting: HashMap::new(),
        running: 0,
    };
    for (krate, degree) in in_degree {
        if degree == 0 {
            schedule.ready.push(priority(krate));
        } else {
            schedule.waiting.insert(krate, degree);
        }
    }
    let schedule = Mutex::new(schedule);
    let changed = Condvar::new();
    thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            let db = db.clone();
            let (schedule, changed, dependents, heights) =
                (&schedule, &changed, &dependents, &heights);
            scope.spawn(move || {
                loop {
                    let mut state = schedule.lock().expect("warm-up schedule poisoned");
                    let krate = loop {
                        if let Some((_, _, krate)) = state.ready.pop() {
                            state.running += 1;
                            break Some(krate);
                        }
                        if state.running == 0 {
                            break None;
                        }
                        state = changed.wait(state).expect("warm-up schedule poisoned");
                    };
                    drop(state);
                    let Some(krate) = krate else {
                        changed.notify_all();
                        return;
                    };
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                        ra_ap_hir::attach_db(&db, || _ = crate_def_map(&db, krate))
                    }));
                    super::watchdog::progress();
                    let mut state = schedule.lock().expect("warm-up schedule poisoned");
                    state.running -= 1;
                    for &dependent in dependents.get(&krate).into_iter().flatten() {
                        if let Some(count) = state.waiting.get_mut(&dependent) {
                            *count -= 1;
                            if *count == 0 {
                                state.waiting.remove(&dependent);
                                let height = heights.get(&dependent).copied().unwrap_or(0);
                                let fanout = dependents.get(&dependent).map_or(0, Vec::len);
                                state.ready.push((height, fanout, dependent));
                            }
                        }
                    }
                    drop(state);
                    changed.notify_all();
                    // Method resolution reads the impls of every dependency.
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                        ra_ap_hir::attach_db(&db, || _ = TraitImpls::for_crate(&db, krate))
                    }));
                }
            });
        }
    });
}
