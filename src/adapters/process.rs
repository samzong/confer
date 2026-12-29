use super::Invocation;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};

pub(super) const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

pub(super) struct BoundedLines {
    lines: tokio::io::Lines<tokio::io::Take<BufReader<tokio::process::ChildStdout>>>,
    deadline: Option<tokio::time::Instant>,
}

impl BoundedLines {
    pub(super) fn take(child: &mut Child) -> Self {
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        Self {
            lines: stdout.take(OUTPUT_LIMIT as u64 + 1).lines(),
            deadline: None,
        }
    }

    pub(super) async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        let line = self.lines.next_line().await?;
        if line.as_ref().is_some_and(|line| line.len() > OUTPUT_LIMIT) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "adapter output line exceeded 8 MiB limit",
            ));
        }
        self.lines.get_mut().set_limit(OUTPUT_LIMIT as u64 + 1);
        Ok(line)
    }

    pub(super) async fn next_cli_line(
        &mut self,
        child: &mut Child,
        cancellation: &super::Cancellation,
    ) -> std::io::Result<Option<String>> {
        use tokio::time::{Instant, timeout_at};
        if child.id().is_some() {
            tokio::select! {
                biased;
                status = child.wait() => status.inspect_err(|_| cancellation.mark_uncertain())?,
                line = self.next_line() => return line,
            };
        }
        let deadline = *self
            .deadline
            .get_or_insert_with(|| Instant::now() + Duration::from_millis(250));
        if Instant::now() < deadline
            && let Ok(line) = timeout_at(deadline, self.next_line()).await
        {
            return line;
        }
        self.lines.get_mut().set_limit(0);
        self.lines.next_line().await
    }
}

#[cfg(unix)]
async fn kill_target(id: i32) -> std::io::Result<()> {
    unsafe extern "C" {
        fn kill(pid: std::os::raw::c_int, signal: std::os::raw::c_int) -> std::os::raw::c_int;
    }
    if unsafe { kill(id, 9) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.kind() == std::io::ErrorKind::NotFound || error.raw_os_error() == Some(3) {
        return Ok(());
    }
    if error.kind() == std::io::ErrorKind::PermissionDenied
        && process_table()
            .await?
            .iter()
            .filter(|row| {
                if id > 0 {
                    row.id == id
                } else {
                    row.group == -id
                }
            })
            .all(|row| row.zombie)
    {
        Ok(())
    } else {
        Err(error)
    }
}

#[cfg(unix)]
struct ProcessRow {
    id: i32,
    parent: i32,
    group: i32,
    zombie: bool,
}

#[cfg(unix)]
async fn process_table() -> std::io::Result<Vec<ProcessRow>> {
    let output = tokio::time::timeout(std::time::Duration::from_secs(1), async {
        for ps in ["/bin/ps", "/usr/bin/ps", "ps"] {
            match Command::new(ps)
                .args(["-A", "-o", "pid=,ppid=,pgid=,stat="])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
            {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                child => return child?.wait_with_output().await,
            }
        }
        Err(std::io::ErrorKind::NotFound.into())
    })
    .await
    .map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "process descendant scan exceeded 1s",
        )
    })??;
    if !output.status.success() {
        return Err(std::io::Error::other("process descendant scan failed"));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            Some(ProcessRow {
                id: fields.next()?.parse().ok()?,
                parent: fields.next()?.parse().ok()?,
                group: fields.next()?.parse().ok()?,
                zombie: fields.next()?.starts_with('Z'),
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| std::io::Error::other("invalid process table"))
}

#[cfg(unix)]
async fn descendant_targets(root: u32, include_root: bool) -> std::io::Result<Vec<i32>> {
    use std::collections::HashSet;
    let rows = process_table().await?;
    let mut descendants = HashSet::from([root as i32]);
    loop {
        let before = descendants.len();
        for row in &rows {
            if descendants.contains(&row.parent) {
                descendants.insert(row.id);
            }
        }
        if descendants.len() == before {
            break;
        }
    }
    let mut targets = HashSet::new();
    if include_root {
        targets.insert(-(root as i32));
    }
    for row in rows {
        if row.id != root as i32 && descendants.contains(&row.id) {
            targets.insert(
                if row.group != root as i32 && descendants.contains(&row.group) {
                    -row.group
                } else {
                    row.id
                },
            );
        }
    }
    Ok(targets.into_iter().collect())
}

pub(super) async fn stop_cancelled_descendants(cancellation: &super::Cancellation) {
    #[cfg(unix)]
    if let Some(root) = cancellation.process_id() {
        match descendant_targets(root, false).await {
            Ok(targets) => {
                for target in targets {
                    if kill_target(target).await.is_err() {
                        cancellation.mark_uncertain();
                    }
                }
            }
            Err(_) => cancellation.mark_uncertain(),
        }
    }
    #[cfg(not(unix))]
    let _ = cancellation;
}

pub(super) async fn terminate(child: &mut Child) -> std::io::Result<()> {
    #[cfg(unix)]
    if let Some(id) = child.id() {
        let targets = descendant_targets(id, true).await;
        let mut result = kill_target(-(id as i32)).await;
        match targets {
            Ok(targets) => {
                for target in targets.into_iter().filter(|target| *target != -(id as i32)) {
                    let killed = kill_target(target).await;
                    if result.is_ok() {
                        result = killed;
                    }
                }
            }
            Err(error) => result = Err(error),
        }
        let killed = if child.try_wait()?.is_some() {
            Ok(())
        } else {
            child.start_kill().or_else(|error| {
                if child.try_wait()?.is_some() {
                    Ok(())
                } else {
                    Err(error)
                }
            })
        };
        return result.and(killed);
    }
    child.start_kill()
}

pub(super) async fn wait_after_kill(
    child: &mut Child,
) -> std::io::Result<std::process::ExitStatus> {
    tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
        .await
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "process did not exit within 3s after termination",
            )
        })?
}

