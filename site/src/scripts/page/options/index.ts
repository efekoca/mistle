import { find, findAll } from '../../lib/dom';
import { reducedMotion } from '../../lib/environment';
import { secondsSince } from '../../lib/time';
import { Highlight } from './highlight';
import type { Mark, Option } from './mark';
import { Ring } from './ring';

class OptionList {
    private readonly element: HTMLElement;
    private readonly options: Option[];
    private readonly mark: Mark;
    private readonly hint: Highlight | null = null;
    private isMeasured = false;
    private chosen = 0;
    private pointed = -1;
    private request = 0;
    private lastFrame = 0;

    constructor(element: HTMLElement) {
        this.element = element;
        this.options = findAll('label', element).map((label) => ({
            label,
            word: find('span', label),
            input: find<HTMLInputElement>('input', label),
        }));
        if (element.closest('.coats')) {
            this.mark = new Ring();
        } else {
            this.mark = new Highlight('options-mark', 27, 16);
            this.mark.element.append(...this.options.map(({ word }) => word.cloneNode(true)));
            this.hint = new Highlight('options-hint', 34, 26);
        }
        element.append(this.mark.element);
        if (this.hint) this.followPointer(this.hint);
        new ResizeObserver(this.measure).observe(element);
        window.addEventListener('resize', this.measure);
        this.measure();
    }

    readonly measure = (): void => {
        if (!this.element.offsetWidth) return;
        this.isMeasured = true;
        this.chosen = this.checked();
        this.mark.fit(this.options);
        if (this.pointed >= 0) this.hint?.fit(this.options);
        this.settle();
    };

    follow(): void {
        const checked = this.checked();
        if (checked === this.chosen || !this.isMeasured) return;
        this.chosen = checked;
        this.start();
    }

    private checked(): number {
        return Math.max(
            0,
            this.options.findIndex(({ input }) => input.checked),
        );
    }

    private followPointer(hint: Highlight): void {
        this.element.append(hint.element);
        this.options.forEach(({ label }, index) => {
            label.addEventListener('pointerenter', ({ pointerType }) => {
                if (pointerType === 'touch' || !this.isMeasured) return;
                if (this.pointed < 0) {
                    hint.fit(this.options);
                    hint.place(index);
                }
                this.pointed = index;
                hint.element.classList.add('is-on');
                this.start();
            });
        });
        this.element.addEventListener('pointerleave', () => {
            this.pointed = -1;
            hint.element.classList.remove('is-on');
        });
    }

    private settle(): void {
        this.mark.place(this.chosen);
        if (this.pointed >= 0) this.hint?.place(this.pointed);
        this.draw();
    }

    private draw(): void {
        this.mark.draw();
        if (this.pointed >= 0) this.hint?.draw();
    }

    private start(): void {
        if (reducedMotion) {
            this.settle();
        } else if (!this.request) {
            this.lastFrame = performance.now();
            this.request = requestAnimationFrame(this.frame);
        }
    }

    private readonly frame = (now: number): void => {
        const dt = secondsSince(this.lastFrame, now, 0.034);
        this.lastFrame = now;
        const isMarkMoving = this.mark.move(this.chosen, dt);
        const isHintMoving = this.pointed >= 0 && this.hint?.move(this.pointed, dt);
        const isMoving = isMarkMoving || isHintMoving;
        if (isMoving) this.draw();
        else this.settle();
        this.request = isMoving ? requestAnimationFrame(this.frame) : 0;
    };
}

const lists: OptionList[] = [];

export const followChoices = (): void => {
    for (const list of lists) list.follow();
};

export const measureOptionLists = (): void => {
    for (const list of lists) list.measure();
};

export const startOptionLists = (): void => {
    for (const element of findAll('.options')) lists.push(new OptionList(element));
    document.addEventListener('change', followChoices);
};
