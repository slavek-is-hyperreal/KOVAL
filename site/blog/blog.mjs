// Static dev blog of koval.slavekm.pl: site/blog/posts/YYYY-MM-DD-slug/{en,pl}.md -> /blog/ and /pl/blog/.
// The generated files are committed, because `wrangler deploy` uploads site/ as it is (no build step).
//   node site/blog/blog.mjs          write the pages and feeds
//   node site/blog/blog.mjs --check  fail if the committed output differs from the posts
//
// Adapted from sites/blog/blog.mjs and sites/course/md.mjs of OxiTerm
// (https://github.com/slavek-is-hyperreal/oxiterm), MIT licence,
// Copyright (c) 2026 Sławek Majcher and OxiTerm contributors.
// The full licence text is in THIRD_PARTY_NOTICES.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const SITE_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const ORIGIN = 'https://koval.slavekm.pl';
export const AUTHOR = 'Sławek Majcher';
export const LANGS = ['en', 'pl'];
const SLUG = /^(\d{4}-\d{2}-\d{2})-[a-z0-9]+(?:-[a-z0-9]+)*$/;

const T = {
  en: {
    prefix: '', title: 'Dev blog', feedTitle: 'KOVAL dev blog', feed: 'Atom feed', rss: 'RSS', roadmap: 'Roadmap', compat: 'Compatibility', other: 'Polski', nav: 'Projects',
    desc: 'Notes from the development of KOVAL and SWARog: what works, what was measured, and what did not get faster.',
    back: 'All posts', home: '/', slavekm: 'https://slavekm.pl/', oxiui: 'https://oxiui.slavekm.pl/', oxiscript: 'https://oxiscript.slavekm.pl/',
    footer: 'KOVAL and SWARog, MIT licence. No cookies, no trackers.',
    months: ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'],
  },
  pl: {
    prefix: '/pl', title: 'Blog deweloperski', feedTitle: 'KOVAL: blog deweloperski', feed: 'Kanał Atom', rss: 'Kanał RSS', roadmap: 'Roadmapa', compat: 'Zgodność', other: 'English', nav: 'Projekty',
    desc: 'Notatki z budowy KOVAL i SWARoga: co działa, co zmierzono i co nie przyspieszyło.',
    back: 'Wszystkie wpisy', home: '/pl/', slavekm: 'https://slavekm.pl/pl/', oxiui: 'https://oxiui.slavekm.pl/pl/', oxiscript: 'https://oxiscript.slavekm.pl/pl/',
    footer: 'KOVAL i SWARog, licencja MIT. Bez ciasteczek i bez śledzenia.',
    months: ['stycznia', 'lutego', 'marca', 'kwietnia', 'maja', 'czerwca', 'lipca', 'sierpnia', 'września', 'października', 'listopada', 'grudnia'],
  },
};

export const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

const fail = (where, message) => { throw new Error(`blog: ${where}: ${message}`); };

/** Allowed link targets: https://... or a path of this site (one leading slash, no backslash). */
const linkOk = (u) => /^https:\/\/[^\s"<>\\]+$/.test(u) || /^\/(?!\/)[^\s"<>\\]*$/.test(u);

/** Inline Markdown: `code`, [text](url), **bold**. Everything else is escaped text. */
function inline(s, where, links) {
  const codes = [];
  const kept = s.replace(/`([^`]+)`/g, (_, c) => { codes.push(c); return `\u0000${codes.length - 1}\u0000`; });
  if (kept.includes('![')) fail(where, 'an image stands alone on its line');
  let t = esc(kept).replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, text, href) => {
    const url = href.replace(/&amp;/g, '&');
    if (!linkOk(url)) fail(where, `link must be https or site-relative: ${url}`);
    links.push(url);
    return `<a href="${esc(url)}">${text}</a>`;
  });
  t = t.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  return t.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${esc(codes[Number(i)])}</code>`);
}

