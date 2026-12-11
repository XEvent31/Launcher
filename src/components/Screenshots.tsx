import { Check, ChevronLeft, ChevronRight, Copy, FolderOpen, Trash2, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { convertFileSrc } from "@tauri-apps/api/core";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type Instance } from "../lib/api";
import { useApp } from "../lib/app";
import { useT } from "../lib/i18n";

/**
 * The instance's screenshots on its home screen, above its name: one card that
 * shows them in turn, sliding the next one in. The arrows change it by hand and
 * a click opens it over the whole window. With the screenshot backdrop the
 * picture behind changes with it. `shots` are file paths.
 */
export function ShotCard({ inst, shots, index, dir, step }: {
  inst: Instance;
  shots: string[];
  index: number;
  dir: 1 | -1;
  step: (d: 1 | -1) => void;
}) {
  const t = useT();
  const [view, setView] = useState<number | null>(null);
  const shown = shots[index] ? convertFileSrc(shots[index]) : "";
  // the picture shown before, kept under the new one while it slides in;
  // worked out while rendering, so there is no frame without it
  const [pair, setPair] = useState<{ shown: string; under: string | null }>({ shown, under: null });
  if (pair.shown !== shown) setPair({ shown, under: pair.shown });
  const under = pair.shown === shown ? pair.under : pair.shown;
  if (!shots.length) return null;
  const many = shots.length > 1;
  return (
    <div className="shot-card">
      <button className="shot-card-pics" onClick={() => setView(index)} aria-label={t("shots.open", { n: index + 1 })}>
        {under && under !== shown && <img key={`u-${under}`} src={under} alt="" />}
        <img key={shown} className={`in ${dir > 0 ? "fwd" : "back"}`} src={shown} alt="" decoding="async" />
      </button>
      {many && (
        <>
          <button className="shot-card-nav prev" aria-label={t("shots.prev")} title={t("shots.prev")} onClick={() => step(-1)}>
            <ChevronLeft size={18} strokeWidth={1.5} />
          </button>
          <button className="shot-card-nav next" aria-label={t("shots.next")} title={t("shots.next")} onClick={() => step(1)}>
            <ChevronRight size={18} strokeWidth={1.5} />
          </button>
          <span className="shot-card-count mono">{index + 1} / {shots.length}</span>
        </>
      )}
      <ShotActions key={`a-${shots[index]}`} inst={inst} path={shots[index]} className="shot-card-actions" compact />
      {view !== null && <ShotViewer inst={inst} shots={shots} start={view} onClose={() => setView(null)} />}
    </div>
  );
}

/**
 * One screenshot over the whole window, with arrows and the keyboard to go
 * through them, and buttons to copy it, show it in its folder or delete it.
 */
function ShotViewer({ inst, shots, start, onClose }: { inst: Instance; shots: string[]; start: number; onClose: () => void }) {
  const t = useT();
  // the list as it was when opened, less what was deleted here
  const [list, setList] = useState(shots);
  const [i, setI] = useState(start);
  const path = list[Math.min(i, list.length - 1)];
  const step = useCallback((d: number) => setI((x) => (x + d + list.length) % list.length), [list.length]);

  useEffect(() => {
    if (!list.length) onClose();
  }, [list.length, onClose]);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowLeft") step(-1);
      else if (e.key === "ArrowRight") step(1);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onClose, step]);

  const deleted = () => {
    const at = list.indexOf(path);
    setList((l) => l.filter((p) => p !== path));
    setI(Math.max(0, Math.min(at, list.length - 2)));
  };

  if (!path) return null;
  const stop = (e: React.MouseEvent) => e.stopPropagation();
  // on the body, so nothing on the stage holds it in
  return createPortal(
    <div className="viewer" onClick={onClose} role="dialog" aria-modal>
      {/* the buttons sit on the picture and show while the pointer is on it */}
      <div className="viewer-pic" onClick={stop}>
        <img key={`p-${path}`} src={convertFileSrc(path)} alt="" />
        <ShotActions key={`a-${path}`} inst={inst} path={path} className="viewer-bar" onDeleted={deleted} />
      </div>
      {list.length > 1 && (
        <>
          <button className="slide-nav prev" aria-label={t("shots.prev")} onClick={(e) => { stop(e); step(-1); }}>
            <ChevronLeft size={22} strokeWidth={1.5} />
          </button>
          <button className="slide-nav next" aria-label={t("shots.next")} onClick={(e) => { stop(e); step(1); }}>
            <ChevronRight size={22} strokeWidth={1.5} />
          </button>
        </>
      )}
      <span className="viewer-count mono">{list.indexOf(path) + 1} / {list.length}</span>
      <button className="btn ghost icon viewer-close" aria-label={t("close")} onClick={onClose}>
        <X size={18} strokeWidth={1.5} />
      </button>
    </div>,
    document.body,
  );
}

/**
 * Copy, show in folder and delete for one screenshot. Delete asks once more
 * before it goes; `compact` shows icons alone, for the small card.
 */
function ShotActions({ inst, path, className, compact, onDeleted }: {
  inst: Instance;
  path: string;
  className: string;
  compact?: boolean;
  onDeleted?: () => void;
}) {
  const t = useT();
  const { fail, bumpContent } = useApp();
  const [copied, setCopied] = useState(false);
  const [armed, setArmed] = useState(false);
  const size = compact ? 15 : 14;
  const label = (k: Parameters<typeof t>[0]) => (compact ? null : t(k));

  const copy = async () => {
    try {
      await api.copyScreenshot(inst.id, path);
      setCopied(true);
    } catch (e) {
      fail(e);
    }
  };
  const remove = async () => {
    if (!armed) return setArmed(true);
    try {
      await api.deleteScreenshot(inst.id, path);
      onDeleted?.();
      // the home screen loads its screenshots again
      bumpContent();
    } catch (e) {
      fail(e);
    }
  };

  return (
    <div className={className} onMouseLeave={() => setArmed(false)}>
      <button className={`btn sm ${compact ? "icon" : ""}`} onClick={copy}
        aria-label={copied ? t("shots.copied") : t("shots.copy")} title={copied ? t("shots.copied") : t("shots.copy")}>
        {copied ? <Check size={size} strokeWidth={1.5} /> : <Copy size={size} strokeWidth={1.5} />}
        {label(copied ? "shots.copied" : "shots.copy")}
      </button>
      <button className={`btn sm ${compact ? "icon" : ""}`} onClick={() => revealItemInDir(path).catch(fail)}
        aria-label={t("shots.reveal")} title={t("shots.reveal")}>
        <FolderOpen size={size} strokeWidth={1.5} />
        {label("shots.reveal")}
      </button>
      <button className={`btn sm danger ${armed ? "armed" : ""} ${compact && !armed ? "icon" : ""}`} onClick={remove}
        onBlur={() => setArmed(false)} aria-label={armed ? t("shots.deleteSure") : t("shots.delete")} title={t("shots.delete")}>
        <Trash2 size={size} strokeWidth={1.5} />
        {armed ? t("shots.deleteSure") : label("shots.delete")}
      </button>
    </div>
  );
}
