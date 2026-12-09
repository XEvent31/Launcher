import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { IdleAnimation, SkinViewer } from "skinview3d";
import { api, type Account } from "../lib/api";

/** The account's own skin and cape on a 3D player model. Drag to turn it. */
export function SkinStage({ account, width, height }: { account: Account; width: number; height: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    setReady(false);
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const viewer = new SkinViewer({ canvas: canvas.current!, width, height, fov: 40, zoom: 0.86 });
    viewer.controls.enableZoom = false;
    viewer.controls.enablePan = false;
    viewer.animation = still ? null : new IdleAnimation();
    viewer.autoRotate = !still;
    viewer.autoRotateSpeed = 0.5;
    // start a little turned, so a cape shows at the side from the first frame
    viewer.playerWrapper.rotation.y = 0.5;

    let alive = true;
    (async () => {
      const look = await api.accountLook(account.uuid);
      if (!alive || !look.skin) return;
      await viewer.loadSkin(convertFileSrc(look.skin), { model: look.slim ? "slim" : "default" });
      if (alive && look.cape) await viewer.loadCape(convertFileSrc(look.cape));
      if (alive) setReady(true);
    })().catch(() => {});

    return () => {
      alive = false;
      viewer.dispose();
    };
  }, [account.uuid, width, height]);

  return <canvas ref={canvas} className={`skin-stage ${ready ? "ready" : ""}`} aria-label={account.name} />;
}
