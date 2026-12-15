import { invoke } from "@tauri-apps/api/core";
import { FormEvent, KeyboardEvent, Suspense, lazy, useEffect, useRef, useState } from "react";
import tanukiTray from "../src-tauri/assets/tray/tanuki.png?inline";
import catTray from "../src-tauri/assets/tray/cat.png?inline";
import moonTray from "../src-tauri/assets/tray/moon.png?inline";
import terminalTray from "../src-tauri/assets/tray/terminal.png?inline";
import foxTray from "../src-tauri/assets/tray/fox.png?inline";
import leafTray from "../src-tauri/assets/tray/leaf.png?inline";
import starTray from "../src-tauri/assets/tray/star.png?inline";
import frogTray from "../src-tauri/assets/tray/frog.png?inline";
import cloudTray from "../src-tauri/assets/tray/cloud.png?inline";
import mushroomTray from "../src-tauri/assets/tray/mushroom.png?inline";
import coffeeTray from "../src-tauri/assets/tray/coffee.png?inline";
import candleTray from "../src-tauri/assets/tray/candle.png?inline";
import acornTray from "../src-tauri/assets/tray/acorn.png?inline";
import heartTray from "../src-tauri/assets/tray/heart.png?inline";
import ghostTray from "../src-tauri/assets/tray/ghost.png?inline";
import pawTray from "../src-tauri/assets/tray/paw.png?inline";
import flowerTray from "../src-tauri/assets/tray/flower.png?inline";
import planetTray from "../src-tauri/assets/tray/planet.png?inline";
import { Select } from "./Select";
import { AgentHookSetup } from "./AgentHookSetup";
import type { AppUpdate } from "./AppInfo";
import { ReplyMarkdown } from "./ReplyMarkdown";
import { UiIcon } from "./UiIcon";
import type { Chatter, Fact } from "./Advanced";
import { Sprite, type Sheet } from "./PetPreview";
import "./App.css";

const AppInfo = lazy(() => import("./AppInfo").then((m) => ({ default: m.AppInfo })));
const PetsPage = lazy(() => import("./Pets").then((m) => ({ default: m.PetsPage })));
const AdvancedPage = lazy(() => import("./Advanced").then((m) => ({ default: m.AdvancedPage })));

type Page = "commands" | "inbox" | "pets" | "settings" | "integrations" | "advanced" | "app";
type Entry = { name: string; usage: string; description: string };
type CustomCommand = { name: string; executable: string; args: string[]; timeout_ms: number; auto_copy: boolean };
const defaultPetSize = 128;
const defaultPetSpeed = 1;
const trayIcons = {
  tanuki: { label: "Tanuki", image: tanukiTray },
  cat: { label: "Cat", image: catTray },
  moon: { label: "Moon", image: moonTray },
  terminal: { label: "Terminal", image: terminalTray },
  fox: { label: "Fox", image: foxTray },
  leaf: { label: "Leaf", image: leafTray },
  star: { label: "Star", image: starTray },
  frog: { label: "Frog", image: frogTray },
  cloud: { label: "Cloud", image: cloudTray },
  mushroom: { label: "Mushroom", image: mushroomTray },
  coffee: { label: "Coffee", image: coffeeTray },
  candle: { label: "Candle", image: candleTray },
  planet: { label: "Planet", image: planetTray },
  flower: { label: "Flower", image: flowerTray },
  paw: { label: "Paw", image: pawTray },
  ghost: { label: "Ghost", image: ghostTray },
  heart: { label: "Heart", image: heartTray },
  acorn: { label: "Acorn", image: acornTray },
};
type TrayIcon = keyof typeof trayIcons;
type Theme = "forest" | "slate" | "dusk" | "paper";
type IdleBehavior = {
  enabled: boolean; tired_min_seconds: number; tired_max_seconds: number;
  sleep_delay_seconds: number; wake_on_hover: boolean;
};
const themes: { value: Theme; label: string }[] = [
  { value: "forest", label: "Forest" }, { value: "slate", label: "Slate" },
  { value: "dusk", label: "Dusk" }, { value: "paper", label: "Paper" },
];
const settingsSections = ["Appearance", "Pet", "Notifications", "Custom commands"] as const;
type CommandResult = { text: string; clipboard: string | null; copied: boolean };
type Settings = {
  monitor: string; x: number; y: number; size: number; speed: number; click_through: boolean; flip_sprite: boolean;
  chatter: Chatter;
  hidden: boolean; asleep: boolean; idle_behavior: IdleBehavior; theme: Theme; pet: string; tray_icon: TrayIcon | null; commands: CustomCommand[];
};
type Notice = { id: number; title: string; detail: string; reply?: string; at: number; read: boolean };
type OrchestratorApproval = { id: string; summary: string; warning: string | null; details: string; requires_workspace_choice: boolean };
type OrchestratorSettings = { enabled: boolean; executable: string | null };
type View = {
  orchestrator: OrchestratorSettings;
  orch_approvals: OrchestratorApproval[];
  pet_revision: number;
  settings: Settings;
  monitors: { id: string; name: string }[];
  installed: string[];
  pet_name: string;
  inbox: Notice[];
  deadlines: { kind: "timer" | "reminder"; at: number; label: string }[];
  route: Page;
  route_revision: number;
  overlay_supported: boolean;
  last_codex_event: number | null;
  issue: string | null;
  catalog: Entry[];
  say_topics: string[];
  cep_states: string[];
  last_fact: Fact | null;
  update: AppUpdate;
};
const formatDate = (seconds: number) => new Date(seconds * 1000).toLocaleString();

