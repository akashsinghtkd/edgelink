// EdgeLink website: downloads, scroll effects and the drag-to-arrange demo.

// ---------------------------------------------------------------- config
// Set `repo` to "your-github-username/edgelink" once the GitHub repository exists.
// The buttons then always download the newest release.
const CONFIG = {
  repo: "akashsinghtkd/edgelink",
  version: "0.8.0",
  macFile: "EdgeLink-mac.zip",
  winFile: "EdgeLink-Setup.exe",
  // The Microsoft Store ID (12 characters, like 9NBLGGH4NNS1), from Partner Center ›
  // Product identity or the end of the app's Store link. Leave empty until the app
  // has passed certification; the Windows card then shows only the installer.
  storeId: "",
};
const storeUrl = CONFIG.storeId ? `https://apps.microsoft.com/detail/${CONFIG.storeId}?mode=direct` : null;

const releases = CONFIG.repo ? `https://github.com/${CONFIG.repo}/releases` : null;
const downloadUrl = (os) =>
  releases ? `${releases}/latest/download/${os === "mac" ? CONFIG.macFile : CONFIG.winFile}` : null;

// ------------------------------------------------------------- downloads
const isWindows = /Windows/i.test(navigator.userAgent);
const isMac = /Macintosh|Mac OS X/i.test(navigator.userAgent) && !/iPhone|iPad/i.test(navigator.userAgent);

document.querySelectorAll("[data-dl]").forEach((a) => {
  const os = a.dataset.dl;
  const inDownloadSection = a.closest("#download");
  const url = downloadUrl(os);
  if (inDownloadSection) {
    if (url) {
      a.href = url;
    } else {
      a.removeAttribute("href");
      a.setAttribute("aria-disabled", "true");
      a.title = "Download available soon";
      a.textContent = "Coming soon";
      a.style.opacity = ".6";
      a.style.pointerEvents = "none";
    }
  }
});
// Once EdgeLink is in the Microsoft Store, that's the main Windows download
// (no SmartScreen warning, automatic updates); the installer stays as a second choice.
if (storeUrl) {
  const store = document.getElementById("dl-store");
  store.href = storeUrl;
  store.hidden = false;
  document.getElementById("dl-store-help").hidden = false;
  const exe = document.getElementById("dl-exe");
  exe.className = "btn btn-outline btn-lg block";
  exe.textContent = "Or download the installer";
  document.getElementById("dl-exe-help").querySelector("summary").textContent = "Using the installer instead?";
}
// Tell Google Tag Manager about real downloads (not the buttons that only scroll to
// the download section). In GTM, use a Custom Event trigger named "edgelink_download";
// the variables are download_os (mac / windows) and download_type (zip / installer / store).
document.querySelectorAll("#download [data-dl], #dl-store").forEach((a) => {
  a.addEventListener("click", () => {
    const os = a.id === "dl-store" || a.dataset.dl === "win" ? "windows" : "mac";
    const type = a.id === "dl-store" ? "store" : os === "mac" ? "zip" : "installer";
    (window.dataLayer = window.dataLayer || []).push({
      event: "edgelink_download",
      download_os: os,
      download_type: type,
      download_version: CONFIG.version,
    });
  });
});
// Highlight the visitor's own system.
const mine = isWindows ? "win" : isMac ? "mac" : null;
if (mine) {
  document.getElementById(mine === "mac" ? "dl-mac" : "dl-win")?.classList.add("recommended");
  // In the hero, put their system's button first and make it the primary one.
  const cta = document.querySelector(".hero .cta");
  const primary = cta?.querySelector(`[data-dl="${mine}"]`);
  const other = cta?.querySelector(`[data-dl="${mine === "mac" ? "win" : "mac"}"]`);
  if (primary && other) {
    primary.className = "btn btn-primary btn-lg";
    other.className = "btn btn-ghost btn-lg";
    cta.prepend(primary);
  }
}
const all = document.getElementById("dl-all");
const src = document.getElementById("src-link");
if (releases) {
  all.href = releases;
  src.href = `https://github.com/${CONFIG.repo}`;
} else {
  all.parentElement.textContent = `Latest version ${CONFIG.version}`;
  document.getElementById("src-wrap").remove();
}
document.getElementById("year").textContent = new Date().getFullYear();

