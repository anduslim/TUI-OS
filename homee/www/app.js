/* Homee core: data, map, filters, results, search, compare. */
'use strict';
const HM = window.HM = {homes: [], sp: [], sh: [], rp: [], rh: [], schools: [], rates: null, meta: null, cfg: {}, sel: null, filtered: [], cmp: [], match: null};
const $ = s => document.querySelector(s), $$ = s => [...document.querySelectorAll(s)];
const NOW = new Date(), NOWY = NOW.getFullYear();
const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
HM.$ = $;

/* ---------- formatting */
const fmt = HM.fmt = {
  money(v) { if (v == null || isNaN(v)) return '–'; if (v >= 1e6) return 'S$' + (v / 1e6).toFixed(v >= 1e7 ? 1 : 2).replace(/\.?0+$/, '') + 'M'; if (v >= 1e3) return 'S$' + Math.round(v / 1e3) + 'k'; return 'S$' + Math.round(v); },
  full(v) { return v == null ? '–' : 'S$' + Math.round(v).toLocaleString('en-SG'); },
  psf(v) { return v == null ? '–' : 'S$' + Math.round(v).toLocaleString('en-SG'); },
  pct(v, d = 1) { return v == null ? '–' : (+v).toFixed(d) + '%'; },
  m(v) { return v == null ? '–' : v >= 1000 ? (v / 1000).toFixed(1) + ' km' : Math.round(v) + ' m'; },
  walk(v) { return v == null ? '–' : Math.max(1, Math.round(v / 80)) + ' min walk'; },
  ym(v) { if (!v) return '–'; const y = Math.floor(v / 100), m = v % 100; return new Date(y, m - 1, 1).toLocaleDateString('en-SG', {month: 'short', year: 'numeric'}); },
  n(v) { return v == null ? '–' : Math.round(v).toLocaleString('en-SG'); },
  esc(s) { return String(s ?? '').replace(/[&<>"']/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'}[c])); },
};

const KIND = HM.KIND = {
  hdb: {label: 'HDB', long: 'HDB flat', grp: 'hdb'}, condo: {label: 'Condo', long: 'Condominium', grp: 'pvt'},
  ec: {label: 'EC', long: 'Executive condo', grp: 'pvt'}, apt: {label: 'Apartment', long: 'Apartment', grp: 'pvt'},
  landed: {label: 'Landed', long: 'Landed home', grp: 'land'},
};
const css = v => getComputedStyle(document.documentElement).getPropertyValue(v).trim();
HM.kindColor = k => css(k === 'hdb' ? '--c-hdb' : k === 'landed' ? '--c-land' : '--c-pvt');

/* ---------- loading */
async function getJSON(path, optional) {
  try { const r = await fetch(path); if (!r.ok) throw new Error(r.status); return await r.json(); }
  catch (e) { if (optional) return null; throw e; }
}
function tableToObjs(t) {
  if (!t) return [];
  const c = t.cols; return t.rows.map(r => { const o = {}; for (let i = 0; i < c.length; i++) o[c[i]] = r[i]; return o; });
}
function leaseLeft(h) {
  const t = String(h.tenure || '').toUpperCase();
  if (t.includes('FH') || t.includes('FREE')) return 999;
  const yrs = parseInt(t) || 99;
  if (!h.lease_start) return yrs >= 900 ? 999 : null;
  return Math.max(0, yrs - (NOWY - h.lease_start));
}
async function load() {
  const step = (p, m) => { $('#bootfill').style.width = p + '%'; if (m) $('#bootmsg').textContent = m; };
  step(10);
  const [homes, cfg, meta, rates, schools] = await Promise.all([
    getJSON('data/homes.json'), getJSON('api/config', true), getJSON('data/meta.json', true), getJSON('data/rates.json', true), getJSON('data/schools.json', true)]);
  step(45, 'Plotting ' + homes.rows.length.toLocaleString() + ' homes…');
  HM.cfg = cfg || {}; HM.meta = meta; HM.rates = rates;
  HM.schools = tableToObjs(schools);
  const popular = new Set(HM.schools.filter(s => /very high|high/i.test(String(s.popularity || '')) || (s.ratio != null && +s.ratio >= 1.5)).map(s => normSch(s.name)));
  HM.popular = popular;
  HM.homes = tableToObjs(homes).map((h, i) => {
    h.i = i; h.grp = (KIND[h.kind] || KIND.condo).grp; h.left = leaseLeft(h);
    if (h.kind !== 'hdb' && h.name && h.name === h.name.toUpperCase()) h.name = h.name.toLowerCase().replace(/(^|[\s\-/(@'])([a-z])/g, (m, a, b) => a + b.toUpperCase()).replace(/\b(Ec|Dcr|Ii|Iii|Iv)\b/g, w => w.toUpperCase());
    h.schools = h.sch_names ? String(h.sch_names).split(';').map(s => s.trim()).filter(Boolean) : [];
    h.popsch = h.schools.some(s => popular.has(normSch(s)));
    h.key = (h.name + ' ' + (h.street || '') + ' ' + (h.postal || '') + ' ' + (h.mrt || '') + ' ' + (h.pa || '') + ' ' + (h.town || '')).toLowerCase();
    return h;
  });
  buildFilters(); initMap(); step(70, 'Reading recent sales…');
  apply(true);
  setTimeout(() => $('#boot').classList.add('done'), reduce ? 0 : 250);
  setTimeout(fromHash, 600);
  document.dispatchEvent(new Event('homee:ready'));
  // heavy, lazily used
  const [sp, sh, rp, rh, areas] = await Promise.all([getJSON('data/sales_p.json', true), getJSON('data/sales_h.json', true), getJSON('data/rent_p.json', true), getJSON('data/rent_h.json', true), getJSON('data/areas.geojson', true)]);
  HM.byHome = {};
  const idx = (t, key) => { if (!t) return; const c = t.cols, hi = c.indexOf('h'); for (const r of t.rows) { const o = {}; for (let i = 0; i < c.length; i++) o[c[i]] = r[i]; ((HM.byHome[r[hi]] ||= {})[key] ||= []).push(o); } };
  idx(sp, 'sp'); idx(sh, 'sh'); idx(rp, 'rp'); idx(rh, 'rh');
  HM.salesCount = (sp ? sp.rows.length : 0) + (sh ? sh.rows.length : 0);
  HM.areas = areas;
  $('#srcnote').textContent = `${fmt.n(HM.homes.length)} homes, ${fmt.n(HM.salesCount)} sales in the last 3 years. Data from URA, HDB, data.gov.sg, OneMap and MOE` + (meta && meta.generated ? `, updated ${new Date(meta.generated).toLocaleDateString('en-SG', {day: 'numeric', month: 'short', year: 'numeric'})}.` : '.');
  document.dispatchEvent(new Event('homee:sales'));
  if (HM.sel) HM.showDetail(HM.sel, true);
}
function fromHash() { const m = location.hash.match(/h=([^&]+)/); if (!m) return; const id = decodeURIComponent(m[1]), h = HM.homes.find(x => x.id === id); if (h) HM.select(h); }
window.addEventListener('hashchange', fromHash);
const normSch = HM.normSch = s => String(s || '').toLowerCase().replace(/primary|school|\(.*?\)|[^a-z ]/g, '').replace(/\s+/g, ' ').trim();

/* ---------- filter state */
const F0 = () => ({kind: new Set(), region: new Set(), seg: new Set(), pa: '', district: '', town: '', ft: new Set(), tenure: new Set(), lease: 0, built: 1960, mrt: 0, bus: 0, sch: 0, popsch: false, school: '', amen: new Set(), score: 0, yield: 0, profit: 0, traded: false, price: [0, Infinity], psf: [0, Infinity], q: ''});
HM.F = F0();
const AMEN = {hawker: ['Hawker centre ≤ 500 m', h => h.hawker_m != null && h.hawker_m <= 500], super: ['Supermarket ≤ 500 m', h => h.super_m != null && h.super_m <= 500], mall: ['Mall ≤ 1 km', h => h.mall_m != null && h.mall_m <= 1000], park: ['Park ≤ 500 m', h => h.park_m != null && h.park_m <= 500], market: ['Wet market ≤ 1 km', h => h.market_m != null && h.market_m <= 1000], play: ['Playground ≤ 300 m', h => h.play_m != null && h.play_m <= 300]};
const MRT = [[0, 'Any'], [300, '≤ 300 m'], [500, '≤ 500 m'], [800, '≤ 800 m'], [1000, '≤ 1 km']];
const PRICE_STEPS = [0, 300e3, 400e3, 500e3, 600e3, 700e3, 800e3, 900e3, 1e6, 1.2e6, 1.4e6, 1.6e6, 1.8e6, 2e6, 2.5e6, 3e6, 3.5e6, 4e6, 5e6, 6e6, 8e6, 10e6, 15e6, 20e6, Infinity];
const PSF_STEPS = [0, 300, 400, 500, 600, 700, 800, 900, 1000, 1200, 1400, 1600, 1800, 2000, 2200, 2500, 2800, 3200, 3600, 4000, 5000, Infinity];

function chipGroup(el, items, set, onchg) {
  el.innerHTML = items.map(([v, l, dot]) => `<button class="chip" data-v="${fmt.esc(v)}">${dot ? `<i style="background:${dot}"></i>` : ''}${fmt.esc(l)}</button>`).join('');
  el.addEventListener('click', e => { const b = e.target.closest('.chip'); if (!b) return; const v = b.dataset.v; set.has(v) ? set.delete(v) : set.add(v); b.classList.toggle('on'); onchg(); });
}
function radioGroup(el, items, get, set) {
  el.innerHTML = items.map(([v, l]) => `<button class="chip" data-v="${v}">${l}</button>`).join('');
  const sync = () => el.querySelectorAll('.chip').forEach(b => b.classList.toggle('on', +b.dataset.v === get() && get() !== 0));
  el.addEventListener('click', e => { const b = e.target.closest('.chip'); if (!b) return; set(+b.dataset.v === get() ? 0 : +b.dataset.v); sync(); apply(); });
  return sync;
}
function dual(el, steps, key, label, fmtv) {
  const n = steps.length - 1;
  el.innerHTML = `<i class="track"></i><i class="fill"></i><input type="range" min="0" max="${n}" value="0" aria-label="${label} from"><input type="range" min="0" max="${n}" value="${n}" aria-label="${label} to">`;
  const [a, b] = el.querySelectorAll('input'), fill = el.querySelector('.fill'), out = $('#v-' + key);
  const sync = (fire) => {
    let x = +a.value, y = +b.value; if (x > y) [x, y] = [y, x];
    HM.F[key] = [steps[x], steps[y]];
    fill.style.left = (x / n * 100) + '%'; fill.style.right = (100 - y / n * 100) + '%';
    out.textContent = (x === 0 && y === n) ? 'any' : `${x === 0 ? 'up to' : fmtv(steps[x])}${x && y < n ? ' – ' : ''}${y === n ? '+' : (x ? '' : ' ') + fmtv(steps[y])}`;
    if (fire) apply();
  };
  a.oninput = b.oninput = () => sync(true);
  el.set = (lo, hi) => {
    a.value = Math.max(0, steps.findIndex(s => s >= lo)); b.value = hi === Infinity ? n : Math.max(0, steps.findIndex(s => s >= hi)); sync(false);
    // keep the exact numbers asked for (e.g. "under 1.5m"), not the nearest slider step
    const exLo = lo > 0 && !steps.includes(lo), exHi = hi !== Infinity && !steps.includes(hi);
    if (exLo || exHi) { HM.F[key] = [lo > 0 ? lo : steps[0], hi === Infinity ? steps[n] : hi]; out.textContent = `${lo > 0 ? fmtv(lo) : 'up to'}${lo > 0 && hi !== Infinity ? ' – ' : ' '}${hi === Infinity ? '+' : fmtv(hi)}`.replace(/^(\S+) \+$/, '$1+'); }
  };
  sync(false);
  return el;
}
function slider(id, key, fmtv) {
  const el = $('#f-' + id), out = $('#v-' + id);
  const sync = (fire) => { HM.F[key] = +el.value; out.textContent = +el.value === +el.min ? 'any' : fmtv(+el.value); if (fire) apply(); };
  el.oninput = () => sync(true); el.sync = () => { el.value = HM.F[key]; sync(false); }; sync(false);
}
function buildFilters() {
  const H = HM.homes, onchg = () => apply();
  chipGroup($('#f-kind'), Object.entries(KIND).map(([k, v]) => [k, v.label, HM.kindColor(k)]), HM.F.kind, onchg);
  const regions = [...new Set(H.map(h => h.region).filter(Boolean))].sort();
  chipGroup($('#f-region'), regions.map(r => [r, r.replace(/ REGION/i, '').toLowerCase().replace(/(^|[ -])\w/g, c => c.toUpperCase())]), HM.F.region, onchg);
  chipGroup($('#f-seg'), [['CCR', 'Core central'], ['RCR', 'Rest of central'], ['OCR', 'Outside central']], HM.F.seg, onchg);
  const opt = (sel, vals, f = v => v) => { sel.insertAdjacentHTML('beforeend', vals.map(v => `<option value="${fmt.esc(v)}">${fmt.esc(f(v))}</option>`).join('')); };
  const title = s => String(s).toLowerCase().replace(/(^|[ -/])\w/g, c => c.toUpperCase());
  opt($('#f-pa'), [...new Set(H.map(h => h.pa).filter(Boolean))].sort(), title);
  opt($('#f-district'), [...new Set(H.map(h => h.district).filter(v => v != null))].sort((a, b) => a - b), d => 'D' + String(d).padStart(2, '0'));
  opt($('#f-town'), [...new Set(H.map(h => h.town).filter(Boolean))].sort(), title);
  ['pa', 'district', 'town'].forEach(k => $('#f-' + k).onchange = e => { HM.F[k] = e.target.value; apply(); });
  const fts = [...new Set(H.flatMap(h => (h.by_type || []).map(t => t[0])).filter(t => /ROOM|EXEC|MULTI/i.test(t)))].sort();
  chipGroup($('#f-ft'), fts.map(t => [t, title(t).replace(' Room', '-room')]), HM.F.ft, onchg);
  chipGroup($('#f-tenure'), [['fh', 'Freehold or 999-year'], ['99', '99-year lease']], HM.F.tenure, onchg);
  HM.syncMrt = radioGroup($('#f-mrt'), MRT, () => HM.F.mrt, v => HM.F.mrt = v);
  chipGroup($('#f-amen'), Object.entries(AMEN).map(([k, v]) => [k, v[0]]), HM.F.amen, onchg);
  HM.dPrice = dual($('#f-price'), PRICE_STEPS, 'price', 'Budget', fmt.money);
  HM.dPsf = dual($('#f-psf'), PSF_STEPS, 'psf', 'Price per sq ft', fmt.psf);
  slider('lease', 'lease', v => v + ' years'); slider('built', 'built', v => v); slider('bus', 'bus', v => v);
  slider('sch', 'sch', v => v); slider('score', 'score', v => v.toFixed(1)); slider('yield', 'yield', v => v.toFixed(1) + '%'); slider('profit', 'profit', v => v + '%');
  $('#f-popsch').onchange = e => { HM.F.popsch = e.target.checked; apply(); };
  $('#f-traded').onchange = e => { HM.F.traded = e.target.checked; apply(); };
  const names = [...new Set(H.flatMap(h => h.schools))].sort();
  $('#schoollist').innerHTML = names.map(n => `<option value="${fmt.esc(n)}">`).join('');
  $('#f-school').onchange = e => { HM.F.school = e.target.value.trim(); apply(); };
  $('#reset').onclick = () => HM.setFilters({}, true);
  $$('.tabs button').forEach(b => b.onclick = () => { $$('.tabs button').forEach(x => x.classList.toggle('on', x === b)); $('#pane-filters').hidden = b.dataset.tab !== 'filters'; $('#pane-results').hidden = b.dataset.tab !== 'results'; if (b.dataset.tab === 'results') renderResults(); });
  $('#sort').onchange = () => { HM.resN = 60; renderResults(); };
  $('#more').onclick = () => { HM.resN += 60; renderResults(); };
  $('#colorby').onchange = e => { HM.colorBy = e.target.value; recolor(); };
  $('#l-areas').onchange = e => toggleAreas(e.target.checked);
  $('#l-schools').onchange = e => toggleSchools(e.target.checked);
}

/* Apply a partial filter object (used by Mei and the plan). reset=true starts from defaults. */
HM.setFilters = function (o, reset) {
  if (reset) { HM.F = F0(); $$('.chip.on').forEach(c => { if (c.closest('.side')) c.classList.remove('on'); }); ['pa', 'district', 'town'].forEach(k => $('#f-' + k).value = ''); $('#f-popsch').checked = $('#f-traded').checked = false; $('#f-school').value = ''; }
  const F = HM.F, setChips = (id, key, vals) => { F[key] = new Set(vals); $$('#f-' + id + ' .chip').forEach(c => c.classList.toggle('on', F[key].has(c.dataset.v))); };
  if (o.kind) setChips('kind', 'kind', [].concat(o.kind).filter(k => KIND[k]));
  if (o.region) { const all = [...new Set(HM.homes.map(h => h.region).filter(Boolean))]; setChips('region', 'region', [].concat(o.region).map(r => all.find(a => a.toLowerCase().startsWith(String(r).toLowerCase().replace(/ region/, '')))).filter(Boolean)); }
  if (o.seg) setChips('seg', 'seg', [].concat(o.seg).map(s => String(s).toUpperCase()));
  if (o.ft) setChips('ft', 'ft', [].concat(o.ft).map(s => String(s).toUpperCase()));
  if (o.tenure) setChips('tenure', 'tenure', [].concat(o.tenure).map(s => /free|fh|999/i.test(s) ? 'fh' : '99'));
  if (o.amen) setChips('amen', 'amen', [].concat(o.amen).filter(a => AMEN[a]));
  for (const k of ['pa', 'town']) if (o[k] != null) { const sel = $('#f-' + k), v = [...sel.options].find(op => op.value.toLowerCase() === String(o[k]).toLowerCase()); F[k] = v ? v.value : ''; sel.value = F[k]; }
  if (o.district != null) { F.district = String(parseInt(String(o.district).replace(/\D/g, '')) || ''); $('#f-district').value = F.district; }
  if (o.maxPrice != null || o.minPrice != null) HM.dPrice.set(o.minPrice || 0, o.maxPrice || Infinity);
  if (o.maxPsf != null || o.minPsf != null) HM.dPsf.set(o.minPsf || 0, o.maxPsf || Infinity);
  if (o.mrt != null) { F.mrt = +o.mrt || 0; HM.syncMrt(); }
  for (const [k, id] of [['lease', 'lease'], ['built', 'built'], ['bus', 'bus'], ['sch', 'sch'], ['score', 'score'], ['yield', 'yield'], ['profit', 'profit']]) if (o[k] != null) { F[k] = +o[k]; $('#f-' + id).sync(); }
  if (o.popsch != null) { F.popsch = !!o.popsch; $('#f-popsch').checked = F.popsch; }
  if (o.traded != null) { F.traded = !!o.traded; $('#f-traded').checked = F.traded; }
  if (o.school != null) { F.school = String(o.school); $('#f-school').value = F.school; }
  if (reset && !o.maxPrice && !o.minPrice) HM.dPrice.set(0, Infinity);
  if (reset && !o.maxPsf && !o.minPsf) HM.dPsf.set(0, Infinity);
  if (reset) for (const id of ['lease', 'built', 'bus', 'sch', 'score', 'yield', 'profit']) $('#f-' + id).sync();
  if (reset) HM.syncMrt();
  apply(); HM.fitResults();
};
HM.describeFilters = function () {
  const F = HM.F, p = [];
  if (F.kind.size) p.push('types ' + [...F.kind].join('/'));
  if (F.region.size) p.push('regions ' + [...F.region].join('/'));
  if (F.seg.size) p.push('segment ' + [...F.seg].join('/'));
  if (F.pa) p.push('planning area ' + F.pa); if (F.town) p.push('HDB town ' + F.town); if (F.district) p.push('district D' + F.district);
  if (F.price[0] || F.price[1] < Infinity) p.push(`price ${fmt.money(F.price[0])}–${F.price[1] < Infinity ? fmt.money(F.price[1]) : 'any'}`);
  if (F.psf[0] || F.psf[1] < Infinity) p.push(`psf ${F.psf[0]}–${F.psf[1] < Infinity ? F.psf[1] : 'any'}`);
  if (F.ft.size) p.push('flat types ' + [...F.ft].join('/'));
  if (F.tenure.size) p.push('tenure ' + [...F.tenure].join('/'));
  if (F.lease) p.push('lease left ≥' + F.lease); if (F.built > 1960) p.push('built from ' + F.built);
  if (F.mrt) p.push('MRT ≤' + F.mrt + 'm'); if (F.bus) p.push('bus stops ≥' + F.bus);
  if (F.sch) p.push('primary schools within 1km ≥' + F.sch); if (F.popsch) p.push('near popular primary'); if (F.school) p.push('near ' + F.school);
  if (F.amen.size) p.push('amenities ' + [...F.amen].join('/'));
  if (F.score) p.push('score ≥' + F.score); if (F.yield) p.push('yield ≥' + F.yield + '%'); if (F.profit) p.push('profitable ≥' + F.profit + '%');
  if (F.traded) p.push('sold in last 2 years');
  return p.length ? p.join('; ') : 'no filters (all homes)';
};

function pass(h) {
  const F = HM.F;
  if (F.kind.size && !F.kind.has(h.kind)) return false;
  if (F.region.size && !F.region.has(h.region)) return false;
  if (F.seg.size && !F.seg.has(h.seg)) return false;
  if (F.pa && h.pa !== F.pa) return false;
  if (F.town && h.town !== F.town) return false;
  if (F.district && String(h.district) !== F.district) return false;
  if (F.price[0] || F.price[1] < Infinity) { const p = h.price_med; if (p == null || p < F.price[0] || p > F.price[1]) return false; }
  if (F.psf[0] || F.psf[1] < Infinity) { const p = h.psf_med; if (p == null || p < F.psf[0] || p > F.psf[1]) return false; }
  if (F.ft.size && !(h.by_type || []).some(t => F.ft.has(String(t[0]).toUpperCase()))) return false;
  if (F.tenure.size) { const fh = h.left === 999; if (!((fh && F.tenure.has('fh')) || (!fh && F.tenure.has('99')))) return false; }
  if (F.lease && (h.left == null || h.left < F.lease)) return false;
  if (F.built > 1960 && (!h.lease_start || h.lease_start < F.built)) return false;
  if (F.mrt && (h.mrt_m == null || h.mrt_m > F.mrt)) return false;
  if (F.bus && (h.bus_500 || 0) < F.bus) return false;
  if (F.sch && (h.sch_1k || 0) < F.sch) return false;
  if (F.popsch && !h.popsch) return false;
  if (F.school) { const s = normSch(F.school); if (!h.schools.some(x => normSch(x) === s)) return false; }
  for (const a of F.amen) if (!AMEN[a][1](h)) return false;
  if (F.score && (h.score == null || h.score < F.score)) return false;
  if (F.yield && (h.yield_pct == null || h.yield_pct < F.yield)) return false;
  if (F.profit && (h.profit_pct == null || h.profit_pct < F.profit)) return false;
  if (F.traded && !h.tx24) return false;
  if (HM.match && !HM.match.has(h.i)) return false;
  return true;
}
function apply(first) {
  HM.filtered = HM.homes.filter(pass);
  countTo($('#count'), HM.filtered.length);
  $('#countlbl').textContent = HM.filtered.length === 1 ? 'home' : 'homes';
  HM.layer && HM.layer.setVisible(new Set(HM.filtered.map(h => h.i)), first);
  HM.resN = 60;
  if (!$('#pane-results').hidden) renderResults();
  if (HM.areaLayer) shadeAreas();
  clearTimeout(apply.t); apply.t = setTimeout(() => document.dispatchEvent(new Event('homee:filter')), 400);
}
HM.apply = apply;
function countTo(el, v) {
  const from = +el.dataset.v || 0; el.dataset.v = v;
  if (reduce) { el.textContent = v.toLocaleString(); return; }
  const t0 = performance.now(), d = 500;
  cancelAnimationFrame(el._raf);
  const tick = t => { const k = Math.min(1, (t - t0) / d), e = 1 - Math.pow(1 - k, 3); el.textContent = Math.round(from + (v - from) * e).toLocaleString(); if (k < 1) el._raf = requestAnimationFrame(tick); };
  el._raf = requestAnimationFrame(tick);
}
HM.countTo = countTo;

/* ---------- colour */
HM.colorBy = 'type';
const METRIC = {
  psf: {get: h => h.psf_med, label: 'Price per sq ft, last 2 years', f: fmt.psf},
  price: {get: h => h.price_med, label: 'Typical price, last 2 years', f: fmt.money},
  yield: {get: h => h.yield_pct, label: 'Gross rental yield', f: v => v.toFixed(1) + '%'},
  score: {get: h => h.score, label: 'Homee score (condos, 0–5)', f: v => v.toFixed(1)},
  ret: {get: h => h.ann_ret_pct, label: 'Annual return on resales', f: v => v.toFixed(1) + '%'},
  lease: {get: h => h.left === 999 ? null : h.left, label: 'Lease left (freehold shown grey)', f: v => Math.round(v) + ' yrs'},
  mrt: {get: h => h.mrt_m, label: 'Distance to MRT (darker = closer)', f: fmt.m, invert: true},
};
HM.METRIC = METRIC;
function quantiles(vals, k) { const s = vals.slice().sort((a, b) => a - b); return Array.from({length: k - 1}, (_, i) => s[Math.floor((i + 1) / k * (s.length - 1))]); }
function recolor() {
  const m = METRIC[HM.colorBy], seq = ['--s1', '--s2', '--s3', '--s4', '--s5'].map(css), none = css('--line') || '#ccc';
  let fn;
  if (!m) {
    const c = {hdb: HM.kindColor('hdb'), pvt: HM.kindColor('condo'), land: HM.kindColor('landed')};
    fn = h => c[h.grp];
    $('#legend').innerHTML = `<h5>Home type</h5><div class="cat"><span><i style="background:${c.hdb}"></i>HDB</span><span><i style="background:${c.pvt}"></i>Condo, EC, apartment</span><span><i style="background:${c.land}"></i>Landed</span></div>`;
  } else {
    const vals = HM.homes.map(m.get).filter(v => v != null && isFinite(v));
    const q = quantiles(vals, 5), pal = m.invert ? seq.slice().reverse() : seq;
    fn = h => { const v = m.get(h); if (v == null) return none; let b = 0; while (b < 4 && v > q[b]) b++; return pal[b]; };
    const lo = vals.length ? Math.min(...vals) : 0, hi = vals.length ? Math.max(...vals) : 0;
    $('#legend').innerHTML = `<h5>${m.label}</h5><div class="bins">${pal.map(c => `<span style="background:${c}"></span>`).join('')}</div><div class="bl"><span>${m.f(lo)}</span><span>${q.length ? m.f(q[1]) + '–' + m.f(q[2]) : ''}</span><span>${m.f(hi)}</span></div>`;
  }
  HM.colorOf = fn;
  HM.layer && HM.layer.recolor();
  if (!$('#pane-results').hidden) renderResults();
}
HM.recolor = recolor;

/* ---------- map */
const TILE = t => `https://www.onemap.gov.sg/maps/tiles/${t}/{z}/{x}/{y}.png`;
const ATTR = '<img src="https://www.onemap.gov.sg/web-assets/images/logo/om_logo.png" style="height:14px;width:14px;vertical-align:-2px"> <a href="https://www.onemap.gov.sg/" target="_blank" rel="noopener">OneMap</a> © contributors | <a href="https://www.sla.gov.sg/" target="_blank" rel="noopener">Singapore Land Authority</a>';
function initMap() {
  const map = HM.map = L.map('map', {zoomControl: false, minZoom: 11, maxZoom: 19, maxBounds: [[1.13, 103.55], [1.50, 104.12]], maxBoundsViscosity: .8, zoomSnap: .25, attributionControl: true}).setView([1.3521, 103.8198], 12);
  L.control.zoom({position: 'topright'}).addTo(map);
  HM.tiles = L.tileLayer(TILE(theme() === 'dark' ? 'Night' : 'Grey'), {detectRetina: true, maxZoom: 19, minZoom: 11, attribution: ATTR}).addTo(map);
  HM.layer = new DotLayer().addTo(map);
  recolor();
  $('#locate').onclick = () => HM.fitResults();
}
HM.fitResults = function () {
  const pts = HM.filtered.filter(h => h.lat); if (!pts.length) return;
  if (pts.length > 3000) return HM.map.flyTo([1.3521, 103.8198], 12, {duration: .8});
  const b = L.latLngBounds(pts.map(h => [h.lat, h.lng]));
  HM.map.flyToBounds(b.pad(.15), {duration: reduce ? 0 : .9, maxZoom: 16, paddingBottomRight: [$('#detail').classList.contains('open') ? 440 : 0, 0]});
};

/* Canvas dot layer: fast for 16k+ points, animated entry/exit, hover + click hit testing. */
const DotLayer = L.Layer.extend({
  onAdd(map) {
    this._map = map; const c = this._c = L.DomUtil.create('canvas', 'dots');
    Object.assign(c.style, {position: 'absolute', left: 0, top: 0, pointerEvents: 'none', zIndex: 450});
    map.getContainer().appendChild(c);
    this.vis = new Float32Array(HM.homes.length); this.target = new Uint8Array(HM.homes.length); this.cols = new Array(HM.homes.length);
    this._resize(); map.on('move zoom resize viewreset', this._redraw, this); map.on('resize', this._resize, this);
    map.on('mousemove', this._hover, this); map.on('click', this._click, this); map.on('mouseout', () => this._tip(null));
    this.pulse = 0; return this;
  },
  onRemove(map) { this._c.remove(); map.off('move zoom resize viewreset', this._redraw, this); },
  _resize() { const s = this._map.getSize(), d = window.devicePixelRatio || 1; this._c.width = s.x * d; this._c.height = s.y * d; this._c.style.width = s.x + 'px'; this._c.style.height = s.y + 'px'; this._d = d; this._redraw(); },
  setVisible(set, first) {
    const H = HM.homes; let delay = 0;
    for (let i = 0; i < H.length; i++) this.target[i] = set.has(i) ? 1 : 0;
    if (first && !reduce) { this.vis.fill(0); this.stagger = performance.now(); }
    this._animate();
  },
  recolor() { for (const h of HM.homes) this.cols[h.i] = HM.colorOf(h); this._redraw(); },
  _animate() {
    cancelAnimationFrame(this._raf);
    const step = () => {
      let moving = false; const now = performance.now(), st = this.stagger;
      for (let i = 0; i < this.vis.length; i++) {
        const t = this.target[i], v = this.vis[i];
        if (v === t) continue;
        if (st && t) { const h = HM.homes[i], dd = Math.hypot(h.lat - 1.3521, (h.lng - 103.8198) * .9); if (now - st < dd * 5000) { moving = true; continue; } }
        const nv = reduce ? t : v + (t - v) * .18; this.vis[i] = Math.abs(nv - t) < .02 ? t : nv; moving = true;
      }
      this._redraw();
      if (moving) this._raf = requestAnimationFrame(step); else this.stagger = 0;
    };
    step();
  },
  _r() { const z = this._map.getZoom(); return z < 12 ? 2.4 : z < 13 ? 3 : z < 14 ? 4 : z < 15 ? 5.5 : z < 16 ? 7 : 8.5; },
  _redraw() {
    if (!this._c) return;
    const m = this._map, ctx = this._c.getContext('2d'), d = this._d, s = m.getSize();
    ctx.setTransform(d, 0, 0, d, 0, 0); ctx.clearRect(0, 0, s.x, s.y);
    const R = this._r(), ring = theme() === 'dark' ? 'rgba(0,0,0,.55)' : 'rgba(255,255,255,.9)', H = HM.homes, b = m.getBounds().pad(.05);
    const pts = this._pts = [];
    const order = HM.sortOrder || (HM.sortOrder = H.map(h => h.i).sort((a, b) => (H[a].grp === 'hdb') - (H[b].grp === 'hdb')).reverse());
    for (const i of order) {
      const v = this.vis[i]; if (v < .02) continue; const h = H[i]; if (!h.lat || !b.contains([h.lat, h.lng])) continue;
      const p = m.latLngToContainerPoint([h.lat, h.lng]), r = R * (.3 + .7 * v);
      ctx.globalAlpha = v; ctx.beginPath(); ctx.arc(p.x, p.y, r + (R > 3 ? 1.5 : 1), 0, 6.283); ctx.fillStyle = ring; ctx.fill();
      ctx.beginPath(); ctx.arc(p.x, p.y, r, 0, 6.283); ctx.fillStyle = this.cols[i] || '#888'; ctx.fill();
      if (v > .5) pts.push([p.x, p.y, i]);
    }
    ctx.globalAlpha = 1;
    const hl = (h, col, w) => { if (!h || !h.lat) return; const p = m.latLngToContainerPoint([h.lat, h.lng]); ctx.beginPath(); ctx.arc(p.x, p.y, R + 5, 0, 6.283); ctx.lineWidth = w; ctx.strokeStyle = col; ctx.stroke(); };
    if (HM.match) for (const i of HM.match) if (this.vis[i] > .5) hl(H[i], css('--blue'), 1.5);
    if (this.hov != null) hl(H[this.hov], css('--ink'), 2);
    if (HM.sel) { const p = m.latLngToContainerPoint([HM.sel.lat, HM.sel.lng]), k = (performance.now() % 1600) / 1600;
      ctx.beginPath(); ctx.arc(p.x, p.y, R + 4 + k * 22, 0, 6.283); ctx.strokeStyle = css('--blue'); ctx.globalAlpha = 1 - k; ctx.lineWidth = 2.5; ctx.stroke(); ctx.globalAlpha = 1;
      ctx.beginPath(); ctx.arc(p.x, p.y, R + 4, 0, 6.283); ctx.lineWidth = 3; ctx.stroke(); }
  },
  pick(pt) {
    let best = null, bd = Math.max(10, this._r() + 6); bd *= bd;
    for (const [x, y, i] of this._pts || []) { const dd = (x - pt.x) ** 2 + (y - pt.y) ** 2; if (dd < bd) { bd = dd; best = i; } }
    return best;
  },
  _hover(e) { const i = this.pick(e.containerPoint); if (i !== this.hov) { this.hov = i; this._redraw(); } this._map.getContainer().style.cursor = i != null ? 'pointer' : ''; this._tip(i, e.containerPoint); },
  _tip(i, p) {
    const t = $('#tip'); if (i == null) { t.hidden = true; if (this.hov != null) { this.hov = null; this._redraw(); } return; }
    const h = HM.homes[i]; t.hidden = false; t.style.left = p.x + 'px'; t.style.top = p.y + 'px';
    const m = METRIC[HM.colorBy], extra = m && m.get(h) != null ? ` · ${m.f(m.get(h))}` : '';
    t.innerHTML = `<b>${fmt.esc(h.name)}</b><small>${KIND[h.kind]?.label || ''} · ${h.psf_med ? fmt.psf(h.psf_med) + ' psf' : 'no recent sales'}${extra}</small>`;
  },
  _click(e) { const i = this.pick(e.containerPoint); if (i != null) HM.select(HM.homes[i]); },
});
(function pulseLoop() { if (HM.sel && HM.layer && !reduce) HM.layer._redraw(); setTimeout(() => requestAnimationFrame(pulseLoop), 40); })();

/* ---------- selection */
HM.select = function (h, opts = {}) {
  HM.sel = h; HM.showDetail(h); $('#side').classList.remove('open');
  if (!opts.nofly && h.lat) {
    const z = Math.max(HM.map.getZoom(), 15.5), m = HM.map, open = innerWidth > 820;
    const p = m.project([h.lat, h.lng], z).add([open ? 220 : 0, open ? 0 : innerHeight * .25]);
    m.flyTo(m.unproject(p, z), z, {duration: reduce ? 0 : 1.1});
  }
  HM.layer._redraw();
  document.dispatchEvent(new CustomEvent('homee:select', {detail: h}));
};
$('#dclose').onclick = () => { $('#detail').classList.remove('open'); HM.sel = null; HM.layer._redraw(); };
HM.findHome = function (name) {
  if (!name) return null; const n = String(name).toLowerCase().trim();
  return HM.homes.find(h => h.name.toLowerCase() === n) || HM.homes.find(h => h.name.toLowerCase().startsWith(n)) || HM.homes.find(h => h.key.includes(n));
};

/* ---------- results list */
const SORT = {score: [h => h.score, -1], psf_asc: [h => h.psf_med, 1], psf_desc: [h => h.psf_med, -1], price_asc: [h => h.price_med, 1], yield: [h => h.yield_pct, -1], ret: [h => h.ann_ret_pct, -1], mrt: [h => h.mrt_m, 1], recent: [h => h.last_ym, -1], tx: [h => h.tx24, -1]};
HM.resN = 60;
function renderResults() {
  const [g, dir] = SORT[$('#sort').value];
  const list = HM.filtered.filter(h => g(h) != null).sort((a, b) => (g(a) - g(b)) * dir).concat(HM.filtered.filter(h => g(h) == null));
  const shown = list.slice(0, HM.resN);
  $('#results').innerHTML = shown.map((h, k) => `<li data-i="${h.i}" style="animation-delay:${Math.min(k, 20) * 18}ms"><i style="background:${HM.colorOf(h)}"></i><div><b>${fmt.esc(h.name)}</b><small>${KIND[h.kind]?.label} · ${fmt.esc(title2(h.pa || h.town || ''))}${h.mrt_m != null ? ' · ' + fmt.m(h.mrt_m) + ' to MRT' : ''}</small></div><div class="num">${h.psf_med ? fmt.psf(h.psf_med) + '<small> psf</small>' : '<small>no recent sales</small>'}<br><small>${h.price_med ? fmt.money(h.price_med) : ''}</small></div></li>`).join('') || '<li class="empty">No homes match. Try loosening a filter.</li>';
  $('#more').hidden = list.length <= HM.resN;
}
const title2 = HM.title = s => String(s).toLowerCase().replace(/(^|[ -/])\w/g, c => c.toUpperCase());
$('#results').onclick = e => { const li = e.target.closest('li[data-i]'); if (li) HM.select(HM.homes[+li.dataset.i]); };

/* ---------- search */
(function search() {
  const q = $('#q'), box = $('#sugg'); let items = [], on = -1;
  const draw = () => { box.innerHTML = items.map((it, k) => `<button class="${k === on ? 'on' : ''}" data-k="${k}"><i style="width:9px;height:9px;border-radius:50%;background:${it.c};display:inline-block"></i>${fmt.esc(it.t)}<small>${fmt.esc(it.s)}</small></button>`).join(''); box.hidden = !items.length; };
  q.oninput = () => {
    const v = q.value.trim().toLowerCase(); on = -1;
    if (v.length < 2) { items = []; return draw(); }
    const res = [], seen = new Set();
    const areas = [...new Set(HM.homes.map(h => h.pa).filter(Boolean))].filter(a => a.toLowerCase().includes(v)).slice(0, 2);
    areas.forEach(a => res.push({t: title2(a), s: 'Planning area', c: css('--mute'), go: () => HM.setFilters({pa: a})}));
    const mrts = [...new Set(HM.homes.map(h => h.mrt).filter(Boolean))].filter(m => m.toLowerCase().includes(v)).slice(0, 2);
    mrts.forEach(m => res.push({t: m, s: 'Homes near this MRT', c: css('--mute'), go: () => { HM.match = new Set(HM.homes.filter(h => h.mrt === m && h.mrt_m <= 800).map(h => h.i)); HM.showMatch(`Within 800 m of ${m}`); }}));
    for (const h of HM.homes) { if (res.length >= 9) break; if (h.key.includes(v) && !seen.has(h.name)) { seen.add(h.name); res.push({t: h.name, s: `${KIND[h.kind]?.label} · ${title2(h.pa || h.town || '')}`, c: HM.colorOf(h), go: () => HM.select(h)}); } }
    items = res; draw();
  };
  q.onkeydown = e => {
    if (e.key === 'ArrowDown') { on = Math.min(items.length - 1, on + 1); draw(); e.preventDefault(); }
    else if (e.key === 'ArrowUp') { on = Math.max(0, on - 1); draw(); e.preventDefault(); }
    else if (e.key === 'Enter' && items.length) { pickIt(items[Math.max(0, on)]); }
    else if (e.key === 'Escape') { items = []; draw(); }
  };
  const pickIt = it => { it.go(); q.value = ''; items = []; draw(); q.blur(); };
  box.onclick = e => { const b = e.target.closest('button'); if (b) pickIt(items[+b.dataset.k]); };
  document.addEventListener('click', e => { if (!e.target.closest('.search')) { items = []; draw(); } });
})();
HM.showMatch = function (txt) {
  $('#matchbar').hidden = !HM.match; $('#matchtxt').textContent = txt || '';
  apply(); HM.fitResults();
};
$('#matchclear').onclick = () => { HM.match = null; $('#matchbar').hidden = true; apply(); };

/* ---------- compare */
HM.toggleCompare = function (h) {
  const k = HM.cmp.indexOf(h); if (k >= 0) HM.cmp.splice(k, 1); else { if (HM.personal && !HM.personal.canCompare(HM.cmp.length)) return HM.personal.require('cmp', () => HM.toggleCompare(h)); if (HM.cmp.length >= 4) HM.cmp.shift(); HM.cmp.push(h); }
  drawTray(); document.dispatchEvent(new Event('homee:cmp'));
};
function drawTray() {
  $('#tray').hidden = !HM.cmp.length;
  $('#traylist').innerHTML = HM.cmp.map((h, k) => `<span><em>${fmt.esc(h.name)}</em><button data-k="${k}" aria-label="Remove">×</button></span>`).join('');
  $('#cmpgo').disabled = HM.cmp.length < 2;
}
$('#traylist').onclick = e => { const b = e.target.closest('button'); if (b) { HM.cmp.splice(+b.dataset.k, 1); drawTray(); document.dispatchEvent(new Event('homee:cmp')); } };
$('#cmpgo').onclick = () => {
  const H = HM.cmp, rows = [
    ['Type', h => KIND[h.kind]?.long], ['Area', h => title2(h.pa || '')], ['Tenure', h => h.left === 999 ? 'Freehold / 999' : (h.tenure || '') + '-yr from ' + (h.lease_start || '?')],
    ['Lease left', h => h.left === 999 ? '–' : h.left + ' yrs', h => h.left, 1], ['Price per sq ft', h => fmt.psf(h.psf_med), h => h.psf_med, -1], ['Typical price', h => fmt.money(h.price_med), h => h.price_med, -1],
    ['Sales, last 2 years', h => fmt.n(h.tx24), h => h.tx24, 1], ['Rental yield', h => fmt.pct(h.yield_pct), h => h.yield_pct, 1], ['Resales that made money', h => fmt.pct(h.profit_pct, 0), h => h.profit_pct, 1],
    ['Annual return', h => fmt.pct(h.ann_ret_pct), h => h.ann_ret_pct, 1], ['Homee score', h => h.score != null ? h.score.toFixed(1) : '–', h => h.score, 1],
    ['Nearest MRT', h => `${h.mrt || '–'} (${fmt.m(h.mrt_m)})`, h => h.mrt_m, -1], ['Primary schools ≤ 1 km', h => fmt.n(h.sch_1k), h => h.sch_1k, 1],
    ['Hawker centre', h => fmt.m(h.hawker_m), h => h.hawker_m, -1], ['Supermarket', h => fmt.m(h.super_m), h => h.super_m, -1], ['Mall', h => fmt.m(h.mall_m), h => h.mall_m, -1], ['Park', h => fmt.m(h.park_m), h => h.park_m, -1]];
  $('#cmpbody').innerHTML = `<table class="cmp"><thead><tr><th></th>${H.map(h => `<th><span class="kind"><i style="background:${HM.kindColor(h.kind)}"></i>${KIND[h.kind]?.label}</span><br>${fmt.esc(h.name)}</th>`).join('')}</tr></thead><tbody>${rows.map(([l, f, g, dir]) => {
    let best = -1; if (g) { const vs = H.map(g); const ok = vs.filter(v => v != null); if (ok.length > 1 && new Set(ok).size > 1) { const t = dir > 0 ? Math.max(...ok) : Math.min(...ok); best = vs.indexOf(t); } }
    return `<tr><th>${l}</th>${H.map((h, k) => `<td class="${k === best ? 'best' : ''}">${fmt.esc(f(h) ?? '–')}</td>`).join('')}</tr>`; }).join('')}</tbody></table>`;
  $('#cmp').hidden = false;
};
document.addEventListener('click', e => { if (e.target.matches('[data-close]') || e.target.classList.contains('modal')) e.target.closest('.modal').hidden = true; });
document.addEventListener('keydown', e => { if (e.key === 'Escape') $$('.modal').forEach(m => m.hidden = true); });

/* ---------- area + school layers */
function toggleAreas(on) {
  if (HM.areaLayer) { HM.map.removeLayer(HM.areaLayer); HM.areaLayer = null; }
  if (!on) return; if (!HM.areas) { $('#l-areas').checked = false; return alert0('Planning area shapes are not loaded yet.'); }
  HM.areaLayer = L.geoJSON(HM.areas, {style: () => ({weight: 1, color: css('--mute'), fillOpacity: 0}), onEachFeature: (f, l) => {
    const n = f.properties.name || f.properties.PLN_AREA_N || '';
    l.on('click', () => HM.setFilters({pa: n})); l.on('mouseover', () => l.setStyle({weight: 2.5, color: css('--ink')})); l.on('mouseout', () => l.setStyle({weight: 1, color: css('--mute')}));
  }}).addTo(HM.map);
  HM.areaLayer.bringToBack(); shadeAreas();
}
function shadeAreas() {
  const by = {}; for (const h of HM.filtered) if (h.pa && h.psf_med) (by[h.pa] ||= []).push(h.psf_med);
  const med = a => { a.sort((x, y) => x - y); return a[a.length >> 1]; }, vals = {};
  for (const k in by) vals[k] = med(by[k]);
  const q = quantiles(Object.values(vals), 5), seq = ['--s1', '--s2', '--s3', '--s4', '--s5'].map(css);
  HM.areaLayer.eachLayer(l => { const n = (l.feature.properties.name || '').toUpperCase(), v = vals[n];
    let b = 0; if (v != null) while (b < 4 && v > q[b]) b++;
    l.setStyle({fillColor: v == null ? 'transparent' : seq[b], fillOpacity: v == null ? 0 : .28});
    l.unbindTooltip(); l.bindTooltip(`<b>${fmt.esc(title2(n))}</b><br>${v ? fmt.psf(v) + ' psf typical' : 'no recent sales in view'} · ${(by[n] || []).length} homes`, {sticky: true});
  });
}
function toggleSchools(on) {
  if (HM.schLayer) { HM.map.removeLayer(HM.schLayer); HM.schLayer = null; }
  if (!on) return;
  const pop = HM.schools.filter(s => s.lat && HM.popular.has(normSch(s.name)));
  HM.schLayer = L.layerGroup(pop.map(s => {
    const mk = L.circleMarker([s.lat, s.lng], {radius: 7, color: '#fff', weight: 2, fillColor: '#6a4ce2', fillOpacity: 1}).bindTooltip(`<b>${fmt.esc(s.name)}</b><br>Popular primary school${s.ratio ? ' · ballot ratio ' + s.ratio : ''}`);
    let ring; mk.on('mouseover', () => { ring = L.circle([s.lat, s.lng], {radius: 1000, color: '#6a4ce2', weight: 1.5, dashArray: '4 6', fillOpacity: .05}).addTo(HM.map); });
    mk.on('mouseout', () => ring && HM.map.removeLayer(ring));
    mk.on('click', () => { HM.setFilters({school: s.name}); });
    return mk;
  })).addTo(HM.map);
}
function alert0(t) { const m = $('#meicap'); m.textContent = t; m.hidden = false; setTimeout(() => m.hidden = true, 3500); }
HM.toast = alert0;

/* ---------- theme + mobile */
function theme() { return document.documentElement.dataset.theme || 'light'; }
(function () {
  const saved = localStorage.getItem('homee-theme') || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
  document.documentElement.dataset.theme = saved;
  $('#theme').onclick = () => { const t = theme() === 'dark' ? 'light' : 'dark'; document.documentElement.dataset.theme = t; localStorage.setItem('homee-theme', t); HM.tiles.setUrl(TILE(t === 'dark' ? 'Night' : 'Grey')); recolor(); if (HM.sel) HM.showDetail(HM.sel, true); };
  $('#fbtn').onclick = () => $('#side').classList.toggle('open');
  $('#logo').onclick = e => { e.preventDefault(); HM.setFilters({}, true); $('#detail').classList.remove('open'); HM.sel = null; };
})();

load().catch(e => { $('#bootmsg').textContent = 'Could not load property data (' + e.message + ').'; console.error(e); });
