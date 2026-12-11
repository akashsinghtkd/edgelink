// EdgeLink hero: a MacBook and a PC monitor on a desk.
// Loop: copy a photo on the Mac → pointer glides off the Mac's edge onto the PC → photo is pasted on the PC.
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/addons/RoundedBoxGeometry.js";
import { RoomEnvironment } from "three/addons/RoomEnvironment.js";

const stage = document.getElementById("stage");
const canvas = document.getElementById("scene");
const stepsEl = [...document.querySelectorAll("#steps-live li")];
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;

let renderer;
try {
  renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: "high-performance" });
} catch (e) {
  stage.classList.add("no-webgl");
  throw e;
}
renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.toneMapping = THREE.ACESFilmicToneMapping;
renderer.toneMappingExposure = 1.05;
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = THREE.PCFSoftShadowMap;

const scene = new THREE.Scene();
const pmrem = new THREE.PMREMGenerator(renderer);
scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;

const camera = new THREE.PerspectiveCamera(32, 1, 0.1, 100);
const CAM_BASE = new THREE.Vector3(0.4, 2.7, 9.4);
const LOOK = new THREE.Vector3(0.35, 1.05, 0);

// ------------------------------------------------------------------ lights
scene.add(new THREE.HemisphereLight(0xbfd0ff, 0x1a1530, 0.55));
const key = new THREE.DirectionalLight(0xffffff, 1.6);
key.position.set(-4, 7, 5);
key.castShadow = true;
key.shadow.mapSize.set(2048, 2048);
key.shadow.camera.left = -6;
key.shadow.camera.right = 6;
key.shadow.camera.top = 5;
key.shadow.camera.bottom = -4;
key.shadow.radius = 6;
key.shadow.bias = -0.0005;
scene.add(key);
const rim = new THREE.PointLight(0x6f8bff, 18, 14, 2);
rim.position.set(3.5, 3.2, -3);
scene.add(rim);
const rim2 = new THREE.PointLight(0xc37bff, 10, 12, 2);
rim2.position.set(-4, 2.5, -2.5);
scene.add(rim2);

// --------------------------------------------------------------- materials
const aluminium = new THREE.MeshPhysicalMaterial({ color: 0xc9ccd3, metalness: 0.85, roughness: 0.32, clearcoat: 0.3 });
const darkAlu = new THREE.MeshPhysicalMaterial({ color: 0x2b2f38, metalness: 0.6, roughness: 0.4 });
const bezel = new THREE.MeshPhysicalMaterial({ color: 0x0c0d11, metalness: 0.2, roughness: 0.25, clearcoat: 1 });
const keyMat = new THREE.MeshStandardMaterial({ color: 0x1b1d22, roughness: 0.7 });
const standMat = new THREE.MeshPhysicalMaterial({ color: 0x9da2ad, metalness: 0.9, roughness: 0.28 });

// --------------------------------------------------------------------- desk
const desk = new THREE.Mesh(
  new THREE.CircleGeometry(7.5, 64),
  new THREE.ShadowMaterial({ color: 0x000010, opacity: 0.35 }),
);
desk.rotation.x = -Math.PI / 2;
desk.receiveShadow = true;
scene.add(desk);
// soft glow disc under the scene
const glowTex = (() => {
  const c = document.createElement("canvas");
  c.width = c.height = 256;
  const g = c.getContext("2d");
  const grd = g.createRadialGradient(128, 128, 0, 128, 128, 128);
  grd.addColorStop(0, "rgba(90,120,255,0.55)");
  grd.addColorStop(0.5, "rgba(120,90,255,0.15)");
  grd.addColorStop(1, "rgba(0,0,0,0)");
  g.fillStyle = grd;
  g.fillRect(0, 0, 256, 256);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  return t;
})();
const glow = new THREE.Mesh(
  new THREE.PlaneGeometry(12, 7),
  new THREE.MeshBasicMaterial({ map: glowTex, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending }),
);
glow.rotation.x = -Math.PI / 2;
glow.position.y = 0.002;
scene.add(glow);

