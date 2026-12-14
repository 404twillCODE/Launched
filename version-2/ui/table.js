/* Play together: friends around a table as little characters, with the picked game revealed in the middle.
   Loaded on demand (inject this script and table.css only when a group is open). Hand-written WebGL 1,
   with a static 2D canvas fallback. Exposes window.Table:
     mount(container, deps)  deps: { selfId, onReroll(), cover(game) -> url, allowSoftware, force2D }
     update(state)           state: { players:[{id,name,look,ready}], games:[{id,name,cover}], pick, rolling, selfId }
     customise(look, onChange, opts) -> { el, look, set(look), close() }
     unmount()
   A look is { body:'#rrggbb', face:0..7, hat:'none'|'beanie'|'cap'|'party'|'tophat'|'crown'|'sprout', outfit:'#rrggbb' }. */
(() => {
'use strict';
if (window.Table) return;

const TAU = Math.PI * 2;
const BODY = ['#ffb38a', '#ff8f7a', '#ffd36e', '#9be3b4', '#8fc9ff', '#b9a6ff', '#ff9fd0', '#f3e6d3', '#d39a6a', '#8d5a3e', '#9aa4b8', '#6fd6cf'];
const OUTFIT = ['#3d7bff', '#ff5a5f', '#ffb020', '#22b573', '#7b5cff', '#ff6fb5', '#14b8c4', '#f3f5fb', '#2a2f3d', '#a3e635'];
const FACES = ['Smile', 'Grin', 'Joy', 'Cool', 'Wow', 'Cat', 'Wink', 'Sleepy'];
const HATS = ['none', 'beanie', 'cap', 'party', 'tophat', 'crown', 'sprout'];
const HAT_NAMES = { none: 'No hat', beanie: 'Beanie', cap: 'Cap', party: 'Party hat', tophat: 'Top hat', crown: 'Crown', sprout: 'Sprout' };
const HAT_H = { none: 0, beanie: .3, cap: .12, party: .8, tophat: .62, crown: .38, sprout: .5 };
const INK = '#2b1e2a', CREAM = '#f6efe3', GOLD = '#ffc94a', TOPHAT = '#2b2733';
const RS = 2.78;                      // seat radius
const CARD_Y = .76, CARD_Z = .3, CARD_TILT = -.52;

const clamp = (v, a, b) => v < a ? a : v > b ? b : v;
const lerp = (a, b, t) => a + (b - a) * t;
const outCubic = p => 1 - Math.pow(1 - p, 3);
const inCubic = p => p * p * p;
const outBack = p => { const c = 1.9; return 1 + (c + 1) * Math.pow(p - 1, 3) + c * Math.pow(p - 1, 2); };
const outQuart = p => 1 - Math.pow(1 - p, 4);
const isHex = v => typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v);
function hash(s) { let h = 2166136261; s = String(s); for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619); } return h >>> 0; }
function rgb(hex) { const n = parseInt(hex.slice(1), 16); return [(n >> 16 & 255) / 255, (n >> 8 & 255) / 255, (n & 255) / 255]; }
function shade(hex, f) { const c = rgb(hex).map(v => f < 0 ? v * (1 + f) : v + (1 - v) * f); return '#' + c.map(v => Math.round(v * 255).toString(16).padStart(2, '0')).join(''); }

function defaultLook(seed) {
  const h = hash(seed == null ? Math.random() : seed);
  return { body: BODY[h % BODY.length], face: (h >>> 5) % FACES.length, hat: HATS[(h >>> 9) % HATS.length], outfit: OUTFIT[(h >>> 13) % OUTFIT.length] };
}
function normLook(l, seed) {
  const d = defaultLook(seed); l = l && typeof l === 'object' ? l : {};
  return {
    body: isHex(l.body) ? l.body.toLowerCase() : d.body,
    face: Number.isInteger(l.face) && l.face >= 0 && l.face < FACES.length ? l.face : d.face,
    hat: HATS.includes(l.hat) ? l.hat : d.hat,
    outfit: isHex(l.outfit) ? l.outfit.toLowerCase() : d.outfit,
  };
}

/* ---------- faces and hats, drawn as vectors (used for the WebGL atlas, the 2D table and the customiser) ---------- */
function drawFace(c, ox, oy, size, face, blink) {
  c.save(); c.translate(ox, oy); c.scale(size / 128, size / 128);
  c.lineCap = 'round'; c.lineJoin = 'round'; c.lineWidth = 5; c.strokeStyle = INK;
  const ey = 60, L = 41, R = 87;
  c.fillStyle = 'rgba(255,105,130,.36)';
  for (const x of [26, 102]) { c.beginPath(); c.ellipse(x, 77, 11, 7, 0, 0, TAU); c.fill(); }
  const dot = (x, big) => {
    if (blink) { c.beginPath(); c.moveTo(x - 8, ey + 1); c.quadraticCurveTo(x, ey + 6, x + 8, ey + 1); c.stroke(); return; }
    c.fillStyle = INK; c.beginPath(); c.ellipse(x, ey, big ? 10 : 7.5, big ? 12 : 9.5, 0, 0, TAU); c.fill();
    c.fillStyle = '#fff'; c.beginPath(); c.arc(x + 2.6, ey - 3.6, big ? 3.6 : 2.7, 0, TAU); c.fill();
    if (big) { c.beginPath(); c.arc(x - 3, ey + 4, 1.6, 0, TAU); c.fill(); }
  };
  const arc = (x, down) => { c.beginPath(); c.moveTo(x - 9, ey + (down ? -1 : 3)); c.quadraticCurveTo(x, ey + (down ? 8 : -9), x + 9, ey + (down ? -1 : 3)); c.stroke(); };
  const smile = (w = 10, d = 9) => { c.beginPath(); c.moveTo(64 - w, 80); c.quadraticCurveTo(64, 80 + d, 64 + w, 80); c.stroke(); };
  const open = (w, d) => {
    c.fillStyle = INK; c.beginPath(); c.moveTo(64 - w, 79); c.lineTo(64 + w, 79); c.quadraticCurveTo(64, 79 + d * 2, 64 - w, 79); c.fill();
    c.save(); c.clip(); c.fillStyle = '#ff7f95'; c.beginPath(); c.ellipse(64, 79 + d, w * .55, d * .45, 0, 0, TAU); c.fill(); c.restore();
  };
  switch (face) {
    case 1: dot(L); dot(R); open(13, 10); break;
    case 2: arc(L); arc(R); open(10, 8); break;
    case 3:
      c.fillStyle = INK;
      for (const x of [L, R]) { c.beginPath(); c.ellipse(x, ey + 3, 8, blink ? 1.5 : 5.5, 0, 0, TAU); c.fill(); c.beginPath(); c.moveTo(x - 11, ey - 3); c.lineTo(x + 10, ey - 5); c.stroke(); }
      c.beginPath(); c.moveTo(56, 83); c.quadraticCurveTo(67, 87, 75, 78); c.stroke(); break;
    case 4: dot(L, 1); dot(R, 1); c.fillStyle = INK; c.beginPath(); c.ellipse(64, 86, 5.5, 6.5, 0, 0, TAU); c.fill(); break;
    case 5: dot(L); dot(R); c.beginPath(); c.moveTo(54, 80); c.quadraticCurveTo(59, 87, 64, 80); c.quadraticCurveTo(69, 87, 74, 80); c.stroke(); break;
    case 6:
      c.beginPath(); c.moveTo(L - 8, ey - 5); c.lineTo(L + 5, ey); c.lineTo(L - 8, ey + 5); c.stroke(); dot(R);
      smile(11, 9); c.fillStyle = '#ff7f95'; c.beginPath(); c.ellipse(69, 87, 4.5, 4, 0, 0, TAU); c.fill(); break;
    case 7: arc(L, 1); arc(R, 1); c.fillStyle = INK; c.beginPath(); c.ellipse(64, 85, 3.5, 4, 0, 0, TAU); c.fill(); break;
    default: dot(L); dot(R); smile();
  }
  c.restore();
}

