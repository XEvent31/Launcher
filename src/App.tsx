import { CheckCircle2, AlertCircle } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errorCode, type Account, type Instance, type Settings, type TaskEvent } from "./lib/api";
import { AppContext, type AppCtx, type Route } from "./lib/app";
import { errorText, LangContext } from "./lib/i18n";
import { Accounts } from "./components/Accounts";
import { Discover } from "./components/Discover";
import { Home } from "./components/Home";
import { NewInstance } from "./components/NewInstance";
import { SettingsPage } from "./components/SettingsPage";
import { Rail } from "./components/Rail";
import { ManualDownloads } from "./components/ManualDownload";

interface Toast {
  id: number;
  kind: "ok" | "error";
  text: string;
}

export default function App() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [instances, setInstances] = useState<Instance[]>([]);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [tasks, setTasks] = useState<TaskEvent[]>([]);
  const [running, setRunning] = useState<Set<string>>(new Set());
  const [route, setRoute] = useState<Route>({ name: "home" });
  const [selected, setSelected] = useState<string | null>(() => localStorage.getItem("kerto.selected") ?? localStorage.getItem("tezgah.selected"));
  const select = useCallback((id: string) => {
    localStorage.setItem("kerto.selected", id);
    setSelected(id);
  }, []);
  const [dialog, setDialog] = useState<"new" | "accounts" | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [contentRev, setContentRev] = useState(0);
  const toastId = useRef(0);
  const lang = settings?.language ?? "tr";

  const refreshInstances = useCallback(async () => setInstances(await api.listInstances()), []);

  const toast = useCallback((kind: "ok" | "error", text: string) => {
    const id = ++toastId.current;
    setToasts((t) => [...t.slice(-3), { id, kind, text }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "error" ? 7000 : 3000);
  }, []);
  const langRef = useRef(lang);
  langRef.current = lang;
  const fail = useCallback((e: unknown) => toast("error", errorText(langRef.current, errorCode(e))), [toast]);

  useEffect(() => {
    api.getSettings().then(setSettings);
    refreshInstances();
    // first start: no account yet, so ask for a name right away
    api.accounts().then((list) => {
      setAccounts(list);
      if (!list.length) setDialog("accounts");
    });
    api.running().then((r) => setRunning(new Set(r)));

    const subs = [
      listen<TaskEvent>("task", (e) => {
        const ev = e.payload;
        setTasks((prev) => {
          const i = prev.findIndex((x) => x.id === ev.id);
          if (i === -1) return [...prev, ev];
          const next = prev.slice();
          next[i] = ev;
          return next;
        });
        if (ev.state === "done") {
          setContentRev((r) => r + 1);
          refreshInstances();
          setTimeout(() => setTasks((prev) => prev.filter((x) => x.id !== ev.id)), 1500);
        }
      }),
      listen<string>("game-start", (e) => setRunning((r) => new Set(r).add(e.payload))),
      listen<{ instance: string; code: number | null }>("game-exit", (e) => {
        setRunning((r) => {
          const n = new Set(r);
          n.delete(e.payload.instance);
          return n;
        });
        refreshInstances();
      }),
    ];
    return () => subs.forEach((s) => s.then((f) => f()));
  }, [refreshInstances]);

  const play = useCallback(
    (id: string) => {
      if (!accounts.some((a) => a.active)) {
        setDialog("accounts");
        return;
      }
      // errors are shown on the task row; toast keeps them visible elsewhere too
      api.launch(id).catch(fail);
    },
    [accounts, fail],
  );

  const ctx = useMemo<AppCtx | null>(
    () =>
      settings && {
        instances,
        refreshInstances,
        selected,
        select,
        accounts,
        setAccounts,
        settings,
        saveSettings: async (s) => {
          await api.setSettings(s);
          setSettings(s);
        },
        tasks,
        dismissTask: (id) => setTasks((t) => t.filter((x) => x.id !== id)),
        running,
        route,
        go: setRoute,
        toast,
        fail,
        openNew: () => setDialog("new"),
        openAccounts: () => setDialog("accounts"),
        contentRev,
        bumpContent: () => setContentRev((r) => r + 1),
        play,
      },
    [settings, instances, refreshInstances, selected, select, accounts, tasks, running, route, toast, fail, contentRev, play],
  );

  if (!ctx) return null;

  return (
    <LangContext.Provider value={lang}>
      <AppContext.Provider value={ctx}>
        <div className={`shell ${running.size ? "playing" : ""}`}>
          <Rail />
          <main className="main">
            {route.name === "home" && <Home />}
            {route.name === "discover" && <Discover key={`${route.target}-${route.kind}-${route.world}`} target={route.target} kind={route.kind} world={route.world} />}
            {route.name === "settings" && <SettingsPage />}
          </main>
        </div>
        {dialog === "new" && <NewInstance onClose={() => setDialog(null)} />}
        {dialog === "accounts" && <Accounts onClose={() => setDialog(null)} />}
        <ManualDownloads />
        <div className="toasts">
          {toasts.map((t) => (
            <div key={t.id} className={`toast ${t.kind}`}>
              {t.kind === "ok" ? <CheckCircle2 size={16} strokeWidth={1.5} /> : <AlertCircle size={16} strokeWidth={1.5} />}
              <p>{t.text}</p>
            </div>
          ))}
        </div>
      </AppContext.Provider>
    </LangContext.Provider>
  );
}