// ------------------------------------------------------------ screen canvases
function makeScreen(w, h) {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const tex = new THREE.CanvasTexture(c);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.anisotropy = renderer.capabilities.getMaxAnisotropy();
  return { c, g: c.getContext("2d"), tex };
}
const macScr = makeScreen(1024, 660);
const pcScr = makeScreen(1024, 576);

// The photo that gets copied: a sunset over hills.
const photo = (() => {
  const c = document.createElement("canvas");
  c.width = 400;
  c.height = 280;
  const g = c.getContext("2d");
  const sky = g.createLinearGradient(0, 0, 0, 280);
  sky.addColorStop(0, "#ff7a6b");
  sky.addColorStop(0.55, "#ffb36b");
  sky.addColorStop(1, "#ffd9a0");
  g.fillStyle = sky;
  g.fillRect(0, 0, 400, 280);
  g.fillStyle = "#fff3c4";
  g.beginPath();
  g.arc(250, 150, 46, 0, Math.PI * 2);
  g.fill();
  g.fillStyle = "#7b3f7a";
  g.beginPath();
  g.moveTo(0, 200);
  g.bezierCurveTo(90, 140, 160, 230, 260, 180);
  g.bezierCurveTo(320, 150, 370, 190, 400, 170);
  g.lineTo(400, 280);
  g.lineTo(0, 280);
  g.fill();
  g.fillStyle = "#4a2a63";
  g.beginPath();
  g.moveTo(0, 240);
  g.bezierCurveTo(120, 200, 220, 270, 400, 225);
  g.lineTo(400, 280);
  g.lineTo(0, 280);
  g.fill();
  return c;
})();

function rr(g, x, y, w, h, r) {
  g.beginPath();
  g.roundRect(x, y, w, h, r);
}

function drawCursor(g, x, y, s = 1, alpha = 1) {
  g.save();
  g.globalAlpha = alpha;
  g.translate(x, y);
  g.scale(s, s);
  g.beginPath();
  g.moveTo(0, 0);
  g.lineTo(0, 34);
  g.lineTo(8.5, 26);
  g.lineTo(14, 38.5);
  g.lineTo(19.5, 36);
  g.lineTo(14, 24);
  g.lineTo(25, 24);
  g.closePath();
  g.fillStyle = "#111";
  g.strokeStyle = "#fff";
  g.lineWidth = 3;
  g.lineJoin = "round";
  g.shadowColor = "rgba(0,0,0,.35)";
  g.shadowBlur = 6;
  g.shadowOffsetY = 2;
  g.stroke();
  g.shadowColor = "transparent";
  g.fill();
  g.restore();
}

const ease = (t) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);
const clamp01 = (t) => Math.max(0, Math.min(1, t));
const seg = (t, a, b) => clamp01((t - a) / (b - a));
const lerp = (a, b, t) => a + (b - a) * t;

