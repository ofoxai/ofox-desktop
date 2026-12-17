//! Local, read-only replay of the six pre-labelled #24 clips.
//! No model requests, downloads or copies of the reference material.
#[path = "../../src-tauri/src/services/assistant/video_cut/quality/signal.rs"]
mod signal;
use std::{path::Path, process::Command};

fn frames(file: &Path, video: bool) -> Vec<u8> {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-nostdin", "-protocol_whitelist", "file"]);
    if video {
        command.args(["-f", "mov", "-enable_drefs", "0", "-use_absolute_path", "0"]);
    } else {
        command.args(["-f", "png_pipe"]);
    }
    let filter = if video {
        "fps=24,scale=96:96:flags=area,format=gray"
    } else {
        "scale=96:96:flags=area,format=gray"
    };
    let output = command
        .arg("-i")
        .arg(file)
        .args([
            "-vf",
            filter,
            "-frames:v",
            if video { "120" } else { "1" },
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        output.stdout.len(),
        signal::PIXELS * if video { 120 } else { 1 }
    );
    output.stdout
}
fn main() {
    let path = std::env::args_os()
        .nth(1)
        .expect("supply directory of local #24 files");
    let base = Path::new(&path);
    let mut matrix = [0; 4];
    let (mut tp, mut fp, mut missed) = (0, 0, 0);
    // One primary defect per clip from the original editorial review.
    // "floatingDroplet" intentionally requires a semantic judgement.
    for (index, label) in ["camera", "floatingDroplet", "", "camera", "", "appearance"]
        .iter()
        .enumerate()
    {
        let raw = frames(&base.join(format!("clip{index}.mp4")), true);
        let reference = frames(&base.join(format!("input{}.png", index % 3)), false);
        let camera = ["slow push in 12%", "camera slides right", "pull back"][index % 3];
        let mut result = signal::analyze(&raw, camera);
        signal::compare_reference(&mut result, &reference, &raw[..signal::PIXELS], 0);
        let predicted = !result.issues.is_empty();
        let labelled = !label.is_empty();
        matrix[match (labelled, predicted) {
            (true, true) => 0,
            (false, true) => 1,
            (true, false) => 2,
            (false, false) => 3,
        }] += 1;
        let hit = result.issues.iter().any(|i| i.kind == *label);
        tp += usize::from(hit);
        fp += result.issues.len() - usize::from(hit);
        missed += usize::from(labelled && !hit);
        println!(
            "clip {index}, expected={label}, {} frames, {result:?}",
            raw.len() / signal::PIXELS
        );
    }
    println!(
        "Clip TP {} FP {} FN {} TN {}",
        matrix[0], matrix[1], matrix[2], matrix[3]
    );
    println!("Defect TP {tp} FP {fp} FN {missed}");
}
