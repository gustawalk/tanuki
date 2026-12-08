use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Mutex};

static CONFIG_WRITE: Mutex<()> = Mutex::new(());

#[tauri::command]
pub fn install_agent_hooks(agent: String) -> Result<String, String> {
    let _guard = CONFIG_WRITE
        .lock()
        .map_err(|_| "Hook setup is unavailable.")?;
    let home = || {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("Home directory is unavailable.")
    };
    let (path, snippet) = match agent.as_str() {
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
    };
    let mut config: Value = match fs::read(&path) {
        Ok(content) => serde_json::from_slice(&content)
            .map_err(|e| format!("Existing config is invalid: {e}"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error.to_string()),
    };
    let executable = match std::env::var_os("APPIMAGE") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe().map_err(|error| error.to_string())?,
    };
    let executable = executable.to_str().ok_or("The Tanuki path is not UTF-8.")?;
    let command = format!("'{}' hook {agent}", executable.replace('\'', "'\"'\"'"));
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
        let legacy = format!("tanuki hook {agent}");
        if !existing.iter().any(|group| {
            group["hooks"]
                .as_array()
                .is_some_and(|items| items.iter().any(|item| item["command"] == command))
        }) {
            if let Some(item) = existing
                .iter_mut()
                .filter_map(|group| group["hooks"].as_array_mut())
                .flatten()
                .find(|item| item["command"] == legacy)
            {
                item["command"] = json!(command);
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
