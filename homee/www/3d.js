/* Homee 3D preview: MapLibre extruded buildings + three.js low-poly trees + an onboarding fly-over.
   Data: data/sample3d/{buildings,roads,land,trees}.geojson + homes.json. No external tile servers. */
import * as THREE from './vendor/three.module.js';
const ML = window.maplibregl;
const $ = s => document.querySelector(s);
const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
const D = 'data/sample3d/';
const THEMES = {
  dusk: {bg: '#1f232c', land: '#242933', green: '#26332a', water: '#1d3550', road: '#3a404c', roadMajor: '#464d5b', path: '#2f3540', other: '#343a46', hdb: '#5b8fcf', pvt: '#cf8a5b', light: {color: '#d6dcff', intensity: .3, position: [1.4, 220, 35]}, leaf: [[.42, .52, .26], [.48, .58, .30], [.36, .47, .24], [.52, .60, .33]], trunk: '#4a3f33', amb: .7, sun: .8, sunColor: 0xd8e0ff},
  day: {bg: '#e9ecef', land: '#eef0ea', green: '#cfe5c4', water: '#9fd0f0', road: '#ffffff', roadMajor: '#ffffff', path: '#e2e5de', other: '#f4f4f2', hdb: '#6aa8ea', pvt: '#f39a68', light: {color: '#ffffff', intensity: .5, position: [1.3, 200, 40]}, leaf: [[.33, .58, .30], [.40, .65, .33], [.28, .52, .27], [.45, .68, .36]], trunk: '#7a5a3c', amb: .75, sun: 1.1, sunColor: 0xffffff},
};
let T = THEMES.dusk, homes = {}, sel = null, center = [103.846, 1.358];

const [buildings, roads, land, trees, homeRows] = await Promise.all(['buildings.geojson', 'roads.geojson', 'land.geojson', 'trees.geojson', 'homes.json'].map(f => fetch(D + f).then(r => r.ok ? r.json() : null).catch(() => null)));
(homeRows || []).forEach(r => homes[r[0]] = {id: r[0], kind: r[1], name: r[2], lat: r[3], lng: r[4], psf: r[5], price: r[6]});
const byHid = {};
if (buildings) { let i = 0; for (const f of buildings.features) { f.id = ++i; const h = f.properties.hid; if (h) (byHid[h] ||= []).push(f.id); } }
const group = (fid, hid) => hid && byHid[hid] ? byHid[hid] : [fid];
const setAll = (ids, st) => { for (const id of ids) map.setFeatureState({source: 'b', id}, st); };
// centre on the data
if (buildings && buildings.features.length) { let x = 0, y = 0, n = 0; for (const f of buildings.features) { const c = f.geometry.coordinates[0][0]; if (Array.isArray(c) && typeof c[0] === 'number') { x += c[0]; y += c[1]; n++; } } if (n) center = [x / n, y / n]; }

const map = new ML.Map({
  container: 'map', center, zoom: 15.2, pitch: 55, bearing: -25, maxPitch: 75, antialias: true, attributionControl: {compact: true},
  style: {version: 8, sources: {}, layers: [{id: 'bg', type: 'background', paint: {'background-color': T.bg}}]},
});
map.addControl(new ML.AttributionControl({compact: true, customAttribution: '© OpenStreetMap contributors · Trees: Meta/WRI canopy height (CC BY 4.0) · HDB, URA'}), 'bottom-right');
map.dragRotate.enable(); map.touchZoomRotate.enableRotation();

