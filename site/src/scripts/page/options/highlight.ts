import { Spring } from '../../lib/spring';
import { createMarkElement, fontSizeOf, type Mark, type Option } from './mark';

interface Spot {
    top: number;
    right: number;
    bottom: number;
}

export class Highlight implements Mark {
    readonly element: HTMLElement;
    private readonly leading: number;
    private readonly trailing: number;
    private readonly top = new Spring();
    private readonly right = new Spring();
    private readonly bottom = new Spring();
    private spots: Spot[] = [];
    private width = 0;
    private height = 0;
    private corner = 0;

    constructor(name: string, leading: number, trailing: number) {
        this.element = createMarkElement(name);
        this.leading = leading;
        this.trailing = trailing;
    }

    fit(options: Option[]): void {
        const fontSize = fontSizeOf(options[0].word);
        const overhang = fontSize * 0.5;
        const gap = fontSize * 0.07;
        this.spots = options.map(({ label, word }) => ({
            top: label.offsetTop + gap,
            right: word.offsetWidth + overhang * 2,
            bottom: label.offsetTop + word.offsetHeight - gap,
        }));
        this.width = Math.max(...this.spots.map(({ right }) => right));
        this.height = this.spots[this.spots.length - 1].bottom + gap;
        this.corner = fontSize * 0.44;
        Object.assign(this.element.style, {
            left: `${-overhang}px`,
            padding: `0 ${overhang}px`,
            width: `${this.width}px`,
            height: `${this.height}px`,
        });
    }

    place(index: number): void {
        const { top, right, bottom } = this.spots[index];
        this.top.jump(top);
        this.right.jump(right);
        this.bottom.jump(bottom);
    }

    move(index: number, dt: number): boolean {
        const { leading, trailing } = this;
        const { top, right, bottom } = this.spots[index];
        const goesDown = top > this.top.value;
        const isMoving = [
            this.top.move(top, goesDown ? trailing : leading, dt),
            this.bottom.move(bottom, goesDown ? leading : trailing, dt),
            this.right.move(right, (leading + trailing) / 2, dt),
        ];
        return isMoving.includes(true);
    }

    draw(): void {
        const top = this.top.value.toFixed(2);
        const right = (this.width - this.right.value).toFixed(2);
        const bottom = (this.height - this.bottom.value).toFixed(2);
        const corner = this.corner.toFixed(1);
        this.element.style.clipPath = `inset(${top}px ${right}px ${bottom}px 0 round ${corner}px)`;
    }
}
