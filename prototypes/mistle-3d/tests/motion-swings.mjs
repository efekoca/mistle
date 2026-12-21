// Identify reversals after a minimum excursion, keeping the actual extremum's
// index. The rig samples in world units and the desktop capture in pixels.
export function analyzeSwings(vals, tol) {
  let dir = 0;
  let lo = vals[0];
  let hi = vals[0];
  let loIdx = 0;
  let hiIdx = 0;
  let ups = 0;
  let downs = 0;
  const turns = [];
  for (let i = 1; i < vals.length; i++) {
    const x = vals[i];
    if (!dir) {
      if (x < lo) { lo = x; loIdx = i; }
      if (x > hi) { hi = x; hiIdx = i; }
      if (x - lo >= tol) {
        dir = 1;
        ups = 1;
        hi = x;
        hiIdx = i;
      } else if (hi - x >= tol) {
        dir = -1;
        downs = 1;
        lo = x;
        loIdx = i;
      }
    } else if (dir > 0) {
      if (x > hi) { hi = x; hiIdx = i; }
      else if (hi - x >= tol) {
        turns.push({ kind: 'peak', tick: hiIdx, value: hi });
        dir = -1;
        downs++;
        lo = x;
        loIdx = i;
      }
    } else if (x < lo) {
      lo = x;
      loIdx = i;
    } else if (x - lo >= tol) {
      turns.push({ kind: 'trough', tick: loIdx, value: lo });
      dir = 1;
      ups++;
      hi = x;
      hiIdx = i;
    }
  }
  return { ups, downs, turns };
}
