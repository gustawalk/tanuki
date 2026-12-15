import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

const agents = { codex: "Codex", claude: "Claude Code" } as const;
type Agent = keyof typeof agents;

export function AgentHookSetup() {
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null);
  const [ready, setReady] = useState<Partial<Record<Agent, boolean>>>({});

  useEffect(() => {
    let active = true;
    for (const agent of Object.keys(agents) as Agent[]) {
      void invoke<boolean>("agent_hooks_ready", { agent }).then(
        (configured) => { if (active) setReady((previous) => ({ ...previous, [agent]: configured })); },
        () => { if (active) setReady((previous) => ({ ...previous, [agent]: false })); },
      );
    }
    return () => { active = false; };
  }, []);

  async function install(agent: Agent) {
    setBusy(true);
    setStatus(null);
    try {
      const text = await invoke<string>("install_agent_hooks", { agent });
      const configured = await invoke<boolean>("agent_hooks_ready", { agent });
      setReady((previous) => ({ ...previous, [agent]: configured }));
      setStatus({ text, error: false });
    } catch (reason) {
      setStatus({ text: String(reason), error: true });
    } finally {
      setBusy(false);
    }
  }

  return <section className="settings-wide">
    <h2>Agent hook setup</h2>
    <p className="muted">Install hooks to send agent activity to Tanuki. Existing hooks are preserved. Review new or changed hooks in the agent’s /hooks screen before relying on delivery.</p>
    <div className="fields">
      {(Object.keys(agents) as Agent[]).map((agent) => <button key={agent} type="button"
        disabled={busy || ready[agent] !== false} onClick={() => void install(agent)}>
        {ready[agent] ? `${agents[agent]} hooks configured` : `Set up ${agents[agent]} hooks`}
      </button>)}
    </div>
    {status && <p className={status.error ? "error" : "muted"} role={status.error ? "alert" : "status"}>{status.text}</p>}
  </section>;
}
