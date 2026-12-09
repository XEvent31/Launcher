import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { SkinViewer, WalkingAnimation } from "skinview3d";

export interface StageLook {
  skin: string | null;
  slim: boolean;
  cape: string | null;
}

/** A skin and cape on a 3D player model, walking in place. Drag to turn it. */
export function SkinStage({ look, label, width, height }: { look: StageLook | null; label: string; width: number; height: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const viewer = useRef<SkinViewer | null>(null);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const v = new SkinViewer({ canvas: canvas.current!, width, height, fov: 40, zoom: 0.86 });
    v.controls.enableZoom = false;
    v.controls.enablePan = false;
    v.animation = still ? null : new WalkingAnimation();
    v.autoRotate = false;
    // start a little turned, so a cape shows at the side from the first frame
    v.playerWrapper.rotation.y = 0.5;
    viewer.current = v;
    return () => {
      viewer.current = null;
      v.dispose();
    };
  }, [width, height]);

  useEffect(() => {
    const v = viewer.current;
    if (!v) return;
    // nothing known yet: fade the previous account's model out instead of showing it
    if (!look?.skin) return setReady(false);
    let alive = true;
    (async () => {
      await v.loadSkin(convertFileSrc(look.skin!), { model: look.slim ? "slim" : "default" });
      if (!alive) return;
      if (look.cape) await v.loadCape(convertFileSrc(look.cape));
      else v.resetCape();
      if (alive) setReady(true);
    })().catch(() => {});
    return () => {
      alive = false;
    };
  }, [look?.skin, look?.slim, look?.cape, width, height]);

  return <canvas ref={canvas} className={`skin-stage ${ready ? "ready" : ""}`} aria-label={label} />;
}
