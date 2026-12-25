// The moving Kiri, drawn in a worker so that the page itself never waits for the model.
import { Companion } from 'rig/companion.js';
import { createStage } from 'rig/scene.js';
import { Coats } from './coats.js';
import { sew } from './tailor.js';

// scene.js paints one small shadow on a canvas element.
self.document = { createElement: () => new OffscreenCanvas(1, 1) };

// The pose of the still pictures, src/assets/kiri-*.webp and .avif.
const POSE = { x: 0.42, y: 0.05, clock: 2 };
const TURN = 0.32;
const LONGEST_STEP = 0.05;
const WARM_UP = 1500;
const SAMPLE = 45;
const SLOW = 0.03;
const TOO_SLOW = 0.042;
const FRAMES_TO_ARRIVE = 3;

let stage, gl, kiri, coats, view;
let chosen;
let size = 0;
let scale = 1;
let isNear = true;
// Until the page says that the canvas has taken over, Kiri holds the pose of the picture.
let isLive = false;
let isLeaving = false;
let request = 0;
let offer = 0;
let last = 0;
let started = 0;
let spent = 0;
let frames = 0;

const strikePose = () => {
  kiri.look(POSE.x, POSE.y);
  kiri.aimX = kiri.eyeX = POSE.x;
  kiri.aimY = kiri.eyeY = POSE.y;
  kiri.speedX = kiri.speedY = 0;
  kiri.clock = POSE.clock;
};

const fit = () => {
  const pixels = Math.round(size * scale);
  stage.size(pixels, pixels);
};

const draw = (dt) => {
  if (isLive) kiri.tick(dt);
  else kiri.elapsed += dt;
  kiri.animate(stage.cat);
  if (kiri.blend) {
    const x = kiri.elapsed / TURN;
    if (x < 1) kiri.blend(1 - x * x * (3 - 2 * x));
    else kiri.blend = null;
  }
  coats.tick(dt);
  stage.display(view);
};

const dress = () => {
  const cut = coats.sewn.get(chosen);
  if (!cut || cut === coats.worn || coats.isMelting) return;
  if (isLive || !cut.isRough) coats.wear(cut, request > 0);
};

const stop = () => {
  cancelAnimationFrame(request);
  request = 0;
};

const leave = () => {
  isLive = false;
  isLeaving = true;
  kiri.enter('awake');
  strikePose();
};

// A slow graphics chip gets a smaller picture first and the still one in the end.
const watchSpeed = (now, step) => {
  if (now - started < WARM_UP || step > 1) return;
  spent += step;
  frames++;
  if (frames < SAMPLE) return;
  const mean = spent / frames;
  spent = frames = 0;
  if (mean < SLOW) return;
  if (scale > 0.55) {
    scale *= 0.75;
    fit();
  } else if (mean > TOO_SLOW) {
    leave();
  }
};

const frame = (now) => {
  request = requestAnimationFrame(frame);
  const step = Math.max(0, now - last) / 1000;
  last = now;
  dress();
  draw(Math.min(LONGEST_STEP, step));
  if (!isLeaving) {
    watchSpeed(now, step);
  } else if (!kiri.blend) {
    stop();
    postMessage({ slow: true });
  }
};

const run = () => {
  if (request || !isLive || !isNear) return;
  last = started = performance.now();
  spent = frames = 0;
  request = requestAnimationFrame(frame);
};

const pause = () => {
  if (isLeaving) return;
  stop();
  coats.tick(1);
};

// New paint can reach the screen late, and until then the canvas still shows the last coat. The
// page hears of it once it has arrived.
const offerCanvas = () => {
  const { coat } = coats.worn;
  const drawn = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
  gl.flush();
  let left = FRAMES_TO_ARRIVE;
  const wait = () => {
    if (gl.getSyncParameter(drawn, gl.SYNC_STATUS) === gl.SIGNALED) left--;
    if (left > 0) offer = requestAnimationFrame(wait);
    else postMessage({ coat });
  };
  cancelAnimationFrame(offer);
  offer = requestAnimationFrame(wait);
};

const change = () => {
  if (request) return;
  dress();
  draw(0);
  if (!isLive && coats.worn.coat === chosen) offerCanvas();
};

const open = ({ canvas, ...scene }) => {
  canvas.addEventListener('webglcontextlost', () => postMessage({ error: 'The canvas is gone' }));
  ({ size, coat: chosen, view } = scene);
  stage = createStage(canvas, chosen);
  gl = canvas.getContext('webgl2');
  kiri = new Companion(stage.cat);
  coats = new Coats(stage.cat);
  strikePose();
  fit();
  draw(0);
  postMessage({ ready: true });
  offerCanvas();
};

onmessage = ({ data }) => {
  if (data.canvas) {
    open(data);
    return;
  }
  if (data.coat) chosen = data.coat;
  if (data.sew) sew(data.sew, () => chosen);
  if (!stage || isLeaving) return;

  if (data.look) kiri.look(...data.look);
  if (data.stroke !== undefined) kiri.stroke(data.stroke);
  if (data.cut) coats.add(data.cut);
  if (data.coat || data.cut?.coat === chosen) change();
  if (data.size) {
    size = data.size;
    fit();
    if (!request) draw(0);
  }
  if (data.near !== undefined) isNear = data.near;
  if (data.play) isLive = true;
  if (isNear) run();
  else pause();
};
