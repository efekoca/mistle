import { context2d, createCanvas } from '../lib/dom';
import { clamp } from '../lib/math';
import { cutOut } from './cut-out';
import type { Drift } from './drift';
import { COLUMN, COLUMNS, ease, sample, type Size } from './geometry';
import { FIRST } from './outlines';

const LOWEST = 670;
const CRUST = 84;
const SHADE = { width: 126, height: 64 };

const createFade = (): HTMLCanvasElement => {
    const canvas = createCanvas(1, SHADE.height);
    const context = context2d(canvas);
    const fade = context.createLinearGradient(0, 0, 0, SHADE.height);
    for (const t of [0, 0.35, 0.5, 0.65, 0.8, 0.92, 1]) {
        fade.addColorStop(t, `rgba(0,0,0,${1 - ease((t - 0.3) / 0.7)})`);
    }
    context.fillStyle = fade;
    context.fillRect(0, 0, 1, SHADE.height);
    return canvas;
};

const fade = createFade();

const createShade = (color: string, strength: number): HTMLCanvasElement => {
    const { width, height } = SHADE;
    const canvas = createCanvas(width, height);
    const context = context2d(canvas);
    const across = context.createLinearGradient(0, 0, width, 0);
    across.addColorStop(0, `rgba(${color},0)`);
    across.addColorStop(0.5, `rgba(${color},${strength})`);
    across.addColorStop(1, `rgba(${color},0)`);
    context.fillStyle = across;
    context.fillRect(0, 0, width, height);
    context.globalCompositeOperation = 'destination-in';
    context.drawImage(fade, 0, 0, 1, height, 0, 0, width, height);
    return canvas;
};

const shadow = createShade('30,46,98', 0.62);
const sunlight = createShade('240,245,255', 0.372);

export class DriftPainter {
    snow = createCanvas(1, 1);
    private crust = createCanvas(1, 1);
    private readonly drift: Drift;
    private readonly canvas = createCanvas(1, 1);
    private readonly context = context2d(this.canvas);
    private scale = 1;

    constructor(drift: Drift) {
        this.drift = drift;
    }

    cut(picture: HTMLImageElement, size: Size): void {
        const { roof, foot } = this.drift;
        const { width, scale } = size;
        const height = Math.ceil(LOWEST * scale);
        const across = (i: number): number => (i * COLUMN + 1) * scale;
        this.scale = scale;
        this.snow = cutOut(picture, size, { x: 0, y: 0, width, height }, (context) => {
            for (let i = FIRST; i < COLUMNS; i++) context.lineTo(across(i), (roof[i] - 4) * scale);
            for (let i = COLUMNS - 1; i >= FIRST; i--) {
                context.lineTo(across(i), (foot[i] + 1) * scale);
            }
        });
        this.canvas.width = width;
        this.canvas.height = height;

        this.crust = createCanvas(width, height);
        const context = context2d(this.crust);
        const step = scale > 0.8 ? 2 : 1;
        for (let x = Math.floor(FIRST * COLUMN * scale); x < width; x += step) {
            const top = (sample(roof, x / scale / COLUMN) - 5) * scale;
            context.drawImage(fade, 0, 0, 1, SHADE.height, x, top, step, (CRUST + 5) * scale);
        }
        context.globalCompositeOperation = 'source-in';
        context.drawImage(this.snow, 0, 0);
    }

    draw(target: CanvasRenderingContext2D): void {
        const { sunk } = this.drift;
        for (let i = FIRST; i < COLUMNS; i++) {
            if (!sunk[i]) continue;
            const first = i;
            while (i < COLUMNS && sunk[i]) i++;
            this.drawStretch(target, first, i);
        }
    }

    private drawStretch(target: CanvasRenderingContext2D, first: number, last: number): void {
        const { context, canvas, scale } = this;
        const { height } = canvas;
        const start = Math.floor(first * COLUMN * scale);
        const end = Math.min(canvas.width, last * COLUMN * scale);
        const width = Math.ceil(end) - start;
        context.save();
        context.imageSmoothingQuality = 'high';
        context.beginPath();
        context.rect(start, 0, width, height);
        context.clip();
        context.clearRect(start, 0, width, height);
        context.drawImage(this.snow, 0, 0);
        this.drawCrust(start, end);
        this.drawThinSnow(start, end);
        this.drawSlopes(start, end);
        this.cutToOutline(first, last);
        context.restore();
        target.drawImage(canvas, start, 0, width, height, start, 0, width, height);
    }

    private columnAt(x: number): number {
        return x / this.scale / COLUMN - 0.5;
    }

    private sunkAt(column: number): number {
        return sample(this.drift.sunk, column);
    }

