use std::fmt::Write;
use std::fs;
use std::path::Path;

use av_scenechange::{DetectionOptions, SceneDetectionSpeed, av_decoders, detect_scene_changes};

use crate::ffms::VidInf;
use crate::progs::SyncProgressState;

pub fn fd_scenes(
    vid_path: &Path,
    inf: &VidInf,
    scene_file: &Path,
    progs: Option<&SyncProgressState>,
) -> Result<(), Box<dyn std::error::Error>> {
    let min_dist = (inf.fps_num + inf.fps_den / 2) / inf.fps_den;
    let max_dist = ((inf.fps_num * 10 + inf.fps_den / 2) / inf.fps_den).min(300);
    let tot_frames = inf.frames;

    let mut decoder = av_decoders::Decoder::from_file(vid_path)?;

    let opts = DetectionOptions {
        analysis_speed: SceneDetectionSpeed::Standard,
        detect_flashes: false,
        min_scenecut_distance: Some(min_dist as usize),
        max_scenecut_distance: Some(max_dist as usize),
        lookahead_distance: 1,
    };

    let progress_cb: Option<Box<dyn Fn(usize, usize)>> = if let Some(p) = progs {
        Some(Box::new({
            let p = p.clone();
            move |current: usize, _keyframes: usize| {
                let mut progress = p.write();
                progress
                    .phase
                    .scene_detection_mut()
                    .map(|scd| scd.update(current as u32, tot_frames as u32));
            }
        }))
    } else {
        None
    };

    let results = if inf.is_10bit {
        detect_scene_changes::<u16>(&mut decoder, opts, None, progress_cb.as_deref())?
    } else {
        detect_scene_changes::<u8>(&mut decoder, opts, None, progress_cb.as_deref())?
    };

    let mut content = String::new();
    for &scene_frame in &results.scene_changes {
        writeln!(content, "{scene_frame}").unwrap();
    }

    fs::write(scene_file, content)?;
    Ok(())
}
