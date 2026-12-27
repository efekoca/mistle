/**
 * Tab 2 — Objects (Desktop Objects: Snowballs, Memory, Christmas Tree with Gift Boxes,
 * Cat, Hesper, Snowplow, Desktop Layer; Share & Export: Postcard, Winter Recipe).
 */

import {
  requestCopyPng,
  requestCopyText,
  requestOpenLastSavedPostcard,
  requestReadClipboardText,
  requestSavePng,
  requestShowLastSavedPostcard,
  sendSetTreeGifts,
} from "../bridge.js";
import {
  CAT_COATS,
  DEFAULT_TREE_GIFTS,
  FLAKE_MODES,
  OBJECT_LAYERS,
  POSTCARD_ASPECTS,
  POSTCARD_CLIP_DURATIONS,
  POSTCARD_CLIP_FPS,
  SCENE_BY_ID,
  SNOWMAN_STYLES,
  TREE_LIGHT_MODES,
  WALLPAPER_TIMES,
  computeCatControls,
  computeMemorySentence,
  computeSnowballControls,
  computeSnowballRemoval,
  computeSnowballUndo,
  computeSnowplowControls,
  computeVisitorControls,
  describeSnowballs,
  normalizeTreeGifts,
  titleOf,
} from "../constants.js";
import {
  announceStatus,
  createButton,
  createCard,
  createChoiceRow,
  createHeading,
  createNote,
  createSegments,
  createSwitch,
  h,
  iconImg,
  iconMask,
  openConfirmDialog,
  warningTriangleSvg,
} from "../dom.js";
import {
  PostcardRenderer,
  buildPostcardSpec,
  loadPostcardScene,
  postcardLightAt,
  postcardSpecKey,
  renderMemoryPrint,
  renderPostcardPngBase64,
  startPostcardMp4Export,
} from "../postcard-render.js";
import { openTreeEditorModal, renderTreeThumbnail } from "../tree-render.js";

function looksLikeRecipeCodeFormat(code) {
  let cleaned = code.toUpperCase();
  if (cleaned.length === 20 && cleaned.startsWith("MIST")) {
    cleaned = cleaned.slice(4);
  }
  if (cleaned.length !== 16) return false;
  // Crockford base32 + lookalikes O/I/L accepted by effects-core Recipe::decode.
  return /^[0-9A-TV-Z]+$/.test(cleaned);
}

function computeTreeThumbScale(percent) {
  return Math.min(0.70, Math.max(0.54, 0.62 + (percent - 100) * 0.0015));
}

function formatGiftsSummary(tree, treeGifts) {
  if (tree && tree.plain) return "Hidden";
  if (!treeGifts || !treeGifts.enabled) return "Gifts off";
  const count = Array.isArray(treeGifts.items) ? treeGifts.items.length : 0;
  if (count === 0) return "0 gifts";
  return count === 1 ? "1 gift" : `${count} gifts`;
}

/**
 * Persistent Postcard preview & export controller that survives tab switches and state updates.
 */
export class PostcardController {
  constructor(onChange) {
    this.onChange = onChange;
    this.format = "picture"; // "picture" | "clip"
    this.aspect = "landscape"; // "landscape" | "portrait"
    this.lighting = "auto"; // "auto" | "day" | "night"
    this.duration = 6;
    this.fps = 30;
    this.exportProgress = null; // null | 0..1
    this.exportMode = null; // null | "picture" | "clip"
    this.exportStage = null; // null | "picking" | "encoding" | "copying" | "saving"
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null; // null | "picture" | "clip"
    this.loadError = null;
    this.activeMp4 = null;

    this.progressTrackEl = null;
    this.progressFillEl = null;
    this.progressLabelEl = null;

    this.loadedKey = null;
    this.loadedScene = null;
    this.previewRenderer = null;
    this.previewRendererKey = null;
    this.loadGeneration = 0;

    this.canvas = h("canvas", {
      className: "postcard-canvas",
      "aria-hidden": "true",
    });
    this.rafId = null;
    this.lastFrameMs = 0;
    this.animStartMs = 0;
    this.animActive = false;
  }

  get busy() {
    return this.exportMode !== null;
  }

  setFormat(next) {
    if (this.busy || next === this.format) return;
    this.format = next;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.onChange();
  }

  setAspect(next) {
    if (this.busy || next === this.aspect) return;
    this.aspect = next;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.previewRenderer = null;
    this.previewRendererKey = null;
    this.stopAnimation();
    this.onChange();
  }

  setLighting(next) {
    if (this.busy || next === this.lighting) return;
    if (next !== "auto" && next !== "day" && next !== "night") return;
    this.lighting = next;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.loadedScene = null;
    this.loadedKey = null;
    this.previewRenderer = null;
    this.previewRendererKey = null;
    this.stopAnimation();
    this.onChange();
  }

  setDuration(next) {
    if (this.busy || next === this.duration) return;
    this.duration = next;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.onChange();
  }

  setFps(next) {
    if (this.busy || next === this.fps) return;
    this.fps = next;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.onChange();
  }

  clearProgressDomRefs() {
    this.progressTrackEl = null;
    this.progressFillEl = null;
    this.progressLabelEl = null;
  }

  updateProgressDom() {
    const pct = Math.round((this.exportProgress || 0) * 100);
    if (this.progressFillEl && this.progressFillEl.isConnected) {
      this.progressFillEl.style.width = `${pct}%`;
    }
    if (this.progressTrackEl && this.progressTrackEl.isConnected) {
      this.progressTrackEl.setAttribute("aria-valuenow", String(pct));
    }
    if (this.progressLabelEl && this.progressLabelEl.isConnected) {
      this.progressLabelEl.textContent = `${pct}%`;
    }
  }

  syncPreview({
    state,
    hostInfo,
    visible,
    reduceMotion,
    mounted,
    wallpaperTimeMode = "auto",
    treeGifts = null,
  }) {
    let light;
    if (this.lighting === "day" || this.lighting === "night") {
      light = this.lighting;
    } else if (wallpaperTimeMode === "day" || wallpaperTimeMode === "night") {
      light = wallpaperTimeMode;
    } else {
      light = postcardLightAt();
    }

    const spec = buildPostcardSpec(state, light, treeGifts);
    const key = postcardSpecKey(spec);
    const shouldAnimate =
      mounted &&
      visible &&
      !reduceMotion &&
      this.format === "clip" &&
      !this.busy;

    this.canvas.className =
      this.aspect === "portrait" ? "postcard-canvas portrait" : "postcard-canvas";

    if (!mounted || !visible) {
      this.stopAnimation();
      return;
    }

    if (key !== this.loadedKey) {
      this.loadedKey = key;
      this.loadedScene = null;
      this.previewRenderer = null;
      this.previewRendererKey = null;
      this.loadError = null;
      this.lastSavedKind = null;
      if (!this.busy) {
        this.message = null;
        this.messageIsError = false;
      }
      const gen = ++this.loadGeneration;
      this.stopAnimation();
      loadPostcardScene(spec, hostInfo)
        .then((scene) => {
          if (gen !== this.loadGeneration) return;
          this.loadedScene = scene;
          this.loadError = null;
          this.ensurePreviewRenderer();
          this.drawStaticOrAnimate(shouldAnimate);
          this.onChange();
        })
        .catch((err) => {
          if (gen !== this.loadGeneration) return;
          this.loadedScene = null;
          this.loadError = err && err.message ? err.message : "Couldn’t draw the postcard.";
          this.onChange();
        });
      return;
    }

    if (this.loadedScene) {
      this.ensurePreviewRenderer();
      this.drawStaticOrAnimate(shouldAnimate);
    }
  }

