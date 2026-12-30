const { src } = document.currentScript as HTMLScriptElement;
const folder = new URL(`${ASSETS}/`, src).href;

export const asset = (path: string): string => folder + path;

export const loadScript = (path: string): Promise<boolean> =>
    new Promise((resolve) => {
        const script = document.createElement('script');
        script.src = asset(path);
        script.onload = () => resolve(true);
        script.onerror = () => resolve(false);
        document.head.append(script);
    });
