import { clamp } from '../lib/math';
import { cutOut } from './cut-out';
import { COLUMN, ease, sample, type Size } from './geometry';
import type { Button, CapOutline } from './outlines';
import type { Progress } from './progress';

const WHOLE = 0.86;
const REST_BEFORE_GROWTH = 5;
const GROWTH_LASTS = 11;

interface Slice {
    top: number;
    rim: number;
    seat: number;
    source: number;
    sourceSeat: number;
}

const roundEnd = (
    context: CanvasRenderingContext2D,
    x: number,
    fromY: number,
    toY: number,
    bulge: number,
): void => {
    const inset = (toY - fromY) * 0.1;
    context.bezierCurveTo(x + bulge, fromY + inset, x + bulge, toY - inset, x, toY);
};

export class Cap {
    readonly left: number;
    readonly right: number;
    readonly middle: number;
    readonly halfWidth: number;
    readonly highest: number;
    readonly lowest: number;
    readonly top: number[];
    readonly rim: number[];
    readonly button: Button;
    readonly picture = { x: 0, y: 0, canvas: document.createElement('canvas') };
    grown = 1;
    lightChange = 0;
    private readonly seat: number[];
    private scale = 1;
    private rest = 0;

    constructor({ left, top, rim, button }: CapOutline) {
        this.left = left;
        this.right = left + top.length * COLUMN;
        this.middle = (this.left + this.right) / 2;
        this.halfWidth = top.length;
        this.highest = Math.min(...top);
        this.lowest = Math.max(...rim);
        this.top = top;
        this.rim = rim;
        this.button = button;
        this.seat = top.map((highest, i) => {
            const across = (left + i * COLUMN - button.x) / button.halfWidth;
            const curve = Math.sqrt(Math.max(0, 1 - across * across));
            return clamp(button.y - button.halfHeight * curve, highest + 1, rim[i] - 1);
        });
    }

    get spread(): number {
        return 0.5 + 0.5 * Math.pow(this.fullness, 0.6);
    }

    get missing(): number {
        return this.grown >= 1 ? 0 : 1 - ease((this.grown - WHOLE) / (1 - WHOLE));
    }

    sliceAt(x: number): Slice {
        const source = (this.middle + (x - this.middle) / this.spread - this.left) / COLUMN;
        const height = Math.pow(this.fullness, 0.8);
        const seat = sample(this.seat, (x - this.left) / COLUMN);
        const sourceSeat = sample(this.seat, source);
        return {
            top: seat - (sourceSeat - sample(this.top, source)) * height,
            rim: seat + (sample(this.rim, source) - sourceSeat) * height,
            seat,
            source,
            sourceSeat,
        };
    }

    isTouched(x: number, y: number, margin: number): boolean {
        const isAround =
            x >= this.left - margin &&
            x <= this.right + margin &&
            y >= this.highest - margin &&
            y <= this.lowest + margin;
        if (!isAround) return false;
        this.rest = 0;
        const reach = this.spread * this.halfWidth;
        const { top, rim } = this.sliceAt(clamp(x, this.middle - reach, this.middle + reach));
        const isOver = Math.abs(x - this.middle) < reach + margin && y > top - margin;
        return this.grown > 0 && isOver && y < rim + margin;
    }

    grow(dt: number, growing: number, progress: Progress): void {
        if (this.grown >= 1) {
            this.lightChange = 0;
            return;
        }
        this.rest += growing;
        if (this.rest > REST_BEFORE_GROWTH) {
            this.grown = Math.min(1, this.grown + growing / GROWTH_LASTS);
            progress.hasChanged = true;
        }
        if (this.grown < 0.8 && this.lightChange < 1) {
            this.lightChange = Math.min(1, this.lightChange + dt * 3.6);
            progress.isMoving = progress.hasChanged = true;
        } else {
            this.lightChange = Math.min(
                this.lightChange,
                1 - ease((this.grown - WHOLE) / (1 - WHOLE)),
            );
        }
    }

