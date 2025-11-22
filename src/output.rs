use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const BAR_WIDTH: usize = 32;

const G: &str = "\x1b[1;92m";
const R: &str = "\x1b[1;91m";
const B: &str = "\x1b[1;94m";
const P: &str = "\x1b[1;95m";
const Y: &str = "\x1b[1;93m";
const C: &str = "\x1b[1;96m";
const W: &str = "\x1b[1;97m";
const N: &str = "\x1b[0m";

const G_HASH: &str = "\x1b[1;92m#";
const R_DASH: &str = "\x1b[1;91m-";

fn fmt_dur_colored(d: Duration) -> String {
    let tot_secs = d.as_secs();
    let hours = tot_secs / 3600;
    let mins = (tot_secs % 3600) / 60;
    let secs = tot_secs % 60;

    format!("{W}{hours:02}{P}:{W}{mins:02}{P}:{W}{secs:02}")
}

#[allow(dead_code)]
fn formatted_width_i64(mut n: i64) -> usize {
    if n == 0 {
        return 1;
    }

    let mut width = 0;
    if n < 0 {
        width += 1; // sign
        n = -n;
    }

    let mut m = n;
    while m > 0 {
        width += 1;
        m /= 10;
    }

    width
}

fn formatted_width_u64(mut n: u64) -> usize {
    if n == 0 {
        return 1;
    }

    let mut width = 0;
    while n > 0 {
        width += 1;
        n /= 10;
    }

    width
}

fn append_progress_bar(
    mut out: impl std::io::Write,
    fill: f64,
    bar_width: usize,
) -> std::io::Result<()> {
    let filled = ((fill * bar_width as f64) as usize).clamp(0, bar_width);
    write!(
        out,
        "{C}[{}{}{C}]{N}",
        G_HASH.repeat(filled as usize),
        R_DASH.repeat((bar_width - filled) as usize)
    )
}

pub fn print_progress(progress: &Prog) {
    print!("\x1b[u");

    progress.phase.visit(
        |indexing| print_indexing_progress(&indexing),
        |scene_detection| print_scene_detection_progress(&scene_detection),
        |encoding| print_encoding_progress(&encoding),
    );

    std::io::stdout().flush().unwrap();
}

use num_traits::{ToPrimitive, Zero};
use crate::progs::{ChunkMetadata, EncodingProgress, FileMetadata, IndexingProgress, Prog, SceneDetectionProgress, SyncProgressState, TotalProgressState, WorkerEncodePhase, WorkerOperationProgress};

pub fn clamped_percent_ratio<T>(n: T, d: T) -> f64
where
    T: Copy + PartialOrd + Zero + ToPrimitive,
{
    if d.is_zero() {
        return 0.0;
    }

    (n.to_f64().unwrap() / d.to_f64().unwrap()).clamp(0.0, 1.0)
}

pub fn estimate_remaining_duration<T>(current: T, total: T, elapsed: Duration) -> Option<Duration>
where
    T: Copy + PartialOrd + ToPrimitive + Zero + std::ops::Sub<Output = T>,
{
    if total.is_zero() || current > total {
        return None;
    }

    let cur = current.to_f64()?;
    let tot = total.to_f64()?;
    let elapsed_secs = elapsed.as_secs_f64();

    if elapsed_secs <= 0.0 || cur <= 0.0 {
        return None;
    }

    // units / second
    let rate = cur / elapsed_secs;
    if rate <= 0.0 {
        return None;
    }

    let remaining_units = tot - cur;
    let remaining_secs = remaining_units / rate; // high-precision seconds (f64)

    // total expected duration = elapsed + remaining
    Some(Duration::from_secs_f64(remaining_secs))
}

pub fn estimate_remaining_duration_clamped<T>(current: T, total: T, elapsed: Duration) -> Duration
where
    T: Copy + PartialOrd + ToPrimitive + Zero + std::ops::Sub<Output = T>,
{
    estimate_remaining_duration(current, total, elapsed).unwrap_or(Duration::new(0, 0))
}

