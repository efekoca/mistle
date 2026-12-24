// Each row opens into the same half reach. The live player owns both
// endpoints, so it can start on the actual stride and soften the extension.
const phases = (id, n, half = false) => Array.from({ length: n }, (_, i) => [id, (i + (half ? 0.5 : 1)) / n]);
const samples = (id, last, ...indices) => indices.map((i) => [id, i / last]);
const rows = {
  reachWalk: [9, phases('walk', 24, true)],
  reachStep: [9, [...phases('start', 12, true), ...phases('stop', 12, true)]],
  reachBody: [12, [
    ['stand', 0], ['rest', 0], ...samples('rise', 25, 8, 10, 18), ...samples('sit', 33, 8, 12, 16),
    ...samples('stretch', 109, 10, 13, 16, 26, 28, 30, 36, 52, 67, 73, 75, 84),
  ]],
  reachTurn: [12, [...phases('turn', 10), ...phases('turnOut', 10)]],
  reachPivot: [12, [...phases('sitTurn', 7), ...phases('sitTurnOut', 7), ...phases('front', 6)]],
  reachRest: [15, [
    ['rest', 0], ...samples('loaf', 56, 11, 22, 30, 40, 56), ...samples('curl', 86, 33, 41, 55),
    ['sleep', 0], ...samples('wake', 132, 34, 49, 76, 85, 92, 102),
  ]],
  reachLife: [15, [
    ['rest', 0], ...samples('wash', 228, 19, 26, 94, 98, 102, 145, 163, 176, 205, 212),
    ...samples('scratch', 132, 21, 26, 39, 99), ['preen', 0.285],
  ]],
};
// Out of the escape from the snowplow. The app turns the wall's rows level as they open.
const escapes = {
  reachWall: [12, [['climb', 0], ['clingOut', 0], ['passIn', 0.5], ['clingIn', 0]]],
  reachDash: [8, phases('dash', 5)],
};
const counts = (group) => Object.fromEntries(Object.entries(group).map(([id, [steps, starts]]) => [id, steps * starts.length]));
export const fallTracks = { ...counts(rows), brace: 25, ...counts(escapes) };

export function fallEntry(track, i) {
  const row = { ...rows, ...escapes }[track];
  if (!row) return;
  const [steps, starts] = row;
  const [id, phase] = starts[Math.floor(i / steps)];
  return { id, phase, t: (1 + i % steps) / (steps + 1) };
}
