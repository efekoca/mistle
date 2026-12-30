/**
 * Non-blocking 4-step interactive first-run Guided Tour banner card for Windows Home.
 */

import { tr, word } from "../words.js";
import {
  getCachedGiftsAtlas,
  getCachedTreeAtlas,
  loadGiftsAtlas,
  loadTreeAtlas,
  wallpaperPreviewUrl,
} from "../assets.js";
import {
  SCENE_BY_ID,
  TREE_GIFT_STYLES,
  TREE_PRESET_SLOTS,
  availableWinterScenes,
  computeSnowballControls,
  computeSnowplowControls,
  computeVisitorControls,
} from "../constants.js";
import {
  createButton,
  eolinGlyphSvg,
  h,
  lanternSvg,
  snowballStackSvg,
  sparklesSvg,
} from "../dom.js";
import { drawTreeDesign } from "../tree-render.js";

const TOUR_TREE_W = 78;
const TOUR_TREE_H = 84;
const TOUR_TREE_BASE_SCALE = 0.345;

const DEFAULT_TOUR_TREE = {
  enabled: true,
  snow: true,
  star: true,
  lights: "warm",
  ornaments: TREE_PRESET_SLOTS.hearth,
  plain: false,
};

export const TOUR_STEPS = [
  {
    id: "snow",
    visualClass: "tour-visual-snow",
    title: word("Snow on Your Desktop"),
    text: word("Snow falls over your desktop and settles on your windows, the taskbar and the bottom of the screen. Clicks go straight through it. Brush it away with the pointer, or pause it from the tray icon."),
    chips: [word("Click-through"), word("Window Snow"), word("System Tray")],
  },
  {
    id: "tree",
    visualClass: "tour-visual-tree",
    title: word("Decorate Your Tree"),
    text: word("Put a Christmas tree on your desktop. Choose its ornaments, lights and star, and place up to six gift boxes under it."),
    chips: [word("12 Ornaments"), word("Up to 6 Gifts"), word("Drag to Place")],
  },
  {
    id: "objects",
    visualClass: "tour-visual-objects",
    title: word("Snowballs, a Cat and Visitors"),
    text: (state) => state.cat_name == null
      ? tr("Roll a snowball to make it grow, and stack two or three for a snowman. The cat walks along the taskbar and plays with snowballs. Hesper and the snowplow come when you call.")
      : tr("Roll a snowball to make it grow, and stack two or three for a snowman. {0} walks along the taskbar and plays with snowballs. Hesper and the snowplow come when you call.", state.cat_name),
    chips: [word("Snowmen"), word("Desktop Cat"), word("Visitors")],
  },
  {
    id: "wallpaper",
    visualClass: "tour-visual-wallpaper",
    title: word("Wallpapers and Postcards"),
    text: word("Pick a winter scene that follows the time of day, or keep it at Day or Night. Save your scene, tree and snowman as a picture or a looping clip."),
    chips: [word("Auto / Day / Night"), word("Night Motion"), word("Picture & MP4 Clips")],
  },
];

function renderTourTreeCanvas(canvas, tree, treeGifts) {
  const effectiveTree = tree || DEFAULT_TOUR_TREE;
  const effectiveGifts = treeGifts || null;
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  const pixelW = Math.round(TOUR_TREE_W * dpr);
  const pixelH = Math.round(TOUR_TREE_H * dpr);
  if (canvas.width !== pixelW || canvas.height !== pixelH) {
    canvas.width = pixelW;
    canvas.height = pixelH;
  }

  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  const needsGifts =
    effectiveGifts != null &&
    !effectiveTree.plain &&
    Boolean(effectiveGifts.enabled) &&
    Array.isArray(effectiveGifts.items) &&
    effectiveGifts.items.length > 0;

  let drawScale = TOUR_TREE_BASE_SCALE;
  if (needsGifts) {
    let maxHalfSpan = 65;
    for (const item of effectiveGifts.items) {
      const spec = TREE_GIFT_STYLES.find((s) => s.id === item.style);
      if (!spec) continue;
      maxHalfSpan = Math.max(maxHalfSpan, Math.abs(item.x - 65) + spec.width / 2);
    }
    const maxScale = (TOUR_TREE_W - 6) / (maxHalfSpan * 2);
    if (maxScale > 0 && drawScale > maxScale) {
      drawScale = maxScale;
    }
  }

  const paint = (treeAtlas, giftsAtlas) => {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, TOUR_TREE_W, TOUR_TREE_H);
    if (!treeAtlas) return;
    const treeW = 130 * drawScale;
    const treeH = 219 * drawScale;
    const ox = (TOUR_TREE_W - treeW) / 2;
    const oy = (TOUR_TREE_H - treeH) / 2;
    ctx.save();
    ctx.translate(ox, oy);
    ctx.scale(drawScale, drawScale);
    ctx.translate(0, 19);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    drawTreeDesign(ctx, treeAtlas, effectiveTree, giftsAtlas, effectiveGifts);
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
    ctx.clearRect(0, 0, TOUR_TREE_W, TOUR_TREE_H);
  }

  Promise.all([
    cachedTree ? Promise.resolve(cachedTree) : loadTreeAtlas(),
    needsGifts
      ? cachedGifts
        ? Promise.resolve(cachedGifts)
        : loadGiftsAtlas().catch(() => null)
      : Promise.resolve(null),
  ])
    .then(([treeAtlas, giftsAtlas]) => {
      if (!canvas.isConnected) return;
      paint(treeAtlas, giftsAtlas);
    })
    .catch(() => {
      // Atlas unavailable; leave media backdrop intact.
    });
}

