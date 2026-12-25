import { context2d, createCanvas, hideFromReaders } from '../lib/dom';
import { reducedMotion } from '../lib/environment';
import { isHeadlineFontLoaded } from '../lib/fonts';
import { clamp, randomBetween, smoothstep } from '../lib/math';
import { TILE, wobble } from './bumps';
import { dropLump, puff } from './debris';
import { density } from './density';
import { type Room, roomForSnow } from './depth';
import { boundsOnPage, NOWHERE } from './bounds';
import { paintStrand, type Sheet } from './lighting';
import { type Frame, OPEN_AIR, outlineOfBox, outlineOfText } from './outline';

const PART = 48;
const CLEAN = 0;
const WAITING = 1;
const URGENT = 2;

const NO_FLOATS = new Float32Array(0);
const NO_INTS = new Int32Array(0);

export class Pile {
    readonly element: HTMLElement;
    readonly isWindow: boolean;
    bounds = NOWHERE;
    ready = false;
    visible = false;
    undrawn = false;
    columns = 0;
    depth = 0;
    ground: Float32Array = NO_FLOATS;
    cover: Float32Array = NO_FLOATS;

    private readonly canvas = hideFromReaders(createCanvas(300, 150));
    private readonly context = context2d(this.canvas);
    private readonly isText: boolean;
    private readonly seed = Math.random() * 40;
    private readonly wake: () => void;
    private room: Room = { tops: NO_FLOATS, pits: NO_FLOATS, banks: NO_FLOATS };
    private mask: Uint8Array | null = null;
    private shape = '';
    private frame: Frame = { columns: 0, rows: 0, padX: 0, padTop: 0 };
    private scale = 1;

    private evenCover: Float32Array = NO_FLOATS;
    private overhang: Float32Array = NO_FLOATS;
    private coarseRows: Int32Array = NO_INTS;
    private fineRows: Int32Array = NO_INTS;
    private coverReach = 0;
    private lipReach = 0;
    private slopeReach = 0;

    private parts = new Uint8Array(0);
    private nextPart = 0;
    private shift = 0;
    private spill = 0;

    constructor(element: HTMLElement, wake: () => void) {
        this.element = element;
        this.isText = element.dataset.snow === 'text';
        this.isWindow = element.classList.contains('window');
        this.wake = wake;
        this.canvas.className = 'snow-pile';
        element.appendChild(this.canvas);
        this.canvas.addEventListener('contextrestored', () => {
            if (!this.ready) return;
            this.undrawn = true;
            this.touch(0, this.columns);
            this.wake();
        });
    }

    locate(): void {
        this.bounds = boundsOnPage(this.element);
        this.scale = this.bounds.width / (this.element.offsetWidth || 1) || 1;
    }

    columnAt(x: number): number {
        return Math.round(((x - this.bounds.left) / this.scale + this.frame.padX) * density);
    }

    groundAt(column: number): number {
        return this.bounds.top + (this.ground[column] / density - this.frame.padTop) * this.scale;
    }

    heightAt(column: number, cover = this.cover[column]): number {
        const { tops, pits, banks } = this.room;
        return Math.max(tops[column] * cover, pits[column] * cover - banks[column]);
    }

    surfaceAt(column: number): number {
        const y = this.ground[column] - this.heightAt(column);
        return this.bounds.top + (y / density - this.frame.padTop) * this.scale;
    }

