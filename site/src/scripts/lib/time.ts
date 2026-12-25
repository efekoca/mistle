import { clamp } from './math';

// A frame may carry a time from just before the event that asked for it.
export const secondsSince = (then: number, now: number, longest: number): number =>
    clamp((now - then) / 1000, 0, longest);
