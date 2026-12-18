use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

static CONFIG_WRITE: Mutex<()> = Mutex::new(());

fn config_path(agent: &str) -> Result<(PathBuf, &'static str), String> {
    let home = || {
        std::env::home_dir()
            .ok_or("Home directory is unavailable.")
    };
    Ok(match agent {
        "codex" => {
            let root = match std::env::var_os("CODEX_HOME") {
                Some(root) => PathBuf::from(root),
                None => home()?.join(".codex"),
            };
            (
                root.join("hooks.json"),
                include_str!("../../hooks/codex.json"),
            )
        }
        "claude" => {
            let root = match std::env::var_os("CLAUDE_CONFIG_DIR") {
                Some(root) => PathBuf::from(root),
                None => home()?.join(".claude"),
            };
            (
                root.join("settings.json"),
                include_str!("../../hooks/claude.json"),
            )
        }
        _ => return Err("Unknown agent.".into()),
    })
}

fn read_config(path: &Path) -> Result<Value, String> {
    match fs::read(path) {
        Ok(content) => serde_json::from_slice(&content)
            .map_err(|error| format!("Existing config is invalid: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(error) => Err(error.to_string()),
    }
}

fn hook_command(agent: &str) -> Result<String, String> {
    let executable = match std::env::var_os("APPIMAGE") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe().map_err(|error| error.to_string())?,
    };
    let metadata = fs::metadata(&executable).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    let executable_bit = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(windows)]
    let executable_bit = executable.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !metadata.is_file() || !executable_bit {
        return Err("The Tanuki hook executable is unavailable.".into());
    }
    let executable = executable.to_str().ok_or("The Tanuki path is not UTF-8.")?;
    #[cfg(windows)]
    {
        Ok(format!("& '{}' hook {agent}", executable.replace('\'', "''")))
    }
    #[cfg(unix)]
    Ok(format!(
        "'{}' hook {agent}",
        executable.replace('\'', "'\"'\"'")
    ))
}

fn active_group(group: &Value) -> bool {
    group
        .get("matcher")
        .is_none_or(|matcher| matches!(matcher.as_str(), Some("" | "*")))
        && group["enabled"].as_bool() != Some(false)
}

fn configured(group: &Value, command: &str) -> bool {
    active_group(group)
        && group["hooks"].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                item["type"] == "command"
                    && item["command"] == command
                    && item["enabled"].as_bool() != Some(false)
            })
        })
}

fn hooks_ready(config: &Value, template: &Value, command: &str) -> bool {
    config["disableAllHooks"].as_bool() != Some(true)
        && template["hooks"].as_object().is_some_and(|events| {
            events.keys().all(|event| {
                config["hooks"][event]
                    .as_array()
                    .is_some_and(|groups| groups.iter().any(|group| configured(group, command)))
            })
        })
}

#[tauri::command]
pub fn agent_hooks_ready(agent: String) -> Result<bool, String> {
    let (path, snippet) = config_path(&agent)?;
    let config = read_config(&path)?;
    let template = serde_json::from_str(snippet).map_err(|err| err.to_string())?;
    Ok(hooks_ready(&config, &template, &hook_command(&agent)?))
}

#[tauri::command]
pub fn install_agent_hooks(agent: String) -> Result<String, String> {
    let _guard = CONFIG_WRITE
        .lock()
        .map_err(|_| "Hook setup is unavailable.")?;
    let (path, snippet) = config_path(&agent)?;
    let mut config = read_config(&path)?;
    if config["disableAllHooks"].as_bool() == Some(true) {
        return Err(
            "Hooks are disabled in the agent configuration. Enable them there before retrying."
                .into(),
        );
    }
    let command = hook_command(&agent)?;
    let config_root = config
        .as_object_mut()
        .ok_or("Expected an agent configuration object.")?;
    let hooks = config_root
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("Expected a hooks object.")?;
    let template: Value = serde_json::from_str(snippet).map_err(|err| err.to_string())?;
    for (event, definitions) in template["hooks"]
        .as_object()
        .ok_or("Invalid hook template.")?
    {
        let existing = hooks
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| format!("Expected a hook list for {event}."))?;
        let mut definition = definitions[0].clone();
        definition["hooks"][0]["command"] = json!(command);
        if cfg!(windows) && agent == "claude" {
            definition["hooks"][0]["shell"] = json!("powershell");
        }
        let legacy = format!("tanuki hook {agent}");
        if !existing.iter().any(|group| configured(group, &command)) {
            if let Some(item) = existing
                .iter_mut()
                .filter(|group| active_group(group))
                .filter_map(|group| group["hooks"].as_array_mut())
                .flatten()
                .find(|item| {
                    item["type"] == "command"
                        && item["command"] == legacy
                        && item["enabled"].as_bool() != Some(false)
                })
            {
                item["command"] = json!(command);
                if cfg!(windows) && agent == "claude" {
                    item["shell"] = json!("powershell");
                }
            } else {
                existing.push(definition);
            }
        }
    }
    fs::create_dir_all(path.parent().ok_or("Invalid agent config path.")?)
        .map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?;
    crate::model::atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(if agent == "codex" {
        "Codex hooks saved. Reopen Codex and review and trust them with /hooks."
    } else {
        "Claude Code hooks saved. Reopen Claude Code and review them with /hooks."
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_requires_every_enabled_hook_for_the_current_executable() {
        for agent in ["codex", "claude"] {
            let (_, snippet) = config_path(agent).unwrap();
            let template: Value = serde_json::from_str(snippet).unwrap();
            let mut config = template.clone();
            let command = format!("tanuki hook {agent}");
            assert!(hooks_ready(&config, &template, &command));
            assert!(!hooks_ready(&config, &template, "/different/tanuki hook"));
            config["hooks"]["SubagentStart"][0]["matcher"] = json!("one-profile");
            assert!(!hooks_ready(&config, &template, &command));
            config = template.clone();
            config["hooks"]
                .as_object_mut()
                .unwrap()
                .remove("SubagentStop");
            assert!(!hooks_ready(&config, &template, &command));
            config = template.clone();
            config["disableAllHooks"] = json!(true);
            assert!(!hooks_ready(&config, &template, &command));
        }
    }
}
