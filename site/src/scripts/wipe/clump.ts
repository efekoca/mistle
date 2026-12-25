import { context2d, createCanvas } from '../lib/dom';
import { clamp } from '../lib/math';
import type { Drift } from './drift';
import { COLUMN, sample } from './geometry';
import { noise } from './noise';
import { CELL, type Pieces } from './pieces';

const CELLS = 34;
const MIDDLE = CELLS / 2;
const HALF = 42;

export const dropClump = (
    drift: Drift,
    snow: HTMLCanvasElement,
    pieces: Pieces,
    column: number,
    push: number,
    scale: number,
): void => {
    const x = column * COLUMN - HALF;
    const height = drift.levelOf(column) + (Math.random() - 0.3) * 60;
    const y = clamp(height, drift.roof[column] + 10, drift.foot[column]) - HALF;
    const seed = Math.random() * 50;
    const radius = 5 + Math.random() * Math.random() * 7;
    const turn = Math.random() * 7;
    const balls = [0, 1, 2].map((i) => ({
        x: MIDDLE + Math.cos(turn + i * 2.2) * radius * 0.6,
        y: MIDDLE + Math.sin(turn + i * 2.2) * radius * 0.5,
        radius: radius * (0.62 + Math.random() * 0.34),
    }));

    const cells = new Uint8Array(CELLS * CELLS);
    for (let v = 0; v < CELLS; v++) {
        for (let u = 0; u < CELLS; u++) {
            const rough = noise(u * 0.3 + seed, v * 0.3) * 2;
            const isInside = balls.some((ball) => {
                const dx = u - ball.x;
                const dy = v - ball.y;
                return Math.sqrt(dx * dx + dy * dy) + rough < ball.radius;
            });
            cells[v * CELLS + u] = isInside ? 1 : 0;
        }
    }

    const side = Math.ceil(CELLS * CELL * scale);
    const sheet = createCanvas(side, side);
    const context = context2d(sheet);
    const fromX = 620 + Math.random() * 380;
    const fromY = sample(drift.roof, fromX / COLUMN) + 30 + Math.random() * 50;
    context.drawImage(snow, -Math.round(fromX * scale), -Math.round(fromY * scale));
    const shade = context.createRadialGradient(
        (MIDDLE - radius * 0.5) * CELL * scale,
        (MIDDLE - radius * 0.6) * CELL * scale,
        0,
        MIDDLE * CELL * scale,
        MIDDLE * CELL * scale,
        radius * 3.6 * scale,
    );
    shade.addColorStop(0, 'rgba(244,248,255,.62)');
    shade.addColorStop(0.45, 'rgba(190,203,228,.25)');
    shade.addColorStop(1, 'rgba(40,58,112,.6)');
    context.globalCompositeOperation = 'source-atop';
    context.fillStyle = shade;
    context.fillRect(0, 0, side, side);

    const fragments = {
        sheet,
        x: Math.round(x * scale),
        y: Math.round(y * scale),
        columns: CELLS,
        rows: CELLS,
        owner: cells,
        isSolid: cells,
    };
    pieces.breakOff(fragments, 1, false, () => ({
        vx: push * 0.22 * scale,
        vy: 160 * scale,
        lean: 0,
        spin: (Math.random() - 0.5) * 7,
        turn: (Math.random() - 0.5) * 5,
        delay: 0,
    }));
};
