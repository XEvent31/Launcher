/**
 * Pictures at their best: image hosts often hand out a thumbnail or a resized
 * copy when the original is a few characters away. hdUrl finds the original;
 * a picture shown well above its own size is drawn with crisp pixels, which
 * suits Minecraft better than a blur. Nothing invents detail that is not there.
 */

/** The largest copy of a picture its host serves; the address as it is for hosts not known here. */
export function hdUrl(url: string): string {
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return url;
  }
  const host = u.hostname;
  if (host === "media.forgecdn.net") {
    // CurseForge: /attachments/thumbnails/<a>/<b>/<w>/<h>/<file> is a resized /attachments/<a>/<b>/<file>
    u.pathname = u.pathname.replace(/^\/attachments\/thumbnails\/(\d+)\/(\d+)\/\d+\/\d+\//, "/attachments/$1/$2/");
  } else if (host === "i.imgur.com") {
    // Imgur ids are 5 or 7 characters; one more letter asks for a smaller size
    u.pathname = u.pathname.replace(/^\/([A-Za-z0-9]{7}|[A-Za-z0-9]{5})[sbtmlh]\.(png|jpe?g|gif|webp)$/i, "/$1.$2");
  } else if (host === "media.discordapp.net") {
    // Discord's media proxy shrinks to width and height
    u.searchParams.delete("width");
    u.searchParams.delete("height");
  } else if (host === "i.ytimg.com") {
    // YouTube thumbnails come in sizes; hqdefault is there for every video
    u.pathname = u.pathname.replace(/\/(default|mqdefault|sddefault)\.jpg$/, "/hqdefault.jpg");
  } else if (host.endsWith("googleusercontent.com")) {
    // Google image sizes ride on the end: =w400-h300, =s200
    u.pathname = u.pathname.replace(/=([swh]\d+(-[swh]\d+)*)(-[a-z]+)*$/, "=s0");
  }
  return u.href;
}

/** How far above its own size a picture is shown before its pixels are drawn crisp. */
const CRISP_FROM = 1.75;

/** Draws a picture with crisp pixels when it is shown well above its own size, smooth otherwise. */
export function sharpen(img: HTMLImageElement) {
  const { naturalWidth: nw, naturalHeight: nh, clientWidth: cw, clientHeight: ch } = img;
  if (!nw || !nh || !cw) return;
  // the width the picture is drawn at inside its box
  const fit = getComputedStyle(img).objectFit;
  const drawn = fit === "contain" ? Math.min(cw, (ch * nw) / nh) : fit === "cover" ? Math.max(cw, (ch * nw) / nh) : cw;
  const scale = (drawn * (window.devicePixelRatio || 1)) / nw;
  img.classList.toggle("crisp", scale >= CRISP_FROM);
}

/**
 * Watches the pictures inside an element: each shows crisp when enlarged, and
 * one whose larger copy fails goes back to the address it was given (kept in
 * data-fallback). Returns the function that stops watching.
 */
export function watchPictures(root: HTMLElement): () => void {
  const onLoad = (e: Event) => e.target instanceof HTMLImageElement && sharpen(e.target);
  const onError = (e: Event) => {
    const img = e.target;
    if (!(img instanceof HTMLImageElement) || !img.dataset.fallback) return;
    img.src = img.dataset.fallback;
    delete img.dataset.fallback;
  };
  // load and error do not bubble: listen on the way down
  root.addEventListener("load", onLoad, true);
  root.addEventListener("error", onError, true);
  // pictures that finished before the watch began
  for (const img of Array.from(root.querySelectorAll("img"))) {
    if (img.complete && img.naturalWidth === 0) onError({ target: img } as unknown as Event);
    else if (img.complete) sharpen(img);
  }
  // shown at another size when the window changes
  const resized = new ResizeObserver(() => root.querySelectorAll("img").forEach((img) => img.complete && sharpen(img)));
  resized.observe(root);
  return () => {
    root.removeEventListener("load", onLoad, true);
    root.removeEventListener("error", onError, true);
    resized.disconnect();
  };
}
