import { CheckCircle2, AlertCircle } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errorCode, type Account, type Crash, type Instance, type Settings, type TaskEvent } from "./lib/api";
import { AppContext, type AppCtx, type Route } from "./lib/app";
import { errorText, LangContext, translate } from "./lib/i18n";
import { Accounts } from "./components/Accounts";
import { Discover } from "./components/Discover";
import { Home } from "./components/Home";
import { NewInstance } from "./components/NewInstance";
import { SettingsPage } from "./components/SettingsPage";
import { Rail } from "./components/Rail";
import { ManualDownloads } from "./components/ManualDownload";
import { UpdateNotice } from "./components/UpdateNotice";
import { check, type Update } from "@tauri-apps/plugin-updater";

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
  // the last crash of each instance, until it is dismissed or the game starts again
  const [crashes, setCrashes] = useState<Map<string, Crash>>(new Map());
  const dismissCrash = useCallback((id: string) => setCrashes((m) => {
    const next = new Map(m);
    next.delete(id);
    return next;
  }), []);
  const toastId = useRef(0);
  // a newer Kerto, found at start or from Settings
  const [update, setUpdate] = useState<Update | null>(null);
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
  // manual: asked for in Settings, so "up to date" and errors are said out loud
  const checkUpdate = useCallback(async (manual: boolean) => {
    try {
      const u = await check();
      setUpdate(u);
      if (manual && !u) toast("ok", translate(langRef.current, "update.none"));
    } catch {
      if (manual) toast("error", translate(langRef.current, "update.failed"));
    }
  }, [toast]);
  useEffect(() => {
    // quietly, once the window has settled
    const timer = setTimeout(() => checkUpdate(false), 4000);
    return () => clearTimeout(timer);
  }, [checkUpdate]);

  // read by the game-exit listener, which is set up once
  const seen = useRef({ selected, instances, route });
  seen.current = { selected, instances, route };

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
      listen<string>("game-start", (e) => {
        setRunning((r) => new Set(r).add(e.payload));
        dismissCrash(e.payload);
      }),
      listen<{ instance: string; code: number | null; crash: Crash | null }>("game-exit", (e) => {
        const { instance, crash } = e.payload;
        setRunning((r) => {
          const n = new Set(r);
          n.delete(instance);
          return n;
        });
        refreshInstances();
        if (!crash) return;
        setCrashes((m) => new Map(m).set(instance, crash));
        // the explanation shows on the instance's home; elsewhere a toast points to it
        const { selected, instances, route } = seen.current;
        if (selected !== instance || route.name !== "home") {
          const name = instances.find((i) => i.id === instance)?.name ?? instance;
          toast("error", translate(langRef.current, "crash.toast", { name }));
        }
      }),
    ];
    return () => subs.forEach((s) => s.then((f) => f()));
  }, [refreshInstances, dismissCrash, toast]);

  const play = useCallback(
    (id: string, server: string | null = null, world: string | null = null) => {
      if (!accounts.some((a) => a.active)) {
        setDialog("accounts");
        return;
      }
      // errors are shown on the task row; toast keeps them visible elsewhere too
      api.launch(id, server, world).catch(fail);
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
        crashes,
        dismissCrash,
        checkUpdate,
      },
    [settings, instances, refreshInstances, selected, select, accounts, tasks, running, route, toast, fail, contentRev, play, crashes, dismissCrash, checkUpdate],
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
          {update && <UpdateNotice update={update} onDismiss={() => setUpdate(null)} />}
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