  ensurePreviewRenderer() {
    if (!this.loadedScene) return;
    const rKey = `${this.loadedKey}:${this.aspect}:${this.duration}`;
    if (this.previewRendererKey !== rKey || !this.previewRenderer) {
      this.previewRenderer = new PostcardRenderer(this.loadedScene, this.aspect, true, this.duration);
      this.previewRendererKey = rKey;
    }
  }

  drawStaticOrAnimate(shouldAnimate) {
    if (!this.previewRenderer) return;
    if (shouldAnimate) {
      this.startAnimation();
    } else {
      this.stopAnimation();
      this.previewRenderer.renderTo(this.canvas, 0);
    }
  }

  startAnimation() {
    if (this.animActive) return;
    this.animActive = true;
    this.animStartMs = performance.now();
    this.lastFrameMs = 0;

    const step = (nowMs) => {
      this.rafId = null;
      if (!this.animActive || !this.previewRenderer) return;
      // ~12.5 fps (80 ms) matching Mac Home PostcardSection.swift
      if (nowMs - this.lastFrameMs >= 80) {
        this.lastFrameMs = nowMs;
        const elapsed = (nowMs - this.animStartMs) / 1000;
        this.previewRenderer.renderTo(this.canvas, elapsed);
      }
      this.rafId = requestAnimationFrame(step);
    };
    this.rafId = requestAnimationFrame(step);
  }

  stopAnimation() {
    this.animActive = false;
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }

  async copyImage() {
    if (this.busy || !this.loadedScene) return;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.exportMode = "picture";
    this.exportStage = "copying";
    this.exportProgress = 0;
    this.stopAnimation();
    this.onChange();

    await nextMacrotask();
    try {
      const pngBase64 = renderPostcardPngBase64(this.loadedScene, this.aspect);
      const res = await requestCopyPng(pngBase64);
      if (res.ok) {
        this.message = "Picture copied.";
        this.messageIsError = false;
      } else {
        this.message = res.error || "Couldn’t copy the picture.";
        this.messageIsError = true;
      }
      announceStatus(this.message);
    } catch (err) {
      this.message = err && err.message ? err.message : "Couldn’t copy the picture.";
      this.messageIsError = true;
      announceStatus(this.message);
    } finally {
      this.exportMode = null;
      this.exportStage = null;
      this.exportProgress = null;
      this.onChange();
    }
  }

  async saveImage() {
    if (this.busy || !this.loadedScene) return;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.exportMode = "picture";
    this.exportStage = "saving";
    this.exportProgress = 0;
    this.stopAnimation();
    this.onChange();

    await nextMacrotask();
    try {
      const pngBase64 = renderPostcardPngBase64(this.loadedScene, this.aspect);
      const res = await requestSavePng("Postcard.png", pngBase64);
      if (res.ok) {
        this.lastSavedKind = "picture";
        this.message = "Postcard image saved.";
        this.messageIsError = false;
        announceStatus(this.message);
      } else if (res.error) {
        this.lastSavedKind = null;
        this.message = res.error;
        this.messageIsError = true;
        announceStatus(this.message);
      }
    } catch (err) {
      this.lastSavedKind = null;
      this.message = err && err.message ? err.message : "Couldn’t draw the postcard.";
      this.messageIsError = true;
      announceStatus(this.message);
    } finally {
      this.exportMode = null;
      this.exportStage = null;
      this.exportProgress = null;
      this.onChange();
    }
  }

  async saveVideo() {
    if (this.busy || !this.loadedScene) return;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.exportMode = "clip";
    this.exportStage = "picking";
    this.exportProgress = 0;
    this.stopAnimation();
    this.onChange();

    await nextMacrotask();
    if (!this.loadedScene || this.exportMode !== "clip") {
      this.exportMode = null;
      this.exportStage = null;
      this.exportProgress = null;
      this.onChange();
      return;
    }

    try {
      this.activeMp4 = startPostcardMp4Export(this.loadedScene, this.aspect, {
        duration: this.duration,
        fps: this.fps,
        onProgress: (fraction) => {
          this.exportProgress = Math.max(0, Math.min(1, Number(fraction) || 0));
          if (this.exportStage !== "encoding") {
            this.exportStage = "encoding";
            this.onChange();
          } else {
            this.updateProgressDom();
          }
        },
        onDone: ({ ok, cancelled, error }) => {
          const wasEncoding = this.exportStage === "encoding";
          this.activeMp4 = null;
          this.exportMode = null;
          this.exportStage = null;
          this.exportProgress = null;
          this.clearProgressDomRefs();
          if (ok) {
            this.lastSavedKind = "clip";
            this.message = "Postcard video saved.";
            this.messageIsError = false;
            announceStatus(this.message);
          } else if (cancelled) {
            this.lastSavedKind = null;
            if (wasEncoding) {
              this.message = "Export canceled.";
              this.messageIsError = false;
              announceStatus(this.message);
            } else {
              // User cancelled the OS Save File dialog before encoding began.
              this.message = null;
              this.messageIsError = false;
            }
          } else {
            this.lastSavedKind = null;
            this.message =
              error || "Couldn’t finish the clip. Check available disk space and try again.";
            this.messageIsError = true;
            announceStatus(this.message);
          }
          this.onChange();
        },
      });
    } catch (err) {
      this.activeMp4 = null;
      this.exportMode = null;
      this.exportStage = null;
      this.exportProgress = null;
      this.lastSavedKind = null;
      this.clearProgressDomRefs();
      this.message = err && err.message ? err.message : "Couldn’t start video export.";
      this.messageIsError = true;
      announceStatus(this.message);
      this.onChange();
    }
  }

  cancelExport() {
    if (this.activeMp4) {
      this.activeMp4.cancel();
    }
  }

  async openSaved() {
    const res = await requestOpenLastSavedPostcard();
    if (res && !res.ok && res.error) {
      this.message = res.error;
      this.messageIsError = true;
      announceStatus(this.message);
      this.onChange();
    }
  }

  async showSavedInFolder() {
    const res = await requestShowLastSavedPostcard();
    if (res && !res.ok && res.error) {
      this.message = res.error;
      this.messageIsError = true;
      announceStatus(this.message);
      this.onChange();
    }
  }
}

