import { context2d, createCanvas } from '../lib/dom';

type Stop = [offset: number, alpha: number];

const LUMP_SIZE = 96;
const LUMP_CORNERS = 12;

const softDot = (size: number, stops: Stop[]): HTMLCanvasElement => {
    const canvas = createCanvas(size, size);
    const context = context2d(canvas);
    const middle = size / 2;
    const fill = context.createRadialGradient(middle, middle, 0, middle, middle, middle);
    for (const [offset, alpha] of stops) fill.addColorStop(offset, `rgba(255,255,255,${alpha})`);
    context.fillStyle = fill;
    context.fillRect(0, 0, size, size);
    return canvas;
};

const lumpOfSnow = (seed: number): HTMLCanvasElement => {
    const canvas = createCanvas(LUMP_SIZE, LUMP_SIZE);
    const context = context2d(canvas);
    const corners = Array.from({ length: LUMP_CORNERS }, (_, i) => {
        const angle = (i / LUMP_CORNERS) * 6.2832;
        const radius = 37 * (0.8 + 0.2 * Math.sin(seed * 7.3 + i * 2.4) * Math.cos(seed + i * 1.3));
        return { x: 48 + Math.cos(angle) * radius, y: 48 + Math.sin(angle) * radius * 0.86 };
    });

    context.beginPath();
    for (let i = 0; i <= LUMP_CORNERS; i++) {
        const corner = corners[i % LUMP_CORNERS];
        const next = corners[(i + 1) % LUMP_CORNERS];
        const x = (corner.x + next.x) / 2;
        const y = (corner.y + next.y) / 2;
        if (i === 0) context.moveTo(x, y);
        else context.quadraticCurveTo(corner.x, corner.y, x, y);
    }
    context.closePath();

    const light = context.createRadialGradient(36, 30, 3, 50, 54, 50);
    light.addColorStop(0, '#ffffff');
    light.addColorStop(0.5, '#e9eff9');
    light.addColorStop(1, '#a3b6da');
    context.fillStyle = light;
    context.fill();

    context.clip();
    for (let i = 0; i < 34; i++) {
        const u = Math.abs(Math.sin(seed * 91 + i * 12.99));
        const v = Math.abs(Math.sin(seed * 47 + i * 78.23));
        context.fillStyle = i % 2 ? 'rgba(255,255,255,.2)' : 'rgba(60,86,140,.09)';
        context.beginPath();
        context.arc(10 + u * 76, 10 + v * 76, 3 + 5 * v, 0, 7);
        context.fill();
    }
    return canvas;
};

export const flakeSprite = softDot(32, [
    [0, 1],
    [0.5, 0.96],
    [0.74, 0.4],
    [1, 0],
]);

export const nearFlakeSprite = softDot(64, [
    [0, 1],
    [0.8, 1],
    [0.93, 0.5],
    [1, 0],
]);

export const lumpSprites = [1, 2, 3, 4, 5].map(lumpOfSnow);