function createLanternBadge() {
  return h("div", { className: "tour-eolin-badge", "aria-hidden": "true" }, lanternSvg(36));
}

function renderStepMedia(safePage, { state, hostInfo, treeGifts }) {
  if (safePage === 0) {
    return h(
      "div",
      { className: "tour-visual-media", "aria-hidden": "true" },
      h("div", { className: "tour-eolin-badge" }, eolinGlyphSvg(38, false))
    );
  }

  if (safePage === 1) {
    const canvas = h("canvas", {
      className: "tour-tree-canvas",
      "aria-hidden": "true",
    });
    renderTourTreeCanvas(canvas, state ? state.tree : null, treeGifts);
    return h("div", { className: "tour-visual-media", "aria-hidden": "true" }, canvas);
  }

  if (safePage === 2) {
    return h(
      "div",
      { className: "tour-visual-media", "aria-hidden": "true" },
      h("div", { className: "tour-eolin-badge tour-objects-badge" }, snowballStackSvg(36))
    );
  }

  // Step 4: Wallpaper thumbnail (night) with clean lantern fallback
  if (!state || !state.wallpaper_available) {
    return h("div", { className: "tour-visual-media", "aria-hidden": "true" }, createLanternBadge());
  }

  const scenes = availableWinterScenes(state);
  const selectedScene =
    (state.wallpaper_scene && SCENE_BY_ID[state.wallpaper_scene]
      ? state.wallpaper_scene
      : scenes[0]?.id) || "aurora-fjord";
  const thumbUrl = wallpaperPreviewUrl(hostInfo, selectedScene, "night");

  const img = h("img", {
    className: "tour-wp-thumb",
    src: thumbUrl,
    alt: "",
    "aria-hidden": "true",
    crossOrigin: "anonymous",
    draggable: "false",
    onError: () => {
      if (img.parentNode) {
        img.replaceWith(createLanternBadge());
      }
    },
  });

  return h("div", { className: "tour-visual-media", "aria-hidden": "true" }, img);
}

function renderStepHeaderIcon(safePage) {
  if (safePage === 0) return eolinGlyphSvg(22, false);
  if (safePage === 1) return sparklesSvg(20);
  if (safePage === 2) return snowballStackSvg(22);
  return lanternSvg(22);
}

