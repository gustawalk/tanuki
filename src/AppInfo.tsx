import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import Markdown from "react-markdown";
import { UiIcon } from "./UiIcon";

export type AppUpdate = {
  current_version: string;
  tauri_version: string;
  appimage: boolean;
  status: "idle" | "checking" | "current" | "available" | "downloading" | "installing" | "download_opened" | "failed";
  version: string | null;
  notes: string | null;
  release_notes: string;
  progress: number | null;
  error: string | null;
  direct_deb: boolean;
};

function ReleaseNotes({ text }: { text: string }) {
  return <div className="app-release-notes">
    <Markdown skipHtml components={{
      a: ({ children }) => <span>{children}</span>,
      img: () => null,
    }}>{text}</Markdown>
  </div>;
}

export function AppInfo({ update, refresh }: { update: AppUpdate; refresh: () => Promise<void> }) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [notes, setNotes] = useState<"patch" | "release" | null>(null);
  const { status } = update;
  const available = status === "available" || status === "download_opened";
  const busy = pending || status === "checking" || status === "downloading" || status === "installing";
  const hasPatch = available || status === "downloading" || status === "installing";
  const activeNotes = notes === "patch" && !hasPatch ? null : notes;

  async function run(command: "check_app_update" | "download_app_update" | "open_app_releases") {
    setPending(true);
    setError("");
    try {
      await invoke(command);
      await refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setPending(false);
    }
  }

  const statusText = status === "checking" ? "Looking for a newer version…"
    : status === "downloading" ? "Downloading the update…"
    : status === "installing" ? "Verifying and installing the update…"
    : status === "download_opened" ? "Package downloads opened. Install the downloaded package with your package manager."
    : available ? "A new version is ready. Install it when you’re ready."
    : status === "current" ? "You’re up to date." : "";
  const updateAction = update.appimage || update.direct_deb ? "Install new version"
    : "Open package downloads";
  const primaryLabel = status === "checking" ? "Checking for updates…"
    : status === "downloading" ? "Downloading update…"
    : status === "installing" ? "Installing update…"
    : status === "available" ? updateAction
    : status === "download_opened" ? "Open downloads again"
    : "Check for updates";
  const primaryCommand = available ? "download_app_update" : "check_app_update";

  return <div className="settings-page">
    <header className="page-heading"><h1 tabIndex={-1}>App</h1></header>
    <div className="settings-content">
      <section className="app-about" aria-labelledby="app-about-title">
        <h2 id="app-about-title"><UiIcon name="info" size={19} /> About Tanuki</h2>
        <dl className="app-details">
          <div>
            <dt>App version</dt>
            <dd className="app-version">
              <span>{update.current_version}</span>
              {hasPatch && update.version && <>
                <UiIcon name="arrow" size={15} />
                <span className="app-next-version">{update.version}</span>
              </>}
            </dd>
          </div>
          <div><dt>Tauri Core</dt><dd>{update.tauri_version}</dd></div>
          <div><dt>Package</dt><dd>{update.appimage ? "AppImage" : "Linux package"}</dd></div>
        </dl>
        <div className="app-update-actions">
          <button type="button" className="primary app-check" disabled={busy}
            onClick={() => void run(primaryCommand)}>
            <UiIcon name={available ? "up" : "refresh"}
              className={status === "checking" ? "app-icon-spin" : undefined} />
            {primaryLabel}
          </button>
          {statusText && <p className="muted app-status" role="status">{statusText}</p>}
          {status === "downloading" && <div className="app-progress">
            <progress aria-label="Update download" max={100} value={update.progress ?? undefined} />
            {update.progress !== null && <span>{update.progress}%</span>}
          </div>}
          <div className="app-update-links">
            {(update.error || error) && <button type="button" className="text-button" disabled={pending}
              onClick={() => void run("open_app_releases")}>Open GitHub releases</button>}
            {hasPatch && <button type="button" className="text-button"
              aria-expanded={activeNotes === "patch"} aria-controls="app-notes"
              onClick={() => setNotes(activeNotes === "patch" ? null : "patch")}>
              {activeNotes === "patch" ? "Hide patch notes" : "View patch notes"}
            </button>}
            <button type="button" className="text-button"
              aria-expanded={activeNotes === "release"} aria-controls="app-notes"
              onClick={() => setNotes(activeNotes === "release" ? null : "release")}>
              {activeNotes === "release" ? "Hide release notes" : "View release notes"}
            </button>
          </div>
        </div>
        {(error || update.error) && <p className="error app-update-error" role="alert">{error || update.error}</p>}
        <section className="app-patch-notes" id="app-notes" hidden={!activeNotes}>
          <h3>{activeNotes === "patch" ? `What’s new in ${update.version}` : `Release notes · ${update.current_version}`}</h3>
          <ReleaseNotes text={(activeNotes === "patch" ? update.notes : update.release_notes) || "No release notes were included with this version."} />
          {activeNotes === "release" && <button type="button" className="text-button"
            disabled={pending} onClick={() => void run("open_app_releases")}>Browse releases on GitHub</button>}
        </section>
      </section>
    </div>
  </div>;
}
