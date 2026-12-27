import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { loadPostcardScene, PostcardRenderer, postcardTreeLayout } from "../ui/js/postcard-render.js";

test("a large tree keeps both outer gifts between the portrait edge and the snowman", () => {
  const spec = {
    tree: {}, treeSize: 150, balls: [24, 18, 13],
    treeGifts: { enabled: true, items: [{ style: 3, x: -12 }, { style: 3, x: 142 }] },
  };
  const { scale, center } = postcardTreeLayout(spec, true);
  assert.ok(center - 97 * scale >= 448);
  assert.ok(center + 97 * scale <= 677);
  const wide = postcardTreeLayout(spec, false);
  assert.equal(wide.scale, 1.4 * Math.sqrt(1.5));
  assert.ok(wide.center + 97 * wide.scale <= 677);
  spec.balls = [];
  assert.deepEqual(postcardTreeLayout(spec, true), { scale: wide.scale, center: 640 });
});

test("a postcard is never made without artwork that its design shows", async (t) => {
  const { Image, fetch } = globalThis;
  t.after(() => Object.assign(globalThis, { Image, fetch }));
  globalThis.Image = class {
    set src(url) { url.includes("Gifts.png") ? this.onerror() : this.onload(); }
  };
  globalThis.fetch = async () => { throw new TypeError("Failed to fetch"); };
  const spec = {
    scene: "pine-valley", tree: {}, treeGifts: { enabled: true, items: [{ style: 1, x: 16 }] },
    balls: [], mode: "natural", density: "Very light",
  };
  await assert.rejects(loadPostcardScene(spec), /^Error: The tree artwork is unavailable/);
  for (const bare of [
    { tree: { plain: true } }, { tree: null }, { treeGifts: null },
    { treeGifts: { enabled: false, items: spec.treeGifts.items } }, { treeGifts: { enabled: true, items: [] } },
  ]) {
    assert.ok((await loadPostcardScene({ ...spec, ...bare })).snow);
  }
  await assert.rejects(
    loadPostcardScene({ ...spec, tree: null, mode: "rich" }), /^Error: The crystal artwork is unavailable/);
});

test("a snow without its crystals or their preset is never shown as plain dots", async (t) => {
  const { Image, DOMParser, Path2D, fetch } = globalThis;
  t.after(() => Object.assign(globalThis, { Image, DOMParser, Path2D, fetch }));
  const { presets } = JSON.parse(readFileSync(new URL("../../../assets/art/flakes.json", import.meta.url)));
  const path = { getAttribute: () => "M0 0 L1 1 L0 1 Z" };
  const symbol = { getAttribute: () => "a", querySelector: () => path };
  const manifest = { cell: 16, flakes: [{ id: "a", smallPool: true }], presets };
  globalThis.Image = class { set src(url) { this.onload(); } };
  globalThis.DOMParser = class { parseFromString() { return { querySelectorAll: () => [symbol] }; } };
  globalThis.Path2D = class { moveTo() {} lineTo() {} closePath() {} };
  globalThis.fetch = async () => ({ ok: true, text: async () => "", json: async () => manifest });
  const load = (mode, size) =>
    loadPostcardScene({ scene: "pine-valley", mode, size, balls: [], density: "Heavy" });
  for (const mode of ["subtle", "rich"]) {
    for (const size of ["small", "medium"]) {
      const { snow } = await load(mode, size);
      assert.ok([...snow.near, ...snow.far].some((flake) => flake.crystal), `${mode} ${size}`);
    }
  }
  const lost = /^Error: The crystal artwork is unavailable/;
  const { modes, sizeScales } = presets;
  const [rich] = modes.filter((mode) => mode.id === "rich");
  for (const field of ["minDepth", "crystalShare", "crystalSizePt", "crystalAlpha"]) {
    manifest.presets = { sizeScales, modes: [{ ...rich, [field]: undefined }] };
    await assert.rejects(load("rich", "small"), lost, field);
  }
  for (const crystalSizePt of [[11], [0, 14], "11"]) {
    manifest.presets = { sizeScales, modes: [{ ...rich, crystalSizePt, rareHeroSizePt: [16, 20, 24] }] };
    await assert.rejects(load("rich", "small"), lost, String(crystalSizePt));
    manifest.presets.modes[0].rareHeroSizePt = rich.rareHeroSizePt;
    await assert.rejects(load("rich", "small"), lost, String(crystalSizePt));
  }
  manifest.presets = { sizeScales, modes: [] };
  await assert.rejects(load("rich", "small"), lost);
  manifest.presets = { sizeScales: {}, modes };
  await assert.rejects(load("rich", "medium"), lost);
});

test("both layers of snow loop for every clip length and wind", async () => {
  const { POSTCARD_CLIP_DURATIONS } = await import("../ui/js/constants.js");
  globalThis.Image = class { set src(url) { this.onload(); } };
  const flakes = [];
  const ctx = new Proxy({
    arc(x, y, r) { flakes.push([x, y, r, this.globalAlpha]); },
  }, { get: (obj, key) => obj[key] ?? (() => ctx) });
  globalThis.document = { createElement: () => ({ getContext: () => ctx }) };
  for (const wind of ["Calm", "Breeze", "Windy", "Blizzard"]) {
    const scene = await loadPostcardScene({
      scene: "pine-valley", wind, density: "Very light", balls: [], mode: "natural",
    });
    let reference;
    for (const { id: duration } of POSTCARD_CLIP_DURATIONS) {
      const renderer = new PostcardRenderer(scene, "landscape", true, duration);
      function frame(seconds) {
        flakes.length = 0;
        renderer.drawAt(ctx, seconds);
        return flakes.slice().sort((a, b) => a[2] - b[2]);
      }
      const first = frame(0);
      assert.equal(first.length, 90);
      assert.notDeepEqual(frame(duration / 2), first);
      const last = frame(duration - 1e-6);
      for (const [i, [x, y]] of first.entries()) {
        assert.ok(Math.hypot(x - last[i][0], y - last[i][1]) < 0.001);
      }
      assert.deepEqual(frame(duration), first);

      // Track each radius through a full loop, including falls across the wrap.
      const speed = first.map(() => 0);
      let previous = first;
      for (let step = 1; step <= 8; step++) {
        const next = frame(duration * step / 8);
        next.forEach(([, y], i) => {
          speed[i] += ((y - previous[i][1] + 800) % 800) / duration;
        });
        previous = next;
      }
      if (duration === 6) reference = speed;
      if (duration > 6) {
        assert.ok(speed.every((v, i) => Math.abs(v / reference[i] - 1) <= 1 / 3));
      }
    }
  }
});
