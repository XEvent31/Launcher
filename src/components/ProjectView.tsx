import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ArrowLeft, BookOpen, Bug, ChevronLeft, ChevronRight, Code, Download, ExternalLink, HandCoins, Heart, MessageCircle, Package,
  RefreshCw,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, errorCode, type ProjectPage } from "../lib/api";
import { useApp } from "../lib/app";
import { errorText, formatCount, formatRelative, useT, type Key } from "../lib/i18n";
import { hdUrl, sharpen, watchPictures } from "../lib/hd";
import { markdownToHtml, sanitize } from "../lib/markdown";

const LINK_ICONS: Record<ProjectPage["links"][number]["kind"], typeof Code> = {
  source: Code,
  issues: Bug,
  wiki: BookOpen,
  discord: MessageCircle,
  donate: HandCoins,
};

/** Relative links and pictures in a description point at the project's site. */
const SITE: Record<ProjectPage["source"], string> = {
  modrinth: "https://modrinth.com/",
  curseforge: "https://www.curseforge.com/",
};

/**
 * A project's own page inside the launcher: its pictures, description and
 * links, in place of the list it was opened from. `action` is what the list
 * offers for it (install, and so on); links open in the browser.
 */
export function ProjectView({ source, id, onBack, action }: {
  source: ProjectPage["source"];
  id: string;
  onBack: () => void;
  action?: ReactNode;
}) {
  const t = useT();
  const { settings } = useApp();
  const [page, setPage] = useState<ProjectPage | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setPage(null);
    setError(null);
    (source === "modrinth" ? api.mrProject(id) : api.cfProject(Number(id)))
      .then((p) => alive && setPage(p))
      .catch((e) => alive && setError(errorText(settings.language, errorCode(e))));
    return () => {
      alive = false;
    };
  }, [source, id, settings.language]);

  // back with Escape or the mouse's back button, as in a browser
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === "Escape" && !document.querySelector(".overlay") && onBack();
    const mouse = (e: MouseEvent) => e.button === 3 && onBack();
    window.addEventListener("keydown", key);
    window.addEventListener("mouseup", mouse);
    return () => {
      window.removeEventListener("keydown", key);
      window.removeEventListener("mouseup", mouse);
    };
  }, [onBack]);

  const html = useMemo(
    () => (page ? sanitize(page.bodyIsHtml ? page.body : markdownToHtml(page.body), SITE[page.source], t("project.video")) : ""),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [page],
  );

  // the description's pictures: crisp when enlarged, back to the given copy if the larger one fails
  const prose = useRef<HTMLDivElement>(null);
  useEffect(() => (prose.current ? watchPictures(prose.current) : undefined), [html]);

  // links in the description open in the browser, never in the launcher
  const follow = (e: React.MouseEvent) => {
    const a = (e.target as HTMLElement).closest("a");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("href");
    if (href) openUrl(href);
  };

  return (
    <div className="project">
      <div className="project-bar">
        <button className="btn ghost sm" onClick={onBack}>
          <ArrowLeft size={16} strokeWidth={1.5} />
          {t("project.back")}
        </button>
        <span className="spacer" />
        {page?.page && (
          <button className="btn ghost icon sm" title={t(source === "modrinth" ? "project.openModrinth" : "project.openCf")}
            aria-label={t(source === "modrinth" ? "project.openModrinth" : "project.openCf")} onClick={() => openUrl(page.page!)}>
            <ExternalLink size={16} strokeWidth={1.5} />
          </button>
        )}
        {action}
      </div>

      {error ? (
        <div className="note">{error}</div>
      ) : !page ? (
        <div className="project-loading">
          <div className="progress indeterminate"><div /></div>
        </div>
      ) : (
        <>
          <header className="project-head">
            {page.icon ? <img className="project-icon" src={page.icon} alt="" onLoad={(e) => sharpen(e.currentTarget)} /> : (
              <div className="project-icon"><Package size={28} strokeWidth={1.5} /></div>
            )}
            <div className="project-title">
              <h1>{page.title}</h1>
              {page.authors.length > 0 && <span className="muted">{t("discover.by", { a: page.authors.slice(0, 3).join(", ") })}</span>}
              {page.summary && <p>{page.summary}</p>}
              <span className="facts">
                <span><Download size={14} strokeWidth={1.5} /><span className="num">{formatCount(t.lang, page.downloads)}</span></span>
                {page.followers != null && (
                  <span><Heart size={14} strokeWidth={1.5} /><span className="num">{formatCount(t.lang, page.followers)}</span></span>
                )}
                {page.updated && <span><RefreshCw size={14} strokeWidth={1.5} />{formatRelative(t.lang, Date.parse(page.updated))}</span>}
              </span>
            </div>
          </header>

          {(page.categories.length > 0 || page.loaders.length > 0) && (
            <div className="project-tags">
              {[...new Set([...page.loaders, ...page.categories])].map((c) => <span key={c} className="tag muted">{c}</span>)}
            </div>
          )}

          {page.gallery.length > 0 && <Gallery shots={page.gallery} />}

          {html ? (
            <div className="prose" ref={prose} onClick={follow} dangerouslySetInnerHTML={{ __html: html }} />
          ) : (
            <div className="note">{t("project.noBody")}</div>
          )}

          {page.links.length > 0 && (
            <div className="project-links">
              {page.links.map((l) => {
                const Icon = LINK_ICONS[l.kind];
                return (
                  <button key={l.kind + l.url} className="btn sm" onClick={() => openUrl(l.url)}>
                    <Icon size={14} strokeWidth={1.5} />
                    {t(`project.link.${l.kind}` as Key)}
                  </button>
                );
              })}
            </div>
          )}
        </>
      )}
    </div>
  );
}