// Mac screen ---------------------------------------------------------------
const MAC_PHOTO = { x: 330, y: 190, w: 330, h: 231 };
function drawMac(st) {
  const { g, c } = macScr;
  const W = c.width, H = c.height;
  const bg = g.createLinearGradient(0, 0, W, H);
  bg.addColorStop(0, "#3d2a8f");
  bg.addColorStop(0.5, "#8a3fa6");
  bg.addColorStop(1, "#f06a7e");
  g.fillStyle = bg;
  g.fillRect(0, 0, W, H);
  // soft blobs
  g.globalAlpha = 0.35;
  g.fillStyle = "#ffb36b";
  g.beginPath();
  g.ellipse(W * 0.85, H * 0.2, 260, 160, 0.4, 0, Math.PI * 2);
  g.fill();
  g.globalAlpha = 1;
  // menu bar
  g.fillStyle = "rgba(20,14,40,.35)";
  g.fillRect(0, 0, W, 30);
  g.fillStyle = "rgba(255,255,255,.92)";
  g.font = "600 15px -apple-system, Helvetica, Arial";
  g.fillText("Photos   File   Edit   View", 22, 20);
  g.fillText("10:24", W - 64, 20);
  // EdgeLink menu-bar icon (glows while sharing)
  g.save();
  g.fillStyle = st.linkGlow > 0 ? `rgba(126,162,255,${0.5 + st.linkGlow * 0.5})` : "rgba(255,255,255,.9)";
  rr(g, W - 112, 9, 16, 11, 2);
  g.fill();
  rr(g, W - 104, 13, 16, 11, 2);
  g.fill();
  g.restore();
  // window
  g.save();
  g.shadowColor = "rgba(0,0,0,.45)";
  g.shadowBlur = 40;
  g.shadowOffsetY = 14;
  g.fillStyle = "#f5f5f7";
  rr(g, 250, 110, 490, 380, 14);
  g.fill();
  g.restore();
  g.fillStyle = "#e7e7ea";
  rr(g, 250, 110, 490, 42, [14, 14, 0, 0]);
  g.fill();
  ["#ff5f57", "#febc2e", "#28c840"].forEach((col, i) => {
    g.fillStyle = col;
    g.beginPath();
    g.arc(274 + i * 22, 131, 6.5, 0, Math.PI * 2);
    g.fill();
  });
  g.fillStyle = "#555";
  g.font = "600 15px -apple-system, Helvetica, Arial";
  g.fillText("Sunset.jpg", 450, 136);
  // the photo
  g.drawImage(photo, MAC_PHOTO.x, MAC_PHOTO.y, MAC_PHOTO.w, MAC_PHOTO.h);
  if (st.selected > 0) {
    g.strokeStyle = `rgba(47,107,255,${st.selected})`;
    g.lineWidth = 5;
    rr(g, MAC_PHOTO.x - 4, MAC_PHOTO.y - 4, MAC_PHOTO.w + 8, MAC_PHOTO.h + 8, 6);
    g.stroke();
  }
  // "Copied" toast
  if (st.toast > 0) {
    g.save();
    g.globalAlpha = st.toast;
    const ty = 440 + (1 - st.toast) * 14;
    g.fillStyle = "rgba(20,22,30,.85)";
    rr(g, 410, ty, 170, 38, 19);
    g.fill();
    g.fillStyle = "#fff";
    g.font = "600 16px -apple-system, Helvetica, Arial";
    g.fillText("⌘C  Copied", 446, ty + 25);
    g.restore();
  }
  // right-edge glow when the pointer crosses
  if (st.edge > 0) {
    const eg = g.createLinearGradient(W - 70, 0, W, 0);
    eg.addColorStop(0, "rgba(22,193,114,0)");
    eg.addColorStop(1, `rgba(22,193,114,${0.85 * st.edge})`);
    g.fillStyle = eg;
    g.fillRect(W - 70, 0, 70, H);
  }
  if (st.macCursor) drawCursor(g, st.macCursor.x, st.macCursor.y, 1.15, st.macCursor.a);
  macScr.tex.needsUpdate = true;
}

