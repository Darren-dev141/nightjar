// Wide art for the demo games Home continues with: the same scenes as their covers, drawn 16:9 with the subject at the
// end side and calm ground at the start side, where the stage puts its words. `node covers.mjs --wide` renders them.
import { Art, poly } from './covers.mjs';

const W = 1600; const H = 900;

/** By the game's slug, as in covers.mjs. */
export const wideScenes = {};

wideScenes['racing-game'] = () => {
  const a = new Art(W, H, 12); const hz = 470; const vx = 1070; const u = 900;
  a.bg(a.lin([[0, '#120826'], [0.2, '#4b1160'], [0.36, '#c5275c'], [0.47, '#ff6d3a'], [0.522, '#ffc56b'], [1, '#ffc56b']]));
  a.stars(150, hz * 0.5, '#ffe9f4', 1.5); a.glow(vx, hz, 860, '#ffb36b', 0.8);
  a.circle(vx, hz - 92, 150, a.rad(vx, hz - 92, 150, [[0, '#fff6d6'], [0.72, '#ffd98a'], [1, '#ff9d4f']]));
  a.path(a.ridge(hz - 34, 74, 0.56, 8), '#6d1a5e', 0.9); a.path(a.ridge(hz - 8, 48, 0.6, 8), '#2e0e3d');
  const C = []; const steps = 70;
  for (let i = 0; i <= steps; i++) {
    const t = i / steps; const k = t ** 1.55;
    C.push([vx + (930 - vx) * t + Math.sin(t * Math.PI) * 44 * (1 - t), hz + (H - hz) * k + 0.5, 8 + 760 * k]);
  }
  const strip = (l, r) => poly([...l, ...[...r].reverse()]);
  a.path(`M0,${hz} L${W},${hz} L${W},${H} L0,${H} Z`, a.lin([[0.522, '#1b0a24'], [1, '#07050c']]));
  a.path(strip(C.map((p) => [p[0] - p[2], p[1]]), C.map((p) => [p[0] + p[2], p[1]])), a.lin([[0.522, '#6a2a4e'], [0.64, '#2a1230'], [1, '#100a16']]));
  a.path(strip(C.map((p) => [p[0] - p[2] * 0.42, p[1]]), C.map((p) => [p[0] + p[2] * 0.42, p[1]])), a.lin([[0.522, '#ffb36b', 0.75], [0.8, '#ff6d3a', 0.06], [1, '#ff6d3a', 0]]));
  const ribbon = (off, wid, from = 0) => strip(
    C.slice(from).map((p) => [p[0] + p[2] * off - Math.max(0.6, p[2] * wid), p[1]]),
    C.slice(from).map((p) => [p[0] + p[2] * off + Math.max(0.6, p[2] * wid), p[1]]));
  const trails = [[ribbon(-0.97, 0.01), '#ffe1b8', 0.95], [ribbon(0.97, 0.01), '#ffe1b8', 0.95], [ribbon(-0.62, 0.013), '#ff2b4e', 1],
    [ribbon(-0.57, 0.007), '#ff8a6e', 1], [ribbon(0.56, 0.014), '#ffffff', 0.95], [ribbon(0.62, 0.007), '#ffd9a0', 0.9],
    [ribbon(-0.28, 0.009, 6), '#ff3b5c', 0.9], [ribbon(0.27, 0.008, 10), '#fff1d0', 0.8]];
  const soft = a.blur(u * 0.013);
  for (const [d, c, op] of trails) a.path(d, c, op * 0.85, soft);
  for (const [d, c, op] of trails) a.path(d, c, op);
  const cx = 1010; const cy = 716; const s = 300; const X = (v) => (cx + v * s).toFixed(1); const Y = (v) => (cy + v * s).toFixed(1);
  a.add(`<ellipse cx="${cx}" cy="${Y(0.42)}" rx="${s * 0.72}" ry="${s * 0.08}" fill="#000" opacity=".75" ${a.blur(s * 0.03)}/>`);
  a.rect(X(-0.54), Y(0.24), s * 0.2, s * 0.18, '#060409', 1, 9); a.rect(X(0.34), Y(0.24), s * 0.2, s * 0.18, '#060409', 1, 9);
  a.path(`M${X(-0.6)},${Y(0.3)} C${X(-0.62)},${Y(0.1)} ${X(-0.6)},${Y(0)} ${X(-0.5)},${Y(-0.05)} L${X(-0.32)},${Y(-0.3)} C${X(-0.14)},${Y(-0.36)} ${X(0.14)},${Y(-0.36)} ${X(0.32)},${Y(-0.3)} L${X(0.5)},${Y(-0.05)} C${X(0.6)},${Y(0)} ${X(0.62)},${Y(0.1)} ${X(0.6)},${Y(0.3)} Z`, a.lin([[(cy - 0.36 * s) / H, '#3a1a42'], [(cy + 0.3 * s) / H, '#0b0710']]));
  a.path(`M${X(-0.42)},${Y(-0.06)} L${X(-0.27)},${Y(-0.26)} C${X(-0.1)},${Y(-0.3)} ${X(0.1)},${Y(-0.3)} ${X(0.27)},${Y(-0.26)} L${X(0.42)},${Y(-0.06)} Z`, a.lin([[(cy - 0.3 * s) / H, '#ff9a5a', 0.9], [(cy - 0.06 * s) / H, '#3a1533', 1]]));
  a.rect(X(-0.52), Y(0.03), s * 1.04, s * 0.05, '#ff1f42', 1, 6);
  a.add(`<rect x="${X(-0.56)}" y="${Y(0.01)}" width="${s * 1.12}" height="${s * 0.09}" fill="#ff2b4e" ${a.blur(s * 0.035)}/>`);
  a.rect(X(-0.5), Y(0.042), s, s * 0.018, '#ffd0c8'); a.rect(X(-0.16), Y(0.16), s * 0.32, s * 0.07, '#17101c', 1, 4);
  return a.finish();
};

