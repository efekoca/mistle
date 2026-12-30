/**
 * Christmas Tree sprite-sheet renderer (Tree.png 1200×732, Gifts.png 324×132, scale 3),
 * WinterSky background, and interactive TreeEditor modal with Ornaments & Gift Boxes modes.
 */

import { lower, tr, word } from "./words.js";
import {
  getCachedGiftsAtlas,
  getCachedTreeAtlas,
  loadGiftsAtlas,
  loadTreeAtlas,
} from "./assets.js";
import { onHostMessage } from "./bridge.js";
import {
  DEFAULT_TREE_GIFTS,
  MAX_TREE_GIFTS,
  MAX_TREE_GIFT_X,
  MIN_TREE_GIFT_X,
  SMALL_ORNAMENT_SLOTS,
  TREE_ARRANGEMENTS,
  TREE_BULBS,
  TREE_BULB_COLORS,
  TREE_GIFT_STYLES,
  TREE_LIGHTS,
  TREE_ORNAMENT_NAMES,
  TREE_PRESET_SLOTS,
  TREE_SLOTS,
  normalizeTreeGifts,
} from "./constants.js";
import {
  announceStatus,
  chevronLeftSvg,
  chevronRightSvg,
  clear,
  createButton,
  createHeading,
  createNote,
  createSegments,
  createSwitch,
  guidesEyeSvg,
  h,
  minusSvg,
  openDialog,
  plusSvg,
  preserveDialogFocus,
} from "./dom.js";

const ATLAS_SCALE = 3;
const GIFT_ADD_SLOTS = [16, 34, 112, 92, 64, 48];
const EDITOR_MODES = [
  { id: "ornaments", title: word("Ornaments") },
  { id: "gifts", title: word("Gifts") },
];

function drawSprite(ctx, atlas, sx, sy, sw, sh, dx, dy) {
  ctx.drawImage(
    atlas,
    sx * ATLAS_SCALE,
    sy * ATLAS_SCALE,
    sw * ATLAS_SCALE,
    sh * ATLAS_SCALE,
    dx,
    dy,
    sw,
    sh
  );
}

function giftStyleSpec(styleId) {
  return TREE_GIFT_STYLES.find((s) => s.id === styleId) || TREE_GIFT_STYLES[0];
}

function clampGiftX(x, snapHalf = false) {
  const clamped = Math.min(MAX_TREE_GIFT_X, Math.max(MIN_TREE_GIFT_X, x));
  const rounded = snapHalf ? Math.round(clamped * 2) / 2 : Math.round(clamped * 10) / 10;
  return rounded === 0 ? 0 : rounded;
}

function giftPositionPercent(x) {
  const span = MAX_TREE_GIFT_X - MIN_TREE_GIFT_X;
  return Math.round(((x - MIN_TREE_GIFT_X) / span) * 100);
}

function pickNextGiftSlot(items) {
  if (!Array.isArray(items) || items.length === 0) {
    return GIFT_ADD_SLOTS[0];
  }
  let bestSlot = GIFT_ADD_SLOTS[0];
  let bestDist = -1;
  for (const slot of GIFT_ADD_SLOTS) {
    let minDist = Infinity;
    for (const item of items) {
      const dist = Math.abs(item.x - slot);
      if (dist < minDist) minDist = dist;
    }
    if (minDist >= 12) {
      return slot;
    }
    if (minDist > bestDist) {
      bestDist = minDist;
      bestSlot = slot;
    }
  }
  return bestSlot;
}

/**
 * Draws the exact WinterSky radial gradient + deterministic starfield from TreeArtwork.swift.
 */
export function drawWinterSky(ctx, width, height) {
  const cx = width * 0.5;
  const cy = height * 0.48;
  const grad = ctx.createRadialGradient(cx, cy, 0, cx, cy, height * 0.61);
  grad.addColorStop(0, "rgb(43, 105, 130)");
  grad.addColorStop(1, "rgb(11, 23, 48)");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, width, height);

  const count = Math.max(1, Math.floor(height / 4));
  for (let i = 1; i <= count; i++) {
    const r = ((i % 4) + 2) * 0.45;
    const x = (((i * i * 37) % 997) / 997) * width;
    const y = (((i * 79) % 101) / 101) * height;
    ctx.fillStyle = `rgba(255, 255, 255, ${((i % 5) + 1) * 0.1})`;
    ctx.beginPath();
    ctx.ellipse(x + r * 0.5, y + r * 0.5, r * 0.5, r * 0.5, 0, 0, Math.PI * 2);
    ctx.fill();
  }
}

/** The light a lit bulb throws on the branches, as tree.wgsl draws it. */
function drawThrownLight(ctx, x, y, color) {
  const reach = 24;
  const light = ctx.createRadialGradient(x, y, 0, x, y, reach);
  for (let step = 0; step <= 24; step++) {
    const d = step / 24;
    const near = 1 - d * d;
    const alpha = (0.62 * near * near) / (1 + 8 * d * d);
    light.addColorStop(d, `rgba(${TREE_BULB_COLORS[color].join(", ")}, ${alpha})`);
  }
  ctx.fillStyle = light;
  ctx.fillRect(x - reach, y - reach, 2 * reach, 2 * reach);
}

/**
 * Draws a TreeDesign in the 130 × 200 tree coordinate system (star sits at y = -19).
 * Custom gift boxes (when `treeGifts` is provided) are drawn right after the base and before
 * lights, ornaments, and star, matching the desktop GPU renderer.
 */
export function drawTreeDesign(ctx, atlas, tree, giftsAtlas = null, treeGifts = null) {
  if (!atlas || !tree) return;
  // Base or snowyBase
  if (tree.snow) {
    drawSprite(ctx, atlas, 133, 1, 130, 200, 0, 0);
  } else {
    drawSprite(ctx, atlas, 1, 1, 130, 200, 0, 0);
  }
  if (tree.plain) return;

  // Gifts
  if (treeGifts != null) {
    if (treeGifts.enabled && Array.isArray(treeGifts.items) && treeGifts.items.length > 0) {
      if (giftsAtlas) {
        for (const item of treeGifts.items) {
          const spec = TREE_GIFT_STYLES.find((s) => s.id === item.style);
          if (!spec) continue;
          drawSprite(
            ctx,
            giftsAtlas,
            spec.tile[0],
            spec.tile[1],
            spec.tile[2],
            spec.tile[3],
            item.x - spec.width / 2,
            200 - spec.height
          );
        }
      }
    }
  } else {
    drawSprite(ctx, atlas, 265, 163, 130, 40, 0, 160);
  }

  // Lights wire & bulbs
  if (tree.lights && tree.lights !== "off") {
    drawSprite(ctx, atlas, 265, 1, 130, 160, 0, 0);
    const bulbs = TREE_BULBS.map(([x, y, color]) => [x, y, tree.lights === "warm" ? 0 : color]);
    for (const [x, y, color] of bulbs) drawThrownLight(ctx, x + 8, y + 8.5, color);
    for (const [x, y, color] of bulbs) drawSprite(ctx, atlas, 101 + 18 * color, 225, 16, 16, x, y);
  }

  // Ornaments & foreground overlapping branches
  const ornaments = Array.isArray(tree.ornaments) ? tree.ornaments : [];
  for (let i = 0; i < TREE_SLOTS.length; i++) {
    const id = ornaments[i] | 0;
    if (id <= 0 || id > 12) continue;
    const [sx, sy] = TREE_SLOTS[i];
    if (SMALL_ORNAMENT_SLOTS.has(i)) {
      drawSprite(ctx, atlas, 193 + 16 * (id - 1), 225, 14, 17, sx - 7, sy - 10);
    } else {
      drawSprite(ctx, atlas, 1 + 16 * (id - 1), 204, 14, 17, sx - 7, sy - 10);
    }
    const branchX = 230 + 16 * (i % 7);
    const branchY = 204 + 10 * Math.floor(i / 7);
    drawSprite(ctx, atlas, branchX, branchY, 14, 8, sx - 7, sy - 10);
  }

  // Topper star
  if (tree.star) {
    drawSprite(ctx, atlas, 200, 204, 22, 22, 54, -19);
  }
}