// PC screen ----------------------------------------------------------------
const PC_DROP = { x: 380, y: 150, w: 300, h: 210 };
function drawPc(st) {
  const { g, c } = pcScr;
  const W = c.width, H = c.height;
  const bg = g.createLinearGradient(0, 0, W, H);
  bg.addColorStop(0, "#0b2a8a");
  bg.addColorStop(0.6, "#1a5fe0");
  bg.addColorStop(1, "#46a6ff");
  g.fillStyle = bg;
  g.fillRect(0, 0, W, H);
  // abstract bloom
  g.globalAlpha = 0.5;
  const bl = g.createRadialGradient(W * 0.62, H * 0.55, 10, W * 0.62, H * 0.55, 300);
  bl.addColorStop(0, "#9fd3ff");
  bl.addColorStop(1, "rgba(159,211,255,0)");
  g.fillStyle = bl;
  g.fillRect(0, 0, W, H);
  g.globalAlpha = 1;
  // left-edge glow when the pointer arrives
  if (st.edgeIn > 0) {
    const eg = g.createLinearGradient(0, 0, 70, 0);
    eg.addColorStop(0, `rgba(22,193,114,${0.85 * st.edgeIn})`);
    eg.addColorStop(1, "rgba(22,193,114,0)");
    g.fillStyle = eg;
    g.fillRect(0, 0, 70, H);
  }
  // document window
  g.save();
  g.shadowColor = "rgba(0,0,0,.4)";
  g.shadowBlur = 36;
  g.shadowOffsetY = 12;
  g.fillStyle = "#ffffff";
  rr(g, 250, 60, 560, 400, 10);
  g.fill();
  g.restore();
  g.fillStyle = "#f2f4f8";
  rr(g, 250, 60, 560, 40, [10, 10, 0, 0]);
  g.fill();
  g.fillStyle = "#333";
  g.font = "600 15px 'Segoe UI', Arial";
  g.fillText("Presentation — Notes", 270, 86);
  g.fillStyle = "#666";
  g.fillText("—    ▢    ✕", 715, 86);
  // text lines
  g.fillStyle = "#dfe3ea";
  rr(g, 285, 118, 240, 12, 6);
  g.fill();
  rr(g, 285, 380, 470, 10, 5);
  g.fill();
  rr(g, 285, 402, 400, 10, 5);
  g.fill();
  rr(g, 285, 424, 300, 10, 5);
  g.fill();
  // pasted photo
  if (st.pasted > 0) {
    g.save();
    g.globalAlpha = st.pasted;
    const s = 0.92 + 0.08 * st.pasted;
    const w = PC_DROP.w * s, h = PC_DROP.h * s;
    g.drawImage(photo, PC_DROP.x + (PC_DROP.w - w) / 2, PC_DROP.y + (PC_DROP.h - h) / 2, w, h);
    g.restore();
  } else {
    g.strokeStyle = "#c9d3e6";
    g.setLineDash([8, 6]);
    g.lineWidth = 2;
    rr(g, PC_DROP.x, PC_DROP.y, PC_DROP.w, PC_DROP.h, 6);
    g.stroke();
    g.setLineDash([]);
  }
  if (st.pasteToast > 0) {
    g.save();
    g.globalAlpha = st.pasteToast;
    g.fillStyle = "rgba(20,22,30,.85)";
    rr(g, 440, 290 + (1 - st.pasteToast) * 10, 180, 38, 19);
    g.fill();
    g.fillStyle = "#fff";
    g.font = "600 16px 'Segoe UI', Arial";
    g.fillText("Ctrl+V  Pasted", 470, 315 + (1 - st.pasteToast) * 10);
    g.restore();
  }
  // taskbar
  g.fillStyle = "rgba(15,20,40,.55)";
  g.fillRect(0, H - 40, W, 40);
  const icons = ["#4f8cff", "#ffd24f", "#ff6b6b", "#5bd6a0", "#ffffff"];
  icons.forEach((col, i) => {
    g.fillStyle = col;
    rr(g, W / 2 - 100 + i * 42, H - 30, 22, 22, 5);
    g.fill();
  });
  g.fillStyle = "rgba(255,255,255,.9)";
  g.font = "500 13px 'Segoe UI', Arial";
  g.fillText("10:24", W - 56, H - 15);
  if (st.pcCursor) drawCursor(g, st.pcCursor.x, st.pcCursor.y, 1.1, st.pcCursor.a);
  pcScr.tex.needsUpdate = true;
}

// ------------------------------------------------------------------ MacBook
const mac = new THREE.Group();
const MW = 3.0, MD = 2.05, MT = 0.09;
const base = new THREE.Mesh(new RoundedBoxGeometry(MW, MT, MD, 4, 0.04), aluminium);
base.position.y = MT / 2;
base.castShadow = true;
base.receiveShadow = true;
mac.add(base);
const kb = new THREE.Mesh(new RoundedBoxGeometry(MW * 0.86, 0.01, MD * 0.46, 2, 0.004), keyMat);
kb.position.set(0, MT + 0.002, -0.2);
mac.add(kb);
// key grid
{
  const kg = new THREE.BoxGeometry(0.15, 0.012, 0.14);
  const inst = new THREE.InstancedMesh(kg, new THREE.MeshStandardMaterial({ color: 0x24262c, roughness: 0.55 }), 6 * 15);
  let i = 0;
  const m = new THREE.Matrix4();
  for (let r = 0; r < 6; r++) {
    for (let k = 0; k < 15; k++) {
      m.makeTranslation(-1.17 + k * 0.167, MT + 0.008, -0.6 + r * 0.16);
      inst.setMatrixAt(i++, m);
    }
  }
  mac.add(inst);
}
const pad = new THREE.Mesh(new RoundedBoxGeometry(1.1, 0.004, 0.62, 2, 0.002),
  new THREE.MeshPhysicalMaterial({ color: 0xbfc3ca, metalness: 0.7, roughness: 0.45 }));
