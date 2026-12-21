import { createWinter, readBackground } from './winter.js';
import { clips } from './clips.js';
import { coats } from './coats.js';
import { fps } from './motion.js';

const $ = (id) => document.getElementById(id);
const pressed = (el, state) => el.setAttribute('aria-pressed', String(state));
const seconds = (n) => (n / fps).toFixed(2).replace('.', ',');
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
let limited = reduced.matches;
const state = {
  id: 'rest',
  frame: 0,
  az: -63,
  day: false,
  wide: false,
  snow: !limited,
  rig: false,
};
const screen = $('screen'),
  slider = $('frame'),
  status = $('status');
const swatches = new Map(),
  actions = new Map();
function button(text) {
  const b = document.createElement('button');
  b.title = text;
  b.setAttribute('aria-label', text);
  return b;
}
function face({ coat, crest, stripe, muzzle, markings, amber }, id) {
  const rgb = (c) => 'rgb(' + c.join(',') + ')';
  return (
    '<svg aria-hidden="true" viewBox="0 0 40 40"><defs><linearGradient id="' +
    id +
    '-fur" x2="0" y2="1">' +
    '<stop stop-color="' +
    rgb(crest) +
    '"/><stop offset="1" stop-color="' +
    rgb(coat) +
    '"/></linearGradient></defs>' +
    '<path stroke="#f7ffff" stroke-opacity=".35" d="M4 20Q1 1 8 6L15 11Q20 10 25 11L32 6Q39 1 36 20C42 38 -2 38 4 20" fill="url(#' +
    id +
    '-fur)"/>' +
    '<path fill="#ffa5a1" d="M6 10L12 13 6 17M34 10L28 13 34 17"/>' +
    '<path fill="' +
    rgb(stripe) +
    '" opacity="' +
    markings +
    '" d="M17 10Q20 9 23 10L20 16ZM11 12L15 11 16 16ZM29 12L25 11 24 16Z"/>' +
    '<path fill="' +
    rgb(muzzle[0]) +
    '" d="M6 24Q12 27 20 21Q28 27 34 24Q32 32 20 32Q8 31 6 24"/>' +
    '<g fill="#08182d" stroke="' +
    (amber ? '#f4ac69' : 'none') +
    '" stroke-width="1.4"><circle cx="13" cy="20.5" r="3.2"/><circle cx="27" cy="20.5" r="3.2"/></g>' +
    '<g fill="white"><circle cx="12" cy="19" r="1.35"/><circle cx="26" cy="19" r="1.35"/></g>' +
    '<path fill="#ff8e91" d="M17.6 24Q20 22 22.4 24L20 26Z"/><path d="M17 27Q19 28 20 26Q21 28 23 27" stroke="#542836" stroke-width="1.2"/></svg>'
  );
}

