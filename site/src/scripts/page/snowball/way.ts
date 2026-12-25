import { clamp } from '../../lib/math';

interface Stage {
    x: number;
    growth: number;
    angle: number;
}

const STEPS = 240;
const RADIUS = 0.455;

export class Way {
    private readonly stages: Stage[] = [];

    constructor(from: number, to: number, ballSize: number) {
        let angle = 0;
        for (let i = 0; i <= STEPS; i++) {
            const t = i / STEPS;
            const x = from + (to - from) * t;
            const growth = 0.34 + 0.66 * Math.pow(t, 0.8);
            const before = this.stages[i - 1];
            if (before)
                angle -= (x - before.x) / ((RADIUS * ballSize * (growth + before.growth)) / 2);
            this.stages.push({ x, growth, angle });
        }
    }

    at(t: number): Stage {
        const position = clamp(t, 0, 1) * STEPS;
        const index = Math.min(STEPS - 1, position | 0);
        const share = position - index;
        const from = this.stages[index];
        const to = this.stages[index + 1];
        return {
            x: from.x + (to.x - from.x) * share,
            growth: from.growth + (to.growth - from.growth) * share,
            angle: from.angle + (to.angle - from.angle) * share,
        };
    }
}
