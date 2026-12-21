import { out } from './runtime.mjs';
import { rename } from 'node:fs/promises';
import { resolve } from 'node:path';
import { once } from 'node:events';
import { spawn } from 'node:child_process';
import { fps } from './motion.js';

export const encoder = (name) => {
  const path = resolve(out, name + '.mp4');
  const pending = resolve(out, '.' + name + '-render.mp4');
  const child = spawn(
    'ffmpeg',
    [
      '-v',
      'error',
      '-y',
      '-f',
      'image2pipe',
      '-framerate',
      String(fps),
      '-c:v',
      'mjpeg',
      '-i',
      'pipe:0',
      '-an',
      '-vf',
      'scale=in_range=full:out_range=tv:in_color_matrix=bt601:out_color_matrix=bt709',
      '-vcodec',
      'libx264',
      '-threads',
      '4',
      '-preset',
      'fast',
      '-crf',
      '14',
      '-color_primaries',
      'bt709',
      '-color_trc',
      'bt709',
      '-colorspace',
      'bt709',
      '-pix_fmt',
      'yuv420p',
      '-movflags',
      '+faststart',
      pending,
    ],
    { stdio: ['pipe', 'ignore', 'inherit'] },
  );
  const done = once(child, 'exit');
  return {
    async send(b64) {
      if (!child.stdin.write(Buffer.from(b64, 'base64'))) await once(child.stdin, 'drain');
    },
    async finish() {
      child.stdin.end();
      if ((await done)[0]) throw new Error('Could not encode ' + name);
      await rename(pending, path);
    },
    abort() {
      child.stdin.destroy();
      child.kill();
    },
  };
};
