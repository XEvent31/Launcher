import { AlertTriangle, FolderOpen, Globe, Package, Play, Plus, ScrollText, Server, Settings2, Square, Upload, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, type Crash, type Instance } from "../lib/api";
import { instanceTask, useApp } from "../lib/app";
import { dropClaim } from "../lib/drop";
import { formatPlayTime, useT, type Key } from "../lib/i18n";
import { stageText, taskTitle } from "../lib/tasks";
import { ShotCard } from "./Screenshots";
import { ServersTab } from "./Servers";
import { importPack, packsIn } from "../lib/packs";
import { ContentTab, LogTab, openInstanceFolder, SettingsTab, WorldsTab } from "./Panels";
import { backdropShade, backgroundKind, FadingBackdrop } from "./Backdrop";
import { Progress, VersionTag } from "./ui";

type Panel = "content" | "worlds" | "servers" | "logs" | "settings";

function PlayButton({ inst }: { inst: Instance }) {
  const { running, tasks, play } = useApp();
  const t = useT();
  const task = instanceTask(tasks, inst.id);
  if (running.has(inst.id)) {
    return (
      <button className="btn stop xl" onClick={() => api.kill(inst.id)}>
        <Square size={16} strokeWidth={1.5} />
        {t("stop")}
      </button>
    );
  }
  return (
    <button className="btn play xl" disabled={!!task} onClick={() => play(inst.id)}>
      <Play size={18} strokeWidth={1.5} fill="currentColor" />
      {task ? (task.title === "install" ? t("installing") : t("preparing")) : t("play")}
    </button>
  );
}

/** Content installs and other work that is not this instance's launch. */
function SideTasks({ exclude }: { exclude?: string }) {
  const { tasks, instances, dismissTask } = useApp();
  const t = useT();
  const shown = tasks.filter((x) => x.state !== "done" && !(x.instance === exclude && (x.title === "launch" || x.title === "install")));
  if (!shown.length) return null;
  return (
    <div className="side-tasks">
      {shown.slice(0, 4).map((task) => (
        <div key={task.id} className={`task ${task.state}`}>
          <div className="task-head">
            <b>{taskTitle(t, task, instances.find((i) => i.id === task.instance)?.name)}</b>
            {task.state === "error" ? (
              <button className="btn ghost icon sm" style={{ width: 20, height: 20 }} onClick={() => dismissTask(task.id)} aria-label={t("close")}>
                <X size={14} strokeWidth={1.5} />
              </button>
            ) : (
              task.total > 0 && <span>{Math.floor((task.done / task.total) * 100)}%</span>
            )}
          </div>
          {task.state === "running" && <Progress done={task.done} total={task.total} />}
          <div className="task-stage">{task.state === "error" ? task.error : stageText(t, task.stage)}</div>
        </div>
      ))}
    </div>
  );
}

