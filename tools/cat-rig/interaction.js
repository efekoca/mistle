import { Companion } from './companion.js';
import { fps } from './motion.js';
import { playFrames } from './play.js';
import { Drag, hitTest, projection } from './gesture.js';

const $ = (id) => document.getElementById(id);
const prompts = {
  awake: 'Başını okşa veya topu ona doğru sürükle.',
  held: 'Topu kediye doğru bırak.',
  sleep: 'Uyandırmadan da sevebilirsin.',
  down: 'Uykuya dalıyor…',
  up: 'Uyanıyor…',
  toss: 'Kartopuyla oynuyor.',
  drop: 'Topun durmasını bekliyor.',
};
export function interaction({ winter, screen, mark, limited }, extra) {
  const { cat } = winter.stage;
  const c = extra?.companion ?? new Companion(cat, limited);
  const draw =
    extra?.draw ??
    ((state) =>
      winter.draw({
        ...state,
        id: 'play',
        frame: (c.clock * fps) % playFrames,
        az: -63,
        act: (cat, b) => c.pose(cat, b),
      }));
  const controls = $('interaction'),
    hint = $('hint'),
    pet = $('pet'),
    roll = $('roll'),
    sleep = $('sleep');
  const label = screen.getAttribute('aria-label');
  let active = false,
    contact,
    view;
  const buttons = extra?.bind(command);
  function sync() {
    const mode = c.held ? 'held' : c.mode;
    const cue =
      c.pet > 0.15 && c.resting && !c.held
        ? c.phase
        : (extra?.prompt?.(mode, contact?.grip) ?? prompts[mode] ?? c.phase);
    extra?.sync();
    if (hint.textContent !== cue) hint.textContent = cue;
    if (controls.dataset.mode === mode) return;
    controls.dataset.mode = mode;
    pet.disabled = !c.canPet;
    sleep.disabled = !c.resting || c.held;
    roll.disabled = !c.ballReady;
    const text = mode === 'sleep' ? 'Uyandır' : 'Uyut';
    sleep.querySelector('span').textContent = text;
    sleep.title = text + ' (U)';
    if (!contact) screen.style.cursor = 'default';
  }
  function command(fn) {
    if (!active || contact) return;
    fn();
    sync();
    mark();
  }
  pet.onclick = () => command(() => c.stroke(0.54));
  roll.onclick = () => command(() => c.roll());
  sleep.onclick = () => command(() => c.sleep());

  function point(e) {
    const box = screen.getBoundingClientRect();
    const ratio = screen.width / box.width;
    return {
      x: (e.clientX - box.left) * ratio,
      y: ((e.clientY - box.top) * screen.height) / box.height,
      ratio,
    };
  }
  function target(p, e) {
    return hitTest(
      view,
      p,
      c,
      Math.max(e.pointerType === 'touch' ? 8 * p.ratio : 3 * p.ratio, 16 * p.ratio - 0.29 * view.scale),
    );
  }
  function aim(p, petting = false) {
    const head = view.project(cat.joint.head.p);
    const dx = (p.x - head.x) / view.scale,
      dy = (head.y - p.y) / view.scale;
    if (petting) c.stroke(dx / 0.67);
    if (c.mode === 'awake' || c.mode === 'stroll') c.look(Math.tanh(dx / 1.38), Math.tanh(dy / 1.12));
  }
  function moveBall(p, time) {
    const { z, y } = contact.drag.move(p, time);
    if (contact.drag.moved) c.drag(z, y);
  }
  function moveBody(p) {
    const grip = contact.grip;
    const dx = p.x - grip.start.x,
      dy = p.y - grip.start.y;
    if (!grip.lifted) {
      if (Math.hypot(dx, dy) < 4 * p.ratio || !c.pickUp()) return;
      grip.lifted = true;
      sync();
    }
    const d = grip.view.displacement(dx, dy);
    // A sideways drag also clears the snow. Lowering the hand below
    // the starting level sets the kitten down without an extra click.
    const lift = grip.y + d.dy;
    c.guide(grip.z + d.dz, Math.max(lift, Math.min(0.43, 0.16 + Math.abs(d.dz) * 0.7)));
    return lift < -0.1 && c.lift?.height > 0.14;
  }
  screen.addEventListener('pointerdown', (e) => {
    if (!active || !view || contact || e.button !== 0 || !e.isPrimary) return;
    c.engage?.();
    const p = point(e),
      hit = target(p, e);
    if (!hit) {
      if (extra?.sky?.(p, view)) {
        e.preventDefault();
        sync();
        mark();
      }
      return;
    }
    e.preventDefault();
    screen.setPointerCapture(e.pointerId);
    contact = { id: e.pointerId, since: e.timeStamp, petAt: p };
    if (hit === 'ball') {
      c.take();
      contact.drag = new Drag(view, p, e.timeStamp, c.ball, p.ratio);
      screen.style.cursor = 'grabbing';
    } else if (hit === 'body') {
      contact.grip = { start: p, view, z: c.offset, y: c.lift?.height ?? 0, lifted: c.mode === 'carry' };
      screen.style.cursor = 'grabbing';
    } else {
      aim(p, true);
      screen.style.cursor = 'pointer';
    }
    sync();
    mark();
  });
  screen.addEventListener('pointermove', (e) => {
    if (!active || !view || !e.isPrimary || (contact && contact.id !== e.pointerId)) return;
    c.engage?.();
    const p = point(e);
    if (contact?.drag) moveBall(p, e.timeStamp);
    else if (contact?.grip) {
      if (moveBody(p)) finish();
    } else {
      const hit = target(p, e);
      const fur = hit === 'pet' || hit === 'body';
      if (contact) contact.petAt = fur ? p : null;
      aim(p, contact && fur);
      screen.style.cursor = hit === 'ball' || hit === 'body' ? 'grab' : hit === 'pet' ? 'pointer' : 'default';
    }
    mark();
  });
  function finish(e) {
    if (!contact || (e && contact.id !== e.pointerId)) return;
    if (contact.grip) {
      const released = e?.type === 'pointerup';
      if (released) moveBody(point(e));
      if (contact.grip.lifted) c.lower(!released);
      else if (released) aim(contact.grip.start, true);
    } else if (contact.drag) {
      if (e?.type === 'pointerup') {
        moveBall(point(e), e.timeStamp);
        c.release(contact.drag.release(e.timeStamp));
      } else c.release({ cancel: true });
    }
    const { id } = contact;
    contact = null;
    if (screen.hasPointerCapture(id)) screen.releasePointerCapture(id);
    screen.style.cursor = 'default';
    if (e?.pointerType !== 'mouse') c.look(0, 0);
    sync();
    mark();
  }
  function cancel() {
    if (!active) return;
    finish();
    if (c.mode === 'carry') c.lower(true);
    c.look(0, 0);
    sync();
    mark();
  }
  for (const event of ['pointerup', 'pointercancel', 'lostpointercapture'])
    screen.addEventListener(event, finish);
  screen.addEventListener('pointerleave', () => {
    if (!contact && c.mode !== 'carry') cancel();
  });
  window.addEventListener('blur', cancel);
  window.addEventListener('resize', cancel);
  $('wide').addEventListener('click', cancel);
  return {
    reviews: extra?.reviews,
    get active() {
      return active;
    },
    cancel,
    select(value) {
      if (active && value && extra) return;
      cancel();
      active = value;
      view = null;
      controls.hidden = !active;
      extra?.select(active);
      $('player').hidden = active;
      screen.setAttribute(
        'aria-label',
        active ? (extra?.label ?? 'Başını okşa veya kartopunu kediye doğru sürükle.') : label,
      );
      screen.style.cursor = active ? 'default' : '';
      if (active) {
        c.reset();
        sync();
      }
    },
    keyboard(e) {
      if (!contact && extra?.navigate?.(e.key)) {
        e.preventDefault();
        mark();
        return;
      }
      if (e.repeat) return;
      if (e.key === 'Escape') return cancel();
      const action = { s: pet, t: roll, u: sleep, ...buttons }[e.key.toLowerCase()];
      if (action) {
        e.preventDefault();
        action.click();
      }
    },
    paint(dt, state, limited) {
      c.setMotion(limited);
      c.setSnow?.(state.snow);
      if (contact?.grip) c.engage();
      else if (contact?.petAt && !contact.drag && view && performance.now() - contact.since > 280) {
        aim(contact.petAt, true);
      }
      c.tick(dt);
      draw(state);
      view = projection(screen, winter);
      sync();
      return c.moving || state.snow;
    },
  };
}
