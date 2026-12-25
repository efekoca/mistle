import { captureCoat } from 'rig/wardrobe.js';
import { createKitten } from 'rig/model.js';

const ROUGH = 4;

const cut = (coat, grain) => {
  self.GRAIN = grain;
  const piece = { ...captureCoat(createKitten(coat)), isRough: grain > 1 };
  const images = Object.values(piece.paint).flatMap(({ image }) => image ?? []);
  const hand = [...new Set(images.map(({ data }) => data.buffer))];
  postMessage({ cut: piece, hand }, hand);
};

// Painting a coat takes about a second. A rough version of each one comes first, so a new choice
// never has to wait, and the fine ones follow, the chosen coat before the others.
export const sew = async (coats, chosen) => {
  for (const coat of coats) cut(coat, ROUGH);
  const left = new Set(coats);
  while (left.size) {
    await new Promise((resolve) => setTimeout(resolve));
    const [first] = left;
    const coat = left.has(chosen()) ? chosen() : first;
    left.delete(coat);
    cut(coat, 1);
  }
  postMessage({ hand: [] });
  self.close();
};