/** Why the game crashed, in plain words, with the fix when there is one. */
function CrashCard({ inst, crash, open }: { inst: Instance; crash: Crash; open: (p: Panel) => void }) {
  const { settings, refreshInstances, toast, fail, dismissCrash, bumpContent } = useApp();
  const t = useT();
  const [working, setWorking] = useState(false);
  const memory = inst.memoryMb ?? settings.memoryMb;
  const mods = crash.mods.join(", ");

  const run = async (work: () => Promise<void>) => {
    setWorking(true);
    try {
      await work();
      dismissCrash(inst.id);
    } catch (e) {
      fail(e);
    } finally {
      setWorking(false);
    }
  };
  const setInstance = (patch: Partial<Instance>) =>
    run(async () => {
      await api.updateInstance({ ...inst, ...patch });
      await refreshInstances();
      toast("ok", t("saved"));
    });

  // the one button that fixes it, when Kerto can
  let fix: { label: string; action: () => void } | null = null;
  if (crash.code === "memory" && memory < 16384) {
    const mb = Math.min(16384, memory + 2048);
    fix = { label: t("crash.fix.memory", { mb }), action: () => setInstance({ memoryMb: mb }) };
  } else if (crash.code === "memoryReserve" && memory > 1024) {
    const mb = Math.max(1024, Math.floor(memory / 2 / 512) * 512);
    fix = { label: t("crash.fix.memory", { mb }), action: () => setInstance({ memoryMb: mb }) };
  } else if (crash.code === "java" && inst.javaPath) {
    fix = { label: t("crash.fix.java"), action: () => setInstance({ javaPath: null }) };
  } else if (crash.code === "missingDep") {
    fix = {
      label: t("crash.fix.install"),
      action: () =>
        run(async () => {
          // Fabric and Forge name mods by id, which is the Modrinth slug for nearly all of them
          for (const id of crash.mods) await api.install(inst.id, id, "mod", id);
          bumpContent();
          toast("ok", t("discover.added", { t: mods }));
        }),
    };
  } else if (["wrongMc", "outdated", "incompatible", "duplicate", "mixin"].includes(crash.code) || (crash.code === "report" && crash.mods.length)) {
    fix = { label: t("crash.fix.content"), action: () => open("content") };
  }

  let body = t(`crash.${crash.code}` as Key, { mods, v: crash.detail ?? "" });
  if (crash.code === "java" && !inst.javaPath) body += " " + t("crash.javaAuto");
  if (crash.code === "unknown" && crash.exitCode !== null) body += " " + t("crash.exitCode", { code: crash.exitCode });

  return (
    <div className="crash-card" role="alert">
      <div className="crash-head">
        <AlertTriangle size={16} strokeWidth={1.5} />
        <b>{t("crash.title")}</b>
        <span style={{ flex: 1 }} />
        <button className="btn ghost icon sm" aria-label={t("close")} onClick={() => dismissCrash(inst.id)}>
          <X size={14} strokeWidth={1.5} />
        </button>
      </div>
      <p>{body}</p>
      {crash.code === "report" && crash.detail && <p className="mono crash-detail">{crash.detail}</p>}
      <div className="row">
        {fix && (
          <button className="btn sm primary" disabled={working} onClick={fix.action}>
            {fix.label}
          </button>
        )}
        <button className="btn sm" onClick={() => open("logs")}>
          <ScrollText size={14} strokeWidth={1.5} />
          {t("crash.log")}
        </button>
      </div>
    </div>
  );
}