function drawHat2D(c, kind, x, y, r, outfit) {
  const dk = shade(outfit, -.25);
  c.save();
  switch (kind) {
    case 'beanie':
      c.fillStyle = outfit; c.beginPath(); c.ellipse(x, y - .2 * r, 1.07 * r, .98 * r, 0, Math.PI, 0); c.fill();
      c.fillStyle = dk; c.beginPath(); c.roundRect(x - 1.1 * r, y - .45 * r, 2.2 * r, .36 * r, .18 * r); c.fill();
      c.fillStyle = CREAM; c.beginPath(); c.arc(x, y - 1.2 * r, .26 * r, 0, TAU); c.fill(); break;
    case 'cap':
      c.fillStyle = outfit; c.beginPath(); c.ellipse(x, y - .28 * r, 1.04 * r, .86 * r, 0, Math.PI, 0); c.fill();
      c.fillStyle = dk; c.beginPath(); c.ellipse(x, y - .3 * r, .9 * r, .2 * r, 0, 0, TAU); c.fill();
      c.beginPath(); c.arc(x, y - 1.12 * r, .1 * r, 0, TAU); c.fill(); break;
    case 'party':
      c.translate(x + .22 * r, y - .72 * r); c.rotate(.22);
      c.beginPath(); c.moveTo(-.5 * r, 0); c.lineTo(0, -1.2 * r); c.lineTo(.5 * r, 0); c.closePath();
      c.fillStyle = outfit; c.fill(); c.save(); c.clip(); c.strokeStyle = CREAM; c.lineWidth = .16 * r;
      for (let i = 0; i < 3; i++) { c.beginPath(); c.moveTo(-r, -i * .4 * r - .1 * r); c.lineTo(r, -i * .4 * r - .3 * r); c.stroke(); }
      c.restore(); c.fillStyle = CREAM; c.beginPath(); c.arc(0, -1.24 * r, .17 * r, 0, TAU); c.fill(); break;
    case 'tophat':
      c.fillStyle = TOPHAT; c.beginPath(); c.roundRect(x - .6 * r, y - 1.66 * r, 1.2 * r, .98 * r, .06 * r); c.fill();
      c.fillStyle = outfit; c.fillRect(x - .6 * r, y - .98 * r, 1.2 * r, .2 * r);
      c.fillStyle = TOPHAT; c.beginPath(); c.ellipse(x, y - .72 * r, 1.1 * r, .15 * r, 0, 0, TAU); c.fill(); break;
    case 'crown': {
      const b = y - .6 * r, t = y - 1.14 * r; c.fillStyle = GOLD; c.beginPath(); c.moveTo(x - .66 * r, b);
      for (let i = 0; i <= 4; i++) { const px = x - .66 * r + i * .33 * r; c.lineTo(px, i % 2 ? t + .2 * r : t); if (i < 4) c.lineTo(px + .165 * r, t + .3 * r); }
      c.lineTo(x + .66 * r, b); c.closePath(); c.fill(); c.fillStyle = '#ff4f6d'; c.beginPath(); c.arc(x, y - .8 * r, .09 * r, 0, TAU); c.fill(); break;
    }
    case 'sprout':
      c.strokeStyle = '#3fae5a'; c.lineWidth = .08 * r; c.lineCap = 'round'; c.beginPath(); c.moveTo(x, y - .92 * r); c.lineTo(x, y - 1.3 * r); c.stroke();
      c.fillStyle = '#6ad178';
      for (const s of [-1, 1]) { c.beginPath(); c.ellipse(x + s * .22 * r, y - 1.36 * r, .26 * r, .11 * r, -s * .5, 0, TAU); c.fill(); }
      break;
  }
  c.restore();
}

/* head + hat portrait on a 2D canvas (customiser icons and the 2D table) */
function drawHead2D(c, x, y, r, look, blink) {
  const g = c.createRadialGradient(x - .35 * r, y - .4 * r, r * .1, x, y, r * 1.05);
  g.addColorStop(0, shade(look.body, .25)); g.addColorStop(1, shade(look.body, -.12));
  c.fillStyle = g; c.beginPath(); c.ellipse(x, y, r * 1.06, r * .96, 0, 0, TAU); c.fill();
  drawFace(c, x - .8 * r, y - .8 * r, 1.6 * r, look.face, blink);
  drawHat2D(c, look.hat, x, y, r, look.outfit);
}

/* ---------- card art ---------- */
function wrapLines(c, text, maxW) {
  const words = String(text).split(/\s+/), lines = []; let line = '';
  for (const w of words) { const t = line ? line + ' ' + w : w; if (c.measureText(t).width > maxW && line) { lines.push(line); line = w; } else line = t; }
  if (line) lines.push(line); return lines;
}
function paintFront(c, game, img) {
  const W = 512, H = 683, hue = hash(game.name) % 360;
  if (img) {
    const k = Math.max(W / img.naturalWidth, H / img.naturalHeight), w = img.naturalWidth * k, h = img.naturalHeight * k;
    c.drawImage(img, (W - w) / 2, (H - h) / 2, w, h);
  } else {
    const g = c.createLinearGradient(0, 0, W, H);
    g.addColorStop(0, `hsl(${hue},72%,60%)`); g.addColorStop(1, `hsl(${(hue + 48) % 360},62%,26%)`);
    c.fillStyle = g; c.fillRect(0, 0, W, H);
    c.fillStyle = 'rgba(255,255,255,.09)';
    c.beginPath(); c.arc(W * .82, H * .2, 190, 0, TAU); c.fill();
    c.beginPath(); c.arc(W * .1, H * .5, 120, 0, TAU); c.fill();
    c.fillStyle = 'rgba(255,255,255,.06)'; c.beginPath(); c.moveTo(0, H * .62); c.lineTo(W, H * .38); c.lineTo(W, H * .5); c.lineTo(0, H * .74); c.fill();
  }
  const sh = c.createLinearGradient(0, H * .42, 0, H);
  sh.addColorStop(0, 'rgba(8,10,16,0)'); sh.addColorStop(1, 'rgba(8,10,16,.86)'); c.fillStyle = sh; c.fillRect(0, 0, W, H);
  c.font = '800 19px Manrope, sans-serif'; if ('letterSpacing' in c) c.letterSpacing = '3px';
  const tag = "TONIGHT'S PICK", tw = c.measureText(tag).width;
  c.fillStyle = 'rgba(10,12,18,.6)'; c.beginPath(); c.roundRect(30, 32, tw + 34, 40, 20); c.fill();
  c.fillStyle = '#f3f5fb'; c.textBaseline = 'middle'; c.fillText(tag, 47, 53);
  if ('letterSpacing' in c) c.letterSpacing = '0px';
  let size = 92, lines;
  do { c.font = `italic 900 ${size}px Barlow, Manrope, sans-serif`; lines = wrapLines(c, game.name, W - 70); size -= 6; } while ((lines.length > 3 || lines.some(l => c.measureText(l).width > W - 60)) && size > 30);
  size += 6; c.textBaseline = 'alphabetic'; c.fillStyle = '#fff'; c.shadowColor = 'rgba(0,0,0,.5)'; c.shadowBlur = 18;
  lines.forEach((l, i) => c.fillText(l, 36, H - 48 - (lines.length - 1 - i) * size * .92));
  c.shadowBlur = 0; c.strokeStyle = 'rgba(255,255,255,.28)'; c.lineWidth = 3; c.beginPath(); c.roundRect(12, 12, W - 24, H - 24, 30); c.stroke();
}
function paintBack(c) {
  const W = 512, H = 683, g = c.createLinearGradient(0, 0, W, H);
  g.addColorStop(0, '#1c2747'); g.addColorStop(1, '#0c1120'); c.fillStyle = g; c.fillRect(0, 0, W, H);
  c.fillStyle = 'rgba(110,168,255,.14)';
  for (let y = 18; y < H; y += 34) for (let x = (y / 34 & 1) ? 18 : 35; x < W; x += 34) { c.beginPath(); c.arc(x, y, 3, 0, TAU); c.fill(); }
  c.strokeStyle = 'rgba(110,168,255,.55)'; c.lineWidth = 6; c.beginPath(); c.arc(W / 2, H / 2, 150, 0, TAU); c.stroke();
  c.fillStyle = '#0f1628'; c.beginPath(); c.arc(W / 2, H / 2, 147, 0, TAU); c.fill();
  c.font = 'italic 900 230px Barlow, Manrope, sans-serif'; c.textAlign = 'center'; c.textBaseline = 'middle';
  c.shadowColor = 'rgba(110,168,255,.8)'; c.shadowBlur = 36; c.fillStyle = '#8fbcff'; c.fillText('?', W / 2 - 6, H / 2 + 8);
  c.shadowBlur = 0; c.textAlign = 'left'; c.strokeStyle = 'rgba(110,168,255,.35)'; c.lineWidth = 3; c.beginPath(); c.roundRect(12, 12, W - 24, H - 24, 30); c.stroke();
}
function paintCard(cv, game, img) {
  const c = cv.getContext('2d'), k = cv.height / 683;
  c.setTransform(1, 0, 0, 1, 0, 0); c.clearRect(0, 0, cv.width, cv.height);
  c.setTransform(1, 0, 0, k, 0, 0); if (game) paintFront(c, game, img); else paintBack(c);
  c.setTransform(1, 0, 0, k, 512, 0); paintBack(c);
  c.setTransform(1, 0, 0, 1, 0, 0);
}

