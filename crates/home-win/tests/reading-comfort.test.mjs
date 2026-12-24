import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

class FakeNode {
  attributes = {};
  children = [];
  classList = { add() {}, remove() {}, toggle() {} };
  dataset = {};
  listeners = {};
  style = {};

  constructor(tag, text = "") {
    this.tag = tag;
    this.text = text;
  }

  get textContent() {
    return this.text + this.children.map((child) => child.textContent).join("");
  }

  set textContent(text) {
    this.children = [];
    this.text = text;
  }

  appendChild(child) {
    this.children.push(child);
  }

  setAttribute(name, value) {
    this.attributes[name] = value;
  }

  addEventListener(type, listener) {
    this.listeners[type] = listener;
  }

  *[Symbol.iterator]() {
    yield this;
    for (const child of this.children) yield* child;
  }
}

globalThis.Node = globalThis.Element = FakeNode;
globalThis.document = {
  createElement: (tag) => new FakeNode(tag),
  createElementNS: (_, tag) => new FakeNode(tag),
  createTextNode: (text) => new FakeNode("#text", text),
};

const { renderSnowTab } = await import("../ui/js/views/snow-tab.js");

const example = JSON.parse(
  readFileSync(new URL("../../effects-core/protocol.jsonl", import.meta.url), "utf8")
    .split("\n")
    .find((line) => line.startsWith('{"type":"state"'))
);

function openSnowTab(percent) {
  const sent = [];
  const uiState = {};
  let state = { ...example, window_snow: percent };
  let nodes = [];
  const render = () => {
    const cards = renderSnowTab({
      state,
      uiState,
      send: (command) => sent.push(command),
      getLatestState: () => state,
      requestRender: render,
    });
    nodes = cards.flatMap((card) => [...card]);
  };
  const slider = () => nodes.find((node) => node.dataset.focusId === "snow-window-snow");
  render();
  return {
    sent,
    slider,
    shows: (text) => nodes.some((node) => node.textContent === text),
    move(value) {
      slider().listeners.input({ target: Object.assign(slider(), { value: String(value) }) });
    },
    answer(value) {
      state = { ...state, window_snow: value };
      render();
    },
  };
}

test("Reading Comfort sends each step once while it moves", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const tab = openSnowTab(30);
  const before = tab.slider();
  for (const value of [30, 35, 35, 40]) tab.move(value);
  assert.deepEqual(tab.sent, [
    { type: "set_window_snow", percent: 35 },
    { type: "set_window_snow", percent: 40 },
  ]);
  assert.equal(tab.slider(), before);
  assert.equal(before.attributes["aria-valuetext"], "40 percent");
  assert.ok(tab.shows("40%"));
});

test("late answers do not move the knob", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const tab = openSnowTab(30);
  for (const value of [35, 40, 35]) tab.move(value);
  for (const value of [30, 35, 40]) {
    tab.answer(value);
    t.mock.timers.tick(400);
    assert.equal(tab.slider().attributes.value, "35");
    assert.ok(tab.shows("35%"));
  }
  tab.answer(35);
  t.mock.timers.tick(1000);
  assert.ok(tab.shows("35%"));

  tab.answer(65);
  assert.equal(tab.slider().attributes.value, "65");
  assert.equal(tab.sent.length, 3);
});

test("the note follows the slider from none to all", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const notes = [
    [0, "Snow disappears in front of your windows and stays full on the desktop."],
    [30, "Snow fades in front of your windows and stays full on the desktop."],
    [100, "Snow is as bright in front of your windows as on the desktop."],
  ];
  const moved = openSnowTab(65);
  for (const [percent, note] of notes) {
    assert.ok(openSnowTab(percent).shows(note), `opened at ${percent}`);
    moved.move(percent);
    assert.ok(moved.shows(note), `moved to ${percent}`);
  }
});

test("Reading Comfort is hidden without a percentage from the agent", () => {
  for (const value of [undefined, null, "soft"]) {
    const tab = openSnowTab(value);
    assert.equal(tab.slider(), undefined);
    assert.ok(!tab.shows("Reading Comfort"));
    assert.ok(tab.shows("Keep Windows Clean"));
  }
});
