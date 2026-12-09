import { ArrowLeft, Check, Plus, Trash2, User } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errorCode } from "../lib/api";
import { useApp } from "../lib/app";
import { errorText, useT } from "../lib/i18n";
import { SkinStage } from "./SkinStage";
import { Avatar } from "./ui";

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
        {!showAdd && (
          <>
          <div className="acc-stage">
            <SkinStage account={active} width={334} height={300} />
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