function App() {
  const [view, setView] = useState<View | null>(null);
  const [page, setPage] = useState<Page>("commands");
  const [issue, setIssue] = useState("");
  const [logo, setLogo] = useState<Sheet | null>(null);
  const seenRoute = useRef(-1);
  const activePet = view?.settings.pet;
  const savedTheme = view?.settings.theme ?? "forest";
  useEffect(() => {
    document.documentElement.dataset.theme = savedTheme;
  }, [savedTheme]);

  function acceptView(next: View) {
    setView(next);
    if (seenRoute.current !== next.route_revision) {
      seenRoute.current = next.route_revision;
      setPage(next.route);
      window.requestAnimationFrame(() => document.querySelector<HTMLElement>(
        next.route === "commands" ? "#command-input" : "main h1",
      )?.focus());
    }
  }

  async function refresh() {
    acceptView(await invoke<View>("view"));
  }

  useEffect(() => {
    let active = true;
    const read = async () => {
      try {
        const next = await invoke<View>("view");
        if (active) { acceptView(next); setIssue(""); }
      } catch (error) { if (active) setIssue(String(error)); }
    };
    void read();
    const timer = window.setInterval(read, 450);
    return () => { active = false; window.clearInterval(timer); };
  }, []);

  useEffect(() => {
    if (!activePet) return;
    let active = true;
    invoke<Sheet>("pet_preview", { state: "idle", candidate: false }).then((sheet) => {
      if (active) setLogo(sheet);
    }).catch(() => {});
    return () => { active = false; };
  }, [activePet, view?.pet_revision]);

  useEffect(() => {
    function escape(event: globalThis.KeyboardEvent) {
      if (event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        void invoke("hide_palette").catch((error) => setIssue(String(error)));
      }
    }
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, []);

  const unread = (view?.inbox.filter((notice) => !notice.read).length ?? 0) + (view?.orch_approvals.length ?? 0);
  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-art"><Sprite sheet={logo} extent={43} /></div>
          <strong>Tanuki</strong>
        </div>
        <nav aria-label="Tanuki">
          <button className={page === "commands" ? "nav active" : "nav"} onClick={() => setPage("commands")} aria-current={page === "commands" ? "page" : undefined}>
            <UiIcon name="terminal" className="nav-icon" /> Commands
          </button>
          <button className={page === "inbox" ? "nav active" : "nav"} onClick={() => setPage("inbox")} aria-current={page === "inbox" ? "page" : undefined}>
            <UiIcon name="inbox" className="nav-icon" /> Inbox {unread > 0 && <span className="unread">{unread}</span>}
          </button>
          <button className={page === "pets" ? "nav active" : "nav"} onClick={() => setPage("pets")} aria-current={page === "pets" ? "page" : undefined}>
            <UiIcon name="paw" className="nav-icon" /> Pets
          </button>
          <button className={page === "settings" ? "nav active" : "nav"} onClick={() => setPage("settings")} aria-current={page === "settings" ? "page" : undefined}>
            <UiIcon name="settings" className="nav-icon" /> Settings
          </button>
          <button className={page === "integrations" ? "nav active" : "nav"} onClick={() => setPage("integrations")} aria-current={page === "integrations" ? "page" : undefined}>
            <UiIcon name="sliders" className="nav-icon" /> Integrations
          </button>
          <button className={page === "advanced" ? "nav active" : "nav"} onClick={() => setPage("advanced")} aria-current={page === "advanced" ? "page" : undefined}>
            <UiIcon name="sliders" className="nav-icon" /> Advanced
          </button>
          <button className={page === "app" ? "nav active" : "nav"} onClick={() => setPage("app")} aria-current={page === "app" ? "page" : undefined}>
            <UiIcon name="info" className="nav-icon" /> App
            {view?.update.status === "available" && <span className="update-badge" aria-label="Update available"><UiIcon name="up" size={14} /></span>}
          </button>
        </nav>
        <div className="sidebar-footer"><kbd>Esc</kbd> Close palette</div>
      </aside>
      <main className={page === "settings" || page === "integrations" || page === "advanced" || page === "app" ? "settings-main" : undefined}>
        {(issue || view?.issue) && <p className="error" role="alert">{issue || view?.issue}</p>}
        {view ? <>
          {page === "commands" && view.orch_approvals.length > 0 &&
            <button type="button" onClick={() => setPage("inbox")}>Review Assistant approval{view.orch_approvals.length > 1 ? "s" : ""}</button>}
          <div hidden={page !== "commands"}><Palette view={view} refresh={refresh} /></div>
          {page === "inbox" && <Inbox view={view} refresh={refresh} />}
          {page === "integrations" && <Integrations saved={view.orchestrator} refresh={refresh} />}
          <Suspense fallback={page !== "commands" && <p className="page-loading" role="status">Loading…</p>}>
            {page === "pets" && <PetsPage installed={view.installed} activeId={view.settings.pet} refresh={refresh} />}
            {page === "settings" && <SettingsPage view={view} refresh={refresh} openPets={() => setPage("pets")} />}
            {page === "advanced" && <AdvancedPage key={view.settings.pet} pet={view.settings.pet} petName={view.pet_name} saved={view.settings.chatter} lastFact={view.last_fact} refresh={refresh} />}
            {page === "app" && <AppInfo update={view.update} refresh={refresh} />}
          </Suspense>
        </> : !issue && <p role="status">Opening Tanuki…</p>}
      </main>
    </div>
  );
}