/** The project's pictures, one at a time, turned with the arrows (buttons or keys). */
function Gallery({ shots }: { shots: ProjectPage["gallery"] }) {
  const t = useT();
  const [i, setI] = useState(0);
  const n = shots.length;
  const go = (d: number) => setI((x) => (x + d + n) % n);
  const s = shots[Math.min(i, n - 1)];

  useEffect(() => {
    if (n < 2) return;
    const key = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement).closest("input, textarea, select");
      if (typing || document.querySelector(".overlay")) return;
      if (e.key === "ArrowLeft") go(-1);
      if (e.key === "ArrowRight") go(1);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [n]);

  return (
    <div className="gallery">
      <div className="gallery-stage">
        <SharpImage key={s.url} src={s.url} preview={s.preview} alt={s.title ?? ""} />
        {n > 1 && (
          <>
            <button className="gallery-arrow prev" aria-label={t("pager.prev")} onClick={() => go(-1)}>
              <ChevronLeft size={20} strokeWidth={1.5} />
            </button>
            <button className="gallery-arrow next" aria-label={t("pager.next")} onClick={() => go(1)}>
              <ChevronRight size={20} strokeWidth={1.5} />
            </button>
            <span className="gallery-count num">{i + 1} / {n}</span>
          </>
        )}
      </div>
      {(s.title || s.description) && (
        <div className="gallery-caption">
          {s.title && <b>{s.title}</b>}
          {s.description && <span>{s.description}</span>}
        </div>
      )}
      {n > 1 && (
        <div className="gallery-thumbs">
          {shots.map((x, j) => (
            <button key={x.url} className={j === i ? "on" : ""} aria-label={x.title ?? `${j + 1}`} onClick={() => setI(j)}>
              <img src={x.thumb} alt="" loading="lazy" />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * A picture shown from a smaller copy at once, swapped for the largest one
 * when that has loaded; if it never does, the smaller copy stays. Drawn crisp
 * when shown well above its own size.
 */
function SharpImage({ src, preview, alt }: { src: string; preview: string; alt: string }) {
  const best = hdUrl(src);
  const [shown, setShown] = useState(preview || best);
  useEffect(() => {
    setShown(preview || best);
    if (!preview || preview === best) return;
    const full = new Image();
    full.onload = () => setShown(best);
    full.src = best;
    return () => {
      full.onload = null;
    };
  }, [best, preview]);
  const img = useRef<HTMLImageElement>(null);
  // shown at another size when the window changes
  useEffect(() => {
    if (!img.current) return;
    const el = img.current;
    const resized = new ResizeObserver(() => el.complete && sharpen(el));
    resized.observe(el);
    return () => resized.disconnect();
  }, []);
  return <img ref={img} src={shown} alt={alt} onLoad={(e) => sharpen(e.currentTarget)} />;
}

/** Pages of results, turned with arrows. */
export function Pager({ page, pages, busy, onPage }: { page: number; pages: number; busy?: boolean; onPage: (p: number) => void }) {
  const t = useT();
  if (pages < 2) return null;
  return (
    <div className="pager">
      <button className="btn icon" disabled={busy || page === 0} aria-label={t("pager.prev")} title={t("pager.prev")} onClick={() => onPage(page - 1)}>
        <ChevronLeft size={16} strokeWidth={1.5} />
      </button>
      <span className="num">{t("pager.page", { n: page + 1, m: pages })}</span>
      <button className="btn icon" disabled={busy || page >= pages - 1} aria-label={t("pager.next")} title={t("pager.next")} onClick={() => onPage(page + 1)}>
        <ChevronRight size={16} strokeWidth={1.5} />
      </button>
    </div>
  );
}
