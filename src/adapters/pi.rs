use super::{AdapterOutput, Invocation, process};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout};

pub(crate) fn agent_dir() -> Result<PathBuf> {
    let home = || dirs::home_dir().context("cannot determine home directory");
    let Some(dir) = std::env::var_os("PI_CODING_AGENT_DIR").filter(|v| !v.is_empty()) else {
        return Ok(home()?.join(".pi/agent"));
    };
    let path = PathBuf::from(dir);
    if let Ok(relative) = path.strip_prefix("~") {
        return Ok(home()?.join(relative));
    }
    Ok(std::path::absolute(path)?)
}

pub(super) fn locally_configured() -> bool {
    agent_dir().is_ok_and(|dir| {
        ["auth.json", "models.json"]
            .iter()
            .any(|file| dir.join(file).is_file())
    }) || [
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "GEMINI_API_KEY",
        "OPENROUTER_API_KEY",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
}

pub(super) fn model_parts(model: &str) -> Result<(&str, &str)> {
    model
        .split_once('/')
        .filter(|(provider, id)| {
            !provider.is_empty() && !id.is_empty() && !model.contains(char::is_whitespace)
        })
        .context("Pi requires a provider/model ID from pi --list-models")
}

#[derive(Default)]
struct Session {
    pending: Option<(String, PathBuf)>,
    observed: Option<String>,
}

impl Session {
    fn observe_saved(&mut self, invocation: &Invocation) -> Result<()> {
        if let Some((id, path)) = &self.pending
            && path.is_file()
        {
            let id = self.observed.insert(id.clone());
            self.pending = None;
            invocation.session_observer.observe(id)?;
        }
        Ok(())
    }
}

fn rpc_error(message: &str, detail: &Value) -> String {
    match detail {
        Value::Null => message.to_owned(),
        Value::String(text) => format!("{message}: {text}"),
        _ => format!("{message}: {detail}"),
    }
}

struct Connection {
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

impl Connection {
    async fn send(&mut self, command: &Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(command)?;
        bytes.push(b'\n');
        self.input.write_all(&bytes).await?;
        self.input.flush().await?;
        Ok(())
    }

    async fn next(&mut self) -> Result<Value> {
        loop {
            let line = self
                .output
                .next_line()
                .await?
                .context("Pi closed its RPC output")?;
            let event: Value = serde_json::from_str(&line).context("invalid Pi RPC output")?;
            if event["type"] != "extension_ui_request" {
                return Ok(event);
            }
            if matches!(
                event["method"].as_str(),
                Some("select" | "confirm" | "input" | "editor")
            ) {
                bail!("Pi requested interactive input during a non-interactive delivery");
            }
        }
    }

    async fn request(&mut self, command: Value) -> Result<Value> {
        let name = command["type"].as_str().context("missing Pi command")?;
        self.send(&command).await?;
        loop {
            let mut event = self.next().await?;
            if event["type"] == "response" && event["command"] == name {
                if event["success"] != true {
                    bail!(rpc_error(&format!("Pi rejected {name}"), &event["error"]));
                }
                return Ok(event["data"].take());
            }
        }
    }

    async fn resolve_model<'a>(&mut self, model: &'a str) -> Result<(&'a str, &'a str)> {
        let parts = model_parts(model)?;
        if !parts.1.contains('/') {
            return Ok(parts);
        }
        let catalog = self.request(json!({"type":"get_available_models"})).await?;
        let models = catalog["models"].as_array().context("missing Pi models")?;
        let mut matches = model.match_indices('/').filter_map(|(index, _)| {
            let (provider, rest) = model.split_at(index);
            let id = &rest[1..];
            models
                .iter()
                .any(|entry| entry["provider"] == provider && entry["id"] == id)
                .then_some((provider, id))
        });
        let selected = matches
            .next()
            .context("Pi did not list this provider/model pair")?;
        ensure!(matches.next().is_none(), "ambiguous Pi provider/model ID");
        Ok(selected)
    }

    async fn prepare(&mut self, invocation: &Invocation) -> Result<Value> {
        if let Some(expected) = &invocation.native_session_id {
            let state = self
                .request(json!({"type":"get_state"}))
                .await
                .context("Pi could not resume the saved session")?;
            ensure!(
                state["sessionId"] == *expected
                    && state["messageCount"].as_u64().is_some_and(|n| n > 0),
                "Pi did not restore the saved session"
            );
        }
        let selected = match &invocation.model {
            Some(model) => Some(self.resolve_model(model).await?),
            None => None,
        };
        if let Some((provider, id)) = selected {
            self.request(json!({"type":"set_model","provider":provider,"modelId":id}))
                .await
                .with_context(|| {
                    format!("Pi could not select '{provider}/{id}'. Run pi --list-models to see available models.")
                })?;
        }
        if let Some(level) = &invocation.reasoning_effort {
            self.request(json!({"type":"set_thinking_level","level":level}))
                .await?;
        }
        let state = self.request(json!({"type":"get_state"})).await?;
        ensure!(
            state["model"]["id"].is_string() && state["model"]["provider"].is_string(),
            "Pi has no active model. Run pi --list-models to see available models."
        );
        if let Some((provider, id)) = selected {
            ensure!(
                state["model"]["provider"] == provider && state["model"]["id"] == id,
                "Pi did not select the requested model '{provider}/{id}'"
            );
        }
        if let Some(level) = &invocation.reasoning_effort {
            ensure!(
                state["thinkingLevel"] == *level,
                "Pi did not accept reasoning_effort '{level}' for this model"
            );
        }
        Ok(state)
    }

    async fn execute(
        &mut self,
        invocation: &Invocation,
        prompt: &str,
        session: &mut Session,
    ) -> Result<String> {
        let state = self.prepare(invocation).await?;
        let id = state["sessionId"]
            .as_str()
            .context("missing Pi session ID")?;
        uuid::Uuid::parse_str(id).context("invalid Pi session ID")?;
        ensure!(
            invocation
                .native_session_id
                .as_deref()
                .is_none_or(|expected| id == expected),
            "Pi changed the saved session"
        );
        let path = std::path::Path::new(
            state["sessionFile"]
                .as_str()
                .context("Pi session storage is disabled")?,
        );
        self.send(&json!({"type":"prompt","message":prompt}))
            .await?;
        session.pending = Some((id.to_owned(), path.to_owned()));
        let mut started = false;
        let mut settled = false;
        let mut last = Value::Null;
        while !started || !settled {
            let mut event = self.next().await?;
            session.observe_saved(invocation)?;
            match event["type"].as_str() {
                Some("response") if event["command"] == "prompt" => {
                    if event["success"] != true || event["data"]["disposition"] != "started" {
                        bail!(rpc_error("Pi did not start the prompt", &event["error"]));
                    }
                    started = true;
                }
                Some("message_end") if event["message"]["role"] == "assistant" => {
                    last = event["message"].take();
                }
                Some("agent_settled") => {
                    ensure!(event["aborted"] == false, "Pi aborted the prompt");
                    settled = true;
                }
                _ => {}
            }
        }
        ensure!(session.observed.is_some(), "Pi did not save its session");
        match last["stopReason"].as_str() {
            Some("stop") => {}
            Some("length") => bail!("Pi reached the response length limit"),
            Some("error") => {
                bail!(rpc_error(
                    "Pi reported a model error",
                    &last["errorMessage"]
                ))
            }
            _ => bail!("Pi did not complete the assistant response"),
        }
        if let (Some(expected), Some(actual)) =
            (&invocation.reasoning_effort, last["thinkingLevel"].as_str())
        {
            ensure!(
                actual == expected,
                "Pi answered with a different reasoning effort"
            );
        }
        ensure!(
            last["provider"] == state["model"]["provider"] && last["model"] == state["model"]["id"],
            "Pi answered with a different model"
        );
        let answer = last["content"]
            .as_array()
            .context("missing Pi response content")?
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<String>();
        ensure!(!answer.trim().is_empty(), "Pi returned no final answer");
        invocation.cancellation.finish();
        Ok(answer)
    }
}

pub(super) async fn run(invocation: Invocation, prompt: &str) -> AdapterOutput {
    let mut command = invocation.command();
    command.args(["--mode", "rpc"]);
    let dir = match agent_dir() {
        Ok(dir) => dir,
        Err(error) => return AdapterOutput::failed(error.to_string()),
    };
    command.env("PI_CODING_AGENT_DIR", &dir);
    if let Some(id) = &invocation.native_session_id {
        if uuid::Uuid::parse_str(id).is_err() {
            return AdapterOutput::failed("invalid saved Pi session ID".into());
        }
        command.args(["--session", id]);
    }
    let (mut child, stderr) = match process::spawn(&mut command, &invocation, true) {
        Ok(process) => process,
        Err(error) => return AdapterOutput::failed(error.to_string()),
    };
    let mut connection = Connection {
        input: child.stdin.take().expect("piped stdin"),
        output: BufReader::new(child.stdout.take().expect("piped stdout")).lines(),
    };
    let mut session = Session::default();
    let result = tokio::select! {
        biased;
        _ = invocation.cancellation.cancelled() => Err(anyhow::anyhow!("Pi delivery cancelled")),
        result = connection.execute(&invocation, prompt, &mut session) => result,
    };
    drop(connection.input);
    let status = tokio::select! {
        biased;
        _ = invocation.cancellation.cancelled() => {
            let terminated = process::terminate(&mut child).await;
            let reaped = process::wait_after_kill(&mut child).await;
            terminated.and(reaped).map(Some)
        }
        status = tokio::time::timeout(std::time::Duration::from_secs(6), process::reap(&mut child)) => {
            status.unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
        }
    };
    if status.is_err() {
        invocation.cancellation.mark_uncertain();
    }
    let result = match session.observe_saved(&invocation) {
        Ok(()) => result,
        Err(error) => match result {
            Ok(_) => Err(error),
            Err(cause) => Err(cause.context(error)),
        },
    };
    let result = result.and_then(|answer| {
        if let Some(status) = status? {
            ensure!(status.success(), "Pi exited with {status}");
        }
        Ok(answer)
    });
    let diagnostics = stderr.finish().await;
    let result = result.map_err(|error| {
        let log = String::from_utf8_lossy(&diagnostics);
        let error = if log.contains("No session found matching") {
            error.context("Pi could not find the saved session")
        } else if log.contains("Unknown option") || log.contains("Unknown argument") {
            error.context("This Pi CLI does not support the requested options")
        } else {
            error
        };
        let message = format!("{error:#}\n{}", log.trim());
        let redacted = process::redact_secrets_with(
            message.trim(),
            None,
            Some(dir.into_os_string()),
            std::iter::empty(),
        );
        process::truncate(&process::redact_secrets(&redacted))
    });
    AdapterOutput::from_result(session.observed, result)
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn pi_observes_a_saved_session_once_even_if_the_observer_fails() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    for event in [
        r#"{"type":"extension_ui_request","method":"input"}"#,
        r#"{"type":"response","command":"prompt","success":false}"#,
    ] {
        let directory = tempfile::tempdir().unwrap();
        let script = format!(
            r#"
read -r line
printf '{{"type":"response","command":"get_state","success":true,"data":{{"sessionId":"11111111-1111-4111-8111-111111111111","sessionFile":"%s/session.jsonl","model":{{"provider":"local","id":"model"}}}}}}\n' "$PWD"
read -r line || exit 1
touch session.jsonl
printf '%s\n' '{event}'
"#
        );
        let mut request = super::tests::pi_invocation(directory.path(), &script);
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        request.session_observer = super::SessionObserver::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            anyhow::bail!("persistence failed")
        });
        let cancellation = request.cancellation.clone();
        let output = super::run(request).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            output.observed_session_id.as_deref(),
            Some("11111111-1111-4111-8111-111111111111")
        );
        assert!(output.error.unwrap().contains("persistence failed"));
        assert!(!cancellation.is_uncertain());
    }
}
