import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { Select } from "./Select";
import { Sprite, animations } from "./PetPreview";
import type { Animation, Sheet } from "./PetPreview";
import starterPrompt from "./pet-starter-prompt.txt?raw";

const states: Record<Animation, string> = {
  idle: "Idle", working: "Working", attention: "Attention",
  tired: "Yawn once", idle_tired: "Drowsy idle", sleep: "Sleep", "sleep-1": "Sleep variant 1", happy: "Happy", petting: "Petting", "play-1": "Play variant 1", "play-2": "Play variant 2",
};
const stateOptions = animations.map((value) => ({ value, label: states[value] }));
const archiveLimit = 64 * 1024 * 1024;
const sheetLimit = 16 * 1024 * 1024;
type Candidate = { id: string; name: string };
type DraftSheet = { file?: File; frames: number; frame_ms: number };
const sheetDefaults = { frames: 6, frame_ms: 180 };

function parsePhrases(value: string, category: string) {
  const lines = value.split("\n").map((line) => line.trim()).filter(Boolean);
  if (lines.length > 20 || lines.some((line) => Array.from(line).length > 120 || /[\x00-\x1f\x7f-\x9f]/.test(line))) {
    throw new Error(`Enter up to 20 ${category} phrases of at most 120 characters each.`);
  }
  return lines;
}

function slug(name: string) {
  const id = name.toLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, "")
    .replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  return (id && !/^[a-z]/.test(id) ? "pet-" + id : id).slice(0, 48).replace(/-+$/, "");
}

