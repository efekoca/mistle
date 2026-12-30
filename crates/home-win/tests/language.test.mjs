import assert from "node:assert/strict";
import test from "node:test";
import { app, button, drawPostcards, example, host, live, modal, sent, state, tick } from "./fake-dom.mjs";

const names = new Set([
  "Hesper", "Kiri", "Mistle", "English", "Türkçe", example.recipe,
  ...example.screens.map((screen) => screen.name),
]);
globalThis.mistleWords = {
  language: "tr",
  turkish: new Proxy({}, {
    get(_, key) {
      assert.ok(!names.has(key) && !key.includes("⟦"), `Unexpected lookup: ${key}`);
      return `⟦${key}⟧`;
    },
  }),
};
await import("../ui/app.js");
const { getActiveDialog } = await import("../ui/js/dom.js");

const screens = example.screens.map((s) => ({ ...s, on: true, paused_reason: null }));
const base = {
  language: "tr", screens, objects_error: null, applied: null, flake_mode: "natural",
  crash_report_ms: 1797345000000, cat_enabled: true,
};
const render = (changes) => {
  state({ ...base, ...changes });
  tick();
};
const click = (id) => {
  const control = button(id, modal) ?? button(id);
  assert.ok(control, id);
  control.listeners.click({ detail: 0, stopPropagation() {} });
  tick();
};

function checkText(text) {
  if (!text || names.has(text)) return;
  let depth = 0;
  for (const [i, c] of Array.from(text).entries()) {
    if (c === "⟦") depth++;
    if (c === "⟧") depth--;
    if (depth === 0 && /\p{L}/u.test(c)) {
      assert.fail(`Untranslated near: ${text.slice(Math.max(0, i - 50), i + 80)}`);
    }
  }
  assert.equal(depth, 0, text);
}

function checkPage() {
  assert.equal(document.documentElement.lang, "tr");
  const nodes = [...app, ...modal, live];
  // An accented time can split a single sentence across three nodes.
  checkText(nodes.map((n) => names.has(n.text) ? "" : n.text).join(" "));
  for (const node of nodes) {
    checkText(node.title);
    checkText(node.alt);
    for (const attribute of ["title", "aria-label", "aria-valuetext", "placeholder", "alt"]) {
      checkText(node.attributes[attribute]);
    }
  }
}

test("every text is translated, from connecting through dialogs and export", async (t) => {
  checkPage();
  host({ type: "host_info", app_version: "1.2.3", can_start_agent: true });
  for (const kind of ["not_running", "version_mismatch"]) {
    host({ type: "connection", status: { kind, agent_version: 2 }, protocol_version: 3 });
    tick();
    checkPage();
  }
  host({ type: "connection", status: { kind: "connected" } });
  host({ type: "window_visibility", visible: false });
  render();
  checkPage();
  click("break-custom-toggle");
  button("break-custom-input").listeners.input({ target: { value: "99999" } });
  checkPage();
  for (const paused_manually of [true, false]) {
    render({ break_until_ms: 1797345000000, paused: true, paused_manually,
      status: "Paused for a break. Settings not saved", fps: 60, power_saving: true });
    checkPage();
  }
  render({ wind_resting: false, flake_mode: "rich", window_snow: 0 });
  checkPage();
  click("tab:general");
  checkPage();
  render({ language: undefined });
  assert.equal(button("general-language:tr"), undefined);
  render({ language: "en" });
  button("general-language:en").listeners.keydown({ key: "ArrowRight", preventDefault() {} });
  assert.deepEqual(sent.at(-1).command, { type: "set_language", language: "tr" });
  render();
  checkPage();
  click("crash-copy");
  host({ type: "action_result", request_id: sent.at(-1).request_id, ok: true });
  await Promise.resolve();
  render({ language: "en" });
  assert.ok(app.textContent.includes("Report copied."));
  render();
  assert.ok(app.textContent.includes("⟦Report copied.⟧"));
  checkPage();

  const dialog = (id, focusId) => {
    render({ language: "en", memory: { ...example.memory, kept: true } });
    click(id);
    assert.ok(getActiveDialog());
    button(focusId, modal).focus();
    render({ memory: { ...example.memory, kept: true } });
    assert.equal(document.activeElement, button(focusId, modal));
    checkPage();
    getActiveDialog().close();
  };
  dialog("general-reset-effects", "confirm:1");
  dialog("general-prepare-uninstall", "removal-close");
  click("general-tour-again");
  for (const page of [0, 1, 2, 3]) {
    render({ cat_enabled: false });
    click("tour-dot:" + page);
    checkPage();
  }
  render({ language: "en" });
  assert.ok(button("tour-done"));
  render();
  checkPage();
  click("tour-done");
  click("tab:wallpaper");
  for (const time of ["auto", "day", "night"]) {
    host({ type: "wallpaper_time", time });
    tick();
    checkPage();
  }
  dialog("wp-enlarge-hero", "wp-modal-done");
  click("tab:objects");
  checkPage();
  dialog("obj-remove-snowballs", "confirm:1");
  dialog("memory-forget", "confirm:0");
  const full = { loose: 20, snowmen: 2 };
  render({ screens: [{ ...screens[0], snowballs: full }], undo_snowballs: full, restored_snowballs: full });
  checkPage();
  render({
    screens: [...screens, ...screens],
    recipe_trial: { code: example.recipe, recipe: { ...example, scene: example.wallpaper_scene } },
  });
  checkPage();

  render({ language: "en" });
  click("tree-edit-btn");
  click("tree-mode:gifts");
  click("tree-gifts-minus");
  button("tree-gifts-minus", modal).focus();
  render();
  checkPage();
  assert.equal(document.activeElement, button("tree-gifts-minus", modal));
  assert.match(modal.textContent, /⟦2 of 6⟧/);
  click("tree-save");
  assert.equal(sent.at(-1).gifts.items.length, 2);

  const input = button("cat-name");
  input.value = "Milo";
  input.listeners.input();
  input.focus();
  render({ language: "en" });
  render();
  assert.equal(document.activeElement, button("cat-name"));
  assert.equal(button("cat-name").value, "Milo");
  checkPage();

  drawPostcards(t);
  render({ snowman: null, tree: null });
  host({ type: "window_visibility", visible: true });
  tick();
  const loaded = () => new Promise((resolve) => setTimeout(resolve, 0));
  await loaded();
  tick();
  click("postcard-save-img");
  checkPage();
  await loaded();
  const png = sent.at(-1);
  assert.equal(png.suggested_name, "⟦Postcard.png⟧");
  host({ type: "action_result", request_id: png.request_id, ok: true });
  await loaded();
  tick();
  checkPage();
  render({ snowman: null, tree: null, language: "en" });
  assert.ok(app.textContent.includes("Postcard image saved."));
  render({ snowman: null, tree: null });
  assert.ok(button("postcard-open-saved"));
  checkPage();
  click("postcard-format:clip");
  click("postcard-save-vid");
  checkPage();
  await loaded();
  const { job_id, suggested_name } = sent.at(-1);
  assert.equal(suggested_name, "⟦Postcard.mp4⟧");
  host({ type: "export_progress", job_id, fraction: 0.4 });
  tick();
  checkPage();
  host({ type: "export_done", job_id, ok: true });
  tick();
  checkPage();
});
