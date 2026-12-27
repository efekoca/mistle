import assert from "node:assert/strict";
import test from "node:test";
import { postcardTreeLayout } from "../ui/js/postcard-render.js";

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
