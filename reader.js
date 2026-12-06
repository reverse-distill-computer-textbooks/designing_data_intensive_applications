"use strict";
const el = id => document.getElementById(id);
const article = el("article");
const links = new Map();
const content = new Map();
let chapters = [];
let currentRequest = 0;
let searchRequest = 0;
const rooted = new URL("./", location.href);
const route = (id, heading) => "#" + [id, heading].filter(Boolean).map(encodeURIComponent).join("/");
const idOf = path => path.split("/").pop().replace(/\.md$/i, "");
const headingKey = label => label.normalize("NFKC").toLowerCase()
  .replace(/[^\p{L}\p{N}\s_-]/gu, "").trim().replace(/\s+/g, "-") || "section";
const safeURL = (value, base, image) => {
  if (value == null) return null;
  try {
    const url = new URL(value, base);
    if (url.protocol === "https:" || url.protocol === "http:") return url;
    if (!image && url.protocol === "mailto:") return url;
  } catch {}
  return null;
};
function getChapter(chapter) {
  if (!content.has(chapter.id)) {
    content.set(chapter.id, fetch(new URL(chapter.file, rooted)).then(res => {
      if (!res.ok) throw Error(`HTTP ${res.status}`);
      return res.text();
    }).catch(error => { content.delete(chapter.id); throw error; }));
  }
  return content.get(chapter.id);
}
function a(text, href) {
  const link = document.createElement("a");
  link.textContent = text;
  link.href = href;
  return link;
}
function applyChapter(ch, markdown) {
  if (!window.marked || !window.DOMPurify) throw Error("Markdown renderer unavailable");
  const template = document.createElement("template");
  template.innerHTML = window.DOMPurify.sanitize(window.marked.parse(markdown), {
    FORBID_TAGS: ["style", "form", "iframe", "video", "audio", "source", "picture", "svg", "math"],
    FORBID_ATTR: ["style", "srcset", "id", "name"]
  });
  const base = new URL(ch.file, rooted);
  const counts = new Map();
  const list = el("section-nav").querySelector("ol");
  list.replaceChildren();
  for (const entry of template.content.querySelectorAll("h1,h2,h3,h4,h5,h6")) {
    const key = headingKey(entry.textContent);
    let id = key, suffix = 1;
    while (counts.has(id)) id = key + "-" + (++suffix);
    counts.set(id, true);
    entry.id = "section-" + id;
    if (entry.tagName === "H2") {
      const li = document.createElement("li");
      li.append(a(entry.textContent, route(ch.id, id)));
      list.append(li);
    }
  }
  el("section-nav").hidden = !list.childElementCount;
  for (const node of template.content.querySelectorAll("a[href],img[src]")) {
    const image = node.tagName === "IMG";
    const key = image ? "src" : "href";
    const value = node.getAttribute(key);
    const url = safeURL(value, base, image);
    if (!url) { node.removeAttribute(key); continue; }
    const target = url.origin === rooted.origin && chapters.find(item => new URL(item.file, rooted).pathname === url.pathname);
    if (!image && target) {
      let anchor = url.hash.slice(1);
      try { anchor = decodeURIComponent(anchor); } catch {}
      node.href = route(target.id, anchor ? headingKey(anchor) : "");
    } else node.setAttribute(key, url.href);
    if (image) node.loading = "lazy";
  }
  const sourceLinks = [...template.content.querySelectorAll("a[href]")];
  const previews = new Set();
  for (const link of sourceLinks) {
    const url = safeURL(link.getAttribute("href"),base,false);
    if (!url || url.origin !== rooted.origin || !url.pathname.startsWith(rooted.pathname)) continue;
    const language = url.pathname.endsWith(".py") ? "python" : url.pathname.endsWith(".rs") ? "rust" : null;
    if (!language || previews.has(url.href)) continue;
    previews.add(url.href);
    const details = document.createElement("details");
    const summary = document.createElement("summary");
    summary.textContent = "Preview " + (language === "python" ? "Python" : "Rust") + " source";
    const pre = document.createElement("pre");
    const code = document.createElement("code");
    code.className = "language-" + language;
    code.textContent = "Loading example…";
    pre.append(code);
    details.append(summary, pre);
    details.className = "source-preview";
    details.addEventListener("toggle", async () => {
      if (!details.open || details.dataset.loaded) return;
      details.dataset.loaded = "true";
      try {
        const res = await fetch(url);
        if (!res.ok) throw Error("Source not available");
        code.textContent = await res.text();
        if (window.hljs) window.hljs.highlightElement(code);
      } catch {
        delete details.dataset.loaded;
        code.textContent = "Could not load the source. Close and reopen to retry.";
      }
    });
    link.closest("li")?.append(details);
    if (!details.parentNode) link.after(details);
  }
  article.replaceChildren(template.content);
  for (const block of article.querySelectorAll("pre code[class^='language-']")) {
    try { if (window.hljs && !block.closest(".source-preview")) window.hljs.highlightElement(block); } catch {}
  }
}
async function render() {
  const run = ++currentRequest;
  let slug = "", heading = "";
  try { [slug, heading] = location.hash.slice(1).split("/").map(decodeURIComponent); } catch {}
  if (slug === "reading-pane" && article.querySelector("h1")) return;
  const idx = Math.max(0, chapters.findIndex(ch => ch.id === slug));
  const ch = chapters[idx];
  if (!ch) return;
  for (const [id, link] of links) {
    if (id === ch.id) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  const pager = el("pager");
  pager.replaceChildren();
  if (idx) pager.append(a("← " + chapters[idx - 1].title, route(chapters[idx - 1].id)));
  if (idx + 1 < chapters.length) pager.append(a(chapters[idx + 1].title + " →", route(chapters[idx + 1].id)));
  try {
    const markdown = await getChapter(ch);
    if (run !== currentRequest) return;
    applyChapter(ch, markdown);
  } catch {
    if (run !== currentRequest) return;
    el("section-nav").hidden = true;
    article.replaceChildren("The reader could not load this chapter. ", a("Open its raw Markdown", ch.file), ".");
  }
  if (heading) document.getElementById("section-" + heading)?.scrollIntoView();
  else if (slug) el("reading-pane").scrollIntoView();
}
async function search() {
  const run = ++searchRequest;
  const query = el("search").value.toLowerCase().trim();
  const result = el("results");
  const status = el("search-status");
  result.replaceChildren();
  if (!query) { status.textContent = ""; return; }
  const words = query.split(/\s+/);
  status.textContent = "Searching…";
  const found = [];
  let missing = 0;
  for (let i = 0; i < chapters.length; i += 6) {
    if (run !== searchRequest) return;
    await Promise.all(chapters.slice(i, i + 6).map(async ch => {
      try {
        const markdown = await getChapter(ch);
        const hay = (ch.title + "\n" + markdown).toLowerCase();
        if (!words.every(word => hay.includes(word))) return;
        const line = markdown.split(/\r?\n/).find(s => s.toLowerCase().includes(words[0]));
        found.push({ch, line, rank: ch.title.toLowerCase().includes(query) ? 0 : 1});
      } catch { missing++; }
    }));
  }
  if (run !== searchRequest) return;
  found.sort((a,b) => a.rank - b.rank || a.ch.order - b.ch.order);
  status.textContent = `${found.length} matching chapters${found.length > 20 ? " (showing first 20)" : ""}${missing ? `; ${missing} could not be searched` : ""}`;
  for (const {ch, line} of found.slice(0,20)) {
    const link = a(ch.title, route(ch.id));
    if (line) { const sample = document.createElement("small"); sample.textContent = line.slice(0,120); link.append(sample); }
    result.append(link);
  }
}
async function start() {
  const res = await fetch(new URL("chapters.json", rooted));
  if (!res.ok) throw Error("Chapter index unavailable");
  const list = await res.json();
  if (!Array.isArray(list) || !list.length) throw Error("No chapters");
  chapters = list.map((ch,order) => {
    if (typeof ch.title !== "string" || !/^chapters\/[\w.-]+\.md$/i.test(ch.file)) throw Error("Invalid index");
    return { ...ch, order, id:idOf(ch.file) };
  });
  if (new Set(chapters.map(ch => ch.id)).size !== chapters.length) throw Error("Duplicate chapter");
  let part = null;
  for (const ch of chapters) {
    if (ch.part && ch.part !== part) {
      part = ch.part;
      const label = document.createElement("h2");
      label.className = "part-label";
      label.textContent = part;
      el("chapters").append(label);
    }
    const link = a(ch.title,route(ch.id));
    el("chapters").append(link);
    links.set(ch.id,link);
  }
  let timer;
  el("search").addEventListener("input",()=> {
    searchRequest++;
    clearTimeout(timer);
    timer = setTimeout(search, 160);
  });
  addEventListener("hashchange", render);
  if (window.matchMedia("(max-width:760px)").matches && location.hash.length > 1) el("contents").open = false;
  await render();
}
start().catch(() => { article.textContent = "The chapter index could not be loaded. You can still open the Markdown files on GitHub."; });
