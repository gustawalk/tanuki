import { useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ReplyMarkdown } from "./ReplyMarkdown";
import "./PetOverlay.css";

type PetView = {
  x: number; y: number; size: number; frame: number; frames: number;
  flipped: boolean; click_through: boolean; theme: string; talk: boolean;
  unread: number; status: string; bubble: string; assistant_reply: boolean;
  approval: { token: number; review: string; can_approve: boolean; has_next: boolean; pending: boolean };
};

const action = (name: string, args: Record<string, unknown> = {}) =>
  invoke("pet_action", { action: name, ...args });

function readImage(file: File) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = reject;
    reader.readAsDataURL(file);
  });
}

export default function PetOverlay() {
  const [view, setView] = useState<PetView>();
  const [sheet, setSheet] = useState<{ image: string; width: number; height: number }>();
  const [panel, setPanel] = useState<"composer" | "menu">();
  const [text, setText] = useState("");
  const [images, setImages] = useState<string[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const reply = useRef<HTMLDivElement>(null);
  const replyFocused = useRef(false);
  const history = useRef<string[]>([]);
  const historyIndex = useRef(0);
  const draft = useRef("");
  const dragging = useRef(false);
  const submitted = useRef("");
  const dragOrigin = useRef<{ x: number; y: number } | null>(null);
  const dismiss = useRef<number>(undefined);
  const [dimensions, setDimensions] = useState([window.innerWidth, window.innerHeight]);

  useEffect(() => {
    let closed = false;
    const listeners = Promise.all([
      listen<PetView>("pet-view", ({ payload }) => setView(payload)),
      listen<{ image: string; width: number; height: number }>("pet-sheet", ({ payload }) => setSheet(payload)),
      listen<boolean>("pet-command-finished", ({ payload }) => {
        if (payload) {
          if (submitted.current.trim()) {
            history.current = [...history.current.slice(-49), submitted.current];
            historyIndex.current = history.current.length;
            draft.current = "";
          }
          setText("");
          setImages([]);
        }
        setSubmitting(false);
      }),
    ]);
    void listeners.then(() => { if (!closed) return invoke("pet_ready"); }).catch(console.error);
    const size = () => setDimensions([window.innerWidth, window.innerHeight]);
    window.addEventListener("resize", size);
    return () => {
      closed = true;
      window.removeEventListener("resize", size);
      void listeners.then((stops) => stops.forEach((stop) => stop()));
    };
  }, []);

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = view?.theme ?? "forest";
    document.documentElement.classList.add("pet-overlay-document");
  }, [view?.theme]);

  useLayoutEffect(() => {
    if (!root.current) return;
    const elements = Array.from(root.current.querySelectorAll<HTMLElement>("[data-pet-hit]"));
    const publish = () => {
      const regions = elements.map((element) => {
        const { x, y, width, height } = element.getBoundingClientRect();
        return { x, y, width, height };
      }).filter((region) => region.width > 0 && region.height > 0);
      void invoke("pet_layout", { regions }).catch(console.error);
    };
    publish();
    const observer = new ResizeObserver(publish);
    elements.forEach((element) => observer.observe(element));
    return () => observer.disconnect();
  }, [view?.x, view?.y, view?.size, view?.bubble, panel, dimensions]);

  useEffect(() => {
    if (view?.click_through && panel) {
      setPanel(undefined);
      void action("blur").catch(console.error);
    }
  }, [view?.click_through, panel]);

  const selectableReply = Boolean(view?.bubble && view.assistant_reply && !view.click_through);
  useEffect(() => {
    if (!selectableReply && replyFocused.current) {
      replyFocused.current = false;
      void action("blur").catch(console.error);
    }
  }, [selectableReply]);

  function cancelDismiss() {
    window.clearTimeout(dismiss.current);
    dismiss.current = undefined;
  }

  function deferDismiss() {
    cancelDismiss();
    if (panel && !replyFocused.current && !text && !images.length && !submitting && !view?.approval.token) {
      dismiss.current = window.setTimeout(close, 300);
    }
  }

  function close() {
    cancelDismiss();
    setPanel(undefined);
    replyFocused.current = false;
    void action("blur").catch(console.error);
  }

  function openComposer() {
    cancelDismiss();
    setPanel("composer");
  }

  async function paste(event: ClipboardEvent) {
    if (!view?.talk) return;
    const files = [...event.clipboardData.files].filter((file) =>
      ["image/png", "image/jpeg", "image/webp"].includes(file.type));
    if (!files.length) return;
    event.preventDefault();
    if (files.length + images.length > 4 || files.some((file) => file.size > 4 * 1024 * 1024)) {
      setError("Attach up to four images of up to 4 MiB each.");
      return;
    }
    setImages([...images, ...await Promise.all(files.map(readImage))]);
    setError("");
  }

  async function submit(event?: FormEvent) {
    event?.preventDefault();
    if (submitting || (!text.trim() && !images.length)) return;
    setSubmitting(true);
    setError("");
    submitted.current = text;
    try {
      await action("submit", { text, images });
    } catch (error) {
      setError(String(error));
      setSubmitting(false);
    }
  }

  if (!view) return null;
  const [width, height] = dimensions;
  const panelWidth = Math.min(280, Math.max(100, width - 12));
  const center = view.x + view.size / 2;
  const panelLeft = Math.max(6, Math.min(center - panelWidth / 2, width - panelWidth - 6));
  const below = height - view.y - view.size >= (panel === "menu" ? 240 : 175);
  const panelPosition = below ? { top: view.y + view.size + 4 } : { bottom: height - view.y + 4 };
  const bubblePosition = view.y > 190 && !(panel && !below)
    ? { bottom: height - view.y + 6 }
    : { top: Math.min(height - 56, view.y + view.size + (panel && below ? 110 : 6)) };

  const frameWidth = sheet?.width ?? 1;
  const frameHeight = sheet?.height ?? 1;
  const scale = view.size / Math.max(frameWidth, frameHeight);
  const spriteWidth = frameWidth * scale;
  const spriteHeight = frameHeight * scale;

  return <div ref={root} className="windows-pet"
    onPointerEnter={cancelDismiss} onPointerLeave={deferDismiss}
    onKeyDown={(event) => { if (event.key === "Escape") close(); }}>
    {view.bubble && <div ref={reply} className={view.assistant_reply ? "pet-balloon pet-panel pet-reply" : "pet-balloon pet-panel"}
      data-pet-hit tabIndex={selectableReply ? 0 : undefined}
      style={{ left: panelLeft, width: panelWidth, ...bubblePosition }}
      onPointerDown={(event) => {
        if (!selectableReply || event.button !== 0) return;
        cancelDismiss();
        replyFocused.current = true;
        void action("focus").then(() => {
          if (replyFocused.current) reply.current?.focus({ preventScroll: true });
        }).catch(console.error);
      }}
      onClick={() => { if (view.approval.token) openComposer(); }}>
      {view.assistant_reply ? <ReplyMarkdown text={view.bubble} /> : view.bubble}
    </div>}
    <button type="button" aria-label="Tanuki pet" className="pet-sprite" data-pet-hit
      style={{
        left: view.x, top: view.y, width: view.size, height: view.size,
      }}
      onPointerEnter={(event) => { if (!event.buttons && !panel && !dragging.current) openComposer(); }}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        dragOrigin.current = { x: event.screenX, y: event.screenY };
        dragging.current = false;
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        const start = dragOrigin.current;
        if (!start || dragging.current || !event.buttons) return;
        if (Math.hypot(event.screenX - start.x, event.screenY - start.y) < 5) return;
        dragging.current = true;
        setPanel(undefined);
        void action("drag").catch(console.error);
      }}
      onPointerUp={() => {
        if (!dragOrigin.current) return;
        const wasDragging = dragging.current;
        dragging.current = false;
        dragOrigin.current = null;
        if (!wasDragging) {
          openComposer();
          void action("pet").catch(console.error);
        }
      }}
      onPointerCancel={() => { dragging.current = false; dragOrigin.current = null; }}
      onContextMenu={(event) => {
        event.preventDefault();
        if (panel === "menu") {
          close();
        } else {
          if (replyFocused.current) {
            replyFocused.current = false;
            void action("blur").catch(console.error);
          }
          setPanel("menu");
        }
      }}>
      {sheet && <span aria-hidden="true" className="pet-frame" style={{
        width: spriteWidth, height: spriteHeight,
        backgroundImage: `url("${sheet.image}")`,
        backgroundSize: `${spriteWidth * view.frames}px ${spriteHeight}px`,
        backgroundPositionX: `${-view.frame * spriteWidth}px`,
        transform: view.flipped ? "scaleX(-1)" : undefined,
      }} />}
    </button>
    {panel === "menu" && <div className="pet-panel pet-context" data-pet-hit
      style={{ left: panelLeft, width: panelWidth, ...panelPosition }}>
      {[
        ["settings", "Settings"],
        ...(view.talk ? [["conversation", view.unread ? `Conversation (${view.unread} unread)` : "Conversation"]] : []),
        ["flip", "Flip sprite"], ["grow", "Increase size (+0.1×)"],
        ["shrink", "Decrease size (−0.1×)"], ["hide", "Hide pet"], ["quit", "Quit Tanuki"],
      ].map(([name, label]) => <button type="button" key={name} onClick={() => {
        close();
        void action(name).catch(console.error);
      }}>{label}</button>)}
    </div>}
    {panel === "composer" && <form className="pet-panel pet-composer" data-pet-hit
      style={{ left: panelLeft, width: panelWidth, ...panelPosition }} onSubmit={(event) => void submit(event)}>
      <textarea ref={input} aria-label={view.talk ? "Message or slash command" : "Command"}
        placeholder={view.talk ? "Talk to the Assistant" : "Type a command"}
        rows={2} value={text} disabled={submitting}
        onPointerDown={() => {
          replyFocused.current = false;
          void action("focus").then(() => input.current?.focus()).catch(console.error);
        }}
        onChange={(event) => setText(event.target.value)}
        onPaste={(event) => void paste(event).catch((error) => setError(String(error)))}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault(); void submit(); return;
          }
          if (!["ArrowUp", "ArrowDown"].includes(event.key) || event.shiftKey || event.ctrlKey || images.length) return;
          const field = event.currentTarget;
          if (field.selectionStart !== field.selectionEnd) return;
          const atEnd = historyIndex.current === history.current.length;
          if (atEnd && text.includes("\n")) return;
          const next = historyIndex.current + (event.key === "ArrowUp" ? -1 : 1);
          if (next < 0 || next > history.current.length) return;
          event.preventDefault();
          if (atEnd) draft.current = text;
          historyIndex.current = next;
          setText(history.current[next] ?? draft.current);
        }} />
      {images.length > 0 && <div className="pet-attachments">{images.map((_, index) =>
        <button type="button" key={index} onClick={() => setImages(images.filter((_, i) => i !== index))}
          aria-label={`Remove image ${index + 1}`}>Image {index + 1} ×</button>)}</div>}
      {(error || view.status) && <small role="status">{error || view.status}</small>}
      {view.approval.token > 0 && <div className="pet-review">
        <pre>{view.approval.review}</pre>
        <div className="pet-review-actions">
          {view.approval.can_approve && <button type="button" className="primary" disabled={view.approval.pending}
            onClick={() => void action("approve", { token: view.approval.token }).catch(console.error)}>Approve</button>}
          <button type="button" disabled={view.approval.pending}
            onClick={() => void action("deny", { token: view.approval.token }).catch(console.error)}>Decline</button>
          {view.approval.has_next && <button type="button" className="pet-review-next"
            onClick={() => void action("next", { token: view.approval.token }).catch(console.error)}>Next</button>}
        </div>
      </div>}
    </form>}
  </div>;
}
