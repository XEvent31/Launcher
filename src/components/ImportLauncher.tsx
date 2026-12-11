import { FolderOpen } from "lucide-react";
import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type FoundInstance } from "../lib/api";
import { useApp } from "../lib/app";
import { useT } from "../lib/i18n";
import { LoaderIcon } from "./LoaderIcon";
import { Dialog, LOADER_LABELS } from "./ui";

const SOURCES: Record<FoundInstance["source"], string> = {
  prism: "Prism Launcher",
  curseforge: "CurseForge",
  modrinth: "Modrinth App",
  atlauncher: "ATLauncher",
  gdlauncher: "GDLauncher",
};

/** Instances of other launchers, picked and copied in. Their own files are only read. */
export function ImportLauncher({ onClose }: { onClose: () => void }) {
  const { fail, refreshInstances, go, select, toast } = useApp();
  const t = useT();
  const [found, setFound] = useState<FoundInstance[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [working, setWorking] = useState(false);

  useEffect(() => {
    api.scanLaunchers().then(setFound).catch((e) => { setFound([]); fail(e); });
  }, [fail]);

  const toggle = (dir: string) => setPicked((s) => {
    const n = new Set(s);
    if (!n.delete(dir)) n.add(dir);
    return n;
  });

  const browse = async () => {
    const path = await open({ directory: true, multiple: false });
    if (typeof path !== "string") return;
    const more = await api.scanImportFolder(path).catch(() => []);
    if (!more.length) return toast("error", t("importer.nothing"));
    setFound((cur) => {
      const have = new Set((cur ?? []).map((f) => f.gameDir));
      return [...more.filter((f) => !have.has(f.gameDir)), ...(cur ?? [])];
    });
    setPicked((s) => new Set([...s, ...more.map((f) => f.gameDir)]));
  };

  const run = async () => {
    const chosen = (found ?? []).filter((f) => picked.has(f.gameDir));
    setWorking(true);
    onClose();
    let last: string | null = null;
    for (const f of chosen) {
      try {
        last = (await api.importInstance(f)).id;
        toast("ok", t("importer.done", { name: f.name }));
      } catch (e) {
        fail(e);
      }
    }
    await refreshInstances();
    if (last) {
      select(last);
      go({ name: "home" });
    }
  };

  return (
    <Dialog
      title={t("importer.title")}
      onClose={onClose}
      width={620}
      footer={
        <>
          <button className="btn ghost" style={{ marginRight: "auto" }} onClick={browse}>
            <FolderOpen size={16} strokeWidth={1.5} />
            {t("importer.browse")}
          </button>
          <button className="btn ghost" onClick={onClose}>{t("cancel")}</button>
          <button className="btn primary" disabled={!picked.size || working} onClick={run}>
            {picked.size > 1 ? t("importer.runMany", { n: picked.size }) : t("importer.run")}
          </button>
        </>
      }
    >
      <span className="hint">{t("importer.hint")}</span>
      {found === null ? (
        <span className="hint">{t("importer.scanning")}</span>
      ) : found.length === 0 ? (
        <span className="hint">{t("importer.none")}</span>
      ) : (
        <div className="list import-list">
          {found.map((f) => (
            <label key={f.gameDir} className="list-row" style={{ cursor: "pointer" }}>
              <input type="checkbox" checked={picked.has(f.gameDir)} onChange={() => toggle(f.gameDir)} />
              <LoaderIcon loader={f.loader} size={24} />
              <div className="row-main">
                <span className="row-title">{f.name}</span>
                <span className="row-sub">
                  {f.mcVersion}
                  {f.loader !== "vanilla" ? ` · ${LOADER_LABELS[f.loader]}${f.loaderVersion ? ` ${f.loaderVersion}` : ""}` : ""}
                </span>
              </div>
              <span className="row-side secondary" style={{ fontSize: 12 }}>{SOURCES[f.source]}</span>
            </label>
          ))}
        </div>
      )}
    </Dialog>
  );
}