pad.position.set(0, MT + 0.001, 0.62);
mac.add(pad);
// lid, hinged at the back edge
const lid = new THREE.Group();
lid.position.set(0, MT, -MD / 2 + 0.02);
const LH = 1.98;
const lidShell = new THREE.Mesh(new RoundedBoxGeometry(MW, LH, 0.05, 4, 0.03), aluminium);
lidShell.position.set(0, LH / 2, -0.025);
lidShell.castShadow = true;
lid.add(lidShell);
const lidBezel = new THREE.Mesh(new RoundedBoxGeometry(MW - 0.02, LH - 0.02, 0.012, 3, 0.03), bezel);
lidBezel.position.set(0, LH / 2, 0.004);
lid.add(lidBezel);
const macScreen = new THREE.Mesh(
  new THREE.PlaneGeometry(2.82, 2.82 * (660 / 1024)),
  new THREE.MeshBasicMaterial({ map: macScr.tex, toneMapped: false }),
);
macScreen.position.set(0, LH / 2 + 0.02, 0.0115);
lid.add(macScreen);
lid.rotation.x = -0.24; // opened, leaning back
mac.add(lid);
mac.position.set(-1.95, 0, 0.55);
mac.rotation.y = 0.2;
scene.add(mac);

// ---------------------------------------------------------------- PC monitor
const pc = new THREE.Group();
const PW = 3.7, PH = PW * (576 / 1024) + 0.18;
const shell = new THREE.Mesh(new RoundedBoxGeometry(PW, PH, 0.12, 4, 0.05), darkAlu);
shell.castShadow = true;
shell.position.y = 1.3 + PH / 2;
pc.add(shell);
const front = new THREE.Mesh(new RoundedBoxGeometry(PW - 0.02, PH - 0.02, 0.01, 3, 0.05), bezel);
front.position.set(0, shell.position.y, 0.061);
pc.add(front);
const pcScreen = new THREE.Mesh(
  new THREE.PlaneGeometry(PW - 0.12, (PW - 0.12) * (576 / 1024)),
  new THREE.MeshBasicMaterial({ map: pcScr.tex, toneMapped: false }),
);
pcScreen.position.set(0, shell.position.y + 0.04, 0.0675);
pc.add(pcScreen);
const neck = new THREE.Mesh(new RoundedBoxGeometry(0.42, 1.45, 0.12, 3, 0.04), standMat);
neck.position.set(0, 0.85, -0.22);
neck.rotation.x = 0.1;
neck.castShadow = true;
pc.add(neck);
const foot = new THREE.Mesh(new RoundedBoxGeometry(1.5, 0.06, 1.0, 4, 0.03), standMat);
foot.position.set(0, 0.03, -0.12);
foot.castShadow = true;
foot.receiveShadow = true;
pc.add(foot);
pc.position.set(2.25, 0, -0.55);
pc.rotation.y = -0.2;
scene.add(pc);

// ------------------------------------------------------------- the link arc
// Glowing dashed arc between the two screens, showing they're connected.
const arcStart = new THREE.Vector3(), arcEnd = new THREE.Vector3();
const arcCurve = new THREE.QuadraticBezierCurve3(new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3());
function updateArcPoints() {
  scene.updateMatrixWorld(true);
  // Mac screen right edge, slightly below centre → PC screen left edge
  macScreen.localToWorld(arcStart.set(1.41, 0.05, 0.02));
  pcScreen.localToWorld(arcEnd.set(-(PW - 0.12) / 2, -0.15, 0.02));
  arcCurve.v0.copy(arcStart);
  arcCurve.v2.copy(arcEnd);
  arcCurve.v1.copy(arcStart).lerp(arcEnd, 0.5).add(new THREE.Vector3(0, 0.75, 0.6));
}
updateArcPoints();

