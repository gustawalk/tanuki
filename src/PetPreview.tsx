import { useEffect, useState } from "react";

export const animations = ["idle", "working", "attention", "tired", "idle_tired", "sleep", "sleep-1", "happy", "petting", "play-1", "play-2"] as const;
export type Animation = typeof animations[number];
export type Sheet = { name: string; png: string; width: number; height: number; frames: number; frame_ms: number; fallback: boolean };

export function Sprite({ sheet, extent }: { sheet: Sheet | null; extent: number }) {
  const [frame, setFrame] = useState(0);
  useEffect(() => {
    setFrame(0);
    if (!sheet || sheet.frames <= 1) return;
    const timer = window.setInterval(() => setFrame((value) => (value + 1) % sheet.frames), sheet.frame_ms);
    return () => window.clearInterval(timer);
  }, [sheet]);
  if (!sheet) return <span className="sprite" style={{ width: extent, height: extent }} />;
  const scale = extent / Math.max(sheet.width, sheet.height);
  return (
    <span className="sprite" aria-hidden="true" style={{
      imageRendering: Math.max(sheet.width, sheet.height) <= 64 ? "pixelated" : "auto",
      width: sheet.width * scale, height: sheet.height * scale,
      backgroundImage: `url(data:image/png;base64,${sheet.png})`,
      backgroundSize: `${sheet.width * sheet.frames * scale}px ${sheet.height * scale}px`,
      backgroundPositionX: `${-(frame % sheet.frames) * sheet.width * scale}px`,
    }} />
  );
}