// --------------------------------------------------------------- nav bar
const nav = document.getElementById("nav");
const hero = document.querySelector(".hero");
const onScroll = () => {
  nav.classList.toggle("scrolled", window.scrollY > 8);
  nav.classList.toggle("solid", window.scrollY > hero.offsetHeight - 80);
};
window.addEventListener("scroll", onScroll, { passive: true });
onScroll();

// --------------------------------------------------------- reveal on scroll
const io = new IntersectionObserver(
  (entries) => {
    for (const e of entries) {
      if (e.isIntersecting) {
        e.target.classList.add("in");
        io.unobserve(e.target);
      }
    }
  },
  { threshold: 0.12, rootMargin: "0px 0px -40px 0px" },
);
document.querySelectorAll(".reveal").forEach((el, i) => {
  // Small stagger for siblings in the same grid.
  const sibs = el.parentElement ? [...el.parentElement.children].filter((c) => c.classList.contains("reveal")) : [];
  el.style.transitionDelay = `${Math.min(sibs.indexOf(el), 6) * 70}ms`;
  io.observe(el);
});

// ------------------------------------------------------ arrangement demo
(function arrangeDemo() {
  const box = document.getElementById("arrange-demo");
  const mac = document.getElementById("ad-mac");
  const pc = document.getElementById("ad-pc");
  const edge = document.getElementById("ad-edge");
  const ghost = document.getElementById("ad-ghost");
  const hint = document.getElementById("ad-hint");
  if (!box) return;

  const MAC = { w: 1710, h: 1112 };
  const PC = { w: 1920, h: 1080 };
  let L; // layout in px
  // PC position relative to the Mac's top-left, in Mac-height units (survives resizes).
  let rel = { x: MAC.w / MAC.h, y: 0.22 };

  function layout() {
    const W = box.clientWidth, H = box.clientHeight;
    const s = Math.min(W / 4600, H / 2900);
    const m = { w: MAC.w * s, h: MAC.h * s };
    const p = { w: PC.w * s, h: PC.h * s };
    m.x = (W - m.w - p.w) / 2; // the pair starts centred, PC to the right
    m.y = H * 0.5 - m.h / 2;
    L = { W, H, m, p };
    place(mac, m.x, m.y, m.w, m.h);
    pc.style.width = `${p.w}px`;
    pc.style.height = `${p.h}px`;
    ghost.style.width = `${p.w}px`;
    ghost.style.height = `${p.h}px`;
    setPc(m.x + rel.x * m.h, m.y + rel.y * m.h);
    drawEdge();
  }

  function place(el, x, y, w, h) {
    el.style.left = `${x}px`;
    el.style.top = `${y}px`;
    if (w) el.style.width = `${w}px`;
    if (h) el.style.height = `${h}px`;
  }

  let pos = { x: 0, y: 0 };
  function setPc(x, y) {
    pos = { x, y };
    place(pc, x, y);
  }

  // Nearest spot where the PC touches the Mac along at least 20% of an edge.
  function snap(x, y) {
    const { m, p } = L;
    const ovH = 0.2 * Math.min(m.h, p.h), ovW = 0.2 * Math.min(m.w, p.w);
    const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
    const alignY = (v) => {
      for (const t of [m.y, m.y + m.h - p.h, m.y + (m.h - p.h) / 2]) if (Math.abs(v - t) < 14) return t;
      return v;
    };
    const alignX = (v) => {
      for (const t of [m.x, m.x + m.w - p.w, m.x + (m.w - p.w) / 2]) if (Math.abs(v - t) < 14) return t;
      return v;
    };
    const cands = [
      { x: m.x + m.w, y: alignY(clamp(y, m.y - p.h + ovH, m.y + m.h - ovH)) },
      { x: m.x - p.w, y: alignY(clamp(y, m.y - p.h + ovH, m.y + m.h - ovH)) },
      { x: alignX(clamp(x, m.x - p.w + ovW, m.x + m.w - ovW)), y: m.y - p.h },
      { x: alignX(clamp(x, m.x - p.w + ovW, m.x + m.w - ovW)), y: m.y + m.h },
    ].map((c) => ({
      x: clamp(c.x, 4, L.W - p.w - 4),
      y: clamp(c.y, 4, L.H - p.h - 4),
    }));
    let best = cands[0], bd = Infinity;
    for (const c of cands) {
      const d = Math.hypot(c.x - x, c.y - y);
      if (d < bd) { bd = d; best = c; }
    }
    return best;
  }

  function sharedEdge(r) {
    const { m, p } = L;
    const eps = 1.5;
    const ox0 = Math.max(m.x, r.x), ox1 = Math.min(m.x + m.w, r.x + p.w);
    const oy0 = Math.max(m.y, r.y), oy1 = Math.min(m.y + m.h, r.y + p.h);
    if (Math.abs(r.x - (m.x + m.w)) < eps && oy1 > oy0) return { x: m.x + m.w - 3, y: oy0, w: 6, h: oy1 - oy0 };
    if (Math.abs(r.x + p.w - m.x) < eps && oy1 > oy0) return { x: m.x - 3, y: oy0, w: 6, h: oy1 - oy0 };
    if (Math.abs(r.y - (m.y + m.h)) < eps && ox1 > ox0) return { x: ox0, y: m.y + m.h - 3, w: ox1 - ox0, h: 6 };
    if (Math.abs(r.y + p.h - m.y) < eps && ox1 > ox0) return { x: ox0, y: m.y - 3, w: ox1 - ox0, h: 6 };
    return null;
  }

  function drawEdge() {
    const e = sharedEdge(pos);
    edge.style.opacity = e ? 1 : 0;
    if (e) place(edge, e.x, e.y, e.w, e.h);
    hint.style.left = `${pos.x + L.p.w / 2 - 30}px`;
    hint.style.top = `${pos.y + L.p.h + 8}px`;
  }

  function commit(target) {
    pc.classList.add("snapping");
    setPc(target.x, target.y);
    rel = { x: (target.x - L.m.x) / L.m.h, y: (target.y - L.m.y) / L.m.h };
    edge.style.opacity = 0;
    setTimeout(() => {
      pc.classList.remove("snapping");
      drawEdge();
    }, 360);
  }

  let drag = null;
  pc.addEventListener("pointerdown", (e) => {
    drag = { dx: e.clientX - pos.x, dy: e.clientY - pos.y };
    pc.setPointerCapture(e.pointerId);
    pc.classList.add("dragging");
    hint.style.opacity = 0;
    edge.style.opacity = 0;
  });
  pc.addEventListener("pointermove", (e) => {
    if (!drag) return;
    setPc(e.clientX - drag.dx, e.clientY - drag.dy);
    const t = snap(pos.x, pos.y);
    place(ghost, t.x, t.y);
    ghost.style.opacity = 1;
  });
  const end = () => {
    if (!drag) return;
    drag = null;
    pc.classList.remove("dragging");
    ghost.style.opacity = 0;
    commit(snap(pos.x, pos.y));
  };
  pc.addEventListener("pointerup", end);
  pc.addEventListener("pointercancel", end);
  pc.addEventListener("keydown", (e) => {
    const step = 24;
    const d = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
    if (!d) return;
    e.preventDefault();
    hint.style.opacity = 0;
    // Moving past the Mac swings the PC round to the other side.
    commit(snap(pos.x + d[0] * (Math.abs(d[0]) ? 4 : 1), pos.y + d[1] * (Math.abs(d[1]) ? 4 : 1)));
  });

  new ResizeObserver(layout).observe(box);
  layout();
})();