const kindColor = () => ['match', ['get', 'k'], 'hdb', T.hdb, 'home', T.pvt, T.other];
map.on('load', () => {
  if (land) { map.addSource('land', {type: 'geojson', data: land});
    map.addLayer({id: 'green', type: 'fill', source: 'land', filter: ['==', ['get', 'k'], 'green'], paint: {'fill-color': T.green, 'fill-opacity': 1}});
    map.addLayer({id: 'water', type: 'fill', source: 'land', filter: ['all', ['==', ['get', 'k'], 'water'], ['==', ['geometry-type'], 'Polygon']], paint: {'fill-color': T.water}});
    map.addLayer({id: 'waterline', type: 'line', source: 'land', filter: ['all', ['==', ['get', 'k'], 'water'], ['==', ['geometry-type'], 'LineString']], layout: {'line-cap': 'round', 'line-join': 'round'}, paint: {'line-color': T.water, 'line-width': ['interpolate', ['exponential', 2], ['zoom'], 14, 2, 19, 40]}}); }
  if (roads) { map.addSource('roads', {type: 'geojson', data: roads});
    map.addLayer({id: 'paths', type: 'line', source: 'roads', filter: ['in', ['get', 'k'], ['literal', ['path', 'footway', 'cycleway', 'pedestrian']]], paint: {'line-color': T.path, 'line-width': ['interpolate', ['exponential', 2], ['zoom'], 15, 1, 19, 6], 'line-dasharray': [2, 1.5]}});
    map.addLayer({id: 'roads', type: 'line', source: 'roads', filter: ['!', ['in', ['get', 'k'], ['literal', ['path', 'footway', 'cycleway', 'pedestrian']]]], layout: {'line-cap': 'round', 'line-join': 'round'},
      paint: {'line-color': ['match', ['get', 'k'], ['motorway', 'trunk', 'primary', 'secondary'], T.roadMajor, T.road], 'line-width': ['interpolate', ['exponential', 2], ['zoom'], 14, ['match', ['get', 'k'], ['motorway', 'trunk', 'primary'], 3, 'secondary', 2.4, 1.4], 19, ['match', ['get', 'k'], ['motorway', 'trunk', 'primary'], 60, 'secondary', 44, 26]]}}); }
  if (buildings) { map.addSource('b', {type: 'geojson', data: buildings});
    map.addLayer({id: 'b3d', type: 'fill-extrusion', source: 'b', paint: {
      'fill-extrusion-color': ['case', ['boolean', ['feature-state', 'sel'], false], '#ffffff', ['boolean', ['feature-state', 'hover'], false], ['match', ['get', 'k'], 'hdb', '#9fd0ff', 'home', '#ffc39a', '#596173'], kindColor()],
      'fill-extrusion-height': ['+', ['coalesce', ['get', 'h'], 12], ['coalesce', ['feature-state', 'lift'], 0]],
      'fill-extrusion-base': 0, 'fill-extrusion-opacity': .96, 'fill-extrusion-vertical-gradient': true}});
    // rise-up animation on load
    if (!reduce) { const t0 = performance.now(); const grow = t => { const k = Math.min(1, (t - t0) / 1600), e = 1 - Math.pow(1 - k, 3);
      map.setPaintProperty('b3d', 'fill-extrusion-height', ['*', e, ['+', ['coalesce', ['get', 'h'], 12], ['coalesce', ['feature-state', 'lift'], 0]]]); if (k < 1) requestAnimationFrame(grow); }; requestAnimationFrame(grow); } }
  map.setLight({anchor: 'map', ...T.light});
  if (trees) map.addLayer(treeLayer(trees), 'b3d');
  hookup(); intro();
});

