import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { SkinViewer, WalkingAnimation } from "skinview3d";

export interface StageLook {
  skin: string | null;
  slim: boolean;
  cape: string | null;
}

/** Turns the model to show its front or its back; a new `n` turns it again. */
export interface StageTurn {
  to: "front" | "back";
  n: number;
}

/** A skin and cape on a 3D player model, walking in place. Drag to turn it. */
export function SkinStage({ look, label, width, height, turn }: {
  look: StageLook | null;
  label: string;
  width: number;
  height: number;
  turn?: StageTurn;
}) {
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

  useEffect(() => {
    const v = viewer.current;
    if (!v || !turn) return;
    // face the camera wherever it was dragged to: the back for a cape, a little turned for the front
    const camera = v.controls.getAzimuthalAngle();
    const target = camera + (turn.to === "back" ? Math.PI + 0.35 : 0.5);
    const from = v.playerWrapper.rotation.y;
    const tau = Math.PI * 2;
    const delta = ((((target - from) % tau) + tau * 1.5) % tau) - Math.PI; // the short way round
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      v.playerWrapper.rotation.y = from + delta;
      return;
    }
    const start = performance.now();
    const ms = 520;
    let frame = 0;
    const step = (now: number) => {
      const t = Math.min(1, (now - start) / ms);
      const ease = 1 - Math.pow(1 - t, 3);
      v.playerWrapper.rotation.y = from + delta * ease;
      if (t < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [turn?.n]);

  return <canvas ref={canvas} className={`skin-stage ${ready ? "ready" : ""}`} aria-label={label} />;
}
