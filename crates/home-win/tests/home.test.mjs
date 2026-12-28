import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

// Drive the real WebView message listener and buttons without a browser.
class FakeNode {
  children = [];
  dataset = {};
  attributes = {};
  listeners = {};
  style = { removeProperty() {} };
  classList = { toggle() {} };
  get textContent() { return this.text ?? this.children.map((c) => c.textContent).join(""); }
  set textContent(text) { this.text = text; }
  get firstChild() { return this.children[0]; }
  appendChild(child) { this.children.push(child); }
  removeChild(child) { this.children.splice(this.children.indexOf(child), 1); }
  setAttribute(key, value) {
    this.attributes[key] = value;
    if (key === "value") this.value = value;
  }
  removeAttribute(key) { delete this.attributes[key]; }
  addEventListener(type, listener) { this.listeners[type] = listener; }
  getContext() { return null; }
  querySelector() {}
  querySelectorAll() { return []; }
  focus() {}
  *[Symbol.iterator]() {
    yield this;
    for (const child of this.children) yield* child;
  }
}

const app = new FakeNode();
const modal = new FakeNode();
const sent = [];
const frames = new Set();
const webview = new FakeNode();
webview.postMessage = (msg) => sent.push(msg);
globalThis.Node = globalThis.Element = FakeNode;
const pointer = {};
globalThis.window = {
  chrome: { webview },
  addEventListener: (type, listener) => (pointer[type] ??= []).push(listener),
};
globalThis.document = {
  documentElement: new FakeNode(),
  createElement: () => new FakeNode(),
  createElementNS: () => new FakeNode(),
  createTextNode: (text) => Object.assign(new FakeNode(), { textContent: text }),
  getElementById: (id) => ({ app, "modal-root": modal })[id],
  addEventListener() {},
  removeEventListener() {},
};
globalThis.CSS = { escape: String };
globalThis.fetch = async () => ({ ok: false });
globalThis.requestAnimationFrame = (fn) => {
  frames.add(fn);
  return fn;
};
globalThis.cancelAnimationFrame = (fn) => frames.delete(fn);
const everyMinute = [];
globalThis.setInterval = (fn, ms) => {
  assert.equal(ms, 60_000);
  everyMinute.push(fn);
};
await import("../ui/app.js");

const example = JSON.parse(
  readFileSync(new URL("../../effects-core/protocol.jsonl", import.meta.url), "utf8")
    .split("\n").find((line) => line.startsWith('{"type":"state"'))
);
const host = (data) => webview.listeners.message({ data });
const state = (fields) => host({ type: "agent_message", message: { ...example, ...fields } });
const button = (id, root = app) => [...root].find((el) => el.dataset.focusId === id);
function tick(ms = 100) {
  for (const fn of [...frames]) {
    if (frames.delete(fn)) fn(ms);
  }
}

test("a second wallpaper restore gets its own identical acknowledgement", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const restored = { wallpaper_restore_keys: [], applied: { type: "set_wallpaper", on: false } };
  state({ ...restored, applied: null });
  tick();
  state({ ...restored, applied: null });
  assert.equal(frames.size, 0);
  button("tab:general").listeners.click();
  tick();
  for (let attempt = 0; attempt < 2; attempt++) {
    button("general-prepare-uninstall").listeners.click();
    const body = [...modal].find((el) => el.className === "modal-scroll");
    assert.equal(body.attributes.tabIndex, "0");
    button("removal-primary", modal).listeners.click();
    assert.deepEqual(sent.at(-1).command, restored.applied);
    state(restored);
    const next = button("removal-primary", modal);
    assert.equal(next.textContent, "Pause Effects", "restore " + (attempt + 1));
    button("removal-close", modal).listeners.click();
    tick();
  }
});

test("an answer that comes after eight seconds still completes its step", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const restored = { wallpaper_restore_keys: [], applied: { type: "set_wallpaper", on: false } };
  state({ ...restored, applied: null });
  tick();
  button("general-prepare-uninstall").listeners.click();
  const primary = () => button("removal-primary", modal);
  primary().listeners.click();
  t.mock.timers.tick(8000);
  assert.equal(primary().textContent, "Retry");
  state({ ...restored, applied: null });
  assert.equal(primary().textContent, "Retry");
  state(restored);
  assert.equal(primary().textContent, "Pause Effects");
  button("removal-close", modal).listeners.click();
  tick();
});

