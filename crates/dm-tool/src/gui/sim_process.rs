//! Lifecycle management for GUI-launched `dm-tool simulate` child processes.
use crate::simulator::Profile;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(5);

struct Running {
    profile: Profile,
    child: Child,
}

type Spawner = Box<dyn Fn(&str, Profile) -> std::io::Result<Child>>;

fn spawn_binary(exe: &Path, vcan: &str, profile: Profile) -> std::io::Result<Child> {
    Command::new(exe)
        .args(["simulate", vcan, profile.cli_name()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn spawn_current_exe(vcan: &str, profile: Profile) -> std::io::Result<Child> {
    let exe = std::env::current_exe()?;
    spawn_binary(&exe, vcan, profile)
}

/// Tracks virtual-motor preset subprocesses started by this GUI instance,
/// keyed by vcan link name. Externally launched peers are never tracked or
/// terminated here.
pub(super) struct SimulatorManager {
    running: BTreeMap<String, Running>,
    ready_timeout: Duration,
    spawner: Spawner,
}

impl Default for SimulatorManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SimulatorManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}

impl SimulatorManager {
    pub fn new() -> Self {
        Self {
            running: BTreeMap::new(),
            ready_timeout: DEFAULT_READY_TIMEOUT,
            spawner: Box::new(spawn_current_exe),
        }
    }

    #[cfg(test)]
    pub fn with_spawner(
        ready_timeout: Duration,
        spawner: impl Fn(&str, Profile) -> std::io::Result<Child> + 'static,
    ) -> Self {
        Self {
            running: BTreeMap::new(),
            ready_timeout,
            spawner: Box::new(spawner),
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn with_binary(exe: std::path::PathBuf) -> Self {
        Self::with_spawner(DEFAULT_READY_TIMEOUT, move |vcan, profile| {
            spawn_binary(&exe, vcan, profile)
        })
    }

    /// Reap any child processes that have already exited on their own.
    pub fn reap_exited(&mut self) {
        self.running
            .retain(|_, entry| matches!(entry.child.try_wait(), Ok(None)));
    }

    /// Return the active preset started by this GUI on `vcan`, if still alive.
    pub fn running_profile(&mut self, vcan: &str) -> Option<Profile> {
        self.reap_exited();
        self.running.get(vcan).map(|entry| entry.profile)
    }

    /// Return the tracked preset for `vcan` without mutating.
    pub fn tracked_profile(&self, vcan: &str) -> Option<Profile> {
        self.running.get(vcan).map(|entry| entry.profile)
    }

    #[cfg(test)]
    pub fn pid(&mut self, vcan: &str) -> Option<u32> {
        self.reap_exited();
        self.running.get(vcan).map(|entry| entry.child.id())
    }

    /// Ensure `profile` is running on `vcan`.
    ///
    /// - Reuses an already running child of the same preset (preserving motor state).
    /// - Stops and reaps only this GUI's previous child on `vcan` when switching presets.
    /// - Reaps the new child on startup failure or readiness timeout.
    pub fn ensure(&mut self, vcan: &str, profile: Profile) -> Result<(), String> {
        self.reap_exited();
        if let Some(entry) = self.running.get(vcan)
            && entry.profile == profile
        {
            return Ok(());
        }
        self.stop_link(vcan);
        let mut child = (self.spawner)(vcan, profile)
            .map_err(|e| format!("could not launch simulator process: {e}"))?;
        match wait_ready(&mut child, vcan, self.ready_timeout) {
            Ok(()) => {
                self.running
                    .insert(vcan.to_owned(), Running { profile, child });
                Ok(())
            }
            Err(reason) => {
                terminate(&mut child);
                Err(reason)
            }
        }
    }

    /// Stop and reap the GUI-owned child on `vcan`, if any.
    pub fn stop_link(&mut self, vcan: &str) {
        if let Some(mut entry) = self.running.remove(vcan) {
            terminate(&mut entry.child);
        }
    }

    /// Stop and reap every child process started by this GUI.
    pub fn stop_all(&mut self) {
        let keys: Vec<_> = self.running.keys().cloned().collect();
        for key in keys {
            self.stop_link(&key);
        }
    }
}

fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_ready(child: &mut Child, vcan: &str, timeout: Duration) -> Result<(), String> {
    let Some(stdout) = child.stdout.take() else {
        return Err("simulator stdout was not captured".into());
    };
    let expected = format!("Ready on {vcan}");
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut lines = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match lines.read_line(&mut line) {
                Ok(0) => {
                    let _ = tx.send(Err("simulator exited before becoming ready".to_owned()));
                    return;
                }
                Ok(_) if line.trim() == expected => {
                    let _ = tx.send(Ok(()));
                    return;
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = tx.send(Err(format!("failed to read simulator output: {e}")));
                    return;
                }
            }
        }
    });

    let result = match rx.recv_timeout(timeout) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(msg)) => Err(msg),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "timed out waiting for simulator readiness on {vcan}"
        )),
        Err(RecvTimeoutError::Disconnected) => {
            Err("simulator readiness monitor closed unexpectedly".into())
        }
    };

    if let Err(reason) = result {
        terminate(child);
        let _ = reader.join();
        let detail = child.stderr.take().and_then(|mut err| {
            let mut text = String::new();
            err.read_to_string(&mut text).ok()?;
            let trimmed = text.trim().to_owned();
            (!trimmed.is_empty()).then_some(trimmed)
        });
        return match detail {
            Some(stderr) => Err(format!("{reason} ({stderr})")),
            None => Err(reason),
        };
    }

    let _ = reader.join();
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn fake_ready_script(vcan: &str, _profile: Profile) -> std::io::Result<Child> {
        Command::new("sh")
            .args(["-c", &format!("echo 'Ready on {vcan}'; exec sleep 30")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }

    fn process_exists(pid: u32) -> bool {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    #[test]
    fn reuses_same_preset_reaps_on_switch_and_cleans_up_on_drop() {
        let spawns = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&spawns);
        let mut manager = SimulatorManager::with_spawner(Duration::from_secs(2), move |vcan, p| {
            counter.fetch_add(1, Ordering::SeqCst);
            fake_ready_script(vcan, p)
        });

        // External process that must never be touched by SimulatorManager.
        let mut external = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let external_pid = external.id();

        manager.ensure("vcan0", Profile::Dm3520).unwrap();
        let pid1 = manager.pid("vcan0").unwrap();
        assert_eq!(spawns.load(Ordering::SeqCst), 1);

        // Same preset on the same link reuses the existing child.
        manager.ensure("vcan0", Profile::Dm3520).unwrap();
        assert_eq!(manager.pid("vcan0"), Some(pid1));
        assert_eq!(spawns.load(Ordering::SeqCst), 1);

        // Switching preset stops and reaps only the old child.
        manager.ensure("vcan0", Profile::Shared).unwrap();
        let pid2 = manager.pid("vcan0").unwrap();
        assert_ne!(pid1, pid2);
        assert!(!process_exists(pid1), "old child should be reaped");
        assert!(process_exists(pid2));
        assert_eq!(spawns.load(Ordering::SeqCst), 2);

        // Dropping the manager stops only GUI-owned children.
        drop(manager);
        assert!(!process_exists(pid2), "GUI child should be reaped on drop");
        assert!(
            process_exists(external_pid),
            "external process must remain alive"
        );
        terminate(&mut external);
    }

    #[test]
    fn startup_failure_and_timeout_reap_child_and_report_error() {
        let mut failing = SimulatorManager::with_spawner(Duration::from_secs(2), |_, _| {
            Command::new("sh")
                .args(["-c", "echo 'no such device' >&2; exit 1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        });
        let err = failing.ensure("vcan0", Profile::V0).unwrap_err();
        assert!(err.contains("no such device"), "{err}");
        assert!(failing.running_profile("vcan0").is_none());

        let spawned_pid = Arc::new(AtomicUsize::new(0));
        let pid_slot = Arc::clone(&spawned_pid);
        let mut timing_out =
            SimulatorManager::with_spawner(Duration::from_millis(120), move |_, _| {
                let child = Command::new("sleep")
                    .arg("30")
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()?;
                pid_slot.store(child.id() as usize, Ordering::SeqCst);
                Ok(child)
            });
        let start = std::time::Instant::now();
        let err = timing_out.ensure("vcan0", Profile::V0).unwrap_err();
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "readiness timeout stalled"
        );
        assert!(err.contains("timed out"), "{err}");
        assert!(timing_out.running_profile("vcan0").is_none());
        let pid = spawned_pid.load(Ordering::SeqCst) as u32;
        assert!(!process_exists(pid), "timed-out child must be reaped");
    }
}
