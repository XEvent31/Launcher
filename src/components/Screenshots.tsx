import { ChevronLeft, ChevronRight, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { useT } from "../lib/i18n";

/**
 * The instance's screenshots on its home screen, above its name: one card that
 * shows them in turn, sliding the next one in. The arrows change it by hand and
 * a click opens it over the whole window. With the screenshot backdrop the
 * picture behind changes with it.
 */
export function ShotCard({ shots, index, dir, step }: {
  shots: string[];
  index: number;
  dir: 1 | -1;
  step: (d: 1 | -1) => void;
}) {
  const t = useT();
  const [view, setView] = useState<number | null>(null);
  const shown = shots[index];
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
      {view !== null && <ShotViewer shots={shots} start={view} onClose={() => setView(null)} />}
    </div>
  );
}

/** One screenshot over the whole window, with arrows and the keyboard to go through them. */
function ShotViewer({ shots, start, onClose }: { shots: string[]; start: number; onClose: () => void }) {
  const t = useT();
  const [i, setI] = useState(start);
  const step = useCallback((d: number) => setI((x) => (x + d + shots.length) % shots.length), [shots.length]);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowLeft") step(-1);
      else if (e.key === "ArrowRight") step(1);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onClose, step]);

  // on the body, so nothing on the stage holds it in
  return createPortal(
    <div className="viewer" onClick={onClose} role="dialog" aria-modal>
      <img key={shots[i]} src={shots[i]} alt="" onClick={(e) => e.stopPropagation()} />
      {shots.length > 1 && (
        <>
          <button className="slide-nav prev" aria-label={t("shots.prev")} onClick={(e) => { e.stopPropagation(); step(-1); }}>
            <ChevronLeft size={22} strokeWidth={1.5} />
          </button>
          <button className="slide-nav next" aria-label={t("shots.next")} onClick={(e) => { e.stopPropagation(); step(1); }}>
            <ChevronRight size={22} strokeWidth={1.5} />
          </button>
        </>
      )}
      <span className="viewer-count mono">{i + 1} / {shots.length}</span>
      <button className="btn ghost icon viewer-close" aria-label={t("close")} onClick={onClose}>
        <X size={18} strokeWidth={1.5} />
      </button>
    </div>,
    document.body,
  );
}
