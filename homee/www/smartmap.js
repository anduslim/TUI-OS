/* Homee "Smart map" style: what the map shows changes with zoom.
   Island/region: price hexagons (~700 m). Town: icons by home type. Street: price tags with collision folding.
   Patches the canvas DotLayer prototype from app.js (classic-script globals), so it must load before data finishes. */
'use strict';
(function () {
const {fmt, KIND, $} = HM;
const P = DotLayer.prototype, base = {redraw: P._redraw, pick: P.pick, tip: P._tip, click: P._click};
const css = v => getComputedStyle(document.documentElement).getPropertyValue(v).trim();
const dark = () => document.documentElement.dataset.theme === 'dark';
const Z_HEX = 13.5, Z_TAG = 15.5;
let mode = new URLSearchParams(location.search).get('style') || localStorage.getItem('homee-mapstyle') || 'dots';
HM.smart = {on: () => mode === 'smart', set(m) { mode = m; localStorage.setItem('homee-mapstyle', m); paintToggle(); hexKey = ''; lastZ = ''; if (m !== 'smart' && $('#legend').dataset.smart) { delete $('#legend').dataset.smart; HM.recolor(); } HM.layer && HM.layer._redraw(); }};

/* ---------- hex grid in metres around Singapore */
const LAT0 = 1.35, LNG0 = 103.82, KX = 111320 * Math.cos(LAT0 * Math.PI / 180), KY = 110574, S = 400, R3 = Math.sqrt(3);
const toXY = (lat, lng) => [(lng - LNG0) * KX, (lat - LAT0) * KY];
const toLL = (x, y) => [y / KY + LAT0, x / KX + LNG0];
function axial(x, y) {
  let q = (R3 / 3 * x - y / 3) / S, r = (2 / 3 * y) / S, s = -q - r;
  let rq = Math.round(q), rr = Math.round(r), rs = Math.round(s);
  const dq = Math.abs(rq - q), dr = Math.abs(rr - r), ds = Math.abs(rs - s);
  if (dq > dr && dq > ds) rq = -rr - rs; else if (dr > ds) rr = -rq - rs;
  return [rq, rr];
}
const centre = (q, r) => [S * R3 * (q + r / 2), S * 1.5 * r];
let hexes = [], hexByKey = new Map(), hexKey = '', hexQ = [];
const metric = () => HM.METRIC[HM.colorBy] || HM.METRIC.psf;
function buildHexes(layer) {
  const m = metric(), key = HM.colorBy + '|' + HM.filtered.length + '|' + (HM.filtered[0]?.i ?? '') + '|' + dark();
  if (key === hexKey) return; hexKey = key;
  const map = new Map();
  for (const h of HM.homes) {
    if (!layer.target[h.i] || !h.lat) continue;
    const [q, r] = axial(...toXY(h.lat, h.lng)), k = q + ',' + r;
    let c = map.get(k); if (!c) map.set(k, c = {q, r, homes: [], vals: []});
    c.homes.push(h); const v = m.get(h); if (v != null && isFinite(v)) c.vals.push(v);
  }
  hexes = [...map.values()]; hexByKey = map;
  for (const c of hexes) { const s = c.vals.sort((a, b) => a - b); c.med = s.length ? s[s.length >> 1] : null; }
  const meds = hexes.map(c => c.med).filter(v => v != null).sort((a, b) => a - b);
  hexQ = [1, 2, 3, 4].map(k => meds[Math.floor(k / 5 * (meds.length - 1))]);
  const seq = ['--s1', '--s2', '--s3', '--s4', '--s5'].map(css), pal = m.invert ? seq.reverse() : seq;
  for (const c of hexes) { if (c.med == null) { c.col = css('--line'); continue; } let b = 0; while (b < 4 && c.med > hexQ[b]) b++; c.col = pal[b]; c.bin = b; }
}

/* ---------- glyphs for the town zoom */
function glyph(ctx, kind, x, y, s, fill, ring) {
  ctx.lineWidth = 1.6; ctx.strokeStyle = ring; ctx.fillStyle = fill;
  ctx.beginPath();
  if (kind === 'hdb') { ctx.roundRect(x - s * .75, y - s * .9, s * 1.5, s * 1.8, 2); }
  else if (kind === 'landed') { ctx.moveTo(x, y - s); ctx.lineTo(x + s, y - s * .1); ctx.lineTo(x + s * .75, y - s * .1); ctx.lineTo(x + s * .75, y + s * .8); ctx.lineTo(x - s * .75, y + s * .8); ctx.lineTo(x - s * .75, y - s * .1); ctx.lineTo(x - s, y - s * .1); ctx.closePath(); }
  else { ctx.roundRect(x - s * .5, y - s * 1.25, s, s * 2.25, 2); }
  ctx.fill(); ctx.stroke();
  // windows / door detail
  ctx.fillStyle = 'rgba(255,255,255,.75)';
  if (kind === 'hdb') { for (let r = 0; r < 3; r++) for (let c = 0; c < 2; c++) ctx.fillRect(x - s * .45 + c * s * .55, y - s * .62 + r * s * .5, s * .32, s * .22); }
  else if (kind === 'landed') ctx.fillRect(x - s * .18, y + s * .2, s * .36, s * .6);
  else for (let r = 0; r < 4; r++) ctx.fillRect(x - s * .24, y - s * 1.0 + r * s * .48, s * .48, s * .2);
}

/* ---------- price tag text */
function tagText(h) {
  const m = HM.METRIC[HM.colorBy];
  if (m && HM.colorBy !== 'price') { const v = m.get(h); return v == null ? null : (HM.colorBy === 'psf' ? fmt.psf(v) + ' psf' : m.f(v)); }
  return h.price_med ? fmt.money(h.price_med) : (h.psf_med ? fmt.psf(h.psf_med) + ' psf' : null);
}

P._redraw = function () {
  if (mode !== 'smart' || !this._c) return base.redraw.call(this);
  const m = this._map, ctx = this._c.getContext('2d'), d = this._d, sz = m.getSize(), z = m.getZoom(), H = HM.homes, b = m.getBounds().pad(.08);
  ctx.setTransform(d, 0, 0, d, 0, 0); ctx.clearRect(0, 0, sz.x, sz.y);
  const ring = dark() ? 'rgba(0,0,0,.6)' : 'rgba(255,255,255,.95)';
  this._pts = []; this._tags = []; this._smartZ = z < Z_HEX ? 'hex' : z < Z_TAG ? 'icon' : 'tag';
  if (this._smartZ === 'hex') {
    buildHexes(this);
    const corner = [0, 1, 2, 3, 4, 5].map(k => { const a = Math.PI / 180 * (60 * k - 30); return [S * Math.cos(a), S * Math.sin(a)]; });
    const fade = Math.min(1, (Z_HEX - z) / .4);
    ctx.font = '600 11px -apple-system,BlinkMacSystemFont,Inter,system-ui,sans-serif'; ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
    for (const c of hexes) {
      const [cx, cy] = centre(c.q, c.r), ll = toLL(cx, cy); if (!b.contains(ll)) continue;
      ctx.beginPath();
      corner.forEach(([dx, dy], k) => { const p = m.latLngToContainerPoint(toLL(cx + dx * .94, cy + dy * .94)); k ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y); });
      ctx.closePath(); ctx.globalAlpha = .82 * fade; ctx.fillStyle = c.col; ctx.fill();
      if (this.hovHex === c) { ctx.globalAlpha = 1; ctx.lineWidth = 2.5; ctx.strokeStyle = css('--ink'); ctx.stroke(); }
      const p = m.latLngToContainerPoint(ll), w = m.latLngToContainerPoint(toLL(cx + S, cy)).x - p.x;
      if (w > 30 && c.med != null) { ctx.globalAlpha = fade; ctx.fillStyle = c.bin >= 3 ? '#fff' : '#0b2340'; const mm = metric(); ctx.fillText(HM.colorBy === 'type' || HM.colorBy === 'psf' ? '$' + Math.round(c.med).toLocaleString() : mm.f(c.med), p.x, p.y - (w > 44 ? 6 : 0)); if (w > 44) { ctx.font = '500 10px -apple-system,Inter,system-ui,sans-serif'; ctx.globalAlpha = fade * .8; ctx.fillText(c.homes.length + (c.homes.length > 1 ? ' homes' : ' home'), p.x, p.y + 7); ctx.font = '600 11px -apple-system,BlinkMacSystemFont,Inter,system-ui,sans-serif'; } }
    }
    ctx.globalAlpha = 1;
  } else if (this._smartZ === 'icon') {
    const s = z < 14.5 ? 5.5 : 7;
    const order = HM.sortOrder || H.map(h => h.i);
    for (const i of order) {
      if (this.vis[i] < .5) continue; const h = H[i]; if (!h.lat || !b.contains([h.lat, h.lng])) continue;
      const p = m.latLngToContainerPoint([h.lat, h.lng]);
      glyph(ctx, h.kind === 'hdb' ? 'hdb' : h.kind === 'landed' ? 'landed' : 'tower', p.x, p.y, this.hov === i ? s * 1.35 : s, this.cols[i] || '#888', ring);
      this._pts.push([p.x, p.y, i]);
    }
  } else {
    // price tags: place best first, fold overlaps into small dots
    const vis = [];
    for (const h of H) { if (this.vis[h.i] < .5 || !h.lat || !b.contains([h.lat, h.lng])) continue; vis.push(h); }
    const rank = h => (h === HM.sel ? 1e9 : 0) + (HM.match && HM.match.has(h.i) ? 1e6 : 0) + (h.tx24 || 0) * 10 + (h.score || 0);
    vis.sort((a, b2) => rank(b2) - rank(a));
    ctx.font = '650 12px -apple-system,BlinkMacSystemFont,"SF Pro Text",Inter,system-ui,sans-serif'; ctx.textBaseline = 'middle'; ctx.textAlign = 'left';
    const boxes = [], folded = [];
    for (const h of vis) {
      const t = tagText(h), p = m.latLngToContainerPoint([h.lat, h.lng]);
      if (!t) { folded.push([p, h]); continue; }
      const w = ctx.measureText(t).width + 26, hh = 24, x = p.x - w / 2, y = p.y - hh - 6;
      if (boxes.some(q => x < q[2] + 3 && x + w + 3 > q[0] && y < q[3] + 3 && y + hh + 3 > q[1])) { folded.push([p, h]); continue; }
      boxes.push([x, y, x + w, y + hh]); this._tags.push({x, y, w, h: hh, i: h.i, t, p});
    }
    for (const [p, h] of folded) { ctx.beginPath(); ctx.arc(p.x, p.y, 3.2, 0, 6.283); ctx.fillStyle = this.cols[h.i] || '#888'; ctx.globalAlpha = .7; ctx.fill(); ctx.globalAlpha = 1; this._pts.push([p.x, p.y, h.i]); }
    const bg = dark() ? '#1d1d1f' : '#fff', ink = dark() ? '#f5f5f7' : '#1d1d1f';
    for (const g of this._tags.slice().reverse()) {
      const sel = HM.sel && HM.sel.i === g.i, hov = this.hov === g.i, h = H[g.i];
      ctx.save(); ctx.shadowColor = 'rgba(0,0,0,.22)'; ctx.shadowBlur = hov || sel ? 12 : 6; ctx.shadowOffsetY = 2;
      ctx.beginPath(); ctx.roundRect(g.x, g.y, g.w, g.h, 12); ctx.fillStyle = sel ? ink : bg; ctx.fill(); ctx.restore();
      ctx.beginPath(); ctx.moveTo(g.p.x - 5, g.y + g.h - .5); ctx.lineTo(g.p.x, g.y + g.h + 5); ctx.lineTo(g.p.x + 5, g.y + g.h - .5); ctx.fillStyle = sel ? ink : bg; ctx.fill();
      ctx.beginPath(); ctx.arc(g.x + 11, g.y + g.h / 2, 4, 0, 6.283); ctx.fillStyle = HM.kindColor(h.kind); ctx.fill();
      ctx.fillStyle = sel ? bg : ink; ctx.fillText(g.t, g.x + 19, g.y + g.h / 2 + .5);
      if (hov && !sel) { ctx.beginPath(); ctx.roundRect(g.x, g.y, g.w, g.h, 12); ctx.lineWidth = 1.5; ctx.strokeStyle = css('--blue'); ctx.stroke(); }
    }
  }
  if (HM.sel && this._smartZ !== 'tag' && HM.sel.lat) { const p = m.latLngToContainerPoint([HM.sel.lat, HM.sel.lng]), k = (performance.now() % 1600) / 1600;
    ctx.beginPath(); ctx.arc(p.x, p.y, 10 + k * 22, 0, 6.283); ctx.strokeStyle = css('--blue'); ctx.globalAlpha = 1 - k; ctx.lineWidth = 2.5; ctx.stroke(); ctx.globalAlpha = 1; }
  zoomHint(z);
};
P.pick = function (pt) {
  if (mode !== 'smart') return base.pick.call(this, pt);
  if (this._smartZ === 'hex') return null;
  for (const g of this._tags || []) if (pt.x >= g.x && pt.x <= g.x + g.w && pt.y >= g.y && pt.y <= g.y + g.h + 5) return g.i;
  let best = null, bd = 144;
  for (const [x, y, i] of this._pts || []) { const dd = (x - pt.x) ** 2 + (y - pt.y) ** 2; if (dd < bd) { bd = dd; best = i; } }
  return best;
};
function hexAt(layer, pt) { const ll = layer._map.containerPointToLatLng(pt), [q, r] = axial(...toXY(ll.lat, ll.lng)); return hexByKey.get(q + ',' + r) || null; }
P._tip = function (i, p) {
  if (mode !== 'smart' || this._smartZ !== 'hex') return base.tip.call(this, i, p);
  const t = $('#tip'); if (!p) { t.hidden = true; if (this.hovHex) { this.hovHex = null; this._redraw(); } return; }
  const c = hexAt(this, p); if (c !== this.hovHex) { this.hovHex = c; this._redraw(); }
  if (!c) { t.hidden = true; this._map.getContainer().style.cursor = ''; return; }
  const by = {}; c.homes.forEach(h => by[KIND[h.kind].label] = (by[KIND[h.kind].label] || 0) + 1);
  const pa = c.homes[0].pa ? HM.title(c.homes[0].pa) : '', mm = metric();
  t.hidden = false; t.style.left = p.x + 'px'; t.style.top = p.y + 'px'; this._map.getContainer().style.cursor = 'zoom-in';
  t.innerHTML = `<b>${fmt.esc(pa)}${pa ? ' · ' : ''}${c.homes.length} homes</b><small>${Object.entries(by).map(([k, n]) => n + ' ' + k).join(' · ')}${c.med != null ? '<br>Typical ' + (HM.METRIC[HM.colorBy] ? mm.label.toLowerCase() : 'price per sq ft') + ': ' + (HM.colorBy === 'type' || HM.colorBy === 'psf' ? fmt.psf(c.med) : mm.f(c.med)) : ''}</small>`;
};
P._click = function (e) {
  if (mode === 'smart' && this._smartZ === 'hex') { const c = hexAt(this, e.containerPoint); if (c) { const [cx, cy] = centre(c.q, c.r); this._map.flyTo(toLL(cx, cy), Z_HEX + .75, {duration: .8}); } return; }
  return base.click.call(this, e);
};

/* ---------- UI: style switch + zoom hint in the legend area */
const box = document.createElement('div'); box.className = 'stylebox';
box.innerHTML = `<div class="seg2" role="group" aria-label="Map style"><button data-m="dots">Dots</button><button data-m="smart">Smart map</button></div><div class="zhint" id="zhint" hidden></div>`;
$('.mapwrap').appendChild(box);
box.onclick = e => { const b2 = e.target.closest('button[data-m]'); if (b2) HM.smart.set(b2.dataset.m); };
function paintToggle() { box.querySelectorAll('button').forEach(x => x.classList.toggle('on', x.dataset.m === mode)); $('#zhint').hidden = mode !== 'smart'; document.documentElement.classList.toggle('smartmap', mode === 'smart'); }
let lastZ = '';
function zoomHint(z) {
  const st = z < Z_HEX ? 0 : z < Z_TAG ? 1 : 2;
  if (st === 0 && !HM.METRIC[HM.colorBy] && hexQ.length) {
    const seq = ['--s1', '--s2', '--s3', '--s4', '--s5'].map(css), lg = $('#legend');
    const html = `<h5>Typical price per sq ft, by area</h5><div class="bins">${seq.map(c => `<span style="background:${c}"></span>`).join('')}</div><div class="bl"><span>under ${fmt.psf(hexQ[0])}</span><span>${fmt.psf(hexQ[1])}–${fmt.psf(hexQ[2])}</span><span>over ${fmt.psf(hexQ[3])}</span></div>`;
    if (lg.dataset.smart !== html) { lg.innerHTML = html; lg.dataset.smart = html; }
  } else if ($('#legend').dataset.smart) { delete $('#legend').dataset.smart; setTimeout(HM.recolor, 0); }
  if (st === lastZ) return; lastZ = st;
  const L3 = ['Areas', 'Home types', 'Prices'];
  $('#zhint').innerHTML = L3.map((l, k) => `<span class="${k === st ? 'on' : ''}">${l}</span>`).join('<i></i>') + `<small>${['Zoom in to see home types', 'Zoom in to see prices', 'Tap a tag for details'][st]}</small>`;
}
paintToggle();
document.addEventListener('homee:filter', () => { hexKey = ''; });
})();
