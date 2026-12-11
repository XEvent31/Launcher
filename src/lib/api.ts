import { invoke } from "@tauri-apps/api/core";
import type { Lang } from "./i18n";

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
  /** the pack it was made from; source "curseforge", else Modrinth */
  modpack: { source?: string; projectId: string; versionId: string; title: string } | null;
  /** a picture of the user's own, as a path on disk */
  icon: string | null;
  /** null follows the global setting */
  fullscreen: boolean | null;
  preLaunch: string | null;
  wrapper: string | null;
  postExit: string | null;
  /** KEY=VALUE lines */
  env: string | null;
}

/** How a server answered: offline when it did not. */
export interface ServerStatus {
  online: boolean;
  motd: string;
  players: number | null;
  maxPlayers: number | null;
  version: string;
  pingMs: number | null;
  icon: string | null;
}

/** Whether a Minecraft version can open a world or server straight from the
 *  launcher (quick play, 1.20 and later). Keep in step with servers.rs. */
export function canQuickPlay(mc: string): boolean {
  const [a, b] = mc.split(/[.\- ]/).map((p) => Number.parseInt(p, 10));
  if (a === 1) return Number.isFinite(b) && b >= 20;
  if (Number.isFinite(a) && /^\d+(\.|$)/.test(mc)) return true;
  const year = Number.parseInt(mc.split("w")[0], 10);
  return Number.isFinite(year) && year >= 23;
}

/** An instance another launcher has. */
export interface FoundInstance {
  source: "prism" | "curseforge" | "modrinth" | "atlauncher" | "gdlauncher";
  name: string;
  mcVersion: string;
  loader: Loader;
  loaderVersion: string | null;
  gameDir: string;
  memoryMb: number | null;
}

export interface Settings {
  language: Lang;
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
  /** seconds each screenshot of the screenshot backdrop stays; 0 = only by hand */
  slideSeconds: number;
  /** show the game's log on a second screen while it runs */
  logWindow: boolean;
  optimize: boolean;
  minimizeOnLaunch: boolean;
  /** back up the worlds played in a session when the game closes */
  autoBackup: boolean;
  /** show the game being played on the Discord profile */
  discord: boolean;
  /** start games fullscreen unless an instance says otherwise */
  fullscreen: boolean;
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
    /** the CurseForge project, for content from CurseForge */
    cfId?: number | null;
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

/** A zip of one world under the instance's backups folder. */
export interface Backup {
  /** the world's folder under saves/ */
  world: string;
  file: string;
  created: number;
  size: number;
  /** auto: made when the game closed; restore: the world as it was before a restore */
  kind: "manual" | "auto" | "restore";
}

/** Why the game crashed, read from its log and crash report. */
export interface Crash {
  code: "java" | "memoryReserve" | "memory" | "missingDep" | "wrongMc" | "outdated" | "incompatible" | "duplicate" | "mixin" | "gpu" | "report" | "unknown";
  /** ids to install for missingDep, mod names otherwise */
  mods: string[];
  /** the Java version needed, or the crash report's description */
  detail: string | null;
  exitCode: number | null;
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

/** A CurseForge world in the search results. */
export interface WorldHit {
  id: string;
  title: string;
  author: string;
  description: string;
  icon: string | null;
  downloads: number;
  updated: string;
  url: string | null;
  /** the author allows no downloads outside CurseForge */
  blocked: boolean;
}

/** What installing a world did: its folder, what came with it, and what could not. */
export interface WorldInstall {
  world: string;
  installed: string[];
  missing: { name: string; url: string | null; reason: "blocked" | "no_file" | "needs_loader" | "unsupported" }[];
  /** set when the world went into an instance other than the one asked for, as it was */
  instance: Instance | null;
  change: "changed" | "created" | null;
}

/** A server in an instance's list, as the game keeps it. */
export interface Server {
  name: string;
  address: string;
  /** the server's picture as a data URL, when the game has pinged it */
  icon: string | null;
}

/** One of Discover's results, from Modrinth or CurseForge. */
export interface DiscoverHit {
  source: "modrinth" | "curseforge";
  id: string;
  title: string;
  author: string;
  description: string;
  icon: string | null;
  downloads: number;
  updated: string;
  url: string | null;
  blocked: boolean;
}

/** A modpack's newest version, and whether the instance has it already. */
export interface PackLatest {
  versionId: string;
  name: string;
  current: boolean;
}

/** A CurseForge modpack made into an instance, and the files it could not get. */
export interface PackInstall {
  instance: Instance;
  missing: WorldInstall["missing"];
}

/** Files the user downloads on CurseForge's site, which the launcher takes from the downloads folder. */
export interface ManualDownload {
  id: string;
  title: string;
  /** the folder being watched, empty when the system has none */
  folder: string;
  files: { fileId: number; project: string; fileName: string; page: string | null; required: boolean; found: boolean }[];
  done: boolean;
}

/** A project's page, from Modrinth or CurseForge. */
/** One line of a game's log; `n` tells lines apart, `kind` colours it. */
export interface LogLine {
  n: number;
  text: string;
  kind: "" | "meta" | "error" | "warn";
}

export interface ProjectPage {
  source: "modrinth" | "curseforge";
  id: string;
  title: string;
  summary: string;
  /** the long description as clean HTML, made in Rust (describe.rs) */
  html: string;
  icon: string | null;
  authors: string[];
  downloads: number;
  followers: number | null;
  updated: string;
  categories: string[];
  loaders: string[];
  /** url is the largest copy, preview a smaller one shown while it loads */
  gallery: { url: string; preview: string; thumb: string; title: string | null; description: string | null }[];
  links: { kind: "source" | "issues" | "wiki" | "discord" | "donate"; url: string }[];
  page: string | null;
}

export interface SearchResult {
  hits: SearchHit[];
  offset: number;
  limit: number;
  total_hits: number;
}

export type ContentKind = "mod" | "resourcepack" | "shader";
export type InstanceFolder = "" | "mods" | "resourcepacks" | "shaderpacks" | "screenshots" | "saves" | "config";

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
  dataDir: () => invoke<string>("data_dir"),

