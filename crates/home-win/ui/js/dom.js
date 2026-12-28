/**
 * Accessible DOM primitives, vector brand glyphs, switches, segmented controls, and modal dialog manager.
 */

import { ART_ORIGIN } from "./constants.js";

const SVG_NS = "http://www.w3.org/2000/svg";

export function h(tag, attrs = null, ...children) {
  const el = document.createElement(tag);
  if (attrs) {
    for (const [key, val] of Object.entries(attrs)) {
      if (val === undefined || val === null || val === false) continue;
      if (key === "className") {
        el.className = val;
      } else if (key === "text") {
        el.textContent = String(val);
      } else if (key === "dataset" && typeof val === "object") {
        for (const [dk, dv] of Object.entries(val)) {
          if (dv !== undefined && dv !== null) el.dataset[dk] = String(dv);
        }
      } else if (key === "style" && typeof val === "object") {
        Object.assign(el.style, val);
      } else if (key.startsWith("on") && typeof val === "function") {
        el.addEventListener(key.slice(2).toLowerCase(), val);
      } else if (val === true) {
        el.setAttribute(key, "");
      } else {
        el.setAttribute(key, String(val));
      }
    }
  }
  appendChildren(el, children);
  return el;
}

function appendChildren(parent, children) {
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    if (Array.isArray(child)) {
      appendChildren(parent, child);
    } else if (child instanceof Node) {
      parent.appendChild(child);
    } else {
      parent.appendChild(document.createTextNode(String(child)));
    }
  }
}

export function clear(el) {
  while (el.firstChild) {
    el.removeChild(el.firstChild);
  }
}

function svgEl(tag, attrs = null, ...children) {
  const el = document.createElementNS(SVG_NS, tag);
  if (attrs) {
    for (const [key, val] of Object.entries(attrs)) {
      if (val !== undefined && val !== null) el.setAttribute(key, String(val));
    }
  }
  appendChildren(el, children);
  return el;
}

/**
 * Monochrome template SVG icon from art.mistle.local/ui/icons/<name>.svg rendered via CSS mask
 * so it automatically adapts to Light Mode, Dark Mode, and Windows High Contrast.
 */
export function iconMask(name, width = 18, height = width, extraClass = "") {
  const url = `url("${ART_ORIGIN}/ui/icons/${name}.svg")`;
  return h("span", {
    className: extraClass ? `icon-mask ${extraClass}` : "icon-mask",
    "aria-hidden": "true",
    style: {
      width: `${width}px`,
      height: `${height}px`,
      webkitMaskImage: url,
      maskImage: url,
    },
  });
}

/**
 * Full-color illustrated SVG icon from art.mistle.local/ui/icons/<name>.svg.
 */
export function iconImg(name, width, height, { muted = false, className = "" } = {}) {
  const classes = ["icon-img"];
  if (muted) classes.push("muted");
  if (className) classes.push(className);
  return h("img", {
    className: classes.join(" "),
    src: `${ART_ORIGIN}/ui/icons/${name}.svg`,
    alt: "",
    "aria-hidden": "true",
    width,
    height,
    draggable: "false",
    style: { width: `${width}px`, height: `${height}px` },
  });
}

/**
 * Eolin mascot illustration from art.mistle.local/ui/png/eolin-on-{light,dark}@2x.png.
 */
export function eolinMark(size, isDark, className = "") {
  const variant = isDark ? "eolin-on-dark" : "eolin-on-light";
  return h("img", {
    className,
    src: `${ART_ORIGIN}/ui/png/${variant}@2x.png`,
    srcset: `${ART_ORIGIN}/ui/png/${variant}@1x.png 1x, ${ART_ORIGIN}/ui/png/${variant}@2x.png 2x, ${ART_ORIGIN}/ui/png/${variant}@3x.png 3x`,
    alt: "",
    "aria-hidden": "true",
    width: size,
    height: size,
    draggable: "false",
    style: { width: `${size}px`, height: `${size}px` },
  });
}

/**
 * Eolin's 18×18 brand silhouette (awake or sleeping eyes), matching BrandGlyph.swift.
 */