wideScenes['open-world'] = () => {
  const a = new Art(W, H, 41);
  a.bg(a.lin([[0, '#09243b'], [0.26, '#1b6a86'], [0.42, '#6fb5a8'], [0.54, '#f5c98a'], [0.66, '#ff9f5c'], [1, '#ff9f5c']]));
  a.glow(1130, 400, 460, '#fff0c0', 0.95); a.circle(1130, 400, 74, '#fff8e0');
  for (const [b, amp, c] of [[500, 120, '#d98c6a'], [560, 140, '#a4716f'], [628, 130, '#5f6a78'], [700, 116, '#2c5365'], [766, 96, '#12394a']]) {
    a.path(a.ridge(b, amp, 0.55, 8), c); a.bg(a.lin([[(b + 30) / H, '#ffd9a0', 0.1], [(b + 120) / H, '#ffd9a0', 0]]));
  }
  a.path(a.ridge(824, 60, 0.5, 8), '#051b26');
  const ridge = a.lastRidge; let trees = '';
  for (let i = 0; i < 170; i++) {
    const x = a.r() * W; const p = ridge[Math.round((x / W) * (ridge.length - 1))]; const ht = 30 + a.r() * 58; const wd = ht * 0.2;
    trees += `M${x.toFixed(1)},${(p[1] - ht).toFixed(1)} L${(x + wd).toFixed(1)},${p[1] + 8} L${(x - wd).toFixed(1)},${p[1] + 8} Z `;
  }
  a.path(trees, '#051b26');
  let birds = '';
  for (const [x, y, s] of [[960, 330, 1.2], [1000, 300, 1], [918, 304, 0.9], [1040, 340, 0.8], [880, 344, 0.7]]) birds += `M${x - 14 * s},${y - 3 * s} Q${x - 6 * s},${y - 8 * s} ${x},${y} Q${x + 6 * s},${y - 8 * s} ${x + 14 * s},${y - 3 * s} `;
  a.line(birds, '#0c2f4c', 3);
  return a.finish({ vignette: 0.22 });
};

wideScenes['space-sim'] = () => {
  const a = new Art(W, H, 5); const cx = 1140; const cy = 420; const R = 262;
  a.bg(a.lin([[0, '#03040d'], [0.6, '#0a0d2c'], [1, '#160b37']]));
  a.glow(380, 200, 620, '#3f2fb5', 0.42); a.glow(1460, 760, 560, '#c2389a', 0.34); a.stars(760, H, '#dfe6ff', 1.8);
  const ring = (arc, col, op) => `<g transform="rotate(-20 ${cx} ${cy})">` + [[R * 1.72, 2], [R * 1.6, 12], [R * 1.46, 20], [R * 1.33, 5]].map(([rx, sw], i) => `<path d="M${cx - rx},${cy} A${rx},${rx * 0.2} 0 0 ${arc} ${cx + rx},${cy}" fill="none" stroke="${col}" stroke-width="${sw}" opacity="${op + i * 0.11}"/>`).join('') + '</g>';
  a.add(ring(1, '#e9c9a1', 0.35));
  const id = a.id(); a.defs.push(`<clipPath id="${id}"><circle cx="${cx}" cy="${cy}" r="${R}"/></clipPath>`);
  const body = a.id();
  a.defs.push(`<linearGradient id="${body}" x1="0" y1="0" x2=".9" y2=".9">${a.stops([[0, '#f6c690'], [0.3, '#d9774f'], [0.62, '#7a2c54'], [1, '#22103a']])}</linearGradient>`);
  a.circle(cx, cy, R, `url(#${body})`);
  let bands = '';
  for (let i = -9; i < 10; i++) bands += `<rect x="${cx - R - 40}" y="${cy + i * 30}" width="${R * 2 + 80}" height="${(5 + a.r() * 13).toFixed(1)}" fill="${i % 2 ? '#ffe6bd' : '#3c1036'}" opacity="${(0.08 + a.r() * 0.14).toFixed(2)}" transform="rotate(-20 ${cx} ${cy})"/>`;
  a.add(`<g clip-path="url(#${id})">${bands}<circle cx="${cx + 124}" cy="${cy + 108}" r="${R * 1.05}" fill="${a.rad(cx + 124, cy + 108, R * 1.05, [[0.25, '#04030c', 0.92], [1, '#04030c', 0]])}"/></g>`);
  a.add(`<circle cx="${cx}" cy="${cy}" r="${R}" fill="none" stroke="#ffd9a8" stroke-width="1.5" opacity=".35"/>` + ring(0, '#f6ddb9', 0.45));
  const sx = 700; const sy = 640;
  a.path(poly([[sx, sy], [sx - 320, sy + 150], [sx - 320, sy + 176]]), a.lin([[0.24, '#7fe0ff', 0], [0.437, '#7fe0ff', 0.9]], 0, 0, 1, 0));
  a.glow(sx - 4, sy + 4, 40, '#9ae8ff', 0.95);
  a.path(poly([[sx - 10, sy - 10], [sx + 88, sy - 58], [sx + 50, sy - 8], [sx + 10, sy + 22]]), '#f4efe6');
  a.path(poly([[sx + 88, sy - 58], [sx + 50, sy - 8], [sx + 10, sy + 22], [sx + 34, sy - 16]]), '#8d93b5');
  return a.finish({ vignette: 0.2 });
};