const startsBlock = (l) => /^(#{1,6} |```|\||- |\d+\. )/.test(l);

/** A small Markdown subset: ## and ### headings, paragraphs, lists, fences, tables, images of this site (alone on a line, with a description). No raw HTML. */
export function mdToHtml(md, where, links = []) {
  const lines = md.split('\n');
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const l = lines[i];
    let m;
    if (!l.trim()) { i++; continue; }
    if (l.startsWith('```')) {
      const code = [];
      for (i++; i < lines.length && !lines[i].startsWith('```'); i++) code.push(lines[i]);
      if (i === lines.length) fail(where, 'unclosed code fence');
      i++;
      out.push(`<pre tabindex="0"><code>${esc(code.join('\n'))}</code></pre>`);
    } else if ((m = /^!\[([^\]]*)\]\(([^)\s]+)\)$/.exec(l.trim()))) {
      if (!m[1].trim()) fail(where, 'an image needs a description');
      if (!/^\/img\/[a-z0-9/-]+\.(jpg|png|svg)$/.test(m[2])) fail(where, `an image must be a file of this site under /img/: ${m[2]}`);
      links.push(m[2]);
      out.push(`<p><img src="${m[2]}" alt="${esc(m[1])}" loading="lazy"></p>`);
      i++;
    } else if ((m = /^(#{1,6}) (.*)$/.exec(l))) {
      if (m[1].length !== 2 && m[1].length !== 3) fail(where, 'only ## and ### headings are allowed (the title is the h1)');
      out.push(`<h${m[1].length}>${inline(m[2], where, links)}</h${m[1].length}>`);
      i++;
    } else if (l.startsWith('|')) {
      const rows = [];
      while (i < lines.length && lines[i].startsWith('|')) rows.push(lines[i++].replace(/^\||\|\s*$/g, '').split('|').map((c) => c.trim()));
      if (rows.length < 2 || !rows[1].every((c) => /^:?-+:?$/.test(c))) fail(where, 'a table needs a separator row');
      const tr = (cells, tag) => `<tr>${cells.map((c) => `<${tag}>${inline(c, where, links)}</${tag}>`).join('')}</tr>`;
      out.push(`<div class="table-scroll" tabindex="0"><table>\n${tr(rows[0], 'th')}\n${rows.slice(2).map((r) => tr(r, 'td')).join('\n')}\n</table></div>`);
    } else if (/^(- |\d+\. )/.test(l)) {
      const ordered = !l.startsWith('- ');
      const mark = ordered ? /^\d+\. / : /^- /;
      const items = [];
      while (i < lines.length && mark.test(lines[i])) {
        let item = lines[i++].replace(mark, '');
        while (i < lines.length && /^ {2,}\S/.test(lines[i])) item += ` ${lines[i++].trim()}`;
        items.push(`<li>${inline(item, where, links)}</li>`);
      }
      out.push(`<${ordered ? 'ol' : 'ul'}>\n${items.join('\n')}\n</${ordered ? 'ol' : 'ul'}>`);
    } else {
      const p = [l];
      for (i++; i < lines.length && lines[i].trim() && !startsBlock(lines[i]); i++) p.push(lines[i]);
      out.push(`<p>${inline(p.join(' '), where, links)}</p>`);
    }
  }
  return out.join('\n');
}

const validDate = (s) => !Number.isNaN(Date.parse(`${s}T00:00:00Z`)) && new Date(`${s}T00:00:00Z`).toISOString().startsWith(s);

/** Parses and validates one language version of a post. */
export function parsePost(text, where, dirDate) {
  const m = /^---\n([\s\S]*?)\n---\n([\s\S]*)$/.exec(text.replace(/\r\n/g, '\n'));
  if (!m) fail(where, 'no front matter');
  const meta = {};
  for (const line of m[1].split('\n')) {
    const kv = /^([a-z]+):\s*(.*)$/.exec(line);
    if (!kv) fail(where, `bad front matter line ${JSON.stringify(line)}`);
    meta[kv[1]] = kv[2].trim();
  }
  if (meta.author !== AUTHOR) fail(where, `the only allowed author is ${JSON.stringify(AUTHOR)}, got ${JSON.stringify(meta.author ?? '')}`);
  for (const k of ['title', 'date', 'summary']) if (!meta[k]) fail(where, `front matter has no \`${k}\``);
  if (!validDate(meta.date)) fail(where, `bad date ${meta.date}`);
  if (meta.date !== dirDate) fail(where, `date ${meta.date} differs from the directory date ${dirDate}`);
  const time = meta.time || '00:00';
  if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(time)) fail(where, `bad time ${time}`);
  const tags = (meta.tags || '').split(',').map((s) => s.trim()).filter(Boolean);
  for (const t of tags) if (!/^[a-z0-9][a-z0-9-]*$/.test(t)) fail(where, `bad tag ${t}`);
  if (!m[2].trim()) fail(where, 'empty post');
  return { title: meta.title, date: meta.date, time, summary: meta.summary, tags, body: m[2] };
}

