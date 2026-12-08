// Convile panel: the radial format picker and the result card.
//
// The Rust side shows this (transparent) window along the right screen edge
// when a drag reaches it; Tauri then reports the drag to us with file paths
// and cursor positions, and we draw the ring.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const webview = window.__TAURI__.webview.getCurrentWebview();

// ------------------------------------------------------------ look & feel

const R_OUT = 150; // outer radius of the ring
const R_IN = 66; // radius of the hub
const SLICE_IN = R_IN + 8;
const SLICE_OUT = R_OUT - 6;
const GAP = 4; // px between slices
const HOT_PUSH = 9; // px a hovered slice moves outwards
const EDGE_OFFSET = 192; // ring centre, measured from the screen edge
const SVGNS = "http://www.w3.org/2000/svg";

const COLORS = {
  pdf: "#F2545B",
  docx: "#4A8CFF", doc: "#4A8CFF", odt: "#38A3E8", rtf: "#7C8CFF", txt: "#A3ABBD", html: "#FF8A3D",
  xlsx: "#22C55E", xlsm: "#22C55E", xls: "#22C55E", ods: "#4ADE80",
  csv: "#14B8A6", tsv: "#2DD4BF", json: "#F5B83D",
  pptx: "#FF7043", ppt: "#FF7043", odp: "#FF9A6B",
  png: "#A78BFA", jpg: "#F59E0B", webp: "#EC4899", gif: "#22D3EE", bmp: "#94A3B8",
  tiff: "#818CF8", ico: "#FACC15", tga: "#94A3B8", qoi: "#94A3B8",
  mp3: "#FF5C8A", wav: "#38BDF8", flac: "#34D399", ogg: "#C084FC", m4a: "#FB923C", opus: "#E879F9",
  aac: "#FB923C", aiff: "#60A5FA", wma: "#94A3B8", ape: "#94A3B8", wv: "#94A3B8", ac3: "#94A3B8", amr: "#94A3B8",
  mp4: "#F43F5E", m4v: "#F43F5E", mov: "#A3A3A3", webm: "#4ADE80", mkv: "#818CF8", avi: "#94A3B8",
};
const color = (ext) => COLORS[ext] || "#7D869A";

// 24×24 line icons
const GLYPHS = {
  doc: "M7 3h7l5 5v13H7z M14 3v5h5 M10 13h6 M10 17h6",
  sheet: "M4 5h16v14H4z M4 10h16 M4 15h16 M10 5v14",
  image: "M4 5h16v14H4z M4 16l5-5 4 4 3-3 4 4 M15.5 9.5h.01",
  slides: "M3 5h18v11H3z M12 16v4 M8 20h8",
  data: "M9 4c-2 0-3 1-3 3v3c0 1-1 2-2 2 1 0 2 1 2 2v3c0 2 1 3 3 3 M15 4c2 0 3 1 3 3v3c0 1 1 2 2 2-1 0-2 1-2 2v3c0 2-1 3-3 3",
  text: "M5 6h14 M5 10h14 M5 14h14 M5 18h9",
  audio: "M3 12h2 M7 8v8 M11 4v16 M15 7v10 M19 10v4",
  video: "M3 6h13v12H3z M16 10l5-3v10l-5-3",
  file: "M7 3h7l5 5v13H7z M14 3v5h5",
};
const KIND = {
  pdf: "doc", docx: "doc", doc: "doc", odt: "doc", rtf: "doc", html: "doc", txt: "text",
  xlsx: "sheet", xlsm: "sheet", xls: "sheet", ods: "sheet", csv: "sheet", tsv: "sheet",
  json: "data",
  pptx: "slides", ppt: "slides", odp: "slides",
  png: "image", jpg: "image", webp: "image", gif: "image", bmp: "image", tiff: "image",
  ico: "image", tga: "image", qoi: "image",
  mp3: "audio", wav: "audio", flac: "audio", ogg: "audio", m4a: "audio", opus: "audio", aac: "audio",
  aiff: "audio", wma: "audio", ape: "audio", wv: "audio", ac3: "audio", amr: "audio",
  mp4: "video", m4v: "video", mov: "video", webm: "video", mkv: "video", avi: "video",
};
const glyph = (ext) => GLYPHS[KIND[ext]] || GLYPHS.file;