export function eolinGlyphSvg(size = 24, sleeping = false) {
  const dome =
    "M2.55 7.9 C2.55 4.45 5.1 2 8.75 2 C12.4 2 14.9 4.55 14.9 7.6 C14.9 8.15 14.6 8.5 14.1 8.65 C11.6 9.2 6.05 9.3 3.4 8.75 C2.85 8.6 2.55 8.3 2.55 7.9 Z";
  const scarf =
    "M2.85 10.15 C5.95 10.8 11.55 10.65 14.55 9.85 C16.05 9.45 16.4 11.95 14.95 12.65 C14.35 12.95 14.3 13.2 14.75 13.75 C15.1 14.18 15.3 14.55 15.38 14.95 C15.5 15.55 15 16 14.25 16 L12.2 16 C11.5 16 11.1 15.65 10.8 15.05 C10.45 14.4 10 13.95 9.5 13.55 C6.95 13.7 4.25 13.45 2.55 12.85 C1.2 12.3 1.45 9.85 2.85 10.15 Z";
  const eyes = sleeping
    ? "M6.91 5.88 C6.58 5.74 6.2 5.89 6.06 6.22 C5.92 6.55 6.07 6.93 6.4 7.08 C7.11 7.39 7.94 7.31 8.59 6.88 C8.89 6.69 8.97 6.28 8.77 5.98 C8.57 5.68 8.17 5.6 7.87 5.8 C7.59 5.99 7.23 6.02 6.91 5.88 Z " +
      "M11.11 5.63 C10.78 5.49 10.4 5.64 10.26 5.97 C10.12 6.3 10.27 6.68 10.6 6.83 C11.31 7.14 12.14 7.06 12.79 6.63 C13.09 6.44 13.17 6.03 12.97 5.73 C12.77 5.43 12.37 5.35 12.07 5.55 C11.79 5.74 11.43 5.77 11.11 5.63 Z"
    : "M7.45 4.93 C6.9 4.93 6.45 5.52 6.45 6.25 C6.45 6.98 6.9 7.57 7.45 7.57 C8 7.57 8.45 6.98 8.45 6.25 C8.45 5.52 8 4.93 7.45 4.93 Z " +
      "M11.65 4.53 C11.1 4.53 10.65 5.12 10.65 5.85 C10.65 6.58 11.1 7.17 11.65 7.17 C12.2 7.17 12.65 6.58 12.65 5.85 C12.65 5.12 12.2 4.53 11.65 4.53 Z";

  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 18 18",
      fill: "currentColor",
      "aria-hidden": "true",
    },
    svgEl("path", { d: `${dome} ${scarf} ${eyes}`, "fill-rule": "evenodd" })
  );
}

/** Two stacked snowballs glyph matching SnowballStackIcon in BrandGlyph.swift. */
export function snowballStackSvg(size = 22) {
  const maskId = `sb-mask-${Math.random().toString(36).slice(2, 8)}`;
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 24 24",
      "aria-hidden": "true",
    },
    svgEl(
      "defs",
      null,
      svgEl(
        "mask",
        { id: maskId },
        svgEl("rect", { x: 0, y: 0, width: 24, height: 24, fill: "white" }),
        svgEl("circle", { cx: 10.4, cy: 6.4, r: 0.9, fill: "black" }),
        svgEl("circle", { cx: 13.6, cy: 6.4, r: 0.9, fill: "black" })
      )
    ),
    svgEl(
      "g",
      { fill: "currentColor", mask: `url(#${maskId})` },
      svgEl("circle", { cx: 12, cy: 16.0, r: 7.0 }),
      svgEl("circle", { cx: 12, cy: 6.9, r: 4.7 })
    )
  );
}

/** Lantern glyph matching LanternIcon in BrandGlyph.swift. */
export function lanternSvg(size = 22) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 24 24",
      fill: "none",
      "aria-hidden": "true",
    },
    svgEl("ellipse", { cx: 12, cy: 4.2, rx: 2.5, ry: 1.8, stroke: "currentColor", "stroke-width": 1.6 }),
    svgEl("rect", { x: 7.5, y: 5.5, width: 9, height: 2.3, rx: 1.1, fill: "currentColor" }),
    svgEl("rect", { x: 6.8, y: 7.6, width: 10.4, height: 11.2, rx: 2.2, stroke: "currentColor", "stroke-width": 1.8 }),
    svgEl("ellipse", { cx: 12, cy: 13.2, rx: 1.9, ry: 2.4, fill: "currentColor" }),
    svgEl("rect", { x: 6.2, y: 19, width: 11.6, height: 2.4, rx: 1.2, fill: "currentColor" })
  );
}

