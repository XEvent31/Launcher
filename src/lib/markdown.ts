/**
 * Project descriptions for the project page: Markdown (Modrinth) turned into
 * HTML, then any HTML (Modrinth's or CurseForge's) cleaned down to a short
 * list of harmless tags. No library: nothing new can be installed offline,
 * and descriptions use a small part of Markdown.
 */

import { hdUrl } from "./hd";

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

type Refs = Map<string, string>;

const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const HR = /^ {0,3}([-*_])(\s*\1){2,}\s*$/;
const QUOTE = /^ {0,3}>/;
const ITEM = /^( *)([-*+]|\d{1,9}[.)])(\s+)(.*)$/;
/** Tags that start an HTML block even in the middle of a paragraph (CommonMark's kinds 1 to 6). */
const BLOCK_TAGS = new Set(
  ("address article aside base basefont blockquote body caption center col colgroup dd details dialog dir div dl dt " +
    "fieldset figcaption figure footer form frame frameset h1 h2 h3 h4 h5 h6 head header hr html iframe legend li link " +
    "main menu menuitem nav noframes ol optgroup option p param pre script search section style summary table tbody td " +
    "textarea tfoot th thead title tr track ul").split(" "),
);
/** One whole tag alone on its line: CommonMark's kind 7, which cannot break a paragraph. */
const LONE_TAG =
  /^ {0,3}(<[a-zA-Z][\w-]*(\s+[a-zA-Z_:][\w.:-]*(\s*=\s*("[^"]*"|'[^']*'|[^\s"'=<>`]+))?)*\s*\/?>|<\/[a-zA-Z][\w-]*\s*>)\s*$/;

/** Whether a line starts raw HTML; inParagraph when it would cut a paragraph short. */
function htmlStart(l: string, inParagraph: boolean) {
  if (/^ {0,3}<!--/.test(l)) return true;
  const m = /^ {0,3}<\/?([a-zA-Z][\w-]*)(\s|\/?>|$)/.exec(l);
  if (m && BLOCK_TAGS.has(m[1].toLowerCase())) return true;
  return !inParagraph && LONE_TAG.test(l);
}
const TABLE_RULE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

export function markdownToHtml(src: string): string {
  const refs: Refs = new Map();
  const lines = src
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .filter((l) => {
      // [name]: https://... reference definitions, used by [text][name] links and badges
      const m = /^ {0,3}\[([^\]]+)\]:\s*<?(\S+?)>?(\s+["'(].*["')])?\s*$/.exec(l);
      if (m) refs.set(m[1].toLowerCase(), m[2]);
      return !m;
    });
  return blocks(lines, refs);
}

function startsBlock(l: string) {
  return FENCE.test(l) || HEADING.test(l) || HR.test(l) || QUOTE.test(l) || ITEM.test(l) || htmlStart(l, true);
}

function blocks(lines: string[], refs: Refs): string {
  const out: string[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }
    let m = FENCE.exec(line);
    if (m) {
      const fence = m[1];
      const code: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trimStart().startsWith(fence)) code.push(lines[i++]);
      i++;
      out.push(`<pre><code>${esc(code.join("\n"))}</code></pre>`);
      continue;
    }
    m = HEADING.exec(line);
    if (m) {
      out.push(`<h${m[1].length}>${inline(m[2], refs)}</h${m[1].length}>`);
      i++;
      continue;
    }
    if (HR.test(line)) {
      out.push("<hr>");
      i++;
      continue;
    }
    if (QUOTE.test(line)) {
      const q: string[] = [];
      while (i < lines.length && lines[i].trim() && (QUOTE.test(lines[i]) || !startsBlock(lines[i]))) {
        q.push(lines[i++].replace(/^ {0,3}> ?/, ""));
      }
      out.push(`<blockquote>${blocks(q, refs)}</blockquote>`);
      continue;
    }
    if (ITEM.test(line)) {
      const [html, next] = list(lines, i, refs);
      out.push(html);
      i = next;
      continue;
    }
    if (line.includes("|") && i + 1 < lines.length && TABLE_RULE.test(lines[i + 1]) && lines[i + 1].includes("-")) {
      const [html, next] = table(lines, i, refs);
      out.push(html);
      i = next;
      continue;
    }
    if (htmlStart(line, false)) {
      // raw HTML runs to the next blank line, as CommonMark has it
      const h: string[] = [];
      while (i < lines.length && lines[i].trim()) h.push(lines[i++]);
      out.push(h.join("\n"));
      continue;
    }
    const p: string[] = [];
    let heading = 0;
    while (i < lines.length && lines[i].trim()) {
      if (p.length && /^ {0,3}=+\s*$/.test(lines[i])) heading = 1;
      else if (p.length && /^ {0,3}-+\s*$/.test(lines[i])) heading = 2;
      if (heading) {
        i++;
        break;
      }
      if (p.length && startsBlock(lines[i])) break;
      p.push(lines[i++]);
    }
    const text = inline(joinLines(p), refs);
    out.push(heading ? `<h${heading}>${text}</h${heading}>` : `<p>${text}</p>`);
  }
  return out.join("\n");
}

/** Lines of a paragraph; two trailing spaces or a backslash break the line. */
function joinLines(p: string[]) {
  return p
    .map((l, k) => {
      const last = k === p.length - 1;
      if (!last && (/ {2,}$/.test(l) || /\\$/.test(l))) return l.replace(/( {2,}|\\)$/, "") + "<br>";
      return l.trim();
    })
    .join("\n");
}

function list(lines: string[], start: number, refs: Refs): [string, number] {
  const first = ITEM.exec(lines[start])!;
  const ordered = /\d/.test(first[2]);
  const base = first[1].length;
  const items: { lines: string[]; indent: number; loose: boolean }[] = [];
  let i = start;
  while (i < lines.length) {
    const l = lines[i];
    const m = ITEM.exec(l);
    if (m && m[1].length <= base + 1 && /\d/.test(m[2]) === ordered) {
      items.push({ lines: [m[4]], indent: m[1].length + m[2].length + m[3].length, loose: false });
      i++;
      continue;
    }
    const item = items[items.length - 1];
    if (!l.trim()) {
      // a blank line ends the list unless more of it follows, indented or as another item
      let j = i + 1;
      while (j < lines.length && !lines[j].trim()) j++;
      const next = lines[j];
      const nm = next !== undefined ? ITEM.exec(next) : null;
      const sameList = nm && nm[1].length <= base + 1 && /\d/.test(nm[2]) === ordered;
      const indented = next !== undefined && /^ */.exec(next)![0].length > base + 1;
      if (!sameList && !indented) break;
      item.lines.push("");
      if (!indented) item.loose = true;
      i = j;
      continue;
    }
    const indent = /^ */.exec(l)![0].length;
    if (indent > base) {
      item.lines.push(l.slice(Math.min(indent, item.indent)));
    } else if (item.lines[item.lines.length - 1].trim() && !startsBlock(l)) {
      item.lines.push(l.trim()); // a lazy continuation of the item's text
    } else {
      break;
    }
    i++;
  }
  const tag = ordered ? "ol" : "ul";
  const startAttr = ordered && parseInt(first[2]) !== 1 ? ` start="${parseInt(first[2])}"` : "";
  const lis = items.map((it) => {
    const simple = !it.loose && it.lines.every((x, k) => k === 0 || (x.trim() && !startsBlock(x)));
    const body = simple ? inline(joinLines(it.lines), refs) : blocks(it.lines, refs);
    return `<li>${body.replace(/^\[ \] /, "☐ ").replace(/^\[[xX]\] /, "☑ ")}</li>`;
  });
  return [`<${tag}${startAttr}>${lis.join("")}</${tag}>`, i];
}

function table(lines: string[], start: number, refs: Refs): [string, number] {
  const cells = (l: string) => l.trim().replace(/^\|/, "").replace(/\|$/, "").split(/(?<!\\)\|/).map((c) => c.trim());
  const head = cells(lines[start]);
  const align = cells(lines[start + 1]).map((c) =>
    c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : c.startsWith(":") ? "left" : "",
  );
  const cell = (tag: string, c: string, k: number) => `<${tag}${align[k] ? ` align="${align[k]}"` : ""}>${inline(c, refs)}</${tag}>`;
  let i = start + 2;
  const rows: string[] = [];
  while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
    rows.push(`<tr>${cells(lines[i]).map((c, k) => cell("td", c, k)).join("")}</tr>`);
    i++;
  }
  return [`<table><thead><tr>${head.map((c, k) => cell("th", c, k)).join("")}</tr></thead><tbody>${rows.join("")}</tbody></table>`, i];
}

/** Inline Markdown: code, images, links, emphasis. Raw HTML tags pass through as they are. */
function inline(src: string, refs: Refs): string {
  const saved: string[] = [];
  const keep = (html: string) => `\u0000${saved.push(html) - 1}\u0000`;
  const attr = (s: string) => esc(s.replace(/\\([\\`*_{}[\]()#+\-.!|~<>])/g, "$1"));
  let s = src;

  s = s.replace(/(`+)([\s\S]*?[^`])\1(?!`)/g, (_, _f, code: string) => keep(`<code>${esc(code.trim())}</code>`));
  s = s.replace(/\\([\\`*_{}[\]()#+\-.!|~<>])/g, (_, c: string) => keep(esc(c)));
  s = s.replace(/<(https?:\/\/[^>\s]+)>/g, (_, url: string) => keep(`<a href="${attr(url)}">${esc(url)}</a>`));
  s = s.replace(/<\/?[a-zA-Z][^>]*>|<!--[\s\S]*?-->/g, (tag) => keep(tag));

  const target = (url: string, title?: string) => `href="${attr(url)}"${title ? ` title="${attr(title)}"` : ""}`;
  // images first, so a linked image [![alt](img)](url) becomes a link around the image
  s = s.replace(/!\[([^\]]*)\]\(\s*<?([^)\s>]+)>?(?:\s+["']([^"']*)["'])?\s*\)/g, (_, alt: string, url: string, title?: string) =>
    keep(`<img src="${attr(url)}" alt="${attr(alt)}"${title ? ` title="${attr(title)}"` : ""}>`),
  );
  s = s.replace(/!\[([^\]]*)\]\[([^\]]*)\]/g, (whole, alt: string, ref: string) => {
    const url = refs.get((ref || alt).toLowerCase());
    return url ? keep(`<img src="${attr(url)}" alt="${attr(alt)}">`) : whole;
  });
  const linkText = "((?:[^\\[\\]]|\\[[^\\]]*\\])*)";
  s = s.replace(new RegExp(`\\[${linkText}\\]\\(\\s*<?([^)\\s>]+)>?(?:\\s+["']([^"']*)["'])?\\s*\\)`, "g"), (_, text: string, url: string, title?: string) =>
    `${keep(`<a ${target(url, title)}>`)}${text}${keep("</a>")}`,
  );
  s = s.replace(new RegExp(`\\[${linkText}\\]\\[([^\\]]*)\\]`, "g"), (whole, text: string, ref: string) => {
    const url = refs.get((ref || text).toLowerCase());
    return url ? `${keep(`<a ${target(url)}>`)}${text}${keep("</a>")}` : whole;
  });
  s = s.replace(/\[([^\]]+)\](?![(:[])/g, (whole, text: string) => {
    const url = refs.get(text.toLowerCase());
    return url ? `${keep(`<a ${target(url)}>`)}${text}${keep("</a>")}` : whole;
  });
  s = s.replace(/(^|[\s(])(https?:\/\/[^\s<\u0000]*[^\s<\u0000.,:;"')\]!?])/g, (_, pre: string, url: string) =>
    pre + keep(`<a href="${attr(url)}">${esc(url)}</a>`),
  );

  // what is left is text: a stray < or & is text too
  s = s.replace(/&(?![a-zA-Z][a-zA-Z0-9]*;|#\d+;|#x[\da-fA-F]+;)/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  s = s.replace(/(\*\*|__)(?=\S)([\s\S]*?\S)\1/g, "<strong>$2</strong>");
  s = s.replace(/\*(?=[^\s*])([\s\S]*?[^\s*])\*/g, "<em>$1</em>");
  s = s.replace(/(^|[^\w])_(?=\S)([\s\S]*?\S)_(?!\w)/g, "$1<em>$2</em>");
  s = s.replace(/~~(?=\S)([\s\S]*?\S)~~/g, "<del>$1</del>");

  // put back what was kept aside; kept pieces may hold others
  for (let n = 0; n < 5 && s.includes("\u0000"); n++) s = s.replace(/\u0000(\d+)\u0000/g, (_, k: string) => saved[Number(k)]);
  return s;
}

// ---- cleaning ----

/** Tags that go with all they hold. */
const DROP = new Set([
  "script", "style", "object", "embed", "form", "input", "button", "textarea", "select", "option", "noscript", "template",
  "svg", "math", "link", "meta", "base", "frame", "frameset", "audio", "video", "canvas", "head", "title",
]);

const ALIGN = ["align"];
const CELL = ["align", "colspan", "rowspan"];
/** Tags kept, with the attributes each may keep. Others are replaced by what they hold. */
const KEEP: Record<string, string[]> = {
  a: ["href", "title"], img: ["src", "alt", "title", "width", "height"],
  p: ALIGN, div: ALIGN, center: [], span: [], br: [], hr: [],
  h1: ALIGN, h2: ALIGN, h3: ALIGN, h4: ALIGN, h5: ALIGN, h6: ALIGN,
  strong: [], b: [], em: [], i: [], u: [], s: [], del: [], strike: [], sub: [], sup: [], small: [], mark: [], kbd: [],
  code: [], pre: [], blockquote: [], ul: [], ol: ["start"], li: [],
  table: [], thead: [], tbody: [], tfoot: [], tr: [], th: CELL, td: CELL,
  details: ["open"], summary: [], figure: [], figcaption: [],
};

/** An http(s) address, made absolute against the site's own address; else null. */
function safeUrl(url: string | null, base: string): string | null {
  if (!url) return null;
  try {
    const u = new URL(url.trim(), base);
    return u.protocol === "https:" || u.protocol === "http:" ? u.href : null;
  } catch {
    return null;
  }
}

/**
 * Keeps only harmless tags and attributes: no scripts, styles, frames, forms
 * or event handlers, and only http(s) links and pictures. A YouTube video
 * becomes a link to it. Parsing with DOMParser runs nothing and loads nothing.
 */
export function sanitize(html: string, base: string, videoLabel: string): string {
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  const clean = (node: Node) => {
    for (const child of Array.from(node.childNodes)) {
      if (child.nodeType === Node.COMMENT_NODE) {
        child.remove();
        continue;
      }
      if (child.nodeType !== Node.ELEMENT_NODE) continue;
      const el = child as Element;
      const tag = el.tagName.toLowerCase();
      if (tag === "iframe") {
        const yt = /youtube(?:-nocookie)?\.com\/embed\/([\w-]{6,})/.exec(el.getAttribute("src") ?? "");
        if (yt) {
          const p = doc.createElement("p");
          const a = doc.createElement("a");
          a.setAttribute("href", `https://www.youtube.com/watch?v=${yt[1]}`);
          a.textContent = videoLabel;
          p.appendChild(a);
          el.replaceWith(p);
        } else {
          el.remove();
        }
        continue;
      }
      if (DROP.has(tag)) {
        el.remove();
        continue;
      }
      clean(el);
      const allowed = KEEP[tag];
      if (!allowed) {
        el.replaceWith(...Array.from(el.childNodes));
        continue;
      }
      // centred text set by style survives as align, the one style kept
      if (allowed.includes("align") && /text-align\s*:\s*center/i.test(el.getAttribute("style") ?? "")) el.setAttribute("align", "center");
      for (const a of Array.from(el.attributes)) if (!allowed.includes(a.name)) el.removeAttribute(a.name);
      if (tag === "a") {
        const href = safeUrl(el.getAttribute("href"), base);
        if (href) el.setAttribute("href", href);
        else el.removeAttribute("href");
      } else if (tag === "img") {
        const src = safeUrl(el.getAttribute("src"), base);
        if (!src) {
          el.remove();
          continue;
        }
        // the largest copy the host has, and the given address if that one fails (see hd.ts)
        const hd = hdUrl(src);
        el.setAttribute("src", hd);
        if (hd !== src) el.setAttribute("data-fallback", src);
        el.setAttribute("loading", "lazy");
      }
    }
  };
  clean(doc.body);
  return doc.body.innerHTML;
}
