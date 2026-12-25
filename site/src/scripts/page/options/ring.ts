import { Spring } from '../../lib/spring';
import { createMarkElement, fontSizeOf, type Mark, type Option } from './mark';

const STIFFNESS = 17;

export class Ring implements Mark {
    readonly element = createMarkElement('options-ring');
    private readonly x = new Spring();
    private readonly y = new Spring();
    private spots: { x: number; y: number }[] = [];

    fit(options: Option[]): void {
        const fontSize = fontSizeOf(options[0].word);
        this.spots = options.map(({ label, word }) => ({
            x: label.offsetLeft + word.offsetLeft + fontSize * 0.39,
            y: label.offsetTop + word.offsetHeight / 2,
        }));
        this.element.style.fontSize = `${fontSize}px`;
    }

    place(index: number): void {
        this.x.jump(this.spots[index].x);
        this.y.jump(this.spots[index].y);
    }

    move(index: number, dt: number): boolean {
        const isMovingX = this.x.move(this.spots[index].x, STIFFNESS, dt);
        const isMovingY = this.y.move(this.spots[index].y, STIFFNESS, dt);
        return isMovingX || isMovingY;
    }

    draw(): void {
        const x = this.x.value.toFixed(2);
        const y = this.y.value.toFixed(2);
        this.element.style.transform = `translate(${x}px, ${y}px)`;
    }
}