/* ---------- matrices (column-major, post-multiplied in place) ---------- */
const mI = m => { m.fill(0); m[0] = m[5] = m[10] = m[15] = 1; return m; };
function mT(m, x, y, z) { for (let i = 0; i < 4; i++) m[12 + i] += m[i] * x + m[4 + i] * y + m[8 + i] * z; return m; }
function mS(m, x, y, z) { for (let i = 0; i < 4; i++) { m[i] *= x; m[4 + i] *= y; m[8 + i] *= z; } return m; }
function mR(m, a, axis) {
  const c = Math.cos(a), s = Math.sin(a), i = axis === 0 ? 1 : axis === 1 ? 2 : 0, j = axis === 0 ? 2 : axis === 1 ? 0 : 1;
  for (let k = 0; k < 4; k++) { const a1 = m[i * 4 + k], a2 = m[j * 4 + k]; m[i * 4 + k] = a1 * c + a2 * s; m[j * 4 + k] = a2 * c - a1 * s; }
  return m;
}
function mMul(a, b, o) { for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3]; return o; }
function mNrm(m, o) {
  const x0 = m[0], x1 = m[1], x2 = m[2], y0 = m[4], y1 = m[5], y2 = m[6], z0 = m[8], z1 = m[9], z2 = m[10];
  o[0] = y1 * z2 - y2 * z1; o[1] = y2 * z0 - y0 * z2; o[2] = y0 * z1 - y1 * z0;
  o[3] = z1 * x2 - z2 * x1; o[4] = z2 * x0 - z0 * x2; o[5] = z0 * x1 - z1 * x0;
  o[6] = x1 * y2 - x2 * y1; o[7] = x2 * y0 - x0 * y2; o[8] = x0 * y1 - x1 * y0; return o;
}
function mPersp(o, fovy, asp, n, f) { const t = 1 / Math.tan(fovy / 2); o.fill(0); o[0] = t / asp; o[5] = t; o[10] = (f + n) / (n - f); o[11] = -1; o[14] = 2 * f * n / (n - f); return o; }
function mLook(o, e, t) {
  let zx = e[0] - t[0], zy = e[1] - t[1], zz = e[2] - t[2], l = Math.hypot(zx, zy, zz); zx /= l; zy /= l; zz /= l;
  let xx = zz, xy = 0, xz = -zx; l = Math.hypot(xx, xz); xx /= l; xz /= l;     // up × z with up = +y
  const yx = zy * xz - zz * xy, yy = zz * xx - zx * xz, yz = zx * xy - zy * xx;
  o[0] = xx; o[1] = yx; o[2] = zx; o[3] = 0; o[4] = xy; o[5] = yy; o[6] = zy; o[7] = 0; o[8] = xz; o[9] = yz; o[10] = zz; o[11] = 0;
  o[12] = -(xx * e[0] + xy * e[1] + xz * e[2]); o[13] = -(yx * e[0] + yy * e[1] + yz * e[2]); o[14] = -(zx * e[0] + zy * e[1] + zz * e[2]); o[15] = 1; return o;
}

/* ---------- geometry: everything is a lathe (surface of revolution) apart from flat quads ---------- */
function lathe(prof, seg) {
  const n = prof.length, pos = [], nor = [], idx = [], same = (a, b) => a && b && a[0] === b[0] && a[1] === b[1];
  for (let i = 0; i < n; i++) {
    const p = prof[i], a = prof[i - 1], b = prof[i + 1]; let dr, dy;
    if (b && !same(b, p) && a && !same(a, p)) { dr = b[0] - a[0]; dy = b[1] - a[1]; }
    else if (b && !same(b, p)) { dr = b[0] - p[0]; dy = b[1] - p[1]; }
    else { dr = p[0] - a[0]; dy = p[1] - a[1]; }
    const l = Math.hypot(dr, dy) || 1, nx = dy / l, ny = -dr / l;
    for (let s = 0; s <= seg; s++) { const t = s / seg * TAU, sn = Math.sin(t), c = Math.cos(t); pos.push(p[0] * sn, p[1], p[0] * c); nor.push(nx * sn, ny, nx * c); }
  }
  for (let i = 0; i < n - 1; i++) for (let s = 0; s < seg; s++) { const a = i * (seg + 1) + s, b = a + seg + 1; idx.push(a, a + 1, b, a + 1, b + 1, b); }
  return { pos, nor, idx };
}
const arcPts = (cx, cy, r, a0, a1, N) => Array.from({ length: N + 1 }, (_, i) => { const a = a0 + (a1 - a0) * i / N; return [Math.max(0, cx + r * Math.cos(a)), cy + r * Math.sin(a)]; });
function geometry() {
  const H = Math.PI / 2;
  return {
    sphere: lathe(arcPts(0, 0, 1, -H, H, 18), 30),
    ball: lathe(arcPts(0, 0, 1, -H, H, 9), 16),
    torso: lathe([[0, -.8], [.28, -.79], [.4, -.7], [.45, -.45], [.46, -.12], [.43, .18], [.36, .42], [.24, .55], [.1, .6], [0, .6]], 30),
    collar: lathe(arcPts(.29, .49, .075, -H, 3 * H, 12), 30),
    top: lathe([[0, -.16], [2.2, -.16], [2.28, -.13], [2.32, -.07], [2.32, -.03], [2.28, .015], [2.2, .032], [2.04, .032], [2.0, .015], [1.99, 0]], 56),
    felt: lathe([[1.995, .001], [0, .001]], 56),
    leg: lathe([[0, -2.8], [.95, -2.8], [.95, -2.7], [.3, -2.4], [.2, -1.3], [.24, -.5], [.55, -.22], [.4, -.16], [0, -.16]], 28),
    cyl: lathe([[0, -1], [1, -1], [1, -1], [1, 1], [1, 1], [0, 1]], 24),
    cone: lathe([[0, 0], [1, 0], [1, 0], [0, 1]], 24),
    beanie: lathe(arcPts(0, 0, 1.07, .2, H, 12), 30),
    band: lathe([[1.02, .14], [1.11, .17], [1.13, .3], [1.11, .44], [1.02, .47]], 30),
    capDome: lathe(arcPts(0, 0, 1.05, .28, H, 12), 30),
    tophat: lathe([[0, 0], [1.15, 0], [1.19, .035], [1.15, .07], [.66, .07], [.66, .07], [.62, 1], [.62, 1], [0, 1]], 30),
    ring: lathe([[.62, 0], [.69, 0], [.69, 0], [.69, .34], [.69, .34], [.62, .34], [.62, .34], [.62, 0]], 30),
    quad: { pos: [-1, 0, -1, 1, 0, -1, 1, 0, 1, -1, 0, 1], nor: [0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0], idx: [0, 1, 2, 0, 2, 3] },
    card: {
      pos: [-.5, -.5, .008, .5, -.5, .008, .5, .5, .008, -.5, .5, .008, -.5, -.5, -.008, .5, -.5, -.008, .5, .5, -.008, -.5, .5, -.008],
      nor: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, -1, 0, 0, -1, 0, 0, -1, 0, 0, -1], idx: [0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6],
    },
  };
}

/* hat parts in head space (head = unit sphere): [mesh, colour key, mode, shine, ops...] */
function hatParts(kind) {
  const P = (mesh, col, mode, shine, ...ops) => ({ mesh, col, mode, shine, ops });
  switch (kind) {
    case 'beanie': return [P('beanie', 'out', 0, .15, ['r', -.12, 0]), P('band', 'outDk', 6, .1, ['r', -.12, 0]), P('ball', 'cream', 0, .1, ['r', -.12, 0], ['t', 0, 1.12, 0], ['s', .27, .27, .27])];
    case 'cap': return [P('capDome', 'out', 0, .35, ['r', -.06, 0]), P('cyl', 'outDk', 0, .3, ['r', -.06, 0], ['t', 0, .42, .72], ['r', .12, 0], ['s', .8, .045, .62]), P('ball', 'outDk', 0, .3, ['t', 0, 1.05, 0], ['s', .1, .08, .1])];
    case 'party': return [P('cone', 'out', 5, .3, ['r', -.22, 2], ['t', 0, .7, 0], ['s', .5, 1.15, .5]), P('ball', 'cream', 0, .1, ['r', -.22, 2], ['t', 0, 1.88, 0], ['s', .17, .17, .17])];
    case 'tophat': return [P('tophat', 'hat', 7, .55, ['r', .1, 2], ['t', 0, .7, 0], ['s', .95, .95, .95])];
    case 'crown': {
      const parts = [P('ring', 'gold', 0, 1, ['t', 0, .68, 0]), P('ball', 'gem', 0, 1, ['t', 0, .85, .69], ['s', .09, .09, .05])];
      for (let i = 0; i < 6; i++) { const a = i / 6 * TAU; parts.push(P('cone', 'gold', 0, 1, ['t', Math.sin(a) * .655, 1.0, Math.cos(a) * .655], ['s', .11, .22, .11]), P('ball', 'gold', 0, 1, ['t', Math.sin(a) * .655, 1.24, Math.cos(a) * .655], ['s', .05, .05, .05])); }
      return parts;
    }
    case 'sprout': return [P('cyl', 'stem', 0, .2, ['t', 0, 1.06, 0], ['s', .05, .22, .05]),
      P('ball', 'leaf', 0, .4, ['t', -.2, 1.3, 0], ['r', .5, 2], ['s', .26, .07, .14]), P('ball', 'leaf', 0, .4, ['t', .2, 1.3, 0], ['r', -.5, 2], ['s', .26, .07, .14])];
    default: return [];
  }
}

