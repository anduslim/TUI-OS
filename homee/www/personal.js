/* Homee Personal: free sign-up that unlocks the personal extras (estimates, WhatsApp alerts, unlimited Mei, bigger compare,
   a licensed agent). Also the first-visit welcome tour, styled like an app's "what's new" story over the live map. */
'use strict';
(function () {
const {fmt, $} = HM;
const KEY = 'homee-personal', TOUR = 'homee-tour-v1', WATCH = 'homee-watch', ASKS = 'homee-asks';
const FREE_ASKS = 5, FREE_CMP = 2;
const load = (k, d) => { try { return JSON.parse(localStorage.getItem(k)) ?? d; } catch { return d; } };
let me = load(KEY, null), watched = new Set(load(WATCH, []));
const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;

const PERKS = [
  ['est', 'Know what a unit is worth', 'An estimate for your exact size and floor, from real sales next door.'],
  ['watch', 'Price alerts on WhatsApp', 'Watch any home. When a unit sells, Mei tells you the price and how it compares.'],
  ['mei', 'Unlimited Mei, with voice', 'Ask as much as you like, by text or voice, about any home or area.'],
  ['cmp', 'Compare up to 4 homes', 'Side by side, with the best number in each row ticked.'],
  ['agent', 'A licensed agent when you\'re ready', 'Viewings, negotiation and paperwork for a fixed fee.'],
];
const ICON = {
  est: '<path d="M4 20h16M6 16l4-5 3 3 5-7"/>', watch: '<path d="M6 9a6 6 0 1 1 12 0c0 6 2.5 7.5 2.5 7.5h-17S6 15 6 9zM10 20a2 2 0 0 0 4 0"/>',
  mei: '<path d="M4 6h16v10H9l-5 4z"/>', cmp: '<path d="M4 5h6v14H4zM14 5h6v14h-6z"/>', agent: '<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>',
};
const pill = '<span class="pro">Personal</span>';

HM.personal = {
  on: () => !!me,
  me: () => me,
  require(reason, then) { if (me) return true; join(reason, then); return false; },
  // Mei: free questions before sign-up
  allowAsk() { if (me) return true; const n = +localStorage.getItem(ASKS) || 0; if (n < FREE_ASKS) { localStorage.setItem(ASKS, n + 1); return true; } join('mei'); return false; },
  asksLeft: () => me ? Infinity : Math.max(0, FREE_ASKS - (+localStorage.getItem(ASKS) || 0)),
  canCompare: n => !!me || n < FREE_CMP,
  watching: h => watched.has(h.name),
  toggleWatch,
  remember(name, phone) { if (!me && phone) { me = {name, phone, since: new Date().toISOString().slice(0, 10)}; save(); } },
  tour: () => tour(0),
};

/* ---------- top bar button */
const btn = document.createElement('button');
btn.className = 'probtn'; btn.id = 'probtn';
$('#planbtn').before(btn);
function paint() {
  btn.innerHTML = me ? `<svg viewBox="0 0 24 24"><path d="M5 12.5 10 17l9-10"/></svg><span>${fmt.esc((me.name || 'You').split(' ')[0])}</span>` : `<svg viewBox="0 0 24 24"><path d="M12 3l2.2 5.6L20 9l-4.5 3.8L17 19l-5-3.2L7 19l1.5-6.2L4 9l5.8-.4z"/></svg><span>Go Personal</span>`;
  btn.classList.toggle('on', !!me);
  document.documentElement.classList.toggle('is-personal', !!me);
}
btn.onclick = () => me ? account() : join('');
function save() { localStorage.setItem(KEY, JSON.stringify(me)); paint(); if (HM.sel) HM.showDetail(HM.sel, true); document.dispatchEvent(new Event('homee:personal')); }
paint();

/* ---------- join sheet */
const modal = document.createElement('div');
modal.className = 'modal'; modal.id = 'pro'; modal.hidden = true;
modal.innerHTML = '<div class="sheet prosheet"><button class="close" data-close>×</button><div id="probody"></div></div>';
document.body.appendChild(modal);
modal.onclick = e => { if (e.target === modal || e.target.closest('[data-close]')) modal.hidden = true; };
const WHY = {
  est: 'Get the estimate for your exact unit.', watch: 'Get a WhatsApp message when this home sells.', mei: `You've used your ${FREE_ASKS} free questions with Mei.`,
  cmp: `Compare more than ${FREE_CMP} homes side by side.`, agent: 'Talk to a licensed agent.',
};
let after = null;
function join(reason, then) {
  after = then || null;
  const ctx = HM.sel ? HM.sel.name : '';
  $('#probody').innerHTML = `
    <div class="prohero"><div class="proglow"></div><span class="pro big">Homee Personal</span><h2>${WHY[reason] ? fmt.esc(WHY[reason]) : 'Your home search, made personal.'}</h2><p>Free to join. Everything on the map stays free, and Personal adds:</p></div>
    <ul class="perks">${PERKS.map(([k, t, d], i) => `<li class="${k === reason ? 'hl' : ''}" style="animation-delay:${80 + i * 60}ms"><i><svg viewBox="0 0 24 24">${ICON[k]}</svg></i><div><b>${t}</b><span>${d}</span></div></li>`).join('')}</ul>
    <form id="proform" class="proform">
      <div class="row2"><div class="q"><label for="pjname">Your name</label><input id="pjname" autocomplete="name" required></div>
      <div class="q"><label for="pjphone">WhatsApp number</label><input id="pjphone" type="tel" autocomplete="tel" placeholder="+65 9123 4567" required></div></div>
      <div class="q"><span>I'm looking to</span><div class="chips" id="pjintent"><button type="button" class="chip on" data-v="buy">Buy</button><button type="button" class="chip" data-v="sell">Sell</button><button type="button" class="chip" data-v="both">Buy and sell</button><button type="button" class="chip" data-v="explore">Just exploring</button></div></div>
      <div class="toggles">
        <label class="tgl"><span><b>Price alerts</b><small>${ctx ? 'Starting with ' + fmt.esc(ctx) : 'For homes you watch'}</small></span><input type="checkbox" id="pjalerts" checked><i></i></label>
        <label class="tgl"><span><b>Weekly market digest</b><small>Sales and price moves in the areas you like</small></span><input type="checkbox" id="pjdigest" checked><i></i></label>
      </div>
      <label class="consent"><input type="checkbox" id="pjconsent"><span>I agree that Homee and its licensed partner agent may contact me on WhatsApp about my home search, and keep my details for that purpose. I can ask for them to be deleted at any time.</span></label>
      <button class="btn wide" type="submit" id="pjgo">Join Homee Personal, free</button>
    </form>`;
  modal.hidden = false;
  $('#pjintent').onclick = e => { const c = e.target.closest('.chip'); if (!c) return; $('#pjintent').querySelectorAll('.chip').forEach(x => x.classList.toggle('on', x === c)); };
  $('#proform').onsubmit = async e => {
    e.preventDefault();
    const name = $('#pjname').value.trim(), phone = $('#pjphone').value.trim(), consent = $('#pjconsent').checked;
    if (phone.replace(/\D/g, '').length < 8 || !consent) return HM.toast('Add your WhatsApp number and tick the consent box.');
    const alerts = $('#pjalerts').checked, watch = alerts && HM.sel ? [HM.sel.name] : [];
    const body = {source: 'personal', reason, name, phone, consent,
      prefs: {intent: $('#pjintent .chip.on')?.dataset.v, alerts, digest: $('#pjdigest').checked}, watch: [...new Set([...watched, ...watch])],
      shortlist: HM.cmp.map(h => h.name), filters: HM.describeFilters ? HM.describeFilters() : ''};
    $('#pjgo').disabled = true;
    try { const r = await fetch('api/lead', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body)}); if (!r.ok) throw 0; }
    catch { $('#pjgo').disabled = false; return HM.toast("Couldn't save that just now. Please try again."); }
    watch.forEach(n => watched.add(n)); localStorage.setItem(WATCH, JSON.stringify([...watched]));
    me = {name, phone, since: new Date().toISOString().slice(0, 10)}; save();
    welcome(name);
  };
  setTimeout(() => $('#pjname')?.focus(), 350);
}
function welcome(name) {
  $('#probody').innerHTML = `<div class="okbox"><div class="tick"><svg viewBox="0 0 24 24"><path d="M5 12.5 10 17l9-10"/></svg></div>
    <h2>Welcome to Personal${name ? ', ' + fmt.esc(name.split(' ')[0]) : ''}.</h2><p style="color:var(--mute);margin:10px 0 20px">Everything is unlocked. Mei will say hi on WhatsApp shortly.</p>
    <button class="btn" data-close>Start exploring</button></div>`;
  confetti();
  const go = after; after = null; if (go) setTimeout(go, 400);
}
function account() {
  const list = [...watched];
  const wa = String(HM.cfg.whatsapp || '').replace(/\D/g, '');
  $('#probody').innerHTML = `<div class="prohero"><span class="pro big">Homee Personal</span><h2>Hi ${fmt.esc((me.name || '').split(' ')[0] || 'there')}.</h2><p>Member since ${fmt.esc(me.since || '')}. Alerts go to ${fmt.esc(me.phone)}.</p></div>
    <h3 style="margin:8px 0">Homes you're watching</h3>
    <div class="near">${list.length ? list.map(n => `<button data-n="${fmt.esc(n)}"><i style="background:var(--blue)"></i><span>${fmt.esc(n)}</span><small>Watching</small></button>`).join('') : '<p class="empty">None yet. Open any home and tap "Watch price".</p>'}</div>
    <div class="pnav"><button class="btn ghost" id="pjplan">Get my home plan</button><span class="sp"></span>${wa ? `<a class="btn wa" target="_blank" rel="noopener" href="https://wa.me/${wa}?text=${encodeURIComponent(`Hi, I'm ${me.name || 'a Homee Personal member'}. I'd like to talk to an agent.`)}">Talk to our agent</a>` : ''}</div>
    <p class="fine"><button class="link" id="pjout">Sign out on this device</button></p>`;
  modal.hidden = false;
  modal.querySelector('.near').onclick = e => { const b = e.target.closest('button[data-n]'); if (b) { const h = HM.findHome(b.dataset.n); if (h) { modal.hidden = true; HM.select(h); } } };
  $('#pjplan').onclick = () => { modal.hidden = true; HM.plan.open({}); };
  $('#pjout').onclick = () => { me = null; localStorage.removeItem(KEY); save(); modal.hidden = true; };
}

