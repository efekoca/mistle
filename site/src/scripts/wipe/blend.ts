import { context2d, createCanvas } from '../lib/dom';
import { clamp } from '../lib/math';
import type { Cap } from './cap';
import type { Drift } from './drift';
import { type Area, COLUMN, COLUMNS, ease, join, sample } from './geometry';
import { FIRST } from './outlines';

const CELL = 2.5;
const WIDTH = 960;
const HEIGHT = 600;
const SPOT = 10;
const SPOTS_X = WIDTH / 4;
const SPOTS_Y = HEIGHT / 4;
const DRIFT = 1;
const FIRST_CAP = 2;

export class Blend {
    readonly canvas = createCanvas(WIDTH, HEIGHT);
    private readonly drift: Drift;
    private readonly caps: Cap[];
    private readonly context = context2d(this.canvas);
    private readonly mask = this.context.createImageData(WIDTH, HEIGHT);
    private readonly owner = new Uint8Array(WIDTH * HEIGHT);
    private readonly firmness = new Float32Array(WIDTH * HEIGHT);
    private readonly driftLight = new Float32Array(SPOTS_X * SPOTS_Y);
    private readonly capLights: Float32Array[];
    private readonly light = new Float32Array(SPOTS_X * SPOTS_Y);
    private readonly lightRow = new Float32Array(SPOTS_X);
    private readonly missingDrift = new Float32Array(WIDTH);
    private readonly spotOf = new Uint8Array(WIDTH);
    private readonly spotShare = new Float32Array(WIDTH);
    private lastArea: Area | null = null;

    constructor(drift: Drift, caps: Cap[]) {
        this.drift = drift;
        this.caps = caps;
        for (let x = 0; x < WIDTH; x++) {
            const spot = Math.max(0, x / 4 - 0.375);
            this.spotOf[x] = spot;
            this.spotShare[x] = spot - this.spotOf[x];
        }
        this.placeDrift();
        caps.forEach((cap, i) => this.placeCap(cap, FIRST_CAP + i));
        this.spreadDriftLight();
        this.capLights = caps.map((cap) => this.spreadCapLight(cap));
    }

    forget(): void {
        this.lastArea = null;
    }

    update(): Area | null {
        this.drift.updateSurface();
        const area = this.changedArea();
        const all = join(area, this.lastArea);
        this.lastArea = area;
        if (!all) return null;

        const left = clamp(Math.floor(all[0] / CELL), 0, WIDTH - 1);
        const top = clamp(Math.floor(all[1] / CELL), 0, HEIGHT - 1);
        const right = clamp(Math.ceil(all[2] / CELL), 0, WIDTH - 1);
        const bottom = clamp(Math.ceil(all[3] / CELL), 0, HEIGHT - 1);
        this.updateLight(left, top, right, bottom);
        this.updateMask(left, top, right, bottom);
        this.context.putImageData(this.mask, 0, 0, left, top, right - left + 1, bottom - top + 1);
        return all;
    }

    private placeDrift(): void {
        const { roof, foot } = this.drift;
        for (let x = Math.ceil((FIRST * COLUMN) / CELL); x < WIDTH; x++) {
            const column = (x * CELL) / COLUMN;
            const top = sample(roof, column) / CELL;
            const bottom = sample(foot, column) / CELL;
            for (let y = Math.max(0, Math.floor(top - 4)); y <= bottom; y++) {
                const at = y * WIDTH + x;
                this.owner[at] = DRIFT;
                this.firmness[at] = Math.min(
                    clamp((y - top + 3.5) / 2, 0, 1),
                    clamp(bottom - y, 0, 1),
                );
            }
        }
    }

    private placeCap({ left, right, top, rim }: Cap, owner: number): void {
        const end = right / CELL + 4;
        for (let x = Math.floor(left / CELL) - 4; x <= end; x++) {
            const column = (x * CELL - left) / COLUMN;
            const around = [column - 3, column, column + 3];
            const highest = Math.min(...around.map((i) => sample(top, i))) / CELL;
            const lowest = Math.max(...around.map((i) => sample(rim, i))) / CELL;
            const side = Math.max(0, Math.min(1, (x - left / CELL + 4) / 2, (end - x) / 2));
            for (let y = Math.floor(highest - 4); y <= lowest + 4; y++) {
                const at = y * WIDTH + x;
                this.owner[at] = owner;
                this.firmness[at] = Math.min(
                    clamp((y - highest + 3.5) / 2, 0, 1),
                    clamp((lowest + 3.5 - y) / 2, 0, 1),
                    side,
                );
            }
        }
    }

    private spreadDriftLight(): void {
        for (let i = 0; i < this.driftLight.length; i++) {
            const x = (i % SPOTS_X) * SPOT + SPOT / 2;
            const y = Math.floor(i / SPOTS_X) * SPOT + SPOT / 2;
            const below = Math.max(0, y - sample(this.drift.foot, x / COLUMN));
            this.driftLight[i] = Math.exp(-Math.pow(below / 85, 1.5));
        }
    }