test("a button that is held down while its step completes does not act on the next one", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const restored = { wallpaper_restore_keys: [], applied: { type: "set_wallpaper", on: false } };
  const mouse = (type) => {
    for (const listener of pointer[type]) listener({ pointerType: "mouse", button: 0, pointerId: 1 });
  };
  for (const id of ["removal-primary", "removal-continue"]) {
    state({ ...restored, applied: null });
    tick();
    button("general-prepare-uninstall").listeners.click();
    button("removal-primary", modal).listeners.click();
    t.mock.timers.tick(8000);
    const count = sent.length;
    const held = button(id, modal);
    mouse("pointerdown");
    state(restored);
    assert.equal(button(id, modal), held);
    mouse("pointerup");
    held.listeners.click();
    t.mock.timers.tick(1);
    assert.equal(sent.length, count, id);
    assert.equal(button("removal-primary", modal).textContent, "Pause Effects", id);
    button("removal-close", modal).listeners.click();
    tick();
  }
});

test("holding a dialog key cannot confirm a second step", async () => {
  const { openDialog } = await import("../ui/js/dom.js");
  const keys = [];
  const dialog = openDialog({
    ariaLabel: "Editor", renderContent() {},
    onKeyDownExtra(e) { keys.push(e.key); return true; },
  });
  const blocked = [];
  for (const key of ["Escape", "Enter", "ArrowRight"]) {
    for (const repeat of [false, true]) {
      dialog.onKeyDown({ key, repeat, preventDefault() { blocked.push(key); } });
    }
  }
  dialog.close();
  assert.deepEqual(keys, ["Escape", "Enter", "ArrowRight", "ArrowRight"]);
  assert.deepEqual(blocked, ["Escape", "Enter"]);
});

test("changing postcard aspect while a clip frame is queued keeps the preview moving", async () => {
  const { PostcardController } = await import("../ui/js/views/objects-tab.js");
  const drawn = [];
  const renderer = { renderTo: () => drawn.push(postcard.aspect) };
  const postcard = new PostcardController(() => requestAnimationFrame(() => {
    postcard.previewRenderer = renderer;
    postcard.drawStaticOrAnimate(true);
  }));
  postcard.format = "clip";
  postcard.previewRenderer = renderer;
  postcard.startAnimation();
  postcard.setAspect("portrait");
  tick();
  tick(200);
  tick(300);
  postcard.stopAnimation();
  assert.deepEqual(drawn, ["portrait", "portrait"]);
  assert.equal(frames.size, 0);
});

test("removing the memory in another client ends only its weather preview", async () => {
  const { renderObjectsTab, PostcardController } = await import("../ui/js/views/objects-tab.js");
  const kept = { density: "Light", wind: "Calm", style: "plain", kept: true, balls: 2, light: "day" };
  for (const memory of [null, kept]) {
    for (const recipe_trial of [null, { code: "MIST" }]) {
      const commands = [];
      const uiState = { memoryTrying: true, lastMemoryKey: "old", lastMemoryPreviewing: true };
      const props = {
        state: { previewing: true, recipe_trial, memory },
        uiState, visible: false,
        postcard: new PostcardController(() => {}),
        send: (command) => commands.push(command),
      };
      renderObjectsTab(props);
      renderObjectsTab(props);
      assert.deepEqual(commands, recipe_trial ? [] : [{ type: "end_preview" }]);
    }
  }
});

test("choosing the selected preset can restart snowfall or take manual control", async () => {
  const { renderSnowTab } = await import("../ui/js/views/snow-tab.js");
  const commands = [];
  const choose = (id, fields) => {
    const roots = renderSnowTab({
      state: { ...example, automatic_weather: false, density: "Light", wind: "Breeze", ...fields },
      uiState: {}, send: (command) => commands.push(command),
    });
    roots.map((root) => button(id, root)).find(Boolean).listeners.click();
  };
  choose("snow-density:Light", { snowfall: false });
  choose("snow-wind:Breeze", { wind_resting: true });
  choose("snow-wind:Breeze", { wind_resting: false, wind_held: true });
  choose("snow-wind:Breeze", { wind_resting: false, wind_held: false, previewing: true });
  choose("snow-wind:Breeze", { wind_resting: false, wind_held: false });
  choose("snow-wind-mode", { wind_resting: true, wind_held: false, previewing: true });
  choose("snow-density:Light", { snowfall: true, previewing: true });
  choose("snow-density:Light", { snowfall: true, previewing: false });
  assert.deepEqual(commands, [
    { type: "set_density", name: "Light" },
    { type: "set_wind", name: "Breeze" },
    { type: "set_wind", name: "Breeze" },
    { type: "set_wind", name: "Breeze" },
    { type: "hold_wind" },
    { type: "set_density", name: "Light" },
  ]);
});

