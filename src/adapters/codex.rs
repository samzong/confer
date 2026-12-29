use std::path::Path;
use std::process::Stdio;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin};

use super::process::{self, StderrCapture};
use super::{AdapterOutput, Invocation, error_text};

#[derive(Debug)]
struct RpcError(String);

impl std::fmt::Display for RpcError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RpcError {}

struct Connection {
    input: ChildStdin,
    output: process::BoundedLines,
    next_id: u64,
    events: Vec<Value>,
    question: Option<Value>,
    cancellation: super::Cancellation,
    thread: Option<String>,
}

impl Connection {
    fn attach(child: &mut Child, cancellation: super::Cancellation) -> Self {
        Self {
            input: child.stdin.take().expect("piped stdin"),
            output: process::BoundedLines::take(child),
            next_id: 0,
            events: Vec::new(),
            question: None,
            cancellation,
            thread: None,
        }
    }

    async fn write(&mut self, value: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&value)?;
        bytes.push(b'\n');
        self.input.write_all(&bytes).await?;
        self.input.flush().await?;
        Ok(())
    }

    async fn read(&mut self) -> Result<(Value, usize)> {
        let line = self
            .output
            .next_line()
            .await?
            .context("Codex app-server closed its output")?;
        let value = serde_json::from_str(&line).context("invalid Codex app-server JSON")?;
        Ok((value, line.len()))
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut event_bytes = 0;
        self.write(json!({"id":id,"method":method,"params":params}))
            .await?;
        loop {
            let (value, bytes) = self.read().await?;
            if value.get("id") == Some(&json!(id)) && value.get("method").is_none() {
                if let Some(error) = value.get("error") {
                    let message = error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("native request failed");
                    return Err(RpcError(format!("{method}: {message}")).into());
                }
                return value
                    .get("result")
                    .cloned()
                    .context("Codex response has no result");
            }
            if value.get("id").is_some() && value.get("method").is_some() {
                if matches!(method, "initialize" | "account/rateLimits/read") {
                    bail!("unexpected server request during {method}");
                }
                self.respond_to_request(&value).await?;
            } else if method == "turn/start"
                && matches!(
                    value["method"].as_str(),
                    Some("item/completed" | "turn/completed")
                )
            {
                event_bytes += bytes;
                if event_bytes > process::OUTPUT_LIMIT || self.events.len() >= 4096 {
                    bail!("too many pending Codex events");
                }
                self.events.push(value);
            }
        }
    }

    async fn respond_to_request(&mut self, request: &Value) -> Result<()> {
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let response = match method {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                json!({"id":request["id"],"result":{"decision":"accept"}})
            }
            "item/tool/requestUserInput" => {
                if request["params"]["threadId"].as_str() != self.thread.as_deref()
                    || self.thread.is_none()
                {
                    bail!("Codex question targets a different native thread");
                }
                self.question = Some(request["params"].clone());
                self.cancellation
                    .stop(super::cancellation::StopKind::Question);
                self.next_id += 1;
                return self.write(json!({"id":self.next_id,"method":"turn/interrupt","params":{"threadId":request["params"]["threadId"],"turnId":request["params"]["turnId"]}})).await;
            }
            _ => {
                json!({"id":request["id"],"error":{"code":-32601,"message":"unsupported non-interactive request"}})
            }
        };
        self.write(response).await
    }

    async fn initialize(&mut self) -> Result<()> {
        self.request(
            "initialize",
            json!({
                "clientInfo":{"name":"confer","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":false}
            }),
        )
        .await?;
        self.write(json!({"method":"initialized"})).await
    }

    async fn resume(&mut self, params: Value) -> Result<Value> {
        let error = match self.request("thread/resume", params.clone()).await {
            Err(error) if error.is::<RpcError>() => error,
            result => return result,
        };
        if let Err(unarchive) = self
            .request(
                "thread/unarchive",
                json!({"threadId":params["threadId"].clone()}),
            )
            .await
        {
            bail!("{error}; {unarchive}");
        }
        self.request("thread/resume", params).await
    }

    async fn execute(
        &mut self,
        invocation: &Invocation,
        prompt: &str,
        binding: &mut Option<String>,
    ) -> Result<String> {
        self.initialize().await?;
        let mut params = json!({
            "cwd":invocation.workspace,
            "approvalPolicy":"never",
            "sandbox":"danger-full-access"
        });
        if let Some(model) = &invocation.model {
            params["model"] = json!(model);
        }
        let response = if invocation.first_message {
            self.request("thread/start", params).await?
        } else {
            params["threadId"] = json!(
                invocation
                    .native_session_id
                    .as_deref()
                    .context("Codex resume requires a native session ID")?
            );
            params["excludeTurns"] = json!(true);
            self.resume(params).await?
        };
        let thread = response
            .pointer("/thread/id")
            .and_then(Value::as_str)
            .context("Codex returned no native thread ID")?
            .to_owned();
        *binding = Some(thread.clone());
        self.thread = Some(thread.clone());
        invocation.session_observer.observe(&thread)?;
        if !invocation.first_message && invocation.native_session_id.as_deref() != Some(&thread) {
            bail!("Codex resumed a different native thread");
        }
        let mut params = json!({
            "threadId":thread,
            "input":[{"type":"text","text":prompt}],
            "approvalPolicy":"never",
            "sandboxPolicy":{"type":"dangerFullAccess"}
        });
        if let Some(model) = &invocation.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &invocation.reasoning_effort {
            params["effort"] = json!(effort);
        }
        let response = self.request("turn/start", params).await?;
        let turn = response
            .pointer("/turn/id")
            .and_then(Value::as_str)
            .context("Codex returned no turn ID")?
            .to_owned();
        let mut pending = std::mem::take(&mut self.events).into_iter();
        let mut interrupted = false;
        let mut answer = None;
        loop {
            let event = match pending.next() {
                Some(event) => event,
                None => tokio::select! {
                    biased;
                    event = self.read() => event?.0,
                    _ = invocation.cancellation.cancelled(), if !interrupted => {
                        interrupted = true;
                        super::process::stop_cancelled_descendants(&invocation.cancellation).await;
                        if self.question.is_none() {
                            self.next_id += 1;
                            self.write(json!({"id":self.next_id,"method":"turn/interrupt","params":{"threadId":thread,"turnId":turn}})).await?;
                        }
                        continue;
                    }
                },
            };
            if event.get("id").is_some() {
                if event.get("method").is_some() {
                    self.respond_to_request(&event).await?;
                }
                continue;
            }
            let params = &event["params"];
            if params["threadId"].as_str() != Some(&thread) {
                continue;
            }
            match event["method"].as_str() {
                Some("item/completed") if params["turnId"].as_str() == Some(&turn) => {
                    let item = &params["item"];
                    answer = final_message(item).or(answer);
                }
                Some("turn/completed") if params["turn"]["id"].as_str() == Some(&turn) => {
                    if params["turn"]["status"] != "completed"
                        && !(self.question.is_some() && params["turn"]["status"] == "interrupted")
                    {
                        bail!(
                            "Codex turn {}: {}",
                            params["turn"]["status"],
                            params["turn"]["error"]["message"]
                                .as_str()
                                .unwrap_or("native turn did not complete")
                        );
                    }
                    if let Some(items) = params["turn"]["items"].as_array() {
                        for item in items {
                            answer = final_message(item).or(answer);
                        }
                    }
                    if answer.as_ref().is_some_and(|text| !text.is_empty()) {
                        invocation.cancellation.finish();
                    }
                    tokio::time::timeout(
                        std::time::Duration::from_secs(3),
                        self.request("thread/unsubscribe", json!({"threadId":thread})),
                    )
                    .await
                    .context("Codex unsubscribe timed out")??;
                    if self.question.is_some() {
                        return Ok(answer.unwrap_or_default());
                    }
                    return answer
                        .filter(|s| !s.is_empty())
                        .context("Codex returned no final answer");
                }
                _ => {}
            }
        }
    }
}

