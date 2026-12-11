import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Braces, Check, Download, ExternalLink, Globe, Layers, Package, Palette, Plus, Puzzle, RefreshCw, Search, Sun, X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, type ContentKind, type World, type WorldInstall } from "../lib/api";
import { reportMissing } from "../lib/packs";
import { useApp, type DiscoverKind } from "../lib/app";
import { formatCount, formatRelative, useT, type Key } from "../lib/i18n";
import { Pager, ProjectView } from "./ProjectView";
import { LOADER_LABELS, Segmented } from "./ui";

const SORTS = ["relevance", "downloads", "follows", "newest", "updated"] as const;
/** Results on one page. */
const PAGE = 20;

/** One result, from Modrinth or CurseForge. */
interface Row {
  source: "modrinth" | "curseforge";
  id: string;
  title: string;
  author: string;
  description: string;
  icon: string | null;
  downloads: number;
  updated: string;
  /** CurseForge page */
  url?: string | null;
  blocked?: boolean;
}

/** Tells a result apart from the other site's: their ids can look alike. */
const keyOf = (row: Row) => (row.source === "curseforge" ? `cf:${row.id}` : row.id);

const KIND_ICONS: Record<DiscoverKind, typeof Puzzle> = {
  mod: Puzzle,
  modpack: Layers,
  resourcepack: Palette,
  shader: Sun,
  datapack: Braces,
  world: Globe,
};

