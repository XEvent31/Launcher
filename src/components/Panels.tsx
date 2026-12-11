import {
  Archive, ArchiveRestore, ArrowUpCircle, Braces, Copy, Download, FileDown, FolderOpen, Image, Layers, Package, Palette, Play, Plus, Puzzle, RefreshCw, Search, Sun,
  Trash2, Wrench,
} from "lucide-react";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import { openPath } from "@tauri-apps/plugin-opener";
import { open as openDialog, save } from "@tauri-apps/plugin-dialog";
import { api, canQuickPlay, type Backup, type ContentItem, type ContentKind, type Instance, type InstanceFolder, type LogLine, type PackLatest, type Update, type World } from "../lib/api";
import { reportMissing } from "../lib/packs";
import { useApp } from "../lib/app";
import { formatBytes, formatRelative, useT } from "../lib/i18n";
import { NewInstance } from "./NewInstance";
import { InstanceThumb } from "./Rail";
import { ProjectView } from "./ProjectView";
import { Segmented, Switch, VersionTag } from "./ui";

export function ContentTab({ inst, onAdd }: { inst: Instance; onAdd: (k: ContentKind) => void }) {
  const { fail, contentRev, toast } = useApp();
  const t = useT();
  const [kind, setKind] = useState<ContentKind>(inst.loader === "vanilla" ? "resourcepack" : "mod");
  const [items, setItems] = useState<ContentItem[] | null>(null);
  const [q, setQ] = useState("");
  const [updates, setUpdates] = useState<Map<string, Update> | null>(null);
  const [checking, setChecking] = useState(false);
  const [updating, setUpdating] = useState(false);
  // the Modrinth project whose page is open in place of the list
  const [open, setOpen] = useState<string | null>(null);

  // files added by hand are looked up once a list shows them: on Modrinth by
  // hash, else by what the jar says about itself
  const identified = useRef(new Set<string>());
  const load = useCallback(() => {
    api.listContent(inst.id, kind).then((list) => {
      setItems(list);
      const key = `${inst.id}/${kind}`;
      if (identified.current.has(key) || !list.some((i) => !i.meta?.sha1 || (!i.meta.projectId && !i.meta.title))) return;
      identified.current.add(key);
      api.identifyContent(inst.id, kind)
        .then(() => api.listContent(inst.id, kind))
        .then(setItems)
        .catch(() => {});
    }).catch(fail);
  }, [inst.id, kind, fail]);
  useEffect(load, [load, contentRev]);
  useEffect(() => setUpdates(null), [inst.id, kind, inst.mcVersion, inst.loader]);

  const shown = useMemo(
    () =>
      (items ?? []).filter((i) => ((i.meta?.title ?? "") + i.file).toLowerCase().includes(q.toLowerCase())),
    [items, q],
  );
  const kindLabel = kind === "mod" ? t("kind.mods") : kind === "resourcepack" ? t("kind.resourcepacks") : t("kind.shaders");

  const check = async () => {
    setChecking(true);
    try {
      const list = await api.checkUpdates(inst.id, kind);
      setUpdates(new Map(list.map((u) => [u.file, u])));
      if (!list.length) toast("ok", t("instance.upToDate"));
    } catch (e) {
      fail(e);
    } finally {
      setChecking(false);
    }
  };

  const update = async (files: string[]) => {
    setUpdating(true);
    try {
      const n = await api.updateContent(inst.id, kind, files);
      toast("ok", t("instance.updated", { n }));
      setUpdates((prev) => {
        if (!prev) return prev;
        // fewer than asked (a file to download by hand was skipped): check again to see which
        if (n < (files.length || prev.size)) return null;
        const next = new Map(prev);
        if (files.length) files.forEach((f) => next.delete(f));
        else next.clear();
        return next;
      });
    } catch (e) {
      fail(e);
      // some may have been updated before the failure
      setUpdates(null);
    } finally {
      setUpdating(false);
      load();
    }
  };

  const fileKey = (f: string) => f.replace(/\.disabled$/, "");
  const pending = updates?.size ?? 0;

  if (open) return <ProjectView source="modrinth" id={open} onBack={() => setOpen(null)} />;

  return (
    <>
      <div className="subbar">
        <Segmented
          value={kind}
          onChange={(k) => {
            setItems(null);
            setKind(k);
          }}
          options={[
            { value: "mod", label: t("kind.mod"), icon: <Puzzle size={14} strokeWidth={1.5} />, disabled: inst.loader === "vanilla" },
            { value: "resourcepack", label: t("kind.resourcepack"), icon: <Palette size={14} strokeWidth={1.5} /> },
            { value: "shader", label: t("kind.shader"), icon: <Sun size={14} strokeWidth={1.5} /> },
          ]}
        />
        {items && items.length > 0 && <span className="tag muted">{t("instance.files", { n: items.length })}</span>}
        <span style={{ flex: 1 }} />
        {items && items.length > 6 && (
          <div className="search" style={{ width: 220 }}>
            <Search size={16} strokeWidth={1.5} />
            <input className="input" placeholder={t("discover.search")} value={q} onChange={(e) => setQ(e.target.value)} />
          </div>
        )}
        {pending > 0 ? (
          <button className="btn" disabled={updating} onClick={() => update([])}>
            <ArrowUpCircle size={16} strokeWidth={1.5} />
            {t("instance.updateAll", { n: pending })}
          </button>
        ) : (
          items &&
          items.length > 0 && (
            <button className="btn" disabled={checking} onClick={check}>
              <RefreshCw size={16} strokeWidth={1.5} />
              {checking ? t("instance.checking") : t("instance.checkUpdates")}
            </button>
          )
        )}
        {/* the folder of the kind shown: mods, resourcepacks or shaderpacks */}
        <button className="btn icon" aria-label={t("open.folder")} title={t("open.folder")}
          onClick={() => openInstanceFolder(inst.id, KIND_FOLDER[kind]).catch(fail)}>
          <FolderOpen size={16} strokeWidth={1.5} />
        </button>
        <button className="btn" onClick={() => onAdd(kind)}>
          <Plus size={16} strokeWidth={1.5} />
          {t("instance.addContent")}
        </button>
      </div>
      {inst.loader === "vanilla" && kind === "mod" ? (
        <div className="note">{t("instance.vanillaNoMods")}</div>
      ) : items && items.length === 0 ? (
        <div className="note">{t("instance.noContent", { kind: kindLabel })}</div>
      ) : (
        <div className="list">
          {shown.map((item) => {
            const known = !!item.meta?.projectId;
            // named from inside the jar: not on Modrinth, so no page to open
            const named = !known && !!item.meta?.title;
            const upd = updates?.get(fileKey(item.file));
            return (
              // a file Modrinth knows opens its project's page
              <div key={item.file} className={`list-row ${item.enabled ? "" : "off"} ${known ? "open" : ""}`}
                role={known ? "button" : undefined} tabIndex={known ? 0 : undefined}
                onClick={known ? () => setOpen(item.meta!.projectId) : undefined}
                onKeyDown={known ? (e) => e.key === "Enter" && e.target === e.currentTarget && setOpen(item.meta!.projectId) : undefined}>
                {item.meta?.iconUrl ? (
                  <img className="thumb" src={item.meta.iconUrl} alt="" loading="lazy" />
                ) : (
                  <div className="thumb">
                    <Package size={16} strokeWidth={1.5} />
                  </div>
                )}
                <div className="row-main">
                  <span className="row-title">{known || named ? item.meta!.title : fileKey(item.file)}</span>
                  <span className="row-sub">
                    {upd ? (
                      <span className="mono">
                        {upd.from} <span className="upd">→ {upd.to}</span>
                      </span>
                    ) : (known || named) && item.meta!.versionNumber ? (
                      <span className="mono">{item.meta!.versionNumber} · </span>
                    ) : null}
                    {!upd && (known || named ? item.file : t("instance.unknown"))}
                  </span>
                </div>
                <div className="row-side" onClick={(e) => e.stopPropagation()}>
                  {upd && (
                    <button className="btn sm" disabled={updating} onClick={() => update([fileKey(item.file)])}>
                      {t("instance.update")}
                    </button>
                  )}
                  <span className="tag muted">{formatBytes(item.size)}</span>
                  <Switch
                    on={item.enabled}
                    label={item.file}
                    onChange={(v) => api.toggleContent(inst.id, kind, item.file, v).then(load).catch(fail)}
                  />
                  <button
                    className="btn ghost icon sm"
                    aria-label={t("delete")}
                    onClick={() => api.deleteContent(inst.id, kind, item.file).then(load).catch(fail)}
                  >
                    <Trash2 size={16} strokeWidth={1.5} />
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

/** The folder each kind of content lives in. */
const KIND_FOLDER: Record<ContentKind, InstanceFolder> = { mod: "mods", resourcepack: "resourcepacks", shader: "shaderpacks" };

/** Opens one of the instance's folders in the file manager, making it first if the game has not. */
export async function openInstanceFolder(id: string, sub: InstanceFolder) {
  await openPath(await api.instanceFolder(id, sub));
}

export function WorldsTab({ inst }: { inst: Instance }) {
  const { fail, running, go, contentRev, toast, play, tasks } = useApp();
  // 1.20 and later open a world straight from here
  const quick = canQuickPlay(inst.mcVersion);
  const busy = tasks.some((x) => x.instance === inst.id && x.state === "running");
  const t = useT();
  const [view, setView] = useState<"worlds" | "backups">("worlds");
  const [worlds, setWorlds] = useState<World[] | null>(null);
  const [backups, setBackups] = useState<Backup[] | null>(null);
  const [armed, setArmed] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const isRunning = running.has(inst.id);
  const load = useCallback(() => {
    api.worlds(inst.id).then(setWorlds).catch(fail);
    api.backups(inst.id).then(setBackups).catch(fail);
  }, [inst.id, fail]);
  useEffect(load, [load, running, contentRev]);

  // runs one backup job; the task row shows its progress and the list reloads when it is done
  const job = async (work: () => Promise<unknown>, done: string) => {
    setWorking(true);
    try {
      await work();
      toast("ok", done);
      load();
    } catch (e) {
      fail(e);
    } finally {
      setWorking(false);
      setArmed(null);
    }
  };
  const worldName = (folder: string) => worlds?.find((w) => w.folder === folder)?.name ?? folder;
  const worldIcon = (folder: string) => worlds?.find((w) => w.folder === folder)?.icon ?? null;

  return (
    <>
    <div className="subbar">
      <Segmented
        value={view}
        onChange={(v) => {
          setArmed(null);
          setView(v);
        }}
        options={[
          { value: "worlds", label: worlds?.length ? t("instance.worldCount", { n: worlds.length }) : t("instance.worlds"), icon: <Layers size={14} strokeWidth={1.5} /> },
          { value: "backups", label: backups?.length ? t("backup.count", { n: backups.length }) : t("backup.title"), icon: <Archive size={14} strokeWidth={1.5} /> },
        ]}
      />
      <span style={{ flex: 1 }} />
      <button className="btn icon" aria-label={t("open.folder")} title={t("open.folder")}
        onClick={() => openInstanceFolder(inst.id, "saves").catch(fail)}>
        <FolderOpen size={16} strokeWidth={1.5} />
      </button>
      <button className="btn" onClick={() => go({ name: "discover", target: inst.id, kind: "world" })}>
        <Download size={16} strokeWidth={1.5} />
        {t("world.download")}
      </button>
    </div>
    {view === "backups" ? (
      backups && backups.length === 0 ? (
        <div className="note">{t("backup.none")}</div>
      ) : (
        <div className="list">
          {(backups ?? []).map((b) => {
            const key = `${b.world}/${b.file}`;
            const icon = worldIcon(b.world);
            return (
              <div key={key} className="list-row world">
                {icon ? (
                  <img className="thumb world-icon" src={convertFileSrc(icon)} alt="" />
                ) : (
                  <div className="thumb world-icon">
                    <Archive size={18} strokeWidth={1.5} />
                  </div>
                )}
                <div className="row-main">
                  <span className="row-title">{worldName(b.world)}</span>
                  <span className="row-sub">
                    {new Date(b.created).toLocaleString(t.lang, { dateStyle: "medium", timeStyle: "short" })} · {formatBytes(b.size)}
                    {b.kind !== "manual" && <> · {t(b.kind === "auto" ? "backup.auto" : "backup.beforeRestore")}</>}
                  </span>
                </div>
                <div className="row-side">
                  <button
                    className={`btn sm ${armed === `r:${key}` ? "armed" : ""}`}
                    disabled={working || isRunning}
                    title={isRunning ? t("err.GAME_OPEN") : undefined}
                    onBlur={() => setArmed(null)}
                    onClick={() => {
                      if (armed !== `r:${key}`) return setArmed(`r:${key}`);
                      job(() => api.restoreBackup(inst.id, b.world, b.file), t("backup.restored", { w: worldName(b.world) }));
                    }}
                  >
                    <ArchiveRestore size={16} strokeWidth={1.5} />
                    {armed === `r:${key}` ? t("backup.confirmRestore") : t("backup.restore")}
                  </button>
                  <button
                    className={`btn sm ${armed === `d:${key}` ? "danger armed" : "ghost icon"}`}
                    aria-label={t("delete")}
                    disabled={working}
                    onBlur={() => setArmed(null)}
                    onClick={async () => {
                      if (armed !== `d:${key}`) return setArmed(`d:${key}`);
                      try {
                        await api.deleteBackup(inst.id, b.world, b.file);
                        setArmed(null);
                        load();
                      } catch (e) {
                        fail(e);
                      }
                    }}
                  >
                    <Trash2 size={16} strokeWidth={1.5} />
                    {armed === `d:${key}` ? t("instance.confirmDelete") : null}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )
    ) : worlds && worlds.length === 0 ? (
      <div className="note">{t("instance.noWorlds")}</div>
    ) : (
    <div className="list">
      {(worlds ?? []).map((w) => (
        <div key={w.folder} className="list-row world">
          {w.icon ? (
            <img className="thumb world-icon" src={convertFileSrc(w.icon)} alt="" />
          ) : (
            <div className="thumb world-icon">
              <Layers size={18} strokeWidth={1.5} />
            </div>
          )}
          <div className="row-main">
            <span className="row-title">{w.name}</span>
            <span className="row-sub">
              <span className="mono">{w.folder}</span> · {formatRelative(t.lang, w.lastPlayed)}
            </span>
          </div>
          <div className="row-side">
            {quick && (
              <button className="btn sm primary" disabled={isRunning || busy} title={t("world.playHint")}
                onClick={() => play(inst.id, null, w.folder)}>
                <Play size={14} strokeWidth={1.5} />
                {t("play")}
              </button>
            )}
            <button className="btn ghost icon sm" aria-label={t("backup.make")} title={isRunning ? t("err.GAME_OPEN") : t("backup.make")}
              disabled={working || isRunning}
              onClick={() => job(() => api.backupWorld(inst.id, w.folder), t("backup.made", { w: w.name }))}>
              <Archive size={16} strokeWidth={1.5} />
            </button>
            <button className="btn ghost icon sm" aria-label={t("datapack.add")} title={t("datapack.add")}
              onClick={() => go({ name: "discover", target: inst.id, kind: "datapack", world: w.folder })}>
              <Braces size={16} strokeWidth={1.5} />
            </button>
            <button
              className="btn ghost icon sm"
              aria-label={t("open.folder")}
              title={t("open.folder")}
              onClick={async () => openPath(`${await api.instanceDir(inst.id)}\\saves\\${w.folder}`).catch(fail)}
            >
              <FolderOpen size={16} strokeWidth={1.5} />
            </button>
            <button
              className={`btn sm ${armed === w.folder ? "danger armed" : "ghost icon"}`}
              onBlur={() => setArmed(null)}
              onClick={async () => {
                if (armed !== w.folder) return setArmed(w.folder);
                try {
                  await api.deleteWorld(inst.id, w.folder);
                  setArmed(null);
                  load();
                } catch (e) {
                  fail(e);
                }
              }}
            >
              <Trash2 size={16} strokeWidth={1.5} />
              {armed === w.folder ? t("instance.confirmDelete") : null}
            </button>
          </div>
        </div>
      ))}
    </div>
    )}
    </>
  );
}

/** One log line, coloured as Rust says (line_kind in state.rs); drawn once, not again as more lines come. */
const LogRow = memo(function LogRow({ line }: { line: LogLine }) {
  return <div className={line.kind}>{line.text}</div>;
});

export function LogTab({ inst }: { inst: Instance }) {
  return <LogView id={inst.id} />;
}

/** The game's log, live while it runs: in the Log tab and in the log window. */
export function LogView({ id }: { id: string }) {
  const t = useT();
  const [lines, setLines] = useState<LogLine[]>([]);
  const [q, setQ] = useState("");
  const [copied, setCopied] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

  useEffect(() => {
    let alive = true;
    api.logs(id).then((l) => alive && setLines(l));
    // Rust sends the lines in batches (launch.rs), not one message a line
    const un = listen<{ instance: string; lines: LogLine[] }>("game-log", (e) => {
      if (e.payload.instance !== id) return;
      setLines((prev) => {
        const next = prev.concat(e.payload.lines);
        return next.length > 5000 ? next.slice(next.length - 5000) : next;
      });
    });
    const unStart = listen<string>("game-start", (e) => e.payload === id && api.logs(id).then(setLines));
    return () => {
      alive = false;
      un.then((f) => f());
      unStart.then((f) => f());
    };
  }, [id]);

  useEffect(() => {
    if (stick.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [lines]);

  const shown = useMemo(() => {
    const needle = q.toLowerCase();
    return needle ? lines.filter((l) => l.text.toLowerCase().includes(needle)) : lines;
  }, [lines, q]);

  return (
    <>
      <div className="subbar">
        <div className="search" style={{ width: 280 }}>
          <Search size={16} strokeWidth={1.5} />
          <input className="input" placeholder={t("instance.logFilter")} value={q} onChange={(e) => setQ(e.target.value)} />
        </div>
        <span style={{ flex: 1 }} />
        <button
          className="btn"
          disabled={!lines.length}
          onClick={() => {
            navigator.clipboard.writeText(lines.map((l) => l.text).join("\n"));
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
          }}
        >
          <Copy size={16} strokeWidth={1.5} />
          {copied ? t("copied") : t("copy")}
        </button>
      </div>
      <div
        className="console"
        ref={box}
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
        }}
      >
        {shown.length === 0 ? (
          <span className="meta">{t("instance.logEmpty")}</span>
        ) : (
          shown.map((l) => <LogRow key={l.n} line={l} />)
        )}
      </div>
    </>
  );
}

export function SettingsTab({ inst }: { inst: Instance }) {
  const { settings, refreshInstances, fail, go, toast, select, instances, running, tasks, bumpContent } = useApp();
  const busy = tasks.some((x) => x.instance === inst.id && x.state === "running");
  const groups = useMemo(
    () => [...new Set(instances.map((i) => i.group?.trim()).filter(Boolean) as string[])].sort(),
    [instances],
  );
  const t = useT();
  const [draft, setDraft] = useState<Instance>(inst);
  const [armed, setArmed] = useState(false);
  const [editing, setEditing] = useState(false);
  const [working, setWorking] = useState(false);
  // the modpack's newest version, once asked for
  const [latest, setLatest] = useState<PackLatest | null>(null);
  const [checking, setChecking] = useState(false);
  useEffect(() => setLatest(null), [inst.id, inst.modpack?.versionId]);
  useEffect(() => setDraft(inst), [inst]);
  const set = <K extends keyof Instance>(k: K, v: Instance[K]) => setDraft((d) => ({ ...d, [k]: v }));
  const memory = draft.memoryMb ?? settings.memoryMb;
  const dirty = JSON.stringify(draft) !== JSON.stringify(inst);

  const saveDraft = async () => {
    try {
      await api.updateInstance(draft);
      await refreshInstances();
      toast("ok", t("saved"));
    } catch (e) {
      fail(e);
    }
  };

  const duplicate = async () => {
    setWorking(true);
    try {
      const copy = await api.duplicate(inst.id, t("instance.duplicateName", { name: inst.name }));
      await refreshInstances();
      toast("ok", t("instance.duplicated", { name: copy.name }));
      select(copy.id);
    } catch (e) {
      fail(e);
    } finally {
      setWorking(false);
    }
  };

  const pickIcon = async () => {
    const path = await openDialog({ multiple: false, filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "webp", "gif"] }] });
    if (typeof path !== "string") return;
    try {
      await api.setIcon(inst.id, path);
      await refreshInstances();
    } catch (e) {
      fail(e);
    }
  };

  const resetIcon = async () => {
    try {
      await api.setIcon(inst.id, null);
      await refreshInstances();
    } catch (e) {
      fail(e);
    }
  };

  const repair = async () => {
    setWorking(true);
    try {
      await api.repair(inst.id);
      toast("ok", t("instance.repaired"));
    } catch (e) {
      fail(e);
    } finally {
      setWorking(false);
    }
  };

  const checkPack = async () => {
    setChecking(true);
    try {
      setLatest(await api.modpackLatest(inst.id));
    } catch (e) {
      fail(e);
    } finally {
      setChecking(false);
    }
  };

  const updatePack = async () => {
    setWorking(true);
    try {
      const r = await api.updateModpack(inst.id);
      await refreshInstances();
      bumpContent();
      toast("ok", t("modpack.updated", { v: r.version }));
      reportMissing(r.missing, toast, t);
    } catch (e) {
      fail(e);
    } finally {
      setWorking(false);
    }
  };

  const exportPack = async (as: "mrpack" | "curseforge") => {
    const cf = as === "curseforge";
    const path = await save({
      defaultPath: `${inst.name.replace(/[\\/:*?"<>|]/g, "")}.${cf ? "zip" : "mrpack"}`,
      filters: [cf ? { name: "CurseForge", extensions: ["zip"] } : { name: "Modrinth", extensions: ["mrpack"] }],
    });
    if (!path) return;
    setWorking(true);
    try {
      await (cf ? api.exportCfPack(inst.id, path) : api.exportMrpack(inst.id, path));
      toast("ok", t("instance.exported"));
    } catch (e) {
      fail(e);
    } finally {
      setWorking(false);
    }
  };

  return (
    <div className="form">
      <span className="field-label">{t("instance.version")}</span>
      <div className="control">
        <div className="row">
          <span className="tag" style={{ fontSize: 13, color: "var(--fg-1)", flex: 1 }}>
            <VersionTag inst={inst} />
          </span>
          <button className="btn" onClick={() => setEditing(true)}>
            {t("instance.changeVersion")}
          </button>
        </div>
        <span className="hint">{t("instance.versionHint")}</span>
      </div>

      <span className="field-label">{t("instance.name")}</span>
      <div className="control">
        <input className="input" value={draft.name} onChange={(e) => set("name", e.target.value)} />
      </div>

      <span className="field-label">{t("instance.icon")}</span>
      <div className="control">
        <div className="row">
          <span className="icon-preview"><InstanceThumb inst={inst} /></span>
          <button className="btn" onClick={pickIcon}>
            <Image size={16} strokeWidth={1.5} />
            {t("instance.iconPick")}
          </button>
          {inst.icon && <button className="btn ghost" onClick={resetIcon}>{t("instance.iconReset")}</button>}
        </div>
      </div>

      <span className="field-label">{t("instance.group")}</span>
      <div className="control">
        <input className="input" list="instance-groups" value={draft.group ?? ""} placeholder={t("instance.groupNone")}
          onChange={(e) => set("group", e.target.value || null)} />
        <datalist id="instance-groups">
          {groups.map((g) => <option key={g} value={g} />)}
        </datalist>
        <span className="hint">{t("instance.groupHint")}</span>
      </div>

      <span className="field-label">{t("instance.memory")}</span>
      <div className="control">
        <div className="range">
          <input
            type="range"
            min={1024}
            max={16384}
            step={512}
            value={memory}
            onChange={(e) => set("memoryMb", Number(e.target.value))}
          />
          <input
            className="input mono"
            value={memory}
            onChange={(e) => set("memoryMb", Number(e.target.value.replace(/\D/g, "")) || null)}
          />
        </div>
        <span className="hint">{t("instance.memoryHint", { v: `${settings.memoryMb} MB` })}</span>
      </div>

      <span className="field-label">{t("instance.resolution")}</span>
      <div className="control">
        <div className="row">
          <input className="input mono" style={{ width: 96 }} placeholder={String(settings.width)} value={draft.width ?? ""}
            onChange={(e) => set("width", Number(e.target.value.replace(/\D/g, "")) || null)} />
          <span className="muted">×</span>
          <input className="input mono" style={{ width: 96 }} placeholder={String(settings.height)} value={draft.height ?? ""}
            onChange={(e) => set("height", Number(e.target.value.replace(/\D/g, "")) || null)} />
        </div>
      </div>

      <span className="field-label">{t("instance.java")}</span>
      <div className="control">
        <input className="input mono" value={draft.javaPath ?? ""} placeholder={"C:\\Program Files\\Java\\bin\\javaw.exe"}
          onChange={(e) => set("javaPath", e.target.value || null)} />
        <span className="hint">{t("instance.javaHint")}</span>
      </div>

      <span className="field-label">{t("instance.jvmArgs")}</span>
      <div className="control">
        <textarea className="input" rows={3} value={draft.jvmArgs ?? ""} placeholder={settings.jvmArgs || "-XX:+UseG1GC"}
          onChange={(e) => set("jvmArgs", e.target.value || null)} />
      </div>

      <span className="field-label">{t("instance.fullscreen")}</span>
      <div className="control">
        <select className="select" style={{ width: 240 }} value={draft.fullscreen === null ? "" : String(draft.fullscreen)}
          onChange={(e) => set("fullscreen", e.target.value === "" ? null : e.target.value === "true")}>
          <option value="">{t("instance.fullscreenDefault", { v: settings.fullscreen ? t("on") : t("off") })}</option>
          <option value="true">{t("on")}</option>
          <option value="false">{t("off")}</option>
        </select>
      </div>

      <span className="field-label">{t("instance.preLaunch")}</span>
      <div className="control">
        <input className="input mono" value={draft.preLaunch ?? ""} onChange={(e) => set("preLaunch", e.target.value || null)} />
        <span className="hint">{t("instance.preLaunchHint")}</span>
      </div>

      <span className="field-label">{t("instance.wrapper")}</span>
      <div className="control">
        <input className="input mono" value={draft.wrapper ?? ""} onChange={(e) => set("wrapper", e.target.value || null)} />
        <span className="hint">{t("instance.wrapperHint")}</span>
      </div>

      <span className="field-label">{t("instance.postExit")}</span>
      <div className="control">
        <input className="input mono" value={draft.postExit ?? ""} onChange={(e) => set("postExit", e.target.value || null)} />
      </div>

      <span className="field-label">{t("instance.env")}</span>
      <div className="control">
        <textarea className="input mono" rows={3} value={draft.env ?? ""} placeholder="KEY=VALUE"
          onChange={(e) => set("env", e.target.value || null)} />
        <span className="hint">{t("instance.envHint")}</span>
      </div>

      <span />
      <div className="row">
        <button className="btn primary" disabled={!dirty} onClick={saveDraft}>{t("save")}</button>
      </div>

      {inst.modpack?.projectId && (
        <>
          <span className="field-label">{t("modpack.title")}</span>
          <div className="control">
            <div className="row">
              {latest && !latest.current ? (
                <button className="btn primary" disabled={working || busy || running.has(inst.id)} onClick={updatePack}>
                  <ArrowUpCircle size={16} strokeWidth={1.5} />
                  {t("modpack.updateTo", { v: latest.name })}
                </button>
              ) : (
                <button className="btn" disabled={checking || working} onClick={checkPack}>
                  <RefreshCw size={16} strokeWidth={1.5} />
                  {t("modpack.check")}
                </button>
              )}
              {latest?.current && <span className="secondary" style={{ fontSize: 13 }}>{t("modpack.current", { v: latest.name })}</span>}
            </div>
            <span className="hint">{t("modpack.hint", { t: inst.modpack.title })}</span>
          </div>
        </>
      )}

      <span className="field-label">{t("instance.manage")}</span>
      <div className="control">
        <div className="row">
          <button className="btn" disabled={working} onClick={duplicate}>
            <Copy size={16} strokeWidth={1.5} />
            {t("instance.duplicate")}
          </button>
          <button className="btn" disabled={working} onClick={() => exportPack("mrpack")}>
            <FileDown size={16} strokeWidth={1.5} />
            {t("instance.export")}
          </button>
          <button className="btn" disabled={working} onClick={() => exportPack("curseforge")}>
            <FileDown size={16} strokeWidth={1.5} />
            {t("instance.exportCf")}
          </button>
          <button className="btn" disabled={working || running.has(inst.id)} onClick={repair}>
            <Wrench size={16} strokeWidth={1.5} />
            {t("instance.repair")}
          </button>
        </div>
        <span className="hint">{t("instance.manageHint")}</span>
        <span className="hint">{t("instance.repairHint")}</span>
      </div>

      <span className="field-label" style={{ color: "var(--neg)" }}>{t("instance.danger")}</span>
      <div className="control">
        <span className="hint">{t("instance.dangerBody")}</span>
        <div>
          <button
            className={`btn danger ${armed ? "armed" : ""}`}
            onBlur={() => setArmed(false)}
            onClick={async () => {
              if (!armed) return setArmed(true);
              try {
                await api.deleteInstance(inst.id);
                go({ name: "home" });
                await refreshInstances();
              } catch (e) {
                fail(e);
              }
            }}
          >
            <Trash2 size={16} strokeWidth={1.5} />
            {armed ? t("instance.confirmDelete") : t("delete")}
          </button>
        </div>
      </div>
      {editing && <NewInstance edit={inst} onClose={() => setEditing(false)} />}
    </div>
  );
}