    cut(picture: HTMLImageElement, size: Size): void {
        const { left, right, top, rim, halfWidth } = this;
        const { scale } = size;
        const x = Math.floor((left - 6) * scale);
        const y = Math.floor((this.highest - 4) * scale);
        const box = {
            x,
            y,
            width: Math.ceil((right + 6) * scale) - x,
            height: Math.ceil((this.lowest + 6) * scale) - y,
        };
        const last = halfWidth - 1;
        const across = (i: number): number => (left + i * COLUMN + 1) * scale - x;
        const canvas = cutOut(picture, size, box, (context) => {
            for (let i = 0; i <= last; i++) context.lineTo(across(i), (top[i] + 0.6) * scale - y);
            const rightEnd = (right - 1) * scale - x;
            roundEnd(context, rightEnd, top[last] * scale - y, rim[last] * scale - y, 5 * scale);
            for (let i = last; i >= 0; i--) context.lineTo(across(i), rim[i] * scale - y);
            roundEnd(context, across(0), rim[0] * scale - y, top[0] * scale - y, -5 * scale);
        });
        Object.assign(this.picture, { x, y, canvas });
        this.scale = scale;
    }

    draw(context: CanvasRenderingContext2D, originX = 0, originY = 0): void {
        const { x, y, canvas } = this.picture;
        if (this.grown >= WHOLE) {
            context.drawImage(canvas, x - originX, y - originY);
            return;
        }
        context.save();
        this.clipToShape(context, originX, originY);
        this.drawSlices(context, originX, originY);
        context.restore();
    }

    private get fullness(): number {
        return Math.min(1, this.grown / WHOLE);
    }

    private clipToShape(context: CanvasRenderingContext2D, originX: number, originY: number): void {
        const { middle, scale } = this;
        const reach = this.spread * this.halfWidth;
        const bulge = this.spread * 5 * scale;
        const rim: { x: number; y: number }[] = [];
        let end = middle;
        context.beginPath();
        for (let off = -reach; off <= reach; off += clamp(reach - Math.abs(off), 0.2, 1.5)) {
            end = middle + off;
            const slice = this.sliceAt(end);
            context.lineTo(end * scale - originX, slice.top * scale - originY);
            rim.push({ x: end * scale - originX, y: slice.rim * scale - originY });
        }
        const last = rim[rim.length - 1];
        roundEnd(context, last.x, this.sliceAt(end).top * scale - originY, last.y, bulge);
        for (const { x, y } of rim.reverse()) context.lineTo(x, y);
        const first = rim[rim.length - 1];
        const topLeft = this.sliceAt(middle - reach).top * scale - originY;
        roundEnd(context, first.x, first.y, topLeft, -bulge);
        context.closePath();
        context.clip();
    }

    private drawSlices(context: CanvasRenderingContext2D, originX: number, originY: number): void {
        const { middle, scale, left, picture } = this;
        const { canvas } = picture;
        const reach = this.spread * this.halfWidth + this.spread * 5;
        const height = Math.pow(this.fullness, 0.8) * 1.05 + 0.02;
        const topOf = ({ seat, sourceSeat }: Slice): number =>
            (seat - sourceSeat * height) * scale + picture.y * height;
        const end = (middle + reach) * scale;
        let width = 1;
        for (let x = Math.floor((middle - reach) * scale); x < end; x += width) {
            const isNearRim = Math.abs(x / scale - middle) > reach * 0.75;
            width = Math.max(1, Math.round((isNearRim ? 3 : 8) * scale));
            const from = this.sliceAt(Math.max(middle - reach, x / scale));
            const to = this.sliceAt(Math.min(middle + reach, (x + width) / scale));
            const top = topOf(from);
            const tilt = (topOf(to) - top) / width;
            const sourceX = (left + from.source * COLUMN) * scale - picture.x;
            const sourceWidth = Math.max(0.5, (to.source - from.source) * COLUMN * scale);
            context.setTransform(1, tilt, 0, height, -originX, top - originY - tilt * x);
            context.drawImage(
                canvas,
                sourceX,
                0,
                sourceWidth,
                canvas.height,
                x,
                0,
                width,
                canvas.height,
            );
        }
    }
}