const arcPts = arcCurve.getPoints(80);
const arcGeo = new THREE.BufferGeometry().setFromPoints(arcPts);
const arcMat = new THREE.LineDashedMaterial({ color: 0x7ea2ff, dashSize: 0.08, gapSize: 0.06, transparent: true, opacity: 0.0 });
const arcLine = new THREE.Line(arcGeo, arcMat);
arcLine.computeLineDistances();
scene.add(arcLine);

// travelling orb (the pointer in flight)
const spriteTex = (() => {
  const c = document.createElement("canvas");
  c.width = c.height = 128;
  const g = c.getContext("2d");
  const grd = g.createRadialGradient(64, 64, 0, 64, 64, 64);
  grd.addColorStop(0, "rgba(255,255,255,1)");
  grd.addColorStop(0.25, "rgba(160,190,255,.9)");
  grd.addColorStop(0.6, "rgba(90,120,255,.25)");
  grd.addColorStop(1, "rgba(90,120,255,0)");
  g.fillStyle = grd;
  g.fillRect(0, 0, 128, 128);
  return new THREE.CanvasTexture(c);
})();
const orb = new THREE.Sprite(new THREE.SpriteMaterial({ map: spriteTex, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending }));
orb.scale.setScalar(0.42);
orb.visible = false;
scene.add(orb);
// trail
const TRAIL = 18;
const trail = [];
for (let i = 0; i < TRAIL; i++) {
  const s = new THREE.Sprite(new THREE.SpriteMaterial({ map: spriteTex, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending, opacity: 0 }));
  s.scale.setScalar(0.3 * (1 - i / TRAIL));
  scene.add(s);
  trail.push(s);
}

// flying photo card
const photoTex = new THREE.CanvasTexture(photo);
photoTex.colorSpace = THREE.SRGBColorSpace;
const card = new THREE.Group();
const cardBack = new THREE.Mesh(new RoundedBoxGeometry(0.98, 0.7, 0.02, 2, 0.02), new THREE.MeshPhysicalMaterial({ color: 0xffffff, roughness: 0.3, clearcoat: 1 }));
card.add(cardBack);
const cardFace = new THREE.Mesh(new THREE.PlaneGeometry(0.9, 0.63), new THREE.MeshBasicMaterial({ map: photoTex, toneMapped: false }));
cardFace.position.z = 0.012;
card.add(cardFace);
card.visible = false;
card.traverse((o) => { o.castShadow = true; });
scene.add(card);

// Card path: from the photo on the Mac screen to the drop zone on the PC screen.
const cardFrom = new THREE.Vector3(), cardTo = new THREE.Vector3();
const qFrom = new THREE.Quaternion(), qTo = new THREE.Quaternion();
const cardCurve = new THREE.CubicBezierCurve3(new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3());
function updateCardPath() {
  const sw = 2.82, sh = 2.82 * (660 / 1024);
  const u = (MAC_PHOTO.x + MAC_PHOTO.w / 2) / 1024 - 0.5, v = 0.5 - (MAC_PHOTO.y + MAC_PHOTO.h / 2) / 660;
  macScreen.localToWorld(cardFrom.set(u * sw, v * sh, 0.03));
  const pw = PW - 0.12, ph = pw * (576 / 1024);
  const u2 = (PC_DROP.x + PC_DROP.w / 2) / 1024 - 0.5, v2 = 0.5 - (PC_DROP.y + PC_DROP.h / 2) / 576;
  pcScreen.localToWorld(cardTo.set(u2 * pw, v2 * ph, 0.03));
  macScreen.getWorldQuaternion(qFrom);
  pcScreen.getWorldQuaternion(qTo);
  cardCurve.v0.copy(cardFrom);
  cardCurve.v1.copy(cardFrom).add(new THREE.Vector3(0.2, 1.1, 1.4));
  cardCurve.v2.copy(cardTo).add(new THREE.Vector3(-0.6, 1.1, 1.5));
  cardCurve.v3.copy(cardTo);
}
updateCardPath();

