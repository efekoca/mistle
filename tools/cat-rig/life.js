import { groomingTongue, wash } from './life-wash.js';
import { resetWash } from './life-wash-sleeve.js';
import { resetScratch, scratch } from './life-scratch.js';
import { preen } from './life-preen.js';
import { watch } from './life-watch.js';

export const lifeTracks = {
  wash: 229,
  scratch: 133,
  preen: 145,
  watch: 157,
};

const actions = { wash, scratch, preen, watch };
const tongues = new WeakMap();

export function lifeTongue(cat) {
  let update = tongues.get(cat);
  if (!update) {
    update = groomingTongue(cat);
    tongues.set(cat, update);
  }
  return update;
}

function setTongue(cat, amount) {
  const clamped = amount > 0 ? amount : 0;
  const update = clamped > 0 ? lifeTongue(cat) : tongues.get(cat);
  if (!update) return;
  update(clamped);
  cat.root.updateMatrixWorld(true);
}

// Restore the seated foreleg and clear the grooming and scratch attachments.
export function clearLife(cat) {
  resetWash(cat);
  setTongue(cat, 0);
  resetScratch(cat);
  cat.root.updateMatrixWorld(true);
}

export function desktopLife(cat, id, u) {
  if (!Object.hasOwn(actions, id)) throw new RangeError('Unknown life clip ' + id);
  if (!Number.isFinite(u)) throw new RangeError('Expected finite normalized time u, got ' + u);
  if (id === 'scratch' || id === 'preen') resetWash(cat);
  if (id === 'wash' || id === 'preen') {
    resetScratch(cat);
    const amount = actions[id](cat, u);
    if (typeof amount !== 'number' || !Number.isFinite(amount)) {
      throw new RangeError('Expected finite tongue amount from ' + id + ', got ' + amount);
    }
    setTongue(cat, amount);
    return amount;
  }
  if (id === 'scratch') {
    setTongue(cat, 0);
    actions.scratch(cat, u);
    cat.root.updateMatrixWorld(true);
    return 0;
  }
  clearLife(cat);
  actions.watch(cat, u);
  return 0;
}

export { groomingTongue, preen, resetScratch, scratch, wash, watch };