const CHECK = "M6 12.5l4 4 8-9";
const CROSS = "M7 7l10 10 M17 7L7 17";

// ------------------------------------------------------------ state

const stage = document.getElementById("stage");
const toastEl = document.getElementById("toast");

let phase = "idle"; // idle | ring | busy | toast
let drag = null; // { paths, info, cx, cy, hot, ring, hub, slices }
let toastTimer = null;
let infoRequest = 0;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function el(tag, attrs = {}, ...children) {
  const svg = ["svg", "g", "path", "circle", "text", "defs", "radialGradient", "stop"].includes(tag);
  const node = svg ? document.createElementNS(SVGNS, tag) : document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "style" && typeof v === "object") {
      for (const [p, val] of Object.entries(v)) node.style.setProperty(p, val);
    } else if (k === "text") {
      node.textContent = v;
    } else if (k.startsWith("on")) {
      node.addEventListener(k.slice(2), v);
    } else {
      node.setAttribute(k, v);
    }
  }
  for (const c of children) if (c) node.append(c);
  return node;
}

function setBody(cls) {
  document.body.className = cls;
}

const fileName = (p) => p.split(/[\\/]/).pop();

// ------------------------------------------------------------ geometry

function sectorPath(a0, a1, r0, r1) {
  // Trim each end so neighbouring slices keep a constant GAP between them.
  const t0 = GAP / 2 / r0;
  const t1 = GAP / 2 / r1;
  const pt = (a, r) => `${(Math.cos(a) * r).toFixed(2)} ${(Math.sin(a) * r).toFixed(2)}`;
  const large = (a, b) => (b - a > Math.PI ? 1 : 0);
  if (a1 - a0 >= Math.PI * 2 - 1e-6) {
    // One target: a full donut.
    return (
      `M ${pt(0, r1)} A ${r1} ${r1} 0 1 1 ${pt(Math.PI, r1)} A ${r1} ${r1} 0 1 1 ${pt(0, r1)} ` +
      `M ${pt(0, r0)} A ${r0} ${r0} 0 1 0 ${pt(Math.PI, r0)} A ${r0} ${r0} 0 1 0 ${pt(0, r0)} Z`
    );
  }
  return [
    `M ${pt(a0 + t1, r1)}`,
    `A ${r1} ${r1} 0 ${large(a0 + t1, a1 - t1)} 1 ${pt(a1 - t1, r1)}`,
    `L ${pt(a1 - t0, r0)}`,
    `A ${r0} ${r0} 0 ${large(a0 + t0, a1 - t0)} 0 ${pt(a0 + t0, r0)}`,
    "Z",
  ].join(" ");
}

/** Angle (radians, 0 = towards the screen edge) of each slice. The first
 *  target sits nearest the edge, the next ones alternate below and above. */
function sliceAngles(n) {
  const step = (Math.PI * 2) / n;
  const out = [];
  for (let k = 0; k < n; k++) {
    const slot = k === 0 ? 0 : k % 2 ? (k + 1) / 2 : -k / 2;
    out.push(slot * step);
  }
  return { step, centers: out };
}

function wrapAngle(a) {
  while (a > Math.PI) a -= Math.PI * 2;
  while (a < -Math.PI) a += Math.PI * 2;
  return a;
}

function hitTest(x, y) {
  if (!drag || !drag.info) return -1;
  const dx = x - drag.cx;
  const dy = y - drag.cy;
  const d = Math.hypot(dx, dy);
  const n = drag.info.targets.length;
  if (n === 0 || d < R_IN || d > R_OUT + 46) return -1;
  const a = Math.atan2(dy, dx);
  const { step, centers } = sliceAngles(n);
  return centers.findIndex((c) => Math.abs(wrapAngle(a - c)) <= step / 2);
}

// ------------------------------------------------------------ ring