  mcVersions: () => invoke<McVersion[]>("mc_versions"),
  loaderVersions: (loader: Loader, mc: string) => invoke<LoaderVersion[]>("loader_versions", { loader, mc }),

  listInstances: () => invoke<Instance[]>("list_instances"),
  reorderInstances: (ids: string[]) => invoke<void>("reorder_instances", { ids }),
  createInstance: (name: string, mcVersion: string, loader: Loader, loaderVersion: string | null) =>
    invoke<Instance>("create_instance", { name, mcVersion, loader, loaderVersion }),
  updateInstance: (instance: Instance) => invoke<void>("update_instance", { instance }),
  deleteInstance: (id: string) => invoke<void>("delete_instance", { id }),
  instanceDir: (id: string) => invoke<string>("instance_dir", { id }),
  /** an instance folder by name ("" for the instance itself), made if missing */
  instanceFolder: (id: string, sub: InstanceFolder) => invoke<string>("instance_folder", { id, sub }),
  screenshots: (id: string) => invoke<string[]>("instance_screenshots", { id }),

  listContent: (id: string, kind: ContentKind) => invoke<ContentItem[]>("list_content", { id, kind }),
  toggleContent: (id: string, kind: ContentKind, file: string, enabled: boolean) =>
    invoke<void>("toggle_content", { id, kind, file, enabled }),
  deleteContent: (id: string, kind: ContentKind, file: string) => invoke<void>("delete_content", { id, kind, file }),

