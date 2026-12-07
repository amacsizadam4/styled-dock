//! Out-of-process status sampling. Only immutable display data reaches the UI.
mod manifest;
mod samples;

pub(crate) use manifest::{Extension, discover};
pub(crate) use samples::run_example;

use std::io::{self, Read};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use windows::Win32::Foundation::{ERROR_BROKEN_PIPE, HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::PeekNamedPipe;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::PCWSTR;

pub(crate) const MAX_ENABLED: usize = 8;
pub(crate) const DISK_ACTIVITY_ID: &str = "styled-dock.disk";
pub(crate) const NETWORK_ACTIVITY_ID: &str = "styled-dock.network";
const MAX_RESPONSE: usize = 4096;
const DEADLINE: Duration = Duration::from_secs(2);
const FAILURE_INTERVAL: Duration = Duration::from_secs(30);
const SAMPLE: &str = "--styled-dock-status-v1";
const ACTION: &str = "--styled-dock-action-v1";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Status {
    pub text: String,
    pub panel: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub id: String,
    pub name: String,
    pub action: Option<String>,
    pub state: State,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum State {
    Waiting,
    Ready(Status),
    Failed,
    Incompatible,
}

#[derive(Clone, Default)]
pub(crate) struct Snapshot(Arc<Mutex<Vec<Entry>>>);

impl Snapshot {
    pub(crate) fn entries(&self) -> Vec<Entry> {
        self.0.lock().unwrap().clone()
    }

    pub(crate) fn activities(&self) -> Vec<Entry> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| matches!(entry.id.as_str(), DISK_ACTIVITY_ID | NETWORK_ACTIVITY_ID))
            .cloned()
            .collect()
    }
}

#[derive(Default)]
struct ActiveProcess {
    stopped: bool,
    job: Option<OwnedHandle>,
}

pub(crate) struct Runtime {
    pub snapshot: Snapshot,
    active: Arc<Mutex<ActiveProcess>>,
    actions: Option<SyncSender<String>>,
}

impl Runtime {
    pub(crate) fn start(root: PathBuf, ids: Vec<String>, turkish: bool) -> Self {
        let snapshot = Snapshot::default();
        let active = Arc::new(Mutex::new(ActiveProcess::default()));
        let mut runtime = Self {
            snapshot,
            active,
            actions: None,
        };
        if !ids.is_empty() {
            let (actions, receiver) = mpsc::sync_channel(1);
            let worker_snapshot = runtime.snapshot.clone();
            let worker_active = runtime.active.clone();
            if thread::Builder::new()
                .name("dock-extensions".into())
                .spawn(move || {
                    run(
                        root,
                        &ids,
                        turkish,
                        &worker_snapshot,
                        &worker_active,
                        &receiver,
                    );
                })
                .is_ok()
            {
                runtime.actions = Some(actions);
            }
        }
        runtime
    }

