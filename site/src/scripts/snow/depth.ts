import { clamp, smoothstep } from '../lib/math';
import { wobble } from './bumps';
import { density } from './density';
import { OPEN_AIR } from './outline';

export interface Bed {
    ground: Float32Array;
    depth: number;
    seed: number;
    isText: boolean;
}

export interface Room {
    tops: Float32Array;
    pits: Float32Array;
    banks: Float32Array;
}

interface Profile {
    ground: Float32Array;
    step: number;
    cliff: number;
    toLeftDrop: Float32Array;
    toRightDrop: Float32Array;
}

interface Notch {
    bottom: number;
    left: number;
    right: number;
    rise: number;
}

const coarsen = (ground: Float32Array, perCell: number): Float32Array => {
    const cells = new Float32Array(Math.ceil(ground.length / perCell));
    for (let i = 0; i < cells.length; i++) {
        let highest = OPEN_AIR * 10;
        for (let k = 0; k < perCell; k++) {
            highest = Math.min(highest, ground[Math.min(ground.length - 1, i * perCell + k)]);
        }
        cells[i] = highest >= OPEN_AIR ? OPEN_AIR * 10 : highest / density;
    }
    return cells;
};

const distanceToDrop = (
    ground: Float32Array,
    step: number,
    cliff: number,
    direction: 1 | -1,
): Float32Array => {
    const count = ground.length;
    const distances = new Float32Array(count);
    const first = direction > 0 ? 0 : count - 1;
    let distance = 1e4;
    for (let i = first; i >= 0 && i < count; i += direction) {
        if (ground[i] > OPEN_AIR) {
            distance = 0;
            continue;
        }
        if (i === first || ground[i - direction] - ground[i] > cliff) distance = 0;
        distances[i] = distance;
        distance += step;
    }
    return distances;
};

const flatness = ({ ground, step, cliff }: Profile, depth: number): Float32Array => {
    const count = ground.length;
    const flat = new Float32Array(count);
    const span = Math.max(2, Math.round((depth * 0.16) / step));
    const breaks = (i: number, next: number): boolean =>
        ground[i] > OPEN_AIR || Math.abs(ground[i] - ground[next]) > cliff;
    for (let i = 0; i < count; i++) {
        if (ground[i] > OPEN_AIR) continue;
        let left = Math.max(0, i - span);
        let right = Math.min(count - 1, i + span);
        while (left < i && breaks(left, left + 1)) left++;
        while (right > i && breaks(right, right - 1)) right--;
        const run = (right - left) * step;
        const slope = right > left ? Math.abs(ground[right] - ground[left]) / run : 0;
        flat[i] = 1 - smoothstep(0.6, 1.4, slope);
    }
    return flat;
};

const layOnTops = (profile: Profile, { depth, seed, isText }: Bed): Float32Array => {
    const { ground, step, toLeftDrop, toRightDrop } = profile;
    const flat = flatness(profile, depth);
    const shoulder = depth * 0.85;
    const heights = new Float32Array(ground.length);
    for (let i = 0; i < ground.length; i++) {
        if (ground[i] > OPEN_AIR) continue;
        const t = clamp(Math.min(toLeftDrop[i], toRightDrop[i]) / shoulder, 0, 1);
        const round = Math.sqrt(1 - (1 - t) * (1 - t));
        const uneven = isText
            ? 1 + 0.2 * wobble(i * step, seed)
            : 0.86 + 0.46 * wobble(i * step * 0.34, seed) + 0.035 * wobble(i * step * 1.1, seed);
        heights[i] = depth * uneven * flat[i] * round;
    }
    return heights;
};

const findNotches = ({ ground, step }: Profile, depth: number): Notch[] => {
    const notches: Notch[] = [];
    const reach = depth * 0.62;
    for (let i = 1; i < ground.length - 1; i++) {
        const here = ground[i];
        if (here > OPEN_AIR || here < ground[i - 1] || here < ground[i + 1]) continue;

        const climb = (direction: 1 | -1): number => {
            let to = i;
            while (Math.abs(to - i) * step < reach && ground[to + direction] <= ground[to] + 0.5) {
                to += direction;
            }
            return to;
        };
        const left = climb(-1);
        const right = climb(1);
        const rise = here - Math.max(ground[left], ground[right]);
        if (rise >= depth * 0.4) notches.push({ bottom: i, left, right, rise });
    }
    return notches;
};