/* ---------- watch a home */
async function toggleWatch(h, el) {
  if (!HM.personal.require('watch', () => watched.has(h.name) ? HM.toast(`Watching ${h.name}. Mei will WhatsApp you when a unit sells.`) : toggleWatch(h))) return;
  const on = !watched.has(h.name);
  on ? watched.add(h.name) : watched.delete(h.name);
  localStorage.setItem(WATCH, JSON.stringify([...watched]));
  if (el) { el.classList.toggle('on', on); el.querySelector('span').textContent = on ? 'Watching' : 'Watch price'; if (on) { el.classList.remove('ring'); void el.offsetWidth; el.classList.add('ring'); } }
  HM.toast(on ? `Watching ${h.name}. Mei will WhatsApp you when a unit sells.` : `Stopped watching ${h.name}.`);
  fetch('api/lead', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({source: on ? 'watch' : 'unwatch', name: me.name, phone: me.phone, consent: true, watch: [h.name]})}).catch(() => {});
}

/* ---------- confetti, small and quick */
function confetti() {
  if (reduce) return;
  const c = document.createElement('canvas'); c.className = 'confetti'; document.body.appendChild(c);
  const W = c.width = innerWidth, H = c.height = innerHeight, g = c.getContext('2d');
  const cols = ['#0071e3', '#5e5ce6', '#25d366', '#ff9f0a', '#ff375f'];
  const P = Array.from({length: 90}, () => ({x: W / 2, y: H * .42, vx: (Math.random() - .5) * 14, vy: -Math.random() * 12 - 4, r: Math.random() * 6 + 3, c: cols[Math.random() * 5 | 0], a: Math.random() * 6}));
  let t0 = performance.now();
  (function f(t) { const k = (t - t0) / 1000; g.clearRect(0, 0, W, H);
    P.forEach(p => { p.vy += .35; p.x += p.vx; p.y += p.vy; p.a += .2; g.save(); g.translate(p.x, p.y); g.rotate(p.a); g.fillStyle = p.c; g.globalAlpha = Math.max(0, 1 - k / 1.8); g.fillRect(-p.r / 2, -p.r / 4, p.r, p.r / 2); g.restore(); });
    k < 1.8 ? requestAnimationFrame(f) : c.remove(); })(t0);
}