pub fn print_indexing_progress(data: &IndexingProgress) {
    let elapsed = data.last_update.saturating_duration_since(data.start);

    let elapsed_secs = elapsed.as_secs();
    let mb_processed = data.last_val as u64 / (1024 * 1024);
    let mbps = mb_processed / elapsed_secs.max(1);

    let eta = estimate_remaining_duration_clamped(data.last_val, data.tot, elapsed);

    let eta_str = fmt_dur_colored(eta);
    let current_mb = data.last_val / (1024 * 1024);
    let tot_mb = data.tot / (1024 * 1024);

    let perc_ratio = clamped_percent_ratio(data.last_val, data.tot);
    let perc = perc_ratio * 100.;

    print!("\r\x1b[2K{W}IDX: ");
    append_progress_bar(&mut std::io::stdout(), perc_ratio, BAR_WIDTH).ok();
    println!(
        " {W}{perc:.0}%{C}, {Y}{mbps} MBs{C}, {W}{eta_str}{C}, {G}{current_mb}{C}/{R}{tot_mb}{N}"
    );
}

pub fn print_scene_detection_progress(data: &SceneDetectionProgress) {
    let elapsed = data.last_update.saturating_duration_since(data.start);

    let elapsed_secs = elapsed.as_secs() as u32;
    let fps = data.last_val / elapsed_secs.max(1);

    let eta = estimate_remaining_duration_clamped(data.last_val, data.tot, elapsed);

    let eta_str = fmt_dur_colored(eta);

    let perc_ratio = clamped_percent_ratio(data.last_val, data.tot);
    let perc = perc_ratio * 100.;

    let current = data.last_val;
    let tot = data.tot;

    print!("\r\x1b[2K{W}SCD: ");
    append_progress_bar(&mut std::io::stdout(), perc_ratio, BAR_WIDTH).ok();
    println!(" {W}{perc:.0}%{C}, {Y}{fps} FPS{C}, {W}{eta_str}{C}, {G}{current}{C}/{R}{tot}{N}");
}

pub fn print_encoding_progress(data: &EncodingProgress) {
    let worker_id_width = formatted_width_u64(data.workers.len().saturating_sub(1) as u64);
    for (id, worker_data) in data.workers.iter().enumerate() {
        print!("\r\x1b[2K[{:0>width$}]", id, width = worker_id_width);

        if let Some(chunk) = &worker_data.chunk {
            print!(" {C}[{:04}", chunk.idx);

            if let Some(last_crf) = chunk.last_crf {
                print!(" / CRF {:.2}", last_crf);
            }

            if let Some(last_metric) = chunk.last_metric {
                print!(" / {:.2}", last_metric);
            }

            print!("]{N}");
        } else {
            print!(" Waiting for chunk...");
        }

        match &worker_data.operation_progress {
            WorkerOperationProgress::None => {}
            WorkerOperationProgress::Encode(p) => {
                if let WorkerEncodePhase::Waiting = p.phase {
                    print!(" Waiting for encoder...");
                }
            }
            WorkerOperationProgress::MetricCalc(p) => {
                let perc_ratio = clamped_percent_ratio(p.curr_frames, p.total_frames);
                let perc = perc_ratio * 100.;
                let fps =
                    p.curr_frames as f32 / (p.base.last_up - p.base.start).as_secs_f32().max(0.001);

                print!(" ");
                append_progress_bar(&mut std::io::stdout(), perc_ratio, BAR_WIDTH).ok();
                print!(
                    " {W}{perc:.0}%{C}, {Y}{fps:.2} FPS{C}, {G}{}{C}/{R}{}{N}",
                    p.curr_frames, p.total_frames
                );
            }
        }

        if !worker_data.message.is_empty() {
            print!(" {}{N}", worker_data.message);
        }

        println!();
    }

    print_total(&data.task_data, &data.chunk_metadata, &data.total);
}

fn get_bitrate_estimates_new(
    tot_frames: u32,
    tot_size: u64,
    tot_chunk_frames: u32,
    fps_num: u32,
    fps_den: u32,
) -> (String, String) {
    let dur_secs = tot_chunk_frames as f64 * fps_den as f64 / fps_num as f64;
    let bitrate_kbps = tot_size as f64 * 8.0 / dur_secs / 1000.0;

    let tot_dur = tot_frames as f64 * fps_den as f64 / fps_num as f64;
    let est_size = bitrate_kbps * tot_dur * 1000.0 / 8.0;

    let est_str = if est_size > 1_000_000_000.0 {
        format!("{:.1} GB", est_size / 1_000_000_000.0)
    } else {
        format!("{:.1} MB", est_size / 1_000_000.0)
    };

    (format!("{B}{bitrate_kbps:.0} kb{C}/{B}s"), format!("{R}{est_str}"))
}