const VS = `attribute vec3 aP;attribute vec3 aN;uniform mat4 uVP;uniform mat4 uM;uniform mat3 uNM;varying vec3 vW;varying vec3 vN;varying vec3 vL;
void main(){vec4 w=uM*vec4(aP,1.0);vW=w.xyz;vN=uNM*aN;vL=aP;gl_Position=uVP*w;}`;
const FS = `precision mediump float;varying vec3 vW;varying vec3 vN;varying vec3 vL;
uniform vec3 uC;uniform vec3 uC2;uniform vec3 uEye;uniform vec4 uP;uniform vec2 uAO;uniform float uMode;uniform vec4 uFace;uniform sampler2D uTex;
const vec3 FOG=vec3(0.039,0.047,0.071);
void main(){
 if(uMode>7.5){float r=length(vL.xz);
  if(uMode<8.5){float a=(1.0-smoothstep(0.1,1.0,r))*uP.z;gl_FragColor=vec4(0.0,0.0,0.0,a);return;}
  float g=exp(-pow((r-0.72)/0.13,2.0))+0.45*(1.0-smoothstep(0.0,0.85,r));g*=1.0-smoothstep(0.88,1.0,r);float a=clamp(g*uP.z,0.0,1.0);gl_FragColor=vec4(uC*a,a);return;}
 vec3 base=uC;vec3 n=normalize(vN);vec3 v=normalize(uEye-vW);
 if(uMode>0.5&&uMode<1.5){vec2 f=vL.xy*0.625+0.5;
  if(vL.z>0.0&&f.x>0.0&&f.x<1.0&&f.y>0.0&&f.y<1.0){vec4 t=texture2D(uTex,uFace.xy+f*uFace.zw);base=mix(base,t.rgb,t.a);}}
 else if(uMode>1.5&&uMode<2.5){float r=length(vW.xz);float g=sin(r*31.0+sin(atan(vW.z,vW.x)*5.0+r*2.0)*1.3)*0.5+0.5;base*=0.84+0.18*g;}
 else if(uMode>2.5&&uMode<3.5){float r=length(vW.xz);float h=fract(sin(dot(floor(vW.xz*110.0),vec2(12.9898,78.233)))*43758.5453);
  base*=(0.94+0.07*h)*(1.0-0.3*smoothstep(1.0,2.0,r));}
 else if(uMode>3.5&&uMode<4.5){vec2 q=abs(vL.xy)*vec2(1.0,1.34)-vec2(0.43,0.6);if(length(max(q,0.0))>0.07)discard;
  vec2 uv=vL.xy+0.5;uv.x=vL.z>0.0?uv.x*0.5:(1.0-uv.x)*0.5+0.5;base=texture2D(uTex,uv).rgb;}
 else if(uMode>4.5&&uMode<5.5){base=mix(uC,uC2,step(0.5,fract(vL.y*3.0+vL.x*0.6)));}
 else if(uMode>5.5&&uMode<6.5){base*=0.82+0.18*smoothstep(-0.4,0.4,sin(atan(vL.x,vL.z)*26.0));}
 else if(uMode>6.5){if(vL.y>0.1&&vL.y<0.27&&length(vL.xz)<0.75)base=uC2;}
 vec3 L=normalize(vec3(-0.5,0.9,0.62));float d=dot(n,L);float diff=smoothstep(-0.2,0.85,d);
 vec3 amb=mix(vec3(0.26,0.21,0.25),vec3(0.56,0.63,0.86),n.y*0.5+0.5);
 float rim=pow(1.0-max(dot(n,v),0.0),3.0);vec3 h=normalize(L+v);float sp=pow(max(dot(n,h),0.0),42.0)*uP.y;
 float ao=1.0-uAO.x*pow(clamp(-vL.y,0.0,1.0),2.0)-uAO.y*smoothstep(0.15,0.58,vL.y);
 vec3 col=base*(amb*0.72+vec3(1.0,0.94,0.85)*diff*0.78)*ao+vec3(0.43,0.64,1.0)*rim*0.42+sp+base*uP.x;
 if(uMode>3.5&&uMode<4.5)col=base*(0.8+0.28*diff)+sp*0.5+vec3(0.43,0.64,1.0)*rim*0.12;
 col=mix(col,FOG,1.0-smoothstep(-1.15,-0.08,vW.y));
 gl_FragColor=vec4(col,1.0);}`;

/* ---------- one table instance ---------- */
let inst = null;

