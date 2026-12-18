import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { FormEvent, KeyboardEvent, Suspense, lazy, useEffect, useLayoutEffect, useRef, useState } from "react";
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

type Page = "conversation" | "commands" | "inbox" | "pets" | "settings" | "integrations" | "advanced" | "app";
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
type CommandResult = { text: string; clipboard: string | null; copied: boolean; assistant_reply: boolean; submission_uncertain: boolean };
type Settings = {
  integrations: IntegrationManifest[];
  monitor: string; x: number; y: number; size: number; speed: number; click_through: boolean; flip_sprite: boolean;
  chatter: Chatter;
  hidden: boolean; asleep: boolean; idle_behavior: IdleBehavior; theme: Theme; pet: string; tray_icon: TrayIcon | null; commands: CustomCommand[];
};
type Notice = { id: number; title: string; detail: string; reply?: string; at: number };
type IntegrationApproval = { id: string; summary: string; warning: string | null; details: string; workspace: string | null; requires_workspace_choice: boolean };
type IntegrationManifest = { version: number; id: string; name: string; protocol: string; executable: string; args: string[] };
type ChatMessage = {
  id: number;
  text: string;
  delivery: "queued" | "editing" | "sending" | "sent" | "remote_queued" | "unconfirmed" | "failed" | "cancelled";
  detail: string | null;
  attachments: number;
};
type View = {
  active_integration: IntegrationManifest | null;
  integration_approvals: IntegrationApproval[];
  integration_replies: [number, string][];
  conversation_messages: ChatMessage[];
  read_replies: number[];
  pet_revision: number;
  settings: Settings;
  monitors: { id: string; name: string }[];
  installed: string[];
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
  const lastView = useRef(0);
  const readOrdinal = useRef(0);
  const activePet = view?.settings.pet;
  const savedTheme = view?.settings.theme;
  useLayoutEffect(() => {
    if (savedTheme) document.documentElement.dataset.theme = savedTheme;
  }, [savedTheme]);

  const routeRevision = view?.route_revision;
  useEffect(() => {
    if (routeRevision !== undefined || issue) {
      void invoke("palette_ready", { routeRevision }).catch((error) => setIssue(String(error)));
    }
  }, [routeRevision, issue]);

  function acceptView(next: View, ordinal: number) {
    if (ordinal < lastView.current) return;
    lastView.current = ordinal;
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
    const ordinal = ++readOrdinal.current;
    acceptView(await invoke<View>("view"), ordinal);
  }

  useEffect(() => {
    let active = true;
    let timer: number;
    const read = async () => {
      const ordinal = ++readOrdinal.current;
      try {
        const next = await invoke<View>("view");
        if (active) { acceptView(next, ordinal); setIssue(""); }
      } catch (error) { if (active) setIssue(String(error)); }
    };
    const poll = async () => {
      if (!active) return;
      if (document.visibilityState === "visible") await read();
      if (active) timer = window.setTimeout(poll, 700);
    };
    const unlisten = listen("palette-open", () => { if (active) void read(); });
    void unlisten.then(() => { if (active) void read(); }, () => { if (active) void read(); });
    timer = window.setTimeout(poll, 700);
    return () => {
      active = false;
      window.clearTimeout(timer);
      void unlisten.then((stop) => stop(), () => {});
    };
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

  const pendingApprovals = view?.integration_approvals.length ?? 0;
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
          {view?.active_integration && <button className={page === "conversation" ? "nav active" : "nav"} onClick={() => setPage("conversation")} aria-current={page === "conversation" ? "page" : undefined}>
            <UiIcon name="conversation" className="nav-icon" /> Conversation
          </button>}
          <button className={page === "inbox" ? "nav active" : "nav"} onClick={() => setPage("inbox")} aria-current={page === "inbox" ? "page" : undefined}>
            <UiIcon name="inbox" className="nav-icon" /> Inbox {pendingApprovals > 0 && <span className="unread" aria-label={`${pendingApprovals} pending approvals`}>{pendingApprovals}</span>}
          </button>
          <button className={page === "pets" ? "nav active" : "nav"} onClick={() => setPage("pets")} aria-current={page === "pets" ? "page" : undefined}>
            <UiIcon name="paw" className="nav-icon" /> Pets
          </button>
          <button className={page === "settings" ? "nav active" : "nav"} onClick={() => setPage("settings")} aria-current={page === "settings" ? "page" : undefined}>
            <UiIcon name="settings" className="nav-icon" /> Settings
          </button>
          <button className={page === "integrations" ? "nav active" : "nav"} onClick={() => setPage("integrations")} aria-current={page === "integrations" ? "page" : undefined}>
            <UiIcon name="plug" className="nav-icon" /> Integrations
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
          {page === "commands" && view.integration_approvals.length > 0 &&
            <button type="button" onClick={() => setPage("inbox")}>Review Assistant approval{view.integration_approvals.length > 1 ? "s" : ""}</button>}
          <div hidden={page !== "commands"}><Palette view={view} refresh={refresh} /></div>
          {page === "conversation" && <Conversation view={view} refresh={refresh} />}
          {page === "inbox" && <Inbox view={view} refresh={refresh} openAdvanced={() => setPage("advanced")} />}
          {page === "integrations" && <Integrations installed={view.settings.integrations} active={view.active_integration} refresh={refresh} />}
          <Suspense fallback={page !== "commands" && <p className="page-loading" role="status">Loading…</p>}>
            {page === "pets" && <PetsPage installed={view.installed} activeId={view.settings.pet} refresh={refresh} />}
            {page === "settings" && <SettingsPage view={view} refresh={refresh} openPets={() => setPage("pets")} />}
            {page === "advanced" && <AdvancedPage saved={view.settings.chatter} lastFact={view.last_fact} refresh={refresh} />}
            {page === "app" && <AppInfo update={view.update} refresh={refresh} />}
          </Suspense>
        </> : !issue && <p role="status">Opening Tanuki…</p>}
      </main>
    </div>
  );
}

