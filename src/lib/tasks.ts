import type { TaskEvent } from "./api";
import type { Key, useT } from "./i18n";

type T = ReturnType<typeof useT>;

export function taskTitle(t: T, task: TaskEvent, instName?: string): string {
  const [kind, ...restParts] = task.title.split(":");
  const rest = restParts.join(":");
  if (kind === "launch") return instName ? `${t("tasks.launch")} · ${instName}` : t("tasks.launch");
  if (kind === "install") return instName ? `${t("tasks.install")} · ${instName}` : t("tasks.install");
  if (kind === "modpack" && rest === "import") return t("tasks.import");
  if (kind === "duplicate" || kind === "export" || kind === "update" || kind === "backup" || kind === "restore" || kind === "autobackup") {
    const label = t(`tasks.${kind}` as Key);
    return instName ? `${label} · ${instName}` : label;
  }
  return rest || task.title;
}

export function stageText(t: T, stage: string): string {
  const [head, ...rest] = stage.split(":");
  const key = `stage.${head}` as Key;
  const base = t(key) === key ? stage : t(key);
  if (head === "download" && rest.length) return `${base} · ${rest.join(":")}`;
  return base;
}