function mount(container, deps) {
  if (inst) inst.unmount();
  deps = deps || {};
  const mq = window.matchMedia ? matchMedia('(prefers-reduced-motion: reduce)') : null;
  let reduced = !!(mq && mq.matches);
  let disposed = false, raf = 0, dirty = true, lastDraw = 0, animEnd = 0, awakeUntil = 0, visible = !document.hidden, onscreen = true;
  let W = 1, H = 1, dpr = 1, state = { players: [] }, selfId = deps.selfId, focus = tw(0), cardSpin = tw(Math.PI), pick = null, pickKey = '', rolling = false, rollT0 = 0, rollA0 = 0, pickedAmt = tw(0);
  const cam = { px: 0, py: 0, tx: 0, ty: 0 };
  const chars = new Map();

  container.classList.add('tb');
  container.setAttribute('role', 'group');
  container.setAttribute('aria-label', 'Table');
  const labels = el('div', 'tb-labels'), center = el('div', 'tb-center'), centerIn = el('div');
  const cap = el('div', 'tb-cap'), capSmall = el('small', '', "Tonight's pick"), capName = el('b');
  const reroll = el('button', 'tb-reroll', 'Reroll'); reroll.type = 'button';
  cap.append(capSmall, capName); centerIn.append(cap, reroll); center.append(centerIn); center.hidden = true;
  reroll.addEventListener('click', () => { if (deps.onReroll) deps.onReroll(); });
  let canvas = el('canvas', 'tb-canvas'); canvas.setAttribute('aria-hidden', 'true');
  container.append(canvas, labels, center);

  const cardCv = document.createElement('canvas'); cardCv.width = 1024; cardCv.height = 1024; paintCard(cardCv, null);

  /* renderer: WebGL first, 2D fallback */
  let gl = null, R = null, ctx2 = null;
  if (!deps.force2D) R = initGL();
  if (!R) init2D();

  function tw(v) { return { v0: v, v1: v, t0: 0, d: 0, e: outCubic }; }
  function tv(t, now) { if (!t.d || now >= t.t0 + t.d) return t.v1; const p = Math.max(0, (now - t.t0) / t.d); return t.v0 + (t.v1 - t.v0) * t.e(p); }
  function tto(t, v, d, e, now = performance.now()) { t.v0 = tv(t, now); t.v1 = v; t.t0 = now; t.d = reduced ? 0 : d; if (e) t.e = e; animEnd = Math.max(animEnd, now + t.d); }

  function initGL() {
    const attrs = { alpha: true, antialias: true, depth: true, premultipliedAlpha: true, powerPreference: 'low-power', failIfMajorPerformanceCaveat: !deps.allowSoftware };
    let g; try { g = canvas.getContext('webgl', attrs); } catch (e) { g = null; }
    if (!g) return null;
    const sh = (type, src) => { const s = g.createShader(type); g.shaderSource(s, src); g.compileShader(s); if (!g.getShaderParameter(s, g.COMPILE_STATUS)) { console.warn('table shader', g.getShaderInfoLog(s)); return null; } return s; };
    const vs = sh(g.VERTEX_SHADER, VS), fs = sh(g.FRAGMENT_SHADER, FS);
    const prog = g.createProgram();
    if (vs && fs) { g.attachShader(prog, vs); g.attachShader(prog, fs); g.linkProgram(prog); }
    if (!vs || !fs || !g.getProgramParameter(prog, g.LINK_STATUS)) { const lc = g.getExtension('WEBGL_lose_context'); if (lc) lc.loseContext(); swapCanvas(); return null; }
    g.deleteShader(vs); g.deleteShader(fs);
    gl = g;
    const u = {}; for (const n of ['uVP', 'uM', 'uNM', 'uC', 'uC2', 'uEye', 'uP', 'uAO', 'uMode', 'uFace', 'uTex']) u[n] = g.getUniformLocation(prog, n);
    const aP = g.getAttribLocation(prog, 'aP'), aN = g.getAttribLocation(prog, 'aN');
    const meshes = {}, geo = geometry();
    for (const k in geo) {
      const { pos, nor, idx } = geo[k], n = pos.length / 3, data = new Float32Array(n * 6);
      for (let i = 0; i < n; i++) data.set([pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2], nor[i * 3], nor[i * 3 + 1], nor[i * 3 + 2]], i * 6);
      const vbo = g.createBuffer(); g.bindBuffer(g.ARRAY_BUFFER, vbo); g.bufferData(g.ARRAY_BUFFER, data, g.STATIC_DRAW);
      const ibo = g.createBuffer(); g.bindBuffer(g.ELEMENT_ARRAY_BUFFER, ibo); g.bufferData(g.ELEMENT_ARRAY_BUFFER, new Uint16Array(idx), g.STATIC_DRAW);
      meshes[k] = { vbo, ibo, count: idx.length };
    }
    g.pixelStorei(g.UNPACK_FLIP_Y_WEBGL, true);
    const tex = (src) => {
      const t = g.createTexture(); g.bindTexture(g.TEXTURE_2D, t);
      g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, g.RGBA, g.UNSIGNED_BYTE, src); g.generateMipmap(g.TEXTURE_2D);
      g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MIN_FILTER, g.LINEAR_MIPMAP_LINEAR); g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MAG_FILTER, g.LINEAR);
      g.texParameteri(g.TEXTURE_2D, g.TEXTURE_WRAP_S, g.CLAMP_TO_EDGE); g.texParameteri(g.TEXTURE_2D, g.TEXTURE_WRAP_T, g.CLAMP_TO_EDGE);
      return t;
    };
    const atlas = document.createElement('canvas'); atlas.width = 1024; atlas.height = 256;
    const ac = atlas.getContext('2d'); for (let i = 0; i < FACES.length; i++) { drawFace(ac, i * 128, 0, 128, i, false); drawFace(ac, i * 128, 128, 128, i, true); }
    const faceTex = tex(atlas); atlas.width = atlas.height = 0;
    const cardTex = tex(cardCv);
    g.useProgram(prog); g.enableVertexAttribArray(aP); g.enableVertexAttribArray(aN);
    g.activeTexture(g.TEXTURE0); g.uniform1i(u.uTex, 0);
    canvas.addEventListener('webglcontextlost', onLost);
    return { prog, u, aP, aN, meshes, faceTex, cardTex, VP: new Float32Array(16), V: new Float32Array(16), P: new Float32Array(16), M: new Float32Array(16), Hd: new Float32Array(16), R0: new Float32Array(16), N: new Float32Array(9), last: null, eye: [0, 0, 0] };
  }
  function onLost(e) { e.preventDefault(); releaseGL(true); init2D(); dirty = true; kick(); }
  function swapCanvas() { const c = el('canvas', 'tb-canvas'); c.setAttribute('aria-hidden', 'true'); canvas.replaceWith(c); canvas = c; }
  function init2D() { swapCanvas(); ctx2 = canvas.getContext('2d'); container.classList.add('tb-2d'); resize(); }
  function releaseGL(lost) {
    if (!gl) return; canvas.removeEventListener('webglcontextlost', onLost);
    if (!lost) {
      for (const k in R.meshes) { gl.deleteBuffer(R.meshes[k].vbo); gl.deleteBuffer(R.meshes[k].ibo); }
      gl.deleteTexture(R.faceTex); gl.deleteTexture(R.cardTex); gl.deleteProgram(R.prog);
      const lc = gl.getExtension('WEBGL_lose_context'); if (lc) lc.loseContext();
    }
    gl = null; R = null;
  }
  function uploadCard() {
    if (!gl) return true;
    try { gl.bindTexture(gl.TEXTURE_2D, R.cardTex); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, cardCv); gl.generateMipmap(gl.TEXTURE_2D); return true; }
    catch (e) { return false; }
  }

  /* drawing (WebGL) */
  function draw(mesh, M, col, mode = 0, shine = .3, col2 = null, ao = null, face = null) {
    const g = gl, u = R.u, m = R.meshes[mesh];
    if (R.last !== m) { g.bindBuffer(g.ARRAY_BUFFER, m.vbo); g.vertexAttribPointer(R.aP, 3, g.FLOAT, false, 24, 0); g.vertexAttribPointer(R.aN, 3, g.FLOAT, false, 24, 12); g.bindBuffer(g.ELEMENT_ARRAY_BUFFER, m.ibo); R.last = m; }
    g.uniformMatrix4fv(u.uM, false, M); g.uniformMatrix3fv(u.uNM, false, mNrm(M, R.N));
    g.uniform3fv(u.uC, col); if (col2) g.uniform3fv(u.uC2, col2);
    g.uniform4f(u.uP, 0, shine, 1, 0); g.uniform1f(u.uMode, mode);
    g.uniform2f(u.uAO, ao ? ao[0] : 0, ao ? ao[1] : 0);
    if (face) g.uniform4fv(u.uFace, face);
    g.drawElements(g.TRIANGLES, m.count, g.UNSIGNED_SHORT, 0);
  }
  function fx(list, mode, x, z, sx, sz, rot, op, col) { list.push([mode, x, z, sx, sz, rot, op, col]); }

  const BLUE = [.43, .66, 1], GREEN = [.35, .92, .55], WOOD = rgb('#9a6440'), WOOD_DK = rgb('#4a2f22'), FELT = rgb('#27508f'), CARD_GLOW = [.45, .68, 1];
  function camera(now) {
    const asp = W / H, ex = cam.px * .45, ey = -cam.py * .25;
    let e = [ex, 4.9 + ey, 7.9], t = [0, .72, -.2];
    const f = tv(focus, now), me = f > 0 && chars.get(String(selfId));
    if (me) {
      const a = tv(me.ang, now), hx = Math.sin(a) * RS, hz = -Math.cos(a) * RS, hy = 1.15;
      let dx = e[0] - hx, dz = e[2] - hz; const l = Math.hypot(dx, dz); dx /= l; dz /= l;
      const fe = [hx + dx * 5.4, hy + 1.5, hz + dz * 5.4], ft = [hx, hy - .1, hz];
      e = e.map((v, i) => lerp(v, fe[i], f)); t = t.map((v, i) => lerp(v, ft[i], f));
    }
    const d = Math.hypot(e[0] - t[0], e[1] - t[1], e[2] - t[2]);
    const half = lerp(4.1, 2.1, f), tanV = Math.max(Math.tan(lerp(deps.fov || 19.5, 19.5, f) * Math.PI / 180), half / (d * asp));
    mPersp(R.P, 2 * Math.atan(tanV), asp, .5, 40); mLook(R.V, e, t); mMul(R.P, R.V, R.VP); R.eye = e;
  }
  function drawGL(now) {
    const g = gl, u = R.u, amp = reduced ? 0 : clamp((awakeUntil - now) / 1500, 0, 1);
    g.viewport(0, 0, canvas.width, canvas.height); g.clearColor(0, 0, 0, 0); g.clear(g.COLOR_BUFFER_BIT | g.DEPTH_BUFFER_BIT);
    g.enable(g.DEPTH_TEST); g.disable(g.BLEND); g.depthMask(true); g.disable(g.CULL_FACE);
    camera(now); R.last = null;
    g.uniformMatrix4fv(u.uVP, false, R.VP); g.uniform3fv(u.uEye, R.eye);
    const M = R.M, fxs = [];
    draw('top', mI(M), WOOD, 2, .35);
    draw('felt', M, FELT, 3, .05);
    draw('leg', M, WOOD_DK, 2, .2);
    for (const c of chars.values()) drawChar(c, now, amp, fxs);
    // card
    const bob = amp * .03 * Math.sin(now * .0017), ca = cardAngle(now);
    g.bindTexture(g.TEXTURE_2D, R.cardTex);
    if (pick || rolling) {
      mI(M); mT(M, 0, CARD_Y + bob, CARD_Z); mR(M, CARD_TILT, 0); mR(M, ca, 1); mS(M, 1, 1.34, 1);
      draw('card', M, [1, 1, 1], 4, .5);
      fx(fxs, 8, 0, CARD_Z + .22, .62, .38, 0, .42);
    }
    const pa = tv(pickedAmt, now); if (pa > .01) fx(fxs, 9, 0, CARD_Z + .05, 1.1, 1.1, 0, .5 * pa * (1 + amp * .12 * Math.sin(now * .003)), CARD_GLOW);
    // soft shadows and glows
    g.enable(g.BLEND); g.blendFunc(g.ONE, g.ONE_MINUS_SRC_ALPHA); g.depthMask(false);
    for (const f of fxs) {
      mI(M); mT(M, f[1], .012, f[2]); mR(M, f[5], 1); mS(M, f[3], 1, f[4]);
      g.uniformMatrix4fv(u.uM, false, M); g.uniform1f(u.uMode, f[0]); g.uniform4f(u.uP, 0, 0, f[6], 0); if (f[7]) g.uniform3fv(u.uC, f[7]);
      const m = R.meshes.quad; if (R.last !== m) { g.bindBuffer(g.ARRAY_BUFFER, m.vbo); g.vertexAttribPointer(R.aP, 3, g.FLOAT, false, 24, 0); g.vertexAttribPointer(R.aN, 3, g.FLOAT, false, 24, 12); g.bindBuffer(g.ELEMENT_ARRAY_BUFFER, m.ibo); R.last = m; }
      g.drawElements(g.TRIANGLES, m.count, g.UNSIGNED_SHORT, 0);
    }
    g.depthMask(true); g.disable(g.BLEND);
    placeLabels(now, projGL);
  }
  function hop(c, now) {
    const p = (now - c.hop) / 560; if (reduced || p < 0 || p >= 1) return [0, 0];
    return [Math.sin(Math.PI * p) * .34 * (1 - p * .3), Math.sin(TAU * p) * .06];
  }
  function drawChar(c, now, amp, fxs) {
    const M = R.M, Hd = R.Hd, R0 = R.R0;
    const a = tv(c.ang, now), sc = Math.max(.0001, tv(c.scale, now)), rd = tv(c.ready, now), rdc = clamp(rd, 0, 1);
    const [hy, sq] = hop(c, now), br = amp * Math.sin(now * .0022 + c.ph);
    const sx = Math.sin(a) * RS, sz = -Math.cos(a) * RS, yaw = -a * .55;
    mI(R0); mT(R0, sx, hy * sc, sz); mR(R0, yaw, 1); mS(R0, sc, sc, sc);
    M.set(R0); mS(M, 1 + sq + br * .012, 1 - sq + br * .02, 1 + sq + br * .012); draw('torso', M, c.cOut, 0, .3, null, [0, .38]);
    M.set(R0); draw('collar', M, c.cCollar, 0, .3);
    const sway = amp * (.05 * Math.sin(now * .0013 + c.ph * 1.7) + rdc * .07 * Math.sin(now * .006 + c.ph));
    Hd.set(R0); mT(Hd, 0, 1.08 + br * .025 - sq * .6, .02); mR(Hd, sway, 2); mR(Hd, -.1 - .14 * rdc, 0); mS(Hd, .62 * 1.06, .62 * .96, .62);
    if (now > c.blink + 140 && amp > .5 && now > c.nextBlink) { c.blink = now; c.nextBlink = now + 2400 + Math.random() * 3200; }
    const blinking = amp > .5 && now - c.blink < 140;
    if (blinking || now - c.blink < 150) { const wake = c.blink + 150; animEnd = Math.max(animEnd, wake); }
    gl.bindTexture(gl.TEXTURE_2D, R.faceTex);
    draw('sphere', Hd, c.cBody, 1, .45, null, [.38, 0], [c.look.face / 8, blinking ? 0 : .5, 1 / 8, .5]);
    for (const p of c.hat) {
      M.set(Hd); for (const o of p.ops) o[0] === 't' ? mT(M, o[1], o[2], o[3]) : o[0] === 's' ? mS(M, o[1], o[2], o[3]) : mR(M, o[1], o[2]);
      draw(p.mesh, M, c.col[p.col], p.mode, p.shine, c.col.cream);
    }
    const dcx = -Math.sin(a), dcz = Math.cos(a), tx = Math.cos(a), tz = Math.sin(a);
    for (const s of [-1, 1]) {
      const wave = amp * rdc * .08 * Math.sin(now * .011 + s * 1.3 + c.ph);
      const ux = Math.cos(yaw) * s * .76 + Math.sin(yaw) * .12, uz = -Math.sin(yaw) * s * .76 + Math.cos(yaw) * .12;
      const ox = lerp(dcx * .62 + tx * s * .5, ux, rdc), oz = lerp(dcz * .62 + tz * s * .5, uz, rdc);
      const oy = lerp(.1, 1.3, rd) + wave + hy * .8;
      mI(M); mT(M, sx + ox * sc, oy * sc, sz + oz * sc); mS(M, .15 * sc, .13 * sc, .15 * sc);
      draw('ball', M, c.cBody, 0, .45);
      if (rdc < .95) fx(fxs, 8, sx + ox * sc, sz + oz * sc, .22 * sc, .22 * sc, 0, .38 * (1 - rdc) * sc);
    }
    fx(fxs, 8, sx + dcx * .62 * sc, sz + dcz * .62 * sc, .66 * sc, .3 * sc, -a, .3 * sc);
    const pulse = c.ready ? .1 * amp * Math.sin(now * .004 + c.ph) : 0;
    fx(fxs, 9, -dcx * 1.82, -dcz * 1.82, .48 * sc, .48 * sc, 0, (lerp(c.self ? .3 : .16, .62, rdc) + pulse) * sc, rdc > .5 ? GREEN : c.self ? BLUE : c.cOut);
  }
  function cardAngle(now) {
    if (rolling) return rollA0 + (reduced ? 0 : (now - rollT0) * .012);
    return tv(cardSpin, now);
  }
  function projGL(x, y, z) {
    const m = R.VP, cw = m[3] * x + m[7] * y + m[11] * z + m[15];
    return [((m[0] * x + m[4] * y + m[8] * z + m[12]) / cw * .5 + .5) * W, (1 - ((m[1] * x + m[5] * y + m[9] * z + m[13]) / cw * .5 + .5)) * H];
  }

  /* drawing (2D fallback): static, redrawn only on change */
  const s2 = () => Math.min(W / 10.8, H / 7.4);
  function proj2D(x, y, z) { const s = s2(); return [W / 2 + x * s, H * .56 + z * s * .46 - y * s * .88]; }
  function draw2D(now) {
    const c = ctx2, s = s2(); c.setTransform(dpr, 0, 0, dpr, 0, 0); c.clearRect(0, 0, W, H);
    const list = [...chars.values()].map(ch => ({ ch, a: ch.ang.v1 })).sort((p, q) => Math.cos(q.a) - Math.cos(p.a));
    const behind = list.filter(p => -Math.cos(p.a) * RS < .3), front = list.filter(p => -Math.cos(p.a) * RS >= .3);
    for (const p of behind) char2D(c, p.ch, s);
    const [tx, ty] = proj2D(0, 0, 0), rx = 2.32 * s, ry = 2.32 * s * .46, th = .16 * s * .88;
    c.fillStyle = '#4a2f22'; c.beginPath(); c.ellipse(tx, ty + th, rx, ry, 0, 0, TAU); c.fill();
    c.fillStyle = '#9a6440'; c.beginPath(); c.ellipse(tx, ty, rx, ry, 0, 0, TAU); c.fill();
    const fg = c.createRadialGradient(tx, ty, 0, tx, ty, 2 * s); fg.addColorStop(0, '#2c5aa0'); fg.addColorStop(1, '#1b3a6b');
    c.fillStyle = fg; c.beginPath(); c.ellipse(tx, ty, 2 * s, 2 * s * .46, 0, 0, TAU); c.fill();
    for (const p of list) {
      const ch = p.ch, a = p.a, dcx = -Math.sin(a), dcz = Math.cos(a), [mx, my] = proj2D(-dcx * 1.82, 0, -dcz * 1.82);
      c.strokeStyle = ch.ready ? 'rgba(90,235,140,.6)' : ch.self ? 'rgba(110,168,255,.45)' : 'rgba(255,255,255,.12)'; c.lineWidth = .06 * s;
      c.beginPath(); c.ellipse(mx, my, .36 * s, .36 * s * .46, 0, 0, TAU); c.stroke();
    }
    for (const p of front) char2D(c, p.ch, s);
    for (const p of list) hands2D(c, p.ch, s);
    const [cx, cy] = proj2D(0, CARD_Y, CARD_Z), cw = 1 * s, chh = 1.34 * s * .82;
    c.save(); c.beginPath(); c.roundRect(cx - cw / 2, cy - chh / 2, cw, chh, .07 * s); c.clip();
    c.drawImage(cardCv, pick ? 0 : 512, 0, 512, 1024, cx - cw / 2, cy - chh / 2, cw, chh); c.restore();
    placeLabels(now, proj2D);
  }
  function char2D(c, ch, s) {
    const a = ch.ang.v1, x = Math.sin(a) * RS, z = -Math.cos(a) * RS, [bx, by] = proj2D(x, -.1, z);
    c.fillStyle = ch.look.outfit; c.beginPath(); c.ellipse(bx, by, .46 * s, .62 * s, 0, 0, TAU); c.fill();
    c.fillStyle = shade(ch.look.outfit, .3); c.beginPath(); c.ellipse(bx, by - .5 * s, .3 * s, .09 * s, 0, 0, TAU); c.fill();
    const [hx, hy] = proj2D(x, 1.08, z); drawHead2D(c, hx, hy, .62 * s, ch.look, false);
  }
  function hands2D(c, ch, s) {
    const a = ch.ang.v1, sx = Math.sin(a) * RS, sz = -Math.cos(a) * RS, dcx = -Math.sin(a), dcz = Math.cos(a), tx = Math.cos(a), tz = Math.sin(a);
    for (const k of [-1, 1]) {
      let [hx, hy] = proj2D(sx + dcx * .62 + tx * k * .5, .1, sz + dcz * .62 + tz * k * .5);
      if (ch.ready) { [hx, hy] = proj2D(sx, 1.2, sz); hx += k * .82 * s; }
      c.fillStyle = ch.look.body; c.beginPath(); c.arc(hx, hy, .15 * s, 0, TAU); c.fill();
    }
  }

  /* labels and caption follow the projected scene */
  function placeLabels(now, P) {
    for (const c of chars.values()) {
      const a = c.ang.v1 === undefined ? 0 : tv(c.ang, now), [hy] = gl ? hop(c, now) : [0];
      const y = 1.08 + .6 + HAT_H[c.look.hat] * .62 + .3 + hy, [x, sy] = P(Math.sin(a) * RS, y, -Math.cos(a) * RS);
      c.tag.style.transform = `translate3d(${x.toFixed(1)}px,${sy.toFixed(1)}px,0)`;
    }
    const [x, y] = P(0, -.02, .98); center.style.transform = `translate3d(${x.toFixed(1)}px,${y.toFixed(1)}px,0)`;
  }

  /* loop: render on change, animate only while something moves, sleep when idle, hidden or off-screen */
  function kick() { if (!raf && !disposed && visible && onscreen) raf = requestAnimationFrame(frame); }
  function frame(now) {
    raf = 0; if (disposed) return;
    if (ctx2) { draw2D(now); dirty = false; return; }
    const moving = now < animEnd || rolling || Math.abs(cam.tx - cam.px) + Math.abs(cam.ty - cam.py) > .002;
    const idle = !reduced && now < awakeUntil;
    if (!moving && !dirty && idle && now - lastDraw < 32) { raf = requestAnimationFrame(frame); return; }
    if (!moving && !dirty && !idle && lastDraw > awakeUntil) return;
    cam.px += (cam.tx - cam.px) * .1; cam.py += (cam.ty - cam.py) * .1;
    for (const [id, c] of chars) if (c.leaving && now >= c.scale.t0 + c.scale.d) { c.tag.remove(); chars.delete(id); }
    lastDraw = now; dirty = false; drawGL(now);
    if (moving || idle || (!reduced && now < awakeUntil + 50)) raf = requestAnimationFrame(frame);
  }
  function wake(ms = 14000) { awakeUntil = Math.max(awakeUntil, performance.now() + ms); dirty = true; kick(); }

  function resize() {
    const r = container.getBoundingClientRect(); W = Math.max(1, r.width); H = Math.max(1, r.height);
    dpr = Math.min(window.devicePixelRatio || 1, 1.5); if (W * H * dpr * dpr > 2.4e6) dpr = Math.sqrt(2.4e6 / (W * H));
    canvas.width = Math.round(W * dpr); canvas.height = Math.round(H * dpr); dirty = true; kick();
  }
  const ro = window.ResizeObserver ? new ResizeObserver(resize) : null; if (ro) ro.observe(container); else window.addEventListener('resize', resize);
  const io = window.IntersectionObserver ? new IntersectionObserver(es => { onscreen = es[es.length - 1].isIntersecting; if (onscreen) { dirty = true; kick(); } else if (raf) { cancelAnimationFrame(raf); raf = 0; } }) : null;
  if (io) io.observe(container);
  const onVis = () => { visible = !document.hidden; if (visible) { dirty = true; kick(); } else if (raf) { cancelAnimationFrame(raf); raf = 0; } };
  document.addEventListener('visibilitychange', onVis);
  const onMq = () => { reduced = mq.matches; dirty = true; kick(); };
  if (mq) mq.addEventListener('change', onMq);
  const onMove = e => { if (reduced || !gl) return; const r = container.getBoundingClientRect(); cam.tx = clamp((e.clientX - r.left) / r.width * 2 - 1, -1, 1); cam.ty = clamp((e.clientY - r.top) / r.height * 2 - 1, -1, 1); wake(); };
  const onLeave = () => { cam.tx = cam.ty = 0; kick(); };
  container.addEventListener('pointermove', onMove); container.addEventListener('pointerleave', onLeave);
  if (document.fonts && document.fonts.load) Promise.all([document.fonts.load('italic 900 80px Barlow'), document.fonts.load('800 19px Manrope')]).then(() => { if (!disposed) { repaintCard(); dirty = true; kick(); } }, () => {});
  resize();

  /* state */
  function setLook(c, look) {
    c.look = look; c.cBody = rgb(look.body); c.cOut = rgb(look.outfit); c.cCollar = rgb(shade(look.outfit, .35));
    c.col = { out: c.cOut, outDk: rgb(shade(look.outfit, -.22)), cream: rgb(CREAM), gold: rgb(GOLD), gem: rgb('#ff4f6d'), hat: rgb(TOPHAT), stem: rgb('#3fae5a'), leaf: rgb('#6ad178') };
    if (look.hat === 'tophat') c.col.cream = c.cOut;
    c.hat = hatParts(look.hat); c.key = JSON.stringify(look);
  }
  function update(st) {
    if (disposed) return;
    state = st && typeof st === 'object' ? st : { players: [] };
    if (state.selfId != null) selfId = state.selfId;
    const now = performance.now(), ps = (Array.isArray(state.players) ? state.players : []).filter(p => p && p.id != null);
    const angles = seatAngles(ps.length), ids = new Set();
    ps.forEach((p, i) => {
      const id = String(p.id); ids.add(id);
      const look = normLook(p.look, id); let c = chars.get(id);
      if (!c) {
        c = { id, ang: tw(angles[i]), scale: tw(0), ready: tw(p.ready ? 1 : 0), hop: -1e9, ph: (hash(id) % 1000) / 159, blink: -1e9, nextBlink: now + Math.random() * 3000, leaving: false };
        c.tag = el('div', 'tb-tag'); const pill = el('div', 'tb-pill'); c.nameEl = el('b'); c.readyEl = el('i'); pill.append(c.nameEl, c.readyEl); c.tag.append(pill); labels.append(c.tag);
        setLook(c, look); chars.set(id, c); tto(c.scale, 1, 560, outBack, now);
      } else {
        if (c.leaving) { c.leaving = false; c.tag.classList.remove('out'); tto(c.scale, 1, 400, outBack, now); }
        if (c.ang.v1 !== angles[i]) tto(c.ang, angles[i], 650, outCubic, now);
        if (c.key !== JSON.stringify(look)) { setLook(c, look); c.hop = now; animEnd = Math.max(animEnd, now + 560); }
        if (!!c.readyState !== !!p.ready) { tto(c.ready, p.ready ? 1 : 0, p.ready ? 520 : 380, p.ready ? outBack : outCubic, now); if (p.ready) { c.hop = now; animEnd = Math.max(animEnd, now + 560); } }
      }
      c.readyState = !!p.ready; c.ready.v1 = p.ready ? 1 : 0; c.self = selfId != null && String(selfId) === id;
      c.nameEl.textContent = String(p.name || 'Player'); c.readyEl.textContent = p.ready ? 'Ready' : 'Not ready';
      c.tag.classList.toggle('ready', !!p.ready); c.tag.classList.toggle('me', c.self);
    });
    for (const [id, c] of chars) if (!ids.has(id) && !c.leaving) { c.leaving = true; c.tag.classList.add('out'); tto(c.scale, 0, 320, inCubic, now); }
    // pick and rolling
    const g = resolvePick(state), key = g ? `${g.id}\u0000${g.name}` : '';
    const wasRolling = rolling; rolling = !!state.rolling && !reduced;
    if (rolling && !wasRolling) { rollA0 = cardAngle(now); rollT0 = now; }
    if (key !== pickKey || (wasRolling && !rolling)) {
      const from = wasRolling ? rollA0 + (now - rollT0) * .012 : tv(cardSpin, now), changed = key !== pickKey;
      pickKey = key; pick = g; if (changed) repaintCard();
      cardSpin.v1 = from; cardSpin.d = 0;
      const target = g ? Math.ceil(from / TAU) * TAU + (wasRolling ? TAU : 2 * TAU) : Math.ceil((from - Math.PI) / TAU) * TAU + Math.PI + TAU;
      tto(cardSpin, target, wasRolling ? 900 : 1300, outQuart, now);
      tto(pickedAmt, g ? 1 : 0, 700, outCubic, now);
    }
    center.hidden = !g && !rolling;
    cap.classList.toggle('tb-sr', !rolling); capSmall.textContent = rolling ? 'Picking…' : "Tonight's pick"; capName.textContent = rolling ? '' : g ? g.name : '';
    reroll.hidden = !deps.onReroll || !g || state.canReroll === false; reroll.disabled = rolling;
    container.setAttribute('aria-label', `Table with ${ps.length} ${ps.length === 1 ? 'player' : 'players'}, ${ps.filter(p => p.ready).length} ready${g ? `, playing ${g.name}` : ''}`);
    wake();
  }
  function resolvePick(st) {
    let p = st.pick; if (p == null || p === '' || p === false) return null;
    const games = Array.isArray(st.games) ? st.games : [];
    if (typeof p !== 'object') p = games.find(x => x && String(x.id) === String(p)) || (Number.isInteger(p) && games[p]) || { id: p, name: String(p) };
    const name = String(p.name || p.title || p.label || 'Mystery game');
    let cover = null; try { cover = (deps.cover && deps.cover(p)) || p.cover || p.art || null; } catch (e) { cover = null; }
    return { id: p.id != null ? p.id : name, name, cover };
  }
  let coverImg = null;
  function repaintCard() {
    paintCard(cardCv, pick, null); uploadCard(); dirty = true;
    if (coverImg) { coverImg.onload = coverImg.onerror = null; coverImg = null; }
    if (!pick || !pick.cover) return;
    const want = pickKey, im = new Image(); coverImg = im; im.crossOrigin = 'anonymous'; im.decoding = 'async';
    im.onload = () => {
      if (disposed || want !== pickKey) return; coverImg = null;
      try { paintCard(cardCv, pick, im); cardCv.getContext('2d').getImageData(0, 0, 1, 1); } catch (e) { paintCard(cardCv, pick, null); }
      if (!uploadCard()) { paintCard(cardCv, pick, null); uploadCard(); }
      dirty = true; kick();
    };
    im.onerror = () => { coverImg = null; };
    im.src = pick.cover;
  }

  function unmount() {
    if (disposed) return; disposed = true;
    if (raf) cancelAnimationFrame(raf); raf = 0;
    if (ro) ro.disconnect(); else window.removeEventListener('resize', resize);
    if (io) io.disconnect();
    document.removeEventListener('visibilitychange', onVis); if (mq) mq.removeEventListener('change', onMq);
    container.removeEventListener('pointermove', onMove); container.removeEventListener('pointerleave', onLeave);
    if (coverImg) { coverImg.onload = coverImg.onerror = null; coverImg.src = ''; coverImg = null; }
    releaseGL(false); ctx2 = null;
    canvas.width = canvas.height = 0; cardCv.width = cardCv.height = 0;
    canvas.remove(); labels.remove(); center.remove(); chars.clear();
    container.classList.remove('tb', 'tb-2d'); container.removeAttribute('aria-label'); container.removeAttribute('role');
    if (inst === api) inst = null;
  }
  const api = {
    update, unmount,
    get mode() { return gl ? 'webgl' : ctx2 ? '2d' : 'none'; },
    focusSelf(on) { tto(focus, on ? 1 : 0, 700, outCubic); wake(); },
    preview(look) {
      const c = chars.get(String(selfId)); if (!c) return; const l = normLook(look, c.id);
      if (c.key !== JSON.stringify(l)) { const now = performance.now(); setLook(c, l); c.hop = now; animEnd = Math.max(animEnd, now + 560); wake(); }
    },
  };
  inst = api;
  return api;
}