    private drawCrust(start: number, end: number): void {
        const step = Math.max(4, Math.round(11 * this.scale));
        for (let x = start; x < end; x += step) {
            const width = Math.min(step, Math.ceil(end - x));
            const isEmpty =
                this.drift.depthAt(this.columnAt(x)) < 1 &&
                this.drift.depthAt(this.columnAt(x + width)) < 1;
            if (!isEmpty) this.drawSlice(this.crust, x, width, CRUST, 1);
        }
    }

    private drawThinSnow(start: number, end: number): void {
        const { context, scale, drift } = this;
        const wide = Math.max(4, Math.round(11 * scale));
        const fine = Math.max(2, Math.round(4 * scale));
        let width = wide;
        for (let x = start; x < end; x += width) {
            const change =
                this.thinnessAt(this.columnAt(x)) - this.thinnessAt(this.columnAt(x + wide));
            width = Math.min(Math.abs(change) > 0.06 ? fine : wide, Math.ceil(end - x));
            const column = this.columnAt(x + width / 2);
            const thinness = this.thinnessAt(column);
            if (thinness <= 0.01) continue;
            const depth = drift.depthAt(column);
            const sourceDepth = Math.min(120, (depth + this.sunkAt(column)) * 0.72);
            context.globalAlpha = thinness;
            this.drawSlice(
                this.snow,
                x,
                width,
                sourceDepth,
                (Math.max(depth, 1) + 5) / sourceDepth,
            );
            context.globalAlpha = 1;
        }
    }

    private thinnessAt(column: number): number {
        const isThin = 1 - ease((this.drift.depthAt(column) - 50) / 80);
        return isThin * clamp(this.sunkAt(column) / 30, 0, 1);
    }

    private drawSlopes(start: number, end: number): void {
        const { context, scale } = this;
        const step = Math.max(4, Math.round(8 * scale));
        for (let x = start; x < end; x += step) {
            const width = Math.min(step, Math.ceil(end - x));
            const from = this.leanAt(x);
            const to = this.leanAt(x + width);
            if (Math.abs(from) < 0.05 && Math.abs(to) < 0.05) continue;

            const isDark = from + to > 0;
            const fromShade = clamp(isDark ? from : -from, 0, 1.24) * 50;
            const toShade = clamp(isDark ? to : -to, 0, 1.24) * 50;
            const shades = isDark ? shadow : sunlight;
            const sourceX =
                Math.abs(to) < Math.abs(from)
                    ? SHADE.width - fromShade
                    : Math.min(fromShade, toShade);
            const sourceWidth = Math.max(1, Math.abs(toShade - fromShade));

            const top = this.surfaceAt(this.columnAt(x));
            const tilt = ((this.surfaceAt(this.columnAt(x + width)) - top) * scale) / width;
            context.setTransform(1, tilt, 0, 1, 0, (top - 2) * scale - tilt * x);
            context.drawImage(
                shades,
                sourceX,
                0,
                sourceWidth,
                SHADE.height,
                x,
                0,
                width,
                110 * scale,
            );
        }
    }

    private surfaceAt(column: number): number {
        return sample(this.drift.roof, column) + this.sunkAt(column);
    }

    private leanAt(x: number): number {
        const column = this.columnAt(x);
        return (this.sunkAt(column + 6) - this.sunkAt(column - 6)) / 24;
    }

    private drawSlice(
        source: HTMLCanvasElement,
        x: number,
        width: number,
        depth: number,
        stretch: number,
    ): void {
        const { context, scale } = this;
        const { roof } = this.drift;
        const left = this.columnAt(x);
        const right = this.columnAt(x + width);
        const leftRoof = sample(roof, left);
        const rightRoof = sample(roof, right);
        const leftTop = leftRoof + this.sunkAt(left);
        const rise = rightRoof + this.sunkAt(right) - leftRoof - this.sunkAt(left);
        const y = Math.max(0, Math.floor((Math.min(leftRoof, rightRoof) - 8) * scale));
        const height = Math.ceil((depth + Math.abs(rightRoof - leftRoof) + 16) * scale);
        const tilt = ((rise - stretch * (rightRoof - leftRoof)) * scale) / width;
        const top = (leftTop - stretch * leftRoof) * scale - tilt * x;
        context.setTransform(1, tilt, 0, stretch, 0, top);
        context.drawImage(source, x, y, width, height, x, y, width, height);
    }

    private cutToOutline(first: number, last: number): void {
        const { context, scale } = this;
        const { top, foot } = this.drift;
        const across = (i: number): number => (i * COLUMN + 1) * scale;
        context.setTransform(1, 0, 0, 1, 0, 0);
        context.globalCompositeOperation = 'destination-in';
        context.beginPath();
        for (let i = first; i < last; i++) context.lineTo(across(i), top[i] * scale);
        for (let i = last - 1; i >= first; i--) context.lineTo(across(i), (foot[i] + 2) * scale);
        context.closePath();
        context.fill();
    }
}
