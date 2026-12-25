import { context2d, createCanvas } from '../lib/dom';
import { clamp } from '../lib/math';
import { type Area, join, type Size } from './geometry';
import type { Progress } from './progress';

const GRAVITY = 1900;
const LARGEST = { width: 180, height: 90 };
const FEWEST_CELLS = 20;
const MARGIN = 3;

export const CELL = 2.5;

export interface Fragments {
    sheet: HTMLCanvasElement;
    x: number;
    y: number;
    columns: number;
    rows: number;
    owner: Uint8Array;
    isSolid: Uint8Array;
}

export interface Launch {
    vx: number;
    vy: number;
    lean: number;
    spin: number;
    turn: number;
    delay: number;
}

interface Piece {
    whole: HTMLCanvasElement;
    broken: HTMLCanvasElement;
    middleX: number;
    middleY: number;
    reach: number;
    x: number;
    y: number;
    startY: number;
    vx: number;
    vy: number;
    angle: number;
    spin: number;
    lean: number;
    turn: number;
    slides: boolean;
    age: number;
}

interface Extent {
    left: number;
    top: number;
    width: number;
    height: number;
    middleX: number;
    middleY: number;
}

const stencil = createCanvas(LARGEST.width, LARGEST.height);
const relief = createCanvas(LARGEST.width, LARGEST.height);

const extentOf = ({ columns, rows, owner, isSolid }: Fragments, piece: number): Extent | null => {
    let left = columns;
    let top = rows;
    let right = 0;
    let bottom = 0;
    let cells = 0;
    let sumX = 0;
    let sumY = 0;
    for (let y = 0, at = 0; y < rows; y++) {
        for (let x = 0; x < columns; x++, at++) {
            if (owner[at] !== piece || !isSolid[at]) continue;
            cells++;
            sumX += x;
            sumY += y;
            left = Math.min(left, x);
            right = Math.max(right, x);
            top = Math.min(top, y);
            bottom = Math.max(bottom, y);
        }
    }
    if (cells < FEWEST_CELLS) return null;
    left = Math.max(0, left - MARGIN);
    top = Math.max(0, top - MARGIN);
    return {
        left,
        top,
        width: Math.min(columns - 1, right + MARGIN) - left + 1,
        height: Math.min(rows - 1, bottom + MARGIN) - top + 1,
        middleX: sumX / cells + 0.5,
        middleY: sumY / cells + 0.5,
    };
};

const drawStencils = (
    { columns, owner, isSolid }: Fragments,
    piece: number,
    { left, top, width, height }: Extent,
): void => {
    const body = new Float32Array(width * height);
    const snow = new Float32Array(width * height);
    const soft = new Float32Array(width * height);
    for (let y = 0, i = 0; y < height; y++) {
        for (let x = 0; x < width; x++, i++) {
            const at = (y + top) * columns + x + left;
            body[i] = owner[at] === piece ? 1 : 0;
            snow[i] = body[i] * isSolid[at];
        }
    }

    const shape = new ImageData(width, height);
    const light = new ImageData(width, height);
    for (let y = 2; y < height - 2; y++) {
        for (let x = 2; x < width - 2; x++) {
            const i = y * width + x;
            const sides = body[i - 1] + body[i + 1] + body[i - width] + body[i + width];
            const corners =
                body[i - width - 1] +
                body[i - width + 1] +
                body[i + width - 1] +
                body[i + width + 1];
            const cover = (body[i] * 4 + sides * 2 + corners) / 16;
            shape.data[i * 4 + 3] = clamp((cover - 0.42) * 2.4, 0, 1) * 255;
            let sum = 0;
            for (let j = -2; j <= 2; j++) {
                const row = i + j * width;
                sum += snow[i + j] + snow[row] + snow[row + j] + snow[row - j];
            }
            soft[i] = sum / 20;
        }
    }
    for (let i = width + 1; i < width * height - width - 1; i++) {
        const slope = (soft[i + 1] - soft[i - 1]) * 0.7 + soft[i + width] - soft[i - width];
        const isLit = slope > 0;
        light.data[i * 4] = isLit ? 250 : 34;
        light.data[i * 4 + 1] = isLit ? 252 : 48;
        light.data[i * 4 + 2] = isLit ? 255 : 96;
        light.data[i * 4 + 3] = Math.min(200, isLit ? slope * 190 : -slope * 300);
    }

    for (const [canvas, image] of [
        [stencil, shape],
        [relief, light],
    ] as const) {
        const context = context2d(canvas);
        context.clearRect(0, 0, canvas.width, canvas.height);
        context.putImageData(image, 0, 0);
    }
};

