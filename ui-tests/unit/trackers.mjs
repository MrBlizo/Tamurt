// node ui-tests/unit/trackers.mjs
import { build } from "esbuild";
import assert from "node:assert/strict";
const { outputFiles } = await build({ entryPoints: [new URL("../../ui/src/trackers.ts", import.meta.url).pathname], bundle: true, format: "esm", write: false });
const { withoutTrackers, cleanLink } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));

// openings: what newsletters really carry
const gone = [
  '<img src="https://shop.us1.list-manage.com/track/open.php?u=1&amp;id=2&amp;e=3" height="1" width="1" alt="">',
  '<img src="https://u123.ct.sendgrid.net/wf/open?upn=abc" alt="" width="1" height="1" border="0" style="height:1px !important;width:1px !important;">',
  "<img src='https://e.shop.com/o/p/1:abc/x.gif' style='width: 1px; height:1px'>",
  '<img alt="" src="https://track.customer.io/e/o/abc">',
  '<img src="https://mailtrack.io/trace/mail/abc.png?u=9">',
  '<img src="https://x.org/a.png" style="display:none">',
  '<img src="//t.example.org/open.gif?id=5">',
  '<img src="https://abc.r.eu-west-1.awstrack.me/I0/0102/xyz=1">',
  '<img src="https://news.site.com/pixel.gif?u=1" width=0 height=0>',
];
for (const t of gone) assert.deepEqual([withoutTrackers(`<p>a</p>${t}b`).pictures, withoutTrackers(`<p>a</p>${t}b`).html], [1, "<p>a</p>b"], t);
// real pictures stay, also small ones, lines and pictures inside the email
const stay = [
  '<img src="https://cdn.shop.com/logo.png" width="120" height="40">', '<img src="https://cdn.shop.com/line.gif" width="600" height="1">', '<img src="cid:logo" width="1" height="1">',
  '<img src="https://cdn.shop.com/icons/open.png" width="24" height="24" class="x">', '<img src="https://shop.com/tracking/map.png" width="500">', '<img src="https://cdn.x.org/product.jpg">',
  '<img class="desktop" style="display:none" src="https://cdn.x.org/banner.jpg">', '<img src="data:image/gif;base64,AAAA" width=1 height=1>',
];
for (const t of stay) assert.deepEqual(withoutTrackers(t), { html: t, pictures: 0, links: 0 }, t);

for (const [a, b] of [
  ["https://x.org/a?utm_source=n&amp;id=7&amp;utm_medium=email", "https://x.org/a?id=7"], ["https://x.org/a?utm_source=n#part", "https://x.org/a#part"], ["https://x.org/a?mc_cid=1&mc_eid=2", "https://x.org/a"],
  ["https://www.google.com/url?q=https%3A%2F%2Fx.org%2Fb%3Ffbclid%3D9%26p%3D1&sa=D", "https://x.org/b?p=1"], ["https://x.org/a?q=utm_source&token=abc%3D", "https://x.org/a?q=utm_source&token=abc%3D"],
  ["https://x.org/reset?token=1&spmx=2", "https://x.org/reset?token=1&spmx=2"], ["mailto:a@x.org?subject=utm_source", "mailto:a@x.org?subject=utm_source"], ["https://www.google.com/search?q=https://x.org", "https://www.google.com/search?q=https://x.org"],
  ["https://x.org/%E0%A4%A?utm_id=1", "https://x.org/%E0%A4%A"], ["https://x.org/a?%zz=1&gclid=2", "https://x.org/a?%zz=1"],
]) assert.equal(cleanLink(a), b, a);
const r = withoutTrackers('<a class="b" href="https://x.org/?a=1&amp;utm_source=q">x</a> <a href=\'https://y.org/\'>y</a>');
assert.deepEqual([r.links, r.html], [1, '<a class="b" href="https://x.org/?a=1">x</a> <a href=\'https://y.org/\'>y</a>']);
// a long newsletter doesn't hold up the window
const big = ('<table><tr><td><img src="https://cdn.x.org/p.jpg" width="300" height="200"><a href="https://x.org/p?utm_source=a&amp;id=1">x</a></td></tr></table>').repeat(6000);
const t0 = performance.now(); const n = withoutTrackers(big); const ms = performance.now() - t0;
assert.equal(n.links, 6000); assert.ok(ms < 400, `${ms} ms`);
console.log(`trackers: ok (${Math.round(big.length / 1000)} KB in ${Math.round(ms)} ms)`);
