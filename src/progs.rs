use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Instant};

pub struct ReadGuard<'a, T>(MutexGuard<'a, T>);

impl<'a, T> Deref for ReadGuard<'a, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &*self.0
    }
}

#[derive(Clone)]
pub struct SyncProgressState {
    data: Arc<Mutex<Prog>>,
}
impl SyncProgressState {
    pub fn new() -> Self {
        Self { data: Arc::new(Mutex::new(Prog { phase: ProgressPhase::new() })) }
    }

    pub fn get_worker_accessor(&self, id: usize) -> Option<WorkerProgress> {
        let state = self.data.lock().unwrap();

        state.phase.encoding().and_then(|enc_phase| {
            if id < enc_phase.workers.len() {
                return Some(WorkerProgress { progress_state: self.data.clone(), id });
            } else {
                None
            }
        })
    }

    pub fn write(&self) -> MutexGuard<'_,Prog> {
        self.data.lock().unwrap()
    }

    pub fn read(&self) -> ReadGuard<'_,Prog> {
        ReadGuard(self.data.lock().unwrap())
    }
}

#[derive(Clone)]
pub struct WorkerProgress {
    progress_state: Arc<Mutex<Prog>>,
    id: usize,
}

impl WorkerProgress {
    pub fn lock(&self) -> WorkerProgressAccessor<'_> {
        WorkerProgressAccessor { guard: self.progress_state.lock().unwrap(), id: self.id }
    }

    pub fn try_lock(&self) -> Result<WorkerProgressAccessor<'_>, TryLockError<MutexGuard<'_,Prog>>> {
        let try_res = self.progress_state.try_lock();
        try_res.map(|guard| WorkerProgressAccessor { guard, id: self.id })
    }
}

pub struct WorkerProgressAccessor<'a> {
    guard: MutexGuard<'a, Prog>,
    id: usize,
}

impl<'a> WorkerProgressAccessor<'a> {
    #[allow(dead_code)]
    pub fn worker(&self) -> Option<&WorkerProgressState> {
        self.guard.phase.encoding().and_then(|enc_phase| Some(&enc_phase.workers[self.id]))
    }

    pub fn worker_as_mut(&mut self) -> Option<&mut WorkerProgressState> {
        self.guard.phase.encoding_mut().and_then(|enc_phase| Some(&mut enc_phase.workers[self.id]))
    }

    #[allow(dead_code)]
    pub fn total(&self) -> Option<&TotalProgressState> {
        self.guard.phase.encoding().and_then(|enc_phase| Some(&enc_phase.total))
    }

    pub fn total_as_mut(&mut self) -> Option<&mut TotalProgressState> {
        self.guard.phase.encoding_mut().and_then(|enc_phase| Some(&mut enc_phase.total))
    }
}

pub struct Prog {
    pub phase: ProgressPhase,
}

pub struct ProgressPhase {
    state: ProgressPhaseState,
}

enum ProgressPhaseState {
    Indexing(IndexingProgress),
    SceneDetection(SceneDetectionProgress),
    Encoding(EncodingProgress),
}

// Macro to generate safe mutable accessors
macro_rules! enum_accessors {
    ($($variant:ident => $immutable:ident, $mutable:ident($inner:ty)),* $(,)?) => {
        impl ProgressPhase {
            $(
                // Immutable accessor
                #[allow(dead_code)]
                pub fn $immutable(&self) -> Option<&$inner> {
                    match &self.state {
                        ProgressPhaseState::$variant(inner) => Some(inner),
                        _ => None,
                    }
                }

                // Mutable accessor
                #[allow(dead_code)]
                pub fn $mutable(&mut self) -> Option<&mut $inner> {
                    match &mut self.state {
                        ProgressPhaseState::$variant(inner) => Some(inner),
                        _ => None,
                    }
                }
            )*
        }
    };
}

// Apply macro
enum_accessors!(
    Indexing => indexing, indexing_mut(IndexingProgress),
    SceneDetection => scene_detection, scene_detection_mut(SceneDetectionProgress),
    Encoding => encoding, encoding_mut(EncodingProgress),
);

impl ProgressPhase {
    pub fn new() -> Self {
        Self { state: ProgressPhaseState::Indexing(IndexingProgress::new()) }
    }

    pub fn start_scene_detection(&mut self, task_data: FileMetadata) {
        match &self.state {
            ProgressPhaseState::Indexing(_) => {
                self.state =
                    ProgressPhaseState::SceneDetection(SceneDetectionProgress::new(task_data));
            }
            _ => return,
        }
    }

    pub fn start_encoding(&mut self, chunk_metadata: ChunkMetadata, num_workers: usize) {
        match &mut self.state {
            ProgressPhaseState::SceneDetection(scd_phase) => {
                self.state = ProgressPhaseState::Encoding(EncodingProgress::new(
                    scd_phase.task_data.clone(),
                    chunk_metadata,
                    num_workers,
                ));
            }
            _ => return,
        }
    }

    pub fn visit<R>(
        &self,
        on_indexing: impl Fn(&IndexingProgress) -> R,
        on_scene_detection: impl Fn(&SceneDetectionProgress) -> R,
        on_encoding: impl Fn(&EncodingProgress) -> R,
    ) -> R {
        match &self.state {
            ProgressPhaseState::Indexing(inner) => on_indexing(inner),
            ProgressPhaseState::SceneDetection(inner) => on_scene_detection(inner),
            ProgressPhaseState::Encoding(inner) => on_encoding(inner),
        }
    }