test("composition keys belong to the input method in custom breaks and recipes", async () => {
  const { renderSnowTab } = await import("../ui/js/views/snow-tab.js");
  const { renderObjectsTab, PostcardController } = await import("../ui/js/views/objects-tab.js");
  const commands = [];
  const code = "1234567890123456";
  const props = {
    state: { ...example, recipe: code, recipe_trial: null, break_max_minutes: 60, break_until_ms: null },
    uiState: { customBreakOpen: true, customBreakInput: "15", recipeInput: code },
    visible: false, postcard: new PostcardController(() => {}),
    requestRender() {}, send: (command) => commands.push(command),
  };
  for (const [render, id] of [[renderSnowTab, "break-custom-input"], [renderObjectsTab, "recipe-input"]]) {
    const input = render(props).map((root) => button(id, root)).find(Boolean);
    for (const key of ["Escape", "Enter"]) {
      input.listeners.keydown({ key, isComposing: true, preventDefault: assert.fail });
    }
    if (render === renderSnowTab) assert.equal(props.uiState.customBreakOpen, true);
    input.listeners.keydown({ key: "Enter", isComposing: false, preventDefault() {} });
  }
  assert.deepEqual(commands, [{ type: "start_break", minutes: 15 }, { type: "preview_recipe", code }]);
});

test("one oversized grapheme stays in the cat name field", async () => {
  const { renderObjectsTab, PostcardController } = await import("../ui/js/views/objects-tab.js");
  const commands = [];
  const uiState = {};
  const nodes = renderObjectsTab({
    state: { cat_enabled: true, cat_name: "Kiri", cat_default_name: "Kiri", cat_name_limit: 24, cat_coat: "ginger" },
    uiState, visible: false,
    postcard: new PostcardController(() => {}),
    send: (command) => commands.push(command),
  });
  const input = nodes.map((node) => button("cat-name", node)).find(Boolean);
  input.value = "a" + "\u0301".repeat(2048);
  input.listeners.input();
  input.listeners.keydown({ key: "Enter", preventDefault() {} });
  assert.equal(commands.length, 0);
  assert.equal(uiState.catNameDraft.text, input.value);
});

test("a submitted cat name stays in its field until the agent answers", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const milo = {
    cat_enabled: true, cat_name: "Milo", cat_default_name: "Kiri", cat_name_limit: 24, cat_coat: "ginger",
  };
  const field = () => button("cat-name");
  const type = (text) => {
    field().value = text;
    field().listeners.input();
  };
  const enter = () => field().listeners.keydown({ key: "Enter", preventDefault() {} });
  const update = (fields) => {
    state({ ...milo, ...fields });
    tick();
    return field().value;
  };
  state(milo);
  tick();
  button("tab:objects").listeners.click();
  tick();

  type("Luna");
  enter();
  assert.deepEqual(sent.at(-1).command, { type: "set_cat_name", name: "Luna" });
  // A pause from the tray was already on its way.
  assert.equal(update({ paused: true }), "Luna");
  // So was the first name when the old one was wanted back.
  type("Milo");
  enter();
  assert.deepEqual(sent.at(-1).command, { type: "set_cat_name", name: "Milo" });
  const count = sent.length;
  enter();
  assert.equal(sent.length, count);
  // An edit made meanwhile survives the answer to the earlier name.
  type("Luna B");
  assert.equal(update({ cat_name: "Luna" }), "Luna B");
  enter();
  assert.equal(update({ cat_name: "Luna B" }), "Luna B");
  assert.equal(update({ cat_name: "Kiri" }), "");

  const fail = (message) => {
    host({ type: "agent_message", message: { type: "error", message } });
    tick();
  };
  type("Boris");
  enter();
  fail("Couldn’t save your settings.");
  assert.equal(field().value, "");

  // The error of another command says nothing about the name.
  type("Luna");
  enter();
  fail("Couldn’t save desktop positions.");
  type("Kiri");
  enter();
  assert.deepEqual(sent.at(-1).command, { type: "set_cat_name", name: "Kiri" });
  assert.equal(update({ cat_name: "Luna" }), "");
  assert.equal(update({ cat_name: "Kiri" }), "");
});