function Integrations({ saved, refresh }: { saved: OrchestratorSettings; refresh: () => Promise<void> }) {
  const [enabled, setEnabled] = useState(saved.enabled);
  const [executable, setExecutable] = useState(saved.executable ?? "");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const settings = { enabled, executable: executable.trim() || null };
  const changed = settings.enabled !== saved.enabled || settings.executable !== saved.executable;

  async function apply(action: "save_orchestrator" | "check_orchestrator") {
    setBusy(true);
    setError("");
    setStatus("");
    try {
      await invoke(action, { settings });
      if (action === "save_orchestrator") {
        await refresh();
        setStatus(enabled ? "Orchestrator enabled." : "Orchestrator disabled.");
      } else {
        setStatus("Connected to Orchestrator.");
      }
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  return <>
    <header className="page-heading"><h1 tabIndex={-1}>Integrations</h1></header>
    <form className="settings" onSubmit={(event) => { event.preventDefault(); void apply("save_orchestrator"); }}>
      <fieldset disabled={busy}>
        <legend>Orchestrator Assistant</legend>
        <label className="check"><input type="checkbox" checked={enabled} onChange={(event) => setEnabled(event.target.checked)} /> Enable Talk mode</label>
        <p className="muted">Send plain text to the Assistant and use a slash for Tanuki commands, such as /uuid.</p>
        <label>Orchestrator executable
          <input type="text" value={executable} onChange={(event) => setExecutable(event.target.value)} placeholder="Find orch automatically" spellCheck={false} autoComplete="off" />
        </label>
        <p className="muted">Orchestrator must be installed and running. Enter its full executable path if Tanuki cannot find it.</p>
        <div className="actions">
          <button type="submit" className="primary" disabled={!changed}>Save</button>
          <button type="button" onClick={() => void apply("check_orchestrator")}>Test connection</button>
        </div>
      </fieldset>
      {status && <p role="status">{status}</p>}
      {error && <p className="error" role="alert">{error}</p>}
    </form>
  </>;
}

function Palette({ view, refresh }: { view: View; refresh: () => Promise<void> }) {
  const [input, setInput] = useState("");
  const [selection, setSelection] = useState(0);
  const [result, setResult] = useState<CommandResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState<"assistant" | "command" | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const entries: Entry[] = [
    ...view.catalog,
    ...view.settings.commands.map((command) => ({
      name: command.name, usage: `/${command.name} [arguments]`, description: `Run ${command.executable}`,
    })),
  ];
  const query = input.trimStart().replace(/^\//, "");
  const topicQuery = /^(say|fact)(?:\s+(.*))?$/i.exec(query);
  const topicCommand = topicQuery?.[1].toLowerCase();
  const prefix = topicQuery?.[2]?.toLowerCase() ?? "";
  const topics = topicCommand === "fact" ? view.settings.chatter.topics : view.say_topics;
  const docQuery = /^(cpf|cnpj|cep)\s+(\S*)$/i.exec(query)
    ?? /^(cep\s+[a-z]{2})\s+(\S*)$/i.exec(query);
  const isCep = docQuery?.[1].toLowerCase().startsWith("cep");
  const needsState = docQuery?.[1].toLowerCase() === "cep";
  const docOptions = [
    { flag: "--formatted", description: "Copy with punctuation" },
    { flag: "--raw", description: "Show and copy digits only" },
    ...(isCep ? [{ flag: "--prefix", description: "Start the CEP with 1 to 7 digits" }] : []),
  ];
  if (needsState) docOptions.push(...view.cep_states.map((uf) => ({ flag: uf, description: "Look up an address in " + uf })));
  const matches = view.orchestrator.enabled && !input.trimStart().startsWith("/") ? [] : docQuery ? docOptions.filter(({ flag }) => flag.toLowerCase().startsWith(docQuery[2].toLowerCase())).map(({ flag, description }) => ({
    name: docQuery[1].toLowerCase() + " " + flag,
    usage: "/" + docQuery[1].toLowerCase() + " " + flag,
    description,
  })) : topicQuery ? topics.filter((topic) => topic.toLowerCase().startsWith(prefix)).map((topic) => ({
    name: topicCommand + " " + topic,
    usage: "/" + topicCommand + " " + topic,
    description: topicCommand === "fact" ? "Look up a Wikipedia fact" : "Say something about " + topic,
  })) : !/\s/.test(query) ? entries.filter((entry) =>
    entry.name.startsWith(query) || (!input.startsWith("/") && entry.description.toLowerCase().includes(query.toLowerCase()))) : [];
  const active = matches[Math.min(selection, matches.length - 1)];

  useEffect(() => { field.current?.focus(); }, []);
  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [selection]);

  async function execute(command: string) {
    if (busy) return;
    const talking = view.orchestrator.enabled && !command.trimStart().startsWith("/");
    setBusy(talking ? "assistant" : "command");
    if (talking) setInput("");
    setError("");
    setResult(null);
    try {
      setResult(await invoke<CommandResult>("run_command", { input: command }));
    } catch (reason) {
      if (talking) setInput((draft) => draft || command);
      setError(String(reason));
      return;
    } finally {
      setBusy(null);
    }
    try { await refresh(); }
    catch (reason) { setError(String(reason)); }
  }

  function select(entry: Entry) {
    const command = `/${entry.name}`;
    if (entry.usage.includes("<")) {
      setInput(`${command} `);
      field.current?.focus();
    } else {
      setInput(command);
      setSelection(0);
      void execute(command);
    }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    if (active && (topicQuery ? topicCommand === "say" && prefix && active.name.toLowerCase() !== query.toLowerCase() : !entries.some((entry) => entry.name === query))) {
      select(active);
      return;
    }
    if (input.trim()) void execute(view.orchestrator.enabled || input.trimStart().startsWith("/") ? input : "/" + input.trimStart());
  }

  function navigate(event: KeyboardEvent<HTMLInputElement>) {
    if (matches.length === 0) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const offset = event.key === "ArrowDown" ? 1 : -1;
      setSelection((value) => (value + offset + matches.length) % matches.length);
    }
    if (event.key === "Tab" && !event.shiftKey && active && input && input !== `/${active.name} `) {
      event.preventDefault();
      setInput(`/${active.name} `);
    }
  }

  async function copy() {
    if (!result) return;
    try {
      await invoke("copy_text", { text: result.clipboard ?? result.text });
      setResult({ ...result, copied: true });
    } catch (reason) { setError(String(reason)); }
  }

  return <>
    <header className="page-heading">
      <h1 tabIndex={-1}>{view.orchestrator.enabled ? "Orchestrator Assistant" : "Command palette"}</h1>
    </header>
    <form className="command-field" onSubmit={submit}>
      <span aria-hidden="true">›</span>
      <input
        id="command-input" ref={field} spellCheck={false} value={input}
        autoComplete="off" aria-label={view.orchestrator.enabled ? "Message or slash command" : "Slash command"} placeholder={view.orchestrator.enabled ? "Talk to the Assistant or type /command" : "Type a command"}
        role="combobox" aria-autocomplete="list" aria-expanded={matches.length > 0}
        aria-controls="command-list" aria-activedescendant={active ? `command-${encodeURIComponent(active.name)}` : undefined}
        onChange={(event) => { setInput(event.target.value); setSelection(0); }}
        onKeyDown={navigate}
      />
      <button type="submit" disabled={busy !== null || (!input && !active)} aria-label="Run command"><kbd>↵</kbd></button>
    </form>
    {busy && <p role="status" className="muted">{busy === "assistant" ? "Waiting for the Assistant…" : "Running command…"}</p>}
    {error && <pre className="error" role="alert">{error}</pre>}
    {result && <section className="result" aria-live="polite" aria-label="Command result">
      <div className="result-heading"><strong>Result</strong>{result.text &&
        <button className="text-button" onClick={() => void copy()}>{result.copied ? "Copied" : "Copy"}</button>}</div>
      <pre tabIndex={0}>{result.text || "Command finished with no output"}</pre>
    </section>}
    {matches.length > 0 && <div className="command-list" id="command-list" ref={list} role="listbox" aria-label="Matching commands">
      {matches.map((entry) =>
        <button type="button" id={`command-${encodeURIComponent(entry.name)}`} role="option" aria-selected={active?.name === entry.name}
          key={entry.name} tabIndex={-1} onClick={() => select(entry)}>
          <span className="usage">{entry.usage}</span><span className="description">{entry.description}</span>
        </button>
      )}
    </div>}
    <footer className="hints"><span><kbd>↑</kbd> <kbd>↓</kbd> Navigate</span><span><kbd>Tab</kbd> Complete</span><span><kbd>↵</kbd> Run</span></footer>
  </>;
}

function Inbox({ view, refresh }: { view: View; refresh: () => Promise<void> }) {
  const [error, setError] = useState("");
  const [resolving, setResolving] = useState(false);
  async function resolve(id: string, approve: boolean) {
    setResolving(true);
    setError("");
    try {
      await invoke("resolve_orchestrator_approval", { id, approve });
      await refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setResolving(false);
    }
  }
  async function mark(id: number | null) {
    try { await invoke("mark_read", { id }); await refresh(); }
    catch (reason) { setError(String(reason)); }
  }
  return <>
    <header className="page-heading row">
      <h1 tabIndex={-1}>Inbox</h1>
      {view.inbox.some((notice) => !notice.read) && <button className="text-button" onClick={() => void mark(null)}>Mark all read</button>}
    </header>
    {error && <p className="error" role="alert">{error}</p>}
    {view.orch_approvals.length > 0 && <>
      <h2>Assistant approvals</h2>
      <ul className="notice-list">
        {view.orch_approvals.map((item) => <li key={item.id}><div>
          <strong>{item.summary}</strong>
          {item.warning && <p className="error">{item.warning}</p>}
          <details className="result"><summary>Request details</summary><pre>{item.details}</pre></details>
          <div className="actions">
            {item.requires_workspace_choice
              ? <p className="muted">Open Orchestrator to choose how to move the workspace.</p>
              : <button type="button" className="primary" disabled={resolving} onClick={() => void resolve(item.id, true)}>Approve</button>}
            <button type="button" disabled={resolving} onClick={() => void resolve(item.id, false)}>Decline</button>
          </div>
        </div></li>)}
      </ul>
    </>}
    {view.inbox.length === 0 && view.orch_approvals.length === 0 && <p className="empty">No notifications yet.</p>}
    <ul className="notice-list">
      {view.inbox.map((notice) => <li key={notice.id}>
        <span className={notice.read ? "dot read" : "dot"} aria-label={notice.read ? "Read" : "Unread"} />
        <div>
          <strong>{notice.title}</strong>
          {notice.detail && <p>{notice.detail}</p>}
          {notice.reply && <ReplyMarkdown text={notice.reply} />}
          <time>{formatDate(notice.at)}</time>
        </div>
        {!notice.read && <button className="text-button" onClick={() => void mark(notice.id)}>Mark read</button>}
      </li>)}
    </ul>
    {view.deadlines.length > 0 && <>
      <h2>Scheduled</h2>
      <ul className="notice-list">{view.deadlines.map((deadline, index) =>
        <li key={`${deadline.at}-${index}`}><div><strong>{deadline.label}</strong>
          <p>{deadline.kind === "timer" ? "Timer" : "Reminder"} · {formatDate(deadline.at)}</p></div></li>
      )}</ul>
    </>}
  </>;
}

type CommandForm = Omit<CustomCommand, "args"> & { arguments: string; key: number };

function SettingsPage({ view, refresh, openPets }: { view: View; refresh: () => Promise<void>; openPets: () => void }) {
  const [form, setForm] = useState(view.settings);
  const [sizeDraft, setSizeDraft] = useState<string | null>(null);
  const [speedDraft, setSpeedDraft] = useState<string | null>(null);
  const [section, setSection] = useState<(typeof settingsSections)[number]>("Appearance");
  const [showMoreIcons, setShowMoreIcons] = useState(false);
  const [notificationStatus, setNotificationStatus] = useState("");
  const [randomTiming, setRandomTiming] = useState(() =>
    view.settings.idle_behavior.tired_min_seconds !== view.settings.idle_behavior.tired_max_seconds,
  );
  const iconIds = Object.keys(trayIcons) as TrayIcon[];
  const selectedIcon = form.tray_icon ?? "tanuki";
  const collapsedIcons = iconIds.slice(0, 7);
  if (!collapsedIcons.includes(selectedIcon)) collapsedIcons[6] = selectedIcon;
  const visibleIcons = showMoreIcons ? iconIds : collapsedIcons;
  useEffect(() => {
    document.documentElement.dataset.theme = form.theme;
    return () => { document.documentElement.dataset.theme = view.settings.theme; };
  }, [form.theme, view.settings.theme]);

  useEffect(() => {
    setForm((current) => current.size === view.settings.size
      ? current
      : { ...current, size: view.settings.size });
  }, [view.settings.size]);

  const [commands, setCommands] = useState<CommandForm[]>(() => view.settings.commands.map(({ args, ...command }, key) => ({
    ...command, key, arguments: JSON.stringify(args),
  })));
  const nextKey = useRef(commands.length);
  const [feedback, setFeedback] = useState("");
  const [error, setError] = useState("");
  const monitor = view.monitors.find((output) => output.id === form.monitor)?.id ?? view.settings.monitor;

  function patch<K extends keyof Settings>(key: K, value: Settings[K]) {
    setFeedback("");
    setForm((previous) => ({ ...previous, [key]: value }));
  }

  function patchIdle(values: Partial<IdleBehavior>) {
    setFeedback("");
    setForm((previous) => ({ ...previous, idle_behavior: { ...previous.idle_behavior, ...values } }));
  }

  function changeTiredTiming(random: boolean) {
    setRandomTiming(random);
    const earliest = form.idle_behavior.tired_min_seconds;
    const lower = random && earliest === 86400 ? earliest - 60 : earliest;
    patchIdle({
      tired_min_seconds: lower,
      tired_max_seconds: random ? Math.min(86400, lower + 60) : lower,
    });
  }

  function edit(key: number, values: Partial<CommandForm>) {
    setFeedback("");
    setCommands((previous) => previous.map((command) => command.key === key ? { ...command, ...values } : command));
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setError("");
    setFeedback("");
    try {
      const configuredSize = Number.isNaN(form.size) ? defaultPetSize : form.size;
      const size = Math.round(configuredSize);
      const speed = Number.isNaN(form.speed) ? defaultPetSpeed : form.speed;
      if (!(configuredSize >= 48 && configuredSize <= 640 && speed >= 0.25 && speed <= 3)) {
        throw new Error("Choose a pet size from 0.375× to 5× and a speed from 0.25× to 3×.");
      }
      const idle = form.idle_behavior;
      if (![idle.tired_min_seconds, idle.tired_max_seconds, idle.sleep_delay_seconds].every(
        (seconds) => Number.isInteger(seconds) && seconds >= 1 && seconds <= 86400,
      )) {
        throw new Error("Idle timings must be 1–86,400 seconds.");
      }
      if (randomTiming && idle.tired_min_seconds >= idle.tired_max_seconds) {
        throw new Error("Set the latest tired time higher than the earliest.");
      }
      const parsed = commands.map(({ key, arguments: raw, ...command }) => {
        const args: unknown = JSON.parse(raw);
        if (!Array.isArray(args) || !args.every((argument) => typeof argument === "string")) {
          throw new Error(`Arguments for /${command.name} must be a JSON array of strings`);
        }
        return { ...command, args };
      });
      await invoke("save_settings", { form: { ...form, size, speed, monitor, commands: parsed } });
      await refresh();
      setFeedback("Settings saved");
    } catch (reason) { setError(String(reason)); }
  }

  return <div className="settings-page">
    <header className="page-heading row">
      <h1 tabIndex={-1}>Settings</h1>
      <button type="button" className="text-button" onClick={() => void invoke("quit")}>Quit Tanuki</button>
    </header>
    <form className="settings" onSubmit={save}>
      <div className="settings-sections" role="group" aria-label="Settings sections">
        {settingsSections.map((label) => <button type="button" key={label}
          aria-pressed={section === label} onClick={() => setSection(label)}>{label}</button>)}
      </div>
      <div className="settings-content" key={section}>
      {section === "Appearance" && <>
      <section className="settings-wide">
        <h2>Theme</h2>
        <Select label="App theme" value={form.theme} options={themes} onChange={(theme) => patch("theme", theme)} />
      </section>
      <section className="settings-wide">
        <h2 id="tray-icon-title">Tray icon</h2>
        <div className="tray-choices" role="group" aria-labelledby="tray-icon-title">
          {visibleIcons.map((id) => (
            <label className="tray-choice" key={id}>
              <input type="radio" name="tray-icon" value={id} checked={selectedIcon === id}
                onChange={() => patch("tray_icon", id)} />
              <span><img src={trayIcons[id].image} alt="" width={29} height={29} />{trayIcons[id].label}</span>
            </label>
          ))}
          <button type="button" className="tray-more" aria-expanded={showMoreIcons}
            onClick={() => setShowMoreIcons(!showMoreIcons)}>
            <span aria-hidden="true">{showMoreIcons ? "−" : "···"}</span>
            <span>{showMoreIcons ? "Show fewer" : "See more"}</span>
          </button>
        </div>
      </section>
      </>}
      {section === "Pet" && <>
      {!view.overlay_supported && <p className="empty">The desktop pet requires a Wayland compositor with Layer Shell support.</p>}
      <section className="settings-wide">
        <div className="row"><h2>Desktop pet</h2>
          <button type="button" className="text-button" onClick={openPets}>Manage pets</button>
        </div>
        <Select label="Monitor" value={monitor} placeholder="No output available"
          options={view.monitors.map(({ id, name }) => ({ value: id, label: name }))}
          onChange={(value) => patch("monitor", value)} />
        <div className="fields">
          <label>Pet size (×)<input type="number" min={0.4} max={640 / defaultPetSize}
            step="0.1" placeholder="1" value={sizeDraft ?? (form.size / defaultPetSize).toFixed(1)}
            aria-describedby="pet-size-help"
            onBlur={(event) => {
              if (event.target.validity.badInput) return;
              const value = event.target.value ? Math.round(event.target.valueAsNumber * 10) / 10 : 1;
              patch("size", value * defaultPetSize);
              setSizeDraft(null);
            }}
            onChange={(event) => {
              setSizeDraft(event.target.value);
              patch("size", event.target.valueAsNumber * defaultPetSize);
            }} />
            <small id="pet-size-help" className="muted">1× is the original size.</small></label>
          <label>Animation speed (×)<input type="number" min={0.25} max={3} step="any" placeholder={String(defaultPetSpeed)} value={speedDraft ?? form.speed}
            onBlur={(event) => {
              if (event.target.validity.badInput) return;
              patch("speed", event.target.value ? event.target.valueAsNumber : defaultPetSpeed);
              setSpeedDraft(null);
            }}
            onChange={(event) => {
              setSpeedDraft(event.target.value);
              patch("speed", event.target.valueAsNumber);
            }} /></label>
        </div>
        <label className="check"><input type="checkbox" checked={form.hidden}
          onChange={(event) => patch("hidden", event.target.checked)} /> Hide pet</label>
        <label className="check"><input type="checkbox" checked={form.click_through}
          onChange={(event) => patch("click_through", event.target.checked)} /> Click through pet</label>
        <label className="check"><input type="checkbox" checked={form.flip_sprite}
          onChange={(event) => patch("flip_sprite", event.target.checked)} /> Flip sprite horizontally</label>
        {form.click_through && <p className="muted">Reopen Settings from the tray.</p>}
      </section>
      <AgentHookSetup />
      <section className="settings-wide">
        <h2>Idle behavior</h2>
        <label className="check"><input type="checkbox" checked={form.idle_behavior.enabled}
          onChange={(event) => patchIdle({ enabled: event.target.checked })} /> Get tired and sleep when idle</label>
        <fieldset className="tired-mode" disabled={!form.idle_behavior.enabled}>
          <legend>Time until tired</legend>
          <div className="tired-mode-options">
            <label><input type="radio" name="tired-timing" checked={!randomTiming}
              onChange={() => changeTiredTiming(false)} /><span>Fixed time</span></label>
            <label><input type="radio" name="tired-timing" checked={randomTiming}
              onChange={() => changeTiredTiming(true)} /><span>Random range</span></label>
          </div>
        </fieldset>
        <div className={randomTiming ? "idle-timing idle-timing-range" : "idle-timing"}>
          <label>{randomTiming ? "Earliest (sec)" : "Tired after (sec)"}<input type="number" min={1} max={86400} required
            disabled={!form.idle_behavior.enabled}
            value={Number.isNaN(form.idle_behavior.tired_min_seconds) ? "" : form.idle_behavior.tired_min_seconds}
            onChange={(event) => {
              const seconds = event.target.valueAsNumber;
              patchIdle(randomTiming ? { tired_min_seconds: seconds } : {
                tired_min_seconds: seconds, tired_max_seconds: seconds,
              });
            }} /></label>
          {randomTiming && <label>Latest (sec)<input type="number" min={1} max={86400} required
            disabled={!form.idle_behavior.enabled}
            value={Number.isNaN(form.idle_behavior.tired_max_seconds) ? "" : form.idle_behavior.tired_max_seconds}
            onChange={(event) => patchIdle({ tired_max_seconds: event.target.valueAsNumber })} /></label>}
        </div>
        {randomTiming && <p className="muted">Tanuki picks a new time within this range each idle cycle.</p>}
        <label className="sleep-delay">Time spent tired (sec)
          <input type="number" min={1} max={86400} required aria-describedby="sleep-delay-help"
            disabled={!form.idle_behavior.enabled}
            value={Number.isNaN(form.idle_behavior.sleep_delay_seconds) ? "" : form.idle_behavior.sleep_delay_seconds}
            onChange={(event) => patchIdle({ sleep_delay_seconds: event.target.valueAsNumber })} />
        </label>
        <p className="muted" id="sleep-delay-help">Once Tanuki gets tired, it waits this many seconds before falling asleep.</p>
        <div className="fields">
          <label className="check"><input type="checkbox" checked={form.idle_behavior.wake_on_hover}
            onChange={(event) => patchIdle({ wake_on_hover: event.target.checked })} /> Wake on hover</label>
        </div>
      </section>
      </>}
      {section === "Notifications" && <section className="settings-wide">
        <h2>Notifications</h2>
        <p className="muted">Tanuki reports agent activity, timers, and reminders in its balloon. Agent completions also appear in the Inbox. Desktop alerts are used when the pet is hidden.</p>
        <p className="muted">{view.last_codex_event === null
          ? "Waiting for the first Codex event. In the Codex CLI, open /hooks and approve the Tanuki hooks."
          : "Last Codex event received " + formatDate(view.last_codex_event)}</p>
        <div className="actions">
          <button type="button" onClick={async () => {
            setNotificationStatus("Sending a test notification…");
            try {
              const desktop = await invoke<boolean>("test_notification");
              setNotificationStatus(desktop ? "Your desktop accepted the test notification." : "Look for the test message in your pet’s balloon.");
            } catch (reason) {
              setNotificationStatus(String(reason));
            }
          }}>Send test notification</button>
        </div>
        <p role="status">{notificationStatus}</p>
      </section>}
      {section === "Custom commands" &&
      <section className="settings-wide">
        <div className="row"><h2>Custom commands</h2><button type="button" className="text-button"
          onClick={() => {
            const key = nextKey.current++;
            setCommands((previous) => [...previous, { key, name: "", executable: "", arguments: "[]", timeout_ms: 5000, auto_copy: false }]);
          }}>Add command</button></div>
        {commands.length === 0 && <p className="muted">No custom commands registered.</p>}
        {commands.map((command) => <fieldset key={command.key}>
          <div className="fields">
            <label>Slash name<input value={command.name} placeholder="dev-cpf" pattern="[a-z][a-z0-9-]*" required
              onChange={(event) => edit(command.key, { name: event.target.value })} /></label>
            <label>Timeout (ms)<input type="number" value={command.timeout_ms} min={50} max={60000} required
              onChange={(event) => edit(command.key, { timeout_ms: event.target.valueAsNumber })} /></label>
          </div>
          <label>Executable<input value={command.executable} placeholder="dev" required
            onChange={(event) => edit(command.key, { executable: event.target.value })} /></label>
          <label>Argument array<textarea rows={2} value={command.arguments} placeholder={'["cpf"]'}
            onChange={(event) => edit(command.key, { arguments: event.target.value })} /></label>
          <div className="row">
            <label className="check"><input type="checkbox" checked={command.auto_copy}
              onChange={(event) => edit(command.key, { auto_copy: event.target.checked })} /> Auto-copy output</label>
            <button type="button" className="text-button" onClick={() => setCommands((items) => items.filter((item) => item.key !== command.key))}>Remove</button>
          </div>
        </fieldset>)}
      </section>}
      </div>
      <footer className="settings-footer">
        <div>
          {error && <p className="error" role="alert">{error}</p>}
          {feedback && <p className="muted" role="status">{feedback}</p>}
        </div>
        <button className="primary" type="submit">Save settings</button>
      </footer>
    </form>
  </div>;
}

export default App;
