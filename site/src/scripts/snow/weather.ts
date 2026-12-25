export interface Weather {
    snow: number;
    wind: number;
    falling: boolean;
}

const FLAKES = [0.4, 1, 2, 3.6, 6];
const WIND_SPEEDS = [2, 11, 120, 420];

const current: Weather = { snow: 1, wind: 1, falling: true };
const listeners: (() => void)[] = [];

export const weather: Readonly<Weather> = current;

export const setWeather = (next: Partial<Weather>): void => {
    Object.assign(current, next);
    for (const listener of listeners) listener();
};

export const onWeatherChange = (listener: () => void): void => {
    listeners.push(listener);
};

export const flakeAmount = (): number => FLAKES[weather.snow];
export const windSpeed = (): number => WIND_SPEEDS[weather.wind];
export const snowfallPace = (): number => (weather.falling ? Math.sqrt(flakeAmount()) : 0);
