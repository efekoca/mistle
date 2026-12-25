export const asset = (path: string): string => `${ASSETS}/${path}`;

export const loadScript = (path: string): Promise<boolean> =>
    new Promise((resolve) => {
        const script = document.createElement('script');
        script.src = asset(path);
        script.onload = () => resolve(true);
        script.onerror = () => resolve(false);
        document.head.append(script);
    });