/**
 * Renders a TreeDesign centered inside a canvas (used for TreeSection thumbnail, TreeEditor,
 * and RecipeSummary). Paints synchronously when atlases are already cached to avoid flicker.
 */
export function renderTreeThumbnail(canvas, tree, {
  width,
  height,
  scale,
  winterSky = false,
  dimmed = false,
  treeGifts = null,
  padForGifts = false,
}) {
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  const pixelW = Math.round(width * dpr);
  const pixelH = Math.round(height * dpr);
  if (canvas.width !== pixelW || canvas.height !== pixelH) {
    canvas.width = pixelW;
    canvas.height = pixelH;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  const gen = (canvas._treeRenderGen || 0) + 1;
  canvas._treeRenderGen = gen;

  const needsGifts =
    treeGifts != null &&
    !tree.plain &&
    Boolean(treeGifts.enabled) &&
    Array.isArray(treeGifts.items) &&
    treeGifts.items.length > 0;

  let drawScale = scale;
  if (padForGifts && needsGifts) {
    let maxHalfSpan = 65;
    for (const item of treeGifts.items) {
      const spec = TREE_GIFT_STYLES.find((s) => s.id === item.style);
      if (!spec) continue;
      maxHalfSpan = Math.max(maxHalfSpan, Math.abs(item.x - 65) + spec.width / 2);
    }
    const maxScale = (width - 4) / (maxHalfSpan * 2);
    if (maxScale > 0 && drawScale > maxScale) {
      drawScale = maxScale;
    }
  }

  const paint = (atlas, giftsAtlas) => {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    if (winterSky) {
      drawWinterSky(ctx, width, height);
    }
    const treeW = 130 * drawScale;
    const treeH = 219 * drawScale;
    const ox = (width - treeW) / 2;
    const oy = (height - treeH) / 2;
    ctx.save();
    ctx.globalAlpha = dimmed ? 0.35 : 1;
    ctx.translate(ox, oy);
    ctx.scale(drawScale, drawScale);
    ctx.translate(0, 19);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    drawTreeDesign(ctx, atlas, tree, giftsAtlas, treeGifts);
    ctx.restore();
  };

  const cachedTree = getCachedTreeAtlas();
  const cachedGifts = needsGifts ? getCachedGiftsAtlas() : null;

  if (cachedTree && (!needsGifts || cachedGifts)) {
    paint(cachedTree, cachedGifts);
    return;
  }

  if (cachedTree) {
    paint(cachedTree, null);
  } else {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    if (winterSky) {
      drawWinterSky(ctx, width, height);
    }
  }

  Promise.all([
    loadTreeAtlas(),
    needsGifts ? loadGiftsAtlas().catch(() => null) : Promise.resolve(null),
  ])
    .then(([atlas, giftsAtlas]) => {
      if (canvas._treeRenderGen !== gen) return;
      paint(atlas, giftsAtlas);
    })
    .catch(() => {
      // Atlas missing; keep background intact.
    });
}

function renderOrnamentTile(canvas, ornamentId) {
  const w = 24;
  const hPx = 30;
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(hPx * dpr);

  const paint = (atlas) => {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, hPx);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(
      atlas,
      (1 + 16 * (ornamentId - 1)) * ATLAS_SCALE,
      204 * ATLAS_SCALE,
      14 * ATLAS_SCALE,
      17 * ATLAS_SCALE,
      0,
      0,
      w,
      hPx
    );
  };

  const cached = getCachedTreeAtlas();
  if (cached) {
    paint(cached);
    return;
  }
  loadTreeAtlas().then(paint).catch(() => {});
}

function renderGiftStyleTile(canvas, spec) {
  const size = 24;
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  canvas.width = Math.round(size * dpr);
  canvas.height = Math.round(size * dpr);

  const paint = (giftsAtlas) => {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size, size);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    const maxDim = Math.max(spec.width, spec.height);
    const drawScale = 22 / maxDim;
    const dw = spec.width * drawScale;
    const dh = spec.height * drawScale;
    const dx = (size - dw) / 2;
    const dy = (size - dh) / 2;
    ctx.drawImage(
      giftsAtlas,
      spec.tile[0] * ATLAS_SCALE,
      spec.tile[1] * ATLAS_SCALE,
      spec.tile[2] * ATLAS_SCALE,
      spec.tile[3] * ATLAS_SCALE,
      dx,
      dy,
      dw,
      dh
    );
  };

  const cached = getCachedGiftsAtlas();
  if (cached) {
    paint(cached);
    return;
  }
  loadGiftsAtlas().then(paint).catch(() => {});
}

/**
 * Opens the full interactive TreeEditor modal with Ornaments & Gift Boxes editing modes.
 */
