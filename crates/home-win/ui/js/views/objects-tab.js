/**
 * Tab 2 — Objects (Desktop Objects: Snowballs, Memory, Christmas Tree with Gift Boxes,
 * Cat, Hesper, Snowplow, Desktop Layer; Share & Export: Postcard, Winter Recipe).
 */

import { lower, spoken, tr, word } from "../words.js";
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
  removalMessage,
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
  POSTCARD_DURATION,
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
  if (tree && tree.plain) return tr("Hidden");
  if (!treeGifts || !treeGifts.enabled) return tr("Gifts off");
  const count = Array.isArray(treeGifts.items) ? treeGifts.items.length : 0;
  if (count === 0) return tr("0 gifts");
  return count === 1 ? tr("1 gift") : tr("{0} gifts", count);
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

    this.clockLight = null; // the Auto light last drawn from the clock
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

  get messageText() {
    return this.message && !this.messageIsError ? tr(this.message) : this.message;
  }

  get busy() {
    return this.exportMode !== null;
  }

  get lightIsStale() {
    return this.clockLight !== null && this.clockLight !== postcardLightAt();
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
      this.progressLabelEl.textContent = tr("{0}%", pct);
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
    this.clockLight = null;
    if (this.lighting === "day" || this.lighting === "night") {
      light = this.lighting;
    } else if (wallpaperTimeMode === "day" || wallpaperTimeMode === "night") {
      light = wallpaperTimeMode;
    } else {
      light = this.clockLight = postcardLightAt();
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
          this.loadError = err && err.message ? err.message : tr("Couldn’t draw the postcard.");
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
    // The snow of a saved picture doesn't depend on the length chosen for a clip.
    const duration = this.format === "clip" ? this.duration : POSTCARD_DURATION;
    const rKey = `${this.loadedKey}:${this.aspect}:${duration}`;
    if (this.previewRendererKey !== rKey || !this.previewRenderer) {
      this.previewRenderer = new PostcardRenderer(this.loadedScene, this.aspect, true, duration);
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

  // Each export keeps the scene it was started with, as a repaint may load another one meanwhile.
  async copyImage() {
    const scene = this.loadedScene;
    if (this.busy || !scene) return;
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
      const pngBase64 = renderPostcardPngBase64(scene, this.aspect);
      const res = await requestCopyPng(pngBase64);
      if (res.ok) {
        this.message = word("Picture copied.");
        this.messageIsError = false;
      } else {
        this.message = res.error || tr("Couldn’t copy the picture.");
        this.messageIsError = true;
      }
      announceStatus(this.messageText);
    } catch (err) {
      this.message = err && err.message ? err.message : tr("Couldn’t copy the picture.");
      this.messageIsError = true;
      announceStatus(this.messageText);
    } finally {
      this.exportMode = null;
      this.exportStage = null;
      this.exportProgress = null;
      this.onChange();
    }
  }

  async saveImage() {
    const scene = this.loadedScene;
    if (this.busy || !scene) return;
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
      const pngBase64 = renderPostcardPngBase64(scene, this.aspect);
      const res = await requestSavePng(tr("Postcard.png"), pngBase64);
      if (res.ok) {
        this.lastSavedKind = "picture";
        this.message = word("Postcard image saved.");
        this.messageIsError = false;
        announceStatus(this.messageText);
      } else if (res.error) {
        this.lastSavedKind = null;
        this.message = res.error;
        this.messageIsError = true;
        announceStatus(this.messageText);
      }
    } catch (err) {
      this.lastSavedKind = null;
      this.message = err && err.message ? err.message : tr("Couldn’t draw the postcard.");
      this.messageIsError = true;
      announceStatus(this.messageText);
    } finally {
      this.exportMode = null;
      this.exportStage = null;
      this.exportProgress = null;
      this.onChange();
    }
  }

  async saveVideo() {
    const scene = this.loadedScene;
    if (this.busy || !scene) return;
    this.message = null;
    this.messageIsError = false;
    this.lastSavedKind = null;
    this.exportMode = "clip";
    this.exportStage = "picking";
    this.exportProgress = 0;
    this.stopAnimation();
    this.onChange();

    await nextMacrotask();
    try {
      this.activeMp4 = startPostcardMp4Export(scene, this.aspect, {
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
            this.message = word("Postcard video saved.");
            this.messageIsError = false;
            announceStatus(this.messageText);
          } else if (cancelled) {
            this.lastSavedKind = null;
            if (wasEncoding) {
              this.message = word("Export canceled.");
              this.messageIsError = false;
              announceStatus(this.messageText);
            } else {
              // User cancelled the OS Save File dialog before encoding began.
              this.message = null;
              this.messageIsError = false;
            }
          } else {
            this.lastSavedKind = null;
            this.message =
              error || tr("Couldn’t finish the clip. Check available disk space and try again.");
            this.messageIsError = true;
            announceStatus(this.messageText);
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
      this.message = err && err.message ? err.message : tr("Couldn’t start video export.");
      this.messageIsError = true;
      announceStatus(this.messageText);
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
      announceStatus(this.messageText);
      this.onChange();
    }
  }

  async showSavedInFolder() {
    const res = await requestShowLastSavedPostcard();
    if (res && !res.ok && res.error) {
      this.message = res.error;
      this.messageIsError = true;
      announceStatus(this.messageText);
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
  const memory = state.memory;
  const memoryKey = memory ? JSON.stringify({ density: memory.density, wind: memory.wind }) : null;
  const activePreview = Boolean(state.previewing) && !state.recipe_trial;
  if (uiState.memoryTrying) {
    if (uiState.lastMemoryKey !== memoryKey) {
      uiState.memoryTrying = false;
      if (activePreview) send({ type: "end_preview" });
    } else if (uiState.lastMemoryPreviewing && !activePreview) {
      uiState.memoryTrying = false;
    }
  }
  uiState.lastMemoryKey = memoryKey;
  uiState.lastMemoryPreviewing = activePreview;
  if (memory) {
    objectCards.push(renderMemoryCard({ state, uiState, send, requestRender }));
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
    nodes.push(h("div", { className: "section-label", text: tr("Desktop Objects") }));
    nodes.push(...objectCards);
  }

  // --- Section 2: Share & Export ---
  nodes.push(h("div", { className: "section-label", text: tr("Share & Export") }));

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
    const actionItems = [createHeading(tr("Snowballs"))];

    if (controls.screens.length > 1 && controls.screen) {
      if (controls.screens.length <= 3) {
        actionItems.push(
          h(
            "div",
            { className: "col snowball-screen-picker", style: { gap: "6px" } },
            h("span", { className: "field-label", text: tr("Display"), "aria-hidden": "true" }),
            createSegments({
              label: tr("Display for snowball actions"),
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
            "aria-label": tr("Display for snowball actions"),
            style: { minWidth: "176px", maxWidth: "100%" },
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
            { className: "row-wrap", style: { minHeight: "34px" } },
            h("span", { text: tr("Display"), "aria-hidden": "true" }),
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
        "aria-label": tr("Make a Snowball. {0}", controls.makeHint),
        dataset: { focusId: "snowball-make" },
        onClick: () => send(withScreen("make_snowball")),
      },
      iconImg("tile-ball", 72, 48),
      h("span", { text: tr("Make a Snowball") })
    );

    const stackBtn = createButton(tr("Stack Snowballs"), {
      wide: true,
      tall: true,
      className: "snowball-action-btn",
      disabled: !controls.canStack,
      title: controls.stackHint,
      focusId: "snowball-stack",
      onClick: () => send(withScreen("stack_snowballs")),
    });

    const separateBtn = createButton(tr("Take Apart"), {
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
    sections.push(createHeading(tr("Snowballs")));
  }

  if (state.snowman_style != null) {
    const style = state.snowman_style;
    const styleHintMap = {
      plain: tr("All snowmen are plain stacks of snowballs."),
      top_hat: tr("All snowmen wear a snow-dusted top hat and a red scarf."),
      beanie: tr("All snowmen wear a blue beanie and a blue scarf."),
    };
    sections.push(
      h(
        "div",
        {
          className: controls ? "col top-rule" : "col",
          style: { gap: "8px" },
        },
        createChoiceRow({
          label: tr("Snowman Style"),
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
            ? tr("Stack up to three snowballs. This style applies to all snowmen.")
            : tr("Choose Make a Snowball in the system tray. Roll it through snow to grow it, and drop one snowball onto another to stack up to three. Lift the top ball to take them apart. This style applies to all snowmen.")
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
          onClick: () => openConfirmDialog(() => {
            // Safe confirm dialog: Cancel FIRST (default focus), destructive actions AFTER.
            const buttons = [{ label: tr("Cancel"), role: "cancel", primary: true }];
            if (removal.offerHere) {
              buttons.push({
                label: tr("Remove from This Display"),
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
                label: tr("Remove from All Displays"),
                destructive: true,
                onClick: () => send({ type: "remove_snowballs", all: true, confirmed: state.snowballs }),
              });
            }
            return {
              title: tr("Remove snowballs and snowmen?"),
              message: removalMessage(removal),
              buttons,
              stacked: buttons.length >= 3,
            };
          }),
        },
        iconImg("tile-clear", 64, 42),
        h("span", { text: removal.buttonTitle })
      );
      removeBlock.push(removeBtn);
    }

    if (state.restored_snowballs) {
      removeBlock.push(createNote(tr("Restored {0}.", describeSnowballs(state.restored_snowballs))));
    }

    const undo = computeSnowballUndo(state);
    if (undo) {
      removeBlock.push(
        h(
          "div",
          { className: "row" },
          createNote(undo.message),
          createButton(tr("Undo"), {
            compact: true,
            disabled: !undo.canRestore,
            ariaLabel: tr("Undo Remove Snowballs"),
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
  const canvas = h("canvas", {
    className: "memory-canvas",
    role: "img",
    "aria-label":
      memory.style === "plain"
        ? tr("Plain snowman")
        : tr("Snowman in a {0}", lower(titleOf(SNOWMAN_STYLES, memory.style))),
  });
  renderMemoryPrint(canvas, memory);

  const actions = [];
  if (!memory.kept) {
    actions.push(
      createButton(tr("Keep"), {
        primary: true,
        compact: true,
        focusId: "memory-keep",
        title: tr("Replaces any memory you kept before."),
        onClick: () => send({ type: "keep_memory" }),
      })
    );
  }

  const trying = uiState.memoryTrying;
  actions.push(
    createButton(trying ? tr("End Preview") : tr("Try This Weather"), {
      primary: trying,
      compact: true,
      className: trying ? "memory-preview-active" : "",
      focusId: "memory-try",
      title: trying
        ? tr("Returns to your weather.")
        : tr("Previews {0} snow and the {1} wind preset.", lower(tr(memory.density)), tr(memory.wind)),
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
    createButton(tr("Forget"), {
      destructive: true,
      compact: true,
      focusId: "memory-forget",
      ariaLabel: tr("Forget this memory"),
      onClick: () => {
        if (memory.kept) {
          openConfirmDialog(() => ({
            title: tr("Forget this memory?"),
            message: tr("This will permanently remove the memory you kept."),
            buttons: [
              { label: tr("Cancel"), role: "cancel", primary: true },
              { label: tr("Forget"), destructive: true, onClick: doForget },
            ],
          }));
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
        createHeading(memory.kept ? tr("Kept Memory") : tr("New Memory")),
        h("p", { style: { margin: 0, fontSize: "12px" }, text: computeMemorySentence(memory) }),
        h("div", { className: "row-actions", style: { paddingTop: "6px" } }, ...actions)
      )
    ),
    createNote(
      memory.kept
        ? tr("Mistle keeps one snowman memory at a time.")
        : tr("Keep saves one snowman memory, replacing any earlier one.")
    )
  );
}

function renderDesktopLayerCard({ state, send }) {
  const layer = state.object_layer;
  const cat = state.cat_name;
  const layerNoteMap = {
    behind: tr("The tree, snowballs, and snowmen stay behind app windows."),
    moving:
      tr("Dragging the tree, a snowball, or a snowman brings it in front of windows. Thrown snowballs stay there until they land."),
    front:
      cat == null
        ? tr("The tree, snowballs, snowmen, and the cat stay in front of app windows. Click one to grab or pet it.")
        : tr("The tree, snowballs, snowmen, and {0} stay in front of app windows. Click one to grab or pet it.", cat),
  };

  return createCard(
    "gap-8",
    createHeading(tr("Desktop Layer")),
    createChoiceRow({
      label: tr("Window Layer"),
      choices: OBJECT_LAYERS,
      value: layer,
      focusPrefix: "obj-layer",
      title: cat == null
        ? tr("Sets when the tree, snowballs, snowmen, and the cat appear in front of windows on every display.")
        : tr("Sets when the tree, snowballs, snowmen, and {0} appear in front of windows on every display.", cat),
      onChange: (next) => {
        if (next !== layer) send({ type: "set_object_layer", layer: next });
      },
    }),
    createNote(
      (layerNoteMap[layer] || layerNoteMap.behind) + " " +
      tr("The taskbar stays accessible. Hesper and the snowplow pass over windows without blocking clicks.")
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
      createHeading(tr("Christmas Tree")),
      createButton(tr("Decorate…"), {
        compact: true,
        focusId: "tree-edit-btn",
        title: tr("Decorate ornaments and gift boxes even when the tree is hidden."),
        onClick: () => openEditor("ornaments"),
      })
    ),
    h(
      "div",
      { className: "tree-control-row" },
      createSwitch({
        label: tr("Show Tree"),
        checked: Boolean(tree.enabled),
        focusId: "tree-show-switch",
        title: tr("Show your Christmas tree on every enabled display."),
        onChange: (enabled) => send({ type: "set_tree", tree: { ...tree, enabled } }),
      })
    ),
    h(
      "div",
      { className: "tree-control-row" },
      createSwitch({
        label: tr("Plain Tree"),
        checked: Boolean(tree.plain),
        focusId: "tree-plain-switch",
        title: tr("Hide the ornaments, star, lights, and gifts. Snow stays as you set it."),
        onChange: (plain) => send({ type: "set_tree", tree: { ...tree, plain } }),
      })
    ),
    h(
      "div",
      { className: "tree-control-row tree-gifts-row" },
      h(
        "div",
        { className: "tree-gifts-meta" },
        h("span", { className: "tree-gifts-label", text: tr("Gifts") }),
        h("span", { className: "note tree-gifts-summary", text: giftsSummary })
      ),
      h(
        "div",
        { className: "row-actions" },
        createButton(tr("Edit…"), {
          compact: true,
          focusId: "tree-gifts-btn",
          ariaLabel: tr("Edit gift boxes under the tree"),
          title: tr("Choose gift count, styles, and positions beneath the tree."),
          onClick: () => openEditor("gifts"),
        }),
        createSwitch({
          label: null,
          checked: Boolean(treeGifts.enabled),
          disabled: Boolean(tree.plain),
          inline: true,
          compact: true,
          ariaLabel: tr("Show gift boxes under the tree"),
          title: treeGifts.enabled
            ? tr("Hide gift boxes under the tree.")
            : tr("Show gift boxes under the tree."),
          focusId: "tree-gifts-toggle",
          onChange: (enabled) => onSaveGifts({ ...treeGifts, enabled }),
        })
      )
    ),
  ];

  if (savedSize != null) {
    const valSpan = h("span", {
      className: "tree-size-val tabular",
      text: tr("{0}%", percent),
      "aria-hidden": "true",
    });

    const resetBtn = createButton(null, {
      ghost: true,
      disabled: percent === 100,
      className: "icon-only",
      ariaLabel: tr("Reset tree size to 100%"),
      title: tr("Reset tree size to 100%."),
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
      "aria-label": tr("Tree size"),
      "aria-valuetext": tr("{0} percent", percent),
      title: tr("Resize the tree on every display from 60% to 150%."),
      dataset: { focusId: "tree-size-slider" },
      onInput: (e) => {
        const next = Number.parseInt(e.target.value, 10);
        uiState.treeSizeDraftBase = savedSize;
        uiState.treeSizeDraft = next;
        valSpan.textContent = tr("{0}%", next);
        resetBtn.disabled = next === 100;
        e.target.setAttribute("aria-valuetext", tr("{0} percent", next));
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
        h("span", { text: tr("Size"), style: { fontSize: "12.5px" } }),
        slider,
        valSpan,
        resetBtn
      )
    );
  }

  const footerNotes = [];
  if (tree.plain) {
    footerNotes.push(
      createNote(tr("Your decorations return just as you left them when you turn off Plain Tree."))
    );
  }
  if (state.paused) {
    footerNotes.push(createNote(tr("Resume effects to see the tree on your desktop.")));
  }
  footerNotes.push(
    createNote(
      savedSize != null
        ? tr("Drag the trunk or branches in any direction on your desktop. Each display remembers its own position.")
        : tr("Enabled displays share one design. Drag the tree left or right on your desktop to move it.")
    )
  );
  if (uiState.treePositionReset) {
    footerNotes.push(createNote(tr("Position reset."), "tree-reset-feedback"));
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
        label: tr("Light Effect"),
        extraClass: "tree-light-mode",
        choices: TREE_LIGHT_MODES,
        value: tree.light_mode || "twinkle",
        disabled: Boolean(tree.plain) || tree.lights === "off",
        focusPrefix: "tree-light-mode",
        title:
          tree.lights === "off" && !tree.plain
            ? tr("The lights are off. Choose Decorate to turn them on.")
            : tr("Choose what the lights on the tree do. They stay steady while reduced motion is on."),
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
        ? createButton(tr("Reset Position"), {
            compact: true,
            focusId: "tree-reset-pos",
            title:
              tr("Reset the tree’s position on every display. Size and decorations stay the same."),
            onClick: () => send({ type: "reset_tree_positions" }),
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
      ? tr(SCENE_BY_ID[state.wallpaper_scene].title)
      : tr("Unavailable");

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
    stageChild = h("div", { className: "spinner", "aria-label": tr("Loading postcard preview") });
  }

  const staticMotionBadge =
    postcard.format === "clip" && reduceMotion && ready
      ? h("span", {
          className: "postcard-motion-badge",
          text: tr("Static preview (Reduce Motion)"),
          title: tr("Exported MP4 clips still include full snowfall animation."),
        })
      : null;

  const stage = h(
    "div",
    {
      className: "postcard-stage",
      tabIndex: -1,
      dataset: { focusId: "postcard-stage" },
      role: "img",
      "aria-label": tr("Postcard preview, {0}", sceneTitle),
    },
    stageChild,
    staticMotionBadge
  );

  const options = h(
    "div",
    { className: "postcard-options" },
    createSegments({
      label: tr("Postcard format"),
      choices: [
        { id: "picture", title: word("Picture") },
        { id: "clip", title: word("Clip") },
      ],
      value: postcard.format,
      disabled: postcard.busy,
      focusPrefix: "postcard-format",
      title: tr("Choose a picture or a silent clip."),
      onChange: (next) => postcard.setFormat(next),
    }),
    createSegments({
      label: tr("Postcard aspect ratio"),
      choices: POSTCARD_ASPECTS,
      value: postcard.aspect,
      disabled: postcard.busy,
      focusPrefix: "postcard-aspect",
      title: tr("Choose landscape or a centered portrait crop."),
      getTitle: (a) => tr(a.label),
      getSpoken: (a) => tr(a.spoken),
      onChange: (next) => postcard.setAspect(next),
    })
  );

  const lightingRow = h(
    "div",
    { className: "postcard-lighting-row" },
    createChoiceRow({
      label: tr("Lighting"),
      choices: WALLPAPER_TIMES,
      value: postcard.lighting,
      disabled: postcard.busy,
      focusPrefix: "postcard-lighting",
      title: tr("Preview and export the postcard in automatic, daytime, or night lighting."),
      onChange: (next) => postcard.setLighting(next),
    })
  );

  const clipOptions =
    postcard.format === "clip"
      ? h(
          "div",
          { className: "postcard-clip-options" },
          createSegments({
            label: tr("Clip duration"),
            choices: POSTCARD_CLIP_DURATIONS,
            getTitle: ({ id }) => tr("{0}s", id),
            value: postcard.duration,
            disabled: postcard.busy,
            focusPrefix: "postcard-duration",
            title: tr("Choose the clip duration."),
            onChange: (next) => postcard.setDuration(next),
          }),
          createSegments({
            label: tr("Clip frame rate"),
            choices: POSTCARD_CLIP_FPS,
            getTitle: ({ id }) => tr("{0} fps", id),
            value: postcard.fps,
            disabled: postcard.busy,
            focusPrefix: "postcard-fps",
            title: tr("Choose the video frame rate."),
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
      createButton(isCopying ? tr("Copying…") : tr("Copy Image"), {
        compact: true,
        className: "postcard-action-btn",
        disabled: !ready || postcard.busy,
        focusId: "postcard-copy",
        title: tr("Copies the full-size PNG to the clipboard."),
        onClick: () => postcard.copyImage(),
      }),
      createButton(isSaving ? tr("Saving…") : tr("Save Image…"), {
        primary: true,
        compact: true,
        className: "postcard-action-btn",
        disabled: !ready || postcard.busy,
        focusId: "postcard-save-img",
        title: tr("Save the full-size PNG postcard."),
        onClick: () => postcard.saveImage(),
      })
    );
  } else if (postcard.busy && postcard.exportMode === "clip" && postcard.exportStage === "picking") {
    postcard.clearProgressDomRefs();
    actionArea = h(
      "div",
      { className: "row-start postcard-export-status" },
      h("div", { className: "spinner", "aria-hidden": "true" }),
      createNote(tr("Choose a file location…"))
    );
  } else if (postcard.busy && postcard.exportMode === "clip") {
    const pct = Math.round((postcard.exportProgress || 0) * 100);
    const progressFill = h("div", { className: "progress-fill", style: { width: `${pct}%` } });
    const progressTrack = h(
      "div",
      {
        className: "progress-track",
        role: "progressbar",
        "aria-label": tr("Postcard video export progress"),
        "aria-valuemin": "0",
        "aria-valuemax": "100",
        "aria-valuenow": String(pct),
      },
      progressFill
    );
    const progressLabel = h("span", { className: "note tabular", text: tr("{0}%", pct) });
    postcard.progressTrackEl = progressTrack;
    postcard.progressFillEl = progressFill;
    postcard.progressLabelEl = progressLabel;
    actionArea = h(
      "div",
      { className: "progress-bar-wrap" },
      progressTrack,
      progressLabel,
      createButton(tr("Cancel"), {
        compact: true,
        focusId: "postcard-cancel-export",
        title: tr("Stops the export and discards the unfinished file."),
        onClick: () => postcard.cancelExport(),
      })
    );
  } else {
    postcard.clearProgressDomRefs();
    actionArea = h(
      "div",
      { className: "row-actions postcard-actions" },
      createButton(tr("Save Video…"), {
        primary: true,
        compact: true,
        className: "postcard-action-btn",
        disabled: !ready,
        focusId: "postcard-save-vid",
        title: tr("Save a silent {0}-second {1} fps H.264 MP4 clip.", postcard.duration, postcard.fps),
        onClick: () => postcard.saveVideo(),
      })
    );
  }

  const metaNote =
    postcard.format === "picture"
      ? tr("PNG, {0} × {1}", aspectMeta.width, aspectMeta.height)
      : tr("MP4, {0} s, {1} fps, silent", postcard.duration, postcard.fps);

  const notice = postcard.loadError || postcard.messageText;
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
      createNote(notice),
      h(
        "div",
        { className: "row-actions" },
        createButton(tr("Open"), {
          compact: true,
          focusId: "postcard-open-saved",
          onClick: () => postcard.openSaved(),
        }),
        createButton(tr("Show in Folder"), {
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
      ? createNote(tr("Reduce Motion pauses the live preview. Exported MP4 clips still animate."))
      : null;

  return createCard(
    "gap-4",
    createHeading(tr("Postcard")),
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
      tr("Made from your Mistle scene and objects. Your windows and personal wallpaper stay private.")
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

    const sceneTitle = SCENE_BY_ID[r.scene] ? tr(SCENE_BY_ID[r.scene].title) : r.scene;
    const windLabel = r.wind_resting ? tr("Resting breeze") : tr(r.wind);
    const treeLabel = r.tree.enabled ? tr("Tree shown") : tr("Tree hidden");
    const styleLabel = titleOf(SNOWMAN_STYLES, r.snowman_style);
    const flakeLabel = titleOf(FLAKE_MODES, r.flake_mode);

    return createCard(
      "gap-8",
      createHeading(tr("Winter Recipe")),
      h(
        "div",
        { className: "recipe-summary" },
        miniTree,
        h(
          "div",
          { className: "col", style: { gap: "2px" } },
          h("div", { style: { fontWeight: "600", fontSize: "13px" }, text: sceneTitle }),
          h("div", { style: { fontSize: "12px" }, text: tr("{0}, {1}", tr(r.density), windLabel) }),
          createNote(tr("{0}, {1} snowman, {2} flakes", treeLabel, styleLabel, flakeLabel))
        )
      ),
      h(
        "div",
        { className: "row-actions" },
        createButton(tr("Apply"), {
          primary: true,
          compact: true,
          focusId: "recipe-trial-apply",
          title: tr("Replaces your tree, scene, and weather with this recipe."),
          onClick: () => {
            uiState.recipeInput = "";
            uiState.recipeFeedback = null;
            send({ type: "apply_recipe", code: trial.code });
          },
        }),
        createButton(tr("Cancel"), {
          compact: true,
          focusId: "recipe-trial-cancel",
          title: tr("Returns to your own weather."),
          onClick: () => send({ type: "end_preview" }),
        })
      ),
      createNote(
        tr("Your desktop shows this recipe’s weather. Its tree and scene change when you apply it.")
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
        get text() { return tr("That isn’t a Mistle recipe code. Check it and try again."); },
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

  const tryBtn = createButton(tr("Try"), {
    compact: true,
    disabled: !String(uiState.recipeInput || "").trim(),
    focusId: "recipe-try-btn",
    title: tr("Shows the recipe’s weather without saving anything."),
    onClick: tryInput,
  });

  const inputEl = h("input", {
    id: "recipe-code-input",
    type: "text",
    className: "text-input mono recipe-code-input",
    placeholder: tr("MIST-XXXX-XXXX-XXXX-XXXX"),
    value: uiState.recipeInput || "",
    "aria-label": tr("Recipe code to try"),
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
      if (e.key === "Enter" && !e.isComposing) {
        e.preventDefault();
        tryInput();
      }
    },
  });

  const pasteBtn = createButton(tr("Paste"), {
    compact: true,
    focusId: "recipe-paste-btn",
    title: tr("Paste a recipe code from the Windows clipboard."),
    onClick: async () => {
      const text = await requestReadClipboardText();
      if (text && text.trim()) {
        uiState.recipeInput = text.trim();
        uiState.recipeFeedback = null;
        requestRender("recipe-input");
      } else {
        uiState.recipeFeedback = {
          get text() { return tr("Clipboard is empty. Copy a Mistle recipe code first."); },
          isError: false,
        };
        renderRecipeFeedback();
        announceStatus(uiState.recipeFeedback.text);
      }
    },
  });

  return createCard(
    "gap-4",
    createHeading(tr("Winter Recipe")),
    h(
      "div",
      { className: "recipe-row" },
      h("span", { className: "recipe-row-label", text: tr("Your Recipe") }),
      h("span", { className: "recipe-code tabular selectable", text: code, title: code }),
      createButton(uiState.recipeCopied ? tr("Copied") : tr("Copy"), {
        compact: true,
        className: "recipe-copy-btn",
        focusId: "recipe-copy-btn",
        ariaLabel: tr("Copy your recipe code"),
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
            announceStatus(tr("Recipe code copied."));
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
              get text() { return res?.error || tr("Couldn’t copy the recipe code."); },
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
        text: tr("Try a Recipe"),
      }),
      h("div", { className: "recipe-try-row" }, inputEl, pasteBtn, tryBtn),
      recipeFeedbackEl
    ),
    createNote(
      tr("A recipe carries your tree, scene, and weather. Trying one changes nothing until you apply it.")
    )
  );
}

function renderCatName(cat, uiState, send) {
  const graphemes = new Intl.Segmenter(spoken(), { granularity: "grapheme" });
  const counter = h("span", { className: "cat-name-count", id: "cat-name-count" });
  const error = h("p", { className: "field-hint-error", id: "cat-name-error", role: "alert" });
  const input = h("input", {
    id: "cat-name",
    type: "text",
    className: "text-input",
    dataset: { focusId: "cat-name" },
    placeholder: cat.placeholder,
    disabled: !cat.enabled,
    value: uiState.catNameDraft?.text ?? (cat.name === cat.placeholder ? "" : cat.name),
    "aria-label": tr("Cat Name"),
    "aria-describedby": "cat-name-count cat-name-error",
    onInput() {
      uiState.catNameDraft = { text: input.value, sent: false };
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
    counter.textContent = count ? tr("{0}/{1}", count, cat.limit) : "";
    const message = /[\p{Cc}\p{Zl}\p{Zp}]/u.test(input.value)
      ? tr("Use a single line without control characters.")
      : count > cat.limit || new TextEncoder().encode(value).length > 4096
        ? tr("Use up to {0} characters.", cat.limit) : "";
    error.hidden = !message;
    error.textContent = message;
    input.setAttribute("aria-invalid", String(Boolean(message)));
    return message ? null : value;
  }

  function commit() {
    if (uiState.catNameDraft == null || uiState.catNameDraft.sent) return;
    const name = validate();
    if (name == null) return;
    input.value = name === cat.placeholder ? "" : name;
    validate();
    // Also the name that Home still shows: an earlier one can be on its way.
    uiState.catNameDraft = { text: input.value, sent: true };
    send({ type: "set_cat_name", name });
  }

  validate();
  return h("div", { className: "col" },
    h("div", { className: `choice-row${cat.enabled ? "" : " disabled"}` },
      h("label", { className: "choice-row-label", for: "cat-name", text: tr("Name") }),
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
        createHeading(tr("Cat"))
      ),
      h(
        "div",
        { className: "activity-actions" },
        createSwitch({
          label: null,
          checked: cat.enabled,
          inline: true,
          compact: true,
          ariaLabel: tr("Desktop Cat"),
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
        label: tr("Coat"),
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
    const note = createNote(
      cat.name == null
        ? tr("A gift box with a soft blanket. The cat naps in it. Drag it to where you want it.")
        : tr("A gift box with a soft blanket. {0} naps in it. Drag it to where you want it.", cat.name)
    );
    note.id = "cozy-box-note";
    children.push(
      h(
        "div",
        { className: "col top-rule", style: { gap: "4px" } },
        createSwitch({
          label: tr("Cozy Box"),
          checked: cat.cozyBox,
          disabled: !cat.enabled,
          ariaLabel: tr("Cozy Box"),
          ariaDescribedBy: note.id,
          focusId: "cozy-box",
          onChange: (on) => send({ type: "set_cozy_box", on }),
        }),
        note
      )
    );
  }

  if (cat.purr != null) {
    const label = cat.name == null ? tr("The Cat’s Purr") : tr("{0}’s Purr", cat.name);
    const note = createNote(
      cat.name == null
        ? tr("A quiet purr when the cat is petted or falls asleep. Mistle makes no other sound.")
        : tr("A quiet purr when {0} is petted or falls asleep. Mistle makes no other sound.", cat.name)
    );
    note.id = "cat-purr-note";
    children.push(
      h(
        "div",
        { className: "col top-rule", style: { gap: "4px" } },
        createSwitch({
          label,
          checked: cat.purr,
          disabled: !cat.enabled,
          ariaLabel: label,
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
    ? createButton(tr("End Visit"), {
        primary: true,
        compact: true,
        ariaLabel: tr("End Hesper’s Visit"),
        title: tr("Leaves the snow and footprints in place."),
        focusId: "hesper-end",
        onClick: () => send({ type: "end_hesper_visit" }),
      })
    : createButton(tr("Invite Hesper"), {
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
          label: tr("Surprise Visits"),
          checked: Boolean(visitor.automatic),
          ariaLabel: tr("Surprise Visits from Hesper"),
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
  const subtitle = snowplow.status || tr("Clears snow from the bottom of your screen.");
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
        createHeading(tr("Snowplow"))
      ),
      h(
        "div",
        { className: "activity-actions" },
        createButton(tr("Run Snowplow"), {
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
        label: tr("Run Automatically"),
        checked: snowplow.automatic,
        ariaLabel: tr("Run Automatically, Snowplow"),
        focusId: "snowplow-auto",
        onChange: (on) => send({ type: "set_snowplow_auto", on }),
      }),
      createNote(
        tr("The plow clears the top of the taskbar or the bottom of the screen after every 12 minutes of snow, and takes snowballs and snowmen in its way along. It waits while Mistle saves power or animation effects are off.")
      )
    )
  );
}