    measure(): void {
        const { element, canvas, isText } = this;
        const width = element.offsetWidth;
        const height = element.offsetHeight;
        if (!width || getComputedStyle(canvas).display === 'none') {
            this.ready = false;
            return;
        }
        const style = getComputedStyle(element);
        const fontSize = parseFloat(style.fontSize);
        const shape = [
            width,
            height,
            fontSize,
            style.borderTopLeftRadius,
            density,
            isText && isHeadlineFontLoaded(),
        ].join();
        if (this.ready && shape === this.shape) return;
        this.shape = shape;

        const deep = Number(element.dataset.deep ?? 0);
        this.depth = isText
            ? fontSize * (deep || 0.15)
            : (deep || 54) * clamp(width / 620, 0.62, 1.25);
        const padX = Math.ceil(this.depth * 0.6);
        const padTop = Math.ceil(this.depth * 1.5);
        const padBottom = Math.ceil(this.depth * 0.9);
        const canvasWidth = width + padX * 2;
        const canvasHeight = padTop + padBottom + (isText ? height : Math.ceil(this.depth));
        canvas.style.left = `${-padX - (isText ? 0 : element.clientLeft)}px`;
        canvas.style.top = `${-padTop - (isText ? 0 : element.clientTop)}px`;
        canvas.style.width = `${canvasWidth}px`;
        canvas.style.height = `${canvasHeight}px`;
        canvas.width = Math.round(canvasWidth * density);
        canvas.height = Math.round(canvasHeight * density);

        const frame = { columns: canvas.width, rows: canvas.height, padX, padTop };
        const outline = isText
            ? outlineOfText(element, canvas, frame)
            : outlineOfBox(element, frame);
        this.frame = frame;
        this.columns = frame.columns;
        this.ground = outline.ground;
        this.mask = outline.mask;
        this.room = roomForSnow({
            ground: this.ground,
            depth: this.depth,
            seed: this.seed,
            isText,
        });
        this.prepareTexture();

        if (this.cover.length !== this.columns) this.cover = this.refittedCover();
        this.evenCover = new Float32Array(this.columns);
        this.parts = new Uint8Array(Math.ceil(this.columns / PART));
        this.nextPart = 0;
        this.undrawn = this.ready = true;
        this.touch(0, this.columns);
    }

    private refittedCover(): Float32Array {
        const { cover, columns, seed } = this;
        return new Float32Array(columns).map((_, x) => {
            if (cover.length) return cover[Math.floor((x * cover.length) / columns)];
            return reducedMotion ? 1 : 0.34 + 0.12 * wobble(x / density, seed);
        });
    }

    add(column: number, amount: number): void {
        const radius = clamp(this.depth * 0.36, 9, 40);
        const reach = Math.round(radius * density);
        const most = amount * ((9 / radius) * (radius > 14 ? 1.6 : 1));
        let changed = false;
        for (let j = -reach; j <= reach; j++) {
            const x = column + j;
            if (x < 0 || x >= this.columns || this.cover[x] >= 1) continue;
            changed = true;
            const share = 0.5 + 0.5 * Math.cos((Math.PI * j) / reach);
            this.cover[x] = Math.min(1, this.cover[x] + most * share);
        }
        if (changed) this.touch(column - reach, column + reach);
    }

    brush(x: number, y: number, vx: number, speed: number): void {
        const { cover, ground } = this;
        const column = this.columnAt(x);
        const reach = Math.round(clamp(this.depth * 0.62, 13, 40) * density);
        const power = clamp(speed / 700, 0, 1);
        const last = Math.min(this.columns - 1, column + reach);
        let taken = 0;
        let highest = 1e6;
        for (let i = Math.max(0, column - reach); i <= last; i++) {
            if (ground[i] > OPEN_AIR || cover[i] < 0.01 || this.heightAt(i, 1) < 1) continue;
            const surface = this.surfaceAt(i);
            if (y < surface - 16 || y > this.groundAt(i) + 22) continue;
            const off = (i - column) / reach;
            const bite = Math.min(cover[i], (1 - off * off) * power * 0.3);
            const before = this.heightAt(i);
            cover[i] -= bite;
            taken += (before - this.heightAt(i)) / density;
            highest = Math.min(highest, surface);
        }
        if (taken <= 1) return;
        this.touch(column - reach, column + reach, true);
        puff(x, Math.max(highest, y - 8), clamp(taken / 24, 1, 7), vx * 0.3);
    }

    pull(dx: number, vx: number, vy: number): void {
        if (!this.ready) return;
        const { padX } = this.frame;
        const first = Math.round(padX * density);
        const end = Math.round((padX + this.element.offsetWidth) * density);
        const last = Math.min(this.columns - 1, end);
        this.slide(dx, vx, first, last);
        this.shakeOff(vx, vy, first, last);
    }

    work(until: number, everything = false): void {
        const { parts } = this;
        const count = parts.length;
        let left = 0;
        for (let i = 0, end = 0; i < count; i = end) {
            end = i + 1;
            if (parts[i] === CLEAN) continue;
            if (!everything && parts[i] < URGENT) {
                left++;
                continue;
            }
            while (
                end < count &&
                end - i < 5 &&
                parts[end] &&
                (everything || parts[end] === URGENT)
            ) {
                end++;
            }
            this.drawParts(i, end);
        }
        for (let tries = 0; tries < count && left && performance.now() < until; tries++) {
            const i = this.nextPart % count;
            this.nextPart = i + 1;
            if (parts[i] === CLEAN) continue;
            let end = i + 1;
            while (end < count && end - i < 3 && parts[end]) end++;
            left -= end - i;
            this.nextPart = end;
            this.drawParts(i, end);
        }
        if (!left) this.undrawn = false;
    }

