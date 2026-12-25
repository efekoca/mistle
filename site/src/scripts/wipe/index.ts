import { asset } from '../lib/assets';
import { context2d, createCanvas, find, hideFromReaders } from '../lib/dom';
import { reducedMotion, screenDensity } from '../lib/environment';
import { clamp } from '../lib/math';
import { whenVisible } from '../lib/visibility';
import { scatterSnow } from '../snow';
import { onWeatherChange, snowfallPace, weather } from '../snow/weather';
import { Blend } from './blend';
import { breakCap } from './break-cap';
import { Cap } from './cap';
import { dropClump } from './clump';
import { Drift, type Fall } from './drift';
import { DriftPainter } from './drift-painter';
import { type Area, COLUMN, join, PICTURE_WIDTH, type Size } from './geometry';
import { capOutlines } from './outlines';
import { Pieces } from './pieces';
import type { Progress } from './progress';

const STROKE_LASTS = 160;
const LONGEST_STEP = 0.034;
const SLOW_FRAME = 30;
const MOST_PIECES = 26;
const SNOW_PER_CLUMP = 5200;

interface Stroke {
    x: number;
    y: number;
    time: number;
    pointerId: number;
}

class Wipe {
    private readonly corner: HTMLElement;
    private readonly snowy: HTMLImageElement;
    private readonly clean: HTMLImageElement;
    private readonly view = hideFromReaders(createCanvas(1, 1));
    private readonly viewContext = context2d(this.view);
    private readonly under = createCanvas(1, 1);
    private readonly underContext = context2d(this.under);
    private readonly drift = new Drift();
    private readonly driftPainter = new DriftPainter(this.drift);
    private readonly caps = capOutlines.map((outline) => new Cap(outline));
    private readonly blend = new Blend(this.drift, this.caps);
    private readonly pieces = new Pieces();
    private readonly progress: Progress = { isMoving: false, hasChanged: false };
    private size: Size = { width: 0, height: 0, scale: 1 };
    private isLive = false;
    private isShown = false;
    private paintAll = true;
    private lastArea: Area | null = null;
    private lastStroke: Stroke | null = null;
    private push = 0;
    private looseSnow = 0;
    private isScheduled = false;
    private lastFrame = 0;

    constructor(corner: HTMLElement, snowy: HTMLImageElement, clean: HTMLImageElement) {
        this.corner = corner;
        this.snowy = snowy;
        this.clean = clean;
        this.view.style.opacity = '0';
        corner.append(this.view);
        this.resize();
        this.listen();
        setTimeout(() => this.rehearse(), 300);
    }

    private listen(): void {
        const section = this.corner.closest<HTMLElement>('.section') ?? this.corner;
        const stroke = (event: PointerEvent): void => this.stroke(event);
        section.addEventListener('pointermove', stroke, { passive: true });
        section.addEventListener('pointerdown', stroke, { passive: true });
        const goOn = (): void => {
            if (this.isLive && !document.hidden) this.start();
        };
        document.addEventListener('visibilitychange', goOn);
        onWeatherChange(goOn);
        let timer = 0;
        window.addEventListener('resize', () => {
            clearTimeout(timer);
            timer = window.setTimeout(() => this.resize(), 120);
        });
    }

    private resize(): void {
        const width = Math.min(
            PICTURE_WIDTH,
            Math.round(this.corner.clientWidth * screenDensity()),
        );
        if (width !== this.size.width) {
            this.size = { width, height: Math.round(width * 0.625), scale: width / PICTURE_WIDTH };
            for (const canvas of [this.view, this.under]) {
                canvas.width = width;
                canvas.height = this.size.height;
            }
            this.paintAll = true;
            this.pieces.resize(this.size);
            this.driftPainter.cut(this.snowy, this.size);
            for (const cap of this.caps) cap.cut(this.snowy, this.size);
        }
        this.paint();
    }

    private rehearse(): void {
        if (this.isLive) return;
        this.isLive = true;
        for (const cap of this.caps) {
            cap.grown = 0.5;
            cap.lightChange = 1;
        }
        this.drift.rehearse(() => this.paint());
        for (const cap of this.caps) {
            cap.grown = 1;
            cap.lightChange = 0;
        }
        this.paint();
        this.finish();
    }

