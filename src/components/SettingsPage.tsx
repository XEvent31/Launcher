import { Camera, FolderOpen, ImagePlus } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { convertFileSrc } from "@tauri-apps/api/core";
import { BACKGROUNDS, Panorama, backgroundKind, type BackgroundKind } from "./Backdrop";
import { useEffect, useState } from "react";
import { openPath } from "@tauri-apps/plugin-opener";
import { getVersion } from "@tauri-apps/api/app";
import { api, type Settings } from "../lib/api";
import { useApp } from "../lib/app";
import { LANGS, useT, type Lang } from "../lib/i18n";
import { Segmented, Switch } from "./ui";

export function SettingsPage() {
  const { settings, saveSettings, toast, fail, instances, selected, checkUpdate } = useApp();
  const t = useT();
  const [draft, setDraft] = useState<Settings>(settings);
  const [dataDir, setDataDir] = useState("");
  useEffect(() => setDraft(settings), [settings]);
  useEffect(() => { api.dataDir().then(setDataDir); }, []);
  const [version, setVersion] = useState("");
  const [checking, setChecking] = useState(false);
  useEffect(() => { getVersion().then(setVersion); }, []);
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setDraft((d) => ({ ...d, [k]: v }));
  const dirty = JSON.stringify(draft) !== JSON.stringify(settings);

  const save = async () => {
    try {
      await saveSettings(draft);
      toast("ok", t("saved"));
    } catch (e) {
      fail(e);
    }
  };

  const sample = instances.find((i) => i.id === selected) ?? instances[0];
  const [sampleShot, setSampleShot] = useState<string | null>(null);
  useEffect(() => {
    if (!sample) return;
    api.screenshots(sample.id).then((s) => setSampleShot(s[0] ?? null)).catch(() => setSampleShot(null));
  }, [sample?.id]);
  const [sampleFaces, setSampleFaces] = useState<string[]>([]);
  useEffect(() => {
    api
      .panorama(sample?.mcVersion ?? null)
      .then((f) => (f.length || !sample ? f : api.panorama(null)))
      .then(setSampleFaces)
      .catch(() => setSampleFaces([]));
  }, [sample?.mcVersion]);
  const current = backgroundKind(settings.background);
  const pickBackground = async (kind: BackgroundKind) => {
    try {
      let image = settings.backgroundImage;
      if (kind === "custom" && (!image || settings.background === "custom")) {
        const path = await open({ multiple: false, filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "webp", "gif", "bmp"] }] });
        if (typeof path !== "string") return;
        image = await api.setBackgroundImage(path);
      }
      await saveSettings({ ...settings, background: kind, backgroundImage: image });
      setDraft((d) => ({ ...d, background: kind, backgroundImage: image }));
    } catch (e) {
      fail(e);
    }
  };

  return (
    <div className="page">
      <div className="page-head">
        <h1 className="page-title">{t("settings.title")}</h1>
        <span className="spacer" />
        <button className="btn primary" disabled={!dirty} onClick={save}>{t("save")}</button>
      </div>

      <h2 className="section-title">{t("settings.general")}</h2>
      <div className="form">
        <span className="field-label">{t("settings.language")}</span>
        <div className="control">
          <select className="select" style={{ width: 240 }} value={draft.language} aria-label={t("settings.language")}
            onChange={(e) => {
              const v = e.target.value as Lang;
              set("language", v);
              saveSettings({ ...draft, language: v }).catch(fail);
            }}>
            {LANGS.map(([code, label]) => <option key={code} value={code}>{label}</option>)}
          </select>
        </div>
        <span className="field-label">{t("settings.data")}</span>
        <div className="control">
          <div className="row">
            <input className="input mono" style={{ flex: 1 }} value={dataDir} readOnly />
            <button className="btn icon" aria-label={t("open.folder")} onClick={() => openPath(dataDir)}>
              <FolderOpen size={16} strokeWidth={1.5} />
            </button>
          </div>
        </div>
      </div>

      <h2 className="section-title">{t("settings.appearance")}</h2>
      <div className="form">
        <span className="field-label">{t("settings.background")}</span>
        <div className="control">
          <div className="bg-pick">
            {BACKGROUNDS.map((k) => (
              <button key={k} className={`bg-opt ${current === k ? "on" : ""}`} onClick={() => pickBackground(k)}>
                <span className="bg-thumb">
                  {k === "custom" && !settings.backgroundImage ? (
                    <span className="bg-empty"><ImagePlus size={20} strokeWidth={1.5} /></span>
                  ) : k === "custom" ? (
                    <img src={convertFileSrc(settings.backgroundImage!)} alt="" />
                  ) : k === "screenshot" ? (
                    sampleShot ? <img src={convertFileSrc(sampleShot)} alt="" /> : <span className="bg-empty"><Camera size={20} strokeWidth={1.5} /></span>
                  ) : k === "panorama" ? (
                    sampleFaces.length === 6 ? <Panorama faces={sampleFaces} still /> : <span className="bg-empty" />
                  ) : null}
                </span>
                <span className="bg-label">
                  {t(`bg.${k}` as Parameters<typeof t>[0])}
                  {k === "custom" && current === "custom" && <small>{t("settings.pickImage")}</small>}
                </span>
              </button>
            ))}
          </div>
          <span className="hint">{current === "screenshot" ? t("settings.screenshotHint") : t("settings.backgroundHint")}</span>
        </div>
            <span className="field-label">{t("settings.slide")}</span>
            <div className="control">
              <Segmented
                value={String(settings.slideSeconds)}
                onChange={(v) => {
                  const slideSeconds = Number(v);
                  saveSettings({ ...settings, slideSeconds }).then(() => setDraft((d) => ({ ...d, slideSeconds }))).catch(fail);
                }}
                options={["0", "5", "8", "15"].map((v) => ({ value: v, label: v === "0" ? t("settings.slideOff") : t("settings.slideSec", { n: v }) }))}
              />
              <span className="hint">{t("settings.slideHint")}</span>
            </div>
      </div>

      <h2 className="section-title">{t("settings.game")}</h2>
      <div className="form">
        <span className="field-label">{t("settings.memory")}</span>
        <div className="control">
          <div className="range">
            <input type="range" min={1024} max={16384} step={512} value={draft.memoryMb}
              onChange={(e) => set("memoryMb", Number(e.target.value))} />
            <input className="input mono" value={draft.memoryMb}
              onChange={(e) => set("memoryMb", Number(e.target.value.replace(/\D/g, "")) || 1024)} />
          </div>
        </div>
        <span className="field-label">{t("settings.resolution")}</span>
        <div className="control">
          <div className="row">
            <input className="input mono" style={{ width: 96 }} value={draft.width}
              onChange={(e) => set("width", Number(e.target.value.replace(/\D/g, "")) || 854)} />
            <span className="muted">×</span>
            <input className="input mono" style={{ width: 96 }} value={draft.height}
              onChange={(e) => set("height", Number(e.target.value.replace(/\D/g, "")) || 480)} />
          </div>
        </div>
        <span className="field-label">{t("settings.jvmArgs")}</span>
        <div className="control">
          <textarea className="input" rows={3} value={draft.jvmArgs} placeholder="-XX:+UseG1GC"
            onChange={(e) => set("jvmArgs", e.target.value)} />
        </div>
        <span className="field-label">{t("settings.logWindow")}</span>
        <div className="control">
          <Switch on={draft.logWindow} label={t("settings.logWindow")} onChange={(v) => set("logWindow", v)} />
          <span className="hint">{t("settings.logWindowHint")}</span>
        </div>
        <span className="field-label">{t("settings.optimize")}</span>
        <div className="control">
          <Switch on={draft.optimize} label={t("settings.optimize")} onChange={(v) => set("optimize", v)} />
          <span className="hint">{t("settings.optimizeHint")}</span>
        </div>
        <span className="field-label">{t("settings.minimize")}</span>
        <div className="control">
          <Switch on={draft.minimizeOnLaunch} label={t("settings.minimize")} onChange={(v) => set("minimizeOnLaunch", v)} />
          <span className="hint">{t("settings.minimizeHint")}</span>
        </div>
        <span className="field-label">{t("settings.fullscreen")}</span>
        <div className="control">
          <Switch on={draft.fullscreen} label={t("settings.fullscreen")} onChange={(v) => set("fullscreen", v)} />
          <span className="hint">{t("settings.fullscreenHint")}</span>
        </div>
        <span className="field-label">{t("settings.autoBackup")}</span>
        <div className="control">
          <Switch on={draft.autoBackup} label={t("settings.autoBackup")} onChange={(v) => set("autoBackup", v)} />
          <span className="hint">{t("settings.autoBackupHint")}</span>
        </div>
        <span className="field-label">{t("settings.discord")}</span>
        <div className="control">
          <Switch on={draft.discord} label={t("settings.discord")} onChange={(v) => set("discord", v)} />
          <span className="hint">{t("settings.discordHint")}</span>
        </div>
      </div>

      <h2 className="section-title">{t("settings.network")}</h2>
      <div className="form">
        <span className="field-label">{t("settings.concurrency")}</span>
        <div className="control">
          <div className="range">
            <input type="range" min={4} max={64} step={4} value={draft.concurrency}
              onChange={(e) => set("concurrency", Number(e.target.value))} />
            <input className="input mono" value={draft.concurrency}
              onChange={(e) => set("concurrency", Math.max(1, Number(e.target.value.replace(/\D/g, "")) || 1))} />
          </div>
        </div>
      </div>

      <h2 className="section-title">{t("settings.microsoft")}</h2>
      <div className="form">
        <span className="field-label">{t("settings.clientId")}</span>
        <div className="control">
          <input className="input mono" value={draft.msClientId} placeholder="00000000-0000-0000-0000-000000000000"
            onChange={(e) => set("msClientId", e.target.value.trim())} />
          <span className="hint">{t("settings.clientIdHint")}</span>
        </div>
      </div>

      <h2 className="section-title">{t("settings.curseforge")}</h2>
      <div className="form">
        <span className="field-label">{t("settings.cfKey")}</span>
        <div className="control">
          <input className="input mono" type="password" autoComplete="off" value={draft.curseforgeKey}
            onChange={(e) => set("curseforgeKey", e.target.value.trim())} />
          <span className="hint">{t("settings.cfKeyHint")}</span>
        </div>
      </div>

      <div className="row" style={{ marginTop: 48 }}>
        <span className="hint">{t("settings.about", { v: version })}</span>
        <button className="btn sm" disabled={checking} onClick={async () => {
          setChecking(true);
          await checkUpdate(true);
          setChecking(false);
        }}>
          {checking ? t("update.checking") : t("update.check")}
        </button>
      </div>
    </div>
  );
}