export function PetsPage({ installed, activeId, refresh }: {
  installed: string[];
  activeId: string;
  refresh: () => Promise<void>;
}) {
  const [section, setSection] = useState<"library" | "create">("library");
  const [selected, setSelected] = useState(activeId);
  const [state, setState] = useState<Animation>("idle");
  const [sheet, setSheet] = useState<Sheet | null>(null);
  const [candidate, setCandidate] = useState<Candidate | null>(null);
  const [name, setName] = useState("");
  const [thinkingPhrases, setThinkingPhrases] = useState("");
  const [completionPhrases, setCompletionPhrases] = useState("");
  const [chatPhrases, setChatPhrases] = useState({ waiting: "", error: "" });
  const [customId, setCustomId] = useState<string | null>(null);
  const [draft, setDraft] = useState<Partial<Record<Animation, DraftSheet>>>({});
  const [busy, setBusy] = useState(false);
  const [replaceTarget, setReplaceTarget] = useState("");
  const [removeId, setRemoveId] = useState<string | null>(null);
  const [feedback, setFeedback] = useState("");
  const [error, setError] = useState("");
  const importedPreview = useRef<Sheet | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const sheetInputs = useRef<Partial<Record<Animation, HTMLInputElement | null>>>({});
  const alive = useRef(true);
  const id = installed.includes(selected) ? selected : activeId;
  const packId = customId ?? slug(name);
  const duplicate = candidate !== null && installed.includes(candidate.id);
  const customPets = installed.filter((id) => id !== "tanuki");
  const target = duplicate ? candidate.id : replaceTarget;

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      void invoke("discard_pet_preview").catch(() => {});
    };
  }, []);

  useEffect(() => {
    const prepared = importedPreview.current;
    importedPreview.current = null;
    if (section !== "library") return;
    if (prepared && candidate && state === "idle" && prepared === sheet) return;
    let active = true;
    setSheet(null);
    invoke<Sheet>("pet_preview", { state, candidate: !!candidate, id }).then((image) => {
      if (active) setSheet(image);
    }).catch((reason) => { if (active) setError(String(reason)); });
    return () => { active = false; };
  }, [id, state, candidate, section]);

  function selectPet(next: string) {
    setSelected(next);
    setState("idle");
    setError("");
    setRemoveId(null);
    setFeedback("");
  }

  async function operation(work: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError("");
    setFeedback("");
    try { await work(); }
    catch (reason) { if (alive.current) setError(String(reason)); }
    finally { if (alive.current) setBusy(false); }
  }

  function showCandidate(value: Candidate) {
    setReplaceTarget("");
    setCandidate(value);
    setSheet(null);
    setState("idle");
    setRemoveId(null);
    setSection("library");
  }

  function load(file: File) {
    return operation(async () => {
      if (file.size > archiveLimit) throw new Error("Pet archives must be at most 64 MiB.");
      setFeedback("Reading " + file.name + "…");
      await new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
      if (!alive.current) return;
      const bytes = await file.arrayBuffer();
      if (!alive.current) return;
      setFeedback("Checking animation sheets…");
      const extension = file.name.split(".").pop()?.toLowerCase() ?? "";
      const pack = await invoke<Candidate>("preview_archive", bytes, { headers: { "x-tanuki-extension": extension } });
      if (!alive.current) return;
      setFeedback("Preparing preview…");
      const preview = await invoke<Sheet>("pet_preview", { state: "idle", candidate: true, id: pack.id });
      const image = new Image();
      image.src = "data:image/png;base64," + preview.png;
      await image.decode();
      if (!alive.current) return;
      showCandidate(pack);
      importedPreview.current = preview;
      setSheet(preview);
      setFeedback("Pack ready to preview.");
    });
  }

  function updateDraft(state: Animation, values: Partial<DraftSheet>) {
    setDraft((current) => ({ ...current, [state]: { ...sheetDefaults, ...current[state], ...values } }));
  }

  function create(event: FormEvent) {
    event.preventDefault();
    void operation(async () => {
      const files = animations.flatMap((state) => {
        const item = draft[state];
        return item?.file ? [{ state, file: item.file, frames: item.frames, frame_ms: item.frame_ms }] : [];
      });
      if (!draft.idle?.file) throw new Error("Attach an idle PNG.");
      if (files.some(({ file }) => file.size > sheetLimit)) throw new Error("Each PNG must be at most 16 MiB.");
      const thinking = parsePhrases(thinkingPhrases, "thinking");
      const completion = parsePhrases(completionPhrases, "completion");
      const metadata = new TextEncoder().encode(JSON.stringify({
        id: packId, name: name.trim(),
        phrases: {
          thinking, completion,
          waiting: parsePhrases(chatPhrases.waiting, "waiting"),
          error: parsePhrases(chatPhrases.error, "error"),
        },
        animations: files.map(({ state, file, frames, frame_ms }) => ({ state, frames, frame_ms, bytes: file.size })),
      }));
      const size = files.reduce((sum, { file }) => sum + file.size, 4 + metadata.length);
      if (size > archiveLimit) throw new Error("The combined upload must be at most 64 MiB.");
      const packet = new Uint8Array(size);
      new DataView(packet.buffer).setUint32(0, metadata.length, true);
      packet.set(metadata, 4);
      let offset = 4 + metadata.length;
      for (const { file } of files) {
        packet.set(new Uint8Array(await file.arrayBuffer()), offset);
        offset += file.size;
      }
      if (!alive.current) return;
      showCandidate(await invoke<Candidate>("create_pet_pack", packet.buffer));
    });
  }

  function animationFields(animation: Animation) {
    const item: DraftSheet = draft[animation] ?? sheetDefaults;
    return <fieldset className="pet-sheet" key={animation}>
      <legend>{states[animation]}{animation === "idle" && " (required)"}</legend>
      <div className="pet-file-field">
        <span>PNG sheet</span>
        <div className="pet-file-picker">
          <input type="file" accept=".png,image/png" hidden disabled={busy}
            ref={(input) => { sheetInputs.current[animation] = input; }}
            onChange={(event) => {
              const file = event.currentTarget.files?.[0];
              event.currentTarget.value = "";
              if (file) updateDraft(animation, { file });
            }} />
          <button type="button" disabled={busy}
            aria-label={`${item.file ? "Replace" : "Choose"} PNG for ${states[animation]}`}
            onClick={() => sheetInputs.current[animation]?.click()}>
            {item.file ? "Replace PNG…" : "Choose PNG…"}
          </button>
          <span className={item.file ? "pet-file-name has-file" : "pet-file-name"}
            title={item.file?.name} aria-live="polite">{item.file?.name ?? "No PNG selected"}</span>
        </div>
      </div>
      <div className="fields">
        <label>Frames<input type="number" min={1} max={64} required value={Number.isNaN(item.frames) ? "" : item.frames}
          onChange={(event) => updateDraft(animation, { frames: event.currentTarget.valueAsNumber })} /></label>
        <label>Time per frame (ms)<input type="number" min={16} max={5000} required
          value={Number.isNaN(item.frame_ms) ? "" : item.frame_ms}
          onChange={(event) => updateDraft(animation, { frame_ms: event.currentTarget.valueAsNumber })} /></label>
      </div>
      {item.file && animation !== "idle" && <button type="button" className="text-button" disabled={busy}
        onClick={() => updateDraft(animation, { file: undefined, ...sheetDefaults })}>Clear sheet</button>}
    </fieldset>;
  }

  return <div className="pets-page">
    <header className="page-heading"><h1 tabIndex={-1}>Pets</h1></header>
    <div className="settings-sections" role="group" aria-label="Pet sections">
      <button type="button" aria-pressed={section === "library"} disabled={busy} onClick={() => setSection("library")}>My pets</button>
      <button type="button" aria-pressed={section === "create"} disabled={busy} onClick={() => setSection("create")}>Create a pet</button>
    </div>
    <p role="status" className="muted">{busy && <progress aria-label="Pet operation in progress" style={{width: "4rem", marginRight: "0.6rem"}} />}{busy ? feedback || "Working…" : error ? "" : feedback}</p>
    {error && <p className="error" role="alert">{error}</p>}
    {section === "library" ? <section className="pet-card">
      <div className="row pet-card-heading">
        <h2>{candidate ? "Import preview" : "Installed pets"}</h2>
        <input ref={fileInput} type="file" accept=".pet,.zip" hidden aria-label="Pet archive"
          onChange={(event) => {
            const file = event.currentTarget.files?.[0];
            event.currentTarget.value = "";
            if (file) void load(file);
          }} />
        <button type="button" disabled={busy} onClick={() => fileInput.current?.click()}>Import pack…</button>
      </div>
      {!candidate && <Select label="Pet pack" value={id} options={installed.map((value) => ({
        value, label: value === "tanuki" ? "Tanuki (built in)" : value,
      }))} onChange={selectPet} />}
      <div className="pet-inspection">
        <div className="pet-stage"><Sprite sheet={sheet} extent={112} /></div>
        <div>
          <h3>{candidate?.name ?? sheet?.name ?? id}</h3>
          <p className="muted">{candidate ? candidate.id : id === activeId ? "On your desktop" : "Installed"}</p>
          <Select label="Preview animation" value={state} options={stateOptions} onChange={setState} />
          {sheet?.fallback && <p className="muted">{state === "idle_tired" ? "During drowsy idle, Tanuki holds the end of the yawn if this pack has one." : "This pack does not provide this animation."}</p>}
        </div>
      </div>
      {candidate?.id === "tanuki" && <p className="muted">The built-in Tanuki pack is protected.</p>}
      {candidate && candidate.id !== "tanuki" && (duplicate || customPets.length > 0) && <div className="pet-remove">
        {!duplicate && <Select label="Replace an installed pet" value={replaceTarget} placeholder="Choose a custom pet"
          options={customPets.map((value) => ({ value, label: value }))}
          onChange={setReplaceTarget} />}
        {target && <p className="muted">This overwrites {target} with the previewed pack.</p>}
        <button type="button" disabled={busy || !sheet || !target} onClick={() => void operation(async () => {
          await invoke("replace_pet", { id: candidate.id, target });
          setSelected(target);
          setState("idle");
          setCandidate(null);
          await refresh();
          setFeedback("Pet pack replaced.");
        })}>Replace pet</button>
      </div>}
      <div className="actions">
        {candidate ? <>
          {!duplicate && <button type="button" className="primary" disabled={busy || !sheet} onClick={() => void operation(async () => {
            await invoke("install_pet", { id: candidate.id });
            setSelected(candidate.id);
            setState("idle");
            setCandidate(null);
            await refresh();
            setFeedback(candidate.name + " installed.");
          })}>Install pack</button>}
          <button type="button" disabled={busy} onClick={() => void operation(async () => {
            await invoke("discard_pet_preview");
            setCandidate(null);
            setState("idle");
          })}>Cancel preview</button>
        </> : <>
          <button type="button" className="primary" disabled={busy || id === activeId || !sheet} onClick={() => void operation(async () => {
            await invoke("activate_pet", { id });
            await refresh();
            setFeedback((sheet?.name ?? id) + " is now on your desktop.");
          })}>{id === activeId ? "Active pet" : "Use this pet"}</button>
          {id !== "tanuki" && removeId !== id && <button type="button" disabled={busy}
            onClick={() => setRemoveId(id)}>Delete pet…</button>}
        </>}
      </div>
      {removeId === id && !candidate && id !== "tanuki" && <div className="pet-remove">
        <p>Delete {id} from your installed pets?{id === activeId && " Built-in Tanuki will take its place on your desktop."}</p>
        <div className="actions">
          <button type="button" disabled={busy} onClick={() => void operation(async () => {
            try {
              await invoke("remove_pet", { id });
            } finally {
              await refresh();
            }
            selectPet(id === activeId ? "tanuki" : activeId);
            setFeedback("Pet deleted.");
          })}>Delete pet</button>
          <button type="button" disabled={busy} onClick={() => setRemoveId(null)}>Keep pet</button>
        </div>
      </div>}
    </section> : <>
      <section className="pet-card">
        <div className="row pet-card-heading">
          <h2>Starter prompt</h2>
          <button type="button" disabled={busy} onClick={() => void operation(async () => {
            await invoke("copy_text", { text: starterPrompt });
            setFeedback("Starter prompt copied.");
          })}>Copy prompt</button>
        </div>
        <p className="muted">Use this prompt to request matching sprite sheets or a complete Tanuki pack.</p>
        <details><summary>Read the full prompt</summary><pre className="pet-prompt" tabIndex={0}>{starterPrompt}</pre></details>
      </section>
      <form className="pet-card" onSubmit={create}>
        <h2>Build a pack from PNG sheets</h2>
        <p className="muted">Upload a single horizontal strip per animation. The preview checks the files before installation.</p>
        <div className="fields">
          <label>Pet name<input required maxLength={80} value={name} onChange={(event) => setName(event.target.value)} placeholder="River Tanuki" /></label>
          <label>Pack ID<input required maxLength={48} pattern="[a-z][a-z0-9\-]*" value={packId}
            onChange={(event) => setCustomId(event.target.value)} placeholder="river-tanuki" /></label>
        </div>
        <label>Talk mode thinking phrases
          <textarea rows={3} value={thinkingPhrases} placeholder={"Thinking…\nLet me look at that."}
            onChange={(event) => setThinkingPhrases(event.currentTarget.value)} />
        </label>
        <p className="muted">One phrase per line. Leave blank to use “Thinking…”.</p>
        <label>Agent completion phrases
          <textarea rows={3} value={completionPhrases} onChange={(event) => setCompletionPhrases(event.currentTarget.value)} />
        </label>
        <p className="muted">One phrase per line. Use {"{agent}"} for the agent’s name.</p>
        {(["waiting", "error"] as const).map((category) => {
          const lines = chatPhrases[category].split("\n").map((line) => line.trim()).filter(Boolean);
          return <div key={category}>
            <label>{category[0].toUpperCase() + category.slice(1)} phrases
              <textarea rows={2} value={chatPhrases[category]}
                onChange={(event) => setChatPhrases({ ...chatPhrases, [category]: event.currentTarget.value })} />
            </label>
            {lines.length > 0 && <div className="pet-phrase-preview" aria-label={`${category} phrase previews`}>
              {lines.map((line, index) => <p key={index}>{line}</p>)}
            </div>}
          </div>;
        })}
        <p className="muted">One phrase per line. Empty fields use the existing behavior.</p>
        {animationFields("idle")}
        <details className="pet-optional"><summary>Optional animations</summary>
          {animations.slice(1).map(animationFields)}
        </details>
        <div className="actions"><button className="primary" type="submit" disabled={busy}>Preview new pack</button></div>
      </form>
    </>}
  </div>;
}