export function warningTriangleSvg(size = 16) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 16 16",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.5,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true",
      style: "flex:0 0 auto;margin-top:1px;",
    },
    svgEl("path", { d: "M7.14 2.5a1 1 0 0 1 1.72 0l5.4 9.2A1 1 0 0 1 13.4 13.2H2.6a1 1 0 0 1-.86-1.5l5.4-9.2Z" }),
    svgEl("path", { d: "M8 6v3.2" }),
    svgEl("circle", { cx: 8, cy: 11.3, r: 0.6, fill: "currentColor", stroke: "none" })
  );
}

/** 3-star sparkles glyph matching SF Symbol `sparkles`. */
export function sparklesSvg(size = 15) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 16 16",
      fill: "currentColor",
      "aria-hidden": "true",
    },
    svgEl("path", {
      d: "M6.2 4.5 Q6.2 9.5 11.2 9.5 Q6.2 9.5 6.2 14.5 Q6.2 9.5 1.2 9.5 Q6.2 9.5 6.2 4.5 Z",
    }),
    svgEl("path", {
      d: "M11.8 1.0 Q11.8 4.0 14.8 4.0 Q11.8 4.0 11.8 7.0 Q11.8 4.0 8.8 4.0 Q11.8 4.0 11.8 1.0 Z",
    }),
    svgEl("path", {
      d: "M13.0 9.5 Q13.0 11.6 15.1 11.6 Q13.0 11.6 13.0 13.7 Q13.0 11.6 10.9 11.6 Q13.0 11.6 13.0 9.5 Z",
    })
  );
}

/** Rounded square stop glyph matching SF Symbol `stop.fill`. */
export function stopIconSvg(size = 12) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 12 12",
      fill: "currentColor",
      "aria-hidden": "true",
    },
    svgEl("rect", { x: 1.5, y: 1.5, width: 9, height: 9, rx: 2 })
  );
}

/** Crisp right-pointing triangle play glyph matching SF Symbol `play.fill`. */
export function playIconSvg(size = 12) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 12 12",
      fill: "currentColor",
      "aria-hidden": "true",
    },
    svgEl("path", {
      d: "M2.6 1.95 C2.6 1.25 3.35 0.82 3.96 1.17 L10.35 5.22 C10.92 5.57 10.92 6.43 10.35 6.78 L3.96 10.83 C3.35 11.18 2.6 10.75 2.6 10.05 Z",
    })
  );
}

/** Crisp enter/exit fullscreen bracket glyph. */
export function fullscreenSvg(size = 14, exit = false) {
  const paths = exit
    ? [
        "M6 2.5 V5 A1 1 0 0 1 5 6 H2.5",
        "M10 2.5 V5 A1 1 0 0 0 11 6 H13.5",
        "M10 13.5 V11 A1 1 0 0 1 11 10 H13.5",
        "M6 13.5 V11 A1 1 0 0 0 5 10 H2.5",
      ]
    : [
        "M2.5 6 V3.5 A1 1 0 0 1 3.5 2.5 H6",
        "M10 2.5 H12.5 A1 1 0 0 1 13.5 3.5 V6",
        "M13.5 10 V12.5 A1 1 0 0 1 12.5 13.5 H10",
        "M6 13.5 H3.5 A1 1 0 0 1 2.5 12.5 V10",
      ];

  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 16 16",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.6,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true",
    },
    ...paths.map((d) => svgEl("path", { d }))
  );
}

/** Crisp eye / eye-off glyph for TreeEditor ornament guide toggle. */
export function guidesEyeSvg(size = 15, visible = true) {
  const children = [
    svgEl("path", { d: "M1.6 8 C3.1 4.9 5.4 3.5 8 3.5 C10.6 3.5 12.9 4.9 14.4 8 C12.9 11.1 10.6 12.5 8 12.5 C5.4 12.5 3.1 11.1 1.6 8 Z" }),
    svgEl("circle", { cx: 8, cy: 8, r: 2.1 }),
  ];
  if (!visible) {
    children.push(svgEl("path", { d: "M2.4 13.6 L13.6 2.4" }));
  }
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 16 16",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.5,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true",
    },
    ...children
  );
}

/** Crisp centered plus glyph. */
export function plusSvg(size = 12) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 12 12",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.7,
      "stroke-linecap": "round",
      "aria-hidden": "true",
    },
    svgEl("path", { d: "M6 2.2 V9.8 M2.2 6 H9.8" })
  );
}