export class Pieces {
    private list: Piece[] = [];
    private size: Size = { width: 0, height: 0, scale: 1 };

    get count(): number {
        return this.list.length;
    }

    resize(size: Size): void {
        this.size = size;
        this.list = [];
    }

    breakOff(
        fragments: Fragments,
        piece: number,
        slides: boolean,
        launch: (x: number) => Launch,
    ): void {
        const extent = extentOf(fragments, piece);
        if (!extent) return;
        drawStencils(fragments, piece, extent);

        const { left, top, width, height } = extent;
        const cell = CELL * this.size.scale;
        const x = Math.round(left * cell);
        const y = Math.round(top * cell);
        const stencilTo = [left * cell - x, top * cell - y, width * cell, height * cell] as const;
        const whole = createCanvas(Math.ceil(width * cell), Math.ceil(height * cell));
        const broken = createCanvas(whole.width, whole.height);
        const wholeContext = context2d(whole);
        const brokenContext = context2d(broken);
        wholeContext.imageSmoothingQuality = brokenContext.imageSmoothingQuality = 'high';
        wholeContext.drawImage(stencil, 0, 0, width, height, ...stencilTo);
        wholeContext.globalCompositeOperation = 'source-in';
        wholeContext.drawImage(fragments.sheet, -x, -y);

        brokenContext.drawImage(whole, 0, 0);
        if (slides) {
            brokenContext.globalCompositeOperation = 'color';
            brokenContext.fillStyle = '#c3cad8';
            brokenContext.fillRect(0, 0, broken.width, broken.height);
        }
        brokenContext.globalCompositeOperation = 'source-over';
        brokenContext.drawImage(relief, 0, 0, width, height, ...stencilTo);
        brokenContext.globalCompositeOperation = 'destination-in';
        brokenContext.drawImage(whole, 0, 0);

        const middleX = extent.middleX * cell - x;
        const middleY = extent.middleY * cell - y;
        const startX = fragments.x + x + middleX;
        const startY = fragments.y + y + middleY;
        const { vx, vy, lean, spin, turn, delay } = launch(startX / this.size.scale);
        this.list.push({
            whole,
            broken,
            middleX,
            middleY,
            reach: Math.sqrt(whole.width * whole.width + whole.height * whole.height),
            x: startX,
            y: startY,
            startY,
            vx,
            vy,
            angle: 0,
            spin,
            lean,
            turn,
            slides,
            age: -delay,
        });
    }

    fall(dt: number, progress: Progress): void {
        const { scale, height } = this.size;
        if (this.list.length) progress.hasChanged = true;
        for (let i = this.list.length - 1; i >= 0; i--) {
            const piece = this.list[i];
            piece.age += dt;
            if (piece.age < 0) continue;
            const slid = Math.min(1, (piece.y - piece.startY) / (45 * scale));
            const freedom = piece.slides ? 0.3 + 0.7 * slid : 1;
            const isSliding = freedom < 1;
            piece.vy += GRAVITY * scale * freedom * dt;
            piece.vx += piece.lean * GRAVITY * scale * (isSliding ? 0.3 : 0) * dt;
            piece.spin += (isSliding ? piece.turn : 0) * dt;
            piece.x += piece.vx * dt;
            piece.y += piece.vy * dt;
            piece.angle += piece.spin * dt;
            if (piece.y - piece.middleY > height) this.list.splice(i, 1);
        }
        if (this.list.length) progress.isMoving = true;
    }

    extendArea(area: Area | null): Area | null {
        return this.list.reduce<Area | null>(
            (all, { x, y, reach }) => join(all, [x - reach, y - reach, x + reach, y + reach]),
            area,
        );
    }

    draw(context: CanvasRenderingContext2D): void {
        for (const { whole, broken, middleX, middleY, x, y, angle, age } of this.list) {
            context.save();
            context.translate(x, y);
            context.rotate(angle);
            if (age > 0) context.drawImage(broken, -middleX, -middleY);
            if (age < 0.25) {
                context.globalAlpha = clamp(1 - age * 4, 0, 1);
                context.drawImage(whole, -middleX, -middleY);
            }
            context.restore();
        }
    }
}
