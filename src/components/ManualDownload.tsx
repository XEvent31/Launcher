import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, ExternalLink, FileSearch } from "lucide-react";
import { useEffect, useState } from "react";
import { api, type ManualDownload } from "../lib/api";
import { useApp } from "../lib/app";
import { useT } from "../lib/i18n";
import { Dialog } from "./ui";

type File = ManualDownload["files"][number];

/**
 * Files whose authors allow downloads on CurseForge's site only. The user
 * opens each one there and downloads it; the launcher watches the downloads
 * folder and takes it once its size and hash match, as Prism Launcher does.
 */
export function ManualDownloads() {
  const { fail } = useApp();
  const t = useT();
  const [requests, setRequests] = useState<ManualDownload[]>([]);

  useEffect(() => {
    const sub = listen<ManualDownload>("manual-download", (e) => {
      const r = e.payload;
      setRequests((prev) =>
        r.done ? prev.filter((x) => x.id !== r.id)
          : prev.some((x) => x.id === r.id) ? prev.map((x) => (x.id === r.id ? r : x))
          : [...prev, r],
      );
    });
    return () => void sub.then((f) => f());
  }, []);

  const req = requests[0];
  if (!req) return null;

  const left = req.files.filter((f) => !f.found);
  const got = req.files.length - left.length;
  const needsMore = left.some((f) => f.required);

  const pick = async (f: File) => {
    const ext = f.fileName.includes(".") ? f.fileName.split(".").pop()! : "";
    const path = await open({ multiple: false, filters: ext ? [{ name: f.fileName, extensions: [ext] }] : undefined });
    if (typeof path === "string") api.manualPick(req.id, f.fileId, path).catch(fail);
  };
  const cancel = () => api.manualCancel(req.id).catch(fail);

  return (
    <Dialog
      title={t("manual.title")}
      onClose={cancel}
      sticky
      width={560}
      footer={
        <>
          <span className="hint manual-count num">{t("manual.count", { n: got, m: req.files.length })}</span>
          <button className="btn ghost" onClick={cancel}>{t("cancel")}</button>
          <button className="btn" disabled={needsMore} onClick={() => api.manualContinue(req.id).catch(fail)}>
            {t("manual.continue")}
          </button>
        </>
      }
    >
      <p className="hint" style={{ margin: 0 }}>{t("manual.body", { t: req.title })}</p>
      <div className="manual-list">
        {req.files.map((f) => (
          <div key={f.fileId} className={`manual-row ${f.found ? "got" : ""}`}>
            <span className="who">
              <b>{f.project}</b>
              <span>{f.fileName}</span>
            </span>
            {f.found ? (
              <span className="manual-got"><Check size={16} strokeWidth={1.5} />{t("manual.got")}</span>
            ) : (
              <span className="manual-acts">
                <button className="btn ghost icon sm" title={t("manual.pick")} aria-label={t("manual.pick")} onClick={() => pick(f)}>
                  <FileSearch size={16} strokeWidth={1.5} />
                </button>
                <button className="btn sm" disabled={!f.page} onClick={() => f.page && openUrl(f.page)}>
                  <ExternalLink size={14} strokeWidth={1.5} />
                  {t("manual.open")}
                </button>
              </span>
            )}
          </div>
        ))}
      </div>
      <div className="manual-foot">
        <span className="hint">{req.folder ? t("manual.watching", { f: req.folder }) : t("manual.noFolder")}</span>
        {left.filter((f) => f.page).length > 1 && (
          <button className="btn ghost sm" onClick={() => left.forEach((f) => f.page && openUrl(f.page))}>
            {t("manual.openAll")}
          </button>
        )}
      </div>
    </Dialog>
  );
}
