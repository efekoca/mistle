import { clamp, randomBetween } from '../lib/math';
import { density } from './density';
import { OPEN_AIR } from './outline';
import type { Pile } from './pile';
import { flakeSprite, nearFlakeSprite } from './sprites';
import type { Strips } from './strips';
import { flakeAmount, weather } from './weather';

interface Flake {
    x: number;
    y: number;
    size: number;
    near: boolean;
    radius: number;
    speed: number;
    alpha: number;
    phase: number;
    sway: number;
    shown: number;
    veil: number;
}

export interface View {
    width: number;
    height: number;
    scrollY: number;
}

const SCREENS = 3;
const MARGIN = 20;
const SMEAR_FROM = 170;
const WINDOW_VEIL = 0.7;
const VEIL_SPEED = 1.5;

export class Flakes {
    readonly list: Flake[] = [];
    private view: View = { width: 0, height: 0, scrollY: 0 };
    private span = 0;
    private top = 0;

    look(view: View): void {
        this.view = view;
        this.span = view.height * SCREENS;
        this.top = view.scrollY - (this.span - view.height) / 2;
    }

    refit(view: View): void {
        const { top, span, list } = this;
        const across = view.width / this.view.width;
        this.look(view);
        for (const flake of list) {
            flake.x *= across;
            flake.y = this.top + ((flake.y - top) * this.span) / span;
        }
    }

    stock(started: boolean): number {
        const { width, height } = this.view;
        const wanted = this.wanted(width, height);
        while (this.list.length < wanted) {
            const flake = this.create();
            if (started && this.isOnScreen(flake.y)) {
                if (Math.random() < 0.5) flake.y -= height + 40;
                else flake.shown = 0;
            }
            this.list.push(flake);
        }
        return wanted;
    }

    move(dt: number, clock: number, wind: number, strips: Strips, piles: Pile[]): void {
        const { list, view, span, top } = this;
        const wanted = this.stock(true);
        for (let i = list.length - 1; i >= 0; i--) {
            const flake = list[i];
            if (flake.y < top || flake.y >= top + span) {
                flake.y -= Math.floor((flake.y - top) / span) * span;
            }
            if (i >= wanted && !this.isOnScreen(flake.y)) {
                list[i] = list[list.length - 1];
                list.pop();
                continue;
            }
            const fromY = flake.y;
            const vx = wind * (0.4 + flake.size) + Math.sin(clock * flake.sway + flake.phase) * 13;
            const vy = flake.speed * (1 + Math.min(1, Math.abs(wind) / 520));
            flake.y += vy * dt;
            flake.x += vx * dt;
            flake.shown = Math.min(1, flake.shown + dt * 1.6);
            const veil = this.isInFrontOfWindow(flake, piles) ? WINDOW_VEIL : 0;
            flake.veil += clamp(veil - flake.veil, -dt * VEIL_SPEED, dt * VEIL_SPEED);

            if (this.lands(flake, fromY, piles)) {
                this.restartOutOfSight(flake);
                continue;
            }
            if (flake.x > view.width + 24) flake.x = -20;
            else if (flake.x < -64) flake.x = view.width + 18;
            this.draw(flake, vx, vy, strips);
        }
    }

    private wanted(width: number, height: number): number {
        if (!weather.falling) return 0;
        const usual = clamp((width * height) / 11500, 28, 170);
        return Math.round((usual * flakeAmount() * this.span) / height);
    }

    private create(): Flake {
        const size = Math.random();
        const near = Math.random() < 0.06;
        return {
            size,
            near,
            radius: near ? randomBetween(4.6, 7) : 1.3 + size * size * 3.1,
            speed: near ? randomBetween(104, 136) : 34 + size * 66,
            alpha: near ? 1 : 0.72 + size * 0.28,
            x: randomBetween(-60, this.view.width + 20),
            y: this.top + Math.random() * this.span,
            phase: randomBetween(0, 6.28),
            sway: randomBetween(0.5, 1.3),
            shown: 1,
            veil: 0,
        };
    }

    private restartOutOfSight(flake: Flake): void {
        Object.assign(flake, this.create());
        if (this.isOnScreen(flake.y)) {
            flake.y = this.top + Math.random() * (this.view.scrollY - MARGIN - this.top);
        }
    }

    private isOnScreen(y: number): boolean {
        const { scrollY, height } = this.view;
        return y > scrollY - MARGIN && y < scrollY + height + MARGIN;
    }

    private isInFrontOfWindow({ x, y }: Flake, piles: Pile[]): boolean {
        for (const { isWindow, ready, bounds } of piles) {
            if (!isWindow || !ready) continue;
            const { left, right, top, bottom } = bounds;
            if (x > left && x < right && y > top && y < bottom) return true;
        }
        return false;
    }

    private lands(flake: Flake, fromY: number, piles: Pile[]): boolean {
        if (flake.near || flake.size <= 0.35) return false;
        for (const pile of piles) {
            if (!pile.visible) continue;
            const { left, right, top, bottom } = pile.bounds;
            if (flake.y < top - pile.depth * 2 || fromY > bottom) continue;
            if (flake.x < left || flake.x > right) continue;
            const column = pile.columnAt(flake.x);
            if (column < 0 || column >= pile.columns) continue;
            if (pile.ground[column] > OPEN_AIR || pile.heightAt(column, 1) < 2) continue;
            const surface = pile.surfaceAt(column);
            if (fromY >= surface || flake.y < surface) continue;
            pile.add(column, 0.05 + 0.06 * flake.size);
            return true;
        }
        return false;
    }

    private draw(flake: Flake, vx: number, vy: number, strips: Strips): void {
        const { x, y, radius, near } = flake;
        const { height } = strips;
        const sprite = near ? nearFlakeSprite : flakeSprite;
        const alpha = flake.alpha * flake.shown * (1 - flake.veil);
        const speed = Math.hypot(vx, vy);
        const stretch = speed < SMEAR_FROM ? 1 : 1 + ((speed - SMEAR_FROM) * 0.017) / (radius * 2);
        const reach = radius * stretch;
        const last = Math.floor((y + reach) / height);
        for (let index = Math.floor((y - reach) / height); index <= last; index++) {
            const context = strips.at(index);
            if (!context) continue;
            if (stretch === 1) {
                context.globalAlpha = alpha;
                context.drawImage(sprite, x - radius, y - radius, radius * 2, radius * 2);
                continue;
            }
            const alongX = (density * vx) / speed;
            const alongY = (density * vy) / speed;
            context.globalAlpha = alpha / Math.sqrt(Math.sqrt(stretch));
            context.setTransform(
                alongX * stretch,
                alongY * stretch,
                -alongY,
                alongX,
                density * x,
                density * (y - index * height),
            );
            context.drawImage(sprite, -radius, -radius, radius * 2, radius * 2);
            strips.usePageUnits(context, index);
        }
    }
}
