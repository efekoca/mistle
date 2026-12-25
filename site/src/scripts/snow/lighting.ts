import { smoothstep } from '../lib/math';
import { bumpsX, bumpsY, grain } from './bumps';

export interface Sheet {
    pixels: Int32Array;
    width: number;
    shadowLength: number;
    relief: number;
    coarseRows: Int32Array;
    fineRows: Int32Array;
    mask: Uint8Array | null;
    maskWidth: number;
}

export interface Strand {
    x: number;
    maskX: number;
    firstRow: number;
    lastRow: number;
    top: number;
    bottom: number;
    shadowTop: number;
    shadowStrength: number;
    slope: number;
    body: number;
    coarseColumn: number;
    fineColumn: number;
}

const BEND_STEPS = 256;
const upward = new Float32Array(BEND_STEPS + 1);
const forward = new Float32Array(BEND_STEPS + 1);
const underside = new Float32Array(BEND_STEPS + 1);
for (let i = 0; i <= BEND_STEPS; i++) {
    const v = i / BEND_STEPS;
    const bend = v * v * (1.6 - 0.6 * v);
    upward[i] = bend * 1.15;
    forward[i] = Math.sqrt(Math.max(0, 1 - bend * bend));
    underside[i] = 0.2 * smoothstep(0.42, 0, v);
}

const tones = new Int32Array(256);
for (let i = 0; i < 256; i++) {
    const light = smoothstep(0, 1, i / 255);
    const red = Math.round(152 + 103 * light);
    const green = Math.round(173 + 81 * light);
    const blue = Math.round(213 + 42 * light);
    tones[i] = (blue << 16) | (green << 8) | red;
}

const SHADOW_RED = 6;
const SHADOW_GREEN = 18;
const SHADOW_BLUE = 42;
const SHADOW = (SHADOW_BLUE << 16) | (SHADOW_GREEN << 8) | SHADOW_RED;
const SOLID_LETTER = 60;

const paintSnow = (sheet: Sheet, strand: Strand, lastRow: number): void => {
    const { pixels, width, relief, coarseRows, fineRows } = sheet;
    const { firstRow, top, bottom, slope, body, coarseColumn, fineColumn } = strand;
    const perRow = 1 / (bottom - top);
    let at = strand.x + firstRow * width;

    for (let y = firstRow; y < lastRow; y++, at += width) {
        const belowTop = y + 1 - top;
        const aboveBottom = bottom - y;
        const cover = (belowTop < 1 ? belowTop : 1) * (aboveBottom < 1 ? aboveBottom : 1);
        if (cover <= 0) continue;

        let v = (aboveBottom - 0.5) * perRow;
        v = v < 0 ? 0 : v > 1 ? 1 : v;
        const bend = (v * BEND_STEPS) | 0;
        const coarse = coarseRows[y] + coarseColumn;
        const fine = fineRows[y] + fineColumn;

        const nx =
            slope * (0.25 + 0.75 * v) + (bumpsX[coarse] * 0.16 + bumpsX[fine] * 0.42) * relief;
        const ny =
            upward[bend] - (bumpsY[coarse] * 0.16 + bumpsY[fine] * 0.38) * relief - 0.16 * (1 - v);
        const nz = forward[bend] * body + 0.42;
        const unit = 1 / Math.sqrt(nx * nx + ny * ny + nz * nz);

        let sun = ((-0.52 * nx + 0.7 * ny + 0.49 * nz) * unit + 0.2) / 1.2;
        if (sun < 0) sun = 0;
        const crystal = grain[coarse];
        let light = 0.2 + 0.2 * ny * unit + 0.74 * sun - underside[bend] + (crystal - 0.5) * 0.035;
        if (crystal > 0.992 && sun > 0.55) light += 0.3;

        const tone = tones[light <= 0 ? 0 : light >= 1 ? 255 : (light * 255 + 0.5) | 0];
        pixels[at] = tone | (((cover * 255 + 0.5) | 0) << 24);
    }
};

const paintShadow = (sheet: Sheet, strand: Strand, firstRow: number): void => {
    const { pixels, width, shadowLength, mask, maskWidth } = sheet;
    const { lastRow, maskX, shadowTop, shadowStrength } = strand;
    let at = strand.x + firstRow * width;

    for (let y = firstRow; y < lastRow; y++, at += width) {
        if (mask && mask[y * maskWidth + maskX] < SOLID_LETTER) continue;
        let fade = 1 - (y + 0.5 - shadowTop) / shadowLength;
        fade = fade < 0 ? 0 : fade > 1 ? 1 : fade;
        const shadow = shadowStrength * fade * fade;

        const snow = pixels[at];
        if (snow === 0) {
            pixels[at] = SHADOW | (((shadow * 255 + 0.5) | 0) << 24);
            continue;
        }
        const cover = (snow >>> 24) / 255;
        const alpha = cover + shadow * (1 - cover);
        const share = cover / alpha;
        const red = (SHADOW_RED + ((snow & 255) - SHADOW_RED) * share + 0.5) | 0;
        const green = (SHADOW_GREEN + (((snow >> 8) & 255) - SHADOW_GREEN) * share + 0.5) | 0;
        const blue = (SHADOW_BLUE + (((snow >> 16) & 255) - SHADOW_BLUE) * share + 0.5) | 0;
        pixels[at] = (blue << 16) | (green << 8) | red | (((alpha * 255 + 0.5) | 0) << 24);
    }
};

export const paintStrand = (sheet: Sheet, strand: Strand): void => {
    const snowEnd = Math.min(strand.lastRow, Math.floor(strand.bottom) + 1);
    paintSnow(sheet, strand, snowEnd);
    // The last row of snow is only partly covered, so the shadow starts underneath it.
    paintShadow(sheet, strand, Math.max(strand.firstRow, snowEnd) - 1);
};
