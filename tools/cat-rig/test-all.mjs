// Runs every suite that needs neither Chrome nor rendered frames, half as many at once as there are
// processors.
import { spawn } from 'node:child_process';
import { availableParallelism } from 'node:os';

const suites = [
  'tests/desktop-carry.mjs',
  'tests/reach.mjs --desktop --subframes',
  'tests/life.mjs',
  'tests/stretch.mjs --subframes',
  'tests/desktop-startle.mjs',
  'tests/desktop-shy.mjs --subframes',
  'tests/desktop-box.mjs',
  'tests/desktop-rouse.mjs',
  'tests/desktop-rub.mjs',
  'tests/desktop-purr.mjs',
  'tests/back.mjs',
  'test.mjs',
  'tests/shake.mjs --subframes',
  'tests/coats.mjs',
  'tests/desktop-walk.mjs --subframes',
  'tests/pounce-pose.mjs --subframes',
  'tests/desktop-snow.mjs',
  'tests/desktop-codec.mjs',
  'tests/desktop-thin.mjs',
  'tests/yawn-pose.mjs --subframes',
  'tests/desktop-contact.mjs',
  'tests/walk.mjs',
  'tests/framing.mjs',
  'tests/play.mjs',
  'tests/desktop-fall.mjs',
  'tests/desktop-flee.mjs',
  'tests/desktop-shove.mjs',
  'tests/carry-pose.mjs',
  'tests/affection.mjs',
  'tests/desktop-idle.mjs',
  'tests/desktop-turn.mjs',
];

function run(suite) {
  return new Promise((done) => {
    const started = performance.now();
    const child = spawn(process.execPath, suite.split(' '), { cwd: import.meta.dirname });
    let output = '';
    child.stdout.on('data', (data) => (output += data));
    child.stderr.on('data', (data) => (output += data));
    child.on('close', (code) => {
      const seconds = ((performance.now() - started) / 1000).toFixed(1);
      console.log(`${code === 0 ? 'ok  ' : 'FAIL'} ${suite} ${seconds}s`);
      if (code !== 0) {
        console.error(output);
        process.exitCode = 1;
      }
      done();
    });
  });
}

const queue = [...suites];
async function worker() {
  while (queue.length) await run(queue.shift());
}
await Promise.all(Array.from({ length: Math.ceil(availableParallelism() / 2) }, worker));