/* ---------- first-visit tour, over the live map */
const T = document.createElement('div');
T.className = 'tour'; T.hidden = true;
document.body.appendChild(T);
const HELLO = ['Hello', '你好', 'Selamat datang', 'வணக்கம்'];
let ti = 0, helloT = 0, flyT = 0;
function sample() {
  const pool = HM.homes.filter(h => h.kind === 'condo' && h.price_med && h.mrt_m != null && h.mrt_m < 600 && h.tx24 > 10);
  return pool[(pool.length * .37) | 0] || HM.homes.find(h => h.price_med) || HM.homes[0];
}
function slides() {
  const h = sample(), n = HM.homes.length, lo = h.price_med * .95, hi = h.price_med * 1.05;
  return [
    {fly: [1.352, 103.82, 12], art: `<div class="hello" id="hello">${HELLO[0]}</div>`, t: '', d: 'Welcome to Homee. Every home in Singapore, on one map.', cta: 'Show me around'},
    {fly: [1.30, 103.85, 13], art: `<div class="art-count"><b data-n="${n}">0</b><span>homes, with prices from real sales</span><div class="kchips">${[['hdb', 'HDB'], ['condo', 'Condo'], ['ec', 'EC'], ['landed', 'Landed']].map(([k, l], i) => `<span style="animation-delay:${300 + i * 120}ms"><i style="background:${HM.kindColor(k)}"></i>${l}</span>`).join('')}</div></div>`, t: 'Every Home, One Map', d: 'Tap any dot for prices, trends, schools, MRT and what\'s nearby.'},
    {fly: [1.35, 103.94, 14], art: `<div class="art-chips">${['MRT within 5 min', 'Popular primary school', 'Under $1.5M', '99-year, 80+ years left', 'High rental yield', 'Freehold'].map((c, i) => `<span style="animation-delay:${i * 110}ms">${c}</span>`).join('')}</div>`, t: 'Filter Like You Mean It', d: 'Over twenty filters, from lease left to hawker centres. All free.'},
    {fly: [h.lat, h.lng, 16], pro: 1, art: `<div class="art-card"><small>${fmt.esc(h.name)} · about ${fmt.n(h.sqft_med || 1000)} sq ft, mid floor</small><b>${fmt.money(lo)} – ${fmt.money(hi)}</b><div class="rangebar"><i style="left:38%"></i><i style="left:62%"></i></div><small>from ${fmt.n(h.tx24 || 0)} sales in the last 2 years</small></div>`, t: 'Know What It\'s Worth', d: 'Pick a size and floor. We estimate it from real sales in the same building.'},
    {fly: [h.lat, h.lng, 17], pro: 1, art: `<div class="art-wa"><div class="wahead"><i></i><b>Mei · Homee</b><small>now</small></div><p>A unit at ${fmt.esc(h.name)} just sold for ${fmt.money(h.price_med * 0.97)}. That's about 3% under the typical price. Want the details?</p></div><label class="tgl solo"><span><b>Price alerts</b></span><input type="checkbox" checked disabled><i></i></label>`, t: 'Alerts on WhatsApp', d: 'Watch any home. When a unit sells, Mei tells you what it went for.'},
    {fly: [1.29, 103.85, 15], pro: 1, art: `<div class="art-mei"><img src="data/mei.png" alt=""><i class="wave"><b></b><b></b><b></b><b></b><b></b></i><p>"Condos under $1.5M near an MRT in the east? I found 38. Want the best value first?"</p></div>`, t: 'Mei, Your Home Guide', d: 'Unlimited questions, by text or voice, about any home or area.'},
    {fly: [1.35, 103.82, 12], pro: 1, art: `<div class="art-perks">${PERKS.map(([k, t2]) => `<span><i><svg viewBox="0 0 24 24">${ICON[k]}</svg></i>${t2}</span>`).join('')}</div>`, t: 'Homee Personal', d: 'All of this, plus a licensed agent when you\'re ready. Free to join.', cta: 'Join free', alt: 'Maybe later', last: 1},
  ];
}
let S = [];
function tour(i) {
  S = slides(); ti = i; T.hidden = false; document.documentElement.classList.add('touring'); HM.map?.invalidateSize(); render();
}
function render() {
  const s = S[ti];
  clearInterval(helloT); clearTimeout(flyT);
  T.innerHTML = `<button class="tclose" aria-label="Close"><svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6 6 18"/></svg></button>
    <div class="tfoot" key="${ti}"><div class="tart">${s.art}</div>
    ${s.t ? `<h2>${s.t}${s.pro ? ' ' + pill : ''}</h2>` : ''}<p>${s.d}</p>
    <div class="tbtns">${s.cta ? `<button class="btn tgo">${s.cta}</button>` : ''}${s.alt ? `<button class="btn ghost tlater">${s.alt}</button>` : ''}</div>
    <div class="tdots">${S.map((_, k) => `<i class="${k === ti ? 'on' : ''}" data-k="${k}"></i>`).join('')}</div></div>
    ${ti > 0 ? '<button class="tnav prev" aria-label="Back"><svg viewBox="0 0 24 24"><path d="m15 5-7 7 7 7"/></svg></button>' : ''}${!s.last ? '<button class="tnav next" aria-label="Next"><svg viewBox="0 0 24 24"><path d="m9 5 7 7-7 7"/></svg></button>' : ''}`;
  if (s.fly && HM.map) { HM.map.flyTo([s.fly[0], s.fly[1]], s.fly[2], {duration: reduce ? 0 : 2.4}); }
  if (ti === 0) { let k = 0; helloT = setInterval(() => { const el = $('#hello'); if (!el) return; el.classList.remove('in'); void el.offsetWidth; el.textContent = HELLO[++k % HELLO.length]; el.classList.add('in'); }, 1800); }
  const cnt = T.querySelector('[data-n]'); if (cnt) { const v = +cnt.dataset.n, t0 = performance.now(); const tick = t => { const k = Math.min(1, (t - t0) / 1200); cnt.textContent = Math.round(v * (1 - Math.pow(1 - k, 3))).toLocaleString(); if (k < 1) requestAnimationFrame(tick); }; requestAnimationFrame(tick); }
}
function end(joinNow) {
  clearInterval(helloT); T.hidden = true; document.documentElement.classList.remove('touring'); localStorage.setItem(TOUR, '1');
  HM.map?.invalidateSize(); if (HM.fitResults) HM.fitResults();
  if (joinNow) join('');
}
T.onclick = e => {
  if (e.target.closest('.tclose') || e.target.closest('.tlater')) return end(false);
  if (e.target.closest('.tgo')) return S[ti].last ? end(true) : (ti++, render());
  if (e.target.closest('.next')) { ti = Math.min(S.length - 1, ti + 1); return render(); }
  if (e.target.closest('.prev')) { ti = Math.max(0, ti - 1); return render(); }
  const d = e.target.closest('.tdots i'); if (d) { ti = +d.dataset.k; render(); }
};
document.addEventListener('keydown', e => { if (T.hidden) return; if (e.key === 'ArrowRight' && !S[ti].last) { ti++; render(); } else if (e.key === 'ArrowLeft' && ti) { ti--; render(); } else if (e.key === 'Escape') end(false); });
let sx = null; T.addEventListener('touchstart', e => sx = e.touches[0].clientX, {passive: true});
T.addEventListener('touchend', e => { if (sx == null) return; const dx = e.changedTouches[0].clientX - sx; sx = null; if (Math.abs(dx) < 50) return; if (dx < 0 && !S[ti].last) ti++; else if (dx > 0 && ti) ti--; else return; render(); });
document.addEventListener('homee:ready', () => { if (!localStorage.getItem(TOUR) && !location.hash.includes('h=') && !/[?&]notour/.test(location.search)) setTimeout(() => tour(0), 700); });
})();
