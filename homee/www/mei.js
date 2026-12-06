/* Mei: Homee's voice guide. Local Qwen4 via /api/chat, Kokoro voice via /api/tts, Whisper via /api/stt.
   She can drive the map by ending a reply with <action>{...}</action>. Without the LLM she falls back to a rule-based parser. */
'use strict';
(function () {
const {fmt, KIND, $} = HM;
const log = $('#log'), chat = $('#meichat'), cap = $('#meicap'), face = $('#meiface'), root = $('#mei');
let hist = [], busy = false, voiceOn = localStorage.getItem('homee-voice') !== 'off', llmOk = true, speechOk = true;
const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;

fetch('api/status').then(r => r.json()).then(s => { llmOk = !!s.llm; speechOk = !!s.speech; if (!speechOk) voiceOn = false; syncVoice(); face.classList.toggle('off', !llmOk); $('#meistatus').textContent = llmOk ? 'Homee guide · runs on Homee\'s own server' : 'Homee guide · quick answers mode'; }).catch(() => { llmOk = speechOk = false; syncVoice(); });

function syncVoice() { $('#voice').setAttribute('aria-pressed', voiceOn); }
$('#voice').onclick = () => { voiceOn = !voiceOn; localStorage.setItem('homee-voice', voiceOn ? 'on' : 'off'); syncVoice(); if (!voiceOn) stopAudio(); };
face.onclick = () => toggle(true);
cap.onclick = () => { toggle(true); if (cap.dataset.ask) { HM.mei.ask(cap.dataset.ask); delete cap.dataset.ask; } };
$('#meimin').onclick = () => toggle(false);
function toggle(on) { chat.hidden = !on; cap.hidden = true; if (on) { if (!log.children.length) greet(); setTimeout(() => $('#mq').focus(), 50); } }

const CHIPS = ['Condos under $1.5M near an MRT in the east', 'Best value 4-room HDB near a popular school', 'Where are rental yields highest?', 'Freehold homes within 500 m of an MRT', 'What can I afford?'];
function greet() {
  add('ai', "Hi, I'm Mei. I can find homes on the map for you, explain any property, or work out what you can afford. Try one of these, or just ask.");
  chips(CHIPS);
}
function chips(list) { $('#mchips').innerHTML = list.map(c => `<button class="chip">${fmt.esc(c)}</button>`).join(''); }
$('#mchips').onclick = e => { const b = e.target.closest('.chip'); if (b) HM.mei.ask(b.textContent); };
$('#askf').onsubmit = e => { e.preventDefault(); const v = $('#mq').value.trim(); if (v) { $('#mq').value = ''; HM.mei.ask(v); } };
function add(who, text) { const d = document.createElement('div'); d.className = 'msg ' + who; d.textContent = text; log.appendChild(d); log.scrollTop = log.scrollHeight; return d; }

/* ---------- context for the model */
const slim = h => h && ({name: h.name, type: KIND[h.kind]?.long, area: h.pa, town: h.town, district: h.district, segment: h.seg, tenure: h.tenure, lease_start: h.lease_start, lease_left: h.left === 999 ? 'freehold/999' : h.left,
  psf_median_2y: h.psf_med, price_median_2y: h.price_med, sqft_median: h.sqft_med, sales_2y: h.tx24, homee_score: h.score, yield_pct: h.yield_pct, rent_month: h.rent_med, profitable_resales_pct: h.profit_pct, annual_return_pct: h.ann_ret_pct,
  mrt: h.mrt, mrt_m: h.mrt_m, primary_within_1km: h.schools.join(', ') || 'none', popular_school_near: h.popsch, hawker_m: h.hawker_m, mall_m: h.mall_m, supermarket_m: h.super_m, park_m: h.park_m, by_type: h.by_type});
function viewStats() {
  const F = HM.filtered, by = {};
  for (const h of F) (by[KIND[h.kind]?.label] ||= []).push(h);
  const med = a => { const s = a.filter(v => v != null).sort((x, y) => x - y); return s.length ? s[s.length >> 1] : null; };
  const lines = Object.entries(by).map(([k, a]) => `${k}: ${a.length} homes, median psf ${med(a.map(h => h.psf_med)) ?? 'n/a'}, median price ${med(a.map(h => h.price_med)) ?? 'n/a'}, median yield ${med(a.map(h => h.yield_pct)) ?? 'n/a'}%`);
  const top = F.filter(h => h.score != null || h.yield_pct != null).sort((a, b) => (b.score ?? 0) - (a.score ?? 0) || (b.yield_pct ?? 0) - (a.yield_pct ?? 0)).slice(0, 8)
    .map(h => `${h.name} (${KIND[h.kind]?.label}, ${HM.title(h.pa || '')}, psf ${h.psf_med ?? 'n/a'}, price ${h.price_med ?? 'n/a'}, score ${h.score ?? 'n/a'}, yield ${h.yield_pct ?? 'n/a'}%, MRT ${h.mrt_m ?? '?'}m)`);
  return `Homes on the map now: ${F.length} of ${HM.homes.length}. Filters: ${HM.describeFilters()}.\n${lines.join('\n')}\nTop in view: ${top.join('; ') || 'none'}`;
}
const AREAS = () => [...new Set(HM.homes.map(h => h.pa).filter(Boolean))].sort().join(', ');
function mentioned(text) {
  const t = ' ' + String(text || '').toLowerCase().replace(/[^a-z0-9 ]/g, ' ').replace(/\s+/g, ' ') + ' ';
  const out = [];
  for (const h of HM.homes) {
    const n = String(h.name || '').toLowerCase().replace(/[^a-z0-9 ]/g, ' ').replace(/\s+/g, ' ').trim();
    if (n.length >= 5 && t.includes(' ' + n + ' ') && h !== HM.sel) { out.push(h); if (out.length >= 3) break; }
  }
  return out;
}
function system(text) {
  const named = mentioned(text);
  return `You are Mei, the friendly guide inside Homee, a Singapore home-buying app. You speak like a warm, sharp local property advisor: short, plain sentences, Singapore English, no jargon. Keep replies under 90 words unless asked for detail. Never use markdown, bullet symbols or emojis, because your words are read aloud.
Homee shows public data on every HDB block, condo, EC, apartment and landed estate: prices and sales from URA and HDB (last 3 years), rents, yields, resale profits, MRT, schools and amenities. Homee does NOT list homes for sale, does not know which units are available, and never names sellers. If asked for listings or availability, say Homee gives a personalised shortlist and alerts once the user shares their needs in "Get my home plan", and a licensed agent follows up on WhatsApp.
Use only the data given below. The map filters only limit what's on screen: every home in Singapore is in Homee, so if a home isn't in the data below, offer to open it with a select action instead of saying it doesn't exist. Prices are typical (median) values, not valuations.
You can control the app. When the user asks to find, show, filter, compare or open something, end your reply with ONE line exactly like <action>{...}</action> holding JSON with any of:
"filters": {"reset":true|false, "kind":["hdb","condo","ec","apt","landed"], "region":["central","east","north","north-east","west"], "seg":["CCR","RCR","OCR"], "pa":"PLANNING AREA", "town":"HDB TOWN", "district":15, "maxPrice":1500000, "minPrice":0, "maxPsf":2000, "minPsf":0, "ft":["4 ROOM"], "tenure":["freehold"|"99"], "lease":60, "built":2010, "mrt":500, "sch":1, "popsch":true, "school":"Exact School Name", "amen":["hawker","super","mall","park","market","play"], "score":3.5, "yield":4, "profit":80, "traded":true},
"select": "exact home name to open", "colour": "type|psf|price|yield|score|ret|lease|mrt", "compare": ["name1","name2"], "plan": true.
Use "reset":true for a fresh search. Planning areas: ${AREAS()}.
After an action, describe what you did in one sentence and one useful observation. Ask at most one follow-up question.
${HM.sel ? 'The user is looking at this home now: ' + JSON.stringify(slim(HM.sel)) : 'No home is open.'}
${named.length ? 'Homes the user just named (from the full database, whatever the filters): ' + JSON.stringify(named.map(slim)) : ''}
${HM.cmp.length ? 'Compare tray: ' + JSON.stringify(HM.cmp.map(slim)) : ''}
${viewStats()}`;
}

/* ---------- actions */
function runAction(a) {
  const done = [];
  try {
    if (a.filters) { const f = a.filters, reset = f.reset !== false; delete f.reset; HM.match = null; $('#matchbar').hidden = true; HM.setFilters(f, reset); done.push(`Showing ${HM.filtered.length.toLocaleString()} homes`); }
    if (a.colour && HM.METRIC[a.colour] || a.colour === 'type') { $('#colorby').value = a.colour; HM.colorBy = a.colour; HM.recolor(); done.push('Coloured by ' + $('#colorby').selectedOptions[0].text.toLowerCase()); }
    if (a.compare) { for (const n of [].concat(a.compare)) { const h = HM.findHome(n); if (h && !HM.cmp.includes(h)) HM.toggleCompare(h); } if (HM.cmp.length > 1) $('#cmpgo').click(); }
    if (a.select) { const h = HM.findHome(a.select); if (h) { HM.select(h); done.push('Opened ' + h.name); } }
    if (a.plan) { HM.plan.open({}); }
  } catch (e) { console.warn('action', e); }
  if (done.length) add('act', done.join(' · '));
}

/* ---------- ask */
HM.mei = {
  ask(text) {
    if (busy) return; toggle(true); if (HM.personal && !HM.personal.allowAsk()) return; $('#mchips').innerHTML = '';
    add('me', text); { const left = HM.personal ? HM.personal.asksLeft() : Infinity; if (left <= 2) add('act', left ? `${left} free question${left > 1 ? 's' : ''} left. Homee Personal makes it unlimited.` : 'Last free question. Homee Personal makes it unlimited.'); } hist.push({role: 'user', content: text}); hist = hist.slice(-12);
    unlockAudio();
    (llmOk ? askLLM(text) : Promise.reject(new Error('off'))).catch(() => { llmOk = false; local(text); });
  },
  say(text, ask) { cap.textContent = text; cap.hidden = !chat.hidden ? true : false; if (ask) cap.dataset.ask = ask; clearTimeout(cap._t); cap._t = setTimeout(() => cap.hidden = true, 9000); },
};
async function askLLM(text) {
  busy = true; setState('thinking');
  const bubble = add('ai', ''); bubble.innerHTML = '<span class="typing"><i></i><i></i><i></i></span>';
  let full = '', shown = '', spoken = 0;
  try {
    const r = await fetch('api/chat', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({messages: [{role: 'system', content: system(text)}, ...hist], max_tokens: 500})});
    if (!r.ok || !r.body) throw new Error('chat ' + r.status);
    const rd = r.body.getReader(), dec = new TextDecoder(); let buf = '';
    for (;;) {
      const {value, done} = await rd.read(); if (done) break;
      buf += dec.decode(value, {stream: true});
      let k; while ((k = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, k).trim(); buf = buf.slice(k + 1);
        if (!line.startsWith('data:')) continue; const p = line.slice(5).trim(); if (p === '[DONE]') continue;
        try { const j = JSON.parse(p); full += j.choices?.[0]?.delta?.content || ''; } catch {}
      }
      shown = full.replace(/<think>[\s\S]*?(<\/think>|$)/g, '').split('<action')[0].trim();
      if (shown) { bubble.textContent = shown; log.scrollTop = log.scrollHeight; }
      // speak finished sentences as they arrive
      const m = shown.slice(spoken).match(/^[\s\S]*?[.!?](\s|$)/);
      if (m && voiceOn) { speak(m[0]); spoken += m[0].length; }
    }
    if (voiceOn && shown.length > spoken) speak(shown.slice(spoken));
    if (!shown) bubble.textContent = 'Done.';
    hist.push({role: 'assistant', content: full.replace(/<think>[\s\S]*?<\/think>/g, '').trim()});
    const act = full.match(/<action>([\s\S]*?)<\/action>/);
    if (act) { try { runAction(JSON.parse(act[1])); } catch (e) { console.warn('bad action', act[1]); } }
  } catch (e) { bubble.remove(); busy = false; setState('idle'); throw e; }
  busy = false; if (!speaking) setState('idle');
}

/* ---------- local fallback: understands common asks without the LLM */
function local(text) {
  const t = text.toLowerCase(), f = {reset: true}; let did = false;
  const money = t.match(/(?:under|below|less than|max|budget|up to|within)\s*\$?\s*([\d.]+)\s*(m|mil|million|k)?/);
  if (money) { let v = +money[1]; const u = money[2] || (v < 20 ? 'm' : 'k'); v *= /^m/.test(u) ? 1e6 : 1e3; f.maxPrice = v; did = true; }
  const kinds = []; if (/hdb|flat|\broom\b/.test(t)) kinds.push('hdb'); if (/condo/.test(t)) kinds.push('condo'); if (/\bec\b|executive condo/.test(t)) kinds.push('ec'); if (/apartment/.test(t)) kinds.push('apt'); if (/landed|terrace|bungalow|semi-d/.test(t)) kinds.push('landed');
  if (kinds.length) { f.kind = kinds; did = true; }
  const ft = t.match(/([2-5])[- ]?room|executive/); if (ft) { f.ft = [ft[1] ? ft[1] + ' ROOM' : 'EXECUTIVE']; f.kind = ['hdb']; did = true; }
  for (const r of ['north-east', 'east', 'west', 'north', 'central']) if (new RegExp('\\b' + r + '\\b').test(t)) { f.region = [r]; did = true; break; }
  const pa = [...new Set(HM.homes.map(h => h.pa).filter(Boolean))].find(p => t.includes(p.toLowerCase())); if (pa) { f.pa = pa; did = true; }
  if (/mrt|train|station/.test(t)) { const m = t.match(/(\d{3,4})\s*m/); f.mrt = m ? +m[1] : 500; did = true; }
  if (/popular school|good school|top school/.test(t)) { f.popsch = true; did = true; } else if (/school/.test(t)) { f.sch = 1; did = true; }
  if (/freehold/.test(t)) { f.tenure = ['freehold']; did = true; }
  if (/yield|rent/.test(t)) { $('#colorby').value = 'yield'; HM.colorBy = 'yield'; HM.recolor(); if (!did) { reply(`I've coloured the map by rental yield. Darker dots earn more rent for their price. Typical yields in view are around ${medOf(HM.filtered.map(h => h.yield_pct))}%.`); return; } }
  if (/afford|budget|loan|plan/.test(t) && !money) { reply("Let's work it out together. I'll open your home plan: a few questions on who's buying and your finances, then I'll show what fits."); HM.plan.open({}); return; }
  if (HM.sel && /this|here|it\b|tell me about/.test(t) && !did) { const h = HM.sel; reply(`${h.name}: typical price ${fmt.money(h.price_med)}, about ${fmt.psf(h.psf_med)} psf from ${h.tx24 || 0} sales in two years. ${h.mrt ? `${fmt.m(h.mrt_m)} to ${h.mrt}.` : ''} ${h.yield_pct ? `Yield around ${h.yield_pct}%.` : ''} ${h.profit_pct != null ? `${Math.round(h.profit_pct)}% of resales here made money.` : ''}`); return; }
  if (!did) { reply("I'm in quick answers mode right now, so I understand searches best. Try something like \"4-room HDB under 700k in Tampines near MRT\" or \"freehold condos in the east\"."); return; }
  HM.match = null; $('#matchbar').hidden = true; HM.setFilters(f, true);
  const F = HM.filtered;
  reply(F.length ? `Found ${F.length.toLocaleString()} homes. Typical price ${fmt.money(medOf(F.map(h => h.price_med)))}, about ${fmt.psf(medOf(F.map(h => h.psf_med)))} psf. Tap any dot for the details, or open Results to sort them.` : 'Nothing matches all of that. Try a higher budget or a wider area.');
}
const medOf = a => { const s = a.filter(v => v != null).sort((x, y) => x - y); return s.length ? s[s.length >> 1] : null; };
function reply(t) { add('ai', t); hist.push({role: 'assistant', content: t}); if (voiceOn) speak(t); }

/* ---------- voice out: sentence queue -> /api/tts -> WebAudio (drives the ring) */
let ac, analyser, queue = [], playing = null, speaking = false, srcNode;
function unlockAudio() { try { if (!ac) { ac = new (window.AudioContext || window.webkitAudioContext)(); analyser = ac.createAnalyser(); analyser.fftSize = 256; analyser.connect(ac.destination); } if (ac.state === 'suspended') ac.resume(); } catch {} }
function speak(text) {
  text = text.replace(/<[^>]+>/g, '').trim(); if (!text || !speechOk) return;
  const p = fetch('api/tts', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({text})}).then(r => r.ok ? r.arrayBuffer() : Promise.reject(r.status)).catch(() => null);
  queue.push(p); if (!speaking) next();
}
async function next() {
  if (!queue.length) { speaking = false; root.classList.remove('talking'); setState('idle'); return; }
  speaking = true; root.classList.add('talking'); setState('talking');
  const buf = await queue.shift();
  if (!buf || !ac) return next();
  try {
    const audio = await ac.decodeAudioData(buf.slice(0));
    srcNode = ac.createBufferSource(); srcNode.buffer = audio; srcNode.connect(analyser); srcNode.onended = () => next(); srcNode.start(); playing = srcNode;
  } catch { next(); }
}
function stopAudio() { queue = []; try { playing && playing.stop(); } catch {} speaking = false; root.classList.remove('talking'); setState('idle'); }