wideScenes['ocean-explorer'] = () => {
  const a = new Art(W, H, 77);
  a.bg(a.lin([[0, '#c2faee'], [0.12, '#58d8d4'], [0.34, '#118ea6'], [0.66, '#07476f'], [1, '#021426']])); a.glow(980, -60, 900, '#f4fff6', 0.85);
  for (let i = 0; i < 17; i++) {
    const x = 40 + i * 92 + a.r() * 44; const wd = 24 + a.r() * 62; const lean = 120 + a.r() * 120;
    a.path(`M${x},-10 L${x + wd},-10 L${x + wd + lean},800 L${x + lean - wd * 0.8},800 Z`, a.lin([[0, '#eafff7', 0.32], [0.72, '#c8fff0', 0.02], [0.9, '#c8fff0', 0]]));
  }
  let fish = '';
  for (let i = 0; i < 90; i++) { const t = a.r(); const x = 700 + t * 420 + a.r() * 90; const y = 250 + Math.sin(t * 6) * 46 + a.r() * 70; const s = 6 + a.r() * 6; fish += `M${x.toFixed(1)},${y.toFixed(1)} q${s},${-s * 0.55} ${s * 2.2},0 q${-s * 1.2},${s * 0.55} ${-s * 2.2},0 Z M${x.toFixed(1)},${y.toFixed(1)} l${-s * 0.8},${-s * 0.42} l0,${s * 0.84} Z `; }
  a.path(fish, '#032f4a', 0.8);
  a.add('<g transform="translate(1130 500) scale(1.55)">');
  a.path('M-60,4 L-420,-70 L-420,190 Z', a.lin([[-0.2625, '#fff2b5', 0], [-0.0375, '#fff2b5', 0.7]], 0, 0, 1, 0));
  a.add('<ellipse rx="66" ry="34" fill="#f2a93b"/><path d="M-66,0 A66,34 0 0 0 66,0 Z" fill="#b76a14"/>');
  a.rect(-20, -50, 40, 22, '#e8962a', 1, 7); a.rect(62, -18, 24, 36, '#b76a14', 1, 6);
  a.circle(-38, -4, 13, '#063049'); a.circle(-38, -4, 8.5, '#bff5ea'); a.circle(-2, -4, 9, '#063049'); a.circle(-2, -4, 5.5, '#bff5ea'); a.circle(-66, 2, 6, '#fff2b5');
  for (let i = 0; i < 14; i++) a.add(`<circle cx="${(88 + a.r() * 40).toFixed(1)}" cy="${(-30 - i * 17 - a.r() * 8).toFixed(1)}" r="${(2 + a.r() * 5).toFixed(1)}" fill="none" stroke="#d6fff4" stroke-width="1.3" opacity="${(0.75 - i * 0.03).toFixed(2)}"/>`);
  a.add('</g>');
  a.path(a.ridge(740, 110, 0.6, 8), '#053a58'); a.path(a.ridge(800, 100, 0.62, 8), '#03233c');
  for (let i = 0; i < 26; i++) {
    const x = 20 + a.r() * 1560; const ht = 90 + a.r() * 190; const wob = 16 + a.r() * 24; const ph = a.r() * 6; let d = `M${x.toFixed(1)},900`;
    for (let k = 1; k <= 8; k++) d += ` L${(x + Math.sin(ph + k * 0.9) * wob * (k / 8)).toFixed(1)},${(900 - (ht * k) / 8).toFixed(1)}`;
    a.line(d, '#021a2d', 6 + a.r() * 6, 1);
  }
  a.path(a.ridge(862, 40, 0.6, 8), '#01101f');
  return a.finish({ vignette: 0.25 });
};
