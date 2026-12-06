/* Homee detail panel: everything we know about one home. */
'use strict';
(function () {
const {fmt, KIND, $} = HM;
const css = v => getComputedStyle(document.documentElement).getPropertyValue(v).trim();
const med = a => { if (!a.length) return null; const s = a.slice().sort((x, y) => x - y), m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };
const ymIdx = ym => Math.floor(ym / 100) * 12 + (ym % 100) - 1;
const AMEN = [['hawker', 'Hawker centre', 'hawker_1k'], ['market', 'Wet market'], ['super', 'Supermarket', 'super_1k'], ['mall', 'Mall', 'mall_1k'], ['park', 'Park'], ['play', 'Playground']];

HM.showDetail = function (h, quiet) {
  const d = $('#detail'), S = (HM.byHome && HM.byHome[h.i]) || {}, hdb = h.kind === 'hdb', k = KIND[h.kind] || KIND.condo;
  const sales = hdb ? (S.sh || []) : (S.sp || []);
  const psfOf = s => hdb ? s.price / (s.sqm * 10.7639) : s.price / s.sqft;
  const lease = h.left === 999 ? 'Freehold or 999-year' : h.left != null ? `${h.left} years left` : '–';
  const parts = String(h.score_parts || '').split(';').map(x => x.split(':')).filter(x => x.length === 2);
  const PN = {g: 'Price growth', m: 'MRT access', p: 'Profitable resales', y: 'Rental yield', s: 'Popular school', a: 'Amenities'};
  const near = nearest(h, 5);
  const schoolTags = h.schools.map(s => `<span class="tag ${HM.popular.has(HM.normSch(s)) ? 'hot' : ''}">${fmt.esc(s)}${HM.popular.has(HM.normSch(s)) ? ' · popular' : ''}</span>`).join('') || '<span class="empty">None within 1 km</span>';

  $('#dbody').innerHTML = `
  <div><span class="kind"><i style="background:${HM.kindColor(h.kind)}"></i>${k.long}${h.seg ? ' · ' + h.seg : ''}</span>
    <div class="dname">${fmt.esc(h.name)}</div>
    <div class="daddr">${fmt.esc([h.street, h.postal ? 'S' + h.postal : '', h.district ? 'D' + String(h.district).padStart(2, '0') : '', HM.title(h.pa || '')].filter(Boolean).join(' · '))}</div>
    <div class="dact"><button class="btn sm" data-a="mei">Ask Mei about this</button><button class="btn sm ghost" data-a="cmp">${HM.cmp.includes(h) ? 'Remove from compare' : 'Add to compare'}</button><button class="btn sm ghost" data-a="near">Show similar nearby</button><button class="btn sm ghost watch ${HM.personal?.watching(h) ? 'on' : ''}" data-a="watch"><svg viewBox="0 0 24 24"><path d="M6 9a6 6 0 1 1 12 0c0 6 2.5 7.5 2.5 7.5h-17S6 15 6 9zM10 20a2 2 0 0 0 4 0"/></svg><span>${HM.personal?.watching(h) ? 'Watching' : 'Watch price'}</span>${HM.personal?.on() ? '' : '<em class="pro">Personal</em>'}</button></div>
  </div>
  <div class="kpis">
    <div class="kpi"><b data-count="${h.psf_med || ''}" data-f="psf">${fmt.psf(h.psf_med)}</b><span>Price per sq ft, last 2 years</span></div>
    <div class="kpi"><b data-count="${h.price_med || ''}" data-f="money">${fmt.money(h.price_med)}</b><span>Typical price${h.sqft_med ? ' · ' + fmt.n(h.sqft_med) + ' sq ft' : ''}</span></div>
    <div class="kpi"><b>${fmt.pct(h.yield_pct)}</b><span>Gross rental yield${h.rent_med ? ' · ' + fmt.money(h.rent_med) + '/mo' : ''}</span></div>
    <div class="kpi"><b>${h.score != null ? h.score.toFixed(1) + '<small style="font-size:14px;color:var(--mute)"> / 5</small>' : fmt.n(h.tx24)}</b><span>${h.score != null ? 'Homee score' : 'Sales in the last 2 years'}</span></div>
  </div>
  <div class="card"><h3>${hdb ? 'Resale prices' : 'Price per sq ft'}<small>last 3 years · ${fmt.n(sales.length)} sales</small></h3>
    <div class="chart" id="dchart">${HM.byHome ? (sales.length ? '' : '<p class="empty">No sales in the last 3 years.</p>') : '<p class="empty">Loading sales…</p>'}</div><div class="keyline" id="dkey"></div></div>
  ${sales.length ? `<div class="card estcard ${HM.personal?.on() ? '' : 'locked'}"><h3>What's a unit here worth?<small>from recent sales</small></h3><div class="est" id="est"></div><div class="estout" id="estout"></div><div class="deal"><label for="askp">Is it a good deal? <span class="pro">Personal</span></label><div class="money"><input id="askp" inputmode="numeric" placeholder="Type an asking price"></div><p id="dealout"></p></div>${HM.personal?.on() ? '' : '<button class="unlock" data-a="unlock"><span class="pro">Personal</span><b>See the estimate for your unit</b><small>Free with Homee Personal</small></button>'}</div>` : ''}
  ${parts.length ? `<div class="card"><h3>Homee score breakdown<small>${h.score?.toFixed(1)} of 5</small></h3><div class="bars">${parts.map(([kk, v]) => `<div class="barrow"><span>${PN[kk] || kk}</span><span class="b"><i data-w="${Math.min(100, (+v) / 5 * 100)}"></i></span><span class="n">${(+v).toFixed(1)}</span></div>`).join('')}</div></div>` : ''}
  <div class="card"><h3>Returns and rent</h3><dl class="facts">
    <dt>Resales that made money</dt><dd>${fmt.pct(h.profit_pct, 0)}</dd><dt>Typical annual return</dt><dd>${fmt.pct(h.ann_ret_pct)}</dd><dt>Typical holding period</dt><dd>${h.hold_yrs != null ? (+h.hold_yrs).toFixed(1) + ' years' : '–'}</dd>
    <dt>Typical rent</dt><dd>${h.rent_med ? fmt.full(h.rent_med) + ' / month' : '–'}</dd><dt>Gross yield</dt><dd>${fmt.pct(h.yield_pct)}</dd></dl>
    <div id="rentbox"></div></div>
  <div class="card"><h3>Getting around</h3><dl class="facts">
    <dt>Nearest MRT</dt><dd>${fmt.esc(h.mrt || '–')}</dd><dt>Distance</dt><dd>${fmt.m(h.mrt_m)} · ${fmt.walk(h.mrt_m)}</dd>
    <dt>MRT stations within 1 km</dt><dd>${fmt.n(h.mrt_1k)}</dd><dt>Bus stops within 500 m</dt><dd>${fmt.n(h.bus_500)}</dd></dl></div>
  <div class="card"><h3>Schools<small>${fmt.n(h.sch_1k)} primary within 1 km · ${fmt.n(h.sch_2k)} within 2 km</small></h3><div>${schoolTags}</div>${h.sec_sch ? `<p class="empty" style="margin-top:8px">Nearest secondary: ${fmt.esc(h.sec_sch)}</p>` : ''}</div>
  <div class="card"><h3>Daily needs<small>nearest</small></h3><div class="amen">${AMEN.map(([a, l, c]) => `<div><b>${fmt.m(h[a + '_m'])}</b>${l}${c && h[c] != null ? ` · ${h[c]} within 1 km` : ''}</div>`).join('')}</div></div>
  <div class="card"><h3>The facts</h3><dl class="facts">
    <dt>Tenure</dt><dd>${fmt.esc(h.tenure === 'FH' ? 'Freehold' : (h.tenure || '–') + (/^\d+$/.test(h.tenure || '') ? '-year' : ''))}</dd><dt>Lease start</dt><dd>${h.lease_start || '–'}</dd><dt>Lease</dt><dd>${lease}</dd>
    <dt>Planning area</dt><dd>${fmt.esc(HM.title(h.pa || '–'))}</dd><dt>Subzone</dt><dd>${fmt.esc(HM.title(h.sz || '–'))}</dd><dt>Region</dt><dd>${fmt.esc(HM.title(h.region || '–'))}</dd>
    ${h.town ? `<dt>HDB town</dt><dd>${fmt.esc(HM.title(h.town))}</dd>` : ''}<dt>Last sale</dt><dd>${fmt.ym(h.last_ym)}</dd></dl></div>
  ${sales.length ? `<div class="card"><h3>Recent sales<small>latest ${Math.min(12, sales.length)}</small></h3><table class="tbl"><thead><tr><th>Month</th><th>${hdb ? 'Flat' : 'Size'}</th><th>Floor</th><th class="r">Price</th><th class="r">psf</th></tr></thead><tbody>
    ${sales.slice().sort((a, b) => b.ym - a.ym).slice(0, 12).map(s => `<tr><td>${fmt.ym(s.ym)}</td><td>${hdb ? fmt.esc(HM.title(s.ft || '')) + ' · ' + s.sqm + ' m²' : fmt.n(s.sqft) + ' sq ft'}</td><td>${fmt.esc(hdb ? s.storey : s.floor)}</td><td class="r">${fmt.money(s.price)}</td><td class="r">${fmt.n(psfOf(s))}</td></tr>`).join('')}</tbody></table></div>` : ''}
  ${near.length ? `<div class="card"><h3>Similar homes nearby</h3><div class="near">${near.map(n => `<button data-i="${n.i}"><i style="background:${HM.kindColor(n.kind)}"></i><span>${fmt.esc(n.name)}</span><small>${n.psf_med ? fmt.psf(n.psf_med) + ' psf · ' : ''}${fmt.m(n.dist)}</small></button>`).join('')}</div></div>` : ''}
  <div class="cta"><h3>Is this the right home for you?</h3><p>Tell Mei a little about you. She'll work out what you can afford, compare this with other homes that fit, and a licensed agent follows up on WhatsApp.</p><button class="btn" data-a="plan">Get my home plan</button></div>`;

  d.classList.add('open'); if (!quiet) d.scrollTop = 0;
  requestAnimationFrame(() => {
    d.querySelectorAll('.barrow i').forEach(i => i.style.width = i.dataset.w + '%');
    d.querySelectorAll('[data-count]').forEach(b => countUp(b));
  });
  if (sales.length) { chart(h, sales, hdb, psfOf); estimator(h, sales, hdb, psfOf); }
  rentBox(h, S, hdb);
  d.onclick = e => {
    const a = e.target.closest('[data-a]')?.dataset.a, n = e.target.closest('.near button');
    if (n) return HM.select(HM.homes[+n.dataset.i]);
    if (a === 'mei') HM.mei.ask(`Tell me about ${h.name}. What stands out, good and bad?`);
    if (a === 'cmp') { HM.toggleCompare(h); e.target.textContent = HM.cmp.includes(h) ? 'Remove from compare' : 'Add to compare'; }
    if (a === 'near') { HM.match = new Set([h.i, ...nearest(h, 30, 1500).map(x => x.i)]); HM.showMatch(`Similar homes within 1.5 km of ${h.name}`); }
    if (a === 'plan') HM.plan.open({home: h});
    if (a === 'watch') HM.personal.toggleWatch(h, e.target.closest('[data-a]'));
    if (a === 'unlock') HM.personal.require('est');
  };
};
function countUp(b) {
  const v = +b.dataset.count, f = b.dataset.f === 'psf' ? fmt.psf : fmt.money; if (!v || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const t0 = performance.now(); const tick = t => { const k = Math.min(1, (t - t0) / 800), e = 1 - Math.pow(1 - k, 3); b.textContent = f(v * e); if (k < 1) requestAnimationFrame(tick); }; requestAnimationFrame(tick);
}
function dist(a, b) { const R = 6371e3, r = Math.PI / 180, x = (b.lng - a.lng) * r * Math.cos((a.lat + b.lat) * r / 2), y = (b.lat - a.lat) * r; return Math.sqrt(x * x + y * y) * R; }
function nearest(h, n, maxd = 3000) {
  if (!h.lat) return [];
  return HM.homes.filter(o => o !== h && o.grp === h.grp && o.lat && Math.abs(o.lat - h.lat) < .03 && Math.abs(o.lng - h.lng) < .03).map(o => Object.assign(o, {dist: dist(h, o)})).filter(o => o.dist <= maxd).sort((a, b) => a.dist - b.dist).slice(0, n);
}
HM.nearest = nearest;

/* Trend chart: each sale as a dot, monthly median as a line (HDB: one line per flat type, top 3). */
function chart(h, sales, hdb, psfOf) {
  const el = $('#dchart'); if (!el) return;
  const W = el.clientWidth || 380, Hh = 200, P = {l: 46, r: 10, t: 10, b: 24};
  const xs = sales.map(s => ymIdx(s.ym)), x0 = Math.min(...xs), x1 = Math.max(...xs, x0 + 1);
  const val = hdb ? (s => s.price) : psfOf;
  const ys = sales.map(val), y0 = Math.min(...ys) * .95, y1 = Math.max(...ys) * 1.03;
  const X = v => P.l + (v - x0) / (x1 - x0) * (W - P.l - P.r), Y = v => Hh - P.b - (v - y0) / (y1 - y0) * (Hh - P.t - P.b);
  const cats = [css('--c-hdb'), css('--c-pvt'), css('--c-land')];
  let groups;
  if (hdb) { const by = {}; sales.forEach(s => (by[s.ft] ||= []).push(s)); groups = Object.entries(by).sort((a, b) => b[1].length - a[1].length).slice(0, 3); }
  else groups = [['All sales', sales]];
  const lines = groups.map(([g, ss], gi) => {
    const byM = {}; ss.forEach(s => (byM[ymIdx(s.ym)] ||= []).push(val(s)));
    const ms = Object.keys(byM).map(Number).sort((a, b) => a - b);
    // 3-month rolling median for a calmer line
    const pts = ms.map(m => { const w = []; for (let k = m - 1; k <= m + 1; k++) if (byM[k]) w.push(...byM[k]); return [m, med(w)]; });
    return {g, c: hdb ? cats[gi] : css('--blue'), pts, ss};
  });
  const ticksY = 4, yt = Array.from({length: ticksY}, (_, i) => y0 + (y1 - y0) * i / (ticksY - 1));
  const yr = []; for (let m = x0; m <= x1; m++) if (m % 12 === 0) yr.push(m);
  const f = hdb ? fmt.money : (v => fmt.n(v));
  let svg = `<svg viewBox="0 0 ${W} ${Hh}" preserveAspectRatio="none">`;
  svg += yt.map(v => `<line x1="${P.l}" x2="${W - P.r}" y1="${Y(v)}" y2="${Y(v)}" stroke="${css('--line')}" stroke-width="1" opacity=".6"/><text x="${P.l - 6}" y="${Y(v) + 4}" text-anchor="end" font-size="11" fill="${css('--mute')}" stroke="none">${f(v)}</text>`).join('');
  svg += yr.map(m => `<text x="${X(m)}" y="${Hh - 6}" text-anchor="middle" font-size="11" fill="${css('--mute')}" stroke="none">${m / 12}</text>`).join('');
  lines.forEach((L, gi) => {
    svg += L.ss.map((s, k) => `<circle class="pt" cx="${X(ymIdx(s.ym)).toFixed(1)}" cy="${Y(val(s)).toFixed(1)}" r="3" fill="${L.c}" fill-opacity=".28" stroke="none" style="animation-delay:${(k % 40) * 12}ms"/>`).join('');
  });
  lines.forEach(L => { if (L.pts.length > 1) { const d = L.pts.map((p, k) => (k ? 'L' : 'M') + X(p[0]).toFixed(1) + ' ' + Y(p[1]).toFixed(1)).join(' '); svg += `<path class="ln" d="${d}" stroke="${L.c}" stroke-width="2" fill="none" style="--len:2000"/>`; } });
  svg += `<line id="xh" y1="${P.t}" y2="${Hh - P.b}" stroke="${css('--ink')}" stroke-width="1" opacity="0"/></svg><div class="ctip" id="ctip" hidden></div>`;
  el.innerHTML = svg;
  $('#dkey').innerHTML = lines.map(L => `<span><i style="background:${L.c}"></i>${fmt.esc(hdb ? HM.title(L.g) : 'Monthly median (3-month rolling)')}</span>`).join('') + `<span><i class="d" style="background:${lines[0].c};opacity:.35"></i>Each sale</span>`;
  const s = el.querySelector('svg'), xh = el.querySelector('#xh'), tip = el.querySelector('#ctip');
  el.onmousemove = e => {
    const r = s.getBoundingClientRect(), mx = (e.clientX - r.left) / r.width * W, m = Math.round(x0 + (mx - P.l) / (W - P.l - P.r) * (x1 - x0));
    if (m < x0 || m > x1) { tip.hidden = true; xh.setAttribute('opacity', 0); return; }
    const rows = lines.map(L => { const p = L.pts.reduce((a, b) => Math.abs(b[0] - m) < Math.abs(a[0] - m) ? b : a, L.pts[0]); return p ? `<span style="color:${L.c}">●</span> ${fmt.esc(hdb ? HM.title(L.g) : 'Median')}: ${hdb ? fmt.money(p[1]) : fmt.psf(p[1]) + ' psf'}` : ''; }).join('<br>');
    const n = sales.filter(s2 => ymIdx(s2.ym) === m).length;
    xh.setAttribute('x1', X(m)); xh.setAttribute('x2', X(m)); xh.setAttribute('opacity', .3);
    tip.hidden = false; tip.style.left = (X(m) / W * r.width) + 'px'; tip.style.top = '20px';
    tip.innerHTML = `<b>${fmt.ym(Math.floor(m / 12) * 100 + (m % 12) + 1)}</b><small>${n} sale${n === 1 ? '' : 's'} this month</small>${rows}`;
  };
  el.onmouseleave = () => { tip.hidden = true; xh.setAttribute('opacity', 0); };
}

/* Estimator: median psf of similar-size sales in the last 2 years, adjusted by this home's own floor gradient. */
function estimator(h, sales, hdb, psfOf) {
  const box = $('#est'), out = $('#estout'); if (!box) return;
  const last = Math.max(...sales.map(s => ymIdx(s.ym))), recent = sales.filter(s => ymIdx(s.ym) >= last - 24);
  const floorNum = s => { const m = String(hdb ? s.storey : s.floor).match(/(\d+)/g); return m ? (+m[0] + +(m[1] || m[0])) / 2 : null; };
  if (hdb) {
    const fts = [...new Set(recent.map(s => s.ft))].sort();
    box.innerHTML = `<select id="e1" aria-label="Flat type">${fts.map(t => `<option>${fmt.esc(t)}</option>`).join('')}</select><select id="e2" aria-label="Storey"><option value="lo">Low floor (1–6)</option><option value="mid" selected>Mid floor (7–12)</option><option value="hi">High floor (13+)</option></select>`;
  } else {
    const sizes = recent.map(s => s.sqft).sort((a, b) => a - b), qs = [.15, .5, .85].map(q => Math.round(sizes[Math.floor(q * (sizes.length - 1))] / 10) * 10);
    box.innerHTML = `<select id="e1" aria-label="Size">${[...new Set(qs)].map((q, i) => `<option value="${q}" ${i === 1 ? 'selected' : ''}>About ${fmt.n(q)} sq ft</option>`).join('')}</select><select id="e2" aria-label="Floor"><option value="lo">Low floor (1–5)</option><option value="mid" selected>Mid floor (6–15)</option><option value="hi">High floor (16+)</option></select>`;
  }
  // floor gradient from this home's own sales (psf vs floor), clamped
  const pts = recent.map(s => [floorNum(s), psfOf(s)]).filter(p => p[0] != null);
  let slope = 0.006;
  if (pts.length > 8) { const mx = pts.reduce((a, p) => a + p[0], 0) / pts.length, my = pts.reduce((a, p) => a + p[1], 0) / pts.length; const cov = pts.reduce((a, p) => a + (p[0] - mx) * (p[1] - my), 0), vx = pts.reduce((a, p) => a + (p[0] - mx) ** 2, 0); if (vx > 0) slope = Math.max(0, Math.min(.02, cov / vx / my)); }
  const FL = {lo: hdb ? 3.5 : 3, mid: hdb ? 9.5 : 10, hi: hdb ? 16 : 20};
  const calc = () => {
    const a = $('#e1').value, fl = FL[$('#e2').value];
    let pool = hdb ? recent.filter(s => s.ft === a) : recent.filter(s => Math.abs(s.sqft - a) / a < .2);
    if (pool.length < 3) pool = recent;
    const base = med(pool.map(psfOf)), mf = med(pool.map(floorNum).filter(v => v != null)) || FL.mid;
    const size = hdb ? med(pool.map(s => s.sqm)) * 10.7639 : +a;
    const psf = base * (1 + slope * (fl - mf)), mid = psf * size;
    const lo = mid * .95, hi = mid * 1.05, all = pool.map(s => s.price), mn = Math.min(...all), mx = Math.max(...all);
    const pos = v => Math.max(0, Math.min(100, (v - mn) / ((mx - mn) || 1) * 100));
    est = {mid, lo, hi, pool};
    out.innerHTML = `<b>${fmt.money(lo)} – ${fmt.money(hi)}</b><small>about ${fmt.psf(psf)} psf · based on ${pool.length} similar sales</small><div class="rangebar"><i style="left:${pos(lo)}%"></i><i style="left:${pos(hi)}%"></i></div><div class="keyline" style="justify-content:space-between"><span>${fmt.money(mn)} lowest</span><span>${fmt.money(mx)} highest</span></div>`;
  };
  let est = null;
  const deal = () => {
    const i = $('#askp'), o = $('#dealout'); if (!i || !est) return;
    const v = +i.value.replace(/[^\d]/g, ''); i.value = v ? v.toLocaleString('en-SG') : '';
    if (v < 50000) { o.textContent = ''; return; }
    const d = (v - est.mid) / est.mid, pct = Math.abs(d * 100).toFixed(0);
    const cheaper = est.pool.filter(x => x.price <= v).length, share = Math.round(cheaper / est.pool.length * 100);
    const [cls, word] = d < -0.03 ? ['good', `About ${pct}% below the estimate. Looks like a good deal.`] : d <= 0.03 ? ['ok', 'Right around the estimate. A fair price.'] : d <= 0.08 ? ['warn', `About ${pct}% above the estimate. There may be room to negotiate.`] : ['bad', `About ${pct}% above the estimate. That's on the high side.`];
    o.className = cls; o.innerHTML = `<b>${word}</b><small>${share}% of ${est.pool.length} similar sales went for this much or less.</small>`;
  };
  box.onchange = () => { calc(); deal(); }; calc();
  const ai = $('#askp'); if (ai) ai.oninput = deal;
}
function rentBox(h, S, hdb) {
  const el = $('#rentbox'); if (!el) return;
  if (hdb && S.rh && S.rh.length) el.innerHTML = `<table class="tbl" style="margin-top:10px"><thead><tr><th>Flat type</th><th class="r">Median rent</th><th class="r">Leases</th></tr></thead><tbody>${S.rh.map(r => `<tr><td>${fmt.esc(HM.title(r.ft))}</td><td class="r">${fmt.full(r.med)}</td><td class="r">${r.n}</td></tr>`).join('')}</tbody></table>`;
  else if (!hdb && S.rp && S.rp.length) { const r = S.rp.slice().sort((a, b) => String(a.q).localeCompare(String(b.q))), mx = Math.max(...r.map(x => x.med));
    el.innerHTML = `<p class="empty" style="margin:10px 0 6px">Median rent per sq ft per month, by quarter</p><div class="bars">${r.slice(-6).map(x => `<div class="barrow"><span>${fmt.esc(x.q)}</span><span class="b"><i data-w="${x.med / mx * 100}"></i></span><span class="n">S$${(+x.med).toFixed(2)}</span></div>`).join('')}</div>`;
    requestAnimationFrame(() => el.querySelectorAll('i[data-w]').forEach(i => i.style.width = i.dataset.w + '%')); }
}
})();
