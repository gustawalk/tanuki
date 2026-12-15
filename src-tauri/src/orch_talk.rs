use std::{collections::HashSet, path::PathBuf, process::Stdio, time::Duration};

use tokio::{io::AsyncWriteExt, process::Command, sync::Mutex, time::timeout};

static SEND: Mutex<()> = Mutex::const_new(());

fn executable() -> Option<PathBuf> {
    std::env::var_os("TANUKI_ORCH_BRIDGE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn enabled() -> bool {
    executable().is_some()
}

pub async fn send(text: String) -> Result<String, String> {
    if text.trim().is_empty() || text.len() > 16_384 {
        return Err("Enter up to 16 KiB of text.".into());
    }
    let _send = SEND
        .try_lock()
        .map_err(|_| "The Assistant is still handling your previous message.")?;
    call("send", Some(text), Duration::from_secs(185)).await
}

pub async fn attention() -> Result<HashSet<String>, String> {
    let output = call("attention", None, Duration::from_secs(5)).await?;
    serde_json::from_str(&output).map_err(|error| error.to_string())
}

async fn call(mode: &str, text: Option<String>, limit: Duration) -> Result<String, String> {
    let executable = executable().ok_or("Orchestrator Talk mode is disabled.")?;
    if !executable.is_absolute() {
        return Err("TANUKI_ORCH_BRIDGE must be the absolute path to orch.".into());
    }
    let mut child = Command::new(executable)
        .args(["tanuki-bridge", mode])
        .stdin(if text.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("Could not start the Orchestrator bridge: {error}"))?;
    let output = timeout(limit, async move {
        if let Some(text) = text {
            let mut stdin = child.stdin.take().ok_or("Bridge input is unavailable.")?;
            stdin
                .write_all(text.as_bytes())
                .await
                .map_err(|error| error.to_string())?;
        }
        child
            .wait_with_output()
            .await
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "Orchestrator timed out. Check the Assistant before retrying.")??;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(if error.trim().is_empty() {
            "The Orchestrator bridge exited without a reply.".into()
        } else {
            error.trim().into()
        });
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}