/** Crisp centered minus glyph. */
export function minusSvg(size = 12) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 12 12",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.7,
      "stroke-linecap": "round",
      "aria-hidden": "true",
    },
    svgEl("path", { d: "M2.2 6 H9.8" })
  );
}

/** Crisp centered left chevron glyph. */
export function chevronLeftSvg(size = 14) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 14 14",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.7,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true",
    },
    svgEl("path", { d: "M8.8 2.8 L4.6 7 L8.8 11.2" })
  );
}

/** Crisp centered right chevron glyph. */
export function chevronRightSvg(size = 14) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 14 14",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.7,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true",
    },
    svgEl("path", { d: "M5.2 2.8 L9.4 7 L5.2 11.2" })
  );
}

/** Crisp centered close (X) glyph. */
export function closeSvg(size = 12) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 12 12",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.7,
      "stroke-linecap": "round",
      "aria-hidden": "true",
    },
    svgEl("path", { d: "M2.6 2.6 L9.4 9.4 M9.4 2.6 L2.6 9.4" })
  );
}

/** Crisp centered checkmark glyph. */
export function checkSvg(size = 13) {
  return svgEl(
    "svg",
    {
      width: size,
      height: size,
      viewBox: "0 0 14 14",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": 1.8,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true",
    },
    svgEl("path", { d: "M2.6 7.4 L5.6 10.4 L11.4 3.8" })
  );
}

// Track active primary pointer presses so full-DOM rebuilds (`clear(...)`) never destroy a button
// between `pointerdown` and `pointerup`/`click`, which would otherwise swallow the first click.
const activePointers = new Set();
const pointerReleaseCallbacks = new Set();
let pointerFlushScheduled = false;

function schedulePointerReleaseFlush() {
  if (pointerFlushScheduled || pointerReleaseCallbacks.size === 0) return;
  pointerFlushScheduled = true;
  // Defer past the synchronous `click` event that follows `pointerup`.
  setTimeout(() => {
    pointerFlushScheduled = false;
    if (activePointers.size > 0) return;
    const callbacks = Array.from(pointerReleaseCallbacks);
    pointerReleaseCallbacks.clear();
    for (const fn of callbacks) {
      fn();
    }
  }, 0);
}

if (typeof window !== "undefined") {
  window.addEventListener(
    "pointerdown",
    (e) => {
      if (e.pointerType !== "mouse" || e.button === 0) {
        activePointers.add(e.pointerId);
      }
    },
    { capture: true, passive: true }
  );
  window.addEventListener(
    "pointermove",
    (e) => {
      if (e.pointerType === "mouse" && e.buttons === 0 && activePointers.size > 0) {
        activePointers.clear();
        schedulePointerReleaseFlush();
      }
    },
    { capture: true, passive: true }
  );
  const handlePointerEnd = (e) => {
    if (activePointers.delete(e.pointerId) && activePointers.size === 0) {
      schedulePointerReleaseFlush();
    }
  };
  window.addEventListener("pointerup", handlePointerEnd, { capture: true, passive: true });
  window.addEventListener("pointercancel", handlePointerEnd, { capture: true, passive: true });
  window.addEventListener(
    "blur",
    () => {
      if (activePointers.size > 0) {
        activePointers.clear();
        schedulePointerReleaseFlush();
      }
    },
    { passive: true }
  );
}

export function isPointerPressed() {
  return activePointers.size > 0;
}

export function onPointerRelease(fn) {
  if (activePointers.size === 0) {
    setTimeout(fn, 0);
    return;
  }
  pointerReleaseCallbacks.add(fn);
}

export function createCard(extraClass = "", ...children) {
  return h("section", { className: extraClass ? `card ${extraClass}` : "card" }, ...children);
}

export function createHeading(text) {
  return h("h2", { className: "heading", text });
}

export function createNote(text, extraClass = "") {
  return h("p", { className: extraClass ? `note ${extraClass}` : "note", text });
}

