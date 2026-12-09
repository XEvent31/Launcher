import { convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { ArrowLeft, Check, FileUp, Plus, RotateCw, Shirt, Trash2, User } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { api, errorCode, type Account, type Look } from "../lib/api";
import { useApp } from "../lib/app";
import { dropClaim } from "../lib/drop";
import { errorText, useT } from "../lib/i18n";
import type { StageTurn } from "./SkinStage";
import { Avatar, Segmented } from "./ui";

// three.js is large: load the 3D view only when the menu shows it
const SkinStage = lazy(() => import("./SkinStage").then((m) => ({ default: m.SkinStage })));

/** Microsoft's four-square logo, in its published colours, for the sign-in button. */
function MicrosoftLogo({ size = 16 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 21 21" aria-hidden>
      <rect x="1" y="1" width="9" height="9" fill="#f25022" />
      <rect x="11" y="1" width="9" height="9" fill="#7fba00" />
      <rect x="1" y="11" width="9" height="9" fill="#00a4ef" />
      <rect x="11" y="11" width="9" height="9" fill="#ffb900" />
    </svg>
  );
}

/** Looks already shown in this session, so switching accounts swaps the model at once. */
const looks = new Map<string, Look>();
/** Loads under way, one per account: a second ask joins the first. */
const loading = new Map<string, Promise<void>>();
/** Bumped by a save: answers to requests made before it are out of date. */
const generation = new Map<string, number>();
/** Where each account's load stands: "failed" when Minecraft's servers did not answer. */
const lookStatus = new Map<string, "loading" | "ready" | "failed">();
/** Who to tell when an account's look or its status changes. */
const watchers = new Set<(uuid: string) => void>();

function tell(uuid: string) {
  for (const w of watchers) w(uuid);
}

/**
 * Loads the account's look: the last known one from disk right away, then the
 * fresh profile once Minecraft's servers answer. Watchers hear each step.
 */
function loadLook(uuid: string) {
  if (loading.has(uuid)) return;
  const gen = generation.get(uuid) ?? 0;
  const current = () => (generation.get(uuid) ?? 0) === gen;
  const put = (l: Look) => {
    if (!current()) return;
    looks.set(uuid, l);
    tell(uuid);
  };
  lookStatus.set(uuid, "loading");
  tell(uuid);
  const job = (async () => {
    try {
      const l = await api.accountLook(uuid);
      put(l);
      if (l.cached) put(await api.accountLook(uuid, true));
      if (current()) lookStatus.set(uuid, "ready");
    } catch {
      if (current()) lookStatus.set(uuid, "failed");
    }
    tell(uuid);
  })().finally(() => {
    if (loading.get(uuid) === job) loading.delete(uuid);
  });
  loading.set(uuid, job);
}

/** Drops whatever is loading for the account: a save is about to change its look. */
function forgetLoads(uuid: string) {
  generation.set(uuid, (generation.get(uuid) ?? 0) + 1);
  loading.delete(uuid);
  lookStatus.set(uuid, "ready");
}

/** A skin's face with its hat layer, for the recent skins. */
function SkinFace({ file }: { file: string }) {
  const bg = `url("${convertFileSrc(file)}")`;
  return (
    <span className="skin-face">
      <i style={{ backgroundImage: bg }} />
      <i className="hat" style={{ backgroundImage: bg }} />
    </span>
  );
}

/** A cape's front, cut from its texture. */
function CapeFace({ file }: { file: string }) {
  return <i className="cape-face" style={{ backgroundImage: `url("${convertFileSrc(file)}")` }} />;
}

/**
 * Skin and cape editor for one account. A Microsoft account's choice is saved
 * to its Minecraft profile, so the game shows it; an offline account keeps the
 * files in the launcher.
 */
function Wardrobe({ account, look, onSaved, onCancel }: {
  account: Account;
  look: Look;
  onSaved: (accounts: Account[], look: Look) => void;
  onCancel: () => void;
}) {
  const t = useT();
  const msa = account.kind === "msa";
  // a Microsoft account's cape is one of its own, by id; an offline one is a file
  const startCape = msa ? look.capeId : look.cape;
  const [skin, setSkin] = useState<string | null>(null);
  const [slim, setSlim] = useState(look.slim);
  const [cape, setCape] = useState<string | null>(startCape);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [turn, setTurn] = useState<StageTurn>({ to: "front", n: 0 });
  const [dropping, setDropping] = useState(false);

  const capeFile = msa ? look.capes.find((c) => c.id === cape)?.file ?? null : cape;
  const skinChanged = skin !== null || slim !== look.slim;
  const capeChanged = cape !== startCape;

  // the model shows the side being changed: the front for a skin, the back for a cape
  const face = (to: StageTurn["to"]) => setTurn((p) => ({ to, n: p.n + 1 }));
  const wearSkin = (file: string, isSlim: boolean | null) => {
    setSkin(file);
    if (isSlim !== null) setSlim(isSlim);
    face("front");
  };
  const wearCape = (c: string | null) => {
    setCape(c);
    face("back");
  };

  const take = async (path: string, kind: "skin" | "cape") => {
    setError(null);
    try {
      const picked = await api.pickTexture(path, kind);
      if (kind === "skin") wearSkin(picked.file, picked.slim);
      else wearCape(picked.file);
    } catch (e) {
      setError(errorText(t.lang, errorCode(e)));
    }
  };

  const choose = async (kind: "skin" | "cape") => {
    const path = await open({ multiple: false, filters: [{ name: "PNG", extensions: ["png"] }] });
    if (typeof path === "string") take(path, kind);
  };

  // a PNG dropped on the window becomes the skin, while the editor is open
  const busy = useRef(saving);
  busy.current = saving;
  useEffect(() => {
    dropClaim.active = true;
    const un = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") setDropping(!busy.current);
      else if (p.type === "leave") setDropping(false);
      else if (p.type === "drop") {
        setDropping(false);
        const png = p.paths.find((f) => f.toLowerCase().endsWith(".png"));
        if (busy.current) return;
        if (png) take(png, "skin");
        else setError(errorText(t.lang, "SKIN_INVALID"));
      }
    });
    return () => {
      dropClaim.active = false;
      un.then((f) => f());
    };
  }, []);

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      forgetLoads(account.uuid);
      // a model change alone uploads the current skin again with the new model
      const saved = await api.saveLook(account.uuid, skinChanged ? skin ?? look.skin : null, slim, capeChanged, cape);
      // when the servers' answer could not be read back, show what was saved
      const now = saved.look ?? { ...look, skin: skin ?? look.skin, slim, cape: capeFile, capeId: msa ? cape : null, cached: false };
      looks.set(account.uuid, now);
      onSaved(saved.accounts, now);
    } catch (e) {
      setError(errorText(t.lang, errorCode(e)));
      setSaving(false);
    }
  };

  return (
    <>
      <div className="acc-back">
        <button className="btn ghost icon sm" aria-label={t("back")} disabled={saving} onClick={onCancel}>
          <ArrowLeft size={16} strokeWidth={1.5} />
        </button>
        <b>{t("look.title")}</b>
      </div>

      <div className={`acc-stage ${dropping ? "drop" : ""}`}>
        <Suspense fallback={<div style={{ height: 300 }} />}>
          <SkinStage look={{ skin: skin ?? look.skin, slim, cape: capeFile }} label={account.name} width={334} height={300} turn={turn} />
        </Suspense>
        {dropping && <span className="acc-stage-drop">{t("look.drop")}</span>}
      </div>

      <div className="look-part">
        <span className="field-label">{t("look.skin")}</span>
        <div className="row">
          <button className="btn sm" onClick={() => choose("skin")}>
            <FileUp size={16} strokeWidth={1.5} />
            {t("look.pick")}
          </button>
          <Segmented
            value={slim ? "slim" : "classic"}
            options={[
              { value: "classic", label: t("look.classic") },
              { value: "slim", label: t("look.slim") },
            ]}
            onChange={(v) => {
              setSlim(v === "slim");
              face("front");
            }}
          />
        </div>
        {look.recent.length > 0 && (
          <div className="skin-recent" aria-label={t("look.recent")}>
            {look.recent.map((r) => (
              <button key={r.file} className={`skin-tile ${skin === r.file ? "on" : ""}`} onClick={() => wearSkin(r.file, r.slim)}>
                <SkinFace file={r.file} />
              </button>
            ))}
          </div>
        )}
      </div>

      <div className="look-part">
        <span className="field-label">{t("look.cape")}</span>
        {msa ? (
          look.capes.length ? (
            <div className="cape-grid">
              <button className={`cape-tile ${cape === null ? "on" : ""}`} onClick={() => wearCape(null)}>
                {t("look.noCape")}
              </button>
              {look.capes.map((c) => (
                <button key={c.id} className={`cape-tile ${cape === c.id ? "on" : ""}`} title={c.alias}
                  aria-label={c.alias} onClick={() => wearCape(c.id)}>
                  <CapeFace file={c.file} />
                </button>
              ))}
            </div>
          ) : (
            <span className="hint">{t("look.noCapes")}</span>
          )
        ) : (
          <div className="row">
            {cape && (
              <span className="cape-tile on">
                <CapeFace file={cape} />
              </span>
            )}
            <button className="btn sm" onClick={() => choose("cape")}>
              <FileUp size={16} strokeWidth={1.5} />
              {t("look.pick")}
            </button>
            {cape && (
              <button className="btn sm ghost" onClick={() => wearCape(null)}>
                {t("remove")}
              </button>
            )}
          </div>
        )}
      </div>

      <span className="hint">{t(msa ? "look.msNote" : "look.offNote")}</span>
      {error && <span className="hint" style={{ color: "#f07a7d" }}>{error}</span>}

      <div className="look-actions">
        <button className="btn ghost" disabled={saving} onClick={onCancel}>{t("cancel")}</button>
        <button className="btn primary" disabled={saving || !(skinChanged || capeChanged)} onClick={save}>
          {saving ? t("look.saving") : t("save")}
        </button>
      </div>
    </>
  );
}

