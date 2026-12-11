import { ChevronDown, ChevronRight, Compass, Plus, Settings as SettingsIcon, UserPlus } from "lucide-react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { api, type Instance } from "../lib/api";
import { instanceTask, useApp } from "../lib/app";
import { useT } from "../lib/i18n";
import { LoaderIcon } from "./LoaderIcon";
import { Avatar } from "./ui";

export function InstanceThumb({ inst }: { inst: Instance }) {
  if (inst.icon) return <img src={convertFileSrc(inst.icon)} alt="" />;
  if (inst.iconUrl) return <img src={inst.iconUrl} alt="" />;
  return (
    <span className="tile-icon">
      <LoaderIcon loader={inst.loader} size={32} />
    </span>
  );
}

/** A tile being dragged to another place in the rail. */
interface Drag {
  id: string;
  pointer: number;
  startY: number;
  /** the list's scroll when the drag started: it scrolls by itself near its ends */
  startScroll: number;
  /** where the pointer is now */
  y: number;
  from: number;
  /** the tile's group, and its order when the drag started */
  group: string | null;
  base: string[];
  /** distance between two tiles, measured when the drag starts */
  slot: number;
  /** the pointer has moved far enough to count as a drag */
  started: boolean;
  /** the order so far */
  order: string[] | null;
}

/** How close to the list's top or bottom the pointer scrolls it, and how fast. */
const EDGE = 40;
const MAX_SPEED = 12;

/** The rail's sections: instances without a group first, then each group in
 *  the order its first instance comes. */
function sections(list: Instance[]): { name: string | null; items: Instance[] }[] {
  const out: { name: string | null; items: Instance[] }[] = [{ name: null, items: [] }];
  for (const i of list) {
    const name = i.group?.trim() || null;
    let s = out.find((x) => x.name === name);
    if (!s) out.push((s = { name, items: [] }));
    s.items.push(i);
  }
  return out;
}

const CLOSED_KEY = "kerto.closedGroups";

/** Narrow strip on the left: one tile per instance, then Discover and Settings.
 *  Tiles are dragged up and down to put them in another order. */