function nextMacrotask() {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

export function renderObjectsTab({
  state,
  hostInfo,
  wallpaperTimeMode = "auto",
  treeGifts: propTreeGifts = null,
  visible,
  reduceMotion,
  uiState,
  postcard,
  send,
  sendSetTreeGifts: sendSetTreeGiftsOverride = null,
  getLatestState,
  onRegisterModalUpdater = null,
  requestRender,
}) {
  const treeGifts = normalizeTreeGifts(propTreeGifts ?? DEFAULT_TREE_GIFTS);
  const saveTreeGifts = (next) => {
    const clean = normalizeTreeGifts(next);
    const sender = sendSetTreeGiftsOverride || sendSetTreeGifts;
    sender(clean);
  };

  const nodes = [];

  // Objects persistence warning
  if (state.objects_error) {
    nodes.push(
      createCard(
        "gap-4",
        h(
          "div",
          { className: "inline-warning soft" },
          warningTriangleSvg(16),
          h("span", { text: state.objects_error })
        )
      )
    );
  }

  // --- Section 1: Desktop Objects ---
  const objectCards = [];

  // 1. Snowballs (with Snowman Style & Remove/Undo cleanly integrated)
  const controls = computeSnowballControls(state, uiState.snowballScreen);
  if (controls && controls.screen) {
    uiState.snowballScreen = controls.screen.key;
  }
  const removal = computeSnowballRemoval(state, controls ? controls.screen : null);
  if (controls || state.snowman_style != null || removal != null) {
    objectCards.push(
      renderSnowballsCard({
        state,
        controls,
        removal,
        uiState,
        send,
        requestRender,
      })
    );
  }

  // 2. Memory
  if (state.memory) {
    objectCards.push(renderMemoryCard({ state, uiState, send, requestRender }));
  } else {
    if (uiState.memoryTrying) {
      uiState.memoryTrying = false;
    }
    uiState.lastMemoryPreviewing = Boolean(state.previewing) && !state.recipe_trial;
  }

  // 3. Christmas Tree (with Gift Boxes summary, inline toggle & Gifts editor entry)
  if (state.tree) {
    objectCards.push(
      renderTreeCard({
        state,
        treeGifts,
        uiState,
        send,
        onSaveGifts: saveTreeGifts,
        getLatestState,
        onRegisterModalUpdater,
        requestRender,
      })
    );
  }

  // 4. Cat
  const cat = computeCatControls(state);
  if (cat) {
    objectCards.push(renderCatCard({ cat, uiState, send }));
  }

  // 5. Hesper
  const visitor = computeVisitorControls(state);
  if (visitor) {
    objectCards.push(renderVisitorCard({ visitor, send }));
  }

  // 6. Snowplow
  const snowplow = computeSnowplowControls(state);
  if (snowplow) {
    objectCards.push(renderSnowplowCard({ snowplow, send }));
  }

  // 7. Desktop Layer
  if (state.object_layer != null) {
    objectCards.push(renderDesktopLayerCard({ state, send }));
  }

  if (objectCards.length > 0) {
    nodes.push(h("div", { className: "section-label", text: "Desktop Objects" }));
    nodes.push(...objectCards);
  }

  // --- Section 2: Share & Export ---
  nodes.push(h("div", { className: "section-label", text: "Share & Export" }));

  // 8. Postcard
  postcard.syncPreview({
    state,
    hostInfo,
    visible,
    reduceMotion,
    mounted: true,
    wallpaperTimeMode,
    treeGifts,
  });
  nodes.push(renderPostcardCard({ state, postcard, reduceMotion }));

  // 9. Winter Recipe
  if (state.recipe) {
    nodes.push(renderRecipeCard({ state, treeGifts, uiState, send, requestRender }));
  }

  return nodes;
}

function renderSnowballsCard({ state, controls, removal, uiState, send, requestRender }) {
  const sections = [];

  if (controls) {
    const actionItems = [createHeading("Snowballs")];

    if (controls.screens.length > 1 && controls.screen) {
      if (controls.screens.length <= 3) {
        actionItems.push(
          h(
            "div",
            { className: "col snowball-screen-picker", style: { gap: "6px" } },
            h("span", { className: "field-label", text: "Display", "aria-hidden": "true" }),
            createSegments({
              label: "Display for snowball actions",
              choices: controls.screens,
              value: controls.screen.key,
              focusPrefix: "snowball-screen",
              getValue: (display) => display.key,
              getTitle: (display) => display.displayName,
              onChange: (nextKey) => {
                uiState.snowballScreen = nextKey;
                requestRender();
              },
            })
          )
        );
      } else {
        const select = h(
          "select",
          {
            className: "select-input",
            "aria-label": "Display for snowball actions",
            style: { width: "176px" },
            dataset: { focusId: "snowball-screen-select" },
            onChange: (e) => {
              uiState.snowballScreen = e.target.value;
              requestRender();
            },
          },
          ...controls.screens.map((display) =>
            h("option", {
              value: display.key,
              text: display.displayName,
              selected: display.key === controls.screen.key,
            })
          )
        );
        actionItems.push(
          h(
            "div",
            { className: "row", style: { minHeight: "34px" } },
            h("span", { text: "Display", "aria-hidden": "true" }),
            select
          )
        );
      }
    }

    const screenKey = controls.screen ? controls.screen.key : undefined;
    const withScreen = (cmdType) => (screenKey ? { type: cmdType, screen: screenKey } : { type: cmdType });

    const makeBtn = h(
      "button",
      {
        type: "button",
        className: "btn wide tile snowball-action-btn",
        disabled: !controls.canMake,
        title: controls.makeHint,
        "aria-label": `Make a Snowball. ${controls.makeHint}`,
        dataset: { focusId: "snowball-make" },
        onClick: () => send(withScreen("make_snowball")),
      },
      iconImg("tile-ball", 72, 48),
      h("span", { text: "Make a Snowball" })
    );

    const stackBtn = createButton("Stack Snowballs", {
      wide: true,
      tall: true,
      className: "snowball-action-btn",
      disabled: !controls.canStack,
      title: controls.stackHint,
      focusId: "snowball-stack",
      onClick: () => send(withScreen("stack_snowballs")),
    });

    const separateBtn = createButton("Take Apart", {
      wide: true,
      tall: true,
      className: "snowball-action-btn",
      disabled: !controls.canSeparate,
      title: controls.separateHint,
      focusId: "snowball-separate",
      onClick: () => send(withScreen("separate_snowman")),
    });

    actionItems.push(
      h(
        "div",
        { className: "snowball-grid" },
        makeBtn,
        h("div", { className: "snowball-stack-col" }, stackBtn, separateBtn)
      )
    );

    if (controls.hint) {
      actionItems.push(createNote(controls.hint));
    }

    sections.push(h("div", { className: "col", style: { gap: "8px" } }, ...actionItems));
  } else {
    sections.push(createHeading("Snowballs"));
  }

  if (state.snowman_style != null) {
    const style = state.snowman_style;
    const styleHintMap = {
      plain: "All snowmen are plain stacks of snowballs.",
      top_hat: "All snowmen wear a snow-dusted top hat and a red scarf.",
      beanie: "All snowmen wear a blue beanie and a blue scarf.",
    };
    sections.push(
      h(
        "div",
        {
          className: controls ? "col top-rule" : "col",
          style: { gap: "8px" },
        },
        createChoiceRow({
          label: "Snowman Style",
          choices: SNOWMAN_STYLES,
          value: style,
          focusPrefix: "obj-snowman-style",
          title: styleHintMap[style] || "",
          onChange: (next) => {
            if (next !== style) send({ type: "set_snowman_style", style: next });
          },
        }),
        createNote(
          controls
            ? "Stack up to three snowballs. This style applies to all snowmen."
            : "Choose Make a Snowball in the system tray. Roll it through snow to grow it, and drop one snowball onto another to stack up to three. Lift the top ball to take them apart. This style applies to all snowmen."
        )
      )
    );
  }

  if (removal) {
    const removeBlock = [];
    if (!removal.empty || state.undo_snowballs == null) {
      const removeBtn = h(
        "button",
        {
          type: "button",
          className: "btn destructive wide tile-wide snowball-remove-btn",
          disabled: removal.empty,
          dataset: { focusId: "obj-remove-snowballs" },
          onClick: () => {
            // Safe confirm dialog: Cancel FIRST (default focus), destructive actions AFTER.
            const buttons = [{ label: "Cancel", role: "cancel", primary: true }];
            if (removal.offerHere) {
              buttons.push({
                label: "Remove from This Display",
                destructive: true,
                onClick: () => {
                  const cmd = { type: "remove_snowballs" };
                  if (removal.screen) {
                    cmd.screen = removal.screen.key;
                    cmd.confirmed = removal.screen.snowballs;
                  }
                  send(cmd);
                },
              });
            }
            if (removal.offerAll) {
              buttons.push({
                label: "Remove from All Displays",
                destructive: true,
                onClick: () => send({ type: "remove_snowballs", all: true, confirmed: state.snowballs }),
              });
            }
            openConfirmDialog({
              title: "Remove snowballs and snowmen?",
              message: removal.message,
              buttons,
              stacked: buttons.length >= 3,
            });
          },
        },
        iconImg("tile-clear", 64, 42),
        h("span", { text: removal.buttonTitle })
      );
      removeBlock.push(removeBtn);
    }

    if (state.restored_snowballs) {
      removeBlock.push(createNote(`Restored ${describeSnowballs(state.restored_snowballs)}.`));
    }

    const undo = computeSnowballUndo(state);
    if (undo) {
      removeBlock.push(
        h(
          "div",
          { className: "row" },
          createNote(undo.message),
          createButton("Undo", {
            compact: true,
            disabled: !undo.canRestore,
            ariaLabel: "Undo Remove Snowballs",
            title: undo.message,
            focusId: "obj-undo-snowballs",
            onClick: () => send({ type: "undo_remove_snowballs" }),
          })
        )
      );
    }

    if (removeBlock.length > 0) {
      sections.push(
        h(
          "div",
          {
            className: controls || state.snowman_style != null ? "col top-rule" : "col",
            style: { gap: "8px" },
          },
          ...removeBlock
        )
      );
    }
  }

  return createCard("gap-12", ...sections);
}

function renderMemoryCard({ state, uiState, send, requestRender }) {
  const memory = state.memory;
  const memoryKey = JSON.stringify({ density: memory.density, wind: memory.wind });
  if (uiState.lastMemoryKey !== memoryKey) {
    uiState.lastMemoryKey = memoryKey;
    if (uiState.memoryTrying) {
      uiState.memoryTrying = false;
      send({ type: "end_preview" });
    }
  }
  const activePreview = Boolean(state.previewing) && !state.recipe_trial;
  if (uiState.lastMemoryPreviewing === true && !activePreview && uiState.memoryTrying) {
    uiState.memoryTrying = false;
  }
  uiState.lastMemoryPreviewing = activePreview;

  const canvas = h("canvas", {
    className: "memory-canvas",
    role: "img",
    "aria-label":
      memory.style === "plain"
        ? "Plain snowman"
        : `Snowman in a ${titleOf(SNOWMAN_STYLES, memory.style).toLowerCase()}`,
  });
  renderMemoryPrint(canvas, memory);

  const actions = [];
  if (!memory.kept) {
    actions.push(
      createButton("Keep", {
        primary: true,
        compact: true,
        focusId: "memory-keep",
        title: "Replaces any memory you kept before.",
        onClick: () => send({ type: "keep_memory" }),
      })
    );
  }

  const trying = uiState.memoryTrying;
  actions.push(
    createButton(trying ? "End Preview" : "Try This Weather", {
      primary: trying,
      compact: true,
      className: trying ? "memory-preview-active" : "",
      focusId: "memory-try",
      title: trying
        ? "Returns to your weather."
        : `Previews ${String(memory.density).toLowerCase()} snow and the ${memory.wind} wind preset.`,
      onClick: () => {
        if (uiState.memoryTrying) {
          uiState.memoryTrying = false;
          send({ type: "end_preview" });
        } else {
          uiState.memoryTrying = true;
          send({ type: "preview", density: memory.density, wind: memory.wind });
        }
        requestRender();
      },
    })
  );

  const doForget = () => {
    if (uiState.memoryTrying) {
      uiState.memoryTrying = false;
      send({ type: "end_preview" });
    }
    send({ type: "forget_memory" });
  };

  actions.push(
    createButton("Forget", {
      destructive: true,
      compact: true,
      focusId: "memory-forget",
      ariaLabel: "Forget this memory",
      onClick: () => {
        if (memory.kept) {
          openConfirmDialog({
            title: "Forget this memory?",
            message: "This will permanently remove the memory you kept.",
            buttons: [
              { label: "Cancel", role: "cancel", primary: true },
              { label: "Forget", destructive: true, onClick: doForget },
            ],
          });
        } else {
          doForget();
        }
      },
    })
  );

  return createCard(
    "gap-8",
    h(
      "div",
      { className: "memory-layout" },
      canvas,
      h(
        "div",
        { className: "col", style: { flex: "1 1 auto", gap: "4px" } },
        createHeading(memory.kept ? "Kept Memory" : "New Memory"),
        h("p", { style: { margin: 0, fontSize: "12px" }, text: computeMemorySentence(memory) }),
        h("div", { className: "row-actions", style: { paddingTop: "6px" } }, ...actions)
      )
    ),
    createNote(
      memory.kept
        ? "Mistle keeps one snowman memory at a time."
        : "Keep saves one snowman memory, replacing any earlier one."
    )
  );
}

function renderDesktopLayerCard({ state, send }) {
  const layer = state.object_layer;
  const cat = state.cat_name ?? "the cat";
  const layerNoteMap = {
    behind: "The tree, snowballs, and snowmen stay behind app windows.",
    moving:
      "Dragging the tree, a snowball, or a snowman brings it in front of windows. Thrown snowballs stay there until they land.",
    front:
      `The tree, snowballs, snowmen, and ${cat} stay in front of app windows. Click one to grab or pet it.`,
  };

  return createCard(
    "gap-8",
    createHeading("Desktop Layer"),
    createChoiceRow({
      label: "Window Layer",
      choices: OBJECT_LAYERS,
      value: layer,
      focusPrefix: "obj-layer",
      title:
        `Sets when the tree, snowballs, snowmen, and ${cat} appear in front of windows on every display.`,
      onChange: (next) => {
        if (next !== layer) send({ type: "set_object_layer", layer: next });
      },
    }),
    createNote(
      `${layerNoteMap[layer] || layerNoteMap.behind} The taskbar stays accessible. Hesper and the snowplow pass over windows without blocking clicks.`
    )
  );
}

function renderTreeCard({
  state,
  treeGifts,
  uiState,
  send,
  onSaveGifts,
  getLatestState,
  onRegisterModalUpdater,
  requestRender,
}) {
  const tree = state.tree;
  const savedSize = state.tree_size;
  if (
    uiState.treeSizeDraft != null &&
    (savedSize === uiState.treeSizeDraft ||
      (uiState.treeSizeDraftBase != null && savedSize !== uiState.treeSizeDraftBase))
  ) {
    uiState.treeSizeDraft = null;
    uiState.treeSizeDraftBase = null;
  }
  const percent = uiState.treeSizeDraft != null ? uiState.treeSizeDraft : (savedSize ?? 100);
  const padForGifts = Boolean(treeGifts.enabled && treeGifts.items.length > 0);

  const thumbCanvas = h("canvas", {
    className: "tree-thumb-canvas",
    "aria-hidden": "true",
  });
  const thumbScale = computeTreeThumbScale(percent);
  renderTreeThumbnail(thumbCanvas, tree, {
    width: 96,
    height: 160,
    scale: thumbScale,
    winterSky: true,
    dimmed: !tree.enabled,
    treeGifts,
    padForGifts,
  });

  const thumbWrap = h("div", { className: "tree-thumb-wrap" }, thumbCanvas);

  const openEditor = (initialMode = "ornaments") => {
    openTreeEditorModal(
      tree,
      () => {
        const latest = getLatestState();
        return latest && latest.tree ? latest.tree.enabled : tree.enabled;
      },
      (updated) => send({ type: "set_tree", tree: updated }),
      {
        initialGifts: treeGifts,
        onSaveGifts,
        initialMode,
        onRegisterModalUpdater,
        getLatestState,
      }
    );
  };

  const giftsSummary = formatGiftsSummary(tree, treeGifts);

  const controls = [
    h(
      "div",
      { className: "row", style: { paddingBottom: "6px" } },
      createHeading("Christmas Tree"),
      createButton("Decorate…", {
        compact: true,
        focusId: "tree-edit-btn",
        title: "Decorate ornaments and gift boxes even when the tree is hidden.",
        onClick: () => openEditor("ornaments"),
      })
    ),
    h(
      "div",
      { className: "tree-control-row" },
      createSwitch({
        label: "Show Tree",
        checked: Boolean(tree.enabled),
        focusId: "tree-show-switch",
        title: "Show your Christmas tree on every enabled display.",
        onChange: (enabled) => send({ type: "set_tree", tree: { ...tree, enabled } }),
      })
    ),
    h(
      "div",
      { className: "tree-control-row" },
      createSwitch({
        label: "Plain Tree",
        checked: Boolean(tree.plain),
        focusId: "tree-plain-switch",
        title: "Hide the ornaments, star, lights, and gifts. Snow stays as you set it.",
        onChange: (plain) => send({ type: "set_tree", tree: { ...tree, plain } }),
      })
    ),
    h(
      "div",
      { className: "tree-control-row tree-gifts-row" },
      h(
        "div",
        { className: "tree-gifts-meta" },
        h("span", { className: "tree-gifts-label", text: "Gifts" }),
        h("span", { className: "note tree-gifts-summary", text: giftsSummary })
      ),
      h(
        "div",
        { className: "row-actions" },
        createButton("Edit…", {
          compact: true,
          focusId: "tree-gifts-btn",
          ariaLabel: "Edit gift boxes under the tree",
          title: "Choose gift count, styles, and positions beneath the tree.",
          onClick: () => openEditor("gifts"),
        }),
        createSwitch({
          label: null,
          checked: Boolean(treeGifts.enabled),
          disabled: Boolean(tree.plain),
          inline: true,
          compact: true,
          ariaLabel: "Show gift boxes under the tree",
          title: treeGifts.enabled
            ? "Hide gift boxes under the tree."
            : "Show gift boxes under the tree.",
          focusId: "tree-gifts-toggle",
          onChange: (enabled) => onSaveGifts({ ...treeGifts, enabled }),
        })
      )
    ),
  ];

  if (savedSize != null) {
    const valSpan = h("span", {
      className: "tree-size-val tabular",
      text: `${percent}%`,
      "aria-hidden": "true",
    });

    const resetBtn = createButton(null, {
      ghost: true,
      disabled: percent === 100,
      className: "icon-only",
      ariaLabel: "Reset tree size to 100%",
      title: "Reset tree size to 100%.",
      focusId: "tree-size-reset",
      icon: iconMask("revert", 16, 16),
      onClick: () => {
        if (savedSize === 100) {
          uiState.treeSizeDraft = null;
          uiState.treeSizeDraftBase = null;
          requestRender();
        } else {
          uiState.treeSizeDraftBase = savedSize;
          uiState.treeSizeDraft = 100;
          send({ type: "set_tree_size", percent: 100 });
          requestRender();
        }
      },
    });

    const slider = h("input", {
      type: "range",
      className: "slider-input",
      min: 60,
      max: 150,
      step: 5,
      value: percent,
      "aria-label": "Tree size",
      "aria-valuetext": `${percent} percent`,
      title: "Resize the tree on every display from 60% to 150%.",
      dataset: { focusId: "tree-size-slider" },
      onInput: (e) => {
        const next = Number.parseInt(e.target.value, 10);
        uiState.treeSizeDraftBase = savedSize;
        uiState.treeSizeDraft = next;
        valSpan.textContent = `${next}%`;
        resetBtn.disabled = next === 100;
        e.target.setAttribute("aria-valuetext", `${next} percent`);
        renderTreeThumbnail(thumbCanvas, tree, {
          width: 96,
          height: 160,
          scale: computeTreeThumbScale(next),
          winterSky: true,
          dimmed: !tree.enabled,
          treeGifts,
          padForGifts,
        });
      },
      onChange: (e) => {
        const next = Number.parseInt(e.target.value, 10);
        if (next !== savedSize) {
          uiState.treeSizeDraftBase = savedSize;
          uiState.treeSizeDraft = next;
          send({ type: "set_tree_size", percent: next });
        } else {
          uiState.treeSizeDraft = null;
          uiState.treeSizeDraftBase = null;
          requestRender();
        }
      },
    });

    controls.push(
      h(
        "div",
        { className: "tree-control-row" },
        h("span", { text: "Size", style: { fontSize: "12.5px" } }),
        slider,
        valSpan,
        resetBtn
      )
    );
  }

  const footerNotes = [];
  if (tree.plain) {
    footerNotes.push(
      createNote("Your decorations return just as you left them when you turn off Plain Tree.")
    );
  }
  if (state.paused) {
    footerNotes.push(createNote("Resume effects to see the tree on your desktop."));
  }
  footerNotes.push(
    createNote(
      savedSize != null
        ? "Drag the trunk or branches in any direction on your desktop. Each display remembers its own position."
        : "Enabled displays share one design. Drag the tree left or right on your desktop to move it."
    )
  );
  if (uiState.treePositionReset) {
    footerNotes.push(createNote("Position reset.", "tree-reset-feedback"));
  }

  return createCard(
    "gap-12",
    h(
      "div",
      { className: "tree-card-layout" },
      thumbWrap,
      h("div", { className: "tree-controls-col" }, ...controls)
    ),
    h(
      "div",
      { className: "top-rule" },
      createChoiceRow({
        label: "Light Effect",
        choices: TREE_LIGHT_MODES,
        value: tree.light_mode || "twinkle",
        disabled: Boolean(tree.plain) || tree.lights === "off",
        focusPrefix: "tree-light-mode",
        title:
          tree.lights === "off" && !tree.plain
            ? "The lights are off. Choose Decorate to turn them on."
            : "Choose what the lights on the tree do. They stay steady while reduced motion is on.",
        onChange: (light_mode) => {
          if (light_mode !== tree.light_mode) {
            send({ type: "set_tree", tree: { ...tree, light_mode } });
          }
        },
      })
    ),
    h(
      "div",
      { className: "row-wrap top-rule tree-footer-row", style: { alignItems: "flex-start" } },
      h("div", { className: "col", style: { flex: "1 1 220px", gap: "4px" } }, ...footerNotes),
      savedSize != null
        ? createButton("Reset Position", {
            compact: true,
            focusId: "tree-reset-pos",
            title:
              "Reset the tree’s position on every display. Size and decorations stay the same.",
            onClick: () => {
              send({ type: "reset_tree_positions" });
              if (uiState.treePositionResetTimer != null) {
                clearTimeout(uiState.treePositionResetTimer);
              }
              uiState.treePositionReset = true;
              announceStatus("Position reset.");
              requestRender();
              uiState.treePositionResetTimer = setTimeout(() => {
                uiState.treePositionResetTimer = null;
                uiState.treePositionReset = false;
                requestRender();
              }, 2500);
            },
          })
        : null
    )
  );
}

function renderPostcardCard({ state, postcard, reduceMotion }) {
  const aspectMeta =
    POSTCARD_ASPECTS.find((a) => a.id === postcard.aspect) || POSTCARD_ASPECTS[0];
  const ready = Boolean(postcard.loadedScene) && !postcard.loadError;
  const sceneTitle =
    state.wallpaper_scene && SCENE_BY_ID[state.wallpaper_scene]
      ? SCENE_BY_ID[state.wallpaper_scene].title
      : "Unavailable";

  let stageChild;
  if (postcard.loadError) {
    stageChild = h(
      "div",
      { className: "inline-warning soft", style: { padding: "12px", textAlign: "center" } },
      warningTriangleSvg(16),
      h("span", { text: postcard.loadError })
    );
  } else if (postcard.loadedScene) {
    stageChild = postcard.canvas;
  } else {
    stageChild = h("div", { className: "spinner", "aria-label": "Loading postcard preview" });
  }

  const staticMotionBadge =
    postcard.format === "clip" && reduceMotion && ready
      ? h("span", {
          className: "postcard-motion-badge",
          text: "Static preview (Reduce Motion)",
          title: "Exported MP4 clips still include full snowfall animation.",
        })
      : null;

  const stage = h(
    "div",
    {
      className: "postcard-stage",
      role: "img",
      "aria-label": `Postcard preview, ${sceneTitle}`,
    },
    stageChild,
    staticMotionBadge
  );

  const options = h(
    "div",
    { className: "postcard-options" },
    createSegments({
      label: "Postcard format",
      choices: [
        { id: "picture", title: "Picture" },
        { id: "clip", title: "Clip" },
      ],
      value: postcard.format,
      disabled: postcard.busy,
      focusPrefix: "postcard-format",
      title: "Choose a picture or a silent clip.",
      onChange: (next) => postcard.setFormat(next),
    }),
    createSegments({
      label: "Postcard aspect ratio",
      choices: POSTCARD_ASPECTS,
      value: postcard.aspect,
      disabled: postcard.busy,
      focusPrefix: "postcard-aspect",
      title: "Choose landscape or a centered portrait crop.",
      getTitle: (a) => a.label,
      getSpoken: (a) => a.spoken,
      onChange: (next) => postcard.setAspect(next),
    })
  );

  const lightingRow = h(
    "div",
    { className: "postcard-lighting-row" },
    createChoiceRow({
      label: "Lighting",
      choices: WALLPAPER_TIMES,
      value: postcard.lighting,
      disabled: postcard.busy,
      focusPrefix: "postcard-lighting",
      title: "Preview and export the postcard in automatic, daytime, or night lighting.",
      onChange: (next) => postcard.setLighting(next),
    })
  );

  const clipOptions =
    postcard.format === "clip"
      ? h(
          "div",
          { className: "postcard-clip-options" },
          createSegments({
            label: "Clip duration",
            choices: POSTCARD_CLIP_DURATIONS,
            value: postcard.duration,
            disabled: postcard.busy,
            focusPrefix: "postcard-duration",
            title: "Choose the clip duration.",
            onChange: (next) => postcard.setDuration(next),
          }),
          createSegments({
            label: "Clip frame rate",
            choices: POSTCARD_CLIP_FPS,
            value: postcard.fps,
            disabled: postcard.busy,
            focusPrefix: "postcard-fps",
            title: "Choose the video frame rate.",
            onChange: (next) => postcard.setFps(next),
          })
        )
      : null;

  let actionArea;
  if (postcard.format === "picture") {
    postcard.clearProgressDomRefs();
    const isCopying = postcard.busy && postcard.exportStage === "copying";
    const isSaving = postcard.busy && postcard.exportStage === "saving";
    actionArea = h(
      "div",
      { className: "row-actions postcard-actions" },
      createButton(isCopying ? "Copying…" : "Copy Image", {
        compact: true,
        className: "postcard-action-btn",
        disabled: !ready || postcard.busy,
        focusId: "postcard-copy",
        title: "Copies the full-size PNG to the clipboard.",
        onClick: () => postcard.copyImage(),
      }),
      createButton(isSaving ? "Saving…" : "Save Image…", {
        primary: true,
        compact: true,
        className: "postcard-action-btn",
        disabled: !ready || postcard.busy,
        focusId: "postcard-save-img",
        title: "Save the full-size PNG postcard.",
        onClick: () => postcard.saveImage(),
      })
    );
  } else if (postcard.busy && postcard.exportMode === "clip" && postcard.exportStage === "picking") {
    postcard.clearProgressDomRefs();
    actionArea = h(
      "div",
      { className: "row-start postcard-export-status" },
      h("div", { className: "spinner", "aria-hidden": "true" }),
      createNote("Choose a file location…")
    );
  } else if (postcard.busy && postcard.exportMode === "clip") {
    const pct = Math.round((postcard.exportProgress || 0) * 100);
    const progressFill = h("div", { className: "progress-fill", style: { width: `${pct}%` } });
    const progressTrack = h(
      "div",
      {
        className: "progress-track",
        role: "progressbar",
        "aria-label": "Postcard video export progress",
        "aria-valuemin": "0",
        "aria-valuemax": "100",
        "aria-valuenow": String(pct),
      },
      progressFill
    );
    const progressLabel = h("span", { className: "note tabular", text: `${pct}%` });
    postcard.progressTrackEl = progressTrack;
    postcard.progressFillEl = progressFill;
    postcard.progressLabelEl = progressLabel;
    actionArea = h(
      "div",
      { className: "progress-bar-wrap" },
      progressTrack,
      progressLabel,
      createButton("Cancel", {
        compact: true,
        focusId: "postcard-cancel-export",
        title: "Stops the export and discards the unfinished file.",
        onClick: () => postcard.cancelExport(),
      })
    );
  } else {
    postcard.clearProgressDomRefs();
    actionArea = h(
      "div",
      { className: "row-actions postcard-actions" },
      createButton("Save Video…", {
        primary: true,
        compact: true,
        className: "postcard-action-btn",
        disabled: !ready,
        focusId: "postcard-save-vid",
        title: `Save a silent ${postcard.duration}-second ${postcard.fps} fps H.264 MP4 clip.`,
        onClick: () => postcard.saveVideo(),
      })
    );
  }

  const metaNote =
    postcard.format === "picture"
      ? `PNG, ${aspectMeta.width} × ${aspectMeta.height}`
      : `MP4, ${postcard.duration} s, ${postcard.fps} fps, silent`;

  const notice = postcard.loadError || postcard.message;
  let noticeNode = null;
  if (
    !postcard.busy &&
    postcard.lastSavedKind &&
    !postcard.loadError &&
    !postcard.messageIsError &&
    postcard.message
  ) {
    noticeNode = h(
      "div",
      { className: "postcard-saved-row" },
      createNote(postcard.message),
      h(
        "div",
        { className: "row-actions" },
        createButton("Open", {
          compact: true,
          focusId: "postcard-open-saved",
          onClick: () => postcard.openSaved(),
        }),
        createButton("Show in Folder", {
          compact: true,
          focusId: "postcard-show-saved",
          onClick: () => postcard.showSavedInFolder(),
        })
      )
    );
  } else if (notice) {
    noticeNode = createNote(notice);
  }

  const reduceMotionNote =
    postcard.format === "clip" && reduceMotion
      ? createNote("Reduce Motion pauses the live preview. Exported MP4 clips still animate.")
      : null;

  return createCard(
    "gap-4",
    createHeading("Postcard"),
    stage,
    options,
    lightingRow,
    clipOptions,
    h(
      "div",
      { className: "row-wrap", style: { minHeight: "38px", paddingTop: "4px" } },
      createNote(metaNote, "tabular"),
      actionArea
    ),
    noticeNode,
    reduceMotionNote,
    createNote(
      "Made from your Mistle scene and objects. Your windows and personal wallpaper stay private."
    )
  );
}

function renderRecipeCard({ state, treeGifts, uiState, send, requestRender }) {
  const code = state.recipe;
  const trial = state.recipe_trial;

  if (uiState.recipeCopied && uiState.recipeCopiedCode !== code) {
    if (uiState.recipeCopiedTimer != null) {
      clearTimeout(uiState.recipeCopiedTimer);
      uiState.recipeCopiedTimer = null;
    }
    uiState.recipeCopied = false;
    uiState.recipeCopiedCode = null;
  }

  if (trial && trial.recipe) {
    uiState.recipeFeedback = null;
    uiState.pendingRecipeTryUntil = 0;
    const r = trial.recipe;
    const miniTree = h("canvas", {
      className: "recipe-tree-canvas",
      "aria-hidden": "true",
    });
    renderTreeThumbnail(miniTree, r.tree, {
      width: 56,
      height: 64,
      scale: 0.26,
      winterSky: true,
      dimmed: !r.tree.enabled,
      treeGifts,
      padForGifts: Boolean(treeGifts && treeGifts.enabled && treeGifts.items.length > 0),
    });

    const sceneTitle = SCENE_BY_ID[r.scene] ? SCENE_BY_ID[r.scene].title : r.scene;
    const windLabel = r.wind_resting ? "Resting breeze" : r.wind;
    const treeLabel = r.tree.enabled ? "Tree shown" : "Tree hidden";
    const styleLabel = titleOf(SNOWMAN_STYLES, r.snowman_style);
    const flakeLabel = titleOf(FLAKE_MODES, r.flake_mode);

    return createCard(
      "gap-8",
      createHeading("Winter Recipe"),
      h(
        "div",
        { className: "recipe-summary" },
        miniTree,
        h(
          "div",
          { className: "col", style: { gap: "2px" } },
          h("div", { style: { fontWeight: "600", fontSize: "13px" }, text: sceneTitle }),
          h("div", { style: { fontSize: "12px" }, text: `${r.density}, ${windLabel}` }),
          createNote(`${treeLabel}, ${styleLabel} snowman, ${flakeLabel} flakes`)
        )
      ),
      h(
        "div",
        { className: "row-actions" },
        createButton("Apply", {
          primary: true,
          compact: true,
          focusId: "recipe-trial-apply",
          title: "Replaces your tree, scene, and weather with this recipe.",
          onClick: () => {
            uiState.recipeInput = "";
            uiState.recipeFeedback = null;
            send({ type: "apply_recipe", code: trial.code });
          },
        }),
        createButton("Cancel", {
          compact: true,
          focusId: "recipe-trial-cancel",
          title: "Returns to your own weather.",
          onClick: () => send({ type: "end_preview" }),
        })
      ),
      createNote(
        "Your desktop shows this recipe’s weather. Its tree and scene change when you apply it."
      )
    );
  }

  const recipeFeedbackEl = h("div", {
    className: "recipe-feedback-wrap",
    hidden: !uiState.recipeFeedback,
  });

  const renderRecipeFeedback = () => {
    while (recipeFeedbackEl.firstChild) {
      recipeFeedbackEl.removeChild(recipeFeedbackEl.firstChild);
    }
    if (!uiState.recipeFeedback) {
      recipeFeedbackEl.hidden = true;
      return;
    }
    recipeFeedbackEl.hidden = false;
    if (uiState.recipeFeedback.isError) {
      recipeFeedbackEl.appendChild(
        h(
          "div",
          { className: "inline-warning recipe-feedback", role: "alert" },
          warningTriangleSvg(15),
          h("span", { text: uiState.recipeFeedback.text })
        )
      );
    } else {
      recipeFeedbackEl.appendChild(createNote(uiState.recipeFeedback.text, "recipe-feedback"));
    }
  };
  renderRecipeFeedback();

  const tryInput = () => {
    const trimmed = String(uiState.recipeInput || "").trim();
    if (!trimmed) return;
    const code = trimmed.replace(/[\s-]+/g, "");
    if (!looksLikeRecipeCodeFormat(code)) {
      uiState.recipeFeedback = {
        text: "That isn’t a Mistle recipe code. Check it and try again.",
        isError: true,
      };
      renderRecipeFeedback();
      announceStatus(uiState.recipeFeedback.text);
      return;
    }
    uiState.recipeFeedback = null;
    renderRecipeFeedback();
    uiState.pendingRecipeTryUntil = Date.now() + 5000;
    send({ type: "preview_recipe", code });
  };

  const tryBtn = createButton("Try", {
    compact: true,
    disabled: !String(uiState.recipeInput || "").trim(),
    focusId: "recipe-try-btn",
    title: "Shows the recipe’s weather without saving anything.",
    onClick: tryInput,
  });

  const inputEl = h("input", {
    id: "recipe-code-input",
    type: "text",
    className: "text-input mono recipe-code-input",
    placeholder: "MIST-XXXX-XXXX-XXXX-XXXX",
    value: uiState.recipeInput || "",
    "aria-label": "Recipe code to try",
    dataset: { focusId: "recipe-input" },
    onInput: (e) => {
      uiState.recipeInput = e.target.value;
      tryBtn.disabled = !e.target.value.trim();
      if (uiState.recipeFeedback) {
        uiState.recipeFeedback = null;
        renderRecipeFeedback();
      }
    },
    onKeyDown: (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        tryInput();
      }
    },
  });

  const pasteBtn = createButton("Paste", {
    compact: true,
    focusId: "recipe-paste-btn",
    title: "Paste a recipe code from the Windows clipboard.",
    onClick: async () => {
      const text = await requestReadClipboardText();
      if (text && text.trim()) {
        uiState.recipeInput = text.trim();
        uiState.recipeFeedback = null;
        requestRender("recipe-input");
      } else {
        uiState.recipeFeedback = {
          text: "Clipboard is empty. Copy a Mistle recipe code first.",
          isError: false,
        };
        renderRecipeFeedback();
        announceStatus(uiState.recipeFeedback.text);
      }
    },
  });

  return createCard(
    "gap-4",
    createHeading("Winter Recipe"),
    h(
      "div",
      { className: "recipe-row" },
      h("span", { className: "recipe-row-label", text: "Your Recipe" }),
      h("span", { className: "recipe-code tabular selectable", text: code, title: code }),
      createButton(uiState.recipeCopied ? "Copied" : "Copy", {
        compact: true,
        className: "recipe-copy-btn",
        focusId: "recipe-copy-btn",
        ariaLabel: "Copy your recipe code",
        icon: iconMask("copy", 14, 14),
        onClick: async () => {
          const res = await requestCopyText(code);
          if (res && res.ok) {
            if (uiState.recipeCopiedTimer != null) {
              clearTimeout(uiState.recipeCopiedTimer);
              uiState.recipeCopiedTimer = null;
            }
            uiState.recipeCopied = true;
            uiState.recipeCopiedCode = code;
            uiState.recipeFeedback = null;
            announceStatus("Recipe code copied.");
            requestRender();
            uiState.recipeCopiedTimer = setTimeout(() => {
              uiState.recipeCopiedTimer = null;
              uiState.recipeCopied = false;
              uiState.recipeCopiedCode = null;
              requestRender();
            }, 1800);
          } else {
            uiState.recipeCopied = false;
            uiState.recipeCopiedCode = null;
            uiState.recipeFeedback = {
              text: (res && res.error) || "Couldn’t copy the recipe code.",
              isError: true,
            };
            renderRecipeFeedback();
            announceStatus(uiState.recipeFeedback.text);
          }
        },
      })
    ),
    h(
      "div",
      { className: "recipe-try-block top-rule-tight" },
      h("label", {
        className: "recipe-try-label",
        for: "recipe-code-input",
        text: "Try a Recipe",
      }),
      h("div", { className: "recipe-try-row" }, inputEl, pasteBtn, tryBtn),
      recipeFeedbackEl
    ),
    createNote(
      "A recipe carries your tree, scene, and weather. Trying one changes nothing until you apply it."
    )
  );
}

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });

function renderCatName(cat, uiState, send) {
  const counter = h("span", { className: "cat-name-count", id: "cat-name-count" });
  const error = h("p", { className: "field-hint-error", id: "cat-name-error", role: "alert" });
  const input = h("input", {
    id: "cat-name",
    type: "text",
    className: "text-input",
    dataset: { focusId: "cat-name" },
    placeholder: cat.placeholder,
    disabled: !cat.enabled,
    value: uiState.catNameDraft ?? (cat.name === cat.placeholder ? "" : cat.name),
    "aria-label": "Cat Name",
    "aria-describedby": "cat-name-count cat-name-error",
    onInput() {
      uiState.catNameDraft = input.value;
      validate();
    },
    onKeyDown(event) {
      if (event.key === "Enter" && !event.isComposing) {
        event.preventDefault();
        commit();
      }
    },
    onBlur() {
      // A state refresh replaces the input and restores focus in the same turn.
      queueMicrotask(() => {
        if (!input.isConnected && document.activeElement?.id === "cat-name") return;
        commit();
      });
    },
  });

  function validate() {
    const value = input.value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
    const count = Array.from(graphemes.segment(value)).length;
    counter.textContent = count ? `${count}/${cat.limit}` : "";
    const message = /[\p{Cc}\p{Zl}\p{Zp}]/u.test(input.value)
      ? "Use a single line without control characters."
      : count > cat.limit || new TextEncoder().encode(value).length > 4096
        ? `Use up to ${cat.limit} characters.` : "";
    error.hidden = !message;
    error.textContent = message;
    input.setAttribute("aria-invalid", String(Boolean(message)));
    return message ? null : value;
  }

  function commit() {
    if (uiState.catNameDraft == null) return;
    const name = validate();
    if (name == null) return;
    uiState.catNameDraft = null;
    input.value = name === cat.placeholder ? "" : name;
    validate();
    if ((name || cat.placeholder) !== cat.name) send({ type: "set_cat_name", name });
  }

  validate();
  return h("div", { className: "col" },
    h("div", { className: `choice-row${cat.enabled ? "" : " disabled"}` },
      h("label", { className: "choice-row-label", for: "cat-name", text: "Name" }),
      h("div", { className: "choice-row-picker cat-name-input" }, input, counter)
    ),
    error
  );
}