/** Account menu that opens from the top of the rail. */
export function Accounts({ onClose }: { onClose: () => void }) {
  const { accounts, setAccounts, fail, settings } = useApp();
  const t = useT();
  const [offlineName, setOfflineName] = useState("");
  const [waiting, setWaiting] = useState(false);
  const [msError, setMsError] = useState<string | null>(null);
  const ownApp = !!settings.msClientId.trim();
  const active = accounts.find((a) => a.active) ?? accounts[0];
  // the sign-in options show on "+", or right away while there is no account yet
  const [adding, setAdding] = useState(false);
  const showAdd = adding || !active;
  const [look, setLook] = useState<Look | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "failed">("loading");
  const [editing, setEditing] = useState(false);

  useEffect(() => {
    setEditing(false);
    if (!active) return setLook(null);
    const uuid = active.uuid;
    const sync = () => {
      setLook(looks.get(uuid) ?? null);
      setStatus(lookStatus.get(uuid) ?? "loading");
    };
    sync();
    const watch = (u: string) => u === uuid && sync();
    watchers.add(watch);
    loadLook(uuid);
    return () => {
      watchers.delete(watch);
    };
  }, [active?.uuid]);

  // the other accounts' looks load in the background, ready for a switch
  useEffect(() => {
    for (const a of accounts) if (!a.active && !looks.has(a.uuid)) loadLook(a.uuid);
  }, [accounts.length]);

  const close = () => {
    if (waiting) api.msCancel();
    onClose();
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const startMs = async () => {
    setMsError(null);
    try {
      setWaiting(true);
      setAccounts(await api.msLogin());
      setAdding(false);
    } catch (e) {
      const raw = errorCode(e);
      if (raw !== "CANCELLED") setMsError(errorText(t.lang, raw));
    } finally {
      setWaiting(false);
    }
  };

  const addOffline = async () => {
    try {
      setAccounts(await api.addOffline(offlineName));
      setOfflineName("");
      setAdding(false);
    } catch (e) {
      fail(e);
    }
  };

  return (
    <div className="acc-layer" onMouseDown={close}>
      <div className="acc-pop" role="dialog" aria-label={t("accounts.title")} onMouseDown={(e) => e.stopPropagation()}>
        {!showAdd && editing && look && (
          <Wardrobe
            // a different look starts the editor over, so its choices never mix two looks
            key={`${look.skin}|${look.slim}|${look.capeId ?? look.cape}`}
            account={active}
            look={look}
            onCancel={() => setEditing(false)}
            onSaved={(accs, saved) => {
              setAccounts(accs);
              setLook(saved);
              setEditing(false);
            }}
          />
        )}

        {!showAdd && !editing && (
          <>
          <div className="acc-stage">
            <Suspense fallback={<div style={{ height: 300 }} />}>
              <SkinStage look={look} label={active.name} width={334} height={300} />
            </Suspense>
            {/* the profile is still on its way: the editor starts from the real one, not the last known */}
            {status === "loading" && <span className="acc-stage-load" />}
            {status === "failed" ? (
              <div className="acc-stage-note">
                <span>{t("look.unreachable")}</span>
                <button className="btn sm" onClick={() => loadLook(active.uuid)}>
                  <RotateCw size={16} strokeWidth={1.5} />
                  {t("look.retry")}
                </button>
              </div>
            ) : (
              <button className="btn sm acc-stage-edit" disabled={!look || look.cached} onClick={() => setEditing(true)}>
                <Shirt size={16} strokeWidth={1.5} />
                {t("look.edit")}
              </button>
            )}
          </div>
          <div className="acc-list">
            {accounts.map((a) => (
              <div key={a.uuid} className={`acc-row ${a.active ? "on" : ""}`}>
                <button className="acc-pick" onClick={() => api.setActive(a.uuid).then(setAccounts).catch(fail)}>
                  <Avatar account={a} size={32} />
                  <span className="who">
                    <b>{a.name}</b>
                  </span>
                  {a.active && <Check size={16} strokeWidth={1.5} className="acc-check" />}
                </button>
                <button className="btn ghost icon sm acc-remove" aria-label={t("remove")}
                  onClick={() => api.removeAccount(a.uuid).then(setAccounts).catch(fail)}>
                  <Trash2 size={16} strokeWidth={1.5} />
                </button>
              </div>
            ))}
            <button className="acc-pick acc-add" onClick={() => setAdding(true)}>
              <span className="acc-add-icon"><Plus size={16} strokeWidth={1.5} /></span>
              <span className="who"><b>{t("accounts.add")}</b></span>
            </button>
          </div>
          </>
        )}

        {showAdd && active && (
          <div className="acc-back">
            <button className="btn ghost icon sm" aria-label={t("back")} onClick={() => {
              if (waiting) api.msCancel();
              setAdding(false);
            }}>
              <ArrowLeft size={16} strokeWidth={1.5} />
            </button>
            <b>{t("accounts.add")}</b>
          </div>
        )}

        {showAdd && (
        <>
        <div className="acc-opt">
          <div className="acc-opt-head">
            <MicrosoftLogo />
            <b>{t("accounts.msTitle")}</b>
          </div>
          <span className="hint">{t("accounts.msBody")}</span>
          {waiting ? (
            <>
              <div className="acc-wait">
                <span className="acc-wait-bar" />
                <span>{t(ownApp ? "accounts.msBrowser" : "accounts.msWindow")}</span>
              </div>
              <button className="btn sm ghost" style={{ alignSelf: "flex-end" }} onClick={() => api.msCancel()}>
                {t("cancel")}
              </button>
            </>
          ) : (
            <button className="btn ms" onClick={startMs}>
              <MicrosoftLogo />
              {t("accounts.msLogin")}
            </button>
          )}
          {msError && <span className="hint" style={{ color: "#f07a7d" }}>{msError}</span>}
        </div>

        <div className="acc-opt">
          <div className="acc-opt-head">
            <User size={16} strokeWidth={1.5} />
            <b>{t("accounts.offTitle")}</b>
          </div>
          <span className="hint">{t("accounts.offBody")}</span>
          <div className="row">
            <input
              className="input"
              style={{ flex: 1, minWidth: 0 }}
              placeholder={t("accounts.offlineName")}
              value={offlineName}
              maxLength={16}
              autoFocus
              onChange={(e) => setOfflineName(e.target.value.replace(/[^A-Za-z0-9_]/g, ""))}
              onKeyDown={(e) => e.key === "Enter" && offlineName.length >= 3 && addOffline()}
            />
            <button className="btn" disabled={offlineName.length < 3} onClick={addOffline}>
              {t("add")}
            </button>
          </div>
        </div>
        </>
        )}
      </div>
    </div>
  );
}