export function Rail() {
  const { instances, selected, select, route, go, openNew, running, tasks, accounts, openAccounts, refreshInstances, fail } = useApp();
  const drag = useRef<Drag | null>(null);
  // what the drag shows: the order so far and how far the tile has moved
  const [view, setView] = useState<{ id: string; group: string | null; from: number; slot: number; order: string[]; dy: number } | null>(null);
  const [closed, setClosed] = useState<Set<string>>(() => {
    try {
      return new Set(JSON.parse(localStorage.getItem(CLOSED_KEY) ?? "[]"));
    } catch {
      return new Set();
    }
  });
  const toggleGroup = (name: string) => setClosed((c) => {
    const n = new Set(c);
    if (!n.delete(name)) n.add(name);
    localStorage.setItem(CLOSED_KEY, JSON.stringify([...n]));
    return n;
  });
  const frame = useRef(0);
  // a drag ends with a click on the tile: that click is not a selection
  const dragged = useRef(false);
  const list = useRef<HTMLDivElement>(null);
  // the order just dropped, shown until the saved list comes back
  const [dropped, setDropped] = useState<string[] | null>(null);
  useEffect(() => setDropped(null), [instances]);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);
  const inOrder = dropped ? dropped.map((id) => instances.find((i) => i.id === id)!).filter(Boolean) : instances;
  const groups = sections(inOrder).map((s) =>
    view && view.group === s.name
      ? { ...s, items: view.order.map((id) => s.items.find((i) => i.id === id)!).filter(Boolean) }
      : s,
  );

  /** The order and offset for where the pointer is, counting what the list has scrolled. */
  const step = () => {
    const d = drag.current;
    const el = list.current;
    if (!d || !el) return;
    const moved = d.y - d.startY + (el.scrollTop - d.startScroll);
    const ids = d.base.slice();
    const to = Math.max(0, Math.min(ids.length - 1, d.from + Math.round(moved / d.slot)));
    ids.splice(d.from, 1);
    ids.splice(to, 0, d.id);
    d.order = ids;
    setView({ id: d.id, group: d.group, from: d.from, slot: d.slot, order: ids, dy: moved });
  };

  /** Scrolls the list while the pointer stays near its top or bottom. */
  const scrollLoop = () => {
    const d = drag.current;
    const el = list.current;
    if (!d?.started || !el) return;
    const r = el.getBoundingClientRect();
    const depth = d.y < r.top + EDGE ? d.y - (r.top + EDGE) : d.y > r.bottom - EDGE ? d.y - (r.bottom - EDGE) : 0;
    const speed = Math.max(-MAX_SPEED, Math.min(MAX_SPEED, (depth / EDGE) * MAX_SPEED));
    if (speed) {
      const before = el.scrollTop;
      el.scrollTop += speed;
      if (el.scrollTop !== before) step();
    }
    frame.current = requestAnimationFrame(scrollLoop);
  };

  const endDrag = () => {
    cancelAnimationFrame(frame.current);
    drag.current = null;
    setView(null);
  };
  const active = accounts.find((a) => a.active) ?? null;
  const t = useT();
  const [tip, setTip] = useState<{ text: string; y: number } | null>(null);
  const hover = (text: string) => ({
    onMouseEnter: (e: React.MouseEvent<HTMLElement>) => {
      const r = e.currentTarget.getBoundingClientRect();
      setTip({ text, y: r.top + r.height / 2 });
    },
    onMouseLeave: () => setTip(null),
  });

  return (
    <nav className="rail">
      <button
        className={`rail-account ${active ? "" : "empty"}`}
        aria-label={active ? active.name : t("accounts.add")}
        {...hover(active ? active.name : t("accounts.add"))}
        onClick={() => {
          setTip(null);
          openAccounts();
        }}
      >
        {active ? <Avatar account={active} size={40} /> : <UserPlus size={18} strokeWidth={1.5} />}
      </button>
      <div className="rail-list" ref={list}>
        {groups.map((section) => {
          const open = section.name === null || !closed.has(section.name);
          if (!section.items.length) return null;
          return (
            <div className="rail-section" key={section.name ?? ""}>
              {section.name !== null && (
                <button className="rail-group" aria-expanded={open} aria-label={section.name}
                  {...(view ? {} : hover(section.name))} onClick={() => toggleGroup(section.name!)}>
                  {open ? <ChevronDown size={12} strokeWidth={1.5} /> : <ChevronRight size={12} strokeWidth={1.5} />}
                  <span>{section.name}</span>
                </button>
              )}
              {open && section.items.map((i, index) => (
              <button
                key={i.id}
                className={`tile ${route.name === "home" && selected === i.id ? "on" : ""} ${view?.id === i.id ? "dragging" : ""}`}
                // the dragged tile follows the pointer from the slot it is in now
                style={view?.id === i.id ? { transform: `translateY(${view.dy - (index - view.from) * view.slot}px)` } : undefined}
                aria-label={i.name}
                {...(view ? {} : hover(i.name))}
                onPointerDown={(e) => {
                  dragged.current = false;
                  if (e.button !== 0 || section.items.length < 2 || !list.current) return;
                  const tiles = e.currentTarget.parentElement!.querySelectorAll<HTMLElement>(".tile:not(.add)");
                  const slot = tiles.length > 1 ? tiles[1].offsetTop - tiles[0].offsetTop : 56;
                  e.currentTarget.setPointerCapture(e.pointerId);
                  drag.current = {
                    id: i.id, pointer: e.pointerId, startY: e.clientY, startScroll: list.current.scrollTop, y: e.clientY,
                    from: index, group: section.name, base: section.items.map((x) => x.id), slot, started: false, order: null,
                  };
                }}
                onPointerMove={(e) => {
                  const d = drag.current;
                  if (!d || d.pointer !== e.pointerId) return;
                  d.y = e.clientY;
                  if (!d.started) {
                    if (Math.abs(d.y - d.startY) < 5) return;
                    d.started = true;
                    setTip(null);
                    frame.current = requestAnimationFrame(scrollLoop);
                  }
                  step();
                }}
                onPointerUp={(e) => {
                  const d = drag.current;
                  if (!d || d.pointer !== e.pointerId) return;
                  const moved = d.started ? d.order : null;
                  endDrag();
                  if (!moved) return;
                  dragged.current = true;
                  if (moved.join() !== d.base.join()) {
                    // the group's new order, the other sections as they are
                    const order = groups.flatMap((g) => (g.name === d.group ? moved : g.items.map((x) => x.id)));
                    setDropped(order);
                    api.reorderInstances(order).then(refreshInstances).catch((err) => {
                      setDropped(null);
                      fail(err);
                    });
                  }
                }}
                onPointerCancel={endDrag}
                onClick={() => {
                  if (dragged.current) {
                    dragged.current = false;
                    return;
                  }
                  select(i.id);
                  go({ name: "home" });
                }}
              >
                <span className="tile-art">
                  <InstanceThumb inst={i} />
                </span>
                {running.has(i.id) && <span className="tile-dot" />}
                {instanceTask(tasks, i.id) && <span className="tile-busy" />}
              </button>
            ))}
            </div>
          );
        })}
        <button className="tile add" aria-label={t("library.new")} {...hover(t("library.new"))} onClick={openNew}>
          <Plus size={18} strokeWidth={1.5} />
        </button>
      </div>
      <div className="rail-foot">
        <button className={`rail-btn ${route.name === "discover" ? "on" : ""}`} aria-label={t("nav.discover")}
          {...hover(t("nav.discover"))} onClick={() => go({ name: "discover" })}>
          <Compass size={20} strokeWidth={1.5} />
        </button>
        <button className={`rail-btn ${route.name === "settings" ? "on" : ""}`} aria-label={t("nav.settings")}
          {...hover(t("nav.settings"))} onClick={() => go({ name: "settings" })}>
          <SettingsIcon size={20} strokeWidth={1.5} />
        </button>
      </div>
      {tip && (
        <div className="tooltip" style={{ top: tip.y }}>
          {tip.text}
        </div>
      )}
    </nav>
  );
}