function InstanceHome({ inst }: { inst: Instance }) {
  const { tasks, running, contentRev, go, toast, fail, bumpContent, refreshInstances, select, settings, crashes } = useApp();
  const crash = crashes.get(inst.id);
  const bg = backgroundKind(settings.background);
  const [faces, setFaces] = useState<string[]>([]);
  const t = useT();
  const [panel, setPanel] = useState<Panel | null>(null);
  // the screenshot backdrop: every screenshot of the instance, one after another
  const [shots, setShots] = useState<string[]>([]);
  const [slide, setSlide] = useState(0);
  // which way the last change went, for the card's slide-in
  const [dir, setDir] = useState<1 | -1>(1);
  const shot = bg === "screenshot" && shots.length ? convertFileSrc(shots[slide % shots.length]) : null;
  const [mods, setMods] = useState<number | null>(null);
  const task = instanceTask(tasks, inst.id);
  const isRunning = running.has(inst.id);
  const [dragging, setDragging] = useState(false);
  const handlers = useRef({ toast, fail, bumpContent, refreshInstances, select, t });
  handlers.current = { toast, fail, bumpContent, refreshInstances, select, t };

  // Another instance picked: this stays mounted so the backdrop can fade from
  // the old picture to the new one; what belongs to one instance starts over.
  const [shownId, setShownId] = useState(inst.id);
  if (shownId !== inst.id) {
    setShownId(inst.id);
    setPanel(null);
    setMods(null);
    setDragging(false);
    setSlide(0);
  }

  // Files dropped on the window go into this instance; a modpack becomes a new one.
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent(async (e) => {
      const h = handlers.current;
      if (dropClaim.active) return setDragging(false);
      if (e.payload.type === "enter") setDragging(true);
      else if (e.payload.type === "leave") setDragging(false);
      else if (e.payload.type === "drop") {
        setDragging(false);
        const paths = e.payload.paths;
        const packs = await packsIn(paths);
        const rest = paths.filter((p) => !packs.includes(p));
        try {
          if (rest.length) {
            const added = await api.addFiles(inst.id, rest);
            if (added.length) h.toast("ok", h.t("instance.added", { n: added.length }));
            h.bumpContent();
          }
          for (const p of packs) {
            const created = await importPack(p, h.toast, h.t);
            await h.refreshInstances();
            h.select(created.id);
          }
        } catch (err) {
          h.fail(err);
        }
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [inst.id]);

  useEffect(() => {
    let alive = true;
    api
      .screenshots(inst.id)
      .then((s) => alive && setShots(s))
      .catch(() => alive && setShots([]));
    return () => {
      alive = false;
    };
  }, [inst.id, isRunning, contentRev]);
  // on to the next by itself; a step by hand starts the wait over. Not while a game runs.
  const slideMs = settings.slideSeconds * 1000;
  useEffect(() => {
    if (shots.length < 2 || !slideMs || isRunning) return;
    const h = setTimeout(() => {
      setDir(1);
      setSlide((i) => (i + 1) % shots.length);
    }, slideMs);
    return () => clearTimeout(h);
  }, [shots.length, slide, slideMs, isRunning]);
  const step = (d: 1 | -1) => {
    setDir(d);
    setSlide((i) => (i + d + shots.length) % shots.length);
  };
  // the title-screen panorama of this instance's version, or of any downloaded one
  useEffect(() => {
    if (bg !== "panorama" && bg !== "screenshot") return setFaces([]);
    let alive = true;
    api
      .panorama(inst.mcVersion)
      .then((f) => (f.length ? f : api.panorama(null)))
      .then((f) => alive && setFaces(f))
      .catch(() => alive && setFaces([]));
    return () => {
      alive = false;
    };
  }, [inst.mcVersion, bg, contentRev]);
  useEffect(() => {
    if (inst.loader === "vanilla") return setMods(null);
    let alive = true;
    api
      .listContent(inst.id, "mod")
      .then((l) => alive && setMods(l.filter((x) => x.enabled).length))
      .catch(() => alive && setMods(null));
    return () => {
      alive = false;
    };
  }, [inst.id, inst.loader, contentRev]);

  const tabs: { key: Panel; label: string; icon: typeof Package }[] = [
    { key: "content", label: t("instance.content"), icon: Package },
    { key: "worlds", label: t("instance.worlds"), icon: Globe },
    { key: "servers", label: t("servers.title"), icon: Server },
    { key: "logs", label: t("instance.logs"), icon: ScrollText },
    { key: "settings", label: t("instance.settings"), icon: Settings2 },
  ];

  return (
    <div className="home">
      <div className="stage">
        <div className="backdrop">
          <FadingBackdrop kind={bg} faces={faces} shot={shot} image={settings.backgroundImage} />
        </div>
        {backdropShade(bg, faces, shot, settings.backgroundImage) && <div className="shade" />}
        <div className="stage-text" key={inst.id}>
          <ShotCard inst={inst} shots={shots} index={slide % Math.max(1, shots.length)} dir={dir} step={step} />
          <h1>{inst.name}</h1>
          <div className="stage-meta">
            <VersionTag inst={inst} />
            {mods !== null && <span>{mods} {t("kind.mods")}</span>}
            {inst.playTime > 60 && <span>{t("instance.played", { t: formatPlayTime(t.lang, inst.playTime) })}</span>}
            {inst.modpack && <span>{inst.modpack.title}</span>}
          </div>
        </div>
        <SideTasks exclude={inst.id} />
        {crash && !isRunning && <CrashCard inst={inst} crash={crash} open={setPanel} />}
        {dragging && (
          <div className="dropzone">
            <Upload size={24} strokeWidth={1.5} />
            <b>{t("instance.drop", { name: inst.name })}</b>
            <span>{t("instance.dropHint")}</span>
          </div>
        )}
        {panel && (
          <div className="sheet" key={`${inst.id}-${panel}`}>
            <div className="sheet-head">
              <h2>{tabs.find((x) => x.key === panel)!.label}</h2>
              <span className="muted">{inst.name}</span>
              <span style={{ flex: 1 }} />
              <button className="btn ghost icon sm" aria-label={t("close")} onClick={() => setPanel(null)}>
                <X size={16} strokeWidth={1.5} />
              </button>
            </div>
            <div className="sheet-body">
              {panel === "content" && <ContentTab inst={inst} onAdd={(kind) => go({ name: "discover", target: inst.id, kind })} />}
              {panel === "worlds" && <WorldsTab inst={inst} />}
              {panel === "servers" && <ServersTab inst={inst} />}
              {panel === "logs" && <LogTab inst={inst} />}
              {panel === "settings" && <SettingsTab inst={inst} />}
            </div>
          </div>
        )}
      </div>

      <div className="bar">
        <div className="bar-tabs">
          {tabs.map(({ key, label, icon: Icon }) => (
            <button key={key} className={panel === key ? "on" : ""} aria-label={label} title={label}
              onClick={() => setPanel(panel === key ? null : key)}>
              <Icon size={16} strokeWidth={1.5} />
              {/* the name shows on the open tab only */}
              <span className="tab-label" aria-hidden>{label}</span>
            </button>
          ))}
          <button aria-label={t("open.folder")} title={t("open.folder")} onClick={() => openInstanceFolder(inst.id, "").catch(fail)}>
            <FolderOpen size={16} strokeWidth={1.5} />
          </button>
        </div>
        <span className="spacer" />
        {task ? (
          <div className="bar-progress">
            <div className="label">
              <span>{stageText(t, task.stage)}</span>
              {task.total > 0 && <span className="mono">{task.done.toLocaleString(t.lang)} / {task.total.toLocaleString(t.lang)}</span>}
            </div>
            <Progress done={task.done} total={task.total} />
          </div>
        ) : (
          isRunning && <span className="live"><span className="status-dot" />{t("running")}</span>
        )}
        <PlayButton inst={inst} />
      </div>
    </div>
  );
}

function EmptyHome() {
  const { openNew } = useApp();
  const t = useT();
  const [faces, setFaces] = useState<string[]>([]);
  useEffect(() => {
    api.panorama(null).then(setFaces).catch(() => setFaces([]));
  }, []);
  return (
    <div className="home">
      <div className="stage">
        <div className="backdrop">
          <FadingBackdrop kind="panorama" faces={faces} />
        </div>
        {faces.length === 6 && <div className="shade" />}
        <div className="stage-text">
          <h1>{t("library.empty.title")}</h1>
          <div className="stage-meta"><span>{t("library.empty.body")}</span></div>
        </div>
        <SideTasks />
      </div>
      <div className="bar">
        <span className="spacer" />
        <button className="btn play xl" onClick={openNew}>
          <Plus size={18} strokeWidth={1.5} />
          {t("library.new")}
        </button>
      </div>
    </div>
  );
}

export function Home() {
  const { instances, selected } = useApp();
  const inst = instances.find((i) => i.id === selected) ?? instances[0];
  if (!inst) return <EmptyHome />;
  // not keyed by instance: the backdrop fades from one to the next (see InstanceHome)
  return <InstanceHome inst={inst} />;
}
