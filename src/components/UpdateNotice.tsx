import { Download, X } from "lucide-react";
import { useState } from "react";
import { relaunch } from "@tauri-apps/plugin-process";
import type { Update } from "@tauri-apps/plugin-updater";
import { useApp } from "../lib/app";
import { useT } from "../lib/i18n";

/** A newer Kerto is out: offered until installed or dismissed, never while a game runs. */
export function UpdateNotice({ update, onDismiss }: { update: Update; onDismiss: () => void }) {
  const { running, fail } = useApp();
  const t = useT();
  const [progress, setProgress] = useState<number | null>(null);
  const playing = running.size > 0;

  const install = async () => {
    let total = 0;
    let done = 0;
    setProgress(0);
    try {
      await update.downloadAndInstall((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? 0;
        else if (e.event === "Progress") {
          done += e.data.chunkLength;
          if (total) setProgress(Math.floor((done / total) * 100));
        }
      });
      // on Windows the installer closes Kerto and opens the new one itself
      await relaunch();
    } catch (e) {
      setProgress(null);
      fail(e);
    }
  };

  return (
    <div className="toast update">
      <Download size={16} strokeWidth={1.5} />
      <p>
        {progress === null ? t("update.ready", { v: update.version }) : t("update.downloading", { n: progress })}
      </p>
      {progress === null && (
        <>
          <button className="btn sm primary" disabled={playing} title={playing ? t("update.afterGame") : undefined} onClick={install}>
            {t("update.install")}
          </button>
          <button className="btn ghost icon sm" aria-label={t("close")} onClick={onDismiss}>
            <X size={14} strokeWidth={1.5} />
          </button>
        </>
      )}
    </div>
  );
}