async function boot(installLive) {
  const urls = JSON.parse($('photos').textContent);
  const [night, day] = await Promise.all([readBackground(urls.night), readBackground(urls.day)]);
  const src = URL.createObjectURL(new Blob([$('loom').textContent], { type: 'text/javascript' }));
  const worker = new Worker(src);
  const queue = Object.keys(coats).filter((id) => id !== 'ginger');
  function next() {
    if (queue.length) worker.postMessage(queue.shift());
    else {
      worker.terminate();
      URL.revokeObjectURL(src);
    }
  }
  next();
  const winter = createWinter(screen, { night, day });
  const { wear } = winter;
  let playing = !limited,
    rate = 1,
    lastTime = 0,
    nowFrame = 0,
    pointer,
    job;
  const mark = () => {
    if (!job && !document.hidden) job = requestAnimationFrame(paint);
  };
  const live = installLive?.({ winter, screen, mark, limited });
  const timeline = { ...live?.reviews, ...clips };
  const length = () => timeline[state.id].frames;
  const toggle = (value) => {
    playing = value;
    lastTime = 0;
    pressed($('toggle'), playing);
    $('toggle').setAttribute('aria-label', playing ? 'Duraklat' : 'Oynat');
    mark();
  };
  function size() {
    state.ratio = Math.min(devicePixelRatio || 1, 2.5, 2400 / screen.clientWidth);
    screen.width = Math.round(screen.clientWidth * state.ratio);
    screen.height = Math.round(screen.clientHeight * state.ratio);
    mark();
  }
  function scrub(frame) {
    toggle(false);
    nowFrame = (frame + length()) % length();
    mark();
  }
  function paint(t) {
    job = null;
    if (live?.active) {
      const dt = lastTime ? Math.min(0.1, (t - lastTime) / 1000) : 0;
      lastTime = t;
      if (live.paint(dt, state, limited)) mark();
      else lastTime = 0;
      return;
    }
    if (playing && lastTime)
      nowFrame = (nowFrame + (Math.min(120, t - lastTime) * rate * fps) / 1000) % length();
    lastTime = t;
    state.frame = Math.floor(nowFrame);
    const phase = timeline[state.id].draw?.(state) ?? winter.draw(state);
    if ($('phase').textContent !== phase) $('phase').textContent = phase;
    slider.value = state.frame;
    slider.style.setProperty('--p', (100 * state.frame) / (length() - 1) + '%');
    $('clock').textContent = seconds(state.frame) + ' / ' + seconds(length()) + ' sn';
    slider.setAttribute('aria-valuetext', phase + ' · ' + state.frame + '. kare');
    if (playing) mark();
  }
  function select(id) {
    state.id = id;
    nowFrame = 0;
    state.az = -63;
    actions.forEach((b, key) => pressed(b, key === id));
    live?.select(id === 'live');
    if (id === 'live') return toggle(false);
    slider.max = length() - 1;
    toggle(!limited);
  }
  if (live) {
    const b = $('together');
    b.onclick = () => select('live');
    actions.set('live', b);
  }
  for (const [id, clip] of Object.entries(timeline)) {
    const b = button(clip.name);
    b.textContent = clip.name;
    b.dataset.clip = id;
    b.onclick = () => select(id);
    document.querySelector('nav').append(b);
    actions.set(id, b);
  }
  for (const [id, colors] of Object.entries(coats)) {
    const b = button(colors.name);
    b.innerHTML = face(colors, id);
    b.dataset.coat = id;
    b.disabled = !wear.has(id);
    pressed(b, id === 'ginger');
    b.onclick = () => {
      wear.wear(id);
      swatches.forEach((other, key) => pressed(other, key === id));
      $('coat').textContent = colors.name;
      mark();
    };
    $('coat').before(b);
    swatches.set(id, b);
  }
  worker.onmessage = ({ data }) => {
    wear.add(data);
    swatches.get(data.coat).disabled = false;
    next();
  };
  worker.onerror = () => {
    status.textContent = 'Diğer kürkler yüklenemedi.';
    status.hidden = false;
  };
  for (const id of ['day', 'snow', 'wide', 'rig']) {
    const b = $(id);
    pressed(b, state[id]);
    b.onclick = () => {
      state[id] = !state[id];
      pressed(b, state[id]);
      if (id === 'wide') state.az = -63;
      mark();
    };
  }
  slider.oninput = () => scrub(Number(slider.value));
  $('toggle').onclick = () => toggle(!playing);
  $('rate').onclick = () => {
    rate = rate === 1 ? 0.5 : rate === 0.5 ? 0.25 : 1;
    $('rate').textContent = String(rate).replace('.', ',') + '×';
  };
  window.addEventListener('keydown', (e) => {
    if (e.altKey || e.metaKey || e.ctrlKey) return;
    if (live?.active) return live.keyboard(e);
    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      e.preventDefault();
      // The last painted frame may belong to the previous clip or key event.
      scrub(Math.floor(nowFrame) + (e.key === 'ArrowRight' ? 1 : -1));
    } else if (e.code === 'Space' && e.target.tagName !== 'BUTTON') {
      e.preventDefault();
      toggle(!playing);
    } else if (e.key === 'Home' && e.target !== slider) {
      e.preventDefault();
      scrub(0);
    }
  });
  screen.onpointerdown = (e) => {
    if (live?.active || e.button !== 0) return;
    screen.setPointerCapture(e.pointerId);
    pointer = { id: e.pointerId, x: e.clientX, az: state.az };
  };
  screen.onpointermove = (e) => {
    if (live?.active || pointer?.id !== e.pointerId) return;
    state.az = pointer.az - ((e.clientX - pointer.x) * 275) / screen.clientWidth;
    mark();
  };
  screen.onlostpointercapture = () => {
    pointer = null;
  };
  screen.ondblclick = () => {
    if (live?.active) return;
    state.az = -63;
    mark();
  };
  reduced.addEventListener('change', (event) => {
    limited = event.matches;
    mark();
    if (limited) {
      toggle(false);
      state.snow = false;
      pressed($('snow'), false);
    }
  });
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) live?.cancel();
    if (job) cancelAnimationFrame(job);
    job = null;
    lastTime = 0;
    mark();
  });
  new ResizeObserver(size).observe(screen);
  size();
  select(live ? 'live' : 'rest');
  status.hidden = true;
}
export function start(installLive) {
  boot(installLive).catch((error) => {
    status.textContent = 'Sahne açılamadı. WebGL 2 destekli bir tarayıcıda deneyin.';
    status.hidden = false;
    console.error(error);
  });
}