const fillJoint = (
    heights: Float32Array,
    ground: Float32Array,
    notch: Notch,
    dip: number,
): void => {
    const { bottom, left, right, rise } = notch;
    const half = Math.max(1, right - bottom, bottom - left);
    for (let k = left; k <= right; k++) {
        const surface = ground[bottom] - rise + dip * (1 - Math.pow((k - bottom) / half, 2));
        heights[k] = Math.max(heights[k], ground[k] - surface);
    }
};

const smoothSurface = (heights: Float32Array, profile: Profile, depth: number): void => {
    const { ground, step, cliff, toLeftDrop, toRightDrop } = profile;
    const count = ground.length;
    const reach = Math.max(1, Math.round((depth * 0.14) / step));
    const smooth = new Float32Array(count);
    const isWall = (i: number, from: number): boolean =>
        ground[i] > OPEN_AIR || ground[i] - ground[from < 0 || from >= count ? i : from] > cliff;

    for (let pass = 0; pass < 3; pass++) {
        for (let i = 0; i < count; i++) {
            if (ground[i] > OPEN_AIR) continue;
            let sum = 0;
            let weights = 0;
            for (let direction = -1; direction <= 1; direction += 2) {
                for (let k = direction < 0 ? 1 : 0; k <= reach; k++) {
                    const at = i + direction * k;
                    if (at < 0 || at >= count || isWall(at, at - direction)) break;
                    const weight = reach + 1 - k;
                    sum += heights[at] * weight;
                    weights += weight;
                }
            }
            smooth[i] = weights ? sum / weights : heights[i];
        }
        for (let i = 0; i < count; i++) {
            if (ground[i] >= OPEN_AIR) continue;
            const atEdge = toLeftDrop[i] < 1.2 * step || toRightDrop[i] < 1.2 * step;
            heights[i] = Math.min(smooth[i], depth * 1.3) * (atEdge ? 0.7 : 1);
        }
    }
};

export const roomForSnow = (bed: Bed): Room => {
    const { depth, isText } = bed;
    const perCell = isText ? 1 : Math.max(1, Math.round(density));
    const step = perCell / density;
    const ground = coarsen(bed.ground, perCell);
    const cliff = depth * 0.42;
    const profile: Profile = {
        ground,
        step,
        cliff,
        toLeftDrop: distanceToDrop(ground, step, cliff, 1),
        toRightDrop: distanceToDrop(ground, step, cliff, -1),
    };

    const tops = layOnTops(profile, bed);
    const pits = new Float32Array(ground.length);
    const banks = new Float32Array(ground.length);
    for (const notch of findNotches(profile, depth)) {
        if (notch.rise < depth) {
            fillJoint(tops, ground, notch, depth * 0.1);
            continue;
        }
        for (let i = notch.left; i <= notch.right; i++) {
            const bank = ground[notch.bottom] - ground[i];
            pits[i] = depth * (1 - 0.25 * Math.pow(bank / depth, 2));
            banks[i] = bank;
        }
    }
    smoothSurface(tops, profile, depth);
    for (let i = 0; i < tops.length; i++) {
        tops[i] *= smoothstep(depth * 0.07, depth * 0.2, tops[i]);
    }

    const last = ground.length - 1;
    const refine = (cells: Float32Array): Float32Array =>
        bed.ground.map((y, x) => {
            if (y > OPEN_AIR) return 0;
            const cell = Math.min(last, (x / perCell) | 0);
            let next = Math.min(last, cell + 1);
            if (ground[next] > OPEN_AIR || Math.abs(ground[next] - ground[cell]) > cliff) {
                next = cell;
            }
            return (cells[cell] + (cells[next] - cells[cell]) * (x / perCell - cell)) * density;
        });
    return { tops: refine(tops), pits: refine(pits), banks: refine(banks) };
};