function seatAngles(n) {
  if (n <= 0) return []; if (n === 1) return [0];
  const step = Math.min(40, 200 / (n - 1)) * Math.PI / 180, tot = step * (n - 1);
  return Array.from({ length: n }, (_, i) => -tot / 2 + i * step);
}
function el(tag, cls, text) { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }

/* ---------- customiser panel (plain HTML; previews live on the table when one is mounted) ---------- */
function customise(look, onChange, opts) {
  opts = opts || {}; let cur = normLook(look, opts.seed || 'me');
  const root = el('div', 'tb-custom'); root.setAttribute('role', 'group'); root.setAttribute('aria-label', 'Customise your character');
  const rows = {}, icons = [];
  const row = (key, label) => { const r = el('div', 'tb-row'), o = el('div', 'tb-opts'); o.setAttribute('role', 'group'); o.setAttribute('aria-label', label); r.append(el('span', '', label), o); root.append(r); rows[key] = o; return o; };
  const swatches = (key, label, list) => { const o = row(key, label); for (const hex of list) { const b = el('button', 'tb-sw'); b.type = 'button'; b.style.background = hex; b.dataset.v = hex; b.setAttribute('aria-label', hex); b.addEventListener('click', () => set(key, hex)); o.append(b); } };
  const iconRow = (key, label, list, names) => {
    const o = row(key, label);
    list.forEach((v, i) => {
      const b = el('button', 'tb-ic'), cv = document.createElement('canvas'); b.type = 'button'; cv.width = cv.height = 72; b.append(cv); b.dataset.v = String(v);
      b.setAttribute('aria-label', names[i]); b.title = names[i]; b.addEventListener('click', () => set(key, v)); o.append(b); icons.push({ key, v, cv });
    });
  };
  swatches('body', 'Colour', BODY);
  iconRow('face', 'Face', FACES.map((_, i) => i), FACES);
  iconRow('hat', 'Hat', HATS, HATS.map(h => HAT_NAMES[h]));
  swatches('outfit', 'Outfit', OUTFIT);
  const shuffle = el('button', 'tb-shuffle', 'Surprise me'); shuffle.type = 'button';
  shuffle.addEventListener('click', () => { cur = defaultLook(Math.random()); changed(); }); root.append(shuffle);
  function set(k, v) { if (cur[k] === v) return; cur = Object.assign({}, cur, { [k]: v }); changed(); }
  function changed() { refresh(); if (inst) inst.preview(cur); if (onChange) onChange(Object.assign({}, cur)); }
  function refresh() {
    for (const k in rows) for (const b of rows[k].children) b.setAttribute('aria-pressed', String(b.dataset.v === String(cur[k])));
    for (const ic of icons) {
      const c = ic.cv.getContext('2d'), l = Object.assign({}, cur, ic.key === 'face' ? { face: ic.v, hat: 'none' } : { hat: ic.v });
      c.clearRect(0, 0, 72, 72); drawHead2D(c, 36, ic.key === 'hat' ? 46 : 36, ic.key === 'hat' ? 20 : 33, l, false);
    }
  }
  refresh();
  if (inst) inst.focusSelf(true);
  return {
    el: root,
    get look() { return Object.assign({}, cur); },
    set(l) { cur = normLook(l, opts.seed || 'me'); refresh(); },
    close() { if (inst) inst.focusSelf(false); root.remove(); },
  };
}

window.Table = {
  mount(container, deps) { mount(container, deps); return window.Table; },
  update(state) { if (inst) inst.update(state); },
  customise,
  unmount() { if (inst) inst.unmount(); },
  get mode() { return inst ? inst.mode : 'none'; },
  defaultLook, normLook,
  options: { body: BODY.slice(), outfit: OUTFIT.slice(), faces: FACES.slice(), hats: HATS.slice() },
};
})();
