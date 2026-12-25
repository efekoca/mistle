import { findAll, hideFromReaders } from '../lib/dom';
import { finePointer, reducedMotion, screenDensity } from '../lib/environment';
import { clamp } from '../lib/math';
import { moveDebris, scatter } from './debris';
import { density, updateDensity } from './density';
import { Flakes, type View } from './flakes';
import { OPEN_AIR } from './outline';
import { Pile } from './pile';
import { Snowbank } from './snowbank';
import { Strips } from './strips';
import { flakeAmount, onWeatherChange, weather, windSpeed } from './weather';

const DRAWING_BUDGET = 4;
const GATHER_EVERY = 160;

export const piles: Pile[] = [];
export const flakes = new Flakes();

const snowbanks: Snowbank[] = [];
const view: View = { width: 0, height: 0, scrollY: 0 };
const layer = hideFromReaders(document.createElement('div'));
const tallestScreen = document.createElement('i');
let strips: Strips | null = null;
let request = 0;
let lastFrame = 0;
let clock = 0;
let wind = 10;

const wake = (): void => {
    if (!request && !document.hidden && !reducedMotion) request = requestAnimationFrame(frame);
};

const drawPiles = (): void => {
    const until = performance.now() + DRAWING_BUDGET;
    for (const pile of piles) {
        pile.locate();
        const { top, bottom } = pile.bounds;
        const isNear = bottom > view.scrollY - 80 && top < view.scrollY + view.height + 80;
        pile.visible = pile.ready && isNear;
        if (pile.visible) pile.work(until, pile.undrawn);
    }
    for (const pile of piles) {
        if (pile.ready && !pile.visible && pile.undrawn) pile.work(until);
    }
};

const blow = (dt: number): void => {
    const gusts = 1 + 0.34 * Math.sin(clock * 0.53) + 0.22 * Math.sin(clock * 1.31);
    const target = windSpeed() * gusts + 14 * Math.sin(clock * 0.13) + 7 * Math.sin(clock * 0.41);
    wind += (target - wind) * Math.min(1, dt * 1.3);
};

function frame(now: number): void {
    request = 0;
    if (!strips) return;
    const dt = clamp((now - lastFrame) / 1000, 0, 0.05);
    lastFrame = now;
    clock += dt;

    const { scrollY } = window;
    strips.layAround(scrollY, view.height, Math.abs(scrollY - view.scrollY));
    view.scrollY = scrollY;
    flakes.look(view);

    drawPiles();
    blow(dt);
    flakes.move(dt, clock, wind, strips, piles);
    moveDebris(dt, strips, piles, snowbanks);
    wake();
}

const gather = (): void => {
    if (document.hidden || !weather.falling) return;
    for (const pile of piles) {
        if (!pile.visible) continue;
        for (let k = 0; k < 2 + flakeAmount(); k++) {
            const column = (Math.random() * pile.columns) | 0;
            if (pile.ground[column] < OPEN_AIR && pile.cover[column] < 1) pile.add(column, 0.05);
        }
    }
};

const measurePiles = (): void => {
    for (const pile of piles) {
        pile.measure();
        if (reducedMotion && pile.ready) pile.work(0, true);
    }
};

export const measureSnow = (): void => {
    const width = layer.clientWidth;
    const height = Math.max(window.innerHeight, tallestScreen.offsetHeight);
    const changed = screenDensity() !== density || width !== view.width || height !== view.height;
    updateDensity();
    if (changed) {
        const resized = { width, height, scrollY: window.scrollY };
        flakes.refit(resized);
        Object.assign(view, resized);
        strips?.resize(width, height);
    }
    measurePiles();
};

export const pileOn = (element: Element): Pile | undefined =>
    piles.find((pile) => pile.element === element);

export const scatterSnow = (
    screenX: number,
    screenY: number,
    vx: number,
    vy: number,
    amount: number,
): void => {
    if (!reducedMotion) scatter(screenX, screenY + window.scrollY, vx, vy, amount);
};

const sweepWithPointer = (): void => {
    let lastX = 0;
    let lastY = 0;
    let lastTime = 0;
    const sweep = ({ clientX, clientY, timeStamp, buttons }: PointerEvent): void => {
        const dt = (timeStamp - lastTime) / 1000;
        if (!buttons && dt > 0 && dt < 0.12) {
            const dx = clientX - lastX;
            const dy = clientY - lastY;
            const vx = dx / dt;
            const speed = Math.hypot(vx, dy / dt);
            const steps = Math.min(12, (1 + Math.abs(dx) / 14) | 0);
            for (let i = 1; speed > 60 && i <= steps; i++) {
                const x = lastX + (dx * i) / steps;
                const y = window.scrollY + lastY + (dy * i) / steps;
                for (const pile of piles) {
                    const { left, right } = pile.bounds;
                    if (pile.visible && x > left - 20 && x < right + 20)
                        pile.brush(x, y, vx, speed);
                }
            }
        }
        lastX = clientX;
        lastY = clientY;
        lastTime = timeStamp;
    };
    window.addEventListener('pointermove', sweep, { passive: true });
};

export const startSnow = (): void => {
    layer.className = 'snowfall';
    layer.append(tallestScreen);
    if (!reducedMotion) strips = new Strips(layer);
    document.body.append(layer);
    for (const element of findAll('[data-snow]')) piles.push(new Pile(element, wake));
    for (const element of findAll('.snowbank')) snowbanks.push(new Snowbank(element));

    measureSnow();
    flakes.stock(false);
    lastFrame = performance.now();
    wake();
    window.addEventListener('resize', measureSnow);
    const sizes = new ResizeObserver(measurePiles);
    for (const { element } of piles) sizes.observe(element);
    if (reducedMotion) return;

    onWeatherChange(() => flakes.stock(clock > 0));

    document.addEventListener('visibilitychange', () => {
        lastFrame = performance.now();
        wake();
    });
    setInterval(gather, GATHER_EVERY);
    if (finePointer) sweepWithPointer();
};
