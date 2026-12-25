import { clamp } from '../lib/math';
import { COLUMN, COLUMNS, sample } from './geometry';
import { noise } from './noise';
import { FIRST, footLine, roofLine } from './outlines';
import type { Progress } from './progress';

const GRAVITY = 1900;
const TOP_SPEED = 1500;
const REST_BEFORE_GROWTH = 5;
const GROWTH_LASTS = 12;
const BELOW_FOOT = 8;
const SMOOTHING = 9;

export interface Fall {
    amount: number;
    columns: number[];
}

const createRow = (): Float32Array => new Float32Array(COLUMNS);

const average = (from: Float32Array, to: Float32Array): void => {
    let sum = 0;
    for (let j = -SMOOTHING; j <= SMOOTHING; j++) sum += from[Math.max(FIRST, FIRST + j)];
    for (let i = FIRST; i < COLUMNS; i++) {
        to[i] = sum / (SMOOTHING * 2 + 1);
        sum +=
            from[Math.min(COLUMNS - 1, i + SMOOTHING + 1)] - from[Math.max(FIRST, i - SMOOTHING)];
    }
};

export class Drift {
    readonly roof = createRow();
    readonly foot = createRow();
    readonly top = createRow();
    readonly sunk = createRow();

    private readonly level = createRow();
    private readonly goal = createRow();
    private readonly speed = createRow();
    private readonly rest = createRow();
    private readonly moved = new Uint8Array(COLUMNS);
    private readonly steepness = createRow();
    private readonly crumbs = createRow();
    private readonly swell = createRow();

    constructor() {
        for (let i = 0; i < COLUMNS; i++) {
            this.roof[i] = this.level[i] = this.goal[i] = sample(roofLine, i - FIRST);
            this.foot[i] = i < FIRST ? this.roof[i] : sample(footLine, (i - FIRST) / 10) + 4;
            this.steepness[i] = 2.3 + noise(i * 0.06, 40) * 1.7;
            this.swell[i] = noise(i * 0.05, 0) * 34;
            this.crumbs[i] = (noise(i * 0.14, 9) + 0.5) * 9 + (noise(i * 0.42, 21) + 0.5) * 7;
        }
    }

    get isWhole(): boolean {
        return !this.moved.includes(1);
    }

    depthAt(column: number): number {
        return sample(this.foot, column) - sample(this.roof, column) - sample(this.sunk, column);
    }

    surfaceOf(column: number): number {
        return Math.min(this.foot[column], this.level[column]);
    }

    levelOf(column: number): number {
        return this.level[column];
    }

    dig(x: number, y: number, radius: number): boolean {
        const { foot, level, goal, rest, moved } = this;
        const last = Math.min(COLUMNS - 1, (x + radius) / COLUMN);
        let hasHit = false;
        for (let i = Math.max(FIRST, Math.ceil((x - radius) / COLUMN)); i <= last; i++) {
            const off = i * COLUMN - x;
            const reach = Math.sqrt(Math.max(0, radius * radius - off * off));
            const highest = y - reach * 0.5;
            const lowest = y + reach;
            if (lowest < level[i] || highest > foot[i] || level[i] >= foot[i]) {
                if (highest < foot[i]) rest[i] = 0;
                continue;
            }
            goal[i] = Math.max(
                goal[i],
                lowest > foot[i] - BELOW_FOOT ? foot[i] + BELOW_FOOT : lowest,
            );
            moved[i] = 1;
            rest[i] = 0;
            hasHit = true;
        }
        return hasHit;
    }

    slide(): void {
        for (let i = FIRST + 1; i < COLUMNS; i++) this.follow(i, i - 1);
        for (let i = COLUMNS - 2; i >= FIRST; i--) this.follow(i, i + 1);
    }

    sink(dt: number, growing: number, progress: Progress): Fall {
        const { roof, foot, level, goal, speed, rest, moved } = this;
        const fall: Fall = { amount: 0, columns: [] };
        for (let i = FIRST; i < COLUMNS; i++) {
            if (!moved[i]) continue;
            if (goal[i] > level[i]) {
                speed[i] = Math.min(TOP_SPEED, speed[i] + GRAVITY * dt);
                const step = Math.min(goal[i] - level[i], speed[i] * dt);
                level[i] += step;
                rest[i] = 0;
                fall.amount += step * COLUMN;
                fall.columns.push(i);
                progress.isMoving = progress.hasChanged = true;
                continue;
            }
            speed[i] = 0;
            rest[i] += growing;
            if (rest[i] <= REST_BEFORE_GROWTH) continue;
            progress.hasChanged = true;
            level[i] = goal[i] = level[i] - ((foot[i] - roof[i] + 20) / GROWTH_LASTS) * growing;
            if (level[i] > roof[i]) continue;
            level[i] = goal[i] = roof[i];
            moved[i] = 0;
        }
        return fall;
    }

    finishSinking(): void {
        this.level.set(this.goal);
    }

    updateSurface(): void {
        const { roof, foot, top, sunk, level, moved, swell, crumbs } = this;
        const raw = createRow();
        for (let i = FIRST; i < COLUMNS; i++) {
            if (!moved[i]) continue;
            const down = level[i] - roof[i];
            const left = foot[i] - level[i];
            raw[i] = down + swell[i] * clamp(down / 90, 0, 1) * clamp(left / 60, 0, 1);
        }
        average(raw, sunk);
        average(sunk, top);
        for (let i = FIRST; i < COLUMNS; i++) {
            sunk[i] = top[i] < 0.05 ? 0 : top[i];
            const surface = roof[i] + sunk[i];
            const rough =
                crumbs[i] * clamp(sunk[i] / 40, 0, 1) * clamp((foot[i] - surface) / 50, 0, 1);
            top[i] = Math.min(foot[i] + 3, surface + rough);
        }
    }

    rehearse(paint: () => void): void {
        this.moved.fill(1, 500, 700);
        this.level.fill(400, 500, 700);
        paint();
        this.moved.fill(0);
        this.level.set(this.roof);
    }

    private follow(column: number, neighbour: number): void {
        const { foot, goal, rest, moved, steepness } = this;
        if (!moved[neighbour] || rest[neighbour] > 0.05) return;
        const lowest = Math.min(goal[neighbour] - steepness[column], foot[column] + BELOW_FOOT);
        if (lowest <= goal[column] + 0.5) return;
        goal[column] = lowest;
        moved[column] = 1;
        rest[column] = 0;
    }
}