fn print_total(
    task_data: &FileMetadata,
    chunk_metadata: &ChunkMetadata,
    total: &TotalProgressState,
) {
    let frames_done: u32 = total.finished_chunks.iter().map(|c| c.frames as u32).sum();

    let elapsed = total.start.elapsed();

    let chunk_finish_elapsed = total.last_finished - total.start;
    let chunk_finish_elapsed_secs = chunk_finish_elapsed.as_secs();

    let chunk_finished_elapsed_reduced = elapsed.saturating_sub(chunk_finish_elapsed);

    let new_frames = frames_done.saturating_sub(task_data.init_frames);
    let elapsed_secs = elapsed.as_secs() as usize;
    let fps = new_frames as f32 / chunk_finish_elapsed_secs.max(1) as f32;

    let eta_secs = estimate_remaining_duration_clamped(
        frames_done,
        task_data.tot_frames,
        chunk_finish_elapsed,
    )
        .saturating_sub(chunk_finished_elapsed_reduced).as_secs();

    let (h, m, s) = (elapsed_secs / 3600, (elapsed_secs % 3600) / 60, elapsed_secs % 60);
    let (eta_h, eta_m, eta_s) = (eta_secs / 3600, (eta_secs % 3600) / 60, eta_secs % 60);

    let perc_ratio = clamped_percent_ratio(frames_done, task_data.tot_frames);
    let perc = perc_ratio * 100.;

    let (tot_size, tot_chunk_frames): (u64, u32) =
        total.finished_chunks.iter().fold((0u64, 0u32), |(bytes_sum, frames_sum), c| {
            (bytes_sum + c.size, frames_sum + c.frames as u32)
        });

    let (bitrate_str, est_str) = get_bitrate_estimates_new(
        task_data.tot_frames,
        tot_size,
        tot_chunk_frames,
        task_data.fps_num,
        task_data.fps_den,
    );

    print!(
        "{W}{h:02}{P}:{W}{m:02}{P}:{W}{s:02} {C}[{G}{}{C}/{R}{}{C}] ",
        total.finished_chunks.len(),
        chunk_metadata.tot_chunks
    );
    append_progress_bar(&mut std::io::stdout(), perc_ratio, BAR_WIDTH).ok();
    println!(
        " {W}{perc:.0}% {G}{frames_done}{C}/{R}{} {C}({Y}{fps:.2} FPS{C}, \
         {W}{eta_h:02}{P}:{W}{eta_m:02}{P}:{W}{eta_s:02}{C}, {bitrate_str}{C}, {R}{est_str}{C}){N}",
        task_data.tot_frames,
    );
}

pub struct OutputThread {
    handle: Option<JoinHandle<()>>,
    stop_flag: Arc<AtomicBool>,
}

impl OutputThread {
    pub fn new(progress_state: SyncProgressState, updates_per_second: u32) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));

        let handle = {
            let stop_flag = stop_flag.clone();

            Some(std::thread::spawn(move || {
                let prog = progress_state;
                let stop = stop_flag;

                let progress_interval = Duration::from_secs(1) / updates_per_second;

                while !(*stop).load(std::sync::atomic::Ordering::Relaxed) {
                    let start = Instant::now();

                    // Output last progress
                    {
                        print_progress(&prog.read());
                    }

                    // Sleep until next update
                    thread::sleep(progress_interval.saturating_sub(start.elapsed()));
                }
            }))
        };

        Self { handle, stop_flag }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn join(&mut self) -> thread::Result<()> {
        self.handle.take().map_or(Ok(()), |handle| handle.join())
    }
}

impl Drop for OutputThread {
    fn drop(&mut self) {
        self.stop();
        let _ = self.join(); // Ignore join errors on drop
    }
}
