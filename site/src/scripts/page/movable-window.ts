import { find } from '../lib/dom';
import { secondsSince } from '../lib/time';
import type { Pile } from '../snow/pile';

const STEPS: Record<string, [x: number, y: number]> = {
    ArrowLeft: [-70, 0],
    ArrowRight: [70, 0],
    ArrowUp: [0, -50],
    ArrowDown: [0, 50],
};
const REACHABLE = 100;

const stack = new Set<HTMLElement>();

const bringToFront = (element: HTMLElement): void => {
    stack.delete(element);
    stack.add(element);
    [...stack].forEach((each, index) => {
        each.style.zIndex = String(5 + index);
    });
};

export class MovableWindow {
    private readonly element: HTMLElement;
    private readonly pile: Pile | undefined;
    private readonly name: string;
    private readonly dots: HTMLElement;
    private readonly room: HTMLElement;
    private readonly at = { x: 0, y: 0 };
    private readonly goal = { x: 0, y: 0 };
    private readonly speed = { x: 0, y: 0 };
    private grip: PointerEvent | null = null;
    private request = 0;
    private lastFrame = 0;

    constructor(element: HTMLElement, pile: Pile | undefined, name: string) {
        this.element = element;
        this.pile = pile;
        this.name = name;
        this.dots = find('.window-buttons', element);
        this.room = element.closest<HTMLElement>('.section') ?? document.body;
        this.dress();
        window.addEventListener('resize', () => this.refit());
        element.addEventListener('pointerdown', (event) => this.take(event));
        element.addEventListener('pointermove', (event) => this.drag(event));
        element.addEventListener('pointerup', (event) => this.letGo(event));
        element.addEventListener('pointercancel', (event) => this.letGo(event));
        element.addEventListener('keydown', (event) => this.nudge(event));
    }

    private get isFixed(): boolean {
        return getComputedStyle(this.dots).display === 'none';
    }

    private dress(): void {
        const { element, at, goal, isFixed } = this;
        element.classList.toggle('is-movable', !isFixed);
        if (isFixed) {
            for (const name of ['tabindex', 'role', 'aria-label']) element.removeAttribute(name);
            element.style.translate = '';
            at.x = at.y = goal.x = goal.y = 0;
            return;
        }
        element.tabIndex = 0;
        element.setAttribute('role', 'group');
        element.setAttribute(
            'aria-label',
            `${this.name}. Drag it, or press the arrow keys to move it.`,
        );
    }

    private refit(): void {
        if (this.isFixed === this.element.classList.contains('is-movable')) this.dress();
        if (this.isFixed) return;
        this.keepInReach();
        this.glide();
    }

    private take(event: PointerEvent): void {
        const { element, speed } = this;
        const target = event.target as Element;
        const scrollsInstead = event.pointerType === 'touch' && target !== this.dots;
        if (event.button || scrollsInstead || target.closest('label') || this.isFixed) return;
        this.grip = event;
        bringToFront(element);
        element.classList.add('is-held');
        cancelAnimationFrame(this.request);
        this.request = 0;
        speed.x = speed.y = 0;
        element.setPointerCapture(event.pointerId);
    }

    private drag(event: PointerEvent): void {
        const { grip, at, goal } = this;
        if (event.pointerId !== grip?.pointerId) return;
        const dx = event.clientX - grip.clientX;
        const dy = event.clientY - grip.clientY;
        if (!dx && !dy) return;
        const dt = (event.timeStamp - grip.timeStamp) / 1000;
        this.grip = event;
        goal.x = at.x += dx;
        goal.y = at.y += dy;
        this.show();
        this.shake(dx, dy, dt || 0.008);
    }

    private letGo({ pointerId }: PointerEvent): void {
        if (pointerId !== this.grip?.pointerId) return;
        this.grip = null;
        this.element.classList.remove('is-held');
        this.keepInReach();
        this.glide();
    }

    private nudge(event: KeyboardEvent): void {
        const step = STEPS[event.key];
        if (!step || event.target !== this.element || this.isFixed) return;
        event.preventDefault();
        bringToFront(this.element);
        this.goal.x += step[0];
        this.goal.y += step[1];
        this.keepInReach();
        this.glide();
    }

    private keepInReach(): void {
        const { at, goal } = this;
        const box = this.element.getBoundingClientRect();
        const room = this.room.getBoundingClientRect();
        const left = box.left + goal.x - at.x;
        const top = box.top + goal.y - at.y;
        const leftmost = REACHABLE - box.width;
        const rightmost = window.innerWidth - REACHABLE;
        if (left < leftmost) goal.x += leftmost - left;
        if (left > rightmost) goal.x -= left - rightmost;
        if (top < room.top + 60) goal.y += room.top + 60 - top;
        if (top > room.bottom - 160) goal.y -= top - (room.bottom - 160);
    }

    private glide(): void {
        const { at, goal } = this;
        if (this.request || (at.x === goal.x && at.y === goal.y)) return;
        this.lastFrame = performance.now();
        this.request = requestAnimationFrame(this.frame);
    }

    private readonly frame = (now: number): void => {
        const { at, goal } = this;
        const dt = secondsSince(this.lastFrame, now, 0.05);
        this.lastFrame = now;
        const share = 1 - Math.exp(-dt * 11);
        const dx = (goal.x - at.x) * share;
        const dy = (goal.y - at.y) * share;
        at.x += dx;
        at.y += dy;
        this.show();
        this.shake(dx, dy, dt);
        const left = Math.abs(goal.x - at.x) + Math.abs(goal.y - at.y);
        this.request = left > 0.4 ? requestAnimationFrame(this.frame) : 0;
    };

    private show(): void {
        this.element.style.translate = `${this.at.x.toFixed(2)}px ${this.at.y.toFixed(2)}px`;
    }

    private shake(dx: number, dy: number, dt: number): void {
        const { pile, speed } = this;
        if (dt <= 0) return;
        const share = Math.min(1, dt * 18);
        speed.x += (dx / dt - speed.x) * share;
        speed.y += (dy / dt - speed.y) * share;
        pile?.locate();
        pile?.pull(dx, speed.x, speed.y);
    }
}