function Integrations({ installed, active, refresh }: {
  installed: IntegrationManifest[];
  active: IntegrationManifest | null;
  refresh: () => Promise<void>;
}) {
  const [file, setFile] = useState<File | null>(null);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{ id?: string; text: string; error?: boolean }>();
  const picker = useRef<HTMLInputElement>(null);

  async function importManifest(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!file || busy) return;
    setBusy(true);
    setFeedback(undefined);
    try {
      if (file.size > 64 * 1024) throw new Error("Integration manifests must be at most 64 KiB.");
      await invoke("import_integration", { manifest: await file.text() });
      setFile(null);
      if (picker.current) picker.current.value = "";
      await refresh();
      setFeedback({ text: "Integration imported." });
    } catch (reason) {
      setFeedback({ text: String(reason), error: true });
    } finally {
      setBusy(false);
    }
  }

  async function apply(item: IntegrationManifest, action: "toggle" | "test" | "remove") {
    if (busy) return;
    setBusy(true);
    setFeedback(undefined);
    try {
      switch (action) {
        case "toggle":
          await invoke("set_integration_enabled", { id: item.id, enabled: active?.id !== item.id });
          break;
        case "test":
          await invoke("check_integration", { id: item.id });
          break;
        case "remove":
          await invoke("remove_integration", { id: item.id });
          break;
      }
      if (action !== "test") await refresh();
      if (action === "test") setFeedback({ id: item.id, text: "Connection successful." });
      if (action === "remove") setFeedback({ text: `${item.name} removed.` });
    } catch (reason) {
      setFeedback({ id: item.id, text: String(reason), error: true });
    } finally {
      setBusy(false);
    }
  }

  const status = (message: NonNullable<typeof feedback>) =>
    <p className={message.error ? "error" : "muted"} role={message.error ? "alert" : "status"}>{message.text}</p>;

  return <>
    <header className="page-heading"><h1 tabIndex={-1}>Integrations</h1></header>
    <div className="integrations-content">
      <section className="integration-import" aria-labelledby="workspace-mode">
        <h2 id="workspace-mode">Workspace Auto-Approval</h2>
        <p>Manage workspace-wide Auto-Approval in the connected assistant. Individual approvals in Tanuki apply only to the selected action.</p>
      </section>
      <section className="integration-import" aria-labelledby="integration-import-title">
        <h2 id="integration-import-title">Import an integration</h2>
        <form className="integration-import-form" onSubmit={(event) => void importManifest(event)}>
          <input ref={picker} type="file" accept=".json,application/json" hidden disabled={busy}
            onChange={(event) => {
              setFile(event.currentTarget.files?.[0] ?? null);
              setFeedback(undefined);
            }} />
          <button type="button" className="integration-file-picker" disabled={busy}
            aria-label={file ? "Replace integration manifest" : "Choose integration manifest"}
            aria-describedby="integration-file-name" onClick={() => picker.current?.click()}>
            <span id="integration-file-name" className={file ? "integration-file-name" : "integration-file-name placeholder"}
              title={file?.name}>{file?.name ?? "Choose a JSON manifest"}</span>
            <span className="integration-file-action" aria-hidden="true">{file ? "Replace" : "Browse"}</span>
          </button>
          <button type="submit" className="primary" disabled={busy || !file}>Import</button>
        </form>
        {feedback && !feedback.id && status(feedback)}
      </section>
      <section aria-labelledby="installed-integrations-title">
        <h2 id="installed-integrations-title">Installed integrations</h2>
        {installed.length === 0 ? <p className="empty">No integrations installed.</p> :
          <ul className="integration-list">
            {installed.map((item) => {
              const enabled = active?.id === item.id;
              return <li key={item.id} className="integration-item">
                <div className="integration-item-heading">
                  <span className="integration-icon"><UiIcon name="plug" /></span>
                  <div><h3>{item.name}</h3><p className="muted">{enabled ? "Active in Talk mode" : "Disabled"}</p></div>
                </div>
                <details className="integration-details">
                  <summary>Run command</summary>
                  <code>{[item.executable, ...item.args].join(" ")}</code>
                  <p className="muted">Enable or test integrations you trust.</p>
                </details>
                <div className="actions">
                  <button type="button" className={enabled ? undefined : "primary"} disabled={busy}
                    aria-label={`${enabled ? "Disable" : "Enable"} ${item.name}`}
                    onClick={() => void apply(item, "toggle")}>{enabled ? "Disable" : "Enable"}</button>
                  <button type="button" disabled={busy} aria-label={`Test connection for ${item.name}`}
                    onClick={() => void apply(item, "test")}>Test connection</button>
                  <button type="button" className="integration-remove" disabled={busy} aria-label={`Remove ${item.name}`}
                    onClick={() => void apply(item, "remove")}>Remove</button>
                </div>
                {feedback?.id === item.id && status(feedback)}
              </li>;
            })}
          </ul>}
      </section>
    </div>
  </>;
}