function buildRing(info, cx, cy) {
  stage.replaceChildren();
  const ring = el("div", { class: "ring", style: { "--cx": cx, "--cy": cy } });
  const size = (R_OUT + 60) * 2;
  const svg = el("svg", {
    width: size,
    height: size,
    viewBox: `${-size / 2} ${-size / 2} ${size} ${size}`,
    style: { left: `${-size / 2}px`, top: `${-size / 2}px` },
  });

  svg.append(
    el(
      "defs",
      {},
      el(
        "radialGradient",
        { id: "shade" },
        el("stop", { offset: "55%", "stop-color": "#000", "stop-opacity": "0.5" }),
        el("stop", { offset: "100%", "stop-color": "#000", "stop-opacity": "0" }),
      ),
      el(
        "radialGradient",
        { id: "plate", cx: "40%", cy: "30%", r: "80%" },
        el("stop", { offset: "0%", "stop-color": "#22263a" }),
        el("stop", { offset: "100%", "stop-color": "#11131b" }),
      ),
    ),
    el("circle", { class: "shade", r: R_OUT + 58 }),
    el("circle", { class: "plate", r: R_OUT }),
  );

  const n = info.targets.length;
  const { step, centers } = sliceAngles(n);
  const slices = info.targets.map((t, i) => {
    const mid = centers[i];
    const c = color(t.id);
    const rMid = (SLICE_IN + SLICE_OUT) / 2;
    const lx = Math.cos(mid) * rMid;
    const ly = Math.sin(mid) * rMid;
    const g = el(
      "g",
      {
        class: "slice",
        style: {
          "--c": c,
          "--i": i,
          "--dx": `${(Math.cos(mid) * HOT_PUSH).toFixed(1)}px`,
          "--dy": `${(Math.sin(mid) * HOT_PUSH).toFixed(1)}px`,
        },
      },
      el(
        "g",
        { class: "in" },
        el("path", { d: sectorPath(mid - step / 2, mid + step / 2, SLICE_IN, SLICE_OUT), "fill-rule": "evenodd" }),
        el("path", {
          class: "glyph",
          d: glyph(t.id),
          transform: `translate(${(lx - 9).toFixed(1)} ${(ly - 21).toFixed(1)}) scale(0.75)`,
        }),
        el("text", { x: lx.toFixed(1), y: (ly + 11).toFixed(1), text: t.label }),
      ),
    );
    svg.append(g);
    return g;
  });

  // Spinner track, used while converting.
  const spinner = el("circle", { class: "spin", r: R_IN - 2, style: { display: "none" } });
  svg.append(spinner);

  const hub = el("div", { class: "hub" });
  ring.append(svg, hub);
  stage.append(ring);
  return { ring, hub, slices, spinner };
}

function hubIdle() {
  const { info, paths } = drag;
  const c = color(info.ext);
  const many = paths.length > 1;
  const face = el(
    "div",
    { class: "face", style: { "--c": c } },
    el("span", { class: "chip", text: info.label }),
    el("span", { class: "name", text: many ? `${paths.length} files` : fileName(paths[0]) }),
    el("span", {
      class: "sub",
      text: info.targets.length ? "Drop on a format" : info.note || "Can't convert this",
    }),
  );
  drag.hub.replaceChildren(face);
}

function hubTarget(t) {
  const face = el(
    "div",
    { class: "face", style: { "--c": color(t.id) } },
    el("span", { class: "arrow", text: "→" }),
    el("span", { class: "big", text: t.label }),
    el("span", { class: "sub", text: t.desc }),
  );
  drag.hub.replaceChildren(face);
}

function hubBusy(t) {
  const face = el(
    "div",
    { class: "face", style: { "--c": color(t.id) } },
    el("span", { class: "big", text: t.label }),
    el("span", { class: "sub", text: "Converting…" }),
  );
  drag.hub.replaceChildren(face);
  drag.spinner.style.display = "";
  drag.spinner.style.setProperty("--c", color(t.id));
}

function hubResult(ok) {
  drag.spinner.style.display = "none";
  const mark = el(
    "div",
    { class: ok ? "mark" : "mark bad" },
    el("svg", { width: 28, height: 28, viewBox: "0 0 24 24" }, el("path", { d: ok ? CHECK : CROSS })),
  );
  drag.hub.replaceChildren(mark);
}

function setHot(i) {
  if (!drag || drag.hot === i) return;
  drag.hot = i;
  drag.slices.forEach((s, k) => s.classList.toggle("hot", k === i));
  if (i >= 0) hubTarget(drag.info.targets[i]);
  else hubIdle();
}

