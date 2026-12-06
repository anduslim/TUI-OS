/* Homee plan: the personalised funnel. Profile -> money -> wants -> affordability + matches -> WhatsApp hand-off. */
'use strict';
(function () {
const {fmt, KIND, $} = HM;
const DEF = {verified_on: '2026-12-04', bsd_residential: {tiers: [[180000, .01], [180000, .02], [640000, .03], [500000, .04], [1500000, .05], [null, .06]]},
  absd: {rates: {sc: [0, .2, .3], pr: [.05, .3, .35], foreigner: [.6, .6, .6]}},
  ltv: {by_outstanding_loans: [{loans: 0, ltv: .75, ltv_lower: .55, min_cash: .05, min_cash_lower: .1}, {loans: 1, ltv: .45, ltv_lower: .25, min_cash: .25, min_cash_lower: .25}, {loans: 2, ltv: .35, ltv_lower: .15, min_cash: .25, min_cash_lower: .25}], tenure_threshold_years: {private: 30, ec: 30, hdb: 25}, max_tenure_years: {private: 35, ec: 35, hdb: 30}},
  tdsr: {limit: .55, medium_term_rate_floor_residential: .04}, msr: {limit: .3}, hdb_loan: {ltv: .75, rate: .026, assessment_rate_floor: .03, max_tenure_years: 25},
  default_interest_rate: .03, fees_estimate: {legal_and_valuation: {private: 3500, ec: 3500, hdb: 2500}}, maintenance_estimate: {monthly_range: {private: [300, 600], ec: [250, 450], hdb: [60, 120]}}};
const R = () => { const r = HM.rates || {}; return (r.absd?.rates && r.bsd_residential?.tiers && r.ltv?.by_outstanding_loans && r.tdsr && r.hdb_loan) ? Object.assign({}, DEF, r) : DEF; };

const P = {buyers: 1, res: ['sc', 'sc'], age: [32, 32], owned: 0, loans: 0, inc: [0, 0], debt: 0, cash: 0, cpf: 0, want: 'any', regions: new Set(), must: new Set(), ft: '', when: '3-6 months', name: '', phone: '', consent: false};
let step = 0, ctx = {}, result = null;
const STEPS = ['About you', 'Your money', 'What you want', 'Your plan', 'Go personal'];

HM.plan = {open(o = {}) {
  ctx = o; step = 0;
  if (o.home) { const h = o.home; P.want = h.grp === 'hdb' ? 'hdb' : h.grp === 'land' ? 'landed' : h.kind === 'ec' ? 'ec' : 'private'; if (h.region) P.regions = new Set([h.region]); }
  $('#plan').hidden = false; draw();
}};
$('#planbtn').onclick = () => HM.plan.open({});
$('#pback').onclick = () => { if (step > 0) { step--; draw(); } };
$('#pnext').onclick = () => {
  if (!read()) return;
  if (step === 4) return submit();
  if (step === 3 && !result) return;
  step++; draw();
};

const seg = (name, opts, val) => `<div class="chips" data-seg="${name}">${opts.map(([v, l]) => `<button type="button" class="chip ${String(val) === String(v) ? 'on' : ''}" data-v="${v}">${l}</button>`).join('')}</div>`;
const multi = (name, opts, set) => `<div class="chips" data-multi="${name}">${opts.map(([v, l]) => `<button type="button" class="chip ${set.has(v) ? 'on' : ''}" data-v="${fmt.esc(v)}">${l}</button>`).join('')}</div>`;
const money = (id, v, ph) => `<div class="money"><input id="${id}" inputmode="numeric" value="${v ? Math.round(v).toLocaleString('en-SG') : ''}" placeholder="${ph || '0'}"></div>`;
const num = id => +String($('#' + id)?.value || '').replace(/[^\d.]/g, '') || 0;

function draw() {
  $('#psteps').innerHTML = STEPS.map((s, i) => `<i class="${i <= step ? 'on' : ''}" title="${s}"><b></b></i>`).join('');
  $('#pback').style.visibility = step ? 'visible' : 'hidden';
  $('#pnext').hidden = false; $('#pnext').textContent = step === 3 ? 'Make it personal' : step === 4 ? 'Send to my WhatsApp' : 'Next';
  $('#pnext').classList.toggle('wa', step === 4);
  const b = $('#pbody');
  if (step === 0) b.innerHTML = `<div class="pstep"><h2>Let's plan your next home.</h2><p>A few quick questions. Your answers stay with Homee, and nothing is shared until you choose to.</p>
    <div class="q"><span>Who's buying?</span>${seg('buyers', [[1, 'Just me'], [2, 'Two of us']], P.buyers)}</div>
    ${[0, 1].slice(0, P.buyers).map(i => `<div class="q"><span>${P.buyers > 1 ? 'Buyer ' + (i + 1) : 'You'}</span><div class="row2">${'<select id="res' + i + '"><option value="sc">Singapore citizen</option><option value="pr">Permanent resident</option><option value="foreigner">Foreigner</option></select>'}<input id="age${i}" type="number" min="21" max="75" value="${P.age[i]}" aria-label="Age"></div><span class="hint">Residency and age</span></div>`).join('')}
    <div class="q"><span>Homes you (together) already own</span>${seg('owned', [[0, 'None'], [1, 'One'], [2, 'Two or more']], P.owned)}</div>
    <div class="q"><span>Home loans still running</span>${seg('loans', [[0, 'None'], [1, 'One'], [2, 'Two or more']], P.loans)}</div></div>`;
  if (step === 1) b.innerHTML = `<div class="pstep"><h2>Your money.</h2><p>Rough numbers are fine. We use them to work out the loan and the cash you'd need.</p>
    ${[0, 1].slice(0, P.buyers).map(i => `<div class="q"><label for="inc${i}">${P.buyers > 1 ? 'Buyer ' + (i + 1) + ' monthly' : 'Monthly'} income <span class="hint">(before CPF)</span></label>${money('inc' + i, P.inc[i], '6,000')}</div>`).join('')}
    <div class="q"><label for="debt">Other monthly loan repayments <span class="hint">(car, student, credit)</span></label>${money('debt', P.debt)}</div>
    <div class="row2"><div class="q"><label for="cash">Cash savings for the home</label>${money('cash', P.cash, '100,000')}</div><div class="q"><label for="cpf">CPF Ordinary Account</label>${money('cpf', P.cpf, '80,000')}</div></div></div>`;
  if (step === 2) {
    const fts = ['3 ROOM', '4 ROOM', '5 ROOM', 'EXECUTIVE'];
    b.innerHTML = `<div class="pstep"><h2>What you're looking for.</h2><p>Pick what matters. You can change it any time.</p>
    <div class="q"><span>Type of home</span>${seg('want', [['any', 'Open to all'], ['hdb', 'HDB resale'], ['ec', 'Executive condo'], ['private', 'Condo or apartment'], ['landed', 'Landed']], P.want)}</div>
    ${P.want === 'hdb' ? `<div class="q"><span>Flat size, at least</span>${seg('ft', [['', 'Any'], ...fts.map(f => [f, HM.title(f).replace(' Room', '-room')])], P.ft)}</div>` : ''}
    <div class="q"><span>Where</span>${multi('regions', [...new Set(HM.homes.map(h => h.region).filter(Boolean))].sort().map(r => [r, HM.title(r.replace(/ REGION/i, ''))]), P.regions)}</div>
    <div class="q"><span>Must-haves</span>${multi('must', [['mrt', 'MRT within 500 m'], ['popsch', 'Popular primary within 1 km'], ['hawker', 'Hawker centre nearby'], ['mall', 'Mall within 1 km'], ['park', 'Park nearby'], ['fh', 'Freehold']], P.must)}</div>
    <div class="q"><label for="when">When do you want to move?</label><select id="when">${['Within 3 months', '3-6 months', '6-12 months', 'Just exploring'].map(w => `<option ${w === P.when ? 'selected' : ''}>${w}</option>`).join('')}</select></div></div>`;
  }
  if (step === 3) planStep(b);
  if (step === 4 && HM.personal?.on()) { const m = HM.personal.me(); P.name = P.name || m.name || ''; P.phone = P.phone || m.phone || ''; }
  if (step === 4) b.innerHTML = `<div class="pstep"><h2>Make it personal.</h2><p>Mei will keep watching the market for you on WhatsApp: new sales at homes on your shortlist, price moves, and a weekly digest. A licensed agent arranges viewings and handles the paperwork for a fixed fee.</p>
    <div class="q"><label for="pname">Your name</label><input id="pname" value="${fmt.esc(P.name)}" autocomplete="name"></div>
    <div class="q"><label for="pphone">WhatsApp number</label><input id="pphone" type="tel" value="${fmt.esc(P.phone)}" placeholder="+65 9123 4567" autocomplete="tel"></div>
    <label class="consent"><input type="checkbox" id="pconsent" ${P.consent ? 'checked' : ''}><span>I agree that Homee and its licensed partner agent may contact me on WhatsApp about my home search, and keep my answers for that purpose. I can ask for them to be deleted at any time.</span></label></div>`;
  if (step === 0) $('#res0').value = P.res[0]; if (step === 0 && P.buyers > 1) $('#res1').value = P.res[1];
  b.querySelectorAll('[data-seg]').forEach(g => g.onclick = e => { const c = e.target.closest('.chip'); if (!c) return; read(true); const k = g.dataset.seg; P[k] = /^\d+$/.test(c.dataset.v) ? +c.dataset.v : c.dataset.v; draw(); });
  b.querySelectorAll('[data-multi]').forEach(g => g.onclick = e => { const c = e.target.closest('.chip'); if (!c) return; const s = P[g.dataset.multi]; s.has(c.dataset.v) ? s.delete(c.dataset.v) : s.add(c.dataset.v); c.classList.toggle('on'); });
  b.querySelectorAll('.money input').forEach(i => i.oninput = () => { const v = i.value.replace(/[^\d]/g, ''); i.value = v ? (+v).toLocaleString('en-SG') : ''; });
}
function read(quiet) {
  if (step === 0) { for (let i = 0; i < P.buyers; i++) { P.res[i] = $('#res' + i).value; P.age[i] = Math.max(21, Math.min(75, +$('#age' + i).value || 30)); } }
  if (step === 1) { for (let i = 0; i < P.buyers; i++) P.inc[i] = num('inc' + i); P.debt = num('debt'); P.cash = num('cash'); P.cpf = num('cpf');
    if (!quiet && !P.inc.slice(0, P.buyers).some(Boolean)) { HM.toast('Add a monthly income so we can size the loan.'); return false; } }
  if (step === 2) P.when = $('#when').value;
  if (step === 4) { P.name = $('#pname').value.trim(); P.phone = $('#pphone').value.trim(); P.consent = $('#pconsent').checked;
    if (!quiet && (P.phone.replace(/\D/g, '').length < 8 || !P.consent)) { HM.toast('Add your WhatsApp number and tick the consent box.'); return false; } }
  return true;
}

/* ---------- maths */
function bsd(price) { let left = price, d = 0; for (const [band, rate] of R().bsd_residential.tiers) { const x = band == null ? left : Math.min(left, band); d += x * rate; left -= x; if (left <= 0) break; } return d; }
function absd(price) { const rs = R().absd.rates, k = Math.min(2, P.owned); return price * Math.max(...P.res.slice(0, P.buyers).map(r => (rs[r] || rs.sc)[k])); }
function pv(pmt, rate, years) { const r = rate / 12, n = years * 12; return r ? pmt * (1 - Math.pow(1 + r, -n)) / r : pmt * n; }
function pmt(loan, rate, years) { const r = rate / 12, n = years * 12; return r ? loan * r / (1 - Math.pow(1 + r, -n)) : loan / n; }
function afford(kind) {
  const r = R(), inc = P.inc.slice(0, P.buyers), income = inc.reduce((a, b) => a + b, 0);
  const age = income ? inc.reduce((a, v, i) => a + v * P.age[i], 0) / income : P.age[0];
  const cls = kind === 'hdb' ? 'hdb' : kind === 'ec' ? 'ec' : 'private';
  const hdbLoan = kind === 'hdb' && P.owned === 0 && P.loans === 0 && P.res.slice(0, P.buyers).includes('sc');
  let ltv, minCash, tenure, assess, actual, lender;
  if (hdbLoan) { const h = r.hdb_loan; ltv = h.ltv; minCash = 0; tenure = Math.max(5, Math.min(h.max_tenure_years, 65 - age)); assess = h.assessment_rate_floor; actual = h.rate; lender = 'HDB loan'; }
  else { const t = r.ltv.by_outstanding_loans[Math.min(2, P.loans)], thr = r.ltv.tenure_threshold_years[cls] || 30; tenure = Math.max(5, Math.min(thr, 65 - age)); ltv = t.ltv; minCash = t.min_cash; assess = Math.max(r.tdsr.medium_term_rate_floor_residential, r.default_interest_rate); actual = r.default_interest_rate; lender = 'bank loan'; }
  let cap = r.tdsr.limit * income - P.debt;
  if (cls === 'hdb' || cls === 'ec') cap = Math.min(cap, r.msr.limit * income);
  cap = Math.max(0, cap);
  const maxLoan = pv(cap, assess, tenure), fees = (r.fees_estimate.legal_and_valuation || {})[cls] || 3000;
  const fits = p => { const loan = Math.min(p * ltv, maxLoan), down = p - loan; return down + bsd(p) + absd(p) + fees <= P.cash + P.cpf && P.cash >= p * minCash; };
  let lo = 0, hi = 3e7; for (let k = 0; k < 50; k++) { const m = (lo + hi) / 2; fits(m) ? lo = m : hi = m; }
  const price = Math.floor(lo / 1000) * 1000, loan = Math.min(price * ltv, maxLoan), down = price - loan;
  const incomeLimited = price * ltv > maxLoan + 1;
  return {kind: cls, price, loan, down, bsd: bsd(price), absd: absd(price), fees, monthly: pmt(loan, actual, tenure), tenure: Math.round(tenure), actual, cap, lender, income, minCashAmt: price * minCash, limit: incomeLimited ? 'income' : 'savings',
    maint: (r.maintenance_estimate.monthly_range || {})[cls]};
}

/* ---------- results step */
function planStep(b) {
  const kinds = P.want === 'any' ? ['hdb', 'private'] : [P.want === 'landed' ? 'private' : P.want];
  const res = kinds.map(afford), main = res.find(x => x.price) || res[0]; result = main;
  const kindSet = P.want === 'hdb' ? ['hdb'] : P.want === 'ec' ? ['ec'] : P.want === 'private' ? ['condo', 'apt'] : P.want === 'landed' ? ['landed'] : null;
  const maxP = Math.max(...res.map(x => x.price));
  const f = {reset: true, maxPrice: maxP, minPrice: maxP * .45};
  if (kindSet) f.kind = kindSet; if (P.regions.size) f.region = [...P.regions];
  if (P.must.has('mrt')) f.mrt = 500; if (P.must.has('popsch')) f.popsch = true; if (P.must.has('fh')) f.tenure = ['freehold'];
  f.amen = ['hawker', 'mall', 'park'].filter(a => P.must.has(a)); if (P.ft) f.ft = [P.ft]; f.traded = true;
  HM.match = null; $('#matchbar').hidden = true; HM.setFilters(f, true);
  const fit = h => (h.score ?? 2.5) + (h.mrt_m != null ? Math.max(0, 1 - h.mrt_m / 1000) : 0) + (h.yield_pct ?? 3) / 4 + (1 - (h.price_med || maxP) / maxP);
  const short = HM.filtered.slice().sort((a, b) => fit(b) - fit(a)).slice(0, 8); result.short = short; result.count = HM.filtered.length; result.filters = HM.describeFilters();
  const homeFit = ctx.home ? (ctx.home.price_med ? (ctx.home.price_med <= maxP ? `Good news: typical prices at ${ctx.home.name} (${fmt.money(ctx.home.price_med)}) are within your budget.` : `Typical prices at ${ctx.home.name} (${fmt.money(ctx.home.price_med)}) are above this budget. The homes below are closer fits.`) : '') : '';
  const rr = R();
  b.innerHTML = `<div class="pstep"><h2>Here's your plan.</h2><p>${homeFit || 'Based on your answers, here is what you can comfortably buy.'}</p>
    ${res.map(x => `<div class="afford"><div class="hero"><span>${res.length > 1 ? (x.kind === 'hdb' ? 'HDB resale' : 'Condo or apartment') + ': ' : ''}You can buy up to</span><b data-to="${x.price}">${fmt.full(x.price)}</b><span>${x.limit === 'income' ? 'Your income sets the limit here.' : 'Your savings set the limit here.'}</span></div>
      <div><b>${fmt.money(x.loan)}</b><span>${x.lender}, ${x.tenure} years</span></div><div><b>${fmt.full(x.monthly)}</b><span>a month at ${(x.actual * 100).toFixed(1)}%</span></div><div><b>${fmt.money(x.down + x.bsd + x.absd + x.fees)}</b><span>cash + CPF upfront</span></div></div>
      <table class="brk"><tr><td>Downpayment</td><td>${fmt.full(x.down)}</td></tr>${x.minCashAmt ? `<tr><td>of which in cash</td><td>${fmt.full(x.minCashAmt)}</td></tr>` : ''}<tr><td>Buyer's stamp duty</td><td>${fmt.full(x.bsd)}</td></tr>${x.absd ? `<tr><td>Additional buyer's stamp duty</td><td>${fmt.full(x.absd)}</td></tr>` : ''}<tr><td>Legal and valuation (estimate)</td><td>${fmt.full(x.fees)}</td></tr>${x.maint ? `<tr><td>${x.kind === 'hdb' ? 'Conservancy charges' : 'Maintenance'} a month</td><td>S$${x.maint[0]}–${x.maint[1]}</td></tr>` : ''}</table>`).join('<div style="height:16px"></div>')}
    <h3 style="margin-top:22px">${result.count.toLocaleString()} homes fit you</h3><p class="empty" style="margin:4px 0 0">They're on the map now. Your best matches:</p>
    <div class="near matches">${short.map(h => `<button data-i="${h.i}"><i style="background:${HM.kindColor(h.kind)}"></i><span>${fmt.esc(h.name)}<br><small>${KIND[h.kind]?.label} · ${fmt.esc(HM.title(h.pa || ''))}${h.mrt_m != null ? ' · ' + fmt.m(h.mrt_m) + ' to MRT' : ''}</small></span><small>${fmt.money(h.price_med)}</small></button>`).join('') || '<p class="empty">Nothing fits every must-have. Try fewer must-haves or more areas.</p>'}</div>
    <p class="fine">Rules from IRAS, MAS and HDB, checked ${fmt.esc(rr.verified_on || '')}.</p></div>`;
  b.querySelector('.matches').onclick = e => { const x = e.target.closest('button[data-i]'); if (x) { $('#plan').hidden = true; HM.select(HM.homes[+x.dataset.i]); } };
  b.querySelectorAll('[data-to]').forEach(el => { const v = +el.dataset.to, t0 = performance.now(); const tick = t => { const k = Math.min(1, (t - t0) / 900), e2 = 1 - Math.pow(1 - k, 3); el.textContent = fmt.full(v * e2); if (k < 1) requestAnimationFrame(tick); }; requestAnimationFrame(tick); });
}

/* ---------- hand-off */
async function submit() {
  const r = result || {}, body = {name: P.name, phone: P.phone, consent: P.consent,
    profile: {buyers: P.buyers, residency: P.res.slice(0, P.buyers), ages: P.age.slice(0, P.buyers), homes_owned: P.owned, loans: P.loans, monthly_income: r.income, other_debt: P.debt, cash: P.cash, cpf_oa: P.cpf, want: P.want, regions: [...P.regions], must: [...P.must], flat: P.ft, timeline: P.when},
    plan: {max_price: r.price, loan: r.loan, monthly: Math.round(r.monthly || 0), tenure: r.tenure, lender: r.lender, filters: r.filters, matches: r.count, from_home: ctx.home?.name},
    shortlist: (r.short || []).map(h => h.name)};
  $('#pnext').disabled = true;
  try { const x = await fetch('api/lead', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body)}); if (!x.ok) throw new Error(await x.text()); }
  catch (e) { $('#pnext').disabled = false; return HM.toast("Couldn't save that just now. Please try again."); }
  $('#pnext').disabled = false; HM.personal?.remember(P.name, P.phone);
  const wa = String(HM.cfg.whatsapp || '').replace(/\D/g, '');
  const msg = `Hi, I'm ${P.name || 'a Homee user'}. I just made my Homee plan: budget up to ${fmt.full(r.price)}${P.want !== 'any' ? ', looking at ' + P.want : ''}${P.regions.size ? ' in the ' + [...P.regions].map(x => HM.title(x.replace(/ REGION/i, ''))).join('/') : ''}. Shortlist: ${(r.short || []).slice(0, 4).map(h => h.name).join(', ')}.`;
  $('#psteps').innerHTML = STEPS.map(() => '<i class="on"><b></b></i>').join('');
  $('#pbody').innerHTML = `<div class="pstep okbox"><div class="tick"><svg viewBox="0 0 24 24"><path d="M5 12.5 10 17l9-10"/></svg></div><h2>You're all set${P.name ? ', ' + fmt.esc(P.name.split(' ')[0]) : ''}.</h2><p style="color:var(--mute);margin:10px 0 18px">Mei will message you on WhatsApp with your plan and shortlist, then keep you posted. ${HM.cfg.agent_name ? fmt.esc(HM.cfg.agent_name) + ' will' : 'Our licensed agent will'} help with viewings when you're ready.</p>${wa ? `<a class="btn wa" href="https://wa.me/${wa}?text=${encodeURIComponent(msg)}" target="_blank" rel="noopener">Open WhatsApp now</a>` : ''}</div>`;
  $('#pnext').hidden = true; $('#pback').style.visibility = 'hidden';
}
})();
