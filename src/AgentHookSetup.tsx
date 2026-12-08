import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";

export function AgentHookSetup() {
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null);

  async function install(agent: "codex" | "claude") {
    setBusy(true);
    setStatus(null);
    try {
      const text = await invoke<string>("install_agent_hooks", { agent });
      setStatus({ text, error: false });
    } catch (reason) {
      setStatus({ text: String(reason), error: true });
    } finally {
      setBusy(false);
    }
  }

  return <section className="settings-wide">
    <h2>Agent hook setup</h2>
    <p className="muted">Install hooks to send agent activity to Tanuki. Existing hooks are preserved.</p>
    <div className="fields">
      <button type="button" disabled={busy} onClick={() => void install("codex")}>Set up Codex hooks</button>
      <button type="button" disabled={busy} onClick={() => void install("claude")}>Set up Claude Code hooks</button>
    </div>
    {status && <p className={status.error ? "error" : "muted"} role={status.error ? "alert" : "status"}>{status.text}</p>}
  </section>;
}