async function closeRing() {
  const ring = drag?.ring;
  drag = null;
  phase = "idle";
  setBody("");
  if (ring) {
    ring.classList.add("closing");
    await sleep(200);
    if (ring.isConnected && !drag) stage.replaceChildren();
  }
}

// ------------------------------------------------------------ drag events

function toCss(pos) {
  const r = window.devicePixelRatio || 1;
  return { x: pos.x / r, y: pos.y / r };
}

async function onEnter(paths, pos) {
  if (phase === "busy") return;
  if (phase !== "ring" && phase !== "idle") {
    // A result card is still up and the new drag landed on it: hide the card.
    // The edge sensor then opens the full panel for this drag.
    reset();
    invoke("dismiss");
    return;
  }
  const W = window.innerWidth;
  const H = window.innerHeight;
  const cx = W - EDGE_OFFSET;
  const cy = Math.min(Math.max(pos.y, R_OUT + 30), H - R_OUT - 30);

  phase = "ring";
  document.documentElement.style.setProperty("--cy", `${cy}px`);
  setBody("mode-ring");

  const req = ++infoRequest;
  let info;
  try {
    info = await invoke("targets_for", { paths });
  } catch (e) {
    info = { ext: "", label: "FILE", desc: "", targets: [], note: String(e) };
  }
  if (req !== infoRequest || phase !== "ring") return;

  drag = { paths, info, cx, cy, hot: -1, ...buildRing(info, cx, cy) };
  hubIdle();
  setHot(hitTest(pos.x, pos.y));
}

function onOver(pos) {
  if (phase !== "ring" || !drag) return;
  setHot(hitTest(pos.x, pos.y));
}

function onLeave() {
  if (phase !== "ring") return;
  infoRequest++;
  closeRing();
}

async function onDrop(paths, pos) {
  if (phase !== "ring") return;
  if (!drag) {
    // Dropped before we knew what the file was: nothing to do.
    infoRequest++;
    closeRing();
    return;
  }
  const i = hitTest(pos.x, pos.y);
  if (i < 0) {
    closeRing();
    return;
  }
  setHot(i);
  await convert(drag.paths.length ? drag.paths : paths, drag.info.targets[i]);
}

webview.onDragDropEvent(({ payload: p }) => {
  if (p.type === "enter") onEnter(p.paths, toCss(p.position));
  else if (p.type === "over") onOver(toCss(p.position));
  else if (p.type === "drop") onDrop(p.paths, toCss(p.position));
  else if (p.type === "leave") onLeave();
});

// ------------------------------------------------------------ converting

async function convert(paths, target) {
  phase = "busy";
  drag.ring.classList.add("busy");
  hubBusy(target);
  const started = performance.now();

  let report;
  try {
    report = await invoke("convert_files", { paths, target: target.id });
  } catch (e) {
    report = { outputs: [], errors: [String(e)] };
  }

  // Let the spinner register even for instant conversions.
  await sleep(Math.max(0, 420 - (performance.now() - started)));
  const ok = report.outputs.length > 0;
  hubResult(ok);
  await sleep(ok ? 720 : 900);

  const cy = drag.cy;
  drag.ring.classList.add("closing");
  await sleep(180);
  stage.replaceChildren();
  drag = null;

  await invoke("show_toast", { centerY: cy });
  showResult(target, report);
}

// ------------------------------------------------------------ toast

function tile(ext, badge) {
  const children = [
    el("svg", { viewBox: "0 0 24 24" }, el("path", { class: "glyph", d: glyph(ext) })),
  ];
  if (badge) {
    children.push(
      el(
        "div",
        { class: badge === "ok" ? "badge" : "badge bad" },
        el("svg", { viewBox: "0 0 24 24" }, el("path", { d: badge === "ok" ? CHECK : CROSS })),
      ),
    );
  }
  return el("div", { class: "tile", style: { "--c": color(ext) } }, ...children);
}

