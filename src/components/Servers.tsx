import { Play, Plus, Server as ServerIcon, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api, type Instance, type Server } from "../lib/api";
import { useApp } from "../lib/app";
import { useT } from "../lib/i18n";

/**
 * The instance's server list, the same one the game shows. Join starts the
 * game straight into a server; servers can be added and taken off here too.
 */
export function ServersTab({ inst }: { inst: Instance }) {
  const { fail, running, play, contentRev, tasks } = useApp();
  const t = useT();
  const [servers, setServers] = useState<Server[] | null>(null);
  const [name, setName] = useState("");
  const [address, setAddress] = useState("");
  const [armed, setArmed] = useState<string | null>(null);
  const isRunning = running.has(inst.id);
  const busy = tasks.some((x) => x.instance === inst.id && x.state === "running");
  const load = useCallback(() => {
    api.servers(inst.id).then(setServers).catch(fail);
  }, [inst.id, fail]);
  // the game may have changed the list while it ran
  useEffect(load, [load, isRunning, contentRev]);

  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!address.trim()) return;
    try {
      await api.addServer(inst.id, name, address);
      setName("");
      setAddress("");
      load();
    } catch (err) {
      fail(err);
    }
  };

  return (
    <>
      <form className="subbar server-add" onSubmit={add}>
        <input className="input" placeholder={t("servers.namePlaceholder")} aria-label={t("servers.name")}
          value={name} onChange={(e) => setName(e.target.value)} disabled={isRunning} />
        <input className="input mono" placeholder="play.example.com" aria-label={t("servers.address")}
          value={address} onChange={(e) => setAddress(e.target.value)} disabled={isRunning} spellCheck={false} />
        <button className="btn" type="submit" disabled={isRunning || !address.trim()}>
          <Plus size={16} strokeWidth={1.5} />
          {t("servers.add")}
        </button>
      </form>
      {isRunning && <div className="note">{t("servers.gameOpen")}</div>}
      {servers && servers.length === 0 ? (
        <div className="note">{t("servers.empty")}</div>
      ) : (
        <div className="list">
          {(servers ?? []).map((s) => (
            <div key={s.address} className="list-row world">
              {s.icon ? (
                <img className="thumb world-icon" src={s.icon} alt="" />
              ) : (
                <div className="thumb world-icon">
                  <ServerIcon size={18} strokeWidth={1.5} />
                </div>
              )}
              <div className="row-main">
                <span className="row-title">{s.name}</span>
                <span className="row-sub mono">{s.address}</span>
              </div>
              <div className="row-side">
                <button className="btn sm primary" disabled={isRunning || busy} title={t("servers.joinHint")}
                  onClick={() => play(inst.id, s.address)}>
                  <Play size={14} strokeWidth={1.5} />
                  {t("servers.join")}
                </button>
                <button
                  className={`btn sm ${armed === s.address ? "danger armed" : "ghost icon"}`}
                  aria-label={t("servers.remove")}
                  title={t("servers.remove")}
                  disabled={isRunning}
                  onBlur={() => setArmed(null)}
                  onClick={async () => {
                    if (armed !== s.address) return setArmed(s.address);
                    try {
                      await api.removeServer(inst.id, s.address);
                      setArmed(null);
                      load();
                    } catch (e) {
                      fail(e);
                    }
                  }}
                >
                  <Trash2 size={16} strokeWidth={1.5} />
                  {armed === s.address ? t("servers.removeSure") : null}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