/** Records the round flakes of every canvas, whose pictures load at once unless `slow` names them. */
function drawPostcards(t, slow = () => false) {
  const { Image, Path2D } = globalThis;
  const { getContext } = FakeNode.prototype;
  const flakes = [];
  const ctx = new Proxy({ arc: (...circle) => flakes.push(circle) }, {
    get: (own, key) => own[key] ?? (() => ctx),
  });
  globalThis.Image = class { set src(url) { if (!slow(url)) this.onload(); } };
  globalThis.Path2D = function () { return ctx; };
  FakeNode.prototype.getContext = () => ctx;
  FakeNode.prototype.toDataURL = () => "data:image/png;base64,AA==";
  t.after(() => {
    Object.assign(globalThis, { Image, Path2D });
    FakeNode.prototype.getContext = getContext;
    delete FakeNode.prototype.toDataURL;
  });
  return flakes;
}

test("the light of a postcard follows the clock and a click at sunset is not lost", async (t) => {
  drawPostcards(t, (url) => url.includes("night"));
  t.mock.timers.enable({ apis: ["Date"], now: new Date(2026, 11, 27, 17, 29) });
  const loaded = () => new Promise((resolve) => setTimeout(resolve, 5));
  host({ type: "window_visibility", visible: true });
  host({ type: "wallpaper_time", time: "auto" });
  state({ wallpaper_scene: "pine-valley", flake_mode: "natural", snowman: null, tree: null });
  tick();
  button("tab:objects").listeners.click();
  tick();
  await loaded();
  tick();
  const save = () => button("postcard-save-img");
  assert.equal(save().attributes.disabled, undefined);

  everyMinute.forEach((fn) => fn());
  assert.equal(frames.size, 0, "nothing is drawn while the light stays");
  t.mock.timers.setTime(new Date(2026, 11, 27, 17, 30).getTime());
  everyMinute.forEach((fn) => fn());
  assert.equal(frames.size, 1);
  const before = sent.length;
  save().listeners.click();
  tick();
  await loaded();
  assert.ok(sent.slice(before).some((msg) => msg.type === "save_png"), JSON.stringify(sent.slice(before)));
});

test("the picture preview has the snow of the saved picture after a short clip", async (t) => {
  const flakes = drawPostcards(t);
  const { PostcardController } = await import("../ui/js/views/objects-tab.js");
  const { loadPostcardScene, renderPostcardPngBase64 } = await import("../ui/js/postcard-render.js");
  const postcard = new PostcardController(() => {});
  postcard.loadedScene = await loadPostcardScene({
    scene: "pine-valley", wind: "Blizzard", density: "Very light", balls: [], mode: "natural",
  });
  postcard.setFormat("clip");
  postcard.setDuration(4);
  postcard.setFormat("picture");
  postcard.ensurePreviewRenderer();
  flakes.length = 0;
  postcard.drawStaticOrAnimate(false);
  const preview = flakes.splice(0).map(([x]) => x);
  assert.equal(preview.length, 90);
  renderPostcardPngBase64(postcard.loadedScene, postcard.aspect);
  assert.deepEqual(flakes.slice(-90).map(([x]) => x), preview);
});

test("every time of day says that a slideshow comes back as a still picture", () => {
  const note = "Turning it off brings a slideshow or Windows Spotlight back as a still picture.";
  state({ wallpaper: false, wallpaper_available: true, wallpaper_blocker: null });
  tick();
  button("tab:wallpaper").listeners.click();
  for (const time of ["day", "night", "auto"]) {
    host({ type: "wallpaper_time", time });
    tick();
    assert(app.textContent.includes(note), time);
  }
});

