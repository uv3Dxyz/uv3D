//! Only interactive previews may substitute the input while a fit runs.
//! Workers own immutable snapshots. A result is accepted only by a matching
//! evaluation, so a late reply cannot replace an edit, export or undo.
use super::*;
use std::cell::Cell;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

type Pairs = deform::ResultOf<Correspondences>;

pub(super) struct Snapshot {
    pub kind: Kind,
    pub meshes: Vec<Vec<Part>>,
    pub pairs: Option<Pairs>,
}

impl Snapshot {
    fn matches(&self, kind: &Kind, inputs: &[&[Part]], pairs: Option<&Pairs>) -> bool {
        &self.kind == kind
            && self.pairs.as_ref() == pairs
            && self.meshes.len() == inputs.len()
            && self.meshes.iter().zip(inputs).all(|(a, b)| {
                if matches!(kind, Kind::Process(_)) {
                    process::same_input(a, b)
                } else {
                    same_geometry(a, b)
                }
            })
    }
}

pub(super) enum Outcome {
    Process(Box<process::ResultCache>),
    Local,
    Pending,
    Alignment(Box<alignment::Cache>),
    Symmetry(Box<alignment::SymmetryCache>),
    Deform(Box<deform::Cache>),
}

thread_local! {
    static STOP: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

pub(super) fn cancelled() -> bool {
    STOP.with_borrow(|flag| flag.as_ref().is_some_and(|f| f.load(Ordering::Relaxed)))
}
pub(super) fn cancellation() -> impl Fn() -> bool + Sync {
    let stop = STOP.with_borrow(Clone::clone);
    move || stop.as_ref().is_some_and(|f| f.load(Ordering::Relaxed))
}

struct Task {
    request: Arc<Snapshot>,
    cancel: Arc<AtomicBool>,
    receiver: Receiver<Outcome>,
    used: bool,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Scheduler {
    tasks: RefCell<HashMap<NodeId, Task>>,
    preview: Cell<bool>,
    waiting: Cell<bool>,
    finished: Cell<bool>,
}
impl std::fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduler")
            .field("running", &self.tasks.borrow().len())
            .finish()
    }
}

impl ModelCache {
    pub(crate) fn preview<T>(&self, f: impl FnOnce() -> T) -> T {
        let s = &self.background;
        if s.preview.replace(true) {
            return f();
        }
        let result = f();
        s.preview.set(false);
        s.waiting.set(false);
        result
    }

    pub(crate) fn preview_incomplete(&self) -> bool {
        self.background.waiting.get()
    }

    pub(crate) fn take_preview_refresh(&self) -> bool {
        self.background.finished.take()
    }

    // Nodes no longer visible (including deleted nodes) release their jobs.
    pub(crate) fn finish_previews(&self) -> Option<String> {
        let mut jobs = self.background.tasks.borrow_mut();
        let label = jobs
            .values()
            .next()
            .map(|t| t.request.kind.name().to_owned());
        jobs.retain(|_, task| std::mem::take(&mut task.used));
        label
    }
}

impl Scheduler {
    pub fn run(
        &self,
        id: NodeId,
        kind: &Kind,
        inputs: &[&[Part]],
        pairs: Option<&Pairs>,
        compute: impl FnOnce(&Snapshot) -> Outcome + Send + 'static,
    ) -> Outcome {
        let mut tasks = self.tasks.borrow_mut();
        if !self.preview.get()
            || inputs
                .iter()
                .flat_map(|m| m.iter())
                .map(|p| p.shape.counts().0 as usize)
                .sum::<usize>()
                < if matches!(
                    kind,
                    Kind::Process(Process::Voxel { .. } | Process::Unwrap { .. })
                ) {
                    1
                } else {
                    1024
                }
        {
            tasks.remove(&id);
            return Outcome::Local;
        }
        // Avoid fitting against an unfinished upstream node or starting
        // a queue of intermediate slider positions.
        if self.waiting.get() {
            return Outcome::Pending;
        }
        if let Some(task) = tasks.get_mut(&id) {
            task.used = true;
            let current =
                !task.cancel.load(Ordering::Relaxed) && task.request.matches(kind, inputs, pairs);
            if !current {
                task.cancel.store(true, Ordering::Relaxed);
            }
            match task.receiver.try_recv() {
                Ok(result) if current => {
                    tasks.remove(&id);
                    // The inspector can collect a reply just after the
                    // viewport has drawn the provisional scene this frame.
                    self.finished.set(true);
                    return result;
                }
                Err(TryRecvError::Empty) => {
                    self.waiting.set(true);
                    return Outcome::Pending;
                }
                Err(TryRecvError::Disconnected) if current => {
                    tasks.remove(&id);
                    return Outcome::Local;
                }
                _ => {
                    tasks.remove(&id);
                }
            }
        }
        if tasks.len() < 2 {
            let request = Arc::new(Snapshot {
                kind: kind.clone(),
                meshes: inputs.iter().map(|m| m.to_vec()).collect(),
                pairs: pairs.cloned(),
            });
            let work = request.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let (sender, receiver) = mpsc::channel();
            let worker = std::thread::Builder::new()
                .name(format!("Preview {}", kind.name()))
                .spawn(move || {
                    STOP.with_borrow_mut(|f| *f = Some(flag));
                    if !cancelled() {
                        let result = compute(&work);
                        if !cancelled() {
                            let _ = sender.send(result);
                        }
                    }
                });
            if worker.is_err() {
                return Outcome::Local;
            }
            tasks.insert(
                id,
                Task {
                    request,
                    cancel,
                    receiver,
                    used: true,
                },
            );
        }
        self.waiting.set(true);
        Outcome::Pending
    }
}
