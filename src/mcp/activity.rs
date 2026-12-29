use std::collections::HashMap;
use std::fs::{self, File, TryLockError};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::types::{RoomRecord, SeatRecord};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct RunningSeat {
    pub(crate) room: String,
    pub(crate) project: String,
    pub(crate) seat: String,
    pub(crate) agent: String,
    pub(crate) model: String,
    pub(crate) effort: String,
}

pub(crate) struct Instance {
    directory: PathBuf,
    state: Mutex<PublishedState>,
}

struct PublishedState {
    lease: Option<File>,
    seats: HashMap<String, RunningSeat>,
}

pub(crate) struct Activity {
    instance: Arc<Instance>,
    delivery: String,
}

fn published_pid(entry: &fs::DirEntry) -> Option<u32> {
    if !entry.file_type().ok()?.is_dir() {
        return None;
    }
    let name = entry.file_name();
    let (pid, suffix) = name.to_str()?.split_once('-')?;
    if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    pid.parse().ok()
}

fn sweep_inactive(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.take(128).flatten() {
        if published_pid(&entry).is_none() {
            continue;
        }
        let Ok(lease) = File::open(entry.path().join("lease")) else {
            continue;
        };
        if lease.try_lock().is_ok() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn stage_instance(root: &Path) -> Result<(tempfile::TempDir, File)> {
    let staging = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .prefix(&format!(".staging-{}-", std::process::id()))
        .tempdir_in(root)?;
    let lease = File::create(staging.path().join("lease"))?;
    lease.lock()?;
    write_snapshot(
        &staging.path().join("seats.json"),
        &Vec::<RunningSeat>::new(),
    )?;
    Ok((staging, lease))
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

impl Instance {
    pub(crate) fn register(root: &Path) -> Result<Arc<Self>> {
        fs::create_dir_all(root)?;
        sweep_inactive(root);
        let (staging, lease) = stage_instance(root)?;
        let name = staging
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(".staging-"))
            .expect("instance directory name");
        let directory = root.join(name);
        fs::rename(staging.path(), &directory)?;
        let _ = staging.keep();
        Ok(Arc::new(Self {
            directory,
            state: Mutex::new(PublishedState {
                lease: Some(lease),
                seats: HashMap::new(),
            }),
        }))
    }

    pub(crate) fn start(
        self: &Arc<Self>,
        delivery: &str,
        room: &RoomRecord,
        seat: &SeatRecord,
    ) -> Activity {
        let mut state = self.state.lock().expect("activity state");
        state.seats.insert(
            delivery.to_owned(),
            RunningSeat {
                room: room.name.clone(),
                project: room.workspace.clone(),
                seat: seat.name.clone(),
                agent: seat.agent.id().to_owned(),
                model: seat.model.clone().unwrap_or_else(|| "default".into()),
                effort: seat.reasoning_effort.clone().unwrap_or_else(|| "—".into()),
            },
        );
        self.publish(&mut state);
        Activity {
            instance: self.clone(),
            delivery: delivery.into(),
        }
    }

    fn publish(&self, state: &mut PublishedState) {
        if state.lease.is_some()
            && let Err(error) = write_snapshot(
                &self.directory.join("seats.json"),
                &state.seats.values().collect::<Vec<_>>(),
            )
        {
            if let Some(lease) = state.lease.take() {
                let _ = lease.unlock();
            }
            eprintln!("Confer running state unavailable: {error:#}");
        }
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        let mut state = self.instance.state.lock().expect("activity state");
        state.seats.remove(&self.delivery);
        self.instance.publish(&mut state);
    }
}

fn write_snapshot(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().expect("snapshot parent"))?;
    serde_json::to_writer(&mut temp, value)?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub(crate) fn live_seats(root: &Path) -> HashMap<u32, Option<Vec<RunningSeat>>> {
    let mut live = HashMap::new();
    let Ok(entries) = fs::read_dir(root) else {
        return live;
    };
    for entry in entries.flatten() {
        let Some(pid) = published_pid(&entry) else {
            continue;
        };
        let Ok(lease) = File::open(entry.path().join("lease")) else {
            continue;
        };
        match lease.try_lock_shared() {
            Ok(()) => {
                let _ = lease.unlock();
                continue;
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(_)) => continue,
        }
        let seats = fs::read(entry.path().join("seats.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        if live.insert(pid, seats).is_some() {
            live.insert(pid, None);
        }
    }
    live
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{room, seat};
    use crate::types::AgentKind;

    #[test]
    fn active_seats_follow_guards_and_ignore_unlocked_residue() {
        let root = tempfile::tempdir().unwrap();
        let instance = Instance::register(root.path()).unwrap();
        let room = room("review", "/project");
        let seat = seat("seat", "reviewer", AgentKind::Claude);
        let first = instance.start("first", &room, &seat);
        let second = instance.start("second", &room, &seat);
        let pid = std::process::id();
        let running = || {
            live_seats(root.path())
                .remove(&pid)
                .map(|seats| seats.map(|seats| seats.len()))
        };
        assert_eq!(running(), Some(Some(2)));
        drop(first);
        assert_eq!(running(), Some(Some(1)));
        drop(second);
        assert_eq!(running(), Some(Some(0)));
        instance
            .state
            .lock()
            .unwrap()
            .lease
            .take()
            .unwrap()
            .unlock()
            .unwrap();
        assert_eq!(running(), None);
    }

    #[test]
    fn registration_removes_only_unlocked_instances() {
        let root = tempfile::tempdir().unwrap();
        let dead = Instance::register(root.path()).unwrap();
        let live = Instance::register(root.path()).unwrap();
        let lease = dead.state.lock().unwrap().lease.take().unwrap();
        lease.unlock().unwrap();
        drop(lease);
        assert!(live_seats(root.path()).contains_key(&std::process::id()));
        assert!(dead.directory.exists());

        let next = Instance::register(root.path()).unwrap();
        assert!(!dead.directory.exists());
        assert!(live.directory.join("seats.json").is_file());
        assert!(next.directory.join("seats.json").is_file());
    }

    #[test]
    fn staging_is_hidden_and_registration_publishes_a_locked_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let (staging, lease) = stage_instance(root.path()).unwrap();
        assert!(live_seats(root.path()).is_empty());
        drop(lease);
        let instance = Instance::register(root.path()).unwrap();
        assert!(staging.path().join("lease").exists());
        let published = File::open(instance.directory.join("lease")).unwrap();
        assert!(matches!(
            published.try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        let seats = live_seats(root.path());
        assert!(seats[&std::process::id()].as_ref().unwrap().is_empty());
    }

    #[test]
    fn failed_publication_invalidates_previous_running_state() {
        let root = tempfile::tempdir().unwrap();
        let instance = Instance::register(root.path()).unwrap();
        let room = room("review", "/project");
        let seat = seat("seat", "reviewer", AgentKind::Claude);
        let activity = instance.start("first", &room, &seat);
        let snapshot = instance.directory.join("seats.json");
        fs::remove_file(&snapshot).unwrap();
        fs::create_dir(&snapshot).unwrap();
        drop(activity);
        fs::remove_dir(&snapshot).unwrap();
        fs::write(&snapshot, "[]").unwrap();
        assert!(!live_seats(root.path()).contains_key(&std::process::id()));
    }
}