test("the purr setting carries the name of the cat", () => {
  const cat = { cat_enabled: true, cat_coat: "ginger", cat_purr: false };
  state({ ...cat, cat_name: "Kiri" });
  button("tab:objects").listeners.click();
  for (const [name, title] of [["Kiri", "Kiri’s Purr"], ["Boris", "Boris’s Purr"], [null, "The Cat’s Purr"]]) {
    state({ ...cat, cat_name: name });
    tick();
    assert.equal(button("cat-purr").attributes["aria-label"], title);
    assert.ok(app.textContent.includes(title));
  }
});

test("pasting a recipe with many separators still sends a single short command", async () => {
  const { renderObjectsTab, PostcardController } = await import("../ui/js/views/objects-tab.js");
  const recipe = "MIST7MZV0VZN0JNDS5CS";
  const recipeInput = "MIST" + " -".repeat(40000) + recipe.slice(4);
  const commands = [];
  const nodes = renderObjectsTab({
    state: { recipe },
    uiState: { recipeInput },
    postcard: new PostcardController(() => {}),
    send: (command) => commands.push(command),
    visible: false,
  });
  button("recipe-try-btn", nodes.at(-1)).listeners.click();
  assert.equal(commands.length, 1);
  assert.ok(JSON.stringify(commands[0]).length < 65536);
  assert.deepEqual(commands[0], { type: "preview_recipe", code: recipe });
});

test("the tour drops a snowball on the display it names and respects older agents", async () => {
  const { renderTourBanner } = await import("../ui/js/views/tour.js");
  const make = (screens, target) => {
    const commands = [];
    const banner = renderTourBanner({
      page: 2,
      state: { ...example, screens },
      onSendCommand: (command) => commands.push(command),
    });
    const drop = button("tour-try-snowball", banner);
    assert.equal(drop.attributes.title, "Drops a snowball on " + target + ".");
    assert.equal(drop.attributes.disabled, undefined);
    drop.listeners.click();
    return commands;
  };
  const snowballs = { loose: 0, snowmen: 0 };
  const screens = [
    { key: "off", name: "TV", on: false, snowballs },
    { key: "left", name: "Desk", on: true, snowballs },
    { key: "right", name: "Laptop", on: true, snowballs },
  ];
  assert.deepEqual(make(screens, "Desk"), [{ type: "make_snowball", screen: "left" }]);
  assert.deepEqual(make([], "the display under the pointer"), [{ type: "make_snowball" }]);
});

test("minimizing Home ends the tour flurry once and restoring does not restart it", () => {
  host({ type: "host_info", start_tour: true });
  state({ paused: false, previewing: false, recipe_trial: null, applied: null });
  tick();
  const before = sent.length;
  button("tour-try-flurry").listeners.click();
  tick();
  assert.equal(button("tour-try-flurry").attributes["aria-pressed"], "true");
  for (const visible of [false, false, true]) host({ type: "window_visibility", visible });
  tick();
  assert.deepEqual(sent.slice(before).map((msg) => msg.command.type), ["preview", "end_preview"]);
  assert.equal(button("tour-try-flurry").attributes["aria-pressed"], "false");
});

test("a reset tree is confirmed only once the agent has saved it", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const shown = { objects_error: null, applied: null };
  state(shown);
  button("tab:objects").listeners.click();
  tick();
  button("tree-reset-pos").listeners.click();
  tick();
  assert.ok(!app.textContent.includes("Position reset."));
  host({ type: "agent_message", message: { type: "error", message: "Couldn’t save desktop positions." } });
  tick();
  assert.ok(!app.textContent.includes("Position reset."));
  state({ ...shown, applied: { type: "reset_tree_positions" } });
  tick();
  assert.ok(app.textContent.includes("Position reset."));
  t.mock.timers.tick(2500);
  tick();
  assert.ok(!app.textContent.includes("Position reset."));

  for (const click of [1, 2]) button("tree-reset-pos").listeners.click(click);
  state({ ...shown, applied: { type: "reset_tree_positions" } });
  host({ type: "agent_message", message: { type: "error", message: "Couldn’t save desktop positions." } });
  tick();
  assert.ok(app.textContent.includes("Couldn’t save desktop positions."));
  assert.ok(!app.textContent.includes("Position reset."));
});

