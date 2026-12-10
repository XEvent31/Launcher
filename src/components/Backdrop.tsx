import { useEffect, useLayoutEffect, useRef, useState } from "react";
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
  // Every cube turns on one clock, so a new one starts at the angle the old one
  // was at. Set once: changing it later would make the turning cube jump.
  const [delay] = useState(() => `-${(performance.now() / 1000) % PANO_TURN}s`);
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
      <div className="pano-cube" style={{ animationDelay: delay }}>
        {faces.map((f, i) => (
          <div key={i} className={`pano-face f${i}`} style={{ backgroundImage: `url("${convertFileSrc(f)}")` }} />
        ))}
      </div>
    </div>
  );
}

/** Seconds the panorama takes to turn once; keep in step with .pano-cube in styles.css. */
const PANO_TURN = 360;

type BackdropProps = { kind: BackgroundKind; faces: string[]; shot?: string | null; image?: string | null };

/** The pictures a backdrop draws, ready to load. */
function pictures({ kind, faces, shot, image }: BackdropProps): string[] {
  if (kind === "screenshot" && shot) return [shot];
  if (kind === "custom" && image) return [convertFileSrc(image)];
  if ((kind === "panorama" || kind === "screenshot") && faces.length === 6) return faces.map((f) => convertFileSrc(f));
  return [];
}

/**
 * The backdrop, changing without a gap: the one shown stays until every
 * picture of the next is loaded and decoded, then the next fades in over it.
 * A change to the same pictures (two instances of one version) changes nothing.
 */
export function FadingBackdrop(props: BackdropProps) {
  const sig = pictures(props).join("|") || `none:${props.kind}`;
  const [layers, setLayers] = useState<{ sig: string; props: BackdropProps; fresh: boolean }[]>(() => [{ sig, props, fresh: false }]);
  const latest = useRef(props);
  latest.current = props;

  useEffect(() => {
    if (layers[layers.length - 1]?.sig === sig) return;
    let alive = true;
    const next = latest.current;
    Promise.all(
      pictures(next).map((src) => {
        const img = new Image();
        img.src = src;
        return img.decode().catch(() => undefined);
      }),
    ).then(() => {
      if (!alive) return;
      setLayers((prev) => [...prev.slice(-1), { sig, props: next, fresh: true }]);
    });
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sig]);

  // once the new layer has faded in, the ones under it go
  useEffect(() => {
    if (layers.length < 2) return;
    const h = setTimeout(() => setLayers((prev) => prev.slice(-1)), FADE_MS + 100);
    return () => clearTimeout(h);
  }, [layers]);

  return (
    <>
      {layers.map((l) => (
        <div key={l.sig} className={`backdrop-layer ${l.fresh ? "fresh" : ""}`}>
          <Backdrop {...l.props} />
        </div>
      ))}
    </>
  );
}

/** How long a new backdrop takes to fade in; keep in step with .backdrop-layer.fresh in styles.css. */
const FADE_MS = 500;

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
  // a screenshot drifts slowly closer while it is shown
  if (kind === "screenshot" && shot) return <img className="shot" src={shot} alt="" />;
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