    private spreadCapLight({ right, middle, left, highest, lowest, rim }: Cap): Float32Array {
        const light = new Float32Array(SPOTS_X * SPOTS_Y);
        const radiusX = (right - left) / 2;
        const radiusY = (lowest - highest) / 2;
        const shadowY = rim[rim.length - 1];
        for (let i = 0; i < light.length; i++) {
            const x = (i % SPOTS_X) * SPOT + SPOT / 2;
            const y = Math.floor(i / SPOTS_X) * SPOT + SPOT / 2;
            const from = Math.sqrt(
                Math.pow((x - middle) / radiusX, 2) +
                    Math.pow((y - highest - radiusY) / radiusY, 2),
            );
            const distance = (Math.max(0, from - 1) * (radiusX + radiusY)) / 2;
            const glow = Math.exp(-Math.pow(distance / 72, 2));
            const dx = x - right + 20;
            const dy = y - shadowY;
            const along = dx * 0.596 + dy * 0.803;
            const aside = dx * 0.803 - dy * 0.596;
            const shadow =
                along < -30
                    ? 0
                    : Math.exp(-Math.pow(aside / (52 + along * 0.13), 2)) *
                      clamp((along + 30) / 40, 0, 1) *
                      clamp((560 - along) / 160, 0, 1);
            light[i] = Math.max(glow, shadow);
        }
        return light;
    }

    private changedArea(): Area | null {
        const { roof, foot, sunk } = this.drift;
        let area: Area | null = null;
        for (let i = FIRST; i < COLUMNS; i++) {
            if (!sunk[i]) continue;
            const x = i * COLUMN;
            area = join(area, [x - 90, roof[i] - 12, x + 90, foot[i] + 290]);
        }
        for (const { grown, left, right, highest, lowest } of this.caps) {
            if (grown < 1)
                area = join(area, [left - 190, highest - 190, right + 480, lowest + 560]);
        }
        return area;
    }

    private updateLight(left: number, top: number, right: number, bottom: number): void {
        const { drift, caps, driftLight, capLights, light } = this;
        const { roof, foot, sunk } = drift;
        const missing = new Float32Array(SPOTS_X);
        const spread = new Float32Array(SPOTS_X);
        for (let x = 0; x < SPOTS_X; x++) {
            const i = Math.min(COLUMNS - 1, (x * SPOT) / COLUMN + 2);
            missing[x] = i < FIRST ? 0 : ease(sunk[i] / Math.max(8, foot[i] - roof[i]));
        }
        for (let x = 0; x < SPOTS_X; x++) {
            let sum = 0;
            for (let j = -4; j <= 4; j++) {
                sum += missing[clamp(x + j, 0, SPOTS_X - 1)] * (5 - Math.abs(j));
            }
            spread[x] = sum / 25;
        }

        const lastX = Math.min(SPOTS_X - 1, (right >> 2) + 1);
        const lastY = Math.min(SPOTS_Y - 1, (bottom >> 2) + 1);
        for (let y = Math.max(0, (top >> 2) - 1); y <= lastY; y++) {
            for (let x = Math.max(0, (left >> 2) - 1); x <= lastX; x++) {
                const i = y * SPOTS_X + x;
                let change = driftLight[i] * spread[x];
                let weight = driftLight[i];
                for (let n = 0; n < caps.length; n++) {
                    change += capLights[n][i] * caps[n].lightChange;
                    weight += capLights[n][i];
                }
                light[i] = change / Math.max(0.2, weight);
            }
        }
    }

    private updateMask(left: number, top: number, right: number, bottom: number): void {
        const { light, lightRow, missingDrift, spotOf, spotShare, owner, firmness } = this;
        const { data } = this.mask;
        const missingCaps = this.caps.map((cap) => cap.missing);
        for (let x = left; x <= right; x++) {
            const column = (x * CELL) / COLUMN;
            const sunk = sample(this.drift.sunk, column);
            missingDrift[x] = column < FIRST ? 0 : clamp(sunk / 4, 0, 1);
        }

        const firstSpot = Math.max(0, (left >> 2) - 1);
        const lastSpot = Math.min(SPOTS_X - 1, (right >> 2) + 1);
        for (let y = top; y <= bottom; y++) {
            const position = Math.max(0, y / 4 - 0.375);
            const row = Math.floor(position);
            const share = position - row;
            const upper = row * SPOTS_X;
            const lower = Math.min(SPOTS_Y - 1, row + 1) * SPOTS_X;
            for (let x = firstSpot; x <= lastSpot; x++) {
                lightRow[x] = light[upper + x] * (1 - share) + light[lower + x] * share;
            }
            for (let x = left, at = y * WIDTH + left; x <= right; x++, at++) {
                const spot = spotOf[x];
                const next = spot < SPOTS_X - 1 ? spot + 1 : spot;
                let clean = lightRow[spot] + (lightRow[next] - lightRow[spot]) * spotShare[x];
                const who = owner[at];
                if (who) {
                    const missing = who === DRIFT ? missingDrift[x] : missingCaps[who - FIRST_CAP];
                    clean += (missing - clean) * firmness[at];
                }
                data[at * 4 + 3] = clean * 255;
            }
        }
    }
}
