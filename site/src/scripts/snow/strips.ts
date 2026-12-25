import { context2d, createCanvas } from '../lib/dom';
import { density } from './density';

interface Strip {
    canvas: HTMLCanvasElement;
    context: CanvasRenderingContext2D;
    index: number | null;
    drawn: boolean;
    isBlank: boolean;
}

const COUNT = 4;

export class Strips {
    height = 0;
    private readonly strips: Strip[];
    private beat = 0;

    constructor(parent: HTMLElement) {
        this.strips = Array.from({ length: COUNT }, () => {
            const canvas = parent.appendChild(createCanvas(300, 150));
            return { canvas, context: context2d(canvas), index: null, drawn: false, isBlank: true };
        });
    }

    resize(width: number, screenHeight: number): void {
        this.height = Math.ceil(screenHeight / 16) * 8;
        for (const strip of this.strips) {
            strip.index = null;
            strip.canvas.style.height = `${this.height}px`;
            strip.canvas.width = Math.round(width * density);
            strip.canvas.height = Math.round(this.height * density);
            strip.isBlank = true;
        }
    }

    layAround(scrollY: number, screenHeight: number, travelled: number): void {
        const { height } = this;
        const ahead = travelled * 3;
        const first = Math.floor(scrollY / height - 0.5);
        this.beat++;
        for (let index = first; index < first + COUNT; index++) {
            const strip = this.strips[index & (COUNT - 1)];
            const moved = strip.index !== index;
            const isNear =
                (index + 1) * height > scrollY - ahead &&
                index * height < scrollY + screenHeight + ahead;
            strip.drawn = moved || isNear || ((this.beat + index) & 3) === 0;
            if (moved) {
                strip.index = index;
                strip.canvas.style.transform = `translate3d(0,${index * height}px,0)`;
            }
            if (!strip.drawn) continue;
            this.clear(strip);
            this.usePageUnits(strip.context, index);
        }
    }

    usePageUnits(context: CanvasRenderingContext2D, index: number): void {
        context.setTransform(density, 0, 0, density, 0, -index * this.height * density);
    }

    at(index: number): CanvasRenderingContext2D | null {
        const strip = this.strips[index & (COUNT - 1)];
        if (strip.index !== index || !strip.drawn) return null;
        strip.isBlank = false;
        return strip.context;
    }

    draw(y: number, reach: number, paint: (context: CanvasRenderingContext2D) => void): void {
        const last = Math.floor((y + reach) / this.height);
        for (let index = Math.floor((y - reach) / this.height); index <= last; index++) {
            const context = this.at(index);
            if (context) paint(context);
        }
    }

    private clear(strip: Strip): void {
        if (strip.isBlank) return;
        strip.context.setTransform(1, 0, 0, 1, 0, 0);
        strip.context.clearRect(0, 0, strip.canvas.width, strip.canvas.height);
        strip.isBlank = true;
    }
}
