// node --test site/blog/test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { build, run, mdToHtml, AUTHOR, SITE_DIR } from './blog.mjs';

const post = (over = {}, body = 'Text.') => {
  const meta = { title: 'T', author: AUTHOR, date: '2026-12-22', summary: 'S', ...over };
  return `---\n${Object.entries(meta).map(([k, v]) => `${k}: ${v}`).join('\n')}\n---\n\n${body}\n`;
};

function fixture(files) {
  const site = fs.mkdtempSync(path.join(os.tmpdir(), 'koval-blog-'));
  const dir = path.join(site, 'blog', 'posts', '2026-12-22-a');
  fs.mkdirSync(dir, { recursive: true });
  for (const [name, text] of Object.entries(files)) fs.writeFileSync(path.join(dir, name), text);
  return site;
}
const both = (over, body) => fixture({ 'en.md': post(over, body), 'pl.md': post(over, body) });

test('a valid post gives pages and feeds in both languages', () => {
  const out = build(both());
  assert.deepEqual([...out.keys()].sort(), [
    'blog/2026-12-22-a/index.html', 'blog/feed.xml', 'blog/index.html', 'blog/rss.xml',
    'pl/blog/2026-12-22-a/index.html', 'pl/blog/feed.xml', 'pl/blog/index.html', 'pl/blog/rss.xml',
  ]);
});

test('wrong or missing author fails', () => {
  assert.throws(() => build(both({ author: 'Somebody Else' })), /only allowed author/);
  assert.throws(() => build(both({ author: '' })), /only allowed author/);
});

test('missing language fails', () => {
  assert.throws(() => build(fixture({ 'en.md': post() })), /missing language: pl\.md/);
  assert.throws(() => build(fixture({ 'pl.md': post() })), /missing language: en\.md/);
});

test('raw HTML and script are escaped in pages and feeds', () => {
  const out = build(both({ title: '<script>t()</script>' }, '<script>alert(1)</script> <img src=x onerror=a>\n\n`<b>`\n\n```\n<iframe>\n```'));
  for (const [name, text] of out) assert.doesNotMatch(text, /<script|<img (?!src="\/logo\/koval-light\.svg" )|<iframe|<b>/, name);
  assert.match(out.get('blog/2026-12-22-a/index.html'), /&lt;script&gt;alert\(1\)/);
});

test('only https and site-relative links', () => {
  for (const url of ['javascript:alert', 'http://example.com/', '//example.com/', '/\\example.com', 'data:text/html,x', 'relative.html']) {
    assert.throws(() => mdToHtml(`[x](${url})`, 'f'), /https or site-relative/, url);
  }
  assert.match(mdToHtml('[x](https://example.com/?a=1&b=2)', 'f'), /href="https:\/\/example\.com\/\?a=1&amp;b=2"/);
});

test('broken internal link fails, a good one passes', () => {
  assert.throws(() => build(both({}, '[x](/nothing/)')), /broken internal link/);
  assert.throws(() => build(both({}, '[x](/blog/posts/2026-12-22-a/en.md)')), /broken internal link/);
  build(both({}, '[x](/blog/2026-12-22-a/) [y](/pl/blog/)'));
});

test('an image is a described file of this site, absolute in the feeds', () => {
  const site = both({}, 'Text.\n\n![A "small" <computer>](/img/a.jpg)');
  assert.throws(() => build(site), /broken internal link/);
  fs.mkdirSync(path.join(site, 'img'));
  fs.writeFileSync(path.join(site, 'img', 'a.jpg'), 'x');
  const out = build(site);
  assert.match(out.get('blog/2026-12-22-a/index.html'), /<img src="\/img\/a\.jpg" alt="A &quot;small&quot; &lt;computer&gt;" loading="lazy">/);
  assert.ok(out.get('blog/feed.xml').includes('src=&quot;https://koval.slavekm.pl/img/a.jpg'));
  for (const bad of ['![](/img/a.jpg)', '![x](https://example.com/a.jpg)', '![x](/img/../a.jpg)', 'text ![x](/img/a.jpg)']) assert.throws(() => mdToHtml(bad, 'f'), /image/, bad);
});

test('--check sees edited and stale output', () => {
  const site = both();
  assert.deepEqual(run(site), []);
  assert.deepEqual(run(site, true), []);
  fs.appendFileSync(path.join(site, 'blog', 'index.html'), 'x');
  fs.mkdirSync(path.join(site, 'blog', 'gone'));
  fs.writeFileSync(path.join(site, 'blog', 'gone', 'index.html'), 'x');
  assert.deepEqual(run(site, true).sort(), ['out of date: blog/index.html', 'stale file, remove it: blog/gone/index.html']);
});

test('the committed output matches the committed posts', () => {
  assert.deepEqual(run(SITE_DIR, true), []);
});