    private finish(): void {
        this.isLive = false;
        this.paintAll = true;
        this.lastArea = null;
        this.blend.forget();
    }

    private show(isShown: boolean): void {
        if (isShown === this.isShown) return;
        this.isShown = isShown;
        this.view.style.opacity = isShown ? '1' : '0';
        this.snowy.style.opacity = isShown ? '0' : '1';
    }

    private stroke({ clientX, clientY, pointerId, type }: PointerEvent): void {
        const box = this.corner.getBoundingClientRect();
        const unit = PICTURE_WIDTH / box.width;
        const x = (clientX - box.left) * unit;
        const y = (clientY - box.top) * unit;
        const time = performance.now();
        const radius = Math.max(62, 34 * unit);
        const last = this.lastStroke;
        const here = { x, y, time, pointerId };
        const goesOn = type === 'pointermove' && last?.pointerId === pointerId;
        const from = goesOn && time - last.time < STROKE_LASTS ? last : here;
        this.lastStroke = here;

        let steps = 1;
        if (from === last) {
            const distance = Math.sqrt((x - from.x) * (x - from.x) + (y - from.y) * (y - from.y));
            steps = Math.max(1, Math.ceil(distance / (radius * 0.35)));
            const seconds = Math.max(0.016, (time - from.time) / 1000);
            this.push = clamp((x - from.x) / unit / seconds, -900, 900);
        }

        let hasHit = false;
        for (let i = 1; i <= steps; i++) {
            const atX = from.x + ((x - from.x) * i) / steps;
            const atY = from.y + ((y - from.y) * i) / steps;
            if (this.drift.dig(atX, atY, radius)) hasHit = true;
            for (const cap of this.caps) {
                if (!cap.isTouched(atX, atY, radius * 0.3)) continue;
                this.knockOff(cap, atX);
                hasHit = true;
            }
        }
        if (!hasHit) return;

        this.isLive = true;
        this.drift.slide();
        if (reducedMotion) this.drift.finishSinking();
        if (reducedMotion || !this.isShown) {
            this.paint();
            this.show(true);
        }
        this.start();
    }

    private knockOff(cap: Cap, x: number): void {
        const { grown } = cap;
        const { scale } = this.size;
        const seed = Math.random() * 50;
        if (!reducedMotion) {
            for (let i = 0; i < 6; i++) {
                const off = (i / 2.5 - 1) * cap.spread * cap.halfWidth * 0.9;
                const at = cap.middle + off;
                const vx = this.push * 0.3 + (at - cap.middle) * 0.5;
                this.scatter(at, cap.sliceAt(at).rim, vx, 20, 2 + 5 * grown);
            }
            if (grown > 0.2) breakCap(cap, this.pieces, x, this.push, scale, seed);
        }
        cap.grown = 0;
        cap.lightChange = reducedMotion ? 1 : Math.max(cap.lightChange, 0.01);
    }

    private scatter(x: number, y: number, vx: number, vy: number, amount: number): void {
        const { left, top, width } = this.corner.getBoundingClientRect();
        const unit = width / PICTURE_WIDTH;
        scatterSnow(left + x * unit, top + y * unit, vx, vy, amount);
    }

    private start(): void {
        if (this.isScheduled || reducedMotion) return;
        this.isScheduled = true;
        this.lastFrame = performance.now();
        requestAnimationFrame(this.frame);
    }

    private readonly frame = (now: number): void => {
        const elapsed = clamp((now - this.lastFrame) / 1000, 0, 0.1);
        this.lastFrame = Math.max(now, this.lastFrame);
        const growing = elapsed * (snowfallPace() * 0.45);
        const dt = Math.min(LONGEST_STEP, elapsed);
        if (elapsed > LONGEST_STEP) this.move(dt, 0);
        this.move(dt, growing);

        if (this.progress.hasChanged) this.paint();
        this.progress.hasChanged = false;
        const isWhole = this.drift.isWhole && this.caps.every(({ grown }) => grown >= 1);
        this.isLive = this.pieces.count > 0 || !isWhole;
        this.show(this.isLive);
        if (!this.isLive) this.finish();
        this.scheduleNext(now);
    };

