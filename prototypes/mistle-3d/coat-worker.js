import { createKitten } from './model.js';
import { captureCoat } from './wardrobe.js';

// Do the one-off fibre grooming away from the animation thread.
self.onmessage = ({ data }) => {
  const coat = captureCoat(createKitten(data));
  const transfer = Object.values(coat.paint)
    .filter((p) => p.image)
    .map((p) => p.image.data.buffer);
  self.postMessage(coat, [...new Set(transfer)]);
};
