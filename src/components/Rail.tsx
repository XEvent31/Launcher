import { Compass, Plus, Settings as SettingsIcon, UserPlus } from "lucide-react";
import { useState } from "react";
import type { Instance } from "../lib/api";
import { instanceTask, useApp } from "../lib/app";
import { useT } from "../lib/i18n";
import { LoaderIcon } from "./LoaderIcon";
import { Avatar } from "./ui";

export function InstanceThumb({ inst }: { inst: Instance }) {
  if (inst.iconUrl) return <img src={inst.iconUrl} alt="" />;
  return (
    <span className="tile-icon">
      <LoaderIcon loader={inst.loader} size={32} />
    </span>
  );
}

/** Narrow strip on the left: one tile per instance, then Discover and Settings. */
export function Rail() {
  const { instances, selected, select, route, go, openNew, running, tasks, accounts, openAccounts } = useApp();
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
      <div className="rail-list">
        {instances.map((i) => (
          <button
            key={i.id}
            className={`tile ${route.name === "home" && selected === i.id ? "on" : ""}`}
            aria-label={i.name}
            {...hover(i.name)}
            onClick={() => {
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
