import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import type { FormEvent } from "react";
import { Select } from "./Select";

type SpeechInterval = { min_seconds: number; max_seconds: number };

export type Chatter = {
  idle_facts: boolean;
  fact_interval: SpeechInterval;
  topics: string[];
  agent_updates: boolean;
  working_lines: boolean;
  work_interval: SpeechInterval;
  interaction_lines: boolean;
};

export type Fact = { topic: string; title: string; text: string; url: string };

function IntervalFields({ label, value, onChange }: {
  label: string;
  value: SpeechInterval;
  onChange: (value: SpeechInterval) => void;
}) {
  const format = (seconds: number) => Number.isFinite(seconds) ? Math.round(seconds * 100 / 60) / 100 : "";
  return <fieldset>
    <legend>{label}</legend>
    <div className="fields">
      <label>Earliest (min)<input type="number" min={5} max={1440} step="any" required
        value={format(value.min_seconds)} onChange={(event) => onChange({
          ...value, min_seconds: Math.round(event.target.valueAsNumber * 60),
        })} /></label>
      <label>Latest (min)<input type="number" min={5} max={1440} step="any" required
        value={format(value.max_seconds)} onChange={(event) => onChange({
          ...value, max_seconds: Math.round(event.target.valueAsNumber * 60),
        })} /></label>
    </div>
  </fieldset>;
}

export function AdvancedPage({ saved, lastFact, refresh }: {
  saved: Chatter;
  lastFact: Fact | null;
  refresh: () => Promise<void>;
}) {
  const [form, setForm] = useState(saved);
  const [topicsText, setTopicsText] = useState(saved.topics.join("\n"));
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const topics = topicsText.split("\n").map((topic) => topic.trim()).filter(Boolean);
  const choices = [...new Set(topics)];
  const previewTopic = choices.includes(selected) ? selected : choices[0];

  function change<K extends keyof Chatter>(key: K, value: Chatter[K]) {
    setMessage("");
    setForm((previous) => ({ ...previous, [key]: value }));
  }

  async function apply(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError("");
    setMessage("");
    try {
      await invoke("save_chatter", { chatter: { ...form, topics } });
      await refresh();
      setMessage("Advanced settings saved.");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  async function preview() {
    if (!previewTopic) return;
    setBusy(true);
    setError("");
    setMessage("Looking up a fact…");
    try {
      await invoke<Fact>("preview_fact", { topic: previewTopic });
      await refresh();
      setMessage("Fact ready.");
    } catch (reason) {
      setMessage("");
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  return <div className="settings-page">
    <header className="page-heading"><h1 tabIndex={-1}>Advanced</h1></header>
    <form className="settings" onSubmit={apply}>
      <div className="settings-content">
        <section className="settings-wide">
          <h2>Idle facts</h2>
          <label className="check"><input type="checkbox" checked={form.idle_facts}
            onChange={(event) => change("idle_facts", event.target.checked)} /> Tell me facts while Tanuki is idle</label>
          <p className="muted">Tanuki looks for specific details in Wikipedia articles. When a fact is due during sleep, it waits for the pet to wake up.</p>
          <label>Interest topics<textarea rows={4} value={topicsText} aria-describedby="topic-help"
            placeholder={"Astronomy\nWildlife\nComputing history"}
            onChange={(event) => { setTopicsText(event.target.value); setMessage(""); }} /></label>
          <p className="muted" id="topic-help">Add one topic per line, up to 12. Specific topics such as ocean currents give more relevant results.</p>
          <IntervalFields label="Time between idle facts" value={form.fact_interval}
            onChange={(value) => change("fact_interval", value)} />
          <Select label="Preview topic" value={previewTopic ?? ""} placeholder="Add a topic to preview"
            options={choices.map((value) => ({ value, label: value }))} onChange={setSelected} />
          <div className="actions">
            <button type="button" disabled={!previewTopic || busy} onClick={() => void preview()}>Try a fact</button>
          </div>
          {lastFact && <div className="advanced-fact">
            <h3>{lastFact.title}</h3>
            <p>{lastFact.text}</p>
            <button type="button" className="text-button" onClick={async () => {
              try {
                await invoke("copy_text", { text: lastFact.url });
                setMessage("Wikipedia source link copied.");
              } catch (reason) { setError(String(reason)); }
            }}>Copy Wikipedia source link</button>
          </div>}
        </section>
        <section className="settings-wide">
          <h2>Activity speech</h2>
          <label className="check"><input type="checkbox" checked={form.agent_updates}
            onChange={(event) => change("agent_updates", event.target.checked)} /> Announce agent activity in the balloon</label>
          <label className="check"><input type="checkbox" checked={form.working_lines}
            onChange={(event) => change("working_lines", event.target.checked)} /> Say occasional phrases while an agent works</label>
          <IntervalFields label="Time between activity phrases" value={form.work_interval}
            onChange={(value) => change("work_interval", value)} />
          <p className="muted">This also spaces out comments about agent progress and responses to pokes. Completion alerts and command replies appear right away.</p>
          <label className="check"><input type="checkbox" checked={form.interaction_lines}
            onChange={(event) => change("interaction_lines", event.target.checked)} /> Say something when I poke the pet</label>
        </section>
      </div>
      <div className="settings-footer">
        <div>{error ? <p className="error" role="alert">{error}</p> : <p className="muted" role="status">{message}</p>}</div>
        <button type="submit" className="primary" disabled={busy}>Save advanced settings</button>
      </div>
    </form>
  </div>;
}
