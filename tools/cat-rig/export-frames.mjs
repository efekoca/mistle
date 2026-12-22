import { open, writeFile } from 'node:fs/promises';
import { withCanvas } from './runtime.mjs';
import { clips } from './clips.js';
import { coats } from './coats.js';

const [, , id, path, coat = 'ginger'] = process.argv;
if (!Object.hasOwn(clips, id) || !Object.hasOwn(coats, coat) || !path)
  throw new Error('node export-frames.mjs rest|walk|play file.rgba [ginger|grey|black|white]');
const dest = await open(path, 'wx');
const contacts = [];
try {
  await withCanvas(async (page, load) => {
    await load(`
      import {createStage} from './scene.js';
      import {bindClips} from './clips.js';
      import {winterView,supports,desktop} from './framing.js';
      const stage=createStage(document.querySelector('canvas'),${JSON.stringify(coat)});
      const seek=bindClips(stage);
      const w=desktop.width*2,h=desktop.height*2,row=w*4;
      stage.size(w,h);
      const gl=stage.renderer.getContext();
      if(!gl.getContextAttributes().premultipliedAlpha) throw new Error('Need premultiplied alpha');
      const raw=new Uint8Array(w*h*4);
      window.record=([id,f])=>{
        seek(id,f);
        stage.display(winterView(stage.cat,id,w,h,true,2).camera);
        gl.readPixels(0,0,w,h,gl.RGBA,gl.UNSIGNED_BYTE,raw);
        // WebGL's buffer is premultiplied sRGB. Core Graphics converts
        // to Display P3 in the Metal test. Only reverse scanlines here.
        let payload='';
        for(let y=h-1;y>=0;y--) payload+=String.fromCharCode(...raw.subarray(y*row,(y+1)*row));
        return [btoa(payload),supports(stage)];
      };`);
    for (let f = 0; f < clips[id].frames; f++) {
      const [image, support] = await page.evaluate((args) => window.record(args), [id, f]);
      contacts.push(support);
      const data = Buffer.from(image, 'base64');
      if (data.length !== 576 * 160 * 4) throw Error('Truncated frame ' + f);
      await dest.writeFile(data);
    }
  });
} finally {
  await dest.close();
}
await writeFile(path + '.json', JSON.stringify(contacts), { flag: 'wx' });
console.log(id, coat, clips[id].frames, '× 576 × 160 RGBA8');