function renderTryButtons(
  safePage,
  {
    state,
    tourPreviewing,
    canExploreObjects,
    canExploreWallpaper,
    onOpenTreeEditor,
    onPreviewWallpaperTab,
    onPreviewPostcard,
    onSendCommand,
    onToggleFlurryPreview,
  }
) {
  const buttons = [];

  if (safePage === 0) {
    const hasPresets = Boolean(
      state &&
        ((Array.isArray(state.densities) && state.densities.length > 0) ||
          (Array.isArray(state.winds) && state.winds.length > 0))
    );
    const disabled = !state || Boolean(state.paused) || (!tourPreviewing && !hasPresets);
    const flurryBtn = createButton(tourPreviewing ? tr("Stop Preview") : tr("Preview Flurry"), {
      compact: true,
      primary: Boolean(tourPreviewing),
      className: tourPreviewing ? "tour-try-btn active" : "tour-try-btn",
      disabled,
      focusId: "tour-try-flurry",
      title: !state || state.paused
        ? tr("Resume effects to preview a snow flurry.")
        : tourPreviewing
          ? tr("Returns to your saved snow settings.")
          : tr("Previews a heavy flurry on your desktop without changing your saved settings."),
      onClick: () => {
        if (onToggleFlurryPreview) onToggleFlurryPreview();
      },
    });
    flurryBtn.setAttribute("aria-pressed", String(Boolean(tourPreviewing)));
    buttons.push(flurryBtn);
    return buttons;
  }

  if (safePage === 1) {
    const hasTree = Boolean(state && state.tree);
    const treeEnabled = Boolean(hasTree && state.tree.enabled);
    const treeBtn = createButton(treeEnabled ? tr("Tree Shown ✓") : tr("Show Tree"), {
      compact: true,
      className: treeEnabled ? "tour-try-btn active" : "tour-try-btn",
      disabled: !hasTree,
      focusId: "tour-try-tree",
      title: !hasTree
        ? tr("Christmas tree controls are unavailable.")
        : treeEnabled
          ? tr("Hides the Christmas tree on your desktop.")
          : tr("Shows your Christmas tree on every enabled display."),
      onClick: () => {
        if (!hasTree || !onSendCommand) return;
        onSendCommand({
          type: "set_tree",
          tree: { ...state.tree, enabled: !state.tree.enabled },
        });
      },
    });
    treeBtn.setAttribute("aria-pressed", String(treeEnabled));
    buttons.push(treeBtn);

    if (canExploreObjects) {
      buttons.push(
        createButton(tr("Customize Tree & Gifts"), {
          compact: true,
          className: "tour-try-btn",
          disabled: !hasTree,
          focusId: "tour-try-open-tree",
          title: !hasTree
            ? tr("Christmas tree controls are unavailable.")
            : tr("Opens the tree and gift boxes editor without leaving the tour."),
          onClick: () => {
            if (hasTree && onOpenTreeEditor) onOpenTreeEditor();
          },
        })
      );
    }
    return buttons;
  }

  if (safePage === 2) {
    if (!state) return buttons;
    const paused = Boolean(state.paused);

    if (state.cat_enabled === false) {
      buttons.push(
        createButton(state.cat_name == null ? tr("Show the Cat") : tr("Show {0}", state.cat_name), {
          compact: true,
          className: "tour-try-btn",
          focusId: "tour-try-cat",
          title: tr("Turns on the desktop cat."),
          onClick: () => {
            if (onSendCommand) onSendCommand({ type: "set_cat_enabled", enabled: true });
          },
        })
      );
    }

    const snowballControls = computeSnowballControls(state, null);
    if (snowballControls !== null) {
      buttons.push(
        createButton(tr("Make a Snowball"), {
          compact: true,
          className: "tour-try-btn",
          disabled: paused || !snowballControls.canMake,
          focusId: "tour-try-snowball",
          title: snowballControls.makeHint,
          onClick: () => {
            if (!onSendCommand) return;
            const command = { type: "make_snowball" };
            if (snowballControls.screen) command.screen = snowballControls.screen.key;
            onSendCommand(command);
          },
        })
      );
    }

    const snowplowControls = computeSnowplowControls(state);
    if (snowplowControls !== null) {
      const plowDisabled =
        paused ||
        !state.snowplow_available ||
        Boolean(state.snowplow_running) ||
        snowplowControls.status !== null;
      buttons.push(
        createButton(tr("Run Snowplow"), {
          compact: true,
          className: "tour-try-btn",
          disabled: plowDisabled,
          focusId: "tour-try-plow",
          title: snowplowControls.runHint,
          onClick: () => {
            if (onSendCommand) onSendCommand({ type: "run_snowplow" });
          },
        })
      );
    }

    const visitorControls = computeVisitorControls(state);
    if (visitorControls !== null) {
      const hesperDisabled =
        paused ||
        !state.hesper_available ||
        Boolean(state.hesper_running) ||
        visitorControls.status !== null;
      buttons.push(
        createButton(tr("Invite Hesper"), {
          compact: true,
          className: "tour-try-btn",
          disabled: hesperDisabled,
          focusId: "tour-try-hesper",
          title: visitorControls.status || visitorControls.hint,
          onClick: () => {
            if (onSendCommand) onSendCommand({ type: "invite_hesper" });
          },
        })
      );
    }

    return buttons;
  }

  // Step 4: Wallpaper & Postcard shortcuts (keep the tour open)
  if (canExploreWallpaper) {
    buttons.push(
      createButton(tr("Open Wallpaper"), {
        compact: true,
        className: "tour-try-btn",
        focusId: "tour-try-wallpaper",
        title: tr("Switches to the Wallpaper tab while keeping the tour open."),
        onClick: () => {
          if (onPreviewWallpaperTab) onPreviewWallpaperTab();
        },
      })
    );
  }
  if (canExploreObjects) {
    buttons.push(
      createButton(tr("Open Postcard"), {
        compact: true,
        className: "tour-try-btn",
        focusId: "tour-try-postcard",
        title: tr("Switches to the Objects tab and scrolls to Postcard while keeping the tour open."),
        onClick: () => {
          if (onPreviewPostcard) onPreviewPostcard();
        },
      })
    );
  }
  return buttons;
}