/* ---------- low-poly trees as instanced meshes in one custom layer */
function treeLayer(fc) {
  const origin = ML.MercatorCoordinate.fromLngLat(center, 0), s = origin.meterInMercatorCoordinateUnits();
  const model = new THREE.Matrix4().makeTranslation(origin.x, origin.y, origin.z).scale(new THREE.Vector3(s, -s, s)).multiply(new THREE.Matrix4().makeRotationX(Math.PI / 2));
  let renderer, scene, camera, crowns, crowns2, trunks, hemi, sun, sway = 0;
  const pts = fc.features.filter(f => f.geometry && f.geometry.type === 'Point');
  return {
    id: 'trees', type: 'custom', renderingMode: '3d',
    onAdd(m, gl) {
      camera = new THREE.Camera(); scene = new THREE.Scene();
      hemi = new THREE.HemisphereLight(0xffffff, 0x223322, T.amb); scene.add(hemi);
      sun = new THREE.DirectionalLight(T.sunColor, T.sun); sun.position.set(-60, 120, 40); scene.add(sun);
      const crownGeo = new THREE.IcosahedronGeometry(1, 0), crownGeo2 = new THREE.IcosahedronGeometry(1, 0), trunkGeo = new THREE.CylinderGeometry(.12, .18, 1, 5);
      trunkGeo.translate(0, .5, 0);
      const leafMat = new THREE.MeshStandardMaterial({flatShading: true, roughness: .95, metalness: 0});
      const trunkMat = new THREE.MeshStandardMaterial({color: T.trunk, flatShading: true, roughness: 1});
      const n = pts.length;
      crowns = new THREE.InstancedMesh(crownGeo, leafMat, n); crowns2 = new THREE.InstancedMesh(crownGeo2, leafMat, n); trunks = new THREE.InstancedMesh(trunkGeo, trunkMat, n);
      const M = new THREE.Matrix4(), q = new THREE.Quaternion(), e = new THREE.Euler(), c = new THREE.Color();
      let rnd = 12345; const R = () => (rnd = (rnd * 16807) % 2147483647) / 2147483647;
      this.base = [];
      pts.forEach((f, i) => {
        const [lng, lat] = f.geometry.coordinates, mc = ML.MercatorCoordinate.fromLngLat([lng, lat], 0);
        const x = (mc.x - origin.x) / s, z = (mc.y - origin.y) / s, h = Math.max(4, +f.properties.h || 10), r = Math.max(1.6, Math.min(6.5, +f.properties.r || h * .25));
        const trunkH = h * .42;
        M.compose(new THREE.Vector3(x, 0, z), q.identity(), new THREE.Vector3(r * .9, trunkH, r * .9)); trunks.setMatrixAt(i, M);
        e.set(R() * .6, R() * 6.28, R() * .6); q.setFromEuler(e);
        const cy = trunkH + r * .85;
        M.compose(new THREE.Vector3(x, cy, z), q, new THREE.Vector3(r, r * (1 + R() * .25), r)); crowns.setMatrixAt(i, M);
        e.set(R(), R() * 6.28, R()); q.setFromEuler(e);
        M.compose(new THREE.Vector3(x + (R() - .5) * r * .6, cy + r * .55, z + (R() - .5) * r * .6), q, new THREE.Vector3(r * .62, r * .62, r * .62)); crowns2.setMatrixAt(i, M);
        this.base.push([x, cy, z, r]);
      });
      this.recolor = () => { pts.forEach((f, i) => { const p = T.leaf[i % T.leaf.length], v = .88 + ((i * 7919) % 100) / 400; c.setRGB(p[0] * v, p[1] * v, p[2] * v); crowns.setColorAt(i, c); c.multiplyScalar(1.12); crowns2.setColorAt(i, c); });
        crowns.instanceColor.needsUpdate = crowns2.instanceColor.needsUpdate = true; trunkMat.color.set(T.trunk); hemi.intensity = T.amb; sun.intensity = T.sun; sun.color.setHex(T.sunColor); };
      this.recolor();
      scene.add(trunks, crowns, crowns2);
      renderer = new THREE.WebGLRenderer({canvas: m.getCanvas(), context: gl, antialias: true}); renderer.autoClear = false;
      this.map = m; HM3.trees = this;
      // trees pop in with the buildings
      this.grow = reduce ? 1 : 0;
    },
    render(gl, arg) {
      const mtx = (arg && arg.defaultProjectionData) ? arg.defaultProjectionData.mainMatrix : arg;
      if (this.grow < 1) { this.grow = Math.min(1, this.grow + .025); const g = 1 - Math.pow(1 - this.grow, 3); scene.scale.set(1, g, 1); this.map.triggerRepaint(); }
      camera.projectionMatrix = new THREE.Matrix4().fromArray(mtx).multiply(model);
      renderer.resetState(); renderer.render(scene, camera);
    },
  };
}
const HM3 = window.HM3 = {};

