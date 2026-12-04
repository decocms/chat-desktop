// The pixel compare of bench/parity.ts, run in a browser page (`page.evaluate(compareInPage, args)`): it decodes and
// scales the PNGs with a canvas, so the bench needs no image library. Self-contained: no closure over this module.

export type Box = { x: number; y: number; w: number; h: number };
export type Side = { png: string; ppp: number; region: Box; masks: Box[] };
export type CompareOpt = { scale: number; threshold: number; shift: number; blur: number; ink: boolean };
export type Compared = { webSize: [number, number]; deskSize: [number, number] | null; mismatch: number; aa: number; files: Record<string, string> };

/** Crops both pictures to their region at `opt.scale` px per point, paints each side's masks out on both, and counts
 *  the pixels that differ (pixelmatch: YIQ distance over `opt.threshold`, not anti-aliasing, no match within
 *  `opt.shift` px either way). */
export async function compareInPage({ web, desk, opt }: { web: Side; desk: Side | null; opt: CompareOpt }): Promise<Compared> {
  const load = (b64: string) => new Promise<HTMLImageElement>((ok, no) => { const i = new Image(); i.onload = () => ok(i); i.onerror = no; i.src = `data:image/png;base64,${b64}`; });
  const toB64 = async (c: OffscreenCanvas) => {
    const bytes = new Uint8Array(await (await c.convertToBlob({ type: "image/png" })).arrayBuffer());
    let bin = ""; for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(bin);
  };
  const S = opt.scale;
  // the region at S px per point, cut from the full picture
  const crop = async (s: { png: string; ppp: number; region: { x: number; y: number; w: number; h: number } }) => {
    const img = await load(s.png), r = s.region;
    const c = new OffscreenCanvas(Math.max(1, Math.round(r.w * S)), Math.max(1, Math.round(r.h * S))), g = c.getContext("2d")!;
    g.imageSmoothingQuality = "high";
    g.drawImage(img, r.x * s.ppp, r.y * s.ppp, r.w * s.ppp, r.h * s.ppp, 0, 0, c.width, c.height);
    if (!opt.ink) return { c, ox: 0, oy: 0, size: [r.w, r.h] as [number, number] };
    // ink: trimmed to the pixels that differ from the background (its top-left pixel) by YIQ 0.25: a glyph's faint
    // anti-aliased edge is not ink (a text on a half pixel smears a row more at 1×); the size is the ink's, in points
    const px = g.getImageData(0, 0, c.width, c.height).data, k0 = 0;
    const far = (k: number) => {
      const dr = px[k] - px[k0], dg = px[k + 1] - px[k0 + 1], db = px[k + 2] - px[k0 + 2];
      const y = dr * 0.29889531 + dg * 0.58662247 + db * 0.11448223, i = dr * 0.59597799 - dg * 0.2741761 - db * 0.32180189, q = dr * 0.21147017 - dg * 0.52261711 + db * 0.31114992;
      return 0.5053 * y * y + 0.299 * i * i + 0.1957 * q * q > 35215 * 0.25 * 0.25;
    };
    let x0 = c.width, y0 = c.height, x1 = -1, y1 = -1;
    for (let y = 0; y < c.height; y++)
      for (let x = 0; x < c.width; x++)
        if (far((y * c.width + x) * 4)) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
    if (x1 < 0) return { c, ox: 0, oy: 0, size: [0, 0] as [number, number] };
    const t = new OffscreenCanvas(x1 - x0 + 1, y1 - y0 + 1);
    t.getContext("2d")!.drawImage(c, -x0, -y0);
    return { c: t, ox: x0 / S, oy: y0 / S, size: [t.width / S, t.height / S] as [number, number] };
  };
  const ca = await crop(web), cb = desk ? await crop(desk) : null;
  const a = ca.c, b = cb?.c ?? null;
  const w = Math.max(a.width, b?.width ?? 0), h = Math.max(a.height, b?.height ?? 0);
  // both on one w×h canvas from the top-left, the smaller one carried on with its own background (its top-left
  // pixel): what only the larger side has counts where it has ink; the size check says by how much they differ. A
  // missing side is all magenta (all different).
  const pad = (src: OffscreenCanvas | null) => {
    const c = new OffscreenCanvas(w, h), g = c.getContext("2d")!;
    const [r, gg, b] = src ? src.getContext("2d")!.getImageData(0, 0, 1, 1).data : [255, 0, 255];
    g.fillStyle = `rgb(${r},${gg},${b})`; g.fillRect(0, 0, w, h);
    if (src) g.drawImage(src, 0, 0);
    return c;
  };
  const A = pad(a), B = pad(b);
  // masks: each side's boxes, relative to its region, painted out on both pictures with the same grey
  const mask = new Uint8Array(w * h);
  const boxes = [
    ...web.masks.map((m) => ({ x: m.x - web.region.x - ca.ox, y: m.y - web.region.y - ca.oy, w: m.w, h: m.h })),
    ...(desk && cb ? desk.masks.map((m) => ({ x: m.x - desk.region.x - cb.ox, y: m.y - desk.region.y - cb.oy, w: m.w, h: m.h })) : []),
  ];
  for (const m of boxes) {
    const x0 = Math.max(0, Math.floor(m.x * S)), y0 = Math.max(0, Math.floor(m.y * S));
    const x1 = Math.min(w, Math.ceil((m.x + m.w) * S)), y1 = Math.min(h, Math.ceil((m.y + m.h) * S));
    for (const C of [A, B]) { const g = C.getContext("2d")!; g.fillStyle = "#7f7f7f"; g.fillRect(x0, y0, x1 - x0, y1 - y0); }
    for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) mask[y * w + x] = 1;
  }
  // a light blur on both (opt.blur px) before the compare: glyph rasterisation (hinting, subpixel advances) is not
  // what the check is about; a moved edge, a wrong colour or a missing element still is
  const soft = (C: OffscreenCanvas) => {
    if (!opt.blur) return C.getContext("2d")!.getImageData(0, 0, w, h).data;
    const c = new OffscreenCanvas(w, h), g = c.getContext("2d")!;
    g.filter = `blur(${opt.blur}px)`;
    g.drawImage(C, 0, 0);
    return g.getImageData(0, 0, w, h).data;
  };
  const p1 = soft(A), p2 = soft(B);
  // ink: a pixel that differs from its picture's background (its top-left pixel), before the blur
  const raw1 = A.getContext("2d")!.getImageData(0, 0, w, h).data, raw2 = B.getContext("2d")!.getImageData(0, 0, w, h).data;
  // ---- pixelmatch (mapbox/pixelmatch, ISC): YIQ distance and its anti-aliasing test ----
  const blend = (c: number, a: number) => 255 + (c - 255) * a;
  const rgb2y = (r: number, g: number, b: number) => r * 0.29889531 + g * 0.58662247 + b * 0.11448223;
  const rgb2i = (r: number, g: number, b: number) => r * 0.59597799 - g * 0.2741761 - b * 0.32180189;
  const rgb2q = (r: number, g: number, b: number) => r * 0.21147017 - g * 0.52261711 + b * 0.31114992;
  const delta = (i1: Uint8ClampedArray, i2: Uint8ClampedArray, k: number, m: number, yOnly = false) => {
    let r1 = i1[k], g1 = i1[k + 1], b1 = i1[k + 2], a1 = i1[k + 3];
    let r2 = i2[m], g2 = i2[m + 1], b2 = i2[m + 2], a2 = i2[m + 3];
    if (a1 === a2 && r1 === r2 && g1 === g2 && b1 === b2) return 0;
    if (a1 < 255) { a1 /= 255; r1 = blend(r1, a1); g1 = blend(g1, a1); b1 = blend(b1, a1); }
    if (a2 < 255) { a2 /= 255; r2 = blend(r2, a2); g2 = blend(g2, a2); b2 = blend(b2, a2); }
    const y1 = rgb2y(r1, g1, b1), y2 = rgb2y(r2, g2, b2), y = y1 - y2;
    if (yOnly) return y;
    const i = rgb2i(r1, g1, b1) - rgb2i(r2, g2, b2), q = rgb2q(r1, g1, b1) - rgb2q(r2, g2, b2);
    const d = 0.5053 * y * y + 0.299 * i * i + 0.1957 * q * q;
    return y1 > y2 ? -d : d;
  };
  const siblings = (img: Uint8ClampedArray, x1: number, y1: number) => {
    const x0 = Math.max(x1 - 1, 0), y0 = Math.max(y1 - 1, 0), x2 = Math.min(x1 + 1, w - 1), y2 = Math.min(y1 + 1, h - 1);
    const pos = (y1 * w + x1) * 4;
    let zeroes = x1 === x0 || x1 === x2 || y1 === y0 || y1 === y2 ? 1 : 0;
    for (let x = x0; x <= x2; x++)
      for (let y = y0; y <= y2; y++) {
        if (x === x1 && y === y1) continue;
        const p = (y * w + x) * 4;
        if (img[pos] === img[p] && img[pos + 1] === img[p + 1] && img[pos + 2] === img[p + 2] && img[pos + 3] === img[p + 3]) zeroes++;
        if (zeroes > 2) return true;
      }
    return false;
  };
  const antialiased = (img: Uint8ClampedArray, x1: number, y1: number, img2: Uint8ClampedArray) => {
    const x0 = Math.max(x1 - 1, 0), y0 = Math.max(y1 - 1, 0), x2 = Math.min(x1 + 1, w - 1), y2 = Math.min(y1 + 1, h - 1);
    const pos = (y1 * w + x1) * 4;
    let zeroes = x1 === x0 || x1 === x2 || y1 === y0 || y1 === y2 ? 1 : 0;
    let min = 0, max = 0, minX = 0, minY = 0, maxX = 0, maxY = 0;
    for (let x = x0; x <= x2; x++)
      for (let y = y0; y <= y2; y++) {
        if (x === x1 && y === y1) continue;
        const d = delta(img, img, pos, (y * w + x) * 4, true);
        if (d === 0) { zeroes++; if (zeroes > 2) return false; }
        else if (d < min) { min = d; minX = x; minY = y; }
        else if (d > max) { max = d; maxX = x; maxY = y; }
      }
    if (min === 0 || max === 0) return false;
    return (siblings(img, minX, minY) && siblings(img2, minX, minY)) || (siblings(img, maxX, maxY) && siblings(img2, maxX, maxY));
  };
  const MAX = 35215 * opt.threshold * opt.threshold;
  // a pixel of `i1` has a match in `i2` within `shift` px
  const near = (i1: Uint8ClampedArray, i2: Uint8ClampedArray, x: number, y: number) => {
    const k = (y * w + x) * 4;
    for (let dy = -opt.shift; dy <= opt.shift; dy++)
      for (let dx = -opt.shift; dx <= opt.shift; dx++) {
        const xx = x + dx, yy = y + dy;
        if (xx < 0 || yy < 0 || xx >= w || yy >= h) continue;
        if (Math.abs(delta(i1, i2, k, (yy * w + xx) * 4)) <= MAX) return true;
      }
    return false;
  };
  // diff picture: the web faded to 10 % over white, differing pixels red, anti-aliasing and near misses yellow
  const D = new OffscreenCanvas(w, h), dg = D.getContext("2d")!, out = dg.createImageData(w, h), o = out.data;
  let bad = 0, aa = 0, counted = 0;
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const k = (y * w + x) * 4;
      const gray = blend(rgb2y(p1[k], p1[k + 1], p1[k + 2]), 0.1 * p1[k + 3] / 255);
      o[k] = o[k + 1] = o[k + 2] = gray; o[k + 3] = 255;
      if (mask[y * w + x]) { o[k] = o[k + 1] = o[k + 2] = 200; continue; }
      // what is counted: the pixels with ink on either side, and any other pixel that differs (a wrong fill). Flat
      // background that matches is left out, so a small icon moved in a big empty box is not diluted by it.
      const same = Math.abs(delta(p1, p2, k, k)) <= MAX;
      const ink = Math.abs(delta(raw1, raw1, k, 0)) > MAX || Math.abs(delta(raw2, raw2, k, 0)) > MAX;
      if (same && !ink) continue;
      counted++;
      if (same) continue;
      if (antialiased(p1, x, y, p2) || antialiased(p2, x, y, p1) || (near(p1, p2, x, y) && near(p2, p1, x, y))) {
        aa++; o[k] = 255; o[k + 1] = 210; o[k + 2] = 0;
        continue;
      }
      bad++; o[k] = 230; o[k + 1] = 0; o[k + 2] = 0;
    }
  dg.putImageData(out, 0, 0);
  // side by side: web | desktop | diff, 8 px apart
  const side = new OffscreenCanvas(w * 3 + 16, h), sg = side.getContext("2d")!;
  sg.fillStyle = "#888"; sg.fillRect(0, 0, side.width, h);
  sg.drawImage(A, 0, 0); sg.drawImage(B, w + 8, 0); sg.drawImage(D, 2 * w + 16, 0);
  return {
    webSize: ca.size,
    deskSize: cb ? cb.size : null,
    mismatch: counted ? Math.round((10000 * bad) / counted) / 100 : 0,
    aa: counted ? Math.round((10000 * aa) / counted) / 100 : 0,
    files: { "web.png": await toB64(A), "desk.png": await toB64(B), "diff.png": await toB64(D), "side.png": await toB64(side) },
  };
}
