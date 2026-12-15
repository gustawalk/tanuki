use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use tokio::{io::AsyncWriteExt, process::Command, sync::Mutex, time::timeout};

static SEND: Mutex<()> = Mutex::const_new(());

pub fn legacy_executable() -> Option<PathBuf> {
    std::env::var_os("TANUKI_ORCH_BRIDGE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub executable: Option<PathBuf>,
}

pub fn executable(settings: &Settings, home: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = &settings.executable {
        if !path.is_absolute() || !path.is_file() {
            return Err("Select the absolute path to the installed orch executable.".into());
        }
        return Ok(path.clone());
    }
    let search = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&search)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(format!("orch{}", std::env::consts::EXE_SUFFIX)))
        .chain(home.map(|dir| {
            dir.join(".local")
                .join("bin")
                .join(format!("orch{}", std::env::consts::EXE_SUFFIX))
        }))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            "Orchestrator was not found. Install it or enter the absolute path to orch.".into()
        })
}

pub async fn send(executable: PathBuf, text: String) -> Result<String, String> {
    if text.trim().is_empty() || text.len() > 16_384 {
        return Err("Enter up to 16 KiB of text.".into());
    }
    let _send = SEND
        .try_lock()
        .map_err(|_| "The Assistant is still handling your previous message.")?;
    call(executable, "send", Some(text), Duration::from_secs(185)).await
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Approval {
    pub id: String,
    pub summary: String,
    pub warning: Option<String>,
    pub details: String,
    #[serde(default)]
    pub requires_workspace_choice: bool,
}

impl Approval {
    pub fn validate_decision(&self, approve: bool) -> Result<(), String> {
        if approve && self.requires_workspace_choice {
            return Err("Open Orchestrator to choose how to move the workspace.".into());
        }
        Ok(())
    }
}

pub async fn approvals(executable: PathBuf) -> Result<Vec<Approval>, String> {
    let output = call(executable, "approvals", None, Duration::from_secs(5)).await?;
    serde_json::from_str(&output).map_err(|error| error.to_string())
}

pub async fn resolve(executable: PathBuf, id: String, approve: bool) -> Result<(), String> {
    let mode = if approve { "approve" } else { "decline" };
    call(executable, mode, Some(id), Duration::from_secs(32))
        .await
        .map(|_| ())
}

async fn call(
    executable: PathBuf,
    mode: &str,
    text: Option<String>,
    limit: Duration,
) -> Result<String, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_choices_allow_denial_but_require_orchestrator_for_approval() {
        let mut request = Approval {
            id: "test".into(),
            summary: String::new(),
            warning: None,
            details: String::new(),
            requires_workspace_choice: true,
        };
        assert!(request.validate_decision(true).is_err());
        assert!(request.validate_decision(false).is_ok());
        request.requires_workspace_choice = false;
        assert!(request.validate_decision(true).is_ok());
    }
}
