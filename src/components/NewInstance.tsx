import { FileUp, MonitorDown } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type Instance, type Loader, type LoaderVersion, type McVersion } from "../lib/api";
import { useApp } from "../lib/app";
import { useT } from "../lib/i18n";
import { importPack, PACK_EXTENSIONS } from "../lib/packs";
import { ImportLauncher } from "./ImportLauncher";
import { LoaderIcon } from "./LoaderIcon";
import { Dialog, LOADER_LABELS, Switch } from "./ui";

let versionCache: McVersion[] | null = null;
const LOADERS: Loader[] = ["vanilla", "fabric", "quilt", "forge", "neoforge"];

/** Creates an instance, or with `edit` changes an existing one's version and loader. */
export function NewInstance({ onClose, edit }: { onClose: () => void; edit?: Instance }) {
  const { fail, refreshInstances, go, settings, select, toast } = useApp();
  const t = useT();
  const [versions, setVersions] = useState<McVersion[]>(versionCache ?? []);
  const [snapshots, setSnapshots] = useState(settings.showSnapshots);
  const [old, setOld] = useState(false);
  const [fromLauncher, setFromLauncher] = useState(false);
  const [mc, setMc] = useState(edit?.mcVersion ?? "");
  const [loader, setLoader] = useState<Loader>(edit?.loader ?? "fabric");
  const [loaderVersions, setLoaderVersions] = useState<LoaderVersion[] | null>(null);
  const [loaderVersion, setLoaderVersion] = useState("");
  const [name, setName] = useState("");
  const [creating, setCreating] = useState(false);

  useEffect(() => {
    if (versionCache) return;
    api.mcVersions().then((v) => { versionCache = v; setVersions(v); }).catch(fail);
  }, [fail]);

  const shown = useMemo(
    () => versions.filter((v) =>
      v.kind === "release" || (snapshots && v.kind === "snapshot") || (old && v.kind.startsWith("old_")) || v.id === edit?.mcVersion),
    [versions, snapshots, old, edit?.mcVersion],
  );
  useEffect(() => {
    if (!mc && shown.length) setMc(shown[0].id);
  }, [shown, mc]);

  useEffect(() => {
    if (!mc || loader === "vanilla") return setLoaderVersions([]);
    setLoaderVersions(null);
    let alive = true;
    api.loaderVersions(loader, mc)
      .then((l) => {
        if (!alive) return;
        setLoaderVersions(l);
        const keep = edit && edit.mcVersion === mc && edit.loader === loader && l.some((x) => x.version === edit.loaderVersion);
        setLoaderVersion(keep ? edit!.loaderVersion! : (l.find((x) => x.stable) ?? l[0])?.version ?? "");
      })
      .catch((e) => { if (alive) { setLoaderVersions([]); fail(e); } });
    return () => { alive = false; };
  }, [mc, loader, fail]);

  const placeholder = loader === "vanilla" ? mc : `${LOADER_LABELS[loader]} ${mc}`;
  const missingLoader = loader !== "vanilla" && loaderVersions !== null && loaderVersions.length === 0;
  const canCreate = !!mc && !creating && !missingLoader && (loader === "vanilla" || !!loaderVersion);

  const unchanged = !!edit && edit.mcVersion === mc && edit.loader === loader && (loader === "vanilla" || edit.loaderVersion === loaderVersion);

  const apply = async () => {
    if (!edit) return;
    setCreating(true);
    try {
      await api.changeVersion(edit.id, mc, loader, loader === "vanilla" ? null : loaderVersion);
      await refreshInstances();
      onClose();
    } catch (e) {
      fail(e);
      setCreating(false);
    }
  };

  const create = async () => {
    setCreating(true);
    try {
      const inst = await api.createInstance(name.trim() || placeholder, mc, loader, loader === "vanilla" ? null : loaderVersion);
      await refreshInstances();
      select(inst.id);
      onClose();
      go({ name: "home" });
    } catch (e) {
      fail(e);
      setCreating(false);
    }
  };

  const pickPack = async () => {
    const path = await open({ multiple: false, filters: [{ name: "Modpack", extensions: PACK_EXTENSIONS }] });
    if (typeof path !== "string") return;
    onClose();
    try {
      const inst = await importPack(path, toast, t);
      await refreshInstances();
      select(inst.id);
      go({ name: "home" });
    } catch (e) {
      fail(e);
    }
  };

  if (fromLauncher) return <ImportLauncher onClose={onClose} />;

  return (
    <Dialog
      title={edit ? t("edit.title") : t("new.title")}
      onClose={onClose}
      width={620}
      footer={
        edit ? (
          <>
            <button className="btn ghost" onClick={onClose}>{t("cancel")}</button>
            <button className="btn primary" disabled={!canCreate || unchanged} onClick={apply}>{t("edit.apply")}</button>
          </>
        ) : (
          <>
            <button className="btn ghost" onClick={pickPack}>
              <FileUp size={16} strokeWidth={1.5} />
              {t("new.import")}
            </button>
            <button className="btn ghost" onClick={() => setFromLauncher(true)}>
              <MonitorDown size={16} strokeWidth={1.5} />
              {t("new.fromLauncher")}
            </button>
            <span style={{ flex: 1 }} />
            <button className="btn ghost" onClick={onClose}>{t("cancel")}</button>
            <button className="btn primary" disabled={!canCreate} onClick={create}>{t("create")}</button>
          </>
        )
      }
    >
      <div className="field">
        <span className="field-label">{t("new.loader")}</span>
        <div className="loader-pick">
          {LOADERS.map((l) => (
            <button key={l} className={`loader-opt ${loader === l ? "on" : ""}`} onClick={() => setLoader(l)}>
              <LoaderIcon loader={l} size={32} />
              {LOADER_LABELS[l]}
            </button>
          ))}
        </div>
      </div>

      <div className="field">
        <div className="row" style={{ justifyContent: "space-between" }}>
          <span className="field-label">{t("new.version")}</span>
          <div className="row" style={{ gap: 16 }}>
            <label className="row hint" style={{ cursor: "pointer" }}>
              {t("new.old")}
              <Switch on={old} onChange={setOld} />
            </label>
            <label className="row hint" style={{ cursor: "pointer" }}>
              {t("new.snapshots")}
              <Switch on={snapshots} onChange={setSnapshots} />
            </label>
          </div>
        </div>
        <select className="select mono" value={mc} onChange={(e) => setMc(e.target.value)}>
          {shown.map((v) => (
            <option key={v.id} value={v.id}>{v.id}</option>
          ))}
        </select>
      </div>

      {loader !== "vanilla" && (
        <div className="field">
          <span className="field-label">{t("new.loaderVersion")}</span>
          {missingLoader ? (
            <span className="hint">{t("new.loaderNone", { loader: LOADER_LABELS[loader] })}</span>
          ) : (
            <select className="select mono" value={loaderVersion} disabled={!loaderVersions} onChange={(e) => setLoaderVersion(e.target.value)}>
              {(loaderVersions ?? []).map((v, i) => (
                <option key={v.version} value={v.version}>
                  {v.version}{i === 0 || (v.stable && v.version === loaderVersions?.find((x) => x.stable)?.version) ? `  ${t("new.latest")}` : ""}
                </option>
              ))}
            </select>
          )}
        </div>
      )}

      {edit ? (
        <span className="hint">{t("instance.versionHint")}</span>
      ) : (
      <div className="field">
        <span className="field-label">{t("new.name")}</span>
        <input className="input" value={name} placeholder={placeholder} onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && canCreate && create()} />
      </div>
      )}
    </Dialog>
  );
}
