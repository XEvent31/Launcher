import type { Loader } from "../lib/api";
import vanilla from "../assets/loaders/vanilla.png";
import fabric from "../assets/loaders/fabric.png";
import quilt from "../assets/loaders/quilt.svg";
import forge from "../assets/loaders/forge.jpg";
import neoforge from "../assets/loaders/neoforge.png";

/**
 * Official marks: Minecraft's own icon from the game assets, and each loader
 * project's logo as published by the project.
 */
const LOGOS: Record<Loader, string> = { vanilla, fabric, quilt, forge, neoforge };

export function LoaderIcon({ loader, size = 32 }: { loader: Loader; size?: number }) {
  return (
    <img
      className={`loader-logo ${loader}`}
      src={LOGOS[loader] ?? vanilla}
      alt=""
      width={size}
      height={size}
      draggable={false}
    />
  );
}
