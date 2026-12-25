declare const ASSETS: string;

interface SceneMotion {
    setParams(params: {
        sceneId: string;
        time: string;
        wind: string;
        level: string;
        details: boolean;
        active: boolean;
        imageWidth: number;
        imageHeight: number;
    }): void;
}

interface Window {
    KIRI_WORKER: string;
    SceneMotion: new (canvas: HTMLCanvasElement) => SceneMotion;
}

interface Navigator {
    readonly connection?: { readonly saveData?: boolean };
}

declare module '*.glsl' {
    const source: string;
    export default source;
}