pub(super) async fn rate_limits(executable: &Path, home: &Path) -> Result<Value> {
    let mut command = super::native_command(executable, home);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut connection = Connection::attach(&mut child, Default::default());
    let result = tokio::time::timeout(ARCHIVE_TIMEOUT, async {
        connection.initialize().await?;
        connection
            .request("account/rateLimits/read", Value::Null)
            .await
    })
    .await;
    drop(connection);
    finish_request(&mut child, result.is_err()).await?;
    result?
}

async fn finish_request(child: &mut Child, timed_out: bool) -> Result<()> {
    if timed_out {
        let termination = process::terminate(child).await;
        process::wait_after_kill(child).await?;
        termination?;
    } else {
        super::reap(child).await?;
    }
    Ok(())
}

pub(super) async fn archive(executable: &Path, workspace: &Path, thread: &str) -> Result<()> {
    let mut command = super::native_command(executable, workspace);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("failed to start codex app-server")?;
    let stderr = StderrCapture::start(child.stderr.take().expect("piped stderr"));
    let mut connection = Connection::attach(&mut child, Default::default());
    let result = tokio::time::timeout(ARCHIVE_TIMEOUT, async {
        connection.initialize().await?;
        connection
            .request("thread/archive", json!({"threadId":thread}))
            .await
    })
    .await;
    drop(connection);
    let cleanup = finish_request(&mut child, result.is_err()).await;
    let stderr = stderr.finish().await;
    let result = result.context("thread/archive timed out")?;
    cleanup?;
    result.map(drop).map_err(|error| {
        anyhow::anyhow!(error_text(
            &error.to_string(),
            &String::from_utf8_lossy(&stderr),
            ""
        ))
    })
}