function showCard({ c, icon, title, detail, wrap, actions, life }) {
  clearTimeout(toastTimer);
  phase = "toast";
  setBody("mode-toast");

  const close = el("button", { class: "close", title: "Close", text: "✕", onclick: () => dismiss() });
  const timer = el("div", { class: "timer", style: { "animation-duration": `${life}ms`, "--life": `${life}ms` } });
  const card = el(
    "div",
    { class: "card", style: { "--c": c } },
    icon,
    el(
      "div",
      { class: "body" },
      el("div", { class: "title", text: title }),
      el("div", { class: wrap ? "detail wrap" : "detail", text: detail, title: detail }),
      actions.length ? el("div", { class: "actions" }, ...actions) : null,
    ),
    close,
    timer,
  );
  // The timer bar pauses while hovered; dismiss when it runs out.
  timer.addEventListener("animationend", () => dismiss());
  toastEl.replaceChildren(card);
}

function showResult(target, report) {
  const { outputs, errors } = report;
  if (!outputs.length) {
    showCard({
      c: "#F2545B",
      icon: tile(target.id, "bad"),
      title: "Couldn't convert",
      detail: errors[0] || "Something went wrong",
      wrap: true,
      actions: [],
      life: 9000,
    });
    return;
  }
  const first = outputs[0];
  const title =
    outputs.length === 1 ? `Converted to ${target.label}` : `${outputs.length} files converted to ${target.label}`;
  let detail = fileName(first);
  if (outputs.length > 1) detail += `  and ${outputs.length - 1} more`;
  if (errors.length) detail += ` · ${errors.length} failed`;

  showCard({
    c: color(target.id),
    icon: tile(target.id, "ok"),
    title,
    detail,
    actions: [
      el("button", { class: "primary", text: "Open", onclick: () => openPath(first, false) }),
      el("button", { text: "Show in folder", onclick: () => openPath(first, true) }),
    ],
    life: 6000,
  });
}

function showHint() {
  showCard({
    c: "#7AA2FF",
    icon: tile("json"),
    title: "Convile is ready",
    detail: "Drag a file to the right edge of the screen and drop it on a format.",
    wrap: true,
    actions: [el("button", { class: "primary", text: "Got it", onclick: () => dismiss() })],
    life: 9000,
  });
  // Swap the generic glyph for the app's own little ring.
  const t = toastEl.querySelector(".tile");
  t.style.setProperty("--c", "#7AA2FF");
  t.replaceChildren(miniRing());
}

function miniRing() {
  const cols = ["#F2545B", "#4A8CFF", "#22C55E", "#F5B83D", "#A78BFA", "#14B8A6"];
  const svg = el("svg", { viewBox: "-12 -12 24 24" });
  const step = (Math.PI * 2) / cols.length;
  cols.forEach((c, i) => {
    const a0 = -Math.PI / 2 + i * step + 0.12;
    const a1 = a0 + step - 0.24;
    const p = (a, r) => `${(Math.cos(a) * r).toFixed(2)} ${(Math.sin(a) * r).toFixed(2)}`;
    svg.append(
      el("path", {
        d: `M ${p(a0, 11)} A 11 11 0 0 1 ${p(a1, 11)} L ${p(a1, 6)} A 6 6 0 0 0 ${p(a0, 6)} Z`,
        fill: c,
      }),
    );
  });
  return svg;
}

function openPath(path, reveal) {
  invoke("open_path", { path, reveal });
  dismiss();
}

function clearToast() {
  clearTimeout(toastTimer);
  toastEl.replaceChildren();
  setBody("");
}

async function dismiss() {
  if (phase !== "toast") return;
  phase = "idle";
  const card = toastEl.querySelector(".card");
  if (card) {
    card.classList.add("leaving");
    await sleep(210);
  }
  if (phase !== "idle") return; // a new drag started meanwhile
  clearToast();
  invoke("dismiss");
}

// ------------------------------------------------------------ app events

function reset() {
  infoRequest++;
  drag = null;
  phase = "idle";
  stage.replaceChildren();
  clearToast();
}

listen("panel-armed", () => {
  if (phase === "toast" || phase === "idle") reset();
});
listen("panel-hidden", () => {
  if (phase !== "busy") reset();
});
listen("show-hint", () => showHint());

invoke("ready").then((hint) => {
  if (hint) showHint();
});
