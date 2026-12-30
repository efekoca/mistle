import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// Drive the real WebView message listener and buttons without a browser.
class FakeNode {
  children = [];
  dataset = {};
  attributes = {};
  listeners = {};
  style = { removeProperty() {}, setProperty() {} };
  classList = { toggle() {}, add() {}, remove() {} };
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
  getBoundingClientRect() { return { width: 520, height: 400 }; }
  querySelector(selector) {
    const id = selector.match(/^\[data-focus-id="(.+)"\]$/)?.[1];
    return id ? button(id, this) : null;
  }
  contains(node) { return [...this].includes(node); }
  querySelectorAll() { return []; }
  focus() { document.activeElement = this; }
  *[Symbol.iterator]() {
    yield this;
    for (const child of this.children) yield* child;
  }
}

const app = new FakeNode();
const modal = new FakeNode();
const live = new FakeNode();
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
  getElementById: (id) => ({ app, "modal-root": modal, "live-region": live })[id],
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

export { FakeNode, app, modal, sent, webview, frames, pointer, everyMinute, example, host, state, button, tick, drawPostcards, live };
