import { loadScript } from '../../lib/assets';
import { find, hideFromReaders } from '../../lib/dom';
import { reducedMotion, screenDensity } from '../../lib/environment';
import { clamp } from '../../lib/math';
import { secondsSince } from '../../lib/time';
import { watchVisibility } from '../../lib/visibility';
import { allCoats, type Coat, currentCoat, onCoatChange } from './coat';

const VIEW = { az: -20, el: 5, height: 2.62, focus: 1, x: -0.12, z: -0.1 };
const LARGEST = 1300;
const LOOK_EVERY = 24;
const CHANGE_LASTS = 0.35;

interface FromKiri {
    ready?: boolean;
    coat?: Coat;
    slow?: boolean;
    error?: string;
}

interface FromTailor {
    cut?: object;
    hand: Transferable[];
}

// The canvas lies on top of the still picture. The two only change places while Kiri holds the pose
// of the picture, so there is never a second cat behind the first.
class LiveKiri {
    private readonly box = find('.live-kiri');
    private readonly picture = find('picture', this.box);
    private readonly canvas = hideFromReaders(document.createElement('canvas'));
    private readonly workerUrl: string;
    private readonly worker: Worker;
    private readonly firstCoat = currentCoat();
    private tailor: Worker | null = null;
    private coat = this.firstCoat;
    private size = this.fittingSize();
    private isLive = false;
    private isLeaving = false;
    private share = 0;
    private lastLook = 0;
    private lastFrame = 0;
    private request = 0;

    constructor() {
        const surface = this.canvas.transferControlToOffscreen();
        this.workerUrl = URL.createObjectURL(
            new Blob([window.KIRI_WORKER], { type: 'text/javascript' }),
        );
        this.worker = new Worker(this.workerUrl);
        this.worker.onerror = () => this.remove();
        this.worker.onmessage = ({ data }: MessageEvent<FromKiri>) => this.hear(data);
        this.worker.postMessage({ canvas: surface, size: this.size, coat: this.coat, view: VIEW }, [
            surface,
        ]);
        this.box.append(this.canvas);
        onCoatChange((coat) => this.wear(coat));
        this.watch();
    }

    private watch(): void {
        watchVisibility(this.box, (near) => this.worker.postMessage({ near }), '80px');

        window.addEventListener('resize', () => {
            const size = this.fittingSize();
            if (Math.abs(size - this.size) <= 8) return;
            this.size = size;
            this.worker.postMessage({ size });
        });
        window.addEventListener('pointermove', (event) => this.lookAt(event), { passive: true });
        this.canvas.addEventListener('pointerdown', ({ clientX }) => {
            const { left, width } = this.box.getBoundingClientRect();
            this.stroke((clientX - left) / width);
        });
    }

    private fittingSize(): number {
        return Math.min(LARGEST, Math.round(this.box.offsetWidth * screenDensity()));
    }

    private hear({ ready, coat, slow, error }: FromKiri): void {
        if (error) {
            this.remove();
        } else if (slow) {
            this.isLeaving = true;
            this.turnTo(0);
        } else if (ready) {
            this.sewOtherCoats();
        } else if (coat === this.coat) {
            this.turnTo(1);
        }
    }

    private turnTo(share: 0 | 1): void {
        const frame = (now: number): void => {
            const step = secondsSince(this.lastFrame, now, 0.034) / CHANGE_LASTS;
            this.lastFrame = now;
            this.divide(clamp(this.share + (share ? step : -step), 0, 1));
            if (this.share !== share) this.request = requestAnimationFrame(frame);
            else if (this.isLeaving) this.remove();
            else if (share) this.goLive();
        };
        cancelAnimationFrame(this.request);
        this.lastFrame = performance.now();
        this.request = requestAnimationFrame(frame);
    }

    // Both change in the same frame and add up to one whole cat, shadow included.
    private divide(share: number): void {
        this.share = share;
        this.canvas.style.opacity = String(share);
        this.picture.style.opacity = String(1 - share);
        this.box.classList.toggle('is-changing', share > 0 && share < 1);
    }

    private goLive(): void {
        this.isLive = true;
        this.worker.postMessage({ play: true });
    }

    private remove(): void {
        cancelAnimationFrame(this.request);
        this.divide(0);
        this.canvas.remove();
        this.worker.terminate();
        this.tailor?.terminate();
    }

    private sewOtherCoats(): void {
        const tailor = new Worker(this.workerUrl);
        this.tailor = tailor;
        tailor.onmessage = ({ data: { cut, hand } }: MessageEvent<FromTailor>) => {
            if (cut) {
                this.worker.postMessage({ cut }, hand);
            } else {
                this.tailor = null;
                URL.revokeObjectURL(this.workerUrl);
            }
        };
        const missing = allCoats.filter((coat) => coat !== this.firstCoat);
        tailor.postMessage({ sew: missing, coat: this.coat });
    }

    private wear(coat: Coat): void {
        this.coat = coat;
        if (!this.isLive) this.turnTo(0);
        this.worker.postMessage({ coat });
        this.tailor?.postMessage({ coat });
    }

    private lookAt({ clientX, clientY, timeStamp }: PointerEvent): void {
        if (timeStamp - this.lastLook < LOOK_EVERY) return;
        this.lastLook = timeStamp;
        const { left, top, bottom, width, height } = this.box.getBoundingClientRect();
        if (bottom < -200) return;

        const dx = (clientX - (left + width * 0.52)) / (window.innerWidth * 0.42);
        const dy = (top + height * 0.4 - clientY) / (window.innerHeight * 0.5);
        this.worker.postMessage({ look: [clamp(0.42 + dx * 0.9, -1, 1), clamp(dy, -1, 1)] });

        const x = (clientX - left) / width;
        const y = (clientY - top) / height;
        if (x > 0.26 && x < 0.86 && y > 0.16 && y < 0.58) this.stroke(x);
    }

    private stroke(x: number): void {
        this.worker.postMessage({ stroke: clamp((x - 0.55) * 3, -1, 1) });
    }
}

const canBeLive = (): boolean =>
    !reducedMotion &&
    !navigator.connection?.saveData &&
    'OffscreenCanvas' in window &&
    'transferControlToOffscreen' in HTMLCanvasElement.prototype;

export const startLiveKiri = (): void => {
    if (!canBeLive()) return;
    window.addEventListener('load', () => {
        setTimeout(async () => {
            if (await loadScript('kiri-live.js')) new LiveKiri();
        }, 250);
    });
};