export function renderTourBanner({
  page,
  state = null,
  hostInfo = null,
  treeGifts = null,
  tourPreviewing = false,
  canExploreObjects = false,
  canExploreWallpaper = false,
  onSetPage,
  onFinish,
  onOpenTreeEditor,
  onPreviewWallpaperTab,
  onPreviewPostcard,
  onExploreObjects,
  onSendCommand,
  onToggleFlurryPreview,
}) {
  const safePage = Math.max(0, Math.min(TOUR_STEPS.length - 1, page));
  const step = TOUR_STEPS[safePage];

  const icon = renderStepHeaderIcon(safePage);
  const mediaEl = renderStepMedia(safePage, { state, hostInfo, treeGifts });
  const tryButtons = renderTryButtons(safePage, {
    state,
    tourPreviewing,
    canExploreObjects,
    canExploreWallpaper,
    onOpenTreeEditor,
    onPreviewWallpaperTab,
    onPreviewPostcard,
    onSendCommand,
    onToggleFlurryPreview,
  });

  const rightButtons = [];
  if (safePage > 0) {
    rightButtons.push(
      createButton(tr("Back"), {
        compact: true,
        focusId: "tour-back",
        title: tr("Show step {0} of {1}.", safePage, TOUR_STEPS.length),
        onClick: () => onSetPage(safePage - 1),
      })
    );
  }
  if (safePage < TOUR_STEPS.length - 1) {
    rightButtons.push(
      createButton(tr("Continue"), {
        primary: true,
        compact: true,
        focusId: "tour-continue",
        title: tr("Show step {0} of {1}.", safePage + 2, TOUR_STEPS.length),
        onClick: () => onSetPage(safePage + 1),
      })
    );
  } else {
    if (canExploreObjects) {
      rightButtons.push(
        createButton(tr("Explore Objects"), {
          compact: true,
          focusId: "tour-objects",
          title: tr("Opens the Objects tab and finishes the tour."),
          onClick: onExploreObjects,
        })
      );
    }
    rightButtons.push(
      createButton(tr("Done"), {
        primary: true,
        compact: true,
        focusId: "tour-done",
        title: tr("Finishes the tour and keeps Settings open."),
        onClick: onFinish,
      })
    );
  }

  return h(
    "div",
    { className: "tour-wrap" },
    h(
      "section",
      {
        className: "tour-card tour-card-featured",
        "aria-label": tr("Welcome tour, step {0} of {1}: {2}", safePage + 1, TOUR_STEPS.length, tr(step.title)),
      },
      h(
        "div",
        { className: "tour-header" },
        h("span", { className: "tour-icon" }, icon),
        h("h2", { className: "tour-title", text: tr(step.title) }),
        h(
          "div",
          { className: "tour-progress" },
          h(
            "div",
            { className: "tour-dots", role: "group", "aria-label": tr("Tour steps") },
            ...TOUR_STEPS.map((s, idx) => {
              const dotClasses = ["tour-dot"];
              if (idx === safePage) dotClasses.push("active");
              else if (idx < safePage) dotClasses.push("done");
              return h(
                "button",
                {
                  type: "button",
                  className: "tour-dot-btn",
                  "aria-label": tr("Step {0} of {1}: {2}", idx + 1, TOUR_STEPS.length, tr(s.title)),
                  "aria-current": idx === safePage ? "step" : null,
                  title: tr("Go to step {0}: {1}", idx + 1, tr(s.title)),
                  dataset: { focusId: `tour-dot:${idx}` },
                  onClick: () => onSetPage(idx, { viaDot: true }),
                },
                h("span", { className: dotClasses.join(" "), "aria-hidden": "true" })
              );
            })
          ),
          h("span", {
            className: "tour-step tabular",
            text: tr("Step {0} of {1}", safePage + 1, TOUR_STEPS.length),
          })
        )
      ),
      h(
        "div",
        { className: `tour-visual ${step.visualClass}` },
        mediaEl,
        h(
          "div",
          { className: "tour-visual-body" },
          h("p", { className: "tour-text", text: typeof step.text === "function" ? step.text(state) : tr(step.text) }),
          h(
            "div",
            { className: "tour-chips" },
            ...step.chips.map((chip) => h("span", { className: "tour-chip", text: tr(chip) }))
          )
        )
      ),
      tryButtons.length > 0 ? h("div", { className: "tour-try-row" }, ...tryButtons) : null,
      h(
        "div",
        { className: "tour-footer" },
        createButton(tr("Skip Tour"), {
          ghost: true,
          compact: true,
          focusId: "tour-skip",
          title: tr("Dismisses the tour and keeps Settings open."),
          onClick: onFinish,
        }),
        h("div", { className: "row-actions" }, ...rightButtons)
      )
    )
  );
}
