const OCTAVES = [
    { cells: 8, weight: 1 },
    { cells: 16, weight: 0.62 },
    { cells: 32, weight: 0.42 },
    { cells: 64, weight: 0.27 },
    { cells: 128, weight: 0.15 },
];

export const TILE = 512;
export const bumpsX = new Float32Array(TILE * TILE);
export const bumpsY = new Float32Array(TILE * TILE);
export const grain = new Float32Array(TILE * TILE);

let seed = 7;
const nextRandom = (): number => {
    seed = (seed * 16807) % 2147483647;
    return seed / 2147483647;
};

const addOctave = (heights: Float32Array, cells: number, weight: number): void => {
    const grid = new Float32Array(cells * cells);
    for (let i = 0; i < grid.length; i++) grid[i] = nextRandom();

    const size = TILE / cells;
    const before = new Int32Array(TILE);
    const after = new Int32Array(TILE);
    const blend = new Float64Array(TILE);
    for (let i = 0; i < TILE; i++) {
        const cell = Math.floor(i / size);
        const t = i / size - cell;
        before[i] = cell;
        after[i] = (cell + 1) % cells;
        blend[i] = t * t * (3 - 2 * t);
    }

    for (let y = 0; y < TILE; y++) {
        const top = before[y] * cells;
        const bottom = after[y] * cells;
        const v = blend[y];
        for (let x = 0; x < TILE; x++) {
            const left = before[x];
            const right = after[x];
            const u = blend[x];
            heights[y * TILE + x] +=
                weight *
                ((grid[top + left] * (1 - u) + grid[top + right] * u) * (1 - v) +
                    (grid[bottom + left] * (1 - u) + grid[bottom + right] * u) * v);
        }
    }
};

const heights = new Float32Array(TILE * TILE);
for (const { cells, weight } of OCTAVES) addOctave(heights, cells, weight);

const LAST = TILE - 1;
for (let y = 0; y < TILE; y++) {
    const row = y * TILE;
    const above = ((y + LAST) & LAST) * TILE;
    const below = ((y + 1) & LAST) * TILE;
    for (let x = 0; x < TILE; x++) {
        bumpsX[row + x] =
            (heights[row + ((x + 1) & LAST)] - heights[row + ((x + LAST) & LAST)]) * 11;
        bumpsY[row + x] = (heights[below + x] - heights[above + x]) * 11;
        grain[row + x] = nextRandom();
    }
}

export const wobble = (x: number, phase: number): number =>
    Math.sin(x * 0.031 + phase) * 0.5 +
    Math.sin(x * 0.083 + phase * 2.3) * 0.3 +
    Math.sin(x * 0.211 + phase * 1.7) * 0.2;