/* ---------- interaction */
function hookup() {
  let hov = null;
  map.on('mousemove', 'b3d', e => { const f = e.features[0]; if (hov) setAll(hov, {hover: false}); hov = f.properties.hid ? group(f.id, f.properties.hid) : null; if (hov) setAll(hov, {hover: true}); map.getCanvas().style.cursor = hov ? 'pointer' : ''; });
  map.on('mouseleave', 'b3d', () => { if (hov) setAll(hov, {hover: false}); hov = null; map.getCanvas().style.cursor = ''; });
  map.on('click', 'b3d', e => { const f = e.features.find(x => x.properties.hid); if (f) pick(f.id, f.properties.hid, e.lngLat); });
  $('#cx').onclick = () => unpick();
  $('#t-dusk').onclick = () => theme('dusk'); $('#t-day').onclick = () => theme('day');
  $('#tour').onclick = tour;
}
let liftRaf;
function pick(fid, hid, ll) {
  unpick(true); sel = group(fid, hid); setAll(sel, {sel: true});
  const t0 = performance.now(); cancelAnimationFrame(liftRaf);
  const tick = t => { const k = (t - t0) / 1000; setAll(sel || [fid], {lift: reduce ? 6 : 6 + Math.sin(k * 3) * 3}); liftRaf = requestAnimationFrame(tick); }; liftRaf = requestAnimationFrame(tick);
  const h = homes[hid] || {name: 'Home', kind: 'hdb'};
  const fmt = v => v == null ? '–' : v >= 1e6 ? 'S$' + (v / 1e6).toFixed(2).replace(/\.?0+$/, '') + 'M' : 'S$' + Math.round(v / 1000) + 'k';
  const esc = s => String(s).replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
  $('#cbody').innerHTML = `<div class="k"><i style="background:${h.kind === 'hdb' ? T.hdb : T.pvt}"></i>${h.kind === 'hdb' ? 'HDB flat' : 'Condo'}</div><h2>${esc(h.name)}</h2><div class="row"><div><b>${h.psf ? 'S$' + Math.round(h.psf).toLocaleString() : '–'}</b><span>per sq ft, last 2 years</span></div><div><b>${fmt(h.price)}</b><span>typical price</span></div></div><a class="go" href="./#h=${encodeURIComponent(hid)}">See everything in Homee</a>`;
  $('#card').classList.add('on');
  map.easeTo({center: ll || map.getCenter(), zoom: Math.max(map.getZoom(), 16.8), pitch: 62, duration: reduce ? 0 : 1200, offset: [0, -80]});
}
function unpick(keep) { if (sel) setAll(sel, {sel: false, lift: 0}); cancelAnimationFrame(liftRaf); sel = null; if (!keep) $('#card').classList.remove('on'); }
function theme(name) {
  T = THEMES[name]; $('#t-dusk').classList.toggle('on', name === 'dusk'); $('#t-day').classList.toggle('on', name === 'day');
  document.documentElement.style.colorScheme = name === 'day' ? 'light' : 'dark';
  map.setPaintProperty('bg', 'background-color', T.bg);
  if (map.getLayer('green')) { map.setPaintProperty('green', 'fill-color', T.green); map.setPaintProperty('water', 'fill-color', T.water); map.setPaintProperty('waterline', 'line-color', T.water); }
  if (map.getLayer('roads')) { map.setPaintProperty('roads', 'line-color', ['match', ['get', 'k'], ['motorway', 'trunk', 'primary', 'secondary'], T.roadMajor, T.road]); map.setPaintProperty('paths', 'line-color', T.path); }
  map.setPaintProperty('b3d', 'fill-extrusion-color', ['case', ['boolean', ['feature-state', 'sel'], false], name === 'day' ? '#1d1d1f' : '#ffffff', ['boolean', ['feature-state', 'hover'], false], ['match', ['get', 'k'], 'hdb', '#9fd0ff', 'home', '#ffc39a', '#8a93a5'], kindColor()]);
  map.setLight({anchor: 'map', ...T.light});
  if (HM3.trees) { HM3.trees.recolor(); map.triggerRepaint(); }
}

/* ---------- onboarding: greetings in Singapore's four languages over a slow orbit */
function intro() {
  const words = ['Hello', '你好', 'Selamat datang', 'வணக்கம்'], subs = ["I'm Mei. Let's find a home that fits your life, block by block.", 'Every HDB block and condo in Singapore, in 3D.', 'Tap any coloured building to see what homes there really sell for.', 'When you are ready, I will plan your budget and shortlist with you.'];
  const hello = $('#hello'), sub = $('#sub'), dots = $('#dots');
  dots.innerHTML = words.map(() => '<i></i>').join('');
  let k = 0, cur = null;
  const show = () => {
    const sp = document.createElement('span'); sp.textContent = words[k]; sp.className = 'in'; hello.appendChild(sp);
    requestAnimationFrame(() => requestAnimationFrame(() => sp.className = ''));
    if (cur) { const old = cur; old.className = 'out'; setTimeout(() => old.remove(), 700); }
    cur = sp; sub.textContent = subs[k]; dots.querySelectorAll('i').forEach((d, i) => d.classList.toggle('on', i === k)); k = (k + 1) % words.length;
  };
  show(); const iv = setInterval(show, 2600);
  let orbiting = true;
  const orbit = () => { if (!orbiting || reduce) return; map.easeTo({bearing: map.getBearing() + 40, zoom: 15.6, pitch: 58, duration: 14000, easing: t => t}); };
  map.once('moveend', function again() { if (orbiting) { orbit(); map.once('moveend', again); } });
  orbit();
  $('#start').onclick = () => {
    orbiting = false; clearInterval(iv); $('#intro').classList.add('off'); map.stop();
    map.flyTo({center, zoom: 16.6, pitch: 62, bearing: map.getBearing() + 20, duration: reduce ? 0 : 2600, curve: 1.2});
  };
}
function tour() {
  const ids = Object.keys(homes); if (!ids.length) return;
  const pickN = [...ids].sort(() => Math.random() - .5).slice(0, 3); let i = 0;
  const step = () => {
    if (i >= pickN.length) return; const h = homes[pickN[i++]];
    const f = buildings.features.find(x => x.properties.hid === h.id);
    map.flyTo({center: [h.lng, h.lat], zoom: 17.2, pitch: 64, bearing: map.getBearing() + 70, duration: reduce ? 0 : 3200, curve: 1.4});
    map.once('moveend', () => { if (f) pick(f.id, h.id, null); setTimeout(step, 2600); });
  };
  unpick(); step();
}