export function createButton(label, {
  primary = false,
  destructive = false,
  wide = false,
  tall = false,
  ghost = false,
  link = false,
  compact = false,
  disabled = false,
  title = null,
  ariaLabel = null,
  ariaExpanded = null,
  focusId = null,
  className = "",
  icon = null,
  onClick = null,
} = {}) {
  const classes = ["btn"];
  if (primary) classes.push("primary");
  if (destructive) classes.push("destructive");
  if (wide) classes.push("wide");
  if (tall) classes.push("tall");
  if (ghost) classes.push("ghost");
  if (link) classes.push("link");
  if (compact) classes.push("compact");
  if (className) classes.push(className);

  return h(
    "button",
    {
      type: "button",
      className: classes.join(" "),
      disabled,
      title,
      "aria-label": ariaLabel,
      "aria-expanded":
        ariaExpanded !== null && ariaExpanded !== undefined ? String(ariaExpanded) : null,
      dataset: focusId ? { focusId } : null,
      onClick,
    },
    icon,
    label != null ? h("span", { text: label }) : null
  );
}

/**
 * Accessible role="switch" toggle row.
 */
export function createSwitch({
  label = null,
  checked,
  disabled = false,
  ariaLabel = null,
  ariaDescribedBy = null,
  title = null,
  focusId = null,
  inline = false,
  compact = false,
  heading = false,
  className = "",
  onChange,
}) {
  const classes = ["switch-row"];
  if (inline) classes.push("switch-inline");
  if (compact || (label == null && inline)) classes.push("switch-compact");
  if (className) classes.push(className);

  // Never nest heading elements (<h1>-<h6>) inside <button>.
  let safeLabel = label;
  if (safeLabel instanceof Element && /^H[1-6]$/.test(safeLabel.tagName)) {
    const replacement = h("span", { className: safeLabel.className || "heading" });
    while (safeLabel.firstChild) {
      replacement.appendChild(safeLabel.firstChild);
    }
    safeLabel = replacement;
  }

  const labelClass = heading ? "switch-label heading" : "switch-label";

  return h(
    "button",
    {
      type: "button",
      role: "switch",
      "aria-checked": String(Boolean(checked)),
      "aria-label": ariaLabel,
      "aria-describedby": ariaDescribedBy,
      title,
      disabled,
      className: classes.join(" "),
      dataset: focusId ? { focusId } : null,
      onClick: () => {
        if (!disabled && onChange) onChange(!checked);
      },
    },
    safeLabel != null ? h("span", { className: labelClass }, safeLabel) : null,
    h("span", { className: "switch-track", "aria-hidden": "true" }, h("span", { className: "switch-thumb" }))
  );
}

/**
 * Accessible segmented control (`role="radiogroup"` or `role="tablist"`) with Left/Right/Home/End keyboard navigation.
 */