// floating dust for depth
let dust;
{
  const n = 140;
  const pos = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) {
    pos[i * 3] = (Math.random() - 0.5) * 14;
    pos[i * 3 + 1] = Math.random() * 6;
    pos[i * 3 + 2] = (Math.random() - 0.5) * 8 - 1;
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  dust = new THREE.Points(geo, new THREE.PointsMaterial({ color: 0x9fb4ff, size: 0.03, transparent: true, opacity: 0.55, depthWrite: false }));
  scene.add(dust);
}

// ----------------------------------------------------------------- timeline
const LOOP = 10.5;
function stateAt(t) {
  const st = { macCursor: null, pcCursor: null, selected: 0, toast: 0, edge: 0, edgeIn: 0, pasted: 0, pasteToast: 0, linkGlow: 0, step: 0 };
  // 0.0–2.6  pointer moves to the photo, clicks, ⌘C
  // 2.6–4.6  pointer slides to the right edge and leaves the Mac
  // 4.6–5.8  pointer flies along the arc
  // 5.8–7.0  pointer appears on the PC, moves to the drop zone
  // 7.0–8.6  photo flies across and lands, Ctrl+V
  // 8.6–10.5 hold, then fade back
  const p1 = ease(seg(t, 0.2, 1.8));
  const cx = lerp(170, MAC_PHOTO.x + 190, p1), cy = lerp(520, MAC_PHOTO.y + 120, p1);
  if (t < 4.6) {
    const p2 = ease(seg(t, 2.6, 4.5));
    st.macCursor = { x: lerp(cx, 1034, p2), y: lerp(cy, 360, p2), a: 1 };
  }
  st.selected = seg(t, 1.9, 2.1) * (1 - seg(t, 9.6, 10.2));
  st.toast = seg(t, 2.0, 2.25) * (1 - seg(t, 3.6, 4.0));
  st.edge = seg(t, 4.0, 4.5) * (1 - seg(t, 5.0, 5.6));
  st.edgeIn = seg(t, 5.5, 5.9) * (1 - seg(t, 6.4, 7.0));
  if (t >= 5.8) {
    const p3 = ease(seg(t, 5.8, 6.9));
    st.pcCursor = { x: lerp(-6, PC_DROP.x + PC_DROP.w * 0.62, p3), y: lerp(300, PC_DROP.y + PC_DROP.h * 0.58, p3), a: 1 - seg(t, 9.8, 10.3) };
  }
  st.pasted = seg(t, 8.2, 8.45) * (1 - seg(t, 9.8, 10.3));
  st.pasteToast = seg(t, 8.25, 8.5) * (1 - seg(t, 9.4, 9.8));
  st.linkGlow = seg(t, 4.0, 4.4) * (1 - seg(t, 8.6, 9.4));
  st.step = t < 2.6 ? 0 : t < 7.0 ? 1 : 2;
  return st;
}

// ----------------------------------------------------------------- render loop
let mouse = { x: 0, y: 0 }, smooth = { x: 0, y: 0 };
stage.addEventListener("pointermove", (e) => {
  const r = stage.getBoundingClientRect();
  mouse.x = ((e.clientX - r.left) / r.width) * 2 - 1;
  mouse.y = ((e.clientY - r.top) / r.height) * 2 - 1;
});
stage.addEventListener("pointerleave", () => { mouse = { x: 0, y: 0 }; });

function resize() {
  const w = stage.clientWidth, h = stage.clientHeight;
  renderer.setSize(w, h, false);
  camera.aspect = w / h;
  // Widen the view until both computers (about 9 units across) fit the canvas width.
  const halfW = 4.7, dist = CAM_BASE.distanceTo(LOOK);
  const fitV = 2 * Math.atan(halfW / dist / camera.aspect) * (180 / Math.PI);
  camera.fov = Math.min(Math.max(30, fitV), 62);
  camera.updateProjectionMatrix();
}
new ResizeObserver(resize).observe(stage);
resize();

let visible = true;
new IntersectionObserver(([e]) => { visible = e.isIntersecting; }, { threshold: 0.01 }).observe(stage);

