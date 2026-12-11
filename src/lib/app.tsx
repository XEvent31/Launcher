import { createContext, useContext } from "react";
import type { Account, ContentKind, Crash, Instance, Settings, TaskEvent } from "./api";

/** What Discover can find: Modrinth content and modpacks, datapacks for one world, CurseForge worlds. */
export type DiscoverKind = ContentKind | "modpack" | "datapack" | "world";

export type Route =
  | { name: "home" }
  | { name: "discover"; target?: string; kind?: DiscoverKind; world?: string }
  | { name: "settings" };

export interface AppCtx {
  instances: Instance[];
  refreshInstances: () => Promise<void>;
  selected: string | null;
  select: (id: string) => void;
  accounts: Account[];
  setAccounts: (a: Account[]) => void;
  settings: Settings;
  saveSettings: (s: Settings) => Promise<void>;
  tasks: TaskEvent[];
  dismissTask: (id: string) => void;
  running: Set<string>;
  route: Route;
  go: (r: Route) => void;
  toast: (kind: "ok" | "error", text: string) => void;
  fail: (e: unknown) => void;
  openNew: () => void;
  openAccounts: () => void;
  /** bumps whenever installed content may have changed */
  contentRev: number;
  bumpContent: () => void;
  /** with `server`, the game joins it as soon as it is up */
  play: (id: string, server?: string | null, world?: string | null) => void;
  /** the last crash of each instance, until dismissed or played again */
  crashes: Map<string, Crash>;
  dismissCrash: (id: string) => void;
  /** looks for a newer Kerto; manual says the result even when there is none */
  checkUpdate: (manual: boolean) => Promise<void>;
}

export const AppContext = createContext<AppCtx>(null as unknown as AppCtx);
export const useApp = () => useContext(AppContext);

/** The install or launch running for an instance, shown in its Play bar. */
export function instanceTask(tasks: TaskEvent[], id: string): TaskEvent | undefined {
  return tasks.find((t) => t.instance === id && t.state === "running" && (t.title === "launch" || t.title === "install"));
}
