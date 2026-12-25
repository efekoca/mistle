import { loadScript } from '../../lib/assets';
import { find } from '../../lib/dom';
import { reducedMotion } from '../../lib/environment';
import { watchVisibility, whenVisible } from '../../lib/visibility';
import { onWeatherChange, weather } from '../../snow/weather';

export interface View {
    place: string;
    time: string;
}

const WINDS = ['Calm', 'Breeze', 'Windy', 'Blizzard'];
const FADE = 520;

export class LivingScene {
    private readonly canvas = find<HTMLCanvasElement>('.landscape canvas');
    private motion: SceneMotion | null = null;
    private view: View;
    private isOnScreen = false;
    private timer = 0;

    constructor(view: View) {
        this.view = view;
        if (reducedMotion) return;
        whenVisible(this.canvas, () => void this.load(), '90% 0px');
        watchVisibility(this.canvas, (isOnScreen) => {
            this.isOnScreen = isOnScreen;
            this.update();
        });
        document.addEventListener('visibilitychange', () => this.update());
        onWeatherChange(() => this.update());
    }

    change(view: View): void {
        this.view = view;
        if (!this.motion) return;
        this.canvas.classList.remove('is-on');
        clearTimeout(this.timer);
        this.timer = window.setTimeout(() => this.show(), FADE);
    }

    private async load(): Promise<void> {
        if (!(await loadScript('scene-live.js'))) return;
        try {
            this.motion = new window.SceneMotion(this.canvas);
        } catch {
            return;
        }
        this.show();
    }

    private show(): void {
        this.update();
        this.canvas.classList.add('is-on');
    }

    private update(): void {
        this.motion?.setParams({
            sceneId: this.view.place,
            time: this.view.time,
            wind: WINDS[weather.wind],
            level: 'natural',
            details: true,
            active: this.isOnScreen && !document.hidden,
            imageWidth: 16,
            imageHeight: 9,
        });
    }
}
