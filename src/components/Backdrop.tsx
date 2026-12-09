import { useLayoutEffect, useRef } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";

export type BackgroundKind = "panorama" | "screenshot" | "plain" | "custom";
export const BACKGROUNDS: BackgroundKind[] = ["panorama", "screenshot", "plain", "custom"];

/** Older settings may name backgrounds that no longer exist. */
export function backgroundKind(k: string | undefined): BackgroundKind {
  return BACKGROUNDS.includes(k as BackgroundKind) ? (k as BackgroundKind) : "panorama";
}

/**
 * Minecraft's own title-screen panorama: the six faces from the version's
 * client jar on the inside of a cube, turning slowly as in the game.
 */
export function Panorama({ faces, still = false }: { faces: string[]; still?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const fit = () => {
      // vertical field of view of 85 degrees, as the game uses
      const p = el.clientHeight / 2 / Math.tan((42.5 * Math.PI) / 180);
      el.style.setProperty("--p", `${p}px`);
      el.style.setProperty("--s", `${p * 2}px`);
    };
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, [still]);
  if (still) return <img src={convertFileSrc(faces[0])} alt="" />;
  return (
    <div className="pano" ref={ref} aria-hidden>
      <div className="pano-cube">
        {faces.map((f, i) => (
          <div key={i} className={`pano-face f${i}`} style={{ backgroundImage: `url("${convertFileSrc(f)}")` }} />
        ))}
      </div>
    </div>
  );
}

export function Backdrop({
  kind,
  faces,
  shot,
  image,
}: {
  kind: BackgroundKind;
  faces: string[];
  shot?: string | null;
  image?: string | null;
}) {
  if (kind === "screenshot" && shot) return <img src={shot} alt="" />;
  if (kind === "custom" && image) return <img src={convertFileSrc(image)} alt="" />;
  if ((kind === "panorama" || kind === "screenshot") && faces.length === 6) return <Panorama faces={faces} />;
  return null;
}

/** Whether something is drawn behind the instance name, so it needs a wash. */
export function backdropShade(kind: BackgroundKind, faces: string[], shot: string | null, image: string | null | undefined) {
  if (kind === "plain") return false;
  if (kind === "custom") return !!image;
  if (kind === "screenshot" && shot) return true;
  return faces.length === 6;
}
