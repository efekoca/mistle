import { context2d, createCanvas } from '../lib/dom';
import { clamp } from '../lib/math';
import type { Cap } from './cap';
import { COLUMN, sample } from './geometry';
import { noise } from './noise';
import { CELL, type Fragments, type Pieces } from './pieces';

interface Point {
    x: number;
    y: number;
}

const pieceCount = ({ halfWidth }: Cap): number => {
    if (halfWidth > 180) return 7;
    return halfWidth > 120 ? 5 : 4;
};

const nearestTo = (x: number, y: number, points: Point[]): number => {
    let nearest = 0;
    let shortest = Infinity;
    for (let i = 0; i < points.length; i++) {
        const dx = x - points[i].x;
        const dy = y - points[i].y;
        const distance = dx * dx + dy * dy * 1.3;
        if (distance >= shortest) continue;
        shortest = distance;
        nearest = i;
    }
    return nearest;
};

const splitCap = (cap: Cap, scale: number, count: number, seed: number): Fragments => {
    const { x, y, canvas } = cap.picture;
    const sheet = createCanvas(canvas.width, canvas.height);
    cap.draw(context2d(sheet), x, y);

    const centers = Array.from({ length: count }, (_, i) => {
        const column = ((i + 0.5 + (Math.random() - 0.5) * 0.5) / count) * cap.halfWidth;
        const top = sample(cap.top, column);
        const down = i & 1 ? 0.24 : 0.74;
        return {
            x: (column * COLUMN + cap.left) / CELL - x / scale / CELL,
            y: (top + (sample(cap.rim, column) - top) * down) / CELL - y / scale / CELL,
        };
    });

    const columns = Math.ceil(canvas.width / scale / CELL);
    const rows = Math.ceil(canvas.height / scale / CELL);
    const owner = new Uint8Array(columns * rows);
    const isSolid = new Uint8Array(columns * rows);
    for (let row = 0, at = 0; row < rows; row++) {
        for (let column = 0; column < columns; column++, at++) {
            const crackX =
                column +
                noise(column * 0.15 + seed, row * 0.15) * 10 +
                noise(column * 0.5, row * 0.5 + seed) * 1.6;
            const crackY = row + noise(column * 0.15, row * 0.15 + seed) * 10;
            owner[at] = nearestTo(crackX, crackY, centers) + 1;
            const across = (column * CELL + x / scale - cap.left) / COLUMN;
            const height = row * CELL + y / scale;
            const isInside =
                across >= 0 &&
                across < cap.halfWidth &&
                height >= sample(cap.top, across) &&
                height <= sample(cap.rim, across);
            isSolid[at] = isInside ? 1 : 0;
        }
    }
    return { sheet, x, y, columns, rows, owner, isSolid };
};

export const breakCap = (
    cap: Cap,
    pieces: Pieces,
    touchedAt: number,
    push: number,
    scale: number,
    seed: number,
): void => {
    const count = pieceCount(cap);
    const fragments = splitCap(cap, scale, count, seed);
    for (let piece = 1; piece <= count; piece++) {
        pieces.breakOff(fragments, piece, true, (x) => {
            const lean = clamp((x - cap.button.x) / cap.button.halfWidth, -1, 1);
            return {
                vx: push * 0.1 * scale,
                vy: 0,
                lean,
                spin: 0,
                turn: lean * 5 + (Math.random() - 0.5) * 5,
                delay: (Math.abs(x - touchedAt) / cap.halfWidth) * 0.08 + Math.random() * 0.03,
            };
        });
    }
};
