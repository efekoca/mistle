import { find } from '../../lib/dom';
import { reducedMotion, screenDensity } from '../../lib/environment';
import { clamp } from '../../lib/math';
import { secondsSince } from '../../lib/time';
import { watchVisibility, whenVisible } from '../../lib/visibility';
import { type BallPainter, createBallPainter } from './painter';
import { Way } from './way';

const LARGEST = 1100;
const STIFFNESS = 5.2;
const TOP_SPEED = 0.62;

class Snowball {
    private readonly canvas: HTMLCanvasElement;
    private readonly painter: BallPainter;
    private readonly shelf = find('.shelf');
    private way = new Way(0, 1, 1);
    private at = reducedMotion ? 1 : 0;
    private speed = 0;
    private painted = -1;
    private isNear = false;
    private request = 0;
    private lastFrame = 0;

    constructor(canvas: HTMLCanvasElement, painter: BallPainter) {
        this.canvas = canvas;
        this.painter = painter;
        canvas.addEventListener('webglcontextlost', () => {
            canvas.style.visibility = 'hidden';
        });
        watchVisibility(
            find('.snowman'),
            (isNear) => {
                this.isNear = isNear;
                this.start();
            },
            '300px 0px',
        );
        window.addEventListener('scroll', () => this.start(), { passive: true });
        window.addEventListener('resize', () => this.resize());
        this.resize();
    }

    private resize(): void {
        const screen = window.innerWidth;
        const width = this.canvas.offsetWidth;
        this.way =
            screen > 900
                ? new Way(screen * 0.188, screen * 0.43, width)
                : new Way(-width * 0.72, screen * 0.02, width);
        this.painter.resize(Math.min(LARGEST, Math.round(width * screenDensity())));
        this.painted = -1;
        this.request ||= requestAnimationFrame(this.frame);
    }

    private goal(): number {
        if (reducedMotion) return 1;
        const height = window.innerHeight;
        const { top } = this.shelf.getBoundingClientRect();
        return window.innerWidth > 900
            ? clamp((height * 1.02 - top) / (height * 0.45), 0, 1)
            : clamp((height * 1.22 - top) / (height * 0.6), 0, 1);
    }

    private start(): void {
        if (this.request || !this.isNear || document.hidden) return;
        this.lastFrame = performance.now();
        this.request = requestAnimationFrame(this.frame);
    }

    private readonly frame = (now: number): void => {
        this.request = 0;
        const dt = secondsSince(this.lastFrame, now, 0.04);
        this.lastFrame = now;
        const goal = this.goal();
        if (!reducedMotion) {
            const pull = STIFFNESS * STIFFNESS * (goal - this.at) - 2 * STIFFNESS * this.speed;
            this.speed = clamp(this.speed + pull * dt, -TOP_SPEED, TOP_SPEED);
            this.at += this.speed * dt;
        }
        if (Math.abs(this.at - this.painted) > 0.0004) this.paint();
        const isMoving = Math.abs(goal - this.at) > 0.0006 || Math.abs(this.speed) > 0.002;
        if (isMoving && this.isNear && !document.hidden) {
            this.request = requestAnimationFrame(this.frame);
        }
    };

    private paint(): void {
        this.painted = this.at;
        const { x, angle, growth } = this.way.at(this.at);
        this.canvas.style.transform = `translateX(${x.toFixed(2)}px)`;
        this.painter.paint(angle, growth);
    }
}

export const startSnowball = (): void => {
    const canvas = find<HTMLCanvasElement>('.snowball');
    const start = async (): Promise<void> => {
        const painter = await createBallPainter(canvas);
        if (painter) new Snowball(canvas, painter);
        else canvas.remove();
    };
    whenVisible(find('.snowman'), () => void start(), '100% 0px');
};