export function openTreeEditorModal(
  initialTree,
  getLatestEnabled,
  onSave,
  {
    initialGifts = null,
    onSaveGifts = null,
    initialMode = "ornaments",
    onRegisterModalUpdater = null,
    getLatestState = null,
  } = {}
) {
  const draft = {
    enabled: Boolean(initialTree.enabled),
    snow: Boolean(initialTree.snow),
    star: Boolean(initialTree.star),
    lights: initialTree.lights || "warm",
    ornaments: Array.isArray(initialTree.ornaments)
      ? initialTree.ornaments.slice(0, 13)
      : Array(13).fill(0),
    plain: Boolean(initialTree.plain),
  };
  while (draft.ornaments.length < 13) draft.ornaments.push(0);

  const snapshotTree = (t) => ({
    snow: Boolean(t.snow),
    star: Boolean(t.star),
    lights: t.lights || "warm",
    ornaments: Array.from({ length: 13 }, (_, i) => (Array.isArray(t.ornaments) ? t.ornaments[i] | 0 : 0)),
    plain: Boolean(t.plain),
  });
  const initialTreeSnapshot = snapshotTree(draft);
  const initialGiftsSnapshot = normalizeTreeGifts(initialGifts);

  let draftGifts = normalizeTreeGifts(initialGifts);
  let mode = initialMode === "gifts" ? "gifts" : "ornaments";
  let selected = 0;
  let selectedGiftIndex = draftGifts.items.length > 0 ? 0 : -1;
  let showSpots = true;
  let layoutSelection = "mine";
  let discardPromptOpen = false;
  let dialogHandle = null;
  let showDiscardBannerFn = () => {};
  let hideDiscardBannerFn = () => {};
  let syncHostStatusFn = () => {};

  const layoutSlots = {
    mine: draft.ornaments.slice(),
    hearth: TREE_PRESET_SLOTS.hearth.slice(),
    frost: TREE_PRESET_SLOTS.frost.slice(),
    candlelight: TREE_PRESET_SLOTS.candlelight.slice(),
  };

  const isTreeDirty = () => {
    const cur = snapshotTree(draft);
    if (
      cur.snow !== initialTreeSnapshot.snow ||
      cur.star !== initialTreeSnapshot.star ||
      cur.lights !== initialTreeSnapshot.lights ||
      cur.plain !== initialTreeSnapshot.plain
    ) {
      return true;
    }
    for (let i = 0; i < 13; i++) {
      if (cur.ornaments[i] !== initialTreeSnapshot.ornaments[i]) return true;
    }
    return false;
  };

  const isGiftsDirty = () => {
    const cur = normalizeTreeGifts(draftGifts);
    if (cur.enabled !== initialGiftsSnapshot.enabled) return true;
    if (cur.items.length !== initialGiftsSnapshot.items.length) return true;
    for (let i = 0; i < cur.items.length; i++) {
      if (
        cur.items[i].style !== initialGiftsSnapshot.items[i].style ||
        cur.items[i].x !== initialGiftsSnapshot.items[i].x
      ) {
        return true;
      }
    }
    return false;
  };

  const isDirty = () => isTreeDirty() || isGiftsDirty();

  // Fits the entire [-32..162] (194 tree units) gift envelope cleanly inside 168px with zero clipping.
  const STAGE_W = 168;
  const STAGE_H = 248;
  const SCALE = 0.84;
  const TREE_OX = (STAGE_W - 130 * SCALE) / 2;
  const TREE_OY = (STAGE_H - 219 * SCALE) / 2;

  const isKeyboardEvent = (e) => Boolean(e && (e.type === "keydown" || e.detail === 0));

  // Warm the Gifts atlas immediately so switching into Gifts mode renders instantaneously.
  loadGiftsAtlas().catch(() => null);

  let unregisterHostSync = null;
  if (typeof onRegisterModalUpdater === "function") {
    unregisterHostSync = onRegisterModalUpdater(() => syncHostStatusFn());
  } else if (typeof getLatestState === "function") {
    unregisterHostSync = onHostMessage((msg) => {
      if (msg && (msg.type === "connection" || msg.type === "agent_message")) {
        syncHostStatusFn();
      }
    });
  }

  openDialog({
    rebuildOnLanguageChange: true,
    className: "tree-editor-dialog",
    backdropClassName: "tree-editor-backdrop",
    focusContainerOnPointer: true,
    canClose: () => {
      if (!isDirty() || discardPromptOpen) {
        return true;
      }
      showDiscardBannerFn();
      return false;
    },
    onKeyDownExtra: (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        if (!isDirty() || discardPromptOpen) {
          if (dialogHandle) dialogHandle.close();
        } else {
          showDiscardBannerFn();
        }
        return true;
      }
      return false;
    },
    onCleanup: () => {
      if (unregisterHostSync) {
        unregisterHostSync();
        unregisterHostSync = null;
      }
    },
    renderContent(dialog, handle) {
      dialog.setAttribute("aria-label", tr("Decorate Your Tree"));
      dialogHandle = handle;
      const container = h("div", { className: "modal-scroll" });

      const keepEditingBtn = createButton(tr("Keep Editing"), {
        compact: true,
        focusId: "tree-keep-editing",
        onClick: () => {
          hideDiscardBannerFn();
          (saveBtn.disabled ? cancelBtn : saveBtn).focus({ preventScroll: true });
        },
      });

      const discardBtn = createButton(tr("Discard"), {
        compact: true,
        destructive: true,
        focusId: "tree-discard",
        onClick: () => handle.close(),
      });

      const discardBannerEl = h(
        "div",
        { className: "tree-discard-banner", role: "alert", hidden: !discardPromptOpen },
        h("span", { className: "tree-discard-text", text: tr("Discard changes?") }),
        h("div", { className: "row-actions" }, keepEditingBtn, discardBtn)
      );

      const reconnectNoticeEl = createNote(tr("Reconnecting to Mistle…"), "tree-reconnect-notice");
      reconnectNoticeEl.setAttribute("role", "status");
      reconnectNoticeEl.hidden = true;

      const cancelBtn = createButton(tr("Cancel"), {
        focusId: "tree-cancel",
        onClick: () => handle.close(),
      });

      const saveBtn = createButton(tr("Save"), {
        primary: true,
        focusId: "tree-save",
        title: tr("Save this design for all enabled displays."),
        onClick: () => {
          if (getLatestState && !getLatestState()) return;
          const latestState = getLatestState ? getLatestState() : null;
          const latestEnabled =
            latestState && latestState.tree
              ? Boolean(latestState.tree.enabled)
              : getLatestEnabled
                ? Boolean(getLatestEnabled())
                : draft.enabled;
          if (isTreeDirty() && onSave) {
            onSave({
              enabled: latestEnabled,
              snow: draft.snow,
              star: draft.star,
              lights: draft.lights,
              light_mode: (latestState?.tree ?? initialTree).light_mode,
              ornaments: draft.ornaments.slice(),
              plain: draft.plain,
            });
          }
          if (isGiftsDirty() && onSaveGifts) {
            onSaveGifts(normalizeTreeGifts(draftGifts));
          }
          handle.close();
        },
      });

      showDiscardBannerFn = () => {
        discardPromptOpen = true;
        discardBannerEl.hidden = false;
        announceStatus(tr("Discard unsaved changes? Press Escape again to discard."));
        keepEditingBtn.focus({ preventScroll: true });
      };

      hideDiscardBannerFn = () => {
        if (!discardPromptOpen) return;
        discardPromptOpen = false;
        discardBannerEl.hidden = true;
      };

      const footer = h(
        "div",
        { className: "modal-footer" },
        discardBannerEl,
        reconnectNoticeEl,
        h("div", { className: "modal-actions" }, cancelBtn, saveBtn)
      );
      dialog.appendChild(container);
      dialog.appendChild(footer);

      const stageCanvas = h("canvas", {
        className: "tree-editor-canvas",
        "aria-hidden": "true",
      });

      const redrawTree = () => {
        renderTreeThumbnail(stageCanvas, draft, {
          width: STAGE_W,
          height: STAGE_H,
          scale: SCALE,
          winterSky: true,
          treeGifts: draftGifts,
        });
      };

      // --- Persistent Ornaments Slot Layer (13 spots built once) ---
      const slotLayer = h("div", { className: "tree-slot-layer" });
      const spotButtons = [];
      const spotPluses = [];

      TREE_SLOTS.forEach(([sx, sy], idx) => {
        const left = TREE_OX + sx * SCALE;
        const top = TREE_OY + (sy + 19) * SCALE;
        const plusEl = h(
          "span",
          { className: "tree-slot-plus", "aria-hidden": "true" },
          plusSvg(10)
        );
        const spotBtn = h(
          "button",
          {
            type: "button",
            className: "tree-slot-btn",
            tabIndex: idx === selected ? 0 : -1,
            style: { left: `${left}px`, top: `${top}px` },
            dataset: { focusId: `tree-slot:${idx}` },
            onClick: () => {
              selected = idx;
              syncOrnamentsState();
            },
            onKeyDown: (e) => {
              let nextIdx = null;
              if (e.key === "ArrowRight" || e.key === "ArrowDown") {
                nextIdx = (idx + 1) % TREE_SLOTS.length;
              } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
                nextIdx = (idx - 1 + TREE_SLOTS.length) % TREE_SLOTS.length;
              } else if (e.key === "Home") {
                nextIdx = 0;
              } else if (e.key === "End") {
                nextIdx = TREE_SLOTS.length - 1;
              }
              if (nextIdx !== null) {
                e.preventDefault();
                selected = nextIdx;
                syncOrnamentsState();
                spotButtons[selected].focus({ preventScroll: true });
              }
            },
          },
          plusEl
        );
        spotButtons.push(spotBtn);
        spotPluses.push(plusEl);
        slotLayer.appendChild(spotBtn);
      });

      // --- Interactive Gift Handles Layer on Stage ---
      const giftLayer = h("div", { className: "tree-gift-layer" });
      let giftHandleEls = [];

      // --- Guides Eye Button Wrapper ---
      const guidesBtnWrap = h("div");

      const stage = h(
        "div",
        { className: "tree-editor-stage" },
        stageCanvas,
        slotLayer,
        giftLayer,
        guidesBtnWrap
      );

      // --- Persistent Ornament Palette (12 tiles rendered ONCE) ---
      const spotStatusEl = h("p", { className: "note tree-spot-status" });
      const paletteEl = h("div", {
        className: "tree-palette",
        role: "group",
        "aria-label": tr("Ornaments"),
      });
      const ornamentButtons = [];

      for (let id = 1; id <= 12; id++) {
        const tileCanvas = h("canvas", { "aria-hidden": "true" });
        renderOrnamentTile(tileCanvas, id);
        const ornBtn = h(
          "button",
          {
            type: "button",
            className: "ornament-btn",
            dataset: { focusId: `tree-orn:${id}` },
            onClick: () => {
              if (draft.plain) return;
              if (draft.ornaments[selected] === id) {
                draft.ornaments[selected] = 0;
              } else {
                draft.ornaments[selected] = id;
              }
              layoutSlots[layoutSelection] = draft.ornaments.slice();
              hideDiscardBannerFn();
              redrawTree();
              syncOrnamentsState();
            },
          },
          tileCanvas
        );
        ornamentButtons.push(ornBtn);
        paletteEl.appendChild(ornBtn);
      }

      const removeOrnBtn = createButton(tr("Remove"), {
        compact: true,
        title: tr("Remove the selected ornament."),
        focusId: "tree-remove",
        onClick: () => {
          if (draft.plain) return;
          const wasFocused = document.activeElement === removeOrnBtn;
          draft.ornaments[selected] = 0;
          layoutSlots[layoutSelection] = draft.ornaments.slice();
          hideDiscardBannerFn();
          redrawTree();
          syncOrnamentsState();
          if (wasFocused && removeOrnBtn.disabled && spotButtons[selected]) {
            spotButtons[selected].focus({ preventScroll: true });
          }
        },
      });

      const clearOrnBtn = createButton(tr("Clear All"), {
        compact: true,
        title: tr("Remove all ornaments from the tree."),
        focusId: "tree-clear",
        onClick: () => {
          if (draft.plain) return;
          const wasFocused = document.activeElement === clearOrnBtn;
          draft.ornaments = Array(13).fill(0);
          layoutSlots[layoutSelection] = draft.ornaments.slice();
          hideDiscardBannerFn();
          redrawTree();
          syncOrnamentsState();
          if (wasFocused && clearOrnBtn.disabled && spotButtons[selected]) {
            spotButtons[selected].focus({ preventScroll: true });
          }
        },
      });

      const togglesPairWrap = h("div", { className: "tree-toggles-pair top-rule-tight" });
      const lightsWrap = h("div");

      const ornamentsPanel = h(
        "div",
        { className: "col tree-ornaments-panel" },
        spotStatusEl,
        paletteEl,
        h("div", { className: "row-wrap" }, removeOrnBtn, clearOrnBtn),
        togglesPairWrap,
        h(
          "div",
          { className: "col", style: { gap: "6px" } },
          h("span", { className: "subheading", text: tr("Lights") }),
          lightsWrap
        )
      );

      // --- Persistent Gifts Panel & Style Picker (3 tiles rendered ONCE) ---
      const showGiftsWrap = h("div");

      const giftMinusBtn = createButton(null, {
        compact: true,
        className: "icon-only",
        ariaLabel: tr("Remove a gift box"),
        title: tr("Remove the selected gift box."),
        focusId: "tree-gifts-minus",
        icon: minusSvg(12),
        onClick: () => {
          if (draft.plain || !draftGifts.enabled || draftGifts.items.length === 0) return;
          const wasFocused = document.activeElement === giftMinusBtn;
          const idx =
            selectedGiftIndex >= 0 && selectedGiftIndex < draftGifts.items.length
              ? selectedGiftIndex
              : draftGifts.items.length - 1;
          draftGifts.items.splice(idx, 1);
          selectedGiftIndex =
            draftGifts.items.length === 0
              ? -1
              : Math.min(idx, draftGifts.items.length - 1);
          hideDiscardBannerFn();
          redrawTree();
          syncGiftsUI();
          if (wasFocused && giftMinusBtn.disabled) {
            giftPlusBtn.focus({ preventScroll: true });
          }
        },
      });

      const giftCountVal = h("span", { className: "tree-gifts-count-val tabular" });

      const giftPlusBtn = createButton(null, {
        compact: true,
        className: "icon-only",
        ariaLabel: tr("Add a gift box"),
        title: tr("Add a gift box under the tree."),
        focusId: "tree-gifts-plus",
        icon: plusSvg(12),
        onClick: () => {
          if (draft.plain || draftGifts.items.length >= MAX_TREE_GIFTS) return;
          const lastItem = draftGifts.items[draftGifts.items.length - 1];
          const nextStyle = lastItem ? (lastItem.style % 3) + 1 : 1;
          const nextX = pickNextGiftSlot(draftGifts.items);
          draftGifts.enabled = true;
          draftGifts.items.push({ style: nextStyle, x: nextX });
          selectedGiftIndex = draftGifts.items.length - 1;
          hideDiscardBannerFn();
          redrawTree();
          syncAll();
        },
      });

      const giftResetBtn = createButton(tr("Reset"), {
        compact: true,
        focusId: "tree-gifts-reset",
        title: tr("Restore the classic three gift boxes."),
        onClick: () => {
          if (draft.plain) return;
          draftGifts = normalizeTreeGifts(DEFAULT_TREE_GIFTS);
          selectedGiftIndex = draftGifts.items.length > 0 ? 0 : -1;
          hideDiscardBannerFn();
          redrawTree();
          syncAll();
        },
      });

      const giftCountRow = h(
        "div",
        { className: "tree-gifts-count-row top-rule-tight" },
        h(
          "div",
          { className: "tree-gifts-stepper" },
          giftMinusBtn,
          giftCountVal,
          giftPlusBtn
        ),
        giftResetBtn
      );

      const giftsStatusNote = h("p", { className: "note tree-gifts-empty-note" });
      const selectedGiftLabel = h("p", { className: "note tree-gift-selected-label" });

      const giftStylePickerEl = h("div", {
        className: "tree-gift-styles",
        role: "radiogroup",
        "aria-label": tr("Gift style"),
      });
      const giftStyleButtons = [];

      for (let styleIdx = 0; styleIdx < TREE_GIFT_STYLES.length; styleIdx++) {
        const spec = TREE_GIFT_STYLES[styleIdx];
        const tileCanvas = h("canvas", {
          className: "tree-gift-style-canvas",
          "aria-hidden": "true",
        });
        renderGiftStyleTile(tileCanvas, spec);
        const selectStyle = (nextSpec) => {
          const gift = getSelectedGift();
          if (!gift || draft.plain || !draftGifts.enabled) return;
          if (gift.style === nextSpec.id) return;
          gift.style = nextSpec.id;
          hideDiscardBannerFn();
          redrawTree();
          rebuildGiftHandles();
          syncSelectedGiftControls();
        };
        const btn = h(
          "button",
          {
            type: "button",
            role: "radio",
            className: "tree-gift-style-btn",
            "aria-label": tr(spec.name),
            title: tr(spec.name),
            dataset: { focusId: `tree-gift-style:${spec.id}` },
            onClick: () => selectStyle(spec),
            onKeyDown: (e) => {
              let nextIdx = null;
              if (e.key === "ArrowRight" || e.key === "ArrowDown") {
                nextIdx = (styleIdx + 1) % TREE_GIFT_STYLES.length;
              } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
                nextIdx = (styleIdx - 1 + TREE_GIFT_STYLES.length) % TREE_GIFT_STYLES.length;
              } else if (e.key === "Home") {
                nextIdx = 0;
              } else if (e.key === "End") {
                nextIdx = TREE_GIFT_STYLES.length - 1;
              }
              if (nextIdx !== null) {
                e.preventDefault();
                selectStyle(TREE_GIFT_STYLES[nextIdx]);
                giftStyleButtons[nextIdx].btn.focus({ preventScroll: true });
              }
            },
          },
          tileCanvas,
          h("span", { text: tr(spec.shortName) })
        );
        giftStyleButtons.push({ id: spec.id, btn });
        giftStylePickerEl.appendChild(btn);
      }

      const giftPosVal = h("span", { className: "note tabular tree-gift-pos-val" });

      const nudgeGift = (delta) => {
        const gift = getSelectedGift();
        if (!gift || draft.plain || !draftGifts.enabled) return;
        const nextX = clampGiftX(gift.x + delta, true);
        if (nextX === gift.x) return;
        gift.x = nextX;
        hideDiscardBannerFn();
        updateGiftHandlePosition(selectedGiftIndex);
        syncSelectedGiftPosition();
        redrawTree();
      };

      const giftNudgeLeftBtn = createButton(null, {
        compact: true,
        className: "icon-only",
        ariaLabel: tr("Move gift left"),
        title: tr("Move gift left."),
        focusId: "tree-gift-left",
        icon: chevronLeftSvg(14),
        onClick: () => nudgeGift(-4),
      });

      const giftPosSlider = h("input", {
        type: "range",
        className: "slider-input tree-gift-slider",
        min: MIN_TREE_GIFT_X,
        max: MAX_TREE_GIFT_X,
        step: "0.5",
        "aria-label": tr("Gift position"),
        dataset: { focusId: "tree-gift-slider" },
        onInput: (e) => {
          const gift = getSelectedGift();
          if (!gift || draft.plain || !draftGifts.enabled) return;
          const nextX = clampGiftX(Number(e.target.value), true);
          gift.x = nextX;
          hideDiscardBannerFn();
          updateGiftHandlePosition(selectedGiftIndex);
          syncSelectedGiftPosition(true);
          redrawTree();
        },
      });

      const giftNudgeRightBtn = createButton(null, {
        compact: true,
        className: "icon-only",
        ariaLabel: tr("Move gift right"),
        title: tr("Move gift right."),
        focusId: "tree-gift-right",
        icon: chevronRightSvg(14),
        onClick: () => nudgeGift(4),
      });

      const sendBackBtn = createButton(tr("Back"), {
        compact: true,
        ariaLabel: tr("Send Back"),
        focusId: "tree-gift-back",
        title: tr("Move this gift behind the one before it."),
        onClick: () => {
          if (draft.plain || !draftGifts.enabled || selectedGiftIndex <= 0) return;
          const wasFocused = document.activeElement === sendBackBtn;
          const idx = selectedGiftIndex;
          const tmp = draftGifts.items[idx - 1];
          draftGifts.items[idx - 1] = draftGifts.items[idx];
          draftGifts.items[idx] = tmp;
          selectedGiftIndex = idx - 1;
          hideDiscardBannerFn();
          redrawTree();
          syncGiftsUI();
          if (wasFocused && sendBackBtn.disabled && !bringForwardBtn.disabled) {
            bringForwardBtn.focus({ preventScroll: true });
          }
        },
      });

      const bringForwardBtn = createButton(tr("Forward"), {
        compact: true,
        ariaLabel: tr("Bring Forward"),
        focusId: "tree-gift-forward",
        title: tr("Move this gift in front of the next one."),
        onClick: () => {
          if (
            draft.plain ||
            !draftGifts.enabled ||
            selectedGiftIndex < 0 ||
            selectedGiftIndex >= draftGifts.items.length - 1
          ) {
            return;
          }
          const wasFocused = document.activeElement === bringForwardBtn;
          const idx = selectedGiftIndex;
          const tmp = draftGifts.items[idx + 1];
          draftGifts.items[idx + 1] = draftGifts.items[idx];
          draftGifts.items[idx] = tmp;
          selectedGiftIndex = idx + 1;
          hideDiscardBannerFn();
          redrawTree();
          syncGiftsUI();
          if (wasFocused && bringForwardBtn.disabled && !sendBackBtn.disabled) {
            sendBackBtn.focus({ preventScroll: true });
          }
        },
      });

      const removeGiftBtn = createButton(tr("Remove"), {
        compact: true,
        destructive: true,
        ariaLabel: tr("Remove Gift"),
        focusId: "tree-gift-remove",
        title: tr("Remove the selected gift box."),
        onClick: () => {
          if (
            draft.plain ||
            selectedGiftIndex < 0 ||
            selectedGiftIndex >= draftGifts.items.length
          ) {
            return;
          }
          const wasFocused = document.activeElement === removeGiftBtn;
          const idx = selectedGiftIndex;
          draftGifts.items.splice(idx, 1);
          selectedGiftIndex =
            draftGifts.items.length === 0
              ? -1
              : Math.min(idx, draftGifts.items.length - 1);
          hideDiscardBannerFn();
          redrawTree();
          syncGiftsUI();
          if (wasFocused && (selectedGiftPanel.hidden || removeGiftBtn.disabled)) {
            giftPlusBtn.focus({ preventScroll: true });
          }
        },
      });

      const selectedGiftPanel = h(
        "div",
        { className: "col tree-gift-editor" },
        selectedGiftLabel,
        h(
          "div",
          { className: "col tree-gift-styles-group" },
          h("span", { className: "subheading", text: tr("Style") }),
          giftStylePickerEl
        ),
        h(
          "div",
          { className: "col tree-gift-pos-block" },
          h(
            "div",
            { className: "row" },
            h("span", { className: "subheading", text: tr("Position") }),
            giftPosVal
          ),
          h(
            "div",
            { className: "tree-gift-pos-row" },
            giftNudgeLeftBtn,
            giftPosSlider,
            giftNudgeRightBtn
          )
        ),
        h(
          "div",
          { className: "tree-gift-order-row" },
          sendBackBtn,
          bringForwardBtn,
          removeGiftBtn
        )
      );

      const giftsPanel = h(
        "div",
        { className: "col tree-gifts-panel" },
        showGiftsWrap,
        giftCountRow,
        giftsStatusNote,
        selectedGiftPanel
      );

      // --- Right-hand Controls Column ---
      const plainSwitchWrap = h("div");
      const modeSwitcherWrap = h("div", { className: "tree-mode-switcher" });
      const plainNoticeEl = createNote(
        tr("Turn off Plain Tree to customize ornaments, lights, and gift boxes."),
        "tree-plain-notice"
      );

      const controlsCol = h(
        "div",
        { className: "col tree-editor-controls" },
        createHeading(tr("Decorate Your Tree")),
        plainSwitchWrap,
        modeSwitcherWrap,
        plainNoticeEl,
        ornamentsPanel,
        giftsPanel
      );

      const presetsBarWrap = h("div", { className: "tree-presets-wrap" });
      const giftsStageHintEl = createNote(
        tr("Drag gift boxes directly on the tree, or fine-tune with the slider."),
        "tree-gifts-hint"
      );
      const hiddenTreeNoteEl = createNote(tr("Turn on Show Tree to see your design on the desktop."));

      container.appendChild(h("div", { className: "tree-editor-grid" }, stage, controlsCol));
      container.appendChild(presetsBarWrap);
      container.appendChild(giftsStageHintEl);
      container.appendChild(hiddenTreeNoteEl);

      syncHostStatusFn = () => {
        const latestState = getLatestState ? getLatestState() : null;
        const disconnected = Boolean(getLatestState && !latestState);
        const latestEnabled =
          latestState && latestState.tree
            ? Boolean(latestState.tree.enabled)
            : getLatestEnabled
              ? Boolean(getLatestEnabled())
              : draft.enabled;
        hiddenTreeNoteEl.hidden = disconnected || latestEnabled;
        reconnectNoticeEl.hidden = !disconnected;
        saveBtn.disabled = disconnected;
      };

      function getSelectedGift() {
        if (selectedGiftIndex < 0 || selectedGiftIndex >= draftGifts.items.length) {
          return null;
        }
        return draftGifts.items[selectedGiftIndex];
      }

      function updateGiftHandlePosition(idx) {
        const handleEl = giftHandleEls[idx];
        const gift = draftGifts.items[idx];
        if (!handleEl || !gift) return;
        const spec = giftStyleSpec(gift.style);
        const left = TREE_OX + (gift.x - spec.width / 2) * SCALE;
        const top = TREE_OY + (200 - spec.height + 19) * SCALE;
        handleEl.style.left = `${left}px`;
        handleEl.style.top = `${top}px`;
        handleEl.style.width = `${spec.width * SCALE}px`;
        handleEl.style.height = `${spec.height * SCALE}px`;
      }

      function syncGiftHandleSelection() {
        for (let i = 0; i < giftHandleEls.length; i++) {
          const isSel = i === selectedGiftIndex;
          giftHandleEls[i].classList.toggle("selected", isSel);
          giftHandleEls[i].setAttribute("aria-pressed", String(isSel));
        }
      }

      function rebuildGiftHandles() {
        clear(giftLayer);
        giftHandleEls = [];
        const showHandles =
          mode === "gifts" &&
          !draft.plain &&
          draftGifts.enabled &&
          draftGifts.items.length > 0;
        giftLayer.hidden = !showHandles;
        if (!showHandles) return;

        draftGifts.items.forEach((gift, idx) => {
          const spec = giftStyleSpec(gift.style);
          const left = TREE_OX + (gift.x - spec.width / 2) * SCALE;
          const top = TREE_OY + (200 - spec.height + 19) * SCALE;
          const isSelected = idx === selectedGiftIndex;

          let dragging = false;
          let activePointerId = null;
          let startClientX = 0;
          let startGiftX = gift.x;

          const endDrag = (e) => {
            if (!dragging) return;
            if (e && e.pointerId != null && activePointerId !== null && e.pointerId !== activePointerId) {
              return;
            }
            const pid = activePointerId;
            dragging = false;
            activePointerId = null;
            handleEl.classList.remove("dragging");
            if (pid !== null && (!e || e.type !== "lostpointercapture")) {
              try {
                handleEl.releasePointerCapture(pid);
              } catch {
                // Ignore release errors.
              }
            }
          };

          const handleEl = h("button", {
            type: "button",
            className: isSelected ? "tree-gift-handle selected" : "tree-gift-handle",
            style: {
              left: `${left}px`,
              top: `${top}px`,
              width: `${spec.width * SCALE}px`,
              height: `${spec.height * SCALE}px`,
              zIndex: String(idx + 1),
            },
            "aria-label": tr("Gift {0} of {1}, {2}. Drag or use arrow keys to move.", idx + 1, draftGifts.items.length, tr(spec.name)),
            "aria-pressed": String(isSelected),
            title: tr("Gift {0}: {1} (drag to move)", idx + 1, tr(spec.name)),
            dataset: { focusId: `tree-gift-handle:${idx}` },
            onPointerDown: (e) => {
              if (e.pointerType === "mouse" && e.button !== 0) return;
              e.preventDefault();
              selectedGiftIndex = idx;
              syncGiftHandleSelection();
              syncSelectedGiftControls();
              handleEl.focus({ preventScroll: true });
              dragging = true;
              activePointerId = e.pointerId;
              startClientX = e.clientX;
              startGiftX = draftGifts.items[idx].x;
              handleEl.classList.add("dragging");
              try {
                handleEl.setPointerCapture(e.pointerId);
              } catch {
                // Ignore synthetic or unsupported pointer capture.
              }
            },
            onPointerMove: (e) => {
              if (!dragging || e.pointerId !== activePointerId) return;
              if (e.pointerType === "mouse" && (e.buttons & 1) === 0) {
                endDrag(e);
                return;
              }
              const currentGift = draftGifts.items[idx];
              if (!currentGift) {
                endDrag(e);
                return;
              }
              const dxTree = (e.clientX - startClientX) / SCALE;
              const nextX = clampGiftX(startGiftX + dxTree, true);
              if (nextX !== currentGift.x) {
                currentGift.x = nextX;
                hideDiscardBannerFn();
                updateGiftHandlePosition(idx);
                syncSelectedGiftPosition();
                redrawTree();
              }
            },
            onPointerUp: endDrag,
            onPointerCancel: endDrag,
            onLostPointerCapture: endDrag,
            onClick: () => {
              if (selectedGiftIndex !== idx) {
                selectedGiftIndex = idx;
                syncGiftHandleSelection();
                syncSelectedGiftControls();
              }
            },
            onKeyDown: (e) => {
              if (e.key === "ArrowLeft") {
                e.preventDefault();
                if (selectedGiftIndex !== idx) {
                  selectedGiftIndex = idx;
                  syncGiftHandleSelection();
                  syncSelectedGiftControls();
                }
                nudgeGift(e.shiftKey ? -6 : -2);
              } else if (e.key === "ArrowRight") {
                e.preventDefault();
                if (selectedGiftIndex !== idx) {
                  selectedGiftIndex = idx;
                  syncGiftHandleSelection();
                  syncSelectedGiftControls();
                }
                nudgeGift(e.shiftKey ? 6 : 2);
              } else if (e.key === "Delete" || e.key === "Backspace") {
                e.preventDefault();
                draftGifts.items.splice(idx, 1);
                selectedGiftIndex =
                  draftGifts.items.length === 0
                    ? -1
                    : Math.min(idx, draftGifts.items.length - 1);
                hideDiscardBannerFn();
                redrawTree();
                syncGiftsUI();
                if (selectedGiftIndex >= 0 && giftHandleEls[selectedGiftIndex]) {
                  giftHandleEls[selectedGiftIndex].focus({ preventScroll: true });
                } else {
                  giftPlusBtn.focus({ preventScroll: true });
                }
              }
            },
          });

          giftHandleEls.push(handleEl);
          giftLayer.appendChild(handleEl);
        });
      }

      function syncSelectedGiftPosition(fromSlider = false) {
        const gift = getSelectedGift();
        if (!gift) return;
        const pct = giftPositionPercent(gift.x);
        if (!fromSlider) {
          giftPosSlider.value = String(gift.x);
        }
        giftPosSlider.setAttribute("aria-valuetext", tr("{0}% across tree base", pct));
        giftPosVal.textContent = tr("{0}%", pct);
        giftNudgeLeftBtn.disabled = draft.plain || !draftGifts.enabled || gift.x <= MIN_TREE_GIFT_X;
        giftNudgeRightBtn.disabled = draft.plain || !draftGifts.enabled || gift.x >= MAX_TREE_GIFT_X;
      }

      function syncSelectedGiftControls() {
        const count = draftGifts.items.length;
        if (count === 0) {
          selectedGiftIndex = -1;
        } else if (selectedGiftIndex < 0 || selectedGiftIndex >= count) {
          selectedGiftIndex = 0;
        }

        const gift = getSelectedGift();
        const visible = mode === "gifts" && !draft.plain && draftGifts.enabled && gift != null;
        selectedGiftPanel.hidden = !visible;
        if (!visible) return;

        const spec = giftStyleSpec(gift.style);
        selectedGiftLabel.textContent = tr("Gift {0} of {1}: {2}", selectedGiftIndex + 1, count, tr(spec.name));

        for (const entry of giftStyleButtons) {
          const active = entry.id === gift.style;
          entry.btn.classList.toggle("active", active);
          entry.btn.setAttribute("aria-checked", String(active));
          entry.btn.tabIndex = active ? 0 : -1;
          entry.btn.disabled = draft.plain || !draftGifts.enabled;
        }

        giftPosSlider.disabled = draft.plain || !draftGifts.enabled;
        syncSelectedGiftPosition();

        sendBackBtn.disabled = draft.plain || !draftGifts.enabled || selectedGiftIndex <= 0;
        bringForwardBtn.disabled =
          draft.plain || !draftGifts.enabled || selectedGiftIndex >= count - 1;
        removeGiftBtn.disabled = draft.plain;
      }

      function syncGiftsUI() {
        const count = draftGifts.items.length;
        giftCountVal.textContent = tr("{0} of {1}", count, MAX_TREE_GIFTS);
        giftMinusBtn.disabled = draft.plain || !draftGifts.enabled || count === 0;
        giftPlusBtn.disabled = draft.plain || count >= MAX_TREE_GIFTS;
        giftResetBtn.disabled = draft.plain;

        if (draft.plain) {
          giftsStatusNote.hidden = true;
        } else if (!draftGifts.enabled) {
          giftsStatusNote.hidden = false;
          giftsStatusNote.textContent =
            count > 0
              ? count === 1
                ? tr("Gifts are turned off. Your 1 gift returns when you turn Show Gifts back on.")
                : tr("Gifts are turned off. Your {0} gifts return when you turn Show Gifts back on.", count)
              : tr("Gifts are turned off. Turn on Show Gifts or press + to add gift boxes.");
        } else if (count === 0) {
          giftsStatusNote.hidden = false;
          giftsStatusNote.textContent =
            tr("No gift boxes yet. Press + to place one under the tree, or Reset for the classic trio.");
        } else {
          giftsStatusNote.hidden = true;
        }

        giftsStageHintEl.hidden = !(
          mode === "gifts" &&
          !draft.plain &&
          draftGifts.enabled &&
          count > 0
        );

        rebuildGiftHandles();
        syncSelectedGiftControls();
      }

      function syncOrnamentsState() {
        const showSlotLayer = mode === "ornaments" && !draft.plain;
        slotLayer.hidden = !showSlotLayer;

        const currentId = draft.ornaments[selected] | 0;
        const currentName = tr(TREE_ORNAMENT_NAMES[currentId] || TREE_ORNAMENT_NAMES[0]);
        spotStatusEl.hidden = draft.plain;
        spotStatusEl.textContent = tr("Spot {0} of {1}: {2}", selected + 1, TREE_SLOTS.length, currentName);

        for (let idx = 0; idx < TREE_SLOTS.length; idx++) {
          const id = draft.ornaments[idx] | 0;
          const isSelected = selected === idx;
          const spotBtn = spotButtons[idx];
          const showPlus = id === 0 && showSpots;
          spotBtn.tabIndex = isSelected ? 0 : -1;
          // Keep the selected spot highlight visible even when empty guides are hidden after a preset!
          spotBtn.classList.toggle("selected-guide", isSelected);
          spotBtn.setAttribute(
            "aria-label",
            tr("Spot {0} of {1}, {2}", idx + 1, TREE_SLOTS.length, tr(TREE_ORNAMENT_NAMES[id]))
          );
          spotBtn.setAttribute("aria-pressed", String(isSelected));
          spotBtn.title = tr("Spot {0}: {1}", idx + 1, tr(TREE_ORNAMENT_NAMES[id]));
          spotPluses[idx].hidden = !showPlus;
        }

        paletteEl.classList.toggle("disabled", draft.plain);
        for (let id = 1; id <= 12; id++) {
          const btn = ornamentButtons[id - 1];
          const active = currentId === id;
          btn.classList.toggle("active", active);
          btn.disabled = draft.plain;
          btn.setAttribute("aria-pressed", String(active));
          btn.setAttribute(
            "aria-label",
            active
              ? tr("{0}, placed at spot {1}. Activate to remove.", tr(TREE_ORNAMENT_NAMES[id]), selected + 1)
              : tr("{0}, place at spot {1}", tr(TREE_ORNAMENT_NAMES[id]), selected + 1)
          );
          btn.title = active
            ? tr("Remove {0} from spot {1}.", lower(tr(TREE_ORNAMENT_NAMES[id])), selected + 1)
            : tr("Place {0} at spot {1}.", lower(tr(TREE_ORNAMENT_NAMES[id])), selected + 1);
        }

        const hasAnyOrnament = draft.ornaments.some((v) => v !== 0);
        removeOrnBtn.disabled = draft.plain || currentId === 0;
        clearOrnBtn.disabled = draft.plain || !hasAnyOrnament;
      }

      function syncAll(preferredFocusId = null) {
        preserveDialogFocus(
          dialog,
          () => {
            plainNoticeEl.hidden = !draft.plain;
            ornamentsPanel.hidden = mode !== "ornaments";
            giftsPanel.hidden = mode !== "gifts";
            presetsBarWrap.hidden = mode !== "ornaments";

            // Plain Tree switch
            clear(plainSwitchWrap);
            plainSwitchWrap.appendChild(
              createSwitch({
                label: tr("Plain Tree"),
                checked: draft.plain,
                focusId: "tree-plain",
                onChange: (next) => {
                  draft.plain = next;
                  hideDiscardBannerFn();
                  redrawTree();
                  syncAll();
                },
              })
            );

            // Ornaments | Gifts mode switcher
            clear(modeSwitcherWrap);
            modeSwitcherWrap.appendChild(
              createSegments({
                label: tr("Tree editing section"),
                choices: EDITOR_MODES,
                value: mode,
                focusPrefix: "tree-mode",
                onChange: (next, e) => {
                  mode = next;
                  if (mode === "gifts" && draftGifts.items.length > 0 && selectedGiftIndex < 0) {
                    selectedGiftIndex = 0;
                  }
                  syncAll(isKeyboardEvent(e) ? `tree-mode:${next}` : null);
                },
              })
            );

            // Guides toggle button on stage (only in Ornaments mode when not plain)
            clear(guidesBtnWrap);
            if (mode === "ornaments" && !draft.plain) {
              guidesBtnWrap.appendChild(
                h(
                  "button",
                  {
                    type: "button",
                    className: "tree-guides-btn",
                    "aria-label": showSpots ? tr("Hide Ornament Guides") : tr("Show Ornament Guides"),
                    "aria-pressed": String(showSpots),
                    title: showSpots ? tr("Hide Ornament Guides") : tr("Show Ornament Guides"),
                    dataset: { focusId: "tree-guides" },
                    onClick: () => {
                      showSpots = !showSpots;
                      syncAll();
                    },
                  },
                  guidesEyeSvg(15, showSpots)
                )
              );
            }

            // Star & Snow switches
            clear(togglesPairWrap);
            togglesPairWrap.appendChild(
              createSwitch({
                label: tr("Star"),
                checked: draft.star,
                disabled: draft.plain,
                title: tr("Top the tree with a star."),
                focusId: "tree-star",
                onChange: (next) => {
                  draft.star = next;
                  hideDiscardBannerFn();
                  redrawTree();
                  syncAll();
                },
              })
            );
            togglesPairWrap.appendChild(
              createSwitch({
                label: tr("Snow"),
                checked: draft.snow,
                title: tr("Cover the branches with snow."),
                focusId: "tree-snow",
                onChange: (next) => {
                  draft.snow = next;
                  hideDiscardBannerFn();
                  redrawTree();
                  syncAll();
                },
              })
            );

            // Lights segments
            clear(lightsWrap);
            lightsWrap.appendChild(
              createSegments({
                label: tr("Lights"),
                choices: TREE_LIGHTS,
                value: draft.lights,
                disabled: draft.plain,
                focusPrefix: "tree-lights",
                title: tr("Choose warm or colorful lights, or turn them off."),
                onChange: (next, e) => {
                  draft.lights = next;
                  hideDiscardBannerFn();
                  redrawTree();
                  syncAll(isKeyboardEvent(e) ? `tree-lights:${next}` : null);
                },
              })
            );

            // Show Gifts switch
            clear(showGiftsWrap);
            showGiftsWrap.appendChild(
              createSwitch({
                label: tr("Show Gifts"),
                checked: Boolean(draftGifts.enabled),
                disabled: draft.plain,
                focusId: "tree-gifts-show",
                title: tr("Show or hide all gift boxes beneath the tree without losing their layout."),
                onChange: (next) => {
                  draftGifts.enabled = next;
                  if (next && draftGifts.items.length > 0 && selectedGiftIndex < 0) {
                    selectedGiftIndex = 0;
                  }
                  hideDiscardBannerFn();
                  redrawTree();
                  syncAll();
                },
              })
            );

            // Presets bar (Ornaments mode)
            clear(presetsBarWrap);
            if (mode === "ornaments") {
              presetsBarWrap.appendChild(
                createSegments({
                  label: tr("Ornament arrangement"),
                  choices: TREE_ARRANGEMENTS,
                  value: layoutSelection,
                  disabled: draft.plain,
                  focusPrefix: "tree-preset",
                  title:
                    tr("Preview a layout. Mine restores the ornaments you had before trying a layout."),
                  onChange: (next, e) => {
                    layoutSlots[layoutSelection] = draft.ornaments.slice();
                    layoutSelection = next;
                    draft.ornaments = layoutSlots[next].slice();
                    showSpots = false;
                    hideDiscardBannerFn();
                    redrawTree();
                    syncAll(isKeyboardEvent(e) ? `tree-preset:${next}` : null);
                  },
                })
              );
            }

            syncOrnamentsState();
            syncGiftsUI();
            syncHostStatusFn();
          },
          preferredFocusId
        );
      }

      redrawTree();
      syncAll();
    },
  });
}
