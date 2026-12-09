import { Download, Package, RefreshCw, Search, Check, Plus } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { api, type ContentKind, type SearchHit } from "../lib/api";
import { useApp } from "../lib/app";
import { formatCount, formatRelative, useT } from "../lib/i18n";
import { LOADER_LABELS, Segmented } from "./ui";

type Kind = ContentKind | "modpack";
const SORTS = ["relevance", "downloads", "follows", "newest", "updated"] as const;

export function Discover({ target: initialTarget, kind: initialKind }: { target?: string; kind?: Kind }) {
  const { instances, fail, toast, refreshInstances, go, contentRev, selected, select } = useApp();
  const t = useT();
  const [kind, setKind] = useState<Kind>(initialKind ?? "mod");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<(typeof SORTS)[number]>("relevance");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [installing, setInstalling] = useState<Set<string>>(new Set());
  const [installed, setInstalled] = useState<Set<string>>(new Set());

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

  // what the target already has, to mark results as installed
  useEffect(() => {
    if (!target || !usesTarget) return setInstalled(new Set());
    api.listContent(target.id, kind as ContentKind)
      .then((items) => setInstalled(new Set(items.map((i) => i.meta?.projectId).filter(Boolean) as string[])))
      .catch(() => setInstalled(new Set()));
  }, [target?.id, kind, usesTarget, contentRev]);

  const search = async (offset: number) => {
    setLoading(true);
    try {
      const r = await api.search({
        query,
        projectType: kind,
        gameVersion: usesTarget && target ? target.mcVersion : null,
        loader: usesTarget && target ? target.loader : null,
        offset,
        sort,
      });
      setHits((prev) => (offset === 0 ? r.hits : prev.concat(r.hits)));
      setTotal(r.total_hits);
    } catch (e) {
      fail(e);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    const h = setTimeout(() => search(0), 250);
    return () => clearTimeout(h);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, kind, sort, target?.id]);

  const install = async (hit: SearchHit) => {
    setInstalling((s) => new Set(s).add(hit.project_id));
    try {
      if (kind === "modpack") {
        const inst = await api.installModpack(hit.project_id, hit.title);
        await refreshInstances();
        select(inst.id);
        go({ name: "home" });
      } else {
        if (!target) return toast("error", t("discover.needTarget"));
        const titles = await api.install(target.id, hit.project_id, kind, hit.title);
        setInstalled((s) => new Set(s).add(hit.project_id));
        toast("ok", t("discover.added", { t: titles.join(", ") }));
      }
    } catch (e) {
      fail(e);
    } finally {
      setInstalling((s) => {
        const n = new Set(s);
        n.delete(hit.project_id);
        return n;
      });
    }
  };

  const modTargets = kind === "mod" ? instances.filter((i) => i.loader !== "vanilla") : instances;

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
              {modTargets.map((i) => (
                <option key={i.id} value={i.id}>
                  {i.name} · {i.mcVersion} {i.loader !== "vanilla" ? LOADER_LABELS[i.loader] : ""}
                </option>
              ))}
            </select>
          </div>
        )}
      </div>

      <div className="filters">
        <Segmented
          value={kind}
          onChange={setKind}
          options={[
            { value: "mod", label: t("kind.mod") },
            { value: "modpack", label: t("kind.modpack") },
            { value: "resourcepack", label: t("kind.resourcepack") },
            { value: "shader", label: t("kind.shader") },
          ]}
        />
        <div className="search">
          <Search size={16} strokeWidth={1.5} />
          <input className="input" placeholder={t("discover.search")} value={query} onChange={(e) => setQuery(e.target.value)} autoFocus />
        </div>
        <select className="select" style={{ width: 160 }} value={sort} onChange={(e) => setSort(e.target.value as never)}>
          {SORTS.map((s) => (
            <option key={s} value={s}>{t(`discover.sort.${s}`)}</option>
          ))}
        </select>
      </div>
      {usesTarget && target && (
        <div className="filter-note">
          {t("discover.filtered", { v: target.mcVersion, l: LOADER_LABELS[target.loader] })}
        </div>
      )}

      {hits.length === 0 && !loading ? (
        <div className="note">{t("discover.empty")}</div>
      ) : (
        <div className="list">
          {hits.map((hit) => {
            const busy = installing.has(hit.project_id);
            const has = installed.has(hit.project_id);
            return (
              <div key={hit.project_id} className="list-row result">
                {hit.icon_url ? (
                  <img className="thumb" src={hit.icon_url} alt="" loading="lazy" />
                ) : (
                  <div className="thumb"><Package size={20} strokeWidth={1.5} /></div>
                )}
                <div className="row-main">
                  <span className="row-title">
                    {hit.title} <span className="muted" style={{ fontWeight: 400, fontSize: 13 }}>{t("discover.by", { a: hit.author })}</span>
                  </span>
                  <span className="desc">{hit.description}</span>
                  <span className="facts">
                    <span><Download size={14} strokeWidth={1.5} /><span className="num">{formatCount(t.lang, hit.downloads)}</span></span>
                    <span><RefreshCw size={14} strokeWidth={1.5} />{formatRelative(t.lang, Date.parse(hit.date_modified))}</span>
                  </span>
                </div>
                <div className="row-side">
                  {kind === "modpack" ? (
                    <button className="btn" disabled={busy} onClick={() => install(hit)}>
                      <Plus size={16} strokeWidth={1.5} />
                      {busy ? t("discover.installing") : t("discover.newInstance")}
                    </button>
                  ) : has ? (
                    <button className="btn ghost" disabled>
                      <Check size={16} strokeWidth={1.5} />
                      {t("discover.installed")}
                    </button>
                  ) : (
                    <button className="btn" disabled={busy || !target} onClick={() => install(hit)}>
                      <Download size={16} strokeWidth={1.5} />
                      {busy ? t("discover.installing") : t("discover.install")}
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
      {hits.length < total && (
        <div style={{ display: "flex", justifyContent: "center", marginTop: 16 }}>
          <button className="btn" disabled={loading} onClick={() => search(hits.length)}>{t("more")}</button>
        </div>
      )}
    </div>
  );
}
