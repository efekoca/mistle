/**
 * The row that sets the size of the tree, or of the cat and its box.
 */

import { createButton, h, iconMask } from "./dom.js";
import { tr } from "./words.js";

const STEP = 5;
const PAGE = 4 * STEP;

const span = (place, [low, high]) => (place < 0 ? 100 - low : high - 100);

/** Where a size lies along a slider from -1 to 1. 100% is in the middle, however far the sizes go to each side. */
export function sizePlace(percent, sizes) {
  return (percent - 100) / span(percent - 100, sizes);
}

export function sizeAt(place, sizes) {
  return 100 + STEP * Math.round((place * span(place, sizes)) / STEP);
}

/** The size that is shown: the one being set, until the agent has answered. */
export function sizeShown(drafts, id, saved) {
  const draft = drafts[id];
  if (draft && (saved === draft.percent || saved !== draft.base)) delete drafts[id];
  return drafts[id]?.percent ?? saved;
}

export function createSizeRow({ id, sizes, saved, drafts, disabled, words, onDraft, onSave, requestRender }) {
  const percent = sizeShown(drafts, id, saved);
  const value = h("span", {
    className: "size-val tabular",
    text: tr("{0}%", percent),
    "aria-hidden": "true",
  });

  const draft = (next) => {
    drafts[id] = { percent: next, base: saved };
    value.textContent = tr("{0}%", next);
    reset.disabled = disabled || next === 100;
    slider.setAttribute("aria-valuetext", tr("{0} percent", next));
    onDraft?.(next);
  };
  const save = (next) => {
    draft(next);
    if (next === saved) delete drafts[id];
    else onSave(next);
    requestRender();
  };

  const reset = createButton(null, {
    ghost: true,
    disabled: disabled || percent === 100,
    className: "icon-only",
    ariaLabel: words.reset,
    title: words.resetHint,
    focusId: `${id}-size-reset`,
    icon: iconMask("revert", 16, 16),
    onClick: () => save(100),
  });

  const [low, high] = sizes;
  // The browser would step evenly along the slider, not along the sizes.
  const keys = {
    ArrowLeft: (at) => at - STEP,
    ArrowDown: (at) => at - STEP,
    ArrowRight: (at) => at + STEP,
    ArrowUp: (at) => at + STEP,
    PageDown: (at) => at - PAGE,
    PageUp: (at) => at + PAGE,
    Home: () => low,
    End: () => high,
  };
  const slider = h("input", {
    type: "range",
    className: "slider-input",
    min: -1,
    max: 1,
    step: "any",
    value: sizePlace(percent, sizes),
    disabled,
    "aria-label": words.name,
    "aria-valuetext": tr("{0} percent", percent),
    title: words.hint,
    dataset: { focusId: `${id}-size-slider` },
    onInput: (e) => draft(sizeAt(Number(e.target.value), sizes)),
    onChange: (e) => save(sizeAt(Number(e.target.value), sizes)),
    onKeydown: (e) => {
      const key = e.ctrlKey || e.altKey || e.metaKey ? null : keys[e.key];
      if (!key) return;
      e.preventDefault();
      const at = drafts[id]?.percent ?? saved;
      const next = Math.min(high, Math.max(low, key(at)));
      if (next === at) return;
      e.target.value = sizePlace(next, sizes);
      save(next);
    },
  });

  return h(
    "div",
    { className: "tree-control-row" },
    h("span", { text: tr("Size"), style: { fontSize: "12.5px" } }),
    slider,
    value,
    reset
  );
}
