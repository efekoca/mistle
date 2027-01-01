import assert from "node:assert/strict";
import test from "node:test";
import { app, button, host, sent, state, tick } from "./fake-dom.mjs";

await import("../ui/app.js");
const { sizeAt, sizePlace } = await import("../ui/js/size-row.js");

const RANGES = [["tree", [60, 150]], ["cat", [80, 200]]];

function open(fields) {
  state({ cat_enabled: true, tree_size: 100, cat_size: 100, ...fields });
  tick();
  button("tab:objects").listeners.click();
  tick();
}

const slider = (id) => button(`${id}-size-slider`);
const shown = (id) => slider(id).attributes["aria-valuetext"];

function move(id, place, type = "input") {
  slider(id).listeners[type]({ target: Object.assign(slider(id), { value: String(place) }) });
}

function press(id, key) {
  const target = slider(id);
  target.listeners.keydown({ key, target, preventDefault() {} });
  tick();
}

test("100% is in the middle, and every size has its place", () => {
  for (const [id, sizes] of RANGES) {
    assert.equal(sizePlace(100, sizes), 0, id);
    assert.deepEqual(sizes.map((size) => sizePlace(size, sizes)), [-1, 1]);
    for (let size = sizes[0]; size <= sizes[1]; size += 5) {
      assert.equal(sizeAt(sizePlace(size, sizes), sizes), size);
    }
  }
  assert.equal(sizePlace(150, [80, 200]), 0.5);
});

test("a drag sends its size once, when it ends", () => {
  for (const [id] of RANGES) {
    open();
    const before = sent.length;
    move(id, 0.5);
    move(id, 0.8);
    assert.equal(sent.length, before);
    move(id, 1, "change");
    tick();
    const percent = id === "tree" ? 150 : 200;
    assert.deepEqual(sent.slice(before).map((m) => m.command), [{ type: `set_${id}_size`, percent }]);
    assert.equal(shown(id), `${percent} percent`, "before the agent answers");
    open({ [`${id}_size`]: 130 });
    assert.equal(shown(id), "130 percent", "what another window has set");
  }
});

test("each key moves by five, and no further than the ends", () => {
  for (const [id, [low, high]] of RANGES) {
    open();
    press(id, "ArrowRight");
    assert.deepEqual(sent.at(-1).command, { type: `set_${id}_size`, percent: 105 });
    press(id, "ArrowLeft");
    press(id, "ArrowDown");
    assert.equal(shown(id), "95 percent");
    press(id, "End");
    assert.equal(shown(id), `${high} percent`);
    press(id, "Home");
    const count = sent.length;
    press(id, "PageDown");
    assert.equal(shown(id), `${low} percent`);
    assert.equal(sent.length, count);
  }
});

// It changes the value itself and presses no key.
test("a screen reader reaches every size", () => {
  for (const [id, sizes] of RANGES) {
    for (const nudge of [0.02, 0.1]) {
      for (const way of [1, -1]) {
        for (let size = sizes[0]; size <= sizes[1]; size += 5) {
          open({ [`${id}_size`]: size });
          const place = Math.min(1, Math.max(-1, sizePlace(size, sizes) + way * nudge));
          move(id, place);
          move(id, place, "change");
          tick();
          const next = Math.min(sizes[1], Math.max(sizes[0], size + way * 5));
          assert.equal(shown(id), `${next} percent`, `${id} from ${size}`);
        }
      }
    }
  }
});

test("a drag that ends near its start stays there", () => {
  open();
  const before = sent.length;
  slider("cat").listeners.pointerdown();
  move("cat", 0.02);
  move("cat", 0.02, "change");
  tick();
  assert.equal(shown("cat"), "100 percent");
  assert.equal(sent.length, before);
});

test("a screen reader moves it after a click that did not", async () => {
  open();
  slider("cat").listeners.pointerdown();
  slider("cat").listeners.pointerup();
  await new Promise((done) => setTimeout(done));
  move("cat", 0.02);
  move("cat", 0.02, "change");
  tick();
  assert.equal(shown("cat"), "105 percent");
  open({ cat_size: 105 });
});

test("a late answer does not move it back, and a refusal does", () => {
  open();
  press("cat", "ArrowRight");
  press("cat", "ArrowRight");
  open({ cat_size: 105 });
  assert.equal(shown("cat"), "110 percent");
  press("cat", "ArrowRight");
  assert.deepEqual(sent.at(-1).command, { type: "set_cat_size", percent: 115 });
  press("cat", "PageDown");
  press("cat", "ArrowRight");
  press("cat", "ArrowRight");
  assert.deepEqual(sent.at(-1).command, { type: "set_cat_size", percent: 105 }, "the agent may be on its way from there");
  press("cat", "End");
  host({ type: "agent_message", message: { type: "error", message: "no" } });
  tick();
  assert.equal(shown("cat"), "105 percent");
});

test("the button beside it goes back to 100%", () => {
  open({ cat_size: 180 });
  assert.equal(shown("cat"), "180 percent");
  button("cat-size-reset").listeners.click();
  tick();
  assert.deepEqual(sent.at(-1).command, { type: "set_cat_size", percent: 100 });
  assert.equal(button("cat-size-reset").attributes.disabled, "");
});

test("no size of the cat from the agent, no row for it", () => {
  open({ cat_size: undefined });
  assert.equal(slider("cat"), undefined);
  assert.ok(slider("tree"));
  open({ cat_size: 250, tree_size: 50 });
  assert.equal(slider("cat") ?? slider("tree"), undefined);
  open({ cat_enabled: false });
  assert.equal(slider("cat").attributes.disabled, "");
  assert.ok([...app].some((node) => node.textContent === "Size"));
});