    pub(crate) fn action(&self, id: String) {
        if let Some(actions) = &self.actions {
            let _ = actions.try_send(id);
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let mut active = self.active.lock().unwrap();
        active.stopped = true;
        // KILL_ON_JOB_CLOSE also covers the child if the dock exits abruptly.
        active.job.take();
    }
}

fn run(
    root: PathBuf,
    ids: &[String],
    turkish: bool,
    snapshot: &Snapshot,
    active: &Mutex<ActiveProcess>,
    actions: &Receiver<String>,
) {
    let extensions: Vec<_> = discover(&root, turkish)
        .into_iter()
        .filter(|extension| ids.contains(&extension.id))
        .take(MAX_ENABLED)
        .collect();
    *snapshot.0.lock().unwrap() = extensions
        .iter()
        .map(|extension| Entry {
            id: extension.id.clone(),
            name: extension.name.clone(),
            action: extension
                .dock_action
                .clone()
                .filter(|_| extension.compatible),
            state: if extension.compatible {
                State::Waiting
            } else {
                State::Incompatible
            },
        })
        .collect();

    let mut due: Vec<_> = extensions
        .iter()
        .map(|extension| extension.compatible.then(Instant::now))
        .collect();
    while !active.lock().unwrap().stopped {
        let next = due
            .iter()
            .enumerate()
            .filter_map(|(index, due)| due.map(|due| (due, index)))
            .min();
        let wait = next.map_or(Duration::from_secs(60), |(when, _)| {
            when.saturating_duration_since(Instant::now())
        });
        match actions.recv_timeout(wait) {
            Ok(id) => {
                if let Some(extension) = extensions
                    .iter()
                    .find(|item| item.id == id && item.compatible && item.dock_action.is_some())
                {
                    let _ = invoke(extension, ACTION, turkish, active);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some((_, index)) = next {
                    let extension = &extensions[index];
                    let status = invoke(extension, SAMPLE, turkish, active)
                        .and_then(|output| parse_status(&output));
                    due[index] = Some(
                        Instant::now()
                            + if status.is_ok() {
                                Duration::from_secs(extension.interval_seconds)
                            } else {
                                FAILURE_INTERVAL
                            },
                    );
                    snapshot.0.lock().unwrap()[index].state = match status {
                        Ok(status) => State::Ready(status),
                        Err(_) => State::Failed,
                    };
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn parse_status(output: &[u8]) -> io::Result<Status> {
    let output = std::str::from_utf8(output).map_err(io::Error::other)?;
    let status: Status = toml::from_str(output).map_err(io::Error::other)?;
    if !manifest::valid_label(&status.text)
        || status.panel.as_ref().is_some_and(|text| {
            text.lines().count() > 4 || text.lines().any(|line| !manifest::valid_label(line))
        })
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(status)
}

fn invoke(
    extension: &Extension,
    mode: &str,
    turkish: bool,
    active: &Mutex<ActiveProcess>,
) -> io::Result<Vec<u8>> {
    let executable = extension.command.as_ref().ok_or(io::ErrorKind::NotFound)?;
    let job = create_job()?;
    let mut command = Command::new(executable);
    command
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("STYLED_DOCK_LANGUAGE", if turkish { "tr" } else { "en" })
        .current_dir(executable.parent().ok_or(io::ErrorKind::NotFound)?);
    if let Some(sample) = extension.example_arg {
        command.arg("--extension-example").arg(sample);
    }
    command.arg(mode).arg(&extension.settings);
    let mut child = command.spawn()?;
    let process = HANDLE(child.as_raw_handle());
    let assigned = (|| {
        let mut active = active.lock().unwrap();
        if active.stopped {
            return Err(io::ErrorKind::Interrupted.into());
        }
        unsafe { AssignProcessToJobObject(HANDLE(job.as_raw_handle()), process) }
            .map_err(io::Error::other)?;
        active.job = Some(job);
        Ok(())
    })();
    if let Err(error) = assigned {
        let _ = child.kill();
        return Err(error);
    }

    let result = (|| {
        let mut output = Vec::new();
        let mut stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let deadline = Instant::now() + DEADLINE;
        loop {
            if Instant::now() >= deadline || active.lock().unwrap().stopped {
                return Err(io::ErrorKind::TimedOut.into());
            }
            read_available(&mut stdout, &mut output)?;
            if let Some(status) = child.try_wait()? {
                read_available(&mut stdout, &mut output)?;
                return if status.success() {
                    Ok(output)
                } else {
                    Err(io::Error::other(status.to_string()))
                };
            }
            thread::sleep(Duration::from_millis(20));
        }
    })();
    // Close on success too, so helpers cannot remain active between samples.
    active.lock().unwrap().job.take();
    result
}

fn read_available(stdout: &mut ChildStdout, output: &mut Vec<u8>) -> io::Result<()> {
    let mut bytes = 0;
    let observed = unsafe {
        PeekNamedPipe(
            HANDLE(stdout.as_raw_handle()),
            None,
            0,
            None,
            Some(&mut bytes),
            None,
        )
    };
    if let Err(error) = observed {
        return if error.code() == ERROR_BROKEN_PIPE.to_hresult() {
            Ok(())
        } else {
            Err(io::Error::other(error))
        };
    }
    let size = output
        .len()
        .checked_add(bytes as usize)
        .filter(|&size| size <= MAX_RESPONSE)
        .ok_or(io::ErrorKind::InvalidData)?;
    let start = output.len();
    output.resize(size, 0);
    stdout.read_exact(&mut output[start..])
}

fn create_job() -> io::Result<OwnedHandle> {
    let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(io::Error::other)?;
    let job = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    unsafe {
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    }
    .map_err(io::Error::other)?;
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_bounded_plain_text_status() {
        assert_eq!(
            parse_status(b"text = 'Idle'\npanel = 'More'").unwrap().text,
            "Idle"
        );
        assert!(parse_status(b"text = ''").is_err());
        assert!(parse_status(b"text = 'OK'\naction = 'command'").is_err());
        assert!(parse_status(format!("text = '{}'", "x".repeat(101)).as_bytes()).is_err());
        assert!(parse_status(b"text = \"OK\"\npanel = \"bad\\n\\nline\"").is_err());
    }
}