function Palette({ view, refresh }: { view: View; refresh: () => Promise<void> }) {
  const [input, setInput] = useState("");
  const [selection, setSelection] = useState(0);
  const [result, setResult] = useState<CommandResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState<"assistant" | "command" | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const history = useRef<string[]>([]);
  const historyIndex = useRef(0);
  const draft = useRef("");
  const [images, setImages] = useState<{ id: number; data: string }[]>([]);
  const nextImage = useRef(1);
  const readingClipboard = useRef(false);
  const pastedCaret = useRef<number | null>(null);

  useLayoutEffect(() => {
    if (pastedCaret.current === null) return;
    field.current?.setSelectionRange(pastedCaret.current, pastedCaret.current);
    pastedCaret.current = null;
  }, [input]);

  function talkingToAssistant(command: string) {
    if (!view.active_integration) return false;
    const name = /^\/([^\s]+)/.exec(command.trimStart())?.[1];
    return !view.catalog.some((entry) => entry.name === name)
      && !view.settings.commands.some((entry) => entry.name === name);
  }

  async function pasteImages(event: React.ClipboardEvent<HTMLTextAreaElement>) {
    if (!talkingToAssistant(input)) return;
    const files = Array.from(event.clipboardData.files).filter((file) => file.type.startsWith("image/"));
    if (!files.length) return;
    event.preventDefault();
    if (readingClipboard.current || busy) return;
    const editor = event.currentTarget;
    const activeImages = images.filter(({ id }) => editor.value.includes(`[Image #${id}]`));
    if (activeImages.length + files.length > 4 || files.some((file) =>
      file.size > 4 * 1024 * 1024 || !["image/png", "image/jpeg", "image/webp"].includes(file.type))) {
      setError("Paste up to four PNG, JPEG, or WebP images of up to 4 MiB each.");
      return;
    }
    readingClipboard.current = true;
    try {
      const attachments = await Promise.all(files.map((file) => new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result));
        reader.onerror = () => reject(new Error("Could not read the clipboard image."));
        reader.readAsDataURL(file);
      })));
      const added = attachments.map((data) => ({ id: nextImage.current++, data }));
      const markers = added.map(({ id }) => `[Image #${id}]`).join(" ");
      const { value, selectionStart, selectionEnd } = editor;
      const prefix = value.slice(0, selectionStart);
      const suffix = value.slice(selectionEnd);
      const before = prefix && !/\s$/.test(prefix) ? " " : "";
      const after = !suffix || !/^\s|^[.,;:!?)]/.test(suffix) ? " " : "";
      pastedCaret.current = prefix.length + before.length + markers.length + after.length;
      setInput(prefix + before + markers + after + suffix);
      setImages([...activeImages, ...added]);
      setError("");
    } catch (reason) { setError(String(reason)); }
    finally { readingClipboard.current = false; }
  }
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
  const matches = view.active_integration && !input.trimStart().startsWith("/") ? [] : docQuery ? docOptions.filter(({ flag }) => flag.toLowerCase().startsWith(docQuery[2].toLowerCase())).map(({ flag, description }) => ({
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
    if (busy || readingClipboard.current) return;
    const talking = talkingToAssistant(command);
    const attachments: typeof images = [];
    const sent = talking ? command.replace(/\[Image #(\d+)\]/g, (marker, index: string) => {
      const attachment = images.find(({ id }) => id === Number(index));
      if (!attachment) return marker;
      let position = attachments.findIndex(({ id }) => id === attachment.id);
      if (position < 0) position = attachments.push(attachment) - 1;
      return `[Image #${position + 1}]`;
    }) : command;
    setBusy(talking ? "assistant" : "command");
    if (talking) { setInput(""); setImages([]); }
    setError("");
    setResult(null);
    try {
      setResult(await invoke<CommandResult>("run_command", { input: sent, images: attachments.map(({ data }) => data) }));
      if (talking && command.trim()) {
        const recalled = command.replace(/\[Image #(\d+)\]/g, (marker, id: string) =>
          images.some((image) => image.id === Number(id)) ? "" : marker).trim();
        if (recalled) history.current.push(recalled);
        if (history.current.length > 50) history.current.shift();
        historyIndex.current = history.current.length;
        draft.current = "";
      }
    } catch (reason) {
      if (talking) {
        setInput((draft) => draft || command);
        setImages((current) => current.length ? current : images);
      }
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
    if (input.trim()) void execute(view.active_integration || input.trimStart().startsWith("/") ? input : "/" + input.trimStart());
  }

  function navigate(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      event.currentTarget.form?.requestSubmit();
      return;
    }
    if (matches.length === 0) {
      if (!view.active_integration || !history.current.length
          || images.some(({ id }) => input.includes(`[Image #${id}]`)) || event.shiftKey
          || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
      if (input.includes("\n") && (event.key === "ArrowUp"
          ? input.lastIndexOf("\n", event.currentTarget.selectionStart - 1) >= 0
          : input.indexOf("\n", event.currentTarget.selectionEnd) >= 0)) return;
      event.preventDefault();
      if (event.key === "ArrowUp" && historyIndex.current === history.current.length) draft.current = input;
      historyIndex.current = Math.max(0, Math.min(history.current.length, historyIndex.current + (event.key === "ArrowUp" ? -1 : 1)));
      setInput(history.current[historyIndex.current] ?? draft.current);
      return;
    }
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
      <h1 tabIndex={-1}>{view.active_integration?.name ?? "Command palette"}</h1>
    </header>
    <form className="command-field" onSubmit={submit}>
      <span aria-hidden="true">›</span>
      <textarea
        id="command-input" rows={1} ref={field} spellCheck={false} value={input}
        autoComplete="off" aria-label={view.active_integration ? "Message or slash command" : "Slash command"} placeholder={view.active_integration ? "Talk to the Assistant or type /command" : "Type a command"}
        role="combobox" aria-autocomplete="list" aria-expanded={matches.length > 0}
        aria-controls="command-list" aria-activedescendant={active ? `command-${encodeURIComponent(active.name)}` : undefined}
        onChange={(event) => { setInput(event.target.value); setSelection(0); }}
        onKeyDown={navigate} onPaste={(event) => void pasteImages(event)}
      />
      <button type="submit" disabled={busy !== null || (!input && !active)} aria-label="Run command"><kbd>↵</kbd></button>
    </form>
    {view.integration_approvals.length > 0 && <p className="muted">
      Review individual requests in pet chat or Inbox. Manage workspace Auto-Approval in the connected assistant.
    </p>}
    {busy && <p role="status" className="muted">{busy === "assistant" ? "Submitting to the Assistant…" : "Running command…"}</p>}
    {error && <pre className="error" role="alert">{error}</pre>}
    {result && <section className="result" aria-live="polite" aria-label="Command result">
      <div className="result-heading"><strong>Result</strong>{result.text &&
        <button className="text-button" onClick={() => void copy()}>{result.copied ? "Copied" : "Copy"}</button>}</div>
      {result.assistant_reply && result.text.trim()
        ? <div className="assistant-result" tabIndex={0}><ReplyMarkdown text={result.text} /></div>
        : <pre className={result.submission_uncertain ? "error" : undefined} tabIndex={0}>{result.text || "Command finished with no output"}</pre>}
    </section>}
    {matches.length > 0 && <div className="command-list" id="command-list" ref={list} role="listbox" aria-label="Matching commands">
      {matches.map((entry) =>
        <button type="button" id={`command-${encodeURIComponent(entry.name)}`} role="option" aria-selected={active?.name === entry.name}
          key={entry.name} tabIndex={-1} onClick={() => select(entry)}>
          <span className="usage">{entry.usage}</span><span className="description">{entry.description}</span>
        </button>
      )}
    </div>}
    <footer className="hints"><span><kbd>↑</kbd> <kbd>↓</kbd> {view.active_integration ? "History or suggestions" : "Navigate"}</span><span><kbd>Tab</kbd> Complete</span><span><kbd>↵</kbd> Run</span></footer>
  </>;
}

const deliveryLabels: Record<ChatMessage["delivery"], string> = {
  queued: "Queued in Tanuki", editing: "Paused for editing", sending: "Sending",
  sent: "Sent", remote_queued: "Queued by Assistant", unconfirmed: "Delivery unconfirmed",
  failed: "Not sent", cancelled: "Cancelled",
};

function Conversation({ view, refresh }: { view: View; refresh: () => Promise<void> }) {
  const [draft, setDraft] = useState<{ id: number; text: string }>();
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState("");
  const [error, setError] = useState("");
  const activeDraft = draft && view.conversation_messages.some((message) => message.id === draft.id && message.delivery === "editing") ? draft : undefined;
  const items = [
    ...view.conversation_messages.map((message) => ({ id: message.id, message })),
    ...view.integration_replies.map(([id, reply]) => ({ id, reply })),
  ].sort((left, right) => right.id - left.id);

  async function update(message: ChatMessage, action: string, text?: string) {
    setBusy(true);
    setError("");
    try {
      if (action !== "edit" || message.delivery !== "editing") {
        await invoke("edit_chat_message", { id: message.id, action, text });
      }
      setDraft(action === "edit" ? { id: message.id, text: message.text } : undefined);
      await refresh();
    } catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }

  async function read(id: number, copy?: string) {
    setFeedback("");
    setError("");
    try {
      if (copy !== undefined) {
        await invoke("copy_text", { text: copy });
        setFeedback("Reply copied.");
      }
      await invoke("mark_chat_reply_read", { id });
      await refresh();
    } catch (reason) { setError(String(reason)); }
  }

  return <>
    <header className="page-heading"><h1 tabIndex={-1}>Conversation</h1></header>
    {error && <p role="alert" className="error">{error}</p>}
    {feedback && <p role="status">{feedback}</p>}
    {items.length === 0 && <p className="empty">Send a message from the pet or Commands to start a conversation with your Assistant.</p>}
    <ul className="conversation-list">{items.map((item) => {
      if ("reply" in item) {
        const unread = !view.read_replies.includes(item.id);
        return <li key={item.id}>
          <details onToggle={(event) => { if (event.currentTarget.open && unread) void read(item.id); }}>
            <summary>Assistant reply {unread && <span className="unread">Unread</span>}</summary>
            <div className="assistant-result" tabIndex={0}><ReplyMarkdown text={item.reply} /></div>
            <button type="button" className="text-button" onClick={() => void read(item.id, item.reply)}>Copy reply</button>
          </details>
        </li>;
      }
      const { message } = item;
      const editing = activeDraft?.id === message.id;
      const changeable = message.delivery === "queued" || message.delivery === "editing";
      return <li key={item.id}>
        <strong>Message #{item.id} · {deliveryLabels[message.delivery]}</strong>
        {message.attachments > 0 && <p className="muted">{message.attachments} {message.attachments === 1 ? "attachment" : "attachments"}</p>}
        {editing ? <textarea rows={4} aria-label={`Edit message #${item.id}`} value={activeDraft.text}
          onChange={(event) => setDraft({ id: item.id, text: event.currentTarget.value })} /> : <pre className="assistant-result" tabIndex={0}>{message.text}</pre>}
        {message.detail && <p role="status">{message.detail}</p>}
        {changeable && <div className="actions">
          {editing ? <>
            <button type="button" disabled={busy} onClick={() => void update(message, "save", activeDraft.text)}>Save and queue</button>
            <button type="button" disabled={busy} onClick={() => void update(message, "resume")}>Discard edit</button>
          </> : <button type="button" disabled={busy || !!activeDraft} onClick={() => void update(message, "edit")}>Edit</button>}
          <button type="button" disabled={busy || (!!activeDraft && !editing)} onClick={() => void update(message, "cancel")}>Cancel message</button>
        </div>}
      </li>;
    })}</ul>
  </>;
}

function Inbox({ view, refresh, openAdvanced }: { view: View; refresh: () => Promise<void>; openAdvanced: () => void }) {
  const [error, setError] = useState("");
  const [resolving, setResolving] = useState(false);
  async function resolve(id: string, approve: boolean) {
    setResolving(true);
    setError("");
    try {
      await invoke("resolve_integration_approval", { id, approve });
      await refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setResolving(false);
    }
  }
  return <>
    <header className="page-heading row">
      <h1 tabIndex={-1}>Inbox</h1>
    </header>
    {error && <p className="error" role="alert">{error}</p>}
    {view.integration_approvals.length > 0 && <>
      <h2>Assistant approvals</h2>
      <ul className="notice-list">
        {view.integration_approvals.map((item) => <li key={item.id}><div>
          <strong>{item.summary}</strong>
          <p className="muted">Request <code>{item.id}</code></p>
          {item.warning && <p className="error">{item.warning}</p>}
          <details className="result"><summary>Request details</summary><pre>{item.details}</pre></details>
          <div className="actions">
            {item.requires_workspace_choice
              ? <p className="muted">Use the connected assistant app to choose how to move the workspace.</p>
              : <button type="button" className="primary" disabled={resolving} onClick={() => void resolve(item.id, true)}>Approve</button>}
            <button type="button" disabled={resolving} onClick={() => void resolve(item.id, false)}>Decline</button>
          </div>
        </div></li>)}
      </ul>
    </>}
    {view.inbox.length === 0 && view.integration_approvals.length === 0 && <div className="empty">
      <p>Completed timers, reminders, and activity from enabled agent hooks appear here.
        {view.active_integration && " Assistant approval requests also appear here."}
      </p>
      {!view.last_codex_event && <button type="button" className="text-button" onClick={openAdvanced}>Set up agent hooks</button>}
    </div>}
    <ul className="notice-list">
      {view.inbox.map((notice) => <li key={notice.id}>
        <div>
          <strong>{notice.title}</strong>
          {notice.detail && <p>{notice.detail}</p>}
          {notice.reply && <ReplyMarkdown text={notice.reply} />}
          <time>{formatDate(notice.at)}</time>
        </div>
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
      {!view.overlay_supported && <p className="empty">The desktop pet could not open on this session. The command palette is available here.</p>}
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
