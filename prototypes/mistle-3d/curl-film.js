import { releaseCoat } from './curl-coat.js';
import { Vector4 } from 'three';
import { winterView } from './framing.js';
import { curve, mix, rad } from './shape.js';
import { createWinter, readBackground } from './winter.js';
import { curlPhase } from './curl.js';
import { curlFrames, curlPose } from './curl-pose.js';

export const curlStills = new Set([
  0,
  22,
  31,
  44,
  57,
  66,
  72,
  79,
  87,
  95,
  109,
  127,
  147,
  165,
  180,
  193,
  206,
  217,
  227,
  235,
  246,
  254,
  262,
  275,
  290,
  322,
  364,
  393,
  399,
  405,
  415,
  444,
  499,
  535,
  576,
  595,
  610,
  620,
  631,
  640,
  649,
  662,
  675,
  688,
  702,
  714,
  728,
  743,
  761,
  776,
  791,
  810,
  822,
  curlFrames - 1,
]);

export function curlContact(stage) {
  const { head, tail, legs } = stage.cat.joint;
  const cheek = stage.contactShadow(head, 2.14, 1.84, 0.54, 0.6);
  const end = stage.contactShadow(tail.at(-2), 0.62, 0.57, 0.38, 0.155);
  // The white tip curls in front of a white paw. Shade the fur facing
  // the rounded end, so the contact also reads from the reverse angle.
  const tip = new Vector4();
  const fore = new Vector4();
  // The hind toes support the whole turn. Let the forepaw and the
  // sweeping tail shade them progressively as each passes in front.
  const feet = stage.cat.root.getObjectByName('RearBootR').material;
  const feetCompile = feet.onBeforeCompile;
  const feetKey = feet.customProgramCacheKey();
  feet.customProgramCacheKey = () => feetKey + '-tucked';
  feet.onBeforeCompile = (shader, renderer) => {
    feetCompile.call(feet, shader, renderer);
    shader.uniforms.fore = { value: fore };
    shader.uniforms.plumeArc = { value: [11, 14, 17, 19].map((i) => tail[i].p) };
    shader.fragmentShader =
      'uniform vec4 fore; uniform vec3 plumeArc[4];\n' +
      shader.fragmentShader.replace(
        '#include <opaque_fragment>',
        `
        if (fore.w > 0.) {
          float gap = 1.;
          for (int i = 0; i < 3; ++i) {
            vec3 d = plumeArc[i+1] - plumeArc[i];
            vec3 r = pointWorld - plumeArc[i];
            gap = min(gap, length(r - d * clamp(dot(r,d) / dot(d,d), 0., 1.)));
          }
          float cover = 1. - smoothstep(.27, .73, gap);
          float close = 1. - smoothstep(.24, .68, distance(fore.xyz, pointWorld));
          float shade = fore.w * (.12 + .44 * cover + .23 * close);
          outgoingLight *= 1. - shade * vec3(1., .95, .85);
        }
        #include <opaque_fragment>
      `,
      );
  };
  const socks = stage.cat.root.getObjectByName('SleeveR').material;
  const compile = socks.onBeforeCompile;
  const key = socks.customProgramCacheKey();
  socks.customProgramCacheKey = () => key + '-curl';
  socks.onBeforeCompile = (shader, renderer) => {
    compile.call(socks, shader, renderer);
    shader.uniforms.plumeEnd = { value: tip };
    shader.fragmentShader =
      'uniform vec4 plumeEnd;\n' +
      shader.fragmentShader.replace(
        '#include <opaque_fragment>',
        `
        if (plumeEnd.w > 0.) {
          vec3 toTail = plumeEnd.xyz - pointWorld;
          float dist = length(toTail);
          float facing = max(0., dot(worldN, toTail) / max(dist, .001));
          float soft = 1. - smoothstep(.12, .42, dist);
          outgoingLight *= 1. - plumeEnd.w * soft * (.24 + .48 * facing) * vec3(1., .93, .8);
        }
        #include <opaque_fragment>
      `,
      );
  };
  function update(f) {
    if (f === undefined) {
      releaseCoat(stage.cat);
      f = 0;
    }
    const p = tail.at(-2).p;
    const paw = legs[0].paw.p;
    fore.set(paw.x, paw.y, paw.z, curve(28, 103, f) * curve(807, 710, f));
    tip.set(p.x, p.y, p.z, curve(181, 253, f) * curve(702, 600, f));
    cheek(curve(177, 266, f) * curve(710, 616, f));
    end(curve(90, 144, f) * curve(755, 697, f));
  }
  update();
  return update;
}

// Keep the floor and the user's viewing angle fixed in the turntable.
// A shallow three-quarter view shows the top of the paws under the chin.
export function curlView(cat, id, w, h, wide, ratio, az = -63) {
  const layout = winterView(cat, id, w, h, wide, ratio, az - 32);
  const c = layout.camera;
  c.followLight = true;
  if (!wide) {
    c.el = 12;
    c.focus = ((layout.center / h - 0.507) * c.height) / Math.cos(c.el * rad);
    c.z = 0.022;
    c.x = -0.24;
  }
  return layout;
}

export function drawCurl(winter, contact, state, framing = curlView) {
  const f = state.frame;
  return winter.draw({
    ...state,
    id: 'rest',
    duration: curlFrames,
    framing,
    act(cat, ball) {
      ball.visible = false;
      curlPose(cat, f);
      contact(f);
      return curlPhase(f);
    },
  });
}

// Follow the turn in one shot. The camera comes to rest before the ear
// twitch, then moves back as Mistle opens her eyes and uncurls.
export function curlShot(f) {
  const low = curve(18, 140, f) * curve(807, 681, f);
  const arc = curve(135, 322, f) * curve(725, 573, f);
  return (cat, id, w, h) => {
    const layout = winterView(cat, id, w, h);
    const c = layout.camera;
    c.followLight = true;
    c.az = -53 - 16 * low - 42 * arc;
    c.el = 8.5 + 4.2 * low + 7.6 * arc;
    c.height = 3.33 - 0.31 * low - 0.08 * arc;
    c.focus = mix(1.114, 0.932, low) - 0.168 * arc;
    c.x = -0.085 - 0.112 * low - 0.107 * arc;
    c.z = -0.066 + 0.193 * low - 0.065 * arc;
    return layout;
  };
}

export async function prepare(urls) {
  const canvas = document.querySelector('canvas');
  canvas.width = 1920;
  canvas.height = 1080;
  const winter = createWinter(canvas, { night: await readBackground(urls.night) });
  const contact = curlContact(winter.stage);
  return (frame, still) => {
    if (still === null) return null;
    drawCurl(winter, contact, { frame }, curlShot(frame));
    return canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