export function createSegments({
  label,
  choices,
  value,
  onChange,
  kind = "text", // "text" | "density" | "wind" | "tabs"
  allowReselect = false,
  disabled = false,
  focusPrefix = null,
  tabIdPrefix = null,
  panelIdPrefix = null,
  ariaDescribedBy = null,
  title = null,
  getValue = (c) => (typeof c === "object" && c !== null ? c.id : c),
  getTitle = (c) => (typeof c === "object" && c !== null ? c.title ?? c.label ?? String(c.id) : String(c)),
  getSpoken = null,
  getIcon = null,
  getSwatch = null,
}) {
  const isTabs = kind === "tabs";
  const classes = ["segments"];
  if (kind !== "text") classes.push(kind);
  if (disabled) classes.push("disabled");

  let templateCols;
  if (kind === "density" && choices.length === 5) {
    templateCols = "72fr 44fr 72fr 52fr 84fr";
  } else if (kind === "tabs" && choices.length === 4) {
    templateCols = "92fr 104fr 124fr 108fr";
  } else {
    templateCols = `repeat(${Math.max(1, choices.length)}, minmax(0, 1fr))`;
  }

  const buttons = [];
  const activeIdx = Math.max(0, choices.findIndex((c) => getValue(c) === value));

  const container = h("div", {
    className: classes.join(" "),
    role: isTabs ? "tablist" : "radiogroup",
    "aria-label": label,
    "aria-describedby": ariaDescribedBy,
    "aria-disabled": disabled ? "true" : null,
    title,
    style: { gridTemplateColumns: templateCols },
  });

  choices.forEach((choice, idx) => {
    const choiceVal = getValue(choice);
    const active = choiceVal === value;

    const btnClasses = ["seg-btn"];
    if (active) btnClasses.push("active");

    const visual = [];
    if (isTabs) {
      const iconName = getIcon ? getIcon(choice, idx) : choice.icon;
      if (iconName) visual.push(iconMask(iconName, 16, 16));
      visual.push(h("span", { text: getTitle(choice) }));
    } else {
      const swatchColor = getSwatch ? getSwatch(choice) : null;
      if (swatchColor) {
        visual.push(h("span", { className: "seg-swatch", style: { backgroundColor: swatchColor }, "aria-hidden": "true" }));
      } else if (kind === "density") {
        visual.push(iconMask(`d${idx}`, 28, 16));
      } else if (kind === "wind") {
        visual.push(iconMask(`w${idx}`, 28, 16));
      }
      visual.push(h("span", { text: getTitle(choice) }));
    }

    const spoken = getSpoken ? getSpoken(choice) : null;
    const formatPrefix = (prefix) =>
      prefix.endsWith("-") ? `${prefix}${choiceVal}` : `${prefix}-${choiceVal}`;
    const btnId = isTabs && tabIdPrefix ? formatPrefix(tabIdPrefix) : null;
    const controlsId = isTabs && active && panelIdPrefix ? formatPrefix(panelIdPrefix) : null;

    const btn = h(
      "button",
      {
        type: "button",
        id: btnId,
        role: isTabs ? "tab" : "radio",
        "aria-selected": isTabs ? String(active) : null,
        "aria-checked": isTabs ? null : String(active),
        "aria-controls": controlsId,
        "aria-label": spoken,
        tabIndex: disabled ? -1 : idx === activeIdx ? 0 : -1,
        disabled,
        className: btnClasses.join(" "),
        dataset: focusPrefix ? { focusId: `${focusPrefix}:${choiceVal}` } : null,
        onClick: (e) => {
          if (!disabled && (allowReselect || choiceVal !== value) && onChange) {
            onChange(choiceVal, e);
          }
        },
        onKeyDown: (e) => {
          if (disabled || choices.length < 2) return;
          let nextIdx = null;
          if (e.key === "ArrowRight" || (!isTabs && e.key === "ArrowDown")) {
            nextIdx = (idx + 1) % choices.length;
          } else if (e.key === "ArrowLeft" || (!isTabs && e.key === "ArrowUp")) {
            nextIdx = (idx - 1 + choices.length) % choices.length;
          } else if (e.key === "Home") {
            nextIdx = 0;
          } else if (e.key === "End") {
            nextIdx = choices.length - 1;
          }
          if (nextIdx !== null) {
            e.preventDefault();
            if (!isTabs) {
              buttons.forEach((b, bIdx) => {
                b.tabIndex = bIdx === nextIdx ? 0 : -1;
              });
            }
            const nextVal = getValue(choices[nextIdx]);
            if ((allowReselect || nextVal !== value) && onChange) {
              onChange(nextVal, e);
            }
            if (buttons[nextIdx] && buttons[nextIdx].isConnected) {
              buttons[nextIdx].focus();
            }
          }
        },
      },
      ...visual
    );
    buttons.push(btn);
    container.appendChild(btn);
  });

  return container;
}

export function createChoiceRow({
  label,
  choices,
  value,
  onChange,
  disabled = false,
  title = null,
  focusPrefix = null,
  getValue,
  getTitle,
  getSwatch,
  extraClass = "",
}) {
  const classes = ["choice-row"];
  if (disabled) classes.push("disabled");
  if (extraClass) classes.push(extraClass);

  return h(
    "div",
    { className: classes.join(" "), title },
    h("span", { className: "choice-row-label", text: label, "aria-hidden": "true" }),
    h(
      "div",
      { className: "choice-row-picker" },
      createSegments({
        label,
        choices,
        value,
        onChange,
        disabled,
        focusPrefix,
        getValue,
        getTitle,
        getSwatch,
      })
    )
  );
}

/**
 * Accessible modal dialog manager with Escape close, backdrop click close, focus trap, and focus restoration.
 */
let activeDialog = null;

export function getActiveDialog() {
  return activeDialog;
}

