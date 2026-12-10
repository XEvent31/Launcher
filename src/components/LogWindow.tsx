import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { LangContext, useT, type Lang } from "../lib/i18n";
import { LogView } from "./Panels";

type State = { kind: "running" } | { kind: "exited" } | { kind: "crashed"; code: number | null };

function Body({ id }: { id: string }) {
  const t = useT();
  const [name, setName] = useState(id);
  const [state, setState] = useState<State>({ kind: "running" });

  useEffect(() => {
    api.listInstances().then((list) => {
      const inst = list.find((i) => i.id === id);
      if (inst) {
        setName(inst.name);
        document.title = `${inst.name} · log`;
      }
    }).catch(() => {});
    api.running().then((r) => setState(r.includes(id) ? { kind: "running" } : { kind: "exited" })).catch(() => {});
    const unStart = listen<string>("game-start", (e) => e.payload === id && setState({ kind: "running" }));
    const unExit = listen<{ instance: string; code: number | null }>("game-exit", (e) => {
      if (e.payload.instance !== id) return;
      setState(e.payload.code === 0 ? { kind: "exited" } : { kind: "crashed", code: e.payload.code });
    });
    return () => {
      unStart.then((f) => f());
      unExit.then((f) => f());
    };
  }, [id]);

  return (
    <div className="logwin">
      <div className="logwin-head">
        <h1>{name}</h1>
        {state.kind === "running" ? (
          <span className="live"><span className="status-dot" />{t("log.running")}</span>
        ) : state.kind === "crashed" ? (
          <span className="logwin-crash">{t("log.crashed", { code: state.code ?? "?" })}</span>
        ) : (
          <span className="muted">{t("log.exited")}</span>
        )}
      </div>
      <LogView id={id} />
    </div>
  );
}

/**
 * The window that shows one game's log on a second screen while it runs.
 * Opened by the launcher; it lives on its own, in the launcher's language.
 */
export function LogWindow({ id }: { id: string }) {
  const [lang, setLang] = useState<Lang>("tr");
  useEffect(() => {
    api.getSettings().then((s) => setLang(s.language)).catch(() => {});
  }, []);
  return (
    <LangContext.Provider value={lang}>
      <Body id={id} />
    </LangContext.Provider>
  );
}