    touch(from: number, to: number, now = false): void {
        const { parts } = this;
        const reach = this.coverReach + this.lipReach + this.slopeReach;
        const last = Math.min(parts.length - 1, Math.floor((to + reach) / PART));
        for (let i = Math.max(0, Math.floor((from - reach) / PART)); i <= last; i++) {
            parts[i] = now ? URGENT : parts[i] || WAITING;
        }
    }

    private slide(dx: number, vx: number, first: number, last: number): void {
        const { cover, bounds } = this;
        this.shift -= dx * clamp((Math.abs(vx) - 90) / 640, 0, 1) * 0.85 * density;
        const columns = Math.trunc(this.shift);
        if (!columns) return;

        this.shift -= columns;
        const toRight = columns > 0;
        const count = Math.min(Math.abs(columns), last - first);
        let lost = 0;
        for (let i = 0; i < count; i++) {
            lost += (cover[toRight ? last - i : first + i] * this.depth * 0.8) / density;
        }
        this.spill += lost;
        if (toRight) {
            for (let i = last; i >= first; i--)
                cover[i] = i - count >= first ? cover[i - count] : 0;
        } else {
            for (let i = first; i <= last; i++) cover[i] = i + count <= last ? cover[i + count] : 0;
        }
        this.touch(first, last, true);

        while (this.spill > 70) {
            const area = Math.min(this.spill, randomBetween(70, 420));
            this.spill -= area;
            const x = toRight
                ? bounds.right - randomBetween(0, 9)
                : bounds.left + randomBetween(0, 9);
            const y = bounds.top - randomBetween(3, this.depth * 0.5);
            dropLump(this, x, y, vx * 0.22, -24, Math.sqrt(area / 3.14));
        }
    }

    private shakeOff(vx: number, vy: number, first: number, last: number): void {
        const { cover } = this;
        const rush = clamp((Math.hypot(vx, vy * 1.2) - 420) / 1500, 0, 1);
        if (rush <= 0) return;
        const reach = Math.round(20 * density);
        for (let tries = 0; tries < 3; tries++) {
            const column = (first + Math.random() * (last - first)) | 0;
            if (cover[column] < 0.12) continue;
            const x = this.bounds.left + (column / density - this.frame.padX) * this.scale;
            const y = this.surfaceAt(column);
            let taken = 0;
            for (let j = -reach; j <= reach; j++) {
                const i = column + j;
                if (i < first || i > last) continue;
                const share = 0.5 + 0.5 * Math.cos((Math.PI * j) / reach);
                const bite = Math.min(cover[i], rush * 0.5 * share);
                cover[i] -= bite;
                taken += bite;
            }
            this.touch(column - reach, column + reach, true);
            if (taken <= reach * 0.1) continue;
            dropLump(this, x, y, vx * 0.3, vy * 0.2 - 60, randomBetween(4, 11));
            puff(x, y, 1, vx * 0.2);
        }
    }

    private prepareTexture(): void {
        const { depth, seed, isText } = this;
        const { columns, rows } = this.frame;
        const offset = this.textureOffset;
        this.coarseRows = new Int32Array(rows).map(
            (_, y) => (((((y * 2) / density) | 0) + offset) & (TILE - 1)) * TILE,
        );
        this.fineRows = new Int32Array(rows).map(
            (_, y) => (((((y * 0.7) / density) | 0) + offset) & (TILE - 1)) * TILE,
        );
        this.overhang = new Float32Array(columns).map((_, x) => {
            const uneven = wobble((x / density) * (isText ? 1.7 : 0.62), seed + 5);
            return depth * density * 0.2 * (0.55 + 0.45 * uneven) + density;
        });
        this.coverReach = Math.round(clamp(depth * 0.17, 7, 18) * density);
        this.lipReach = Math.round(depth * density * 0.16);
        this.slopeReach = Math.max(2, Math.round(3 * density));
    }

    private get textureOffset(): number {
        return (this.seed * 13) | 0;
    }

    private drawParts(first: number, end: number): void {
        for (let i = first; i < end; i++) this.parts[i] = CLEAN;
        this.draw(first * PART, Math.min(this.columns, end * PART));
    }