function renderCatCard({ cat, uiState, send }) {
  const children = [
    h(
      "div",
      { className: "activity-header" },
      h(
        "div",
        { className: "activity-info" },
        iconImg("tile-cat", 68, 46, { muted: !cat.enabled, className: "activity-tile-icon" }),
        createHeading("Cat")
      ),
      h(
        "div",
        { className: "activity-actions" },
        createSwitch({
          label: null,
          checked: cat.enabled,
          inline: true,
          compact: true,
          ariaLabel: "Desktop Cat",
          focusId: "cat-enabled",
          onChange: (enabled) => send({ type: "set_cat_enabled", enabled }),
        })
      )
    ),
    createNote(cat.note, "activity-description"),
    h(
      "div",
      { className: "top-rule col gap-8" },
      cat.name != null && cat.placeholder && cat.limit ? renderCatName(cat, uiState, send) : null,
      createChoiceRow({
        label: "Coat",
        choices: CAT_COATS,
        value: cat.coat,
        disabled: !cat.enabled,
        focusPrefix: "cat-coat",
        getSwatch: (c) => c.swatch,
        onChange: (coat) => {
          if (cat.enabled && coat !== cat.coat) {
            send({ type: "set_cat_coat", coat });
          }
        },
      })
    ),
  ];

  if (cat.cozyBox != null) {
    const note = createNote(`A gift box with a soft blanket. ${cat.name ?? "The cat"} naps in it now and then. Drag it to where you want it.`);
    note.id = "cozy-box-note";
    children.push(
      h(
        "div",
        { className: "col top-rule", style: { gap: "4px" } },
        createSwitch({
          label: "Cozy Box",
          checked: cat.cozyBox,
          disabled: !cat.enabled,
          ariaLabel: "Cozy Box",
          ariaDescribedBy: note.id,
          focusId: "cozy-box",
          onChange: (on) => send({ type: "set_cozy_box", on }),
        }),
        note
      )
    );
  }

  if (cat.purr != null) {
    const note = createNote(`A quiet purr when ${cat.name ?? "Kiri"} is petted or falls asleep. Mistle makes no other sound.`);
    note.id = "cat-purr-note";
    children.push(
      h(
        "div",
        { className: "col top-rule", style: { gap: "4px" } },
        createSwitch({
          label: "Kiri's Purr",
          checked: cat.purr,
          disabled: !cat.enabled,
          ariaLabel: "Kiri's Purr",
          ariaDescribedBy: note.id,
          focusId: "cat-purr",
          onChange: (on) => send({ type: "set_cat_purr", on }),
        }),
        note
      )
    );
  }

  return createCard("gap-8", ...children);
}

