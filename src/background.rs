//! The provider runs the launcher with its own permissions and environment.
//! Only the detached supervisor owns a Child. Bear never executes commands
//! or signals PIDs supplied via the shared directory.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::{self, File, TryLockError},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, SystemTime},
};
use uuid::Uuid;

const TAIL: usize = 16 * 1024;

pub struct Session {
    _lease: File,
    dir: tempfile::TempDir,
}

impl Session {
    pub fn new() -> Result<Self> {
        let dir = tempfile::Builder::new().prefix("bear-jobs-").tempdir()?;
        let lease = File::create_new(dir.path().join("session"))?;
        lease.lock()?;
        Ok(Self { _lease: lease, dir })
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn launcher(&self) -> Result<String> {
        let exe = std::env::current_exe()?;
        #[cfg(windows)]
        return Ok(format!(
            "& '{}' --background '{}'",
            exe.display().to_string().replace('\'', "''"),
            self.path().display().to_string().replace('\'', "''")
        ));
        #[cfg(unix)]
        Ok(shlex::try_join([
            exe.to_str().context("Invalid Bear path")?,
            "--background",
            self.path().to_str().context("Invalid session path")?,
        ])?)
    }
}

fn held(path: &Path) -> bool {
    File::open(path)
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct Job {
    pub id: Uuid,
    pub command: String,
    pub pid: u32,
    root: PathBuf,
    started: SystemTime,
    #[serde(skip)]
    pub output: String,
    #[serde(skip)]
    pub outcome: Option<String>,
}

pub fn jobs(session: &Path, root: &Path) -> Vec<Job> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    let mut jobs: Vec<_> = fs::read_dir(session)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let id = Uuid::parse_str(entry.file_name().to_str()?).ok()?;
            let mut job: Job =
                serde_json::from_reader(File::open(dir.join("job")).ok()?.take(65536)).ok()?;
            if job.root != root || job.id != id {
                return None;
            }
            if !held(&dir.join("running")) {
                job.outcome = Some(
                    fs::read_to_string(dir.join("exit"))
                        .unwrap_or_else(|_| "Supervisor disconnected".into()),
                );
            }
            if let Ok(file) = File::open(dir.join("output")) {
                let mut data = Vec::new();
                let _ = file.take(TAIL as u64).read_to_end(&mut data);
                job.output = String::from_utf8_lossy(&data).into_owned();
            }
            Some(job)
        })
        .collect();
    jobs.sort_by_key(|j| (j.outcome.is_some(), std::cmp::Reverse(j.started)));
    jobs
}

pub fn stop(session: &Path, id: Uuid) -> Result<()> {
    match File::create_new(session.join(id.to_string()).join("stop")) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    Ok(())
}

pub fn launch(args: impl Iterator<Item = OsString>) -> Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--supervise")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and touches no Rust state.
        unsafe {
            command.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);
    }
    // The supervisor outlives this short-lived CLI. Wait only for spawn confirmation.
    let mut worker = command.spawn()?;
    let line = BufReader::new(worker.stdout.take().unwrap())
        .lines()
        .next()
        .context("Supervisor exited during startup")??;
    ensure!(line.starts_with("Started "), "{line}");
    println!("{line}");
    Ok(())
}

pub fn supervise(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let session = PathBuf::from(args.next().context("Expected a Bear session")?);
    ensure!(held(&session.join("session")), "Bear session closed");
    let program = args.next().context("Expected a command")?;
    let mut command = Command::new(&program);
    command.args(args);
    let root = std::env::current_dir()?.canonicalize()?;
    let id = Uuid::new_v4();
    let dir = session.join(id.to_string());
    fs::create_dir(&dir)?;
    let lease = File::create_new(dir.join("running"))?;
    lease.lock()?;
    let (mut reader, writer) = std::io::pipe()?;
    let mut display = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|arg| {
            shlex::try_quote(&arg.to_string_lossy())
                .unwrap()
                .into_owned()
        })
        .collect::<Vec<_>>()
        .join(" ");
    if display.len() > 2048 {
        display.truncate(display.floor_char_boundary(2048));
        display.push('…');
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()
        .with_context(|| format!("Could not start {program:?}"))?;
    drop(command);
    let job = Job {
        id,
        root,
        command: display,
        started: SystemTime::now(),
        pid: child.id(),
        output: String::new(),
        outcome: None,
    };
    let register = || -> Result<()> {
        fs::write(dir.join("job"), serde_json::to_vec(&job)?)?;
        writeln!(
            std::io::stdout(),
            "Started PID {}. Task directory {}",
            job.pid,
            dir.display()
        )?;
        Ok(())
    };
    if let Err(error) = register() {
        terminate(&mut child);
        let _ = fs::write(dir.join("exit"), "Launch interrupted");
        return Err(error);
    }

    let tail = Arc::new(Mutex::new(Vec::new()));
    let buffer = tail.clone();
    let (done, drained) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0; 8192];
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let mut data = buffer.lock().unwrap();
            data.extend_from_slice(&chunk[..n]);
            let trim = data.len().saturating_sub(TAIL);
            data.drain(..trim);
        }
        let _ = done.send(());
    });
    let mut previous = Vec::new();
    loop {
        let outcome = match child.try_wait() {
            Ok(Some(status)) => Some(status.to_string()),
            Ok(None) if !dir.join("stop").exists() && held(&session.join("session")) => None,
            result => {
                terminate(&mut child);
                Some(
                    result
                        .err()
                        .map_or_else(|| "Stopped".into(), |e| e.to_string()),
                )
            }
        };
        if outcome.is_some() {
            let _ = drained.recv_timeout(Duration::from_millis(300));
        }
        let data = tail.lock().unwrap().clone();
        if data != previous {
            let pending = dir.join("output.tmp");
            if fs::write(&pending, &data)
                .and_then(|_| fs::rename(pending, dir.join("output")))
                .is_ok()
            {
                previous = data;
            }
        }
        if let Some(outcome) = outcome {
            fs::write(dir.join("exit"), outcome)?;
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn terminate(child: &mut Child) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        if let Some(pid) = Pid::from_raw(child.id() as i32) {
            // Keep the leader unreaped until the group is gone to prevent PID reuse.
            let _ = kill_process_group(pid, Signal::TERM);
            thread::sleep(Duration::from_millis(750));
            let _ = kill_process_group(pid, Signal::KILL);
        }
    }
    #[cfg(windows)]
    let _ = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
            .join("System32")
            .join("taskkill.exe"),
    )
    .args(["/PID", &child.id().to_string(), "/T", "/F"])
    .status();
    let _ = child.kill();
    let _ = child.wait();
}