/* ---------- voice in: MediaRecorder -> /api/stt */
let rec, chunks = [];
$('#mic').onclick = async () => {
  if (rec && rec.state === 'recording') { rec.stop(); return; }
  if (!speechOk || !navigator.mediaDevices) return HM.toast('Voice input is not available here.');
  try {
    unlockAudio(); stopAudio();
    const stream = await navigator.mediaDevices.getUserMedia({audio: true});
    const type = ['audio/webm;codecs=opus', 'audio/webm', 'audio/mp4', 'audio/ogg'].find(t => MediaRecorder.isTypeSupported(t)) || '';
    rec = new MediaRecorder(stream, type ? {mimeType: type} : {}); chunks = [];
    rec.ondataavailable = e => chunks.push(e.data);
    rec.onstop = async () => {
      stream.getTracks().forEach(t => t.stop()); $('#mic').classList.remove('rec'); $('#mq').placeholder = 'Transcribing…';
      const blob = new Blob(chunks, {type: rec.mimeType || 'audio/webm'});
      try { const r = await fetch('api/stt', {method: 'POST', headers: {'Content-Type': blob.type.split(';')[0]}, body: blob}); const j = await r.json(); if (j.text && j.text.trim()) HM.mei.ask(j.text.trim()); }
      catch { HM.toast("Sorry, I couldn't hear that."); }
      $('#mq').placeholder = 'Ask Mei anything about homes in Singapore';
    };
    rec.start(); $('#mic').classList.add('rec'); $('#mq').placeholder = 'Listening… tap the mic to stop';
    setTimeout(() => rec && rec.state === 'recording' && rec.stop(), 20000);
  } catch { HM.toast('Microphone permission is needed to talk to Mei.'); }
};