    private scheduleNext(now: number): void {
        const isAtWork = this.lastStroke !== null && now - this.lastStroke.time < 200;
        const isMoving = this.progress.isMoving || isAtWork;
        this.isScheduled = this.isLive && !document.hidden && (isMoving || weather.falling);
        if (!this.isScheduled) return;
        if (isMoving) requestAnimationFrame(this.frame);
        else setTimeout(() => requestAnimationFrame(this.frame), SLOW_FRAME);
    }

    private move(dt: number, growing: number): void {
        const { progress } = this;
        progress.isMoving = false;
        this.shed(this.drift.sink(dt, growing, progress));
        this.push *= Math.exp(-dt * 5);
        for (const cap of this.caps) cap.grow(dt, growing, progress);
        this.pieces.fall(dt, progress);
    }

    private shed({ amount, columns }: Fall): void {
        const { drift, pieces, size, push } = this;
        const unit = this.corner.clientWidth / PICTURE_WIDTH;
        const anyColumn = (): number => columns[Math.floor(Math.random() * columns.length)];
        let dust = Math.min(40, (amount * unit * unit) / 60 + Math.random());
        for (; dust > 1; dust -= 14) {
            const column = anyColumn();
            const y = drift.surfaceOf(column);
            this.scatter(column * COLUMN, y, push * 0.4, 40, Math.min(14, dust));
        }
        this.looseSnow += amount;
        for (; this.looseSnow > SNOW_PER_CLUMP; this.looseSnow -= SNOW_PER_CLUMP) {
            if (pieces.count >= MOST_PIECES) continue;
            dropClump(drift, this.driftPainter.snow, pieces, anyColumn(), push, size.scale);
        }
    }

    private paint(): void {
        if (!this.isLive) return;
        const { width, height, scale } = this.size;
        const changed = this.blend.update()?.map((value) => value * scale) as Area | undefined;
        const area = this.pieces.extendArea(changed ?? null);
        const all: Area | null = this.paintAll ? [0, 0, width, height] : join(area, this.lastArea);
        this.lastArea = area;
        this.paintAll = false;
        if (!all) return;

        const left = Math.max(0, Math.floor(all[0]) - 3);
        const top = Math.max(0, Math.floor(all[1]) - 3);
        const right = Math.min(width, Math.ceil(all[2]) + 3);
        const bottom = Math.min(height, Math.ceil(all[3]) + 3);
        if (right <= left || bottom <= top) return;

        const { viewContext: context, underContext } = this;
        for (const each of [context, underContext]) {
            each.save();
            each.beginPath();
            each.rect(left, top, right - left, bottom - top);
            each.clip();
            each.clearRect(left, top, right - left, bottom - top);
            each.imageSmoothingQuality = 'high';
            each.drawImage(this.blend.canvas, 0, 0, width, height);
        }
        context.globalCompositeOperation = 'source-out';
        context.drawImage(this.snowy, 0, 0, width, height);
        underContext.globalCompositeOperation = 'source-in';
        underContext.drawImage(this.clean, 0, 0, width, height);
        underContext.restore();
        context.globalCompositeOperation = 'lighter';
        context.drawImage(this.under, 0, 0);
        context.globalCompositeOperation = 'source-over';

        this.driftPainter.draw(context);
        for (const cap of this.caps) if (cap.grown > 0 && cap.grown < 1) cap.draw(context);
        this.pieces.draw(context);
        context.restore();
    }
}

const loadCleanPicture = async (width: number): Promise<HTMLImageElement | null> => {
    const size = width * window.devicePixelRatio > 1500 ? 2400 : 1400;
    for (const name of [`corner-clean-${size}.avif`, 'corner-clean-1400.webp']) {
        const image = new Image();
        image.src = asset(name);
        const hasLoaded = await image.decode().then(
            () => true,
            () => false,
        );
        if (hasLoaded) return image;
    }
    return null;
};

export const startWipe = (): void => {
    const corner = find('.corner');
    const snowy = find<HTMLImageElement>('img', corner);
    const start = async (): Promise<void> => {
        snowy.loading = 'eager';
        const [clean] = await Promise.all([
            loadCleanPicture(corner.clientWidth),
            snowy.decode().catch(() => undefined),
        ]);
        if (clean && snowy.naturalWidth) new Wipe(corner, snowy, clean);
    };
    whenVisible(corner, () => void start(), '900px 0px');
};
