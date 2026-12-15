#![cfg(unix)]

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn launch(root: &Path, script: &str) -> PathBuf {
    let output = Command::new(env!("CARGO_BIN_EXE_bear"))
        .current_dir(root)
        .arg("--background")
        .arg(root)
        .args(["sh", "-c", script])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let line = String::from_utf8(output.stdout).unwrap();
    PathBuf::from(line.trim().split_once("Task directory ").unwrap().1)
}

fn wait_for(path: &Path) -> String {
    let start = Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && !text.is_empty()
        {
            return text;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "Timed out waiting for {path:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn jobs_outlive_launcher_and_stop_independently() {
    let root = tempfile::tempdir().unwrap();
    let lease = File::create(root.path().join("session")).unwrap();
    lease.lock().unwrap();
    let first = launch(
        root.path(),
        "trap 'echo terminated > first; exit' TERM; echo ready; while :; do sleep 1; done",
    );
    let second = launch(
        root.path(),
        "trap 'echo terminated > second; exit' TERM; echo ready; while :; do sleep 1; done",
    );
    assert_eq!(wait_for(&first.join("output")), "ready\n");
    assert_eq!(wait_for(&second.join("output")), "ready\n");
    File::create(first.join("stop")).unwrap();
    assert_eq!(wait_for(&first.join("exit")), "Stopped");
    assert!(root.path().join("first").exists());
    assert!(!second.join("exit").exists());
    drop(lease);
    assert_eq!(wait_for(&second.join("exit")), "Stopped");
    assert!(root.path().join("second").exists());
}

#[test]
fn completed_job_records_failure_and_bounded_combined_output() {
    let root = tempfile::tempdir().unwrap();
    let lease = File::create(root.path().join("session")).unwrap();
    lease.lock().unwrap();
    let job = launch(
        root.path(),
        "printf '%30000s' x; echo out; echo err >&2; exit 7",
    );
    assert!(wait_for(&job.join("exit")).ends_with('7'));
    let log = wait_for(&job.join("output"));
    assert_eq!(log.len(), 16 * 1024);
    assert!(log.ends_with("out\nerr\n"));
}