function renderVisitorCard({ visitor, send }) {
  const actionBtn = visitor.canEnd
    ? createButton("End Visit", {
        primary: true,
        compact: true,
        ariaLabel: "End Hesper’s Visit",
        title: "Leaves the snow and footprints in place.",
        focusId: "hesper-end",
        onClick: () => send({ type: "end_hesper_visit" }),
      })
    : createButton("Invite Hesper", {
        compact: true,
        disabled: visitor.status !== null,
        title: visitor.hint,
        focusId: "hesper-invite",
        onClick: () => send({ type: "invite_hesper" }),
      });

  const children = [
    h(
      "div",
      { className: "activity-header" },
      h(
        "div",
        { className: "activity-info" },
        iconImg("tile-hesper", 68, 46, { className: "activity-tile-icon" }),
        createHeading("Hesper")
      ),
      h("div", { className: "activity-actions" }, actionBtn)
    ),
    createNote(visitor.status || visitor.hint, "activity-description"),
  ];

  if (visitor.automatic !== null) {
    children.push(
      h(
        "div",
        { className: "col top-rule", style: { gap: "4px" } },
        createSwitch({
          label: "Surprise Visits",
          checked: Boolean(visitor.automatic),
          ariaLabel: "Surprise Visits from Hesper",
          focusId: "hesper-auto",
          onChange: (enabled) => send({ type: "set_hesper_auto", enabled }),
        }),
        createNote(visitor.footnote)
      )
    );
  }

  return createCard("gap-8", ...children);
}

