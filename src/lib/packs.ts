import { api, type Instance } from "./api";
import type { Key } from "./i18n";

/** The modpack files the launcher takes: Modrinth's own, and CurseForge's zips. */
export const PACK_EXTENSIONS = ["mrpack", "zip"];

/**
 * Makes an instance from a modpack file of either kind. A CurseForge pack may
 * come in without some files; they are named in a toast.
 */
export async function importPack(
  path: string,
  toast: (kind: "ok" | "error", text: string) => void,
  t: (k: Key, vars?: Record<string, string | number>) => string,
): Promise<Instance> {
  if (path.toLowerCase().endsWith(".mrpack")) return api.importMrpack(path);
  const r = await api.cfImportPack(path);
  reportMissing(r.missing, toast, t);
  return r.instance;
}

/** Names the files an install could not get, in a toast. */
export function reportMissing(
  missing: { name: string }[],
  toast: (kind: "ok" | "error", text: string) => void,
  t: (k: Key, vars?: Record<string, string | number>) => string,
) {
  if (!missing.length) return;
  const names = missing.slice(0, 4).map((m) => m.name).join(", ");
  const more = missing.length > 4 ? ` +${missing.length - 4}` : "";
  toast("error", t("pack.missing", { n: missing.length, t: names + more }));
}

/** Which of these dropped files are modpacks: every .mrpack, and the zips that are CurseForge packs. */
export function packsIn(paths: string[]): Promise<string[]> {
  return api.packsIn(paths).catch(() => []);
}