/** All posts, newest first. Every post needs both languages. */
export function loadPosts(dir) {
  const posts = [];
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const m = ent.isDirectory() && SLUG.exec(ent.name);
    if (!m) fail(ent.name, 'a post is a directory YYYY-MM-DD-slug/ (lower case)');
    const files = fs.readdirSync(path.join(dir, ent.name));
    for (const f of files) if (!LANGS.some((l) => f === `${l}.md`)) fail(`${ent.name}/${f}`, 'only en.md and pl.md are allowed');
    const text = {};
    for (const lang of LANGS) {
      if (!files.includes(`${lang}.md`)) fail(ent.name, `missing language: ${lang}.md`);
      text[lang] = parsePost(fs.readFileSync(path.join(dir, ent.name, `${lang}.md`), 'utf8'), `${ent.name}/${lang}.md`, m[1]);
    }
    posts.push({ slug: ent.name, date: m[1], time: text.en.time, text });
  }
  const key = (p) => `${p.date} ${p.time} ${p.slug}`;
  return posts.sort((a, b) => (key(a) < key(b) ? 1 : -1));
}

const blogUrl = (lang, slug = '') => `${T[lang].prefix}/blog/${slug ? `${slug}/` : ''}`;
const feedUrl = (lang) => `${blogUrl(lang)}feed.xml`;
const rssUrl = (lang) => `${blogUrl(lang)}rss.xml`;

// Inline SVG: the site's CSP allows no scripts or inline styles, and these need neither.
const icon = (body) => `<svg class="icon" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">${body}</svg>`;
const ATOM_ICON = icon('<g fill="none" stroke="currentColor"><ellipse cx="8" cy="8" rx="7" ry="2.8"/><ellipse cx="8" cy="8" rx="7" ry="2.8" transform="rotate(60 8 8)"/><ellipse cx="8" cy="8" rx="7" ry="2.8" transform="rotate(120 8 8)"/></g><circle cx="8" cy="8" r="1.4" fill="currentColor"/>');
const RSS_ICON = icon('<g fill="none" stroke="currentColor" stroke-width="2"><path d="M2 7a7 7 0 0 1 7 7"/><path d="M2 2.5A11.5 11.5 0 0 1 13.5 14"/></g><circle cx="3.5" cy="12.5" r="1.5" fill="currentColor"/>');
const feedLinks = (lang) => `<a class="feed" href="${feedUrl(lang)}">${ATOM_ICON}${T[lang].feed}</a> / <a class="feed" href="${rssUrl(lang)}">${RSS_ICON}${T[lang].rss}</a>`;

const dateHtml = (lang, date, time) => {
  const [y, m, d] = date.split('-').map(Number);
  return `<time datetime="${warsawIso(date, time)}">${d} ${T[lang].months[m - 1]} ${y}, ${time}</time>`;
};
const byline = (lang, date, time) => `<p class="byline">${esc(AUTHOR)} &middot; ${dateHtml(lang, date, time)}</p>`;

function layout(lang, slug, title, desc, main) {
  const t = T[lang];
  const otherLang = lang === 'en' ? 'pl' : 'en';
  return `<!doctype html>
<html lang="${lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(title)}</title>
<meta name="description" content="${esc(desc)}">
<link rel="canonical" href="${ORIGIN}${blogUrl(lang, slug)}">
${LANGS.map((l) => `<link rel="alternate" hreflang="${l}" href="${ORIGIN}${blogUrl(l, slug)}">`).join('\n')}
<link rel="alternate" type="application/atom+xml" title="${esc(t.feedTitle)}" href="${feedUrl(lang)}">
<link rel="alternate" type="application/rss+xml" title="${esc(t.feedTitle)} (RSS)" href="${rssUrl(lang)}">
<link rel="icon" type="image/svg+xml" href="/logo/favicon.svg">
<link rel="icon" sizes="32x32 16x16" href="/favicon.ico">
<link rel="apple-touch-icon" href="/logo/icon-180.png">
<meta property="og:image" content="https://koval.slavekm.pl/logo/share.png">
<meta name="twitter:card" content="summary_large_image">
<link rel="stylesheet" href="/style.css">
</head>
<body>
<nav class="projects" aria-label="${t.nav}">${t.nav}: <a href="${t.slavekm}">slavekm.pl</a><a href="${t.oxiui}">OxiUI</a><a href="${t.oxiscript}">OxiScript</a><a href="${t.home}" aria-current="true">KOVAL</a></nav>
<header>
  <a class="brand" href="${t.home}"><img src="/logo/koval-dark.svg" alt="KOVAL" width="158" height="44"></a>
  <nav><a href="${blogUrl(lang)}" aria-current="${slug ? 'true' : 'page'}">Blog</a><a href="${t.home}compat/">${t.compat}</a><a href="${t.home}roadmap/">${t.roadmap}</a><a href="https://github.com/slavek-is-hyperreal/KOVAL">GitHub</a><a href="${blogUrl(otherLang, slug)}" hreflang="${otherLang}" lang="${otherLang}">${t.other}</a></nav>
</header>
<main>
${main}
</main>
<footer>${t.footer} <a href="${t.slavekm}">slavekm.pl</a></footer>
</body>
</html>
`;
}