pub(super) async fn reap(child: &mut Child) -> std::io::Result<Option<std::process::ExitStatus>> {
    match tokio::time::timeout(std::time::Duration::from_secs(3), child.wait()).await {
        Ok(status) => status.map(Some),
        Err(_) => {
            child.start_kill()?;
            wait_after_kill(child).await?;
            Ok(None)
        }
    }
}

pub(super) async fn reap_with_cancellation(
    child: &mut Child,
    cancellation: &super::Cancellation,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    #[cfg(unix)]
    let group = child.id();
    let result = tokio::select! {
        status = reap(child) => status,
        _ = cancellation.cancelled() => {
            stop_cancelled_descendants(cancellation).await;
            tokio::select! {
                status = child.wait() => status.map(Some),
                _ = cancellation.grace_expired() => {
                    let terminated = terminate(child).await;
                    let reaped = wait_after_kill(child).await.map(|_| None);
                    terminated.and(reaped)
                }
            }
        }
    };
    #[cfg(unix)]
    let result = if cancellation.is_cancelled() && matches!(&result, Ok(Some(_))) {
        match group {
            Some(group) => kill_target(-(group as i32)).await.and(result),
            None => result,
        }
    } else {
        result
    };
    if result.is_err() {
        cancellation.mark_uncertain();
    }
    result
}

pub(super) struct StderrCapture {
    task: tokio::task::JoinHandle<()>,
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl StderrCapture {
    pub(super) fn start(mut stderr: impl tokio::io::AsyncRead + Unpin + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let captured = bytes.clone();
        let task = tokio::spawn(async move {
            let mut chunk = [0; 8192];
            while let Ok(count) = stderr.read(&mut chunk).await {
                if count == 0 {
                    break;
                }
                let mut bytes = captured.lock().expect("stderr capture lock");
                let excess = (bytes.len() + count).saturating_sub(65536);
                bytes.drain(..excess);
                bytes.extend_from_slice(&chunk[..count]);
            }
        });
        Self { task, bytes }
    }

    pub(super) async fn finish(mut self) -> Vec<u8> {
        if tokio::time::timeout(std::time::Duration::from_secs(1), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
            let _ = self.task.await;
        }
        std::mem::take(&mut *self.bytes.lock().expect("stderr capture lock"))
    }
}

pub(super) fn error_text(prefix: &str, stderr: &str, stdout: &str) -> String {
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    let prefix = redact_secrets(prefix);
    if detail.is_empty() {
        prefix
    } else {
        format!("{prefix}: {}", truncate(&redact_secrets(detail)))
    }
}

pub(super) fn redact_secrets(value: &str) -> String {
    redact_secrets_with(
        value,
        dirs::home_dir().as_deref(),
        std::env::var_os("RX_HOME"),
        super::rx::utf8_env_vars(),
    )
}

pub(super) fn redact_secrets_with(
    value: &str,
    home: Option<&Path>,
    rx_home_override: Option<std::ffi::OsString>,
    env_vars: impl IntoIterator<Item = (String, String)>,
) -> String {
    if value.is_empty() {
        return String::new();
    }
    let env_map = env_vars
        .into_iter()
        .collect::<std::collections::HashMap<_, _>>();
    let mut secrets = super::rx::collect_secrets(home, rx_home_override, &env_map);
    secrets.retain(|secret| !secret.is_empty());
    secrets.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    secrets.dedup();
    let mut redacted = value.to_string();
    for secret in secrets {
        redacted = redacted.replace(&secret, "[REDACTED]");
    }
    redacted
}

pub(super) fn truncate(value: &str) -> String {
    let mut chars = value.chars();
    let text = chars.by_ref().take(8_000).collect::<String>();
    if chars.next().is_some() {
        format!("{text}…")
    } else {
        text
    }
}

pub(super) fn spawn(
    command: &mut Command,
    invocation: &Invocation,
    interactive: bool,
) -> anyhow::Result<(Child, StderrCapture)> {
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .stdin(if interactive {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(false)
        .spawn()
        .map_err(|error| anyhow::anyhow!("failed to start {}: {error}", invocation.agent.id()))?;
    if let Some(id) = child.id() {
        invocation.cancellation.set_process_id(id);
    }
    let stderr = StderrCapture::start(child.stderr.take().expect("piped stderr"));
    Ok((child, stderr))
}

#[cfg(all(test, unix))]
#[path = "process_tests.rs"]
mod tests;
