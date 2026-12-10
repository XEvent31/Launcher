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
  if (r.missing.length) {
    const names = r.missing.slice(0, 4).map((m) => m.name).join(", ");
    const more = r.missing.length > 4 ? ` +${r.missing.length - 4}` : "";
    toast("error", t("pack.missing", { n: r.missing.length, t: names + more }));
  }
  return r.instance;
}

/** Which of these dropped files are modpacks: every .mrpack, and the zips that are CurseForge packs. */
export async function packsIn(paths: string[]): Promise<string[]> {
  const out: string[] = [];
  for (const p of paths) {
    const low = p.toLowerCase();
    if (low.endsWith(".mrpack")) out.push(p);
    else if (low.endsWith(".zip") && (await api.packKind(p).catch(() => null)) === "curseforge") out.push(p);
  }
  return out;
}
