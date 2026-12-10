import { X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api, type Account, type Instance } from "../lib/api";

export function Dialog({ title, onClose, children, footer, width, sticky }: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  width?: number;
  /** a click outside does not close it: closing it would end work under way */
  sticky?: boolean;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <div className="overlay" onMouseDown={(e) => !sticky && e.target === e.currentTarget && onClose()}>
      <div className="dialog" style={width ? { width } : undefined} role="dialog" aria-label={title}>
        <div className="dialog-head">
          <h2>{title}</h2>
          <button className="btn ghost icon sm" onClick={onClose} aria-label="close">
            <X size={16} strokeWidth={1.5} />
          </button>
        </div>
        <div className="dialog-body">{children}</div>
        {footer && <div className="dialog-foot">{footer}</div>}
      </div>
    </div>
  );
}

export function Segmented<T extends string>({ value, options, onChange }: {
  value: T;
  options: { value: T; label: string; icon?: ReactNode; disabled?: boolean }[];
  onChange: (v: T) => void;
}) {
  return (
    <div className="segmented" role="tablist">
      {options.map((o) => (
        <button
          key={o.value}
          className={o.value === value ? "on" : ""}
          disabled={o.disabled}
          onClick={() => onChange(o.value)}
          role="tab"
          aria-selected={o.value === value}
        >
          {o.icon}
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Switch({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label?: string }) {
  return (
    <button
      className={`switch ${on ? "on" : ""}`}
      role="switch"
      aria-checked={on}
      aria-label={label}
      onClick={(e) => {
        e.stopPropagation();
        onChange(!on);
      }}
    />
  );
}

export function Progress({ done, total }: { done: number; total: number }) {
  if (total <= 0) {
    return (
      <div className="progress indeterminate">
        <div />
      </div>
    );
  }
  return (
    <div className="progress">
      <div style={{ transform: `scaleX(${Math.min(1, done / total)})` }} />
    </div>
  );
}

const LOADER_NAMES: Record<string, string> = {
  vanilla: "vanilla",
  fabric: "fabric",
  quilt: "quilt",
  forge: "forge",
  neoforge: "neoforge",
};

export const LOADER_LABELS: Record<string, string> = {
  vanilla: "Vanilla",
  fabric: "Fabric",
  quilt: "Quilt",
  forge: "Forge",
  neoforge: "NeoForge",
};

/** The signature detail: version and loader set in mono, e.g. `1.21.4 · fabric 0.16.9` */
export function VersionTag({ inst }: { inst: Pick<Instance, "mcVersion" | "loader" | "loaderVersion"> }) {
  return (
    <span className="tag">
      {inst.mcVersion}
      {inst.loader !== "vanilla" && (
        <>
          <span className="sep">·</span>
          {LOADER_NAMES[inst.loader]}
          {inst.loaderVersion ? ` ${inst.loaderVersion}` : ""}
        </>
      )}
    </span>
  );
}

/** Face from the player's skin, or the first letter for offline accounts. */
const defaultSkins = new Map<string, Promise<string | null>>();

/** The skin Minecraft itself would show: the account's own, else the game's default for that UUID. */
function useSkin(account: Account | null): string | null {
  const [skin, setSkin] = useState<string | null>(account?.skinUrl ?? null);
  useEffect(() => {
    if (!account) return setSkin(null);
    if (account.skinUrl) return setSkin(account.skinUrl);
    if (account.skinFile) return setSkin(convertFileSrc(account.skinFile));
    let p = defaultSkins.get(account.uuid);
    if (!p) defaultSkins.set(account.uuid, (p = api.defaultSkin(account.uuid).catch(() => null)));
    let alive = true;
    p.then((path) => alive && setSkin(path ? convertFileSrc(path) : null));
    return () => {
      alive = false;
    };
  }, [account?.uuid, account?.skinUrl, account?.skinFile]);
  return skin;
}

export function Avatar({ account, size = 32 }: { account: Account | null; size?: number }) {
  const skin = useSkin(account);
  const scale = size / 8;
  if (skin) {
    const bg = { backgroundImage: `url("${skin}")`, backgroundSize: `${64 * scale}px ${64 * scale}px` };
    return (
      <div className="avatar" style={{ width: size, height: size }}>
        <i style={{ ...bg, backgroundPosition: `-${8 * scale}px -${8 * scale}px` }} />
        <i style={{ ...bg, backgroundPosition: `-${40 * scale}px -${8 * scale}px` }} />
      </div>
    );
  }
  return (
    <div className="avatar" style={{ width: size, height: size, fontSize: size * 0.44 }}>
      {account ? account.name.slice(0, 1).toUpperCase() : "?"}
    </div>
  );
}
