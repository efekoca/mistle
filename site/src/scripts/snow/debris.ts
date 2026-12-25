import { clamp, randomBetween } from '../lib/math';
import { OPEN_AIR } from './outline';
import type { Pile } from './pile';
import type { Snowbank } from './snowbank';
import { flakeSprite, lumpSprites } from './sprites';
import type { Strips } from './strips';

interface Lump {
    x: number;
    y: number;
    vx: number;
    vy: number;
    radius: number;
    angle: number;
    spin: number;
    sprite: HTMLCanvasElement;
    from: Pile | null;
    age: number;
}

interface Dust {
    x: number;
    y: number;
    vx: number;
    vy: number;
    radius: number;
    age: number;
    life: number;
}

const MOST_LUMPS = 140;
const MOST_DUST = 500;

const lumps: Lump[] = [];
const dust: Dust[] = [];

const anyLump = (): HTMLCanvasElement => lumpSprites[(Math.random() * lumpSprites.length) | 0];

export const puff = (x: number, y: number, amount: number, vx: number): void => {
    for (let i = 0; i < amount * 4 && dust.length < MOST_DUST; i++) {
        dust.push({
            x: x + randomBetween(-9, 9),
            y: y + randomBetween(-3, 5),
            vx: vx + randomBetween(-80, 80),
            vy: randomBetween(-170, -20),
            radius: randomBetween(0.9, 3.4),
            age: 0,
            life: randomBetween(0.5, 1.2),
        });
    }
};

export const dropLump = (
    from: Pile,
    x: number,
    y: number,
    vx: number,
    vy: number,
    radius: number,
): void => {
    if (lumps.length >= MOST_LUMPS) return;
    lumps.push({
        x,
        y,
        vx: vx + randomBetween(-30, 30),
        vy,
        radius,
        angle: randomBetween(-0.4, 0.4),
        spin: randomBetween(-2.4, 2.4),
        sprite: anyLump(),
        from,
        age: 0,
    });
};

export const scatter = (x: number, y: number, vx: number, vy: number, amount: number): void => {
    for (let left = Math.min(26, Math.round(amount)); left > 0; left--) {
        if (Math.random() < 0.26) {
            if (lumps.length >= MOST_LUMPS) continue;
            lumps.push({
                x: x + randomBetween(-24, 24),
                y: y + randomBetween(-18, 18),
                vx: vx * randomBetween(0.15, 0.6) + randomBetween(-60, 60),
                vy: vy * randomBetween(0.05, 0.35) + randomBetween(-110, 30),
                radius: randomBetween(2.4, 7),
                angle: randomBetween(0, 6),
                spin: randomBetween(-5, 5),
                sprite: anyLump(),
                from: null,
                age: 0,
            });
        } else if (dust.length < MOST_DUST) {
            dust.push({
                x: x + randomBetween(-26, 26),
                y: y + randomBetween(-22, 22),
                vx: vx * randomBetween(0.15, 0.6) + randomBetween(-60, 60),
                vy: vy * randomBetween(0.05, 0.35) + randomBetween(-120, 20),
                radius: randomBetween(0.8, 2.4),
                age: 0,
                life: randomBetween(0.7, 1.4),
            });
        }
    }
};

const landsOnPile = (lump: Lump, fromY: number, piles: Pile[]): boolean => {
    for (const pile of piles) {
        const justLeft = pile === lump.from && lump.age < 0.35;
        const { left, right, top } = pile.bounds;
        if (!pile.visible || justLeft || lump.x < left + 4 || lump.x > right - 4) continue;
        const column = pile.columnAt(lump.x);
        if (pile.ground[column] > OPEN_AIR) continue;
        if (fromY > top + 4 || lump.y < pile.surfaceAt(column)) continue;
        pile.add(column, clamp(lump.radius * 0.03, 0.05, 0.5));
        puff(lump.x, lump.y - 3, 1, 0);
        return true;
    }
    return false;
};

const landsOnSnowbank = (lump: Lump, fromY: number, snowbanks: Snowbank[]): boolean => {
    for (const { bounds } of snowbanks) {
        const y = bounds.top + bounds.height * 0.36;
        if (fromY > y || lump.y <= y) continue;
        puff(lump.x, y, clamp(lump.radius / 5, 1, 4), 0);
        return true;
    }
    return false;
};

const moveLumps = (dt: number, strips: Strips, piles: Pile[], snowbanks: Snowbank[]): void => {
    if (lumps.length) for (const snowbank of snowbanks) snowbank.locate();
    for (let i = lumps.length - 1; i >= 0; i--) {
        const lump = lumps[i];
        const fromY = lump.y;
        lump.age += dt;
        lump.vy += 1500 * dt;
        lump.vx *= 1 - 0.6 * dt;
        lump.x += lump.vx * dt;
        lump.y += lump.vy * dt;
        lump.angle += lump.spin * dt;

        const landed = landsOnPile(lump, fromY, piles) || landsOnSnowbank(lump, fromY, snowbanks);
        if (landed || lump.age > 5) {
            lumps.splice(i, 1);
            continue;
        }
        const { x, y, angle, radius, sprite } = lump;
        strips.draw(y, radius * 1.9, (context) => {
            context.globalAlpha = 1;
            context.save();
            context.translate(x, y);
            context.rotate(angle);
            context.drawImage(sprite, -radius * 1.3, -radius * 1.3, radius * 2.6, radius * 2.6);
            context.restore();
        });
    }
};

const moveDust = (dt: number, strips: Strips): void => {
    for (let i = dust.length - 1; i >= 0; i--) {
        const speck = dust[i];
        speck.age += dt;
        if (speck.age > speck.life) {
            dust.splice(i, 1);
            continue;
        }
        speck.vy += 460 * dt;
        speck.vx *= 1 - 1.8 * dt;
        speck.vy *= 1 - 1.1 * dt;
        speck.x += speck.vx * dt;
        speck.y += speck.vy * dt;

        const { x, y, radius, age, life } = speck;
        strips.draw(y, radius, (context) => {
            context.globalAlpha = 1 - age / life;
            context.drawImage(flakeSprite, x - radius, y - radius, radius * 2, radius * 2);
        });
    }
};

export const moveDebris = (
    dt: number,
    strips: Strips,
    piles: Pile[],
    snowbanks: Snowbank[],
): void => {
    moveLumps(dt, strips, piles, snowbanks);
    moveDust(dt, strips);
};