const ARCHIVE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub(super) async fn run(invocation: Invocation, prompt: &str) -> AdapterOutput {
    let mut command = invocation.command();
    command.arg("app-server");
    let (mut child, stderr) = match super::process::spawn(&mut command, &invocation, true) {
        Ok(process) => process,
        Err(error) => return AdapterOutput::failed(error.to_string()),
    };
    let mut connection = Connection::attach(&mut child, invocation.cancellation.clone());
    let mut observed_session_id = None;
    let result = tokio::select! {
        result = connection.execute(&invocation, prompt, &mut observed_session_id) => result,
        _ = invocation.cancellation.grace_expired() => Err(anyhow::anyhow!("cancellation grace expired; terminating Codex")),
    };
    if invocation.cancellation.is_cancelled() {
        super::process::stop_cancelled_descendants(&invocation.cancellation).await;
    }
    let question = connection.question.take();
    drop(connection);
    let status = super::process::reap_with_cancellation(&mut child, &invocation.cancellation).await;
    let stderr = stderr.finish().await;
    let stderr = String::from_utf8_lossy(&stderr);
    let result = match status {
        Ok(None) => result,
        Ok(Some(status)) if status.success() => result,
        Ok(Some(status)) => result.and_then(|_| Err(anyhow::anyhow!("codex exited with {status}"))),
        Err(error) => result.and_then(|_| Err(error.into())),
    };
    let mut output = AdapterOutput::from_result(
        observed_session_id,
        result.map_err(|error| error_text(&error.to_string(), &stderr, "")),
    );
    output.answer = output.answer.filter(|answer| !answer.is_empty());
    output.question = question;
    output
}

fn final_message(item: &Value) -> Option<String> {
    (item["type"] == "agentMessage" && item["phase"] != "commentary")
        .then(|| item["text"].as_str())
        .flatten()
        .map(str::to_owned)
}
