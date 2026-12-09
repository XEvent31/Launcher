import { invoke } from "@tauri-apps/api/core";

export type Loader = "vanilla" | "fabric" | "quilt" | "forge" | "neoforge";

export interface Instance {
  id: string;
  name: string;
  mcVersion: string;
  loader: Loader;
  loaderVersion: string | null;
  versionId: string | null;
  created: number;
  lastPlayed: number | null;
  playTime: number;
  memoryMb: number | null;
  javaPath: string | null;
  jvmArgs: string | null;
  width: number | null;
  height: number | null;
  group: string | null;
  iconUrl: string | null;
  modpack: { projectId: string; versionId: string; title: string } | null;
}

export interface Settings {
  language: "tr" | "en";
  msClientId: string;
  memoryMb: number;
  jvmArgs: string;
  concurrency: number;
  width: number;
  height: number;
  showSnapshots: boolean;
  curseforgeKey: string;
  background: string;
  backgroundImage: string | null;
}

export interface Account {
  uuid: string;
  name: string;
  kind: "msa" | "offline";
  skinUrl: string | null;
  /** an offline account's own skin, a local file */
  skinFile: string | null;
  active: boolean;
}

export interface Cape {
  id: string;
  alias: string;
  file: string;
}

/** Local skin and cape files of an account, for the 3D view. */
export interface Look {
  skin: string | null;
  slim: boolean;
  cape: string | null;
  /** the cape a Microsoft account shows in game */
  capeId: string | null;
  /** every cape a Microsoft account owns */
  capes: Cape[];
  /** the last known look, served at once: a fresh one may differ */
  cached: boolean;
  /** skins the account wore before, newest first */
  recent: { file: string; slim: boolean }[];
}

export interface McVersion {
  id: string;
  kind: string;
  released: string;
}

export interface LoaderVersion {
  version: string;
  stable: boolean;
}

export interface ContentItem {
  file: string;
  enabled: boolean;
  size: number;
  meta: {
    projectId: string;
    versionId: string;
    title: string;
    versionNumber: string;
    iconUrl: string | null;
    sha1: string;
    url: string | null;
  } | null;
}

export interface Update {
  file: string;
  title: string;
  from: string;
  to: string;
}

export interface World {
  folder: string;
  name: string;
  lastPlayed: number;
  icon: string | null;
}

export interface TaskEvent {
  id: string;
  instance: string | null;
  title: string;
  stage: string;
  done: number;
  total: number;
  state: "running" | "done" | "error";
  error: string | null;
}

export interface SearchHit {
  project_id: string;
  project_type: string;
  slug: string;
  title: string;
  description: string;
  author: string;
  downloads: number;
  icon_url: string | null;
  date_modified: string;
  categories: string[];
}

export interface SearchResult {
  hits: SearchHit[];
  offset: number;
  limit: number;
  total_hits: number;
}

export type ContentKind = "mod" | "resourcepack" | "shader";

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
  dataDir: () => invoke<string>("data_dir"),

  mcVersions: () => invoke<McVersion[]>("mc_versions"),
  loaderVersions: (loader: Loader, mc: string) => invoke<LoaderVersion[]>("loader_versions", { loader, mc }),

  listInstances: () => invoke<Instance[]>("list_instances"),
  createInstance: (name: string, mcVersion: string, loader: Loader, loaderVersion: string | null) =>
    invoke<Instance>("create_instance", { name, mcVersion, loader, loaderVersion }),
  updateInstance: (instance: Instance) => invoke<void>("update_instance", { instance }),
  deleteInstance: (id: string) => invoke<void>("delete_instance", { id }),
  instanceDir: (id: string) => invoke<string>("instance_dir", { id }),
  screenshots: (id: string) => invoke<string[]>("instance_screenshots", { id }),

  listContent: (id: string, kind: ContentKind) => invoke<ContentItem[]>("list_content", { id, kind }),
  toggleContent: (id: string, kind: ContentKind, file: string, enabled: boolean) =>
    invoke<void>("toggle_content", { id, kind, file, enabled }),
  deleteContent: (id: string, kind: ContentKind, file: string) => invoke<void>("delete_content", { id, kind, file }),

  launch: (id: string) => invoke<void>("launch_instance", { id }),
  kill: (id: string) => invoke<void>("kill_instance", { id }),
  running: () => invoke<string[]>("running_instances"),
  logs: (id: string) => invoke<string[]>("instance_logs", { id }),

  accounts: () => invoke<Account[]>("list_accounts"),
  addOffline: (name: string) => invoke<Account[]>("add_offline_account", { name }),
  msLogin: () => invoke<Account[]>("ms_login"),
  msCancel: () => invoke<void>("ms_login_cancel"),
  accountLook: (uuid: string, fresh = false) => invoke<Look>("account_look", { uuid, fresh }),
  /** checks a picked PNG and copies it for the preview; `slim` tells a skin's arm model */
  pickTexture: (path: string, kind: "skin" | "cape") =>
    invoke<{ file: string; slim: boolean | null }>("pick_texture", { path, kind }),
  saveLook: (uuid: string, skin: string | null, slim: boolean, setCape: boolean, cape: string | null) =>
    invoke<{ accounts: Account[]; look: Look | null }>("save_look", { uuid, skin, slim, setCape, cape }),
  setActive: (uuid: string) => invoke<Account[]>("set_active_account", { uuid }),
  removeAccount: (uuid: string) => invoke<Account[]>("remove_account", { uuid }),

  search: (q: {
    query: string;
    projectType: string;
    gameVersion: string | null;
    loader: string | null;
    offset: number;
    sort: string;
  }) => invoke<SearchResult>("mr_search", q),
  install: (instanceId: string, projectId: string, projectType: string, title: string) =>
    invoke<string[]>("mr_install", { instanceId, projectId, projectType, title }),
  installModpack: (projectId: string, title: string) => invoke<Instance>("mr_install_modpack", { projectId, title }),
  importMrpack: (path: string) => invoke<Instance>("import_mrpack", { path }),

  duplicate: (id: string, name: string) => invoke<Instance>("duplicate_instance", { id, name }),
  changeVersion: (id: string, mcVersion: string, loader: Loader, loaderVersion: string | null) =>
    invoke<Instance>("change_instance_version", { id, mcVersion, loader, loaderVersion }),
  exportMrpack: (id: string, path: string) => invoke<void>("export_mrpack", { id, path }),
  checkUpdates: (id: string, kind: ContentKind) => invoke<Update[]>("check_updates", { id, kind }),
  updateContent: (id: string, kind: ContentKind, files: string[]) =>
    invoke<number>("update_content", { id, kind, files }),
  worlds: (id: string) => invoke<World[]>("list_worlds", { id }),
  deleteWorld: (id: string, folder: string) => invoke<void>("delete_world", { id, folder }),
  defaultSkin: (uuid: string) => invoke<string | null>("default_skin", { uuid }),
  panorama: (mcVersion: string | null) => invoke<string[]>("panorama", { mcVersion }),
  setBackgroundImage: (path: string) => invoke<string>("set_background_image", { path }),
  addFiles: (id: string, paths: string[]) => invoke<string[]>("add_files", { id, paths }),
};

export function errorCode(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}