function renderSnowplowCard({ snowplow, send }) {
  const subtitle = snowplow.status || "Clears snow from the bottom of your screen.";
  return createCard(
    "gap-8",
    h(
      "div",
      { className: "activity-header" },
      h(
        "div",
        { className: "activity-info" },
        iconImg("tile-plow", 68, 46, {
          muted: snowplow.status !== null,
          className: "activity-tile-icon",
        }),
        createHeading("Snowplow")
      ),
      h(
        "div",
        { className: "activity-actions" },
        createButton("Run Snowplow", {
          compact: true,
          disabled: snowplow.status !== null,
          title: snowplow.runHint,
          focusId: "snowplow-run",
          onClick: () => send({ type: "run_snowplow" }),
        })
      )
    ),
    createNote(subtitle, "activity-description"),
    h(
      "div",
      { className: "col top-rule", style: { gap: "4px" } },
      createSwitch({
        label: "Run Automatically",
        checked: snowplow.automatic,
        ariaLabel: "Run Automatically, Snowplow",
        focusId: "snowplow-auto",
        onChange: (on) => send({ type: "set_snowplow_auto", on }),
      }),
      createNote(
        "The plow clears the top of the taskbar or the bottom of the screen after every 12 minutes of snow, and takes snowballs and snowmen in its way along. It waits while Mistle saves power or animation effects are off."
      )
    )
  );
}