    #[allow(dead_code)]
    pub fn visit_mut<R>(
        &mut self,
        mut on_indexing: impl FnMut(&mut IndexingProgress) -> R,
        mut on_scene_detection: impl FnMut(&mut SceneDetectionProgress) -> R,
        mut on_encoding: impl FnMut(&mut EncodingProgress) -> R,
    ) -> R {
        match &mut self.state {
            ProgressPhaseState::Indexing(inner) => on_indexing(inner),
            ProgressPhaseState::SceneDetection(inner) => on_scene_detection(inner),
            ProgressPhaseState::Encoding(inner) => on_encoding(inner),
        }
    }
}

pub struct IndexingProgress {
    pub(crate) start: Instant,
    pub(crate) last_update: Instant,
    pub(crate) last_val: i64,
    pub(crate) tot: i64,
}

impl IndexingProgress {
    pub fn new() -> Self {
        let now = Instant::now();
        Self { start: now, last_update: now, last_val: 0, tot: 1 }
    }

    pub fn update(&mut self, value: i64, total: i64) {
        self.last_val = value;
        self.tot = total;
        self.last_update = Instant::now();
    }
}

pub struct SceneDetectionProgress {
    task_data: FileMetadata,
    pub(crate) start: Instant,
    pub(crate) last_update: Instant,
    pub(crate) last_val: u32,
    pub(crate) tot: u32,
}

impl SceneDetectionProgress {
    pub fn new(task_data: FileMetadata) -> Self {
        let now = Instant::now();
        Self { task_data, start: now, last_update: now, last_val: 0, tot: 1 }
    }

    pub fn update(&mut self, value: u32, total: u32) {
        self.last_val = value;
        self.tot = total;
        self.last_update = Instant::now();
    }
}

#[derive(Clone)]
pub struct EncodingProgress {
    pub task_data: FileMetadata,
    pub chunk_metadata: ChunkMetadata,
    pub workers: Vec<WorkerProgressState>,
    pub total: TotalProgressState,
}

impl EncodingProgress {
    pub fn new(task_data: FileMetadata, chunk_metadata: ChunkMetadata, num_workers: usize) -> Self {
        Self {
            task_data,
            chunk_metadata,
            workers: vec![WorkerProgressState::default(); num_workers],
            total: TotalProgressState::new(),
        }
    }
}

#[derive(Clone)]
pub struct TotalProgressState {
    pub(crate) finished_chunks: Vec<crate::chunk::ChunkComp>,
    pub(crate) start: Instant,
    pub(crate) last_finished: Instant,
}

impl TotalProgressState {
    fn new() -> Self {
        let now = Instant::now();
        Self { finished_chunks: Vec::default(), start: now, last_finished: now }
    }

    pub fn add_finished_chunk(&mut self, chunk: crate::chunk::ChunkComp) {
        self.last_finished = Instant::now();
        self.finished_chunks.push(chunk);
    }
}

#[derive(Clone)]
pub struct FileMetadata {
    pub tot_frames: u32,
    pub init_frames: u32,
    pub fps_num: u32,
    pub fps_den: u32,
}

#[derive(Clone)]
pub struct ChunkMetadata {
    pub tot_chunks: u32,
}

#[derive(Clone, Default)]
pub struct WorkerProgressState {
    pub chunk: Option<ChunkProgress>,
    pub operation_progress: WorkerOperationProgress,
    pub(crate) message: String,
}

impl WorkerProgressState {
    pub fn reset_operation(&mut self) {
        self.operation_progress = WorkerOperationProgress::default();
        self.message.clear();
    }

    pub fn set_message<S: Into<String>>(&mut self, message: S) {
        self.message = message.into();
    }
}

#[derive(Clone)]
pub struct ChunkProgress {
    pub(crate) idx: usize,
    pub last_crf: Option<f32>,
    pub last_metric: Option<f32>,
}

impl ChunkProgress {
    pub fn new(idx: usize) -> Self {
        Self { idx, last_crf: None, last_metric: None }
    }
}

#[derive(Clone, Default)]
pub enum WorkerOperationProgress {
    #[default]
    None,
    Encode(WorkerEncodeProgress),
    MetricCalc(WorkerMetricProgress),
}

#[derive(Clone, Debug)]
pub struct WorkerBaseOperationProgress {
    pub(crate) start: Instant,
    pub(crate) last_up: Instant,
}

impl WorkerBaseOperationProgress {
    pub fn new() -> Self {
        let now = Instant::now();
        Self { start: now, last_up: now }
    }

    pub fn update(&mut self) {
        self.last_up = Instant::now()
    }
}

#[derive(Clone, Debug)]
pub enum WorkerEncodePhase {
    Waiting,
    Encoding,
}

#[derive(Clone, Debug)]
pub struct WorkerEncodeProgress {
    pub base: WorkerBaseOperationProgress,
    pub phase: WorkerEncodePhase,
}

impl WorkerEncodeProgress {
    pub fn new() -> Self {
        Self { base: WorkerBaseOperationProgress::new(), phase: WorkerEncodePhase::Waiting }
    }

    pub fn update(&mut self) {
        self.base.update();
    }
}

#[derive(Clone, Debug)]
pub struct WorkerMetricProgress {
    pub base: WorkerBaseOperationProgress,
    pub curr_frames: u32,
    pub(crate) total_frames: u32,
}

impl WorkerMetricProgress {
    pub fn new(total_frames: u32) -> Self {
        Self { base: WorkerBaseOperationProgress::new(), curr_frames: 0, total_frames }
    }

    pub fn update(&mut self, frame_idx: u32) {
        self.curr_frames = frame_idx;
        self.base.update();
    }
}