/** ISO time in Warsaw, with that day's offset (CET or CEST). */
function warsawIso(date, time) {
  const name = new Intl.DateTimeFormat('en-US', { timeZone: 'Europe/Warsaw', timeZoneName: 'longOffset' })
    .formatToParts(new Date(`${date}T${time}:00Z`)).find((p) => p.type === 'timeZoneName').value;
  return `${date}T${time}:00${name.replace('GMT', '') || '+00:00'}`;
}

function feed(lang, posts, bodies) {
  const t = T[lang];
  const updated = posts.length ? warsawIso(posts[0].date, posts[0].time) : '2026-12-22T00:00:00+01:00';
  const entries = posts.map((p) => {
    const v = p.text[lang];
    const url = ORIGIN + blogUrl(lang, p.slug);
    const content = bodies.get(`${lang}/${p.slug}`).replace(/(href|src)="\//g, `$1="${ORIGIN}/`);
    return `<entry>
<id>tag:koval.slavekm.pl,${p.date}:${lang}/${p.slug}</id>
<title>${esc(v.title)}</title>
<link rel="alternate" type="text/html" href="${url}"/>
<published>${warsawIso(p.date, p.time)}</published>
<updated>${warsawIso(p.date, p.time)}</updated>
${v.tags.map((tag) => `<category term="${tag}"/>\n`).join('')}<summary>${esc(v.summary)}</summary>
<content type="html">${esc(content)}</content>
</entry>`;
  });
  return `<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="${lang}">
<id>tag:koval.slavekm.pl,2026-12-22:blog/${lang}</id>
<title>${esc(t.feedTitle)}</title>
<subtitle>${esc(t.desc)}</subtitle>
<link rel="self" type="application/atom+xml" href="${ORIGIN}${feedUrl(lang)}"/>
<link rel="alternate" type="text/html" href="${ORIGIN}${blogUrl(lang)}"/>
<updated>${updated}</updated>
<author><name>${esc(AUTHOR)}</name></author>
${entries.join('\n')}
</feed>
`;
}

/** The same posts as RSS 2.0, for readers and people who know feeds under that name. */
function rss(lang, posts, bodies) {
  const t = T[lang];
  const utc = (p) => new Date(warsawIso(p.date, p.time)).toUTCString();
  const items = posts.map((p) => {
    const v = p.text[lang];
    const content = bodies.get(`${lang}/${p.slug}`).replace(/(href|src)="\//g, `$1="${ORIGIN}/`);
    return `<item>
<title>${esc(v.title)}</title>
<link>${ORIGIN}${blogUrl(lang, p.slug)}</link>
<guid isPermaLink="false">tag:koval.slavekm.pl,${p.date}:${lang}/${p.slug}</guid>
<pubDate>${utc(p)}</pubDate>
<dc:creator>${esc(AUTHOR)}</dc:creator>
${v.tags.map((tag) => `<category>${tag}</category>\n`).join('')}<description>${esc(v.summary)}</description>
<content:encoded>${esc(content)}</content:encoded>
</item>`;
  });
  return `<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/">
<channel>
<title>${esc(t.feedTitle)}</title>
<link>${ORIGIN}${blogUrl(lang)}</link>
<description>${esc(t.desc)}</description>
<language>${lang}</language>
<atom:link rel="self" type="application/rss+xml" href="${ORIGIN}${rssUrl(lang)}"/>
${posts.length ? `<lastBuildDate>${utc(posts[0])}</lastBuildDate>\n` : ''}${items.join('\n')}
</channel>
</rss>
`;
}

/** Sources that site/.assetsignore keeps off the web; a post must not link to them. */
const isSource = (rel) => /^(blog\/posts(\/|$)|blog\/[^/]+\.mjs$|deploy(\/|$)|pages(\/|$)|_headers$|\.assetsignore$)/.test(rel);

/** Returns Map(path relative to the site -> content) for every generated file. */
export function build(siteDir = SITE_DIR) {
  const posts = loadPosts(path.join(siteDir, 'blog', 'posts'));
  const out = new Map();
  const bodies = new Map();
  const links = [];
  const rel = (url) => url.slice(1);
  for (const lang of LANGS) {
    const t = T[lang];
    const items = posts.map((p) => {
      const v = p.text[lang];
      return `<article class="post-item"><h2><a href="${blogUrl(lang, p.slug)}">${esc(v.title)}</a></h2>${byline(lang, p.date, p.time)}<p>${esc(v.summary)}</p></article>`;
    });
    out.set(`${rel(blogUrl(lang))}index.html`, layout(lang, '', `${t.feedTitle}`, t.desc,
      `<h1>${t.title}</h1>\n<p class="lead">${esc(t.desc)}</p>\n<p class="feeds">${feedLinks(lang)}</p>\n${items.join('\n')}`));
    for (const p of posts) {
      const v = p.text[lang];
      const found = [];
      const body = mdToHtml(v.body, `${p.slug}/${lang}.md`, found);
      links.push(...found.map((url) => ({ url, where: `${p.slug}/${lang}.md` })));
      bodies.set(`${lang}/${p.slug}`, body);
      out.set(`${rel(blogUrl(lang, p.slug))}index.html`, layout(lang, p.slug, `${v.title} - KOVAL`, v.summary,
        `<p class="crumbs"><a href="${blogUrl(lang)}">${t.title}</a></p>\n<h1>${esc(v.title)}</h1>\n${byline(lang, p.date, p.time)}\n<article class="post-body">\n${body}\n</article>\n<p class="post-links"><a href="${blogUrl(lang)}">${t.back}</a> &middot; ${feedLinks(lang)}</p>`));
    }
    out.set(rel(feedUrl(lang)), feed(lang, posts, bodies));
    out.set(rel(rssUrl(lang)), rss(lang, posts, bodies));
  }
  for (const { url, where } of links) {
    if (!url.startsWith('/')) continue;
    let target = url.split(/[?#]/)[0].slice(1);
    if (target === '' || target.endsWith('/')) target += 'index.html';
    const file = path.join(siteDir, target);
    const onDisk = !isSource(target) && path.normalize(target) === target
      && !/^(pl\/)?blog\//.test(target) && fs.existsSync(file) && fs.statSync(file).isFile();
    if (!out.has(target) && !onDisk) fail(where, `broken internal link: ${url}`);
  }
  return out;
}

/** Files under blog/ and pl/blog/ that no post produces (left over after a rename or removal). */
export function staleFiles(siteDir, out) {
  const stale = [];
  const walk = (dir) => {
    if (!fs.existsSync(path.join(siteDir, dir))) return;
    for (const ent of fs.readdirSync(path.join(siteDir, dir), { withFileTypes: true })) {
      const p = `${dir}/${ent.name}`;
      if (isSource(p)) continue;
      if (ent.isDirectory()) walk(p);
      else if (!out.has(p)) stale.push(p);
    }
  };
  walk('blog');
  walk('pl/blog');
  return stale;
}

/** Writes the output, or with `check` only compares. Returns the list of problems. */
export function run(siteDir = SITE_DIR, check = false) {
  const out = build(siteDir);
  const problems = staleFiles(siteDir, out).map((f) => `stale file, remove it: ${f}`);
  for (const [name, content] of out) {
    const file = path.join(siteDir, name);
    if (check) {
      if (!fs.existsSync(file) || fs.readFileSync(file, 'utf8') !== content) problems.push(`out of date: ${name}`);
    } else {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, content);
    }
  }
  return problems;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const problems = run(SITE_DIR, process.argv.includes('--check'));
    for (const p of problems) console.error(`blog: ${p}`);
    process.exitCode = problems.length ? 1 : 0;
  } catch (e) {
    console.error(e.message);
    process.exitCode = 1;
  }
}
