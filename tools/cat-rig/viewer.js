import { createStage } from './scene.js';
import { drawReference, phaseAt, seconds, studio } from './studio.js';
import { fps, frames } from './motion.js';

const el = (id) => document.getElementById(id);
const pressed = (o, b) => o.setAttribute('aria-pressed', String(b));
const app = el('app'),
  canvas = el('cat'),
  old = el('original'),
  sky = el('sky');
const views = [...document.querySelectorAll('[data-angle]')];
const chapters = [...document.querySelectorAll('[data-frame]')];
const refUrls = JSON.parse(el('ref').textContent);
el('ref').remove();

function viewer() {
  const stage = createStage(canvas);
  let playing = false,
    comparing = false,
    rate = 1,
    frame = 0,
    time = 0;
  let az = -63,
    elv = 6,
    close = false,
    drag = null,
    dirty = true,
    oldFrame = -1;
  const frames2D = new Map();
  const timeline = el('frame');
  const context = old.getContext('2d');
  const scale = () => Math.min(devicePixelRatio || 1, 2.5);
  const prefetch = (f) => {
    if (!frames2D.has(f)) {
      const im = new Image();
      im.onload = () => {
        if (comparing && f === frame) dirty = true;
      };
      im.src = refUrls[f];
      frames2D.set(f, im);
    }
    return frames2D.get(f);
  };
  function reference(f) {
    const im = prefetch(f);
    // A short decode window permits backwards scrubbing without retaining
    // hundreds of uncompressed images in mobile browsers.
    for (let i = 1; i <= 9; i++) prefetch((f + i) % frames);
    for (const k of frames2D.keys()) {
      const d = (k - f + frames) % frames;
      if (d > 12 && d < frames - 8) frames2D.delete(k);
    }
    if (im.complete && im.naturalWidth) {
      context.clearRect(0, 0, old.width, old.height);
      drawReference(context, im, old.width * 0.5, 0, old.width);
    }
  }
  function layout() {
    const ratio = scale();
    const { width, height, top } = el('new').getBoundingClientRect();
    const w = Math.max(8, Math.min(width * 0.99, height * (comparing ? 1.37 : 1.6)));
    const px = Math.min(2400, Math.round((w * ratio) / 8) * 8);
    for (const o of [canvas, old]) {
      o.style.width = w + 'px';
      o.style.height = w / 1.6 + 'px';
    }
    old.width = px;
    old.height = (px * 5) / 8;
    stage.size(px, (px * 5) / 8);
    sky.width = Math.round(app.clientWidth * ratio);
    sky.height = Math.round(app.clientHeight * ratio);
    const bg = sky.getContext('2d');
    const stacked = comparing && el('old').offsetTop !== el('new').offsetTop;
    const ground = top - app.getBoundingClientRect().top + height / 2 + (w / 1.6) * 0.36;
    studio(bg, sky.width, sky.height, comparing && !stacked ? 2 : 1, ground / app.clientHeight);
    dirty = true;
  }
  function draw() {
    dirty = false;
    let params = { az, el: elv };
    if (close) {
      stage.cat.seek(frame);
      const { x, y, z } = stage.cat.joint.head.p;
      Object.assign(params, { height: 1.805, x, focus: y + 0.048, z });
    } else {
      // Allow extra room when the line of sight raises the distant tail.
      const rise = Math.max(0, elv - 9);
      params.height = 2.9 + 0.048 * rise;
    }
    stage.render(frame, params);
    if (comparing) reference(frame);
    if (oldFrame !== frame) {
      oldFrame = frame;
      const phase = phaseAt(frame);
      timeline.value = frame;
      timeline.style.setProperty('--t', (frame * 100) / (frames - 1) + '%');
      el('phase').textContent = phase;
      el('clock').textContent = seconds(frame) + ' / ' + seconds(frames) + ' sn';
      timeline.setAttribute(
        'aria-valuetext',
        phase + ', ' + (frame + 1) + '. kare, ' + seconds(frame) + ' saniye',
      );
      timeline.title = frame + 1 + ' / ' + frames;
      for (const button of chapters)
        button.setAttribute('aria-current', String(button.textContent === phase));
    }
  }
  function play(value) {
    playing = value;
    time = performance.now() - (frame * 1000) / (fps * rate);
    const name = value ? 'Duraklat' : 'Oynat';
    el('play').setAttribute('aria-label', name);
    el('play').title = name + ' (boşluk)';
    el('play')
      .querySelector('path')
      .setAttribute('d', value ? 'M6 4h4v16H6zm8 0h4v16h-4z' : 'M6 3 21 12 6 21Z');
  }
  function seek(f) {
    play(false);
    frame = (f + frames) % frames;
    dirty = true;
  }
  function select(a) {
    az = a;
    elv = 6;
    const selected = views.find((b) => Number(b.dataset.angle) === az);
    close = selected.hasAttribute('data-close');
    app.classList.toggle('close', close);
    for (const b of views) pressed(b, b === selected);
    dirty = true;
  }
  function mode(pair) {
    comparing = pair;
    el('old').hidden = !pair;
    app.classList.toggle('pair', pair);
    pressed(el('solo'), !pair);
    pressed(el('compare'), pair);
    if (pair) select(-63);
    layout();
  }
  if (refUrls.length === frames) {
    el('modes').hidden = false;
    el('solo').onclick = () => mode(false);
    el('compare').onclick = () => mode(true);
    prefetch(0);
  }
  el('play').onclick = () => play(!playing);
  el('speed').onclick = () => {
    rate = rate === 1 ? 0.5 : rate === 0.5 ? 0.25 : 1;
    el('speed').textContent = String(rate).replace('.', ',') + '×';
    play(playing);
  };
  el('bones').onclick = () => {
    stage.helper.visible = !stage.helper.visible;
    pressed(el('bones'), stage.helper.visible);
    dirty = true;
  };
  timeline.oninput = () => seek(+timeline.value);
  timeline.onpointerdown = () => play(false);
  for (const button of chapters) button.onclick = () => seek(+button.dataset.frame);
  for (const button of views) button.onclick = () => select(+button.dataset.angle);
  canvas.onpointerdown = (e) => {
    canvas.setPointerCapture(e.pointerId);
    drag = { x: e.clientX, y: e.clientY, az, elv, id: e.pointerId };
  };
  canvas.onpointermove = (e) => {
    if (drag?.id !== e.pointerId) return;
    const ratio = 258 / canvas.clientWidth;
    az = drag.az - (e.clientX - drag.x) * ratio;
    elv = Math.max(2, Math.min(29, drag.elv + (e.clientY - drag.y) * ratio * 0.44));
    for (const b of views) pressed(b, false);
    dirty = true;
  };
  canvas.onlostpointercapture = () => {
    drag = null;
  };
  canvas.ondblclick = () => select(-63);
  document.addEventListener('keydown', (e) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.code === 'Space' && !e.target.closest('button')) play(!playing);
    else if (e.key === 'ArrowLeft') seek(frame - 1);
    else if (e.key === 'ArrowRight') seek(frame + 1);
    else if (e.key === 'Home') seek(0);
    else if (e.key === 'End') seek(frames - 1);
    else return;
    e.preventDefault();
  });
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) play(playing);
  });
  function tick(now) {
    if (playing && !document.hidden) {
      const next = Math.floor((Math.max(0, now - time) * rate * fps) / 1000) % frames;
      if (next !== frame) dirty = true;
      frame = next;
    }
    if (dirty) draw();
    requestAnimationFrame(tick);
  }
  new ResizeObserver(layout).observe(app);
  new ResizeObserver(layout).observe(el('new'));
  layout();
  play(false);
  draw();
  requestAnimationFrame(tick);
}
try {
  viewer();
} catch (error) {
  el('error').hidden = false;
  for (const id of ['new', 'dock', 'modes']) el(id).hidden = true;
  console.error(error);
}