let lastStep = -1;
const clock = new THREE.Clock();
let elapsed = 0;
const tmp = new THREE.Vector3();

function frame() {
  requestAnimationFrame(frame);
  const dt = Math.min(clock.getDelta(), 0.05);
  if (!visible || document.hidden) return;
  elapsed += dt;
  const t = reduceMotion ? 8.9 : elapsed % LOOP;
  const st = stateAt(t);

  drawMac(st);
  drawPc(st);

  // link arc
  arcMat.opacity = 0.15 + 0.6 * st.linkGlow;
  arcMat.color.setHSL(0.62, 0.9, 0.62 + 0.1 * st.linkGlow);
  arcScroll(dt); // dashes flow Mac → PC

  // pointer flight
  const fl = seg(t, 4.55, 5.85);
  if (fl > 0 && fl < 1) {
    const e = ease(fl);
    orb.visible = true;
    arcCurve.getPoint(e, orb.position);
    orb.material.opacity = Math.sin(Math.PI * fl) * 0.6 + 0.4;
    for (let i = 0; i < TRAIL; i++) {
      const te = ease(clamp01(fl - i * 0.012));
      arcCurve.getPoint(te, trail[i].position);
      trail[i].material.opacity = (1 - i / TRAIL) * 0.55 * Math.sin(Math.PI * fl);
    }
  } else {
    orb.visible = false;
    for (const s of trail) s.material.opacity = 0;
  }

  // photo card flight
  const cf = seg(t, 7.0, 8.3);
  if (cf > 0 && cf < 1) {
    const e = ease(cf);
    card.visible = true;
    cardCurve.getPoint(e, card.position);
    card.quaternion.slerpQuaternions(qFrom, qTo, e);
    card.rotateZ(Math.sin(Math.PI * e) * -0.25);
    card.rotateX(Math.sin(Math.PI * e) * -0.35);
    const s = 0.55 + Math.sin(Math.PI * e) * 0.6;
    card.scale.setScalar(s);
  } else if (seg(t, 2.1, 2.4) > 0 && t < 7.0) {
    // lifted slightly off the Mac screen after ⌘C, bobbing
    card.visible = true;
    const lift = ease(seg(t, 2.1, 2.6));
    card.quaternion.copy(qFrom);
    tmp.set(0, 0, 0.06 + 0.12 * lift).applyQuaternion(qFrom);
    card.position.copy(cardFrom).add(tmp);
    card.position.y += Math.sin(elapsed * 2.4) * 0.015 * lift;
    card.scale.setScalar(0.55 + 0.05 * lift);
  } else {
    card.visible = false;
  }

  // camera: gentle drift + pointer parallax + scroll
  smooth.x += (mouse.x - smooth.x) * 0.04;
  smooth.y += (mouse.y - smooth.y) * 0.04;
  const sc = Math.min(window.scrollY / window.innerHeight, 1);
  const drift = reduceMotion ? 0 : Math.sin(elapsed * 0.25) * 0.25;
  camera.position.set(
    CAM_BASE.x + smooth.x * 0.9 + drift,
    CAM_BASE.y - smooth.y * 0.45 + sc * 1.4,
    CAM_BASE.z + sc * 1.2,
  );
  camera.lookAt(LOOK.x, LOOK.y + sc * 0.2, LOOK.z);

  if (dust) {
    dust.rotation.y = elapsed * 0.02;
    dust.position.y = Math.sin(elapsed * 0.3) * 0.05;
  }

  if (st.step !== lastStep) {
    stepsEl.forEach((li, i) => li.classList.toggle("on", i === st.step));
    lastStep = st.step;
  }
  renderer.render(scene, camera);
}

// Dashes flowing from Mac to PC: shift line distances each frame.
const baseDist = arcGeo.attributes.lineDistance.array.slice();
let flow = 0;
function arcScroll(dt) {
  flow = (flow + dt * 0.35) % 0.14;
  const a = arcGeo.attributes.lineDistance.array;
  for (let i = 0; i < a.length; i++) a[i] = baseDist[i] - flow;
  arcGeo.attributes.lineDistance.needsUpdate = true;
}

frame();