export function closeActiveDialog() {
  if (!activeDialog) return;
  const current = activeDialog;
  activeDialog = null;
  document.removeEventListener("keydown", current.onKeyDown, true);
  if (current.onCleanup) current.onCleanup();
  const root = document.getElementById("modal-root");
  if (root) clear(root);
  const appEl = document.getElementById("app");
  if (appEl) {
    appEl.inert = false;
    appEl.removeAttribute("aria-hidden");
  }
  const tryFocus = (el) => {
    if (
      !el ||
      el === document.body ||
      el === document.documentElement ||
      !el.isConnected ||
      el.disabled ||
      typeof el.focus !== "function"
    ) {
      return false;
    }
    try {
      el.focus({ preventScroll: true });
      return document.activeElement === el;
    } catch {
      return false;
    }
  };
  if (tryFocus(current.previousFocus)) {
    return;
  }
  if (appEl && current.previousFocusId) {
    const byId = appEl.querySelector(`[data-focus-id="${CSS.escape(current.previousFocusId)}"]`);
    if (tryFocus(byId)) {
      return;
    }
  }
  if (appEl) {
    const activeTab = appEl.querySelector('[role="tab"][aria-selected="true"]:not([disabled])');
    if (tryFocus(activeTab)) {
      return;
    }
    const firstBtn = appEl.querySelector("button:not([disabled])");
    tryFocus(firstBtn);
  }
}

export function openDialog({
  ariaLabel,
  className = "",
  backdropClassName = "",
  focusContainerOnPointer = false,
  initialFocus = null,
  canClose = () => true,
  onClose = null,
  onCleanup = null,
  onKeyDownExtra = null,
  renderContent,
}) {
  closeActiveDialog();
  const root = document.getElementById("modal-root");
  if (!root) return null;

  const previousFocus = document.activeElement;
  const previousFocusId =
    previousFocus && previousFocus.dataset && previousFocus.dataset.focusId
      ? previousFocus.dataset.focusId
      : null;
  const openedByKeyboard = Boolean(
    previousFocus &&
      typeof previousFocus.matches === "function" &&
      previousFocus.matches(":focus-visible")
  );

  const appEl = document.getElementById("app");
  if (appEl) {
    appEl.inert = true;
    appEl.setAttribute("aria-hidden", "true");
  }

  const dialog = h("div", {
    className: className ? `modal-dialog ${className}` : "modal-dialog",
    role: "dialog",
    "aria-modal": "true",
    "aria-label": ariaLabel,
    tabIndex: -1,
  });

  let pointerDownOnBackdrop = false;

  const backdrop = h(
    "div",
    {
      className: backdropClassName ? `modal-backdrop ${backdropClassName}` : "modal-backdrop",
      onPointerDown: (e) => {
        pointerDownOnBackdrop = e.target === backdrop;
      },
      onPointerCancel: () => {
        pointerDownOnBackdrop = false;
      },
      onClick: (e) => {
        const shouldClose = pointerDownOnBackdrop && e.target === backdrop && canClose();
        pointerDownOnBackdrop = false;
        if (shouldClose) {
          handle.close();
        }
      },
    },
    dialog
  );

  const handle = {
    dialog,
    backdrop,
    previousFocus,
    previousFocusId,
    onCleanup,
    onKeyDown: null,
    close() {
      pointerDownOnBackdrop = false;
      if (activeDialog !== handle) return;
      if (onClose) onClose();
      closeActiveDialog();
    },
  };

  handle.onKeyDown = (e) => {
    if (activeDialog !== handle) return;
    if (e.repeat && (e.key === "Escape" || e.key === "Enter")) {
      e.preventDefault();
      return;
    }
    if (onKeyDownExtra && onKeyDownExtra(e) === true) return;
    if (e.key === "Escape") {
      if (canClose()) {
        e.preventDefault();
        handle.close();
      }
      return;
    }
    if (e.key === "Tab") {
      const focusables = getFocusable(dialog);
      if (focusables.length === 0) {
        e.preventDefault();
        dialog.focus();
        return;
      }
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement;
      if (!dialog.contains(active) || active === dialog) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus();
      } else if (e.shiftKey && active === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus();
      }
    }
  };

  activeDialog = handle;
  clear(root);
  root.appendChild(backdrop);
  renderContent(dialog, handle);
  document.addEventListener("keydown", handle.onKeyDown, true);

  const focusables = getFocusable(dialog);
  let targetFocus = null;
  if (typeof initialFocus === "function") {
    targetFocus = initialFocus(dialog, focusables);
  } else if (initialFocus instanceof Element) {
    targetFocus = initialFocus;
  }
  if (
    targetFocus &&
    dialog.contains(targetFocus) &&
    !targetFocus.disabled &&
    (!focusContainerOnPointer || openedByKeyboard)
  ) {
    targetFocus.focus();
  } else if (focusables.length > 0 && (!focusContainerOnPointer || openedByKeyboard)) {
    focusables[0].focus();
  } else {
    dialog.focus();
  }
  return handle;
}