/* ---------- the ring: idle shimmer, thinking spinner, speaking waveform */
let state = 'idle';
function setState(s) { state = s; }
const ring = $('#ring'), g = ring.getContext('2d');
const data = new Uint8Array(128);
(function draw(t) {
  const W = 200, C = 100, R = 40; g.clearRect(0, 0, W, W);
  const blue = getComputedStyle(document.documentElement).getPropertyValue('--blue').trim() || '#0071e3';
  if (state === 'talking' && analyser) {
    analyser.getByteFrequencyData(data);
    const n = 48; g.beginPath();
    for (let i = 0; i <= n; i++) { const a = i / n * Math.PI * 2 - Math.PI / 2, v = data[(i % n) + 2] / 255, r = R + 6 + v * 26; const x = C + Math.cos(a) * r, y = C + Math.sin(a) * r; i ? g.lineTo(x, y) : g.moveTo(x, y); }
    g.closePath(); g.fillStyle = blue + '33'; g.fill(); g.strokeStyle = blue; g.lineWidth = 2.5; g.stroke();
  } else if (state === 'thinking') {
    const a = (t / 600) % (Math.PI * 2); g.beginPath(); g.arc(C, C, R + 8, a, a + 1.6); g.strokeStyle = blue; g.lineWidth = 3.5; g.lineCap = 'round'; g.stroke();
  } else if (!reduce) {
    const k = (Math.sin(t / 900) + 1) / 2; g.beginPath(); g.arc(C, C, R + 6 + k * 3, 0, Math.PI * 2); g.strokeStyle = blue + '55'; g.lineWidth = 2; g.stroke();
  }
  requestAnimationFrame(draw);
})(0);

/* ---------- gentle nudges */
let nudged = 0;
document.addEventListener('homee:select', e => {
  const h = e.detail; if (!chat.hidden || nudged++ > 6) return;
  HM.mei.say(`Want my take on ${h.name}? Tap me.`, `Tell me about ${h.name}. What stands out, good and bad?`);
});
setTimeout(() => { if (chat.hidden) HM.mei.say("Hi, I'm Mei. Ask me to find homes for you, or tap any dot on the map."); }, 2200);
})();