test("the control in use stays in place when a line above it comes and goes", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const page = () => [...app].find((el) => el.className === "scroll-body");
  const hasLine = () => app.textContent.includes("Position reset.");
  const [above, below] = ["tree-reset-pos", "obj-layer:moving"];
  let pointer = below;
  let keyboard = null;
  t.mock.method(FakeNode.prototype, "querySelector", function (selector) {
    if (selector === ".scroll-body") return page();
    const used = { "[data-focus-id]:hover": pointer, ":focus-visible": keyboard }[selector];
    const id = used ?? selector.match(/^\[data-focus-id="(.+)"\]$/)?.[1];
    return id ? button(id, this) : null;
  });
  FakeNode.prototype.getBoundingClientRect = function () {
    const line = hasLine() && this.dataset.focusId === below ? 23 : 0;
    return { top: 900 + line - page().scrollTop };
  };
  t.after(() => { delete FakeNode.prototype.getBoundingClientRect; });

  state({ objects_error: null, applied: null });
  button("tab:objects").listeners.click();
  tick();
  const comesAndGoes = (scrolled, meanwhile) => {
    page().scrollTop = scrolled;
    state({ objects_error: null, applied: { type: "reset_tree_positions" } });
    tick();
    assert.deepEqual([hasLine(), page().scrollTop], [true, meanwhile]);
    t.mock.timers.tick(2500);
    tick();
    assert.deepEqual([hasLine(), page().scrollTop], [false, scrolled]);
  };
  comesAndGoes(600, 623);
  comesAndGoes(0, 0);
  // The keyboard goes before the pointer, wherever that rests.
  keyboard = above;
  comesAndGoes(600, 600);
  [pointer, keyboard] = [above, below];
  comesAndGoes(600, 623);
});

test("gifts changed in the tour count only once the agent has saved them", () => {
  host({ type: "host_info", start_tour: true });
  state({ recipe_trial: null, applied: null });
  button("tab:objects").listeners.click();
  tick();
  const gifts = () => app.textContent.match(/\d+ gifts/)[0];
  const before = gifts();
  button("tour-dot:1").listeners.click();
  tick();
  button("tour-try-open-tree").listeners.click();
  button("tree-gifts-minus", modal).listeners.click();
  button("tree-save", modal).listeners.click();
  tick();
  const { type, gifts: saved } = sent.at(-1);
  assert.equal(type, "set_tree_gifts");
  assert.equal(gifts(), before);
  host({ type: "tree_gifts", gifts: saved });
  tick();
  assert.notEqual(gifts(), before);
});

test("Open Postcard moves focus to the preview below the tour", (t) => {
  let focused;
  t.mock.method(app, "querySelector", (selector) => {
    const id = selector.match(/^\[data-focus-id="(.+)"\]$/)?.[1];
    return id && button(id);
  });
  t.mock.method(FakeNode.prototype, "focus", function () { focused = this; });
  host({ type: "host_info", start_tour: true });
  state({ recipe_trial: null, applied: null });
  tick();
  button("tour-dot:3").listeners.click();
  tick();
  button("tour-try-postcard").listeners.click();
  tick();
  assert.equal(focused.className, "postcard-stage");
  assert.equal(focused.attributes.tabIndex, "-1");
});

test("a shared frame buffer delivered after export ends is released", async (t) => {
  const { allocExportJobId, beginMp4Export } = await import("../ui/js/bridge.js");
  const released = [];
  webview.releaseBuffer = (buffer) => released.push(buffer);
  t.after(() => { delete webview.releaseBuffer; });
  const deliver = (jobId, buffer) => webview.listeners.sharedbufferreceived({
    additionalData: { type: "mp4_ring", job_id: jobId, slots: 2, frame_bytes: 4 },
    getBuffer: () => buffer,
  });
  const active = new ArrayBuffer(8);
  const late = new ArrayBuffer(8);
  const first = allocExportJobId();
  beginMp4Export({ jobId: first, onSharedRing: ({ buffer }) => assert.equal(buffer, active) });
  deliver(first, active);
  assert.equal(released.length, 0);
  host({ type: "export_done", job_id: first, ok: true });
  const second = allocExportJobId();
  beginMp4Export({ jobId: second });
  host({ type: "export_done", job_id: second, ok: false });
  deliver(second, late);
  assert.equal(released.length, 2);
  assert.equal(released[0], active);
  assert.equal(released[1], late);
});