  /** with `server`, the game joins it as soon as it is up */
  launch: (id: string, server: string | null = null, world: string | null = null) =>
    invoke<void>("launch_instance", { id, server, world }),
  serverStatus: (address: string) => invoke<ServerStatus>("server_status", { address }),
  servers: (id: string) => invoke<Server[]>("list_servers", { id }),
  addServer: (id: string, name: string, address: string) => invoke<void>("add_server", { id, name, address }),
  removeServer: (id: string, address: string) => invoke<void>("remove_server", { id, address }),
  deleteScreenshot: (id: string, path: string) => invoke<void>("delete_screenshot", { id, path }),
  copyScreenshot: (id: string, path: string) => invoke<void>("copy_screenshot", { id, path }),
  kill: (id: string) => invoke<void>("kill_instance", { id }),
  running: () => invoke<string[]>("running_instances"),
  logs: (id: string) => invoke<LogLine[]>("instance_logs", { id }),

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
    category?: string | null;
  }) => invoke<SearchResult>("mr_search", q),
  discover: (q: {
    query: string;
    kind: string;
    gameVersion: string | null;
    loader: string | null;
    page: number;
    sort: string;
    category: string | null;
  }) => invoke<{ hits: DiscoverHit[]; pages: number }>("discover_search", q),
  cfInstall: (instanceId: string, modId: number, title: string) =>
    invoke<{ installed: string[]; missing: WorldInstall["missing"] }>("cf_install", { instanceId, modId, title }),
  cfInstallModpack: (modId: number, title: string) => invoke<PackInstall>("cf_install_modpack", { modId, title }),
  modpackLatest: (id: string) => invoke<PackLatest>("modpack_latest", { id }),
  updateModpack: (id: string) =>
    invoke<{ instance: Instance; missing: WorldInstall["missing"]; version: string }>("update_modpack", { id }),
  exportCfPack: (id: string, path: string) => invoke<void>("export_cf_pack", { id, path }),
  categories: (projectType: string) => invoke<string[]>("mr_categories", { projectType }),
  install: (instanceId: string, projectId: string, projectType: string, title: string) =>
    invoke<string[]>("mr_install", { instanceId, projectId, projectType, title }),
  installModpack: (projectId: string, title: string) => invoke<Instance>("mr_install_modpack", { projectId, title }),
  installDatapack: (instanceId: string, world: string, projectId: string, title: string) =>
    invoke<string>("mr_install_datapack", { instanceId, world, projectId, title }),
  mrProject: (id: string) => invoke<ProjectPage>("mr_project", { id }),
  cfProject: (id: number) => invoke<ProjectPage>("cf_project", { id }),
  cfSearchWorlds: (query: string, gameVersion: string | null, offset: number, sort: string) =>
    invoke<{ hits: WorldHit[]; total: number }>("cf_search_worlds", { query, gameVersion, offset, sort }),
  cfInstallWorld: (instanceId: string, modId: number, title: string) =>
    invoke<WorldInstall>("cf_install_world", { instanceId, modId, title }),
  manualContinue: (id: string) => invoke<void>("manual_download_continue", { id }),
  manualCancel: (id: string) => invoke<void>("manual_download_cancel", { id }),
  manualPick: (id: string, fileId: number, path: string) => invoke<void>("manual_download_pick", { id, fileId, path }),
  importMrpack: (path: string) => invoke<Instance>("import_mrpack", { path }),
  /** "curseforge" for a CurseForge modpack zip, else null */
  /** which of these files are modpacks: every .mrpack, and the zips that are CurseForge packs */
  packsIn: (paths: string[]) => invoke<string[]>("packs_in", { paths }),
  identifyContent: (id: string, kind: ContentKind) => invoke<void>("identify_content", { id, kind }),
  repair: (id: string) => invoke<void>("repair_instance", { id }),
  scanLaunchers: () => invoke<FoundInstance[]>("scan_launchers"),
  scanImportFolder: (path: string) => invoke<FoundInstance[]>("scan_import_folder", { path }),
  importInstance: (found: FoundInstance) => invoke<Instance>("import_launcher_instance", { found }),
  setIcon: (id: string, path: string | null) => invoke<Instance>("set_instance_icon", { id, path }),
  cfImportPack: (path: string) => invoke<PackInstall>("cf_import_pack", { path }),

  duplicate: (id: string, name: string) => invoke<Instance>("duplicate_instance", { id, name }),
  changeVersion: (id: string, mcVersion: string, loader: Loader, loaderVersion: string | null) =>
    invoke<Instance>("change_instance_version", { id, mcVersion, loader, loaderVersion }),
  exportMrpack: (id: string, path: string) => invoke<void>("export_mrpack", { id, path }),
  checkUpdates: (id: string, kind: ContentKind) => invoke<Update[]>("check_updates", { id, kind }),
  updateContent: (id: string, kind: ContentKind, files: string[]) =>
    invoke<number>("update_content", { id, kind, files }),
  worlds: (id: string) => invoke<World[]>("list_worlds", { id }),
  deleteWorld: (id: string, folder: string) => invoke<void>("delete_world", { id, folder }),
  backups: (id: string) => invoke<Backup[]>("list_backups", { id }),
  backupWorld: (id: string, folder: string) => invoke<Backup>("backup_world", { id, folder }),
  restoreBackup: (id: string, world: string, file: string) => invoke<void>("restore_backup", { id, world, file }),
  deleteBackup: (id: string, world: string, file: string) => invoke<void>("delete_backup", { id, world, file }),
  defaultSkin: (uuid: string) => invoke<string | null>("default_skin", { uuid }),
  panorama: (mcVersion: string | null) => invoke<string[]>("panorama", { mcVersion }),
  setBackgroundImage: (path: string) => invoke<string>("set_background_image", { path }),
  addFiles: (id: string, paths: string[]) => invoke<string[]>("add_files", { id, paths }),
};

export function errorCode(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}