function getFocusable(container) {
  return Array.from(
    container.querySelectorAll(
      'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
    )
  ).filter((el) => el.offsetParent !== null && el.tabIndex >= 0);
}

/**
 * Preserves keyboard focus inside an open modal dialog across `clear(...)` re-renders using
 * `data-focus-id`, falling back to `dialog` so focus never drops to `document.body`.
 */
export function preserveDialogFocus(dialog, renderBody, preferredFocusId = null) {
  const active = document.activeElement;
  const wasInDialog = Boolean(active && dialog.contains(active));
  const prevFocusId =
    wasInDialog && active.dataset && active.dataset.focusId ? active.dataset.focusId : null;
  const keepPrevFocus = Boolean(
    wasInDialog &&
      (active.tagName === "INPUT" ||
        active.tagName === "TEXTAREA" ||
        active.tagName === "SELECT" ||
        (typeof active.matches === "function" && active.matches(":focus-visible")))
  );

  renderBody();

  if (!preferredFocusId && !keepPrevFocus) {
    if (wasInDialog && !dialog.contains(document.activeElement)) {
      dialog.focus({ preventScroll: true });
    }
    return;
  }

  const tryFocusId = (id) => {
    if (!id) return false;
    const el = dialog.querySelector(`[data-focus-id="${CSS.escape(id)}"]`);
    if (el && !el.disabled && el.offsetParent !== null) {
      el.focus({ preventScroll: true });
      return true;
    }
    return false;
  };

  if (tryFocusId(preferredFocusId) || (keepPrevFocus && tryFocusId(prevFocusId))) {
    return;
  }

  if (wasInDialog && !dialog.contains(document.activeElement)) {
    dialog.focus({ preventScroll: true });
  }
}

/**
 * Simple accessible confirmation dialog for destructive actions (Remove Snowballs, Forget Memory, Reset Effects).
 */
export function openConfirmDialog({
  title,
  message = null,
  body = null,
  bodyNodes = null,
  buttons = [],
  stacked = false,
  initialFocusIndex = null,
}) {
  let safeIdx = -1;
  if (
    typeof initialFocusIndex === "number" &&
    Number.isInteger(initialFocusIndex) &&
    initialFocusIndex >= 0 &&
    initialFocusIndex < buttons.length
  ) {
    safeIdx = initialFocusIndex;
  } else {
    safeIdx = buttons.findIndex((b) => b && b.role === "cancel");
    if (safeIdx < 0) {
      safeIdx = buttons.findIndex(
        (b) => b && !b.destructive && /^cancel$/i.test(String(b.label || "").trim())
      );
    }
    if (safeIdx < 0) {
      safeIdx = buttons.findIndex(
        (b) => b && !b.destructive && !/remove|forget|reset|delete/i.test(String(b.label || ""))
      );
    }
    if (safeIdx < 0) safeIdx = 0;
  }

  let buttonEls = [];
  const textContent = message ?? body;
  const paragraphs =
    textContent != null && String(textContent).length > 0
      ? String(textContent)
          .split("\n\n")
          .filter((para) => para.length > 0)
          .map((para) => h("p", { className: "note", text: para }))
      : [];
  const extraNodes = Array.isArray(bodyNodes) ? bodyNodes.filter(Boolean) : [];

  return openDialog({
    ariaLabel: title,
    initialFocus: () => buttonEls[safeIdx] || null,
    renderContent(dialog, handle) {
      buttonEls = buttons.map((spec) =>
        createButton(spec.label, {
          primary: Boolean(spec.primary),
          destructive: Boolean(spec.destructive),
          ghost: Boolean(spec.ghost),
          compact: Boolean(spec.compact),
          disabled: Boolean(spec.disabled),
          focusId: spec.focusId || null,
          onClick: () => {
            handle.close();
            if (spec.onClick) spec.onClick();
          },
        })
      );

      const actionsClass = stacked ? "modal-actions modal-actions-stacked" : "modal-actions";
      const content = h(
        "div",
        { className: "modal-scroll" },
        h("h2", { className: "heading", text: title }),
        ...paragraphs,
        ...extraNodes,
        h("div", { className: actionsClass, style: { marginTop: "6px" } }, ...buttonEls)
      );
      dialog.appendChild(content);
    },
  });
}

export function announceStatus(text) {
  const region = document.getElementById("live-region");
  if (!region) return;
  region.textContent = "";
  requestAnimationFrame(() => {
    region.textContent = text;
  });
}