    private evenOut(from: number, to: number): void {
        const { cover, ground, evenCover, columns, coverReach } = this;
        for (let i = from; i < to; i++) {
            let sum = 0;
            let weights = 0;
            for (let j = -coverReach; j <= coverReach; j += 2) {
                const x = i + j;
                if (x < 0 || x >= columns || ground[x] > OPEN_AIR) continue;
                const weight = coverReach + 1 - Math.abs(j);
                sum += cover[x] * weight;
                weights += weight;
            }
            evenCover[i] = weights ? sum / weights : 0;
        }
    }

    private lowerEdge(from: number, to: number): Float32Array {
        const { ground, overhang, evenCover } = this;
        const full = this.depth * density * 0.3;
        const edge = new Float32Array(to - from);
        for (let i = 0; i < edge.length; i++) {
            const x = from + i;
            edge[i] =
                ground[x] > OPEN_AIR
                    ? -1
                    : ground[x] + overhang[x] * smoothstep(0, full, this.heightAt(x, evenCover[x]));
        }
        return edge;
    }

    private stepAt(column: number): number {
        const { ground } = this;
        const here = ground[column];
        return Math.min(Math.abs(here - ground[column - 1]), Math.abs(here - ground[column + 1]));
    }

    private surfaceBeside(top: number, neighbour: number, otherwise: number): number {
        const { ground, evenCover, columns } = this;
        if (neighbour < 0 || neighbour >= columns || ground[neighbour] > OPEN_AIR) return otherwise;
        const surface = ground[neighbour] - this.heightAt(neighbour, evenCover[neighbour]);
        return Math.abs(surface - top) > this.depth * density * 0.5 ? otherwise : surface;
    }

    private draw(from: number, to: number): void {
        const { ground, evenCover, lipReach, slopeReach, isText } = this;
        const { columns, rows } = this.frame;
        const depth = this.depth * density;
        const offset = this.textureOffset;
        this.evenOut(
            Math.max(0, from - lipReach - slopeReach),
            Math.min(columns, to + lipReach + slopeReach),
        );
        const edgeStart = Math.max(0, from - lipReach);
        const edge = this.lowerEdge(edgeStart, Math.min(columns, to + lipReach));

        const image = this.context.createImageData(to - from, rows);
        const sheet: Sheet = {
            pixels: new Int32Array(image.data.buffer),
            width: to - from,
            shadowLength: depth * 0.62,
            relief: isText ? 1 : 0.72,
            coarseRows: this.coarseRows,
            fineRows: this.fineRows,
            mask: this.mask,
            maskWidth: columns,
        };
        for (let x = from; x < to; x++) {
            if (ground[x] > OPEN_AIR) continue;
            const height = this.heightAt(x, evenCover[x]);
            const top = ground[x] - height;
            const at = x - edgeStart;
            const bottom = edge[at];
            if (height < 0.6 || bottom - top < this.stepAt(x)) continue;

            let sum = 0;
            let weights = 0;
            for (let j = -lipReach; j <= lipReach; j += 2) {
                const i = at + j;
                if (i < 0 || i >= edge.length || edge[i] < 0) continue;
                if (Math.abs(edge[i] - bottom) > depth * 0.6) continue;
                const weight = lipReach + 1 - Math.abs(j);
                sum += edge[i] * weight;
                weights += weight;
            }

            const flat = ground[x] - height * 0.3;
            const left = this.surfaceBeside(top, x - slopeReach, flat);
            const right = this.surfaceBeside(top, x + slopeReach, flat);

            paintStrand(sheet, {
                x: x - from,
                maskX: x,
                firstRow: Math.max(0, Math.floor(top) - 1),
                lastRow: Math.min(rows, Math.ceil(bottom + sheet.shadowLength)),
                top,
                bottom,
                shadowTop: weights ? sum / weights : bottom,
                shadowStrength: 0.3 * smoothstep(0, depth * 0.3, height),
                slope: clamp((right - left) / (2 * slopeReach), -2.2, 2.2),
                body: height / Math.max(depth * 0.55, height * 0.8),
                coarseColumn: ((((x * 2) / density) | 0) + offset * 3) & (TILE - 1),
                fineColumn: ((((x * 0.7) / density) | 0) + offset) & (TILE - 1),
            });
        }
        this.context.putImageData(image, from, 0);
    }
}
