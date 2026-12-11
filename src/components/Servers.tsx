import { Play, Plus, RefreshCw, Server as ServerIcon, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api, type Instance, type Server, type ServerStatus } from "../lib/api";
import { useApp } from "../lib/app";
import { formatCount, useT } from "../lib/i18n";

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
  // each server's answer, by address; missing while it is being asked
  const [status, setStatus] = useState<Record<string, ServerStatus>>({});
  const [pinging, setPinging] = useState(false);
  const isRunning = running.has(inst.id);
  const busy = tasks.some((x) => x.instance === inst.id && x.state === "running");
  const load = useCallback(() => {
    api.servers(inst.id).then(setServers).catch(fail);
  }, [inst.id, fail]);
  // the game may have changed the list while it ran
  useEffect(load, [load, isRunning, contentRev]);

  /** Asks every server how it is, all at once. */
  const ping = useCallback((list: Server[]) => {
    if (!list.length) return;
    setPinging(true);
    setStatus({});
    let left = list.length;
    for (const s of list) {
      api.serverStatus(s.address)
        .then((st) => setStatus((cur) => ({ ...cur, [s.address]: st })))
        .catch(() => {})
        .finally(() => { if (--left === 0) setPinging(false); });
    }
  }, []);
  const addresses = (servers ?? []).map((s) => s.address).join(",");
  useEffect(() => {
    if (servers) ping(servers);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [addresses, ping]);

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
        <button className="btn icon" type="button" aria-label={t("servers.refresh")} title={t("servers.refresh")}
          disabled={pinging || !servers?.length} onClick={() => servers && ping(servers)}>
          <RefreshCw size={16} strokeWidth={1.5} />
        </button>
      </form>
      {isRunning && <div className="note">{t("servers.gameOpen")}</div>}
      {servers && servers.length === 0 ? (
        <div className="note">{t("servers.empty")}</div>
      ) : (
        <div className="list">
          {(servers ?? []).map((s) => {
            const st = status[s.address];
            const icon = st?.icon ?? s.icon;
            return (
            <div key={s.address} className="list-row world">
              {icon ? (
                <img className="thumb world-icon" src={icon} alt="" />
              ) : (
                <div className="thumb world-icon">
                  <ServerIcon size={18} strokeWidth={1.5} />
                </div>
              )}
              <div className="row-main">
                <span className="row-title">{s.name}</span>
                <span className="row-sub mono">{s.address}</span>
                {st?.online && st.motd && <span className="server-motd">{st.motd}</span>}
              </div>
              <span className={`server-state ${st ? (st.online ? "on" : "off") : ""}`} title={st?.version || undefined}>
                {!st ? t("servers.pinging") : !st.online ? t("servers.offline") : (
                  <>
                    {st.players !== null && (
                      <span>{t("servers.players", { n: formatCount(t.lang, st.players), m: st.maxPlayers !== null ? formatCount(t.lang, st.maxPlayers) : "?" })}</span>
                    )}
                    {st.pingMs !== null && <span className="mono">{st.pingMs} ms</span>}
                  </>
                )}
              </span>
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
            );
          })}
        </div>
      )}
    </>
  );
}
