(() => {
  const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const root = document.documentElement, S = window.Scene;
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  const ua = navigator.userAgent, android = /Android/i.test(ua);
  const NIGHT = (h) => h < 6.5 || h >= 18.6;
  const keep = (k, v) => { try { if (v === undefined) return sessionStorage.getItem(k); sessionStorage.setItem(k, v); } catch { return null; } };
  const localHour = () => { const d = new Date(); return d.getHours() + d.getMinutes() / 60; };
  let hour = keep("hour") ? Number(keep("hour")) : localHour();

  /* ---- pictures of the app are fetched before they are shown, so nothing flashes */
  const small = matchMedia("(max-width: 680px)"), ready = new Map();
  const now = () => (root.dataset.sky === "night" ? "dark" : "light");
  const url = (shot) => `img/${shot}-${now()}.webp`;
  const bring = (shot) => { const u = url(shot); if (!ready.has(u)) { const i = new Image(); i.src = u; ready.set(u, i); } return ready.get(u); };
  const there = (i) => i.complete || new Promise((ok) => { i.addEventListener("load", ok, { once: true }); i.addEventListener("error", ok, { once: true }); });
  let warm = false;
  const bringAll = () => { warm = true; $$("#rooms [data-shot]").forEach((e) => { if (!(small.matches && e.dataset.shot.startsWith("pc-"))) bring(e.dataset.shot); }); };
  /** Changes a picture once the new one is here; until then the old one stays. */
  async function show(img, shot) {
    const u = url(shot);
    img.dataset.shot = shot;
    if (img.getAttribute("src") === u) return true;
    if (warm) { const p = bring(shot); if (!p.complete) await there(p); }
    if (img.dataset.shot !== shot || url(shot) !== u) return false;
    img.src = u; return true;
  }

  /* ---- the hour sets the theme of the whole site, and of the pictures of the app */
  function dress(h) {
    const sky = NIGHT(h) ? "night" : "day";
    if (root.dataset.sky === sky && root.dataset.dressed) return;
    root.dataset.sky = sky; root.dataset.dressed = "1";
    if (warm) bringAll();
    $$("img[data-shot]").forEach((i) => show(i, i.dataset.shot));
  }
  dress(hour);

  const onView = (el, fn, margin = "0px") => { if (!el) return; new IntersectionObserver((es) => es.forEach((e) => fn(e.isIntersecting, e)), { rootMargin: margin }).observe(el); };

  onView($("#rooms"), (v) => { if (v && !warm && !navigator.connection?.saveData) bringAll(); }, "1200px");

  /* ---- top bar */
  const bar = $(".bar");
  if (bar && $(".hero")) { const f = () => bar.classList.toggle("solid", scrollY > 40); addEventListener("scroll", f, { passive: true }); f(); }

  /* ---- hero: drag the sun */
  const hero = $(".hero");
  if (hero) {
    const cv = $("canvas", hero), sun = $(".sun", hero), tag = $("span", sun), night = $(".glass .n", hero), hand = $(".window .hand .n", hero), win = $(".window", hero);
    const back = document.createElement("canvas");
    let geo, shown = false, drawn = -1, raf = 0, used = !!keep("sun");
    const clock = (h) => { const m = Math.round(h * 4) * 15; return `${String(Math.floor(m / 60) % 24).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`; };
    function measure() {
      const { w, h, d } = S.sized(cv), small = w < 680;
      const winTop = win.offsetTop, base = winTop + (small ? 260 : Math.min(340, win.offsetHeight * 0.55));
      const size = small ? 330 : Math.min(620, w * 0.44);
      const text = $(".gets", hero), textEnd = text.offsetTop + text.offsetHeight;
      const lead = $(".lead", hero), clear = Math.max(w * 0.56, lead.offsetLeft + lead.offsetWidth + 104);
      const sky = small ? { x: 48, w: w - 116, base: winTop - 40, h: 62 } : { x: clear, w: w * 0.92 - clear, base: winTop - 70, h: winTop - 70 - 150 };
      geo = { w, h, d, small, base, size, sky, sun: small ? 21 : 34, dune: small ? 90 : 170, calm: S.clamp((textEnd - 20) / base, 0.3, 0.8), under: $(".fine", hero).offsetTop + $(".fine", hero).offsetHeight, aim: { x: w / 2, y: winTop + (small ? 60 : 40) } };
      drawn = -1;
    }
    function paintLand() {
      back.width = cv.width; back.height = cv.height;
      const g = back.getContext("2d"); g.setTransform(geo.d, 0, 0, geo.d, 0, 0);
      const out = S.land(g, geo.w, geo.h, hour, geo);
      const moon = out.sun.up < 0, on = moon ? out.moon : out.sun;
      sun.style.transform = `translate(${on.x}px, ${on.y}px)`;
      if (!used) tag.textContent = moon ? "Drag the moon" : "Drag the sun";
      sun.setAttribute("aria-valuenow", hour.toFixed(2)); sun.setAttribute("aria-valuetext", `${clock(hour)}, ${NIGHT(hour) ? "night" : "day"}`);
      if (used) tag.textContent = clock(hour);
      night.style.opacity = hand.style.opacity = NIGHT(hour) ? 1 : 0;
      dress(hour); drawn = hour;
    }
    const LETTERS = Array.from({ length: 9 }, (_, i) => ({ s: i / 9, left: i % 3 !== 1, y: S.hash(i, 21), p: S.hash(i, 33), big: 0.75 + S.hash(i, 44) * 0.5 }));
    function frame(now) {
      raf = 0;
      if (!shown) return;
      if (drawn !== hour) paintLand();
      const g = cv.getContext("2d");
      g.setTransform(1, 0, 0, 1, 0, 0); g.drawImage(back, 0, 0); g.setTransform(geo.d, 0, 0, geo.d, 0, 0);
      const t = calm.matches ? 9 : now / 1000, { w, aim, small } = geo;
      LETTERS.slice(0, small ? 5 : 9).forEach((l) => {
        const k = (t / 21 + l.s) % 1, e = k * k * (3 - 2 * k);
        const x0 = l.left ? -40 : w + 40, y0 = l.left ? geo.under + 20 + l.y * 140 : geo.base - geo.size * (0.55 + l.y * 0.35), mx = l.left ? w * 0.2 : w * 0.82, my = l.left ? geo.under + 30 : geo.base - geo.size * (0.85 + l.y * 0.3);
        const q = 1 - e, x = q * q * x0 + 2 * q * e * mx + e * e * (aim.x + (l.p - 0.5) * w * 0.3), y = q * q * y0 + 2 * q * e * my + e * e * aim.y + Math.sin(t * 1.3 + l.p * 9) * 5;
        const soar = Math.sin(t * 0.7 + l.p * 20) > 0.35 ? 0.5 : t * (7 + l.p * 2) + l.p * 6;
        S.letter(g, x, y, (0.45 + e * 0.75) * l.big * (small ? 0.75 : 1), soar, (l.left ? 1 : -1) * (0.12 - e * 0.1), S.clamp(k * 14) * S.clamp((1 - k) * 9));
      });
      if (!calm.matches) raf = requestAnimationFrame(frame);
    }
    const kick = () => { if (!raf) raf = requestAnimationFrame(frame); };
    const set = (h, byHand) => { hour = S.wrap(h); if (byHand) { used = true; keep("sun", "1"); keep("hour", hour); } kick(); };
    measure(); addEventListener("resize", () => { measure(); kick(); });
    document.fonts?.ready.then(() => { measure(); kick(); });
    onView(hero, (v) => { shown = v; if (v) kick(); });
    // the day begins, and stops at the visitor's own hour
    let intro = !calm.matches && !keep("hour");
    if (intro) {
      const to = hour < S.RISE ? hour + 24 : hour, from = S.RISE, t0 = performance.now(); hour = from;
      const run = (n) => { if (!intro) return; const k = S.clamp((n - t0) / 2600); set(from + (to - from) * S.ease(k)); if (k < 1) requestAnimationFrame(run); else intro = false; };
      requestAnimationFrame(run);
    }
    /* The hand turns the dial. Across the sky the sun stays under the pointer; past the edge, or down at the edge, it goes
       behind the land, and the moon comes up on the other side. */
    let held = null;
    const angle = (x, y) => {
      const { sky } = geo, nx = (x - sky.x - sky.w / 2) / (sky.w / 2), below = Math.max(0, (y - sky.base - 26) / (sky.h + 26));
      const past = Math.max(0, Math.abs(nx) - 1) * 1.6 + below * S.clamp((Math.abs(nx) - 0.6) / 0.4) * 1.1;
      return Math.acos(-S.clamp(nx, -1, 1)) + Math.sign(nx) * Math.min(past, Math.PI * 0.9);
    };
    const at = (e) => { const b = hero.getBoundingClientRect(); return [e.clientX - b.left, e.clientY - b.top]; };
    const drag = (e) => { const [x, y] = at(e); set(S.hourAt(angle(x - held.dx, y - held.dy) + held.moon), true); };
    sun.addEventListener("pointerdown", (e) => {
      intro = false; e.preventDefault(); sun.focus({ preventScroll: true }); sun.setPointerCapture(e.pointerId);
      const t = S.turn(hour), moon = t > Math.PI ? Math.PI : 0, a = t - moon, { sky } = geo, [x, y] = at(e);
      held = { moon, dx: x - (sky.x + (sky.w / 2) * (1 - Math.cos(a))), dy: y - (sky.base + 26 - Math.sin(a) * (sky.h + 26)) }; sun.onpointermove = drag;
    });
    const stop = () => { sun.onpointermove = null; }; sun.addEventListener("pointerup", stop); sun.addEventListener("pointercancel", stop);
    sun.addEventListener("keydown", (e) => { const step = { ArrowRight: 0.5, ArrowUp: 0.5, ArrowLeft: -0.5, ArrowDown: -0.5, PageUp: 3, PageDown: -3, Home: "sunrise", End: "night" }[e.key]; if (step) { intro = false; e.preventDefault(); set(step === "sunrise" ? S.RISE + 2 : step === "night" ? 23.5 : hour + step, true); } });
  }

  /* ---- tabs, for the rooms and for the downloads */
  $$("[role=tablist]").forEach((list) => {
    const tabs = $$("[role=tab]", list), crest = $(".crest", list);
    const mark = () => { const t = tabs.find((x) => x.getAttribute("aria-selected") === "true"); if (crest) crest.style.transform = `translateX(${t.offsetLeft + t.offsetWidth / 2 - 30}px)`; };
    const panel = (t) => document.getElementById(t.getAttribute("aria-controls"));
    function pick(t, focus) {
      const old = tabs.find((x) => x.getAttribute("aria-selected") === "true");
      if (focus) t.focus();
      if (old === t) return;
      tabs.forEach((x) => { const on = x === t; x.setAttribute("aria-selected", on); x.tabIndex = on ? 0 : -1; });
      const open = () => {
        const shown = tabs.map(panel).find((p) => !p.hidden), from = $(".stage", shown), was = from && $(".pc img", from);
        if (t.getAttribute("aria-selected") !== "true" || shown === panel(t)) return;
        if (from) look(panel(t), null);
        shown.hidden = true; panel(t).hidden = false;
        if (was) wipe($(".stage", panel(t)), was);
      };
      const pics = $$("img[data-shot]", panel(t)).filter((i) => !(small.matches && i.dataset.shot.startsWith("pc-"))).map((i) => bring(i.dataset.home || i.dataset.shot));
      if (pics.every((i) => i.complete)) open(); else Promise.race([Promise.all(pics.map(there)), new Promise((ok) => setTimeout(ok, 900))]).then(open);
      mark();
      if (list.scrollWidth > list.clientWidth) list.scrollTo({ left: t.offsetLeft - list.clientWidth / 2 + t.offsetWidth / 2, behavior: calm.matches ? "auto" : "smooth" });
    }
    tabs.forEach((t, i) => {
      t.tabIndex = i ? -1 : 0; panel(t).hidden = !!i;
      t.addEventListener("click", () => pick(t));
      t.addEventListener("keydown", (e) => { const n = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key]; if (n !== undefined) { e.preventDefault(); pick(tabs[(n + tabs.length) % tabs.length], true); } });
    });
    mark(); addEventListener("resize", mark); document.fonts?.ready.then(mark);
    list.pick = pick;
  });
  if (android) { const t = $("#t-android"); t?.closest("[role=tablist]").pick(t); }

  /* ---- the old picture falls apart in diamonds, as swipes do in the app */
  function wipe(stage, img) {
    const pc = $(".pc", stage);
    if (calm.matches || !img?.complete || !img.naturalWidth || !pc.offsetWidth) return;
    $("canvas", stage)?.remove();
    const cv = document.createElement("canvas"); cv.width = pc.offsetWidth; cv.height = pc.offsetHeight;
    Object.assign(cv.style, { left: 0, top: 0, width: cv.width + "px", height: cv.height + "px", borderRadius: "9px" });
    stage.append(cv);
    const g = cv.getContext("2d"), old = document.createElement("canvas"); old.width = cv.width; old.height = cv.height;
    const o = old.getContext("2d");
    const [z, x, y] = (img.dataset.now || "1 0 0").split(" ").map(Number);
    o.drawImage(img, x * cv.width, y * cv.height, cv.width * z, cv.height * z);
    const t0 = performance.now();
    (function step(n) {
      const k = S.clamp((n - t0) / 620);
      g.globalCompositeOperation = "source-over"; g.clearRect(0, 0, cv.width, cv.height); g.drawImage(old, 0, 0);
      g.globalCompositeOperation = "destination-out"; g.fill(S.tiles(cv.width, cv.height, k, 12));
      if (k < 1 && cv.isConnected) requestAnimationFrame(step); else cv.remove();
    })(t0);
  }
  /** Shows one spot of the picture up close, or the whole again. */
  function look(room, btn) {
    const stage = $(".stage", room), img = $(".pc img", stage);
    $$(".looks button", room).forEach((b) => b.setAttribute("aria-pressed", b === btn));
    const shot = btn?.dataset.shot || img.dataset.home || img.dataset.shot;
    img.dataset.home ||= img.dataset.shot;
    if (shot !== img.dataset.shot) { if (img.complete && !room.hidden) wipe(stage, img); show(img, shot); }
    if (!btn?.dataset.at) { img.style.transform = ""; img.dataset.now = "1 0 0"; stage.classList.remove("near"); return; }
    const [x, y, z] = btn.dataset.at.split(" ").map(Number);
    const tx = S.clamp(0.5 - (x / 1440) * z, 1 - z, 0), ty = S.clamp(0.5 - (y / 860) * z, 1 - z, 0);
    img.style.transform = `translate(${tx * 100}%, ${ty * 100}%) scale(${z})`; img.dataset.now = `${z} ${tx} ${ty}`; stage.classList.add("near");
  }
  $$(".room").forEach((r) => $$(".looks button", r).forEach((b) => b.addEventListener("click", () => look(r, b.getAttribute("aria-pressed") === "true" ? null : b))));

  /* ---- the inbox to clear */
  const tray = $(".tray");
  if (tray) {
    const cv = $("canvas", tray), ul = $("ul", tray), note = $(".note"), seed = ul.innerHTML;
    let now = 5.2, want = 5.2, raf = 0, last = null, total = 0;
    const paint = () => { const { g, w, h } = S.sized(cv); S.land(g, w, h, now, { base: h - 130, size: 190, sky: { x: -w * 0.42, w: w * 2.4, base: h - 170, h: 150 }, sun: 26, dune: 70, calm: 0.2 }); };
    const rise = () => { raf = 0; now += (want - now) * (calm.matches ? 1 : 0.045); paint(); if (Math.abs(want - now) > 0.01) raf = requestAnimationFrame(rise); };
    const sky = () => { const left = $$(".mail:not(.gone)", ul).length; want = 5.2 + (1 - left / total) * 4.6; tray.classList.toggle("done", !left); if (!raf) raf = requestAnimationFrame(rise); return left; };
    const say = (what, row) => { last = row; const left = sky(); note.innerHTML = ""; note.append(`${what}. ${left ? left + " left." : ""} `); const u = document.createElement("button"); u.textContent = "Undo"; u.onclick = () => { last.classList.remove("gone"); $(".face", last).style.transform = ""; $("canvas", last).getContext("2d").clearRect(0, 0, 9999, 999); $$(".what", last).forEach((x) => (x.style.opacity = 0)); last.inert = false; sky(); note.textContent = "It's back."; }; note.append(u); };
    function sweep(row, dx) {
      const c = $("canvas", row), { g, w, h } = S.sized(c), a = dx > 0; g.clearRect(0, 0, w, h);
      g.save(); if (!a) { g.translate(w, 0); g.scale(-1, 1); }
      const lg = g.createLinearGradient(0, 0, w, 0); (a ? ["#0f3d38", "#1f7a66"] : ["#b4460f", "#f4a043"]).forEach((x, i) => lg.addColorStop(i, x)); g.fillStyle = lg;
      g.fill(S.tiles(w, h, S.clamp((Math.abs(dx) + 20) / (w * 1.15)))); g.restore();
      const k = S.clamp((Math.abs(dx) - 40) / 60); $(".what.a", row).style.opacity = a ? k : 0; $(".what.b", row).style.opacity = a ? 0 : k;
    }
    function leave(row, dir) {
      const f = $(".face", row), w = row.offsetWidth; let x = new DOMMatrix(getComputedStyle(f).transform).m41; f.classList.remove("back"); row.inert = true;
      const end = () => { row.classList.add("gone"); say(dir > 0 ? "Archived" : "Snoozed until tomorrow", row); };
      if (calm.matches) return end();
      (function go() { x += dir * Math.max(26, (w - Math.abs(x)) * 0.16); f.style.transform = `translateX(${x}px)`; sweep(row, x); if (Math.abs(x) < w + 10) requestAnimationFrame(go); else end(); })();
    }
    function wire() {
      total = $$(".mail", ul).length;
      $$(".mail", ul).forEach((row) => {
        const f = $(".face", row); let x0 = 0, dx = 0, on = false;
        f.addEventListener("pointerdown", (e) => { if (e.target.closest("button")) return; on = true; x0 = e.clientX; dx = 0; f.classList.remove("back"); f.setPointerCapture(e.pointerId); });
        f.addEventListener("pointermove", (e) => { if (!on) return; dx = e.clientX - x0; f.style.transform = `translateX(${dx}px)`; sweep(row, dx); });
        const up = () => { if (!on) return; on = false; if (Math.abs(dx) > Math.min(120, row.offsetWidth * 0.28)) leave(row, Math.sign(dx)); else { f.classList.add("back"); f.style.transform = ""; $$(".what", row).forEach((x) => (x.style.opacity = 0)); } };
        f.addEventListener("pointerup", up); f.addEventListener("pointercancel", up);
        $$(".do button", row).forEach((b, i) => b.addEventListener("click", () => { const next = $$(".mail:not(.gone)", ul).find((r) => r !== row); leave(row, i ? -1 : 1); (next ? $(".do button", next) : $(".empty button"))?.focus({ preventScroll: true }); }));
      });
    }
    $(".empty button").addEventListener("click", () => { ul.innerHTML = seed; wire(); sky(); note.textContent = ""; });
    wire(); onView(tray, (v) => v && paint(), "200px"); addEventListener("resize", paint);
  }

  /* ---- find a feature */
  const find = $(".find input");
  if (find) {
    const items = $$(".all li"), out = $(".find output"); items.forEach((l) => (l.dataset.t = l.textContent));
    find.addEventListener("input", () => {
      const q = find.value.trim().toLowerCase(), words = q.split(/\s+/).filter(Boolean); let n = 0;
      items.forEach((l) => {
        const t = l.dataset.t, ok = words.every((w) => (t + " " + l.closest("section").firstElementChild.textContent).toLowerCase().includes(w)); l.hidden = !ok; if (ok) n++;
        l.textContent = ""; let i = 0; const low = t.toLowerCase(), w = words[0], p = w ? low.indexOf(w) : -1;
        if (ok && p >= 0) { l.append(t.slice(i, p)); const m = document.createElement("mark"); m.textContent = t.slice(p, p + w.length); l.append(m, t.slice(p + w.length)); } else l.append(t);
      });
      $$(".all section").forEach((s) => (s.hidden = !$$("li", s).some((l) => !l.hidden)));
      out.textContent = q ? (n ? `${n} found` : "Nothing by that name") : "";
    });
  }

  /* ---- the logo puts itself together once; the footer's night */
  const build = $(".build"); onView(build, (v) => v && build.classList.add("on"), "-22% 0px");
  const foot = $(".foot canvas");
  if (foot) { const p = () => { const { g, w, h } = S.sized(foot); S.land(g, w, h, 1.2, { base: h - 70, size: Math.min(300, h * 0.62), sky: { x: w * 0.1, w: w * 0.8, base: h * 0.7, h: h * 0.62 }, sun: w < 680 ? 16 : 24, dune: w < 680 ? 50 : 90, calm: 0.3 }); }; onView(foot, (v) => v && p(), "300px"); addEventListener("resize", p); }

  /* ---- versions: where you are */
  $$(".versions section").forEach((s) => onView(s, (v) => { if (v) $$(".versions aside a").forEach((a) => a.classList.toggle("on", a.hash === "#" + s.id)); }, "-20% 0px -70% 0px"));

  /* ---- downloads: straight to the newest files on GitHub; without an answer the links lead to the release page */
  const gets = $$("[data-get]");
  if (gets.length) fetch("https://api.github.com/repos/MrBlizo/tamurt/releases/latest").then((r) => (r.ok ? r.json() : null)).then((r) => {
    if (!r) return;
    const file = (re) => r.assets.find((a) => re.test(a.name))?.browser_download_url, urls = { windows: file(/setup\.exe$/), android: file(/android\.apk$/) };
    gets.forEach((a) => { if (urls[a.dataset.get]) a.href = urls[a.dataset.get]; });
    $$("[data-version]").forEach((e) => (e.textContent = "Version " + r.tag_name.replace(/^v/, "")));
  }).catch(() => {});
  if (android) { const b = $$(".hero .gets a"); if (b.length > 1) { b[1].classList.remove("line"); b[0].classList.add("line"); b[0].before(b[1]); } }
})();