/** Modrinth's category names are slugs: "game-mechanics" reads "Game mechanics". */
function categoryLabel(slug: string): string {
  const words = slug.replace(/-/g, " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Why a world's need could not be installed, as the interface says it. */
const MISSING_REASON: Record<WorldInstall["missing"][number]["reason"], Key> = {
  blocked: "world.missing.blocked",
  no_file: "world.missing.noFile",
  needs_loader: "world.missing.needsLoader",
  unsupported: "world.missing.unsupported",
};

export function Discover({ target: initialTarget, kind: initialKind, world: initialWorld }: {
  target?: string;
  kind?: DiscoverKind;
  world?: string;
}) {
  const { instances, fail, toast, refreshInstances, go, contentRev, selected, select, bumpContent } = useApp();
  const t = useT();
  const [kind, setKind] = useState<DiscoverKind>(initialKind ?? "mod");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<(typeof SORTS)[number]>("relevance");
  const [category, setCategory] = useState("");
  const [categories, setCategories] = useState<string[]>([]);
  const [rows, setRows] = useState<Row[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [installing, setInstalling] = useState<Set<string>>(new Set());
  const [installed, setInstalled] = useState<Set<string>>(new Set());
  const [allVersions, setAllVersions] = useState(false);
  const [worlds, setWorlds] = useState<World[]>([]);
  const [worldId, setWorldId] = useState(initialWorld ?? "");
  const [report, setReport] = useState<{ title: string; result: WorldInstall } | null>(null);
  const [page, setPage] = useState(0);
  // the result whose page is open, and where the list was scrolled to
  const [open, setOpen] = useState<Row | null>(null);
  const listScroll = useRef(0);

  const defaultTarget = useMemo(() => {
    if (initialTarget) return initialTarget;
    const sel = instances.find((i) => i.id === selected);
    if (sel && (sel.loader !== "vanilla" || kind !== "mod")) return sel.id;
    return (instances.find((i) => i.loader !== "vanilla") ?? instances[0])?.id ?? "";
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialTarget, instances, selected]);
  const [targetId, setTargetId] = useState(defaultTarget);
  useEffect(() => setTargetId(defaultTarget), [defaultTarget]);
  useEffect(() => { if (initialKind) setKind(initialKind); }, [initialKind]);
  const target = instances.find((i) => i.id === targetId);
  const usesTarget = kind !== "modpack";
  const isWorld = kind === "world";
  const isDatapack = kind === "datapack";
  const content = kind === "mod" || kind === "resourcepack" || kind === "shader";

  // Modrinth's categories for the kind shown; a world comes from CurseForge
  useEffect(() => {
    setCategory("");
    if (kind === "world") return setCategories([]);
    let alive = true;
    api.categories(kind).then((c) => alive && setCategories(c)).catch(() => alive && setCategories([]));
    return () => { alive = false; };
  }, [kind]);

  // what the target already has, to mark results as installed
  useEffect(() => {
    if (!target || !content) return setInstalled(new Set());
    api.listContent(target.id, kind as ContentKind)
      .then((items) => setInstalled(new Set(items.flatMap((i) => [
        i.meta?.projectId,
        i.meta?.cfId ? `cf:${i.meta.cfId}` : null,
      ]).filter(Boolean) as string[])))
      .catch(() => setInstalled(new Set()));
  }, [target?.id, kind, content, contentRev]);

  // a datapack goes into one world of the target
  useEffect(() => {
    if (!isDatapack || !target) return setWorlds([]);
    api.worlds(target.id).then((w) => {
      setWorlds(w);
      setWorldId((cur) => (w.some((x) => x.folder === cur) ? cur : w[0]?.folder ?? ""));
    }).catch(() => setWorlds([]));
  }, [isDatapack, target?.id]);

  const search = async (p: number) => {
    const offset = p * PAGE;
    setLoading(true);
    try {
      let found: Row[];
      let count: number;
      if (isWorld) {
        const r = await api.cfSearchWorlds(query, target && !allVersions ? target.mcVersion : null, offset, sort);
        found = r.hits.map((h) => ({ ...h, source: "curseforge" as const }));
        count = r.total;
      } else if (!isDatapack) {
        // Modrinth and CurseForge together, each project once
        const r = await api.discover({
          query,
          kind,
          gameVersion: usesTarget && target ? target.mcVersion : null,
          loader: usesTarget && target ? target.loader : null,
          page: p,
          sort,
          category: category || null,
        });
        found = r.hits;
        count = r.pages * PAGE;
      } else {
        const r = await api.search({
          query,
          projectType: kind,
          gameVersion: usesTarget && target ? target.mcVersion : null,
          loader: usesTarget && target ? target.loader : null,
          offset,
          sort,
          category: category || null,
        });
        found = r.hits.map((h) => ({
          source: "modrinth" as const,
          id: h.project_id, title: h.title, author: h.author, description: h.description,
          icon: h.icon_url, downloads: h.downloads, updated: h.date_modified,
        }));
        count = r.total_hits;
      }
      setRows(found);
      setTotal(count);
      setPage(p);
      document.querySelector(".main")?.scrollTo({ top: 0 });
    } catch (e) {
      if (p === 0) setRows([]);
      fail(e);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    const h = setTimeout(() => search(0), 250);
    return () => clearTimeout(h);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, kind, sort, target?.id, allVersions, category]);

  const install = async (row: Row) => {
    const key = keyOf(row);
    const fromCf = row.source === "curseforge";
    setInstalling((s) => new Set(s).add(key));
    try {
      if (kind === "modpack") {
        let inst;
        if (fromCf) {
          const r = await api.cfInstallModpack(Number(row.id), row.title);
          reportMissing(r.missing, toast, t);
          inst = r.instance;
        } else {
          inst = await api.installModpack(row.id, row.title);
        }
        await refreshInstances();
        select(inst.id);
        go({ name: "home" });
      } else if (!target) {
        toast("error", t("discover.needTarget"));
      } else if (isWorld) {
        const result = await api.cfInstallWorld(target.id, Number(row.id), row.title);
        bumpContent();
        setReport({ title: row.title, result });
        if (result.instance) {
          // its mods needed another loader or version: the instance changed, or a new one was made
          await refreshInstances();
          setTargetId(result.instance.id);
          if (result.change === "created") select(result.instance.id);
        }
        toast("ok", t("world.installed", { t: row.title }));
      } else if (isDatapack) {
        if (!worldId) return toast("error", t("datapack.needWorld"));
        const title = await api.installDatapack(target.id, worldId, row.id, row.title);
        toast("ok", t("datapack.added", { t: title, w: worlds.find((w) => w.folder === worldId)?.name ?? worldId }));
      } else if (fromCf) {
        const r = await api.cfInstall(target.id, Number(row.id), row.title);
        setInstalled((s) => new Set(s).add(key));
        toast("ok", t("discover.added", { t: r.installed.join(", ") }));
        reportMissing(r.missing, toast, t);
      } else {
        const titles = await api.install(target.id, row.id, kind, row.title);
        setInstalled((s) => new Set(s).add(key));
        toast("ok", t("discover.added", { t: titles.join(", ") }));
      }
    } catch (e) {
      fail(e);
    } finally {
      setInstalling((s) => {
        const n = new Set(s);
        n.delete(key);
        return n;
      });
    }
  };

  /** What a result offers: install it, or say it is installed. */
  const actionFor = (row: Row) => {
    const busy = installing.has(keyOf(row));
    if (kind === "modpack") {
      return (
        <button className="btn" disabled={busy} onClick={() => install(row)}>
          <Plus size={16} strokeWidth={1.5} />
          {busy ? t("discover.installing") : t("discover.newInstance")}
        </button>
      );
    }
    if (installed.has(keyOf(row))) {
      return (
        <button className="btn ghost" disabled>
          <Check size={16} strokeWidth={1.5} />
          {t("discover.installed")}
        </button>
      );
    }
    return (
      <button className="btn" disabled={busy || !target || (isDatapack && !worldId)} onClick={() => install(row)}>
        <Download size={16} strokeWidth={1.5} />
        {busy ? t("discover.installing") : t("discover.install")}
      </button>
    );
  };

  const openRow = (row: Row) => {
    listScroll.current = document.querySelector(".main")?.scrollTop ?? 0;
    setOpen(row);
  };
  const closeRow = useCallback(() => {
    setOpen(null);
    // back where the list was
    requestAnimationFrame(() => document.querySelector(".main")?.scrollTo({ top: listScroll.current }));
  }, []);

  if (open) {
    return (
      <div className="page">
        <ProjectView source={open.source} id={open.id} onBack={closeRow} action={actionFor(open)} />
      </div>
    );
  }

  const targets = kind === "mod" ? instances.filter((i) => i.loader !== "vanilla") : instances;
  const kinds: DiscoverKind[] = ["mod", "modpack", "resourcepack", "shader", "datapack", "world"];

  return (
    <div className="page">
      <div className="page-head">
        <h1 className="page-title">{t("discover.title")}</h1>
        <span className="spacer" />
        {usesTarget && (
          <div className="row">
            <span className="secondary" style={{ fontSize: 13 }}>{t("discover.target")}</span>
            <select className="select" style={{ width: 240 }} value={targetId} onChange={(e) => setTargetId(e.target.value)}>
              {!target && <option value="">{t("discover.noTarget")}</option>}
              {targets.map((i) => (
                <option key={i.id} value={i.id}>
                  {i.name} · {i.mcVersion} {i.loader !== "vanilla" ? LOADER_LABELS[i.loader] : ""}
                </option>
              ))}
            </select>
            {isDatapack && (
              <select className="select" style={{ width: 200 }} value={worldId} disabled={!worlds.length}
                aria-label={t("datapack.world")} onChange={(e) => setWorldId(e.target.value)}>
                {!worlds.length && <option value="">{t("datapack.noWorlds")}</option>}
                {worlds.map((w) => <option key={w.folder} value={w.folder}>{w.name}</option>)}
              </select>
            )}
          </div>
        )}
      </div>

      <div className="filters">
        <Segmented
          value={kind}
          onChange={(k) => {
            setRows([]);
            setReport(null);
            setKind(k);
          }}
          options={kinds.map((k) => {
            const Icon = KIND_ICONS[k];
            return { value: k, label: t(`kind.${k}` as Key), icon: <Icon size={14} strokeWidth={1.5} /> };
          })}
        />
        <div className="search">
          <Search size={16} strokeWidth={1.5} />
          <input className="input" placeholder={t("discover.search")} value={query} onChange={(e) => setQuery(e.target.value)} autoFocus />
        </div>
        {categories.length > 0 && (
          <select className="select" style={{ width: 180 }} value={category} aria-label={t("discover.category")}
            onChange={(e) => setCategory(e.target.value)}>
            <option value="">{t("discover.allCategories")}</option>
            {categories.map((c) => <option key={c} value={c}>{categoryLabel(c)}</option>)}
          </select>
        )}
        <select className="select" style={{ width: 160 }} value={sort} onChange={(e) => setSort(e.target.value as never)}>
          {SORTS.filter((s) => !isWorld || s !== "follows").map((s) => (
            <option key={s} value={s}>{t(`discover.sort.${s}`)}</option>
          ))}
        </select>
      </div>
      {usesTarget && target && (
        <div className="filter-note">
          {isWorld ? (
            <>
              {allVersions ? t("world.allVersions") : t("world.filtered", { v: target.mcVersion })}
              <button className="link" onClick={() => setAllVersions((v) => !v)}>
                {allVersions ? t("world.onlyThis", { v: target.mcVersion }) : t("world.showAll")}
              </button>
            </>
          ) : isDatapack ? (
            t("world.filtered", { v: target.mcVersion })
          ) : (
            t("discover.filtered", { v: target.mcVersion, l: LOADER_LABELS[target.loader] })
          )}
        </div>
      )}

      {report && (
        <div className="world-report">
          <div className="world-report-head">
            <Globe size={16} strokeWidth={1.5} />
            <b>{t("world.reportTitle", { t: report.title, w: report.result.world })}</b>
            <span className="spacer" />
            <button className="btn ghost icon sm" aria-label={t("close")} onClick={() => setReport(null)}>
              <X size={16} strokeWidth={1.5} />
            </button>
          </div>
          {report.result.instance && (
            <span className="hint">
              {t(report.result.change === "created" ? "world.created" : "world.changed", {
                n: report.result.instance.name,
                v: report.result.instance.mcVersion,
                l: LOADER_LABELS[report.result.instance.loader],
              })}
            </span>
          )}
          {report.result.installed.length > 0 && (
            <span className="hint">{t("world.with", { t: report.result.installed.join(", ") })}</span>
          )}
          {report.result.missing.length > 0 && (
            <>
              <span className="hint warn">{t("world.missingTitle")}</span>
              <div className="world-missing">
                {report.result.missing.map((m) => (
                  <div key={m.name} className="world-missing-row">
                    <span className="who"><b>{m.name}</b><span>{t(MISSING_REASON[m.reason])}</span></span>
                    {m.url && (
                      <button className="btn sm" onClick={() => openUrl(m.url!)}>
                        <ExternalLink size={14} strokeWidth={1.5} />
                        {t("world.openCf")}
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
      )}

      {isDatapack && target && !worlds.length ? (
        <div className="note">{t("datapack.noWorldsNote")}</div>
      ) : rows.length === 0 && !loading ? (
        <div className="note">{t("discover.empty")}</div>
      ) : (
        <div className="list">
          {rows.map((row) => {
            return (
              // the whole row opens the project's page; its button installs
              <div key={keyOf(row)} className="list-row result open" role="button" tabIndex={0} onClick={() => openRow(row)}
                onKeyDown={(e) => e.key === "Enter" && e.target === e.currentTarget && openRow(row)}>
                {row.icon ? (
                  <img className="thumb" src={row.icon} alt="" loading="lazy" />
                ) : (
                  <div className="thumb"><Package size={20} strokeWidth={1.5} /></div>
                )}
                <div className="row-main">
                  <span className="row-title">
                    {row.title} <span className="muted" style={{ fontWeight: 400, fontSize: 13 }}>{t("discover.by", { a: row.author })}</span>
                  </span>
                  <span className="desc">{row.description}</span>
                  <span className="facts">
                    <span><Download size={14} strokeWidth={1.5} /><span className="num">{formatCount(t.lang, row.downloads)}</span></span>
                    {row.updated && <span><RefreshCw size={14} strokeWidth={1.5} />{formatRelative(t.lang, Date.parse(row.updated))}</span>}
                    {!isWorld && <span className="source">{row.source === "curseforge" ? "CurseForge" : "Modrinth"}</span>}
                    {/* its author allows downloads on CurseForge's site only: the install asks for it there */}
                    {row.blocked && <span><ExternalLink size={14} strokeWidth={1.5} />{t("world.byHand")}</span>}
                  </span>
                </div>
                <div className="row-side" onClick={(e) => e.stopPropagation()}>{actionFor(row)}</div>
              </div>
            );
          })}
        </div>
      )}
      <Pager page={page} pages={Math.ceil(total / PAGE)} busy={loading} onPage={search} />
    </div>
  );
}
