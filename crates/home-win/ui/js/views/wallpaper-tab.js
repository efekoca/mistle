/**
 * Tab 3 — Wallpaper + Expanded Preview Modal with Live WebGL2 Night Shader Preview.
 * Matches WallpaperSection.swift, WallpaperPreview.swift, and AuroraPreview.swift.
 */

import { tr, word } from "../words.js";
import { wallpaperPreviewEntry, wallpaperPreviewUrl } from "../assets.js";
import { AuroraWebGLPreview, isWebGL2Available } from "../aurora-gl.js";
import { sendSetPreviewMode, sendSetWallpaperTime } from "../bridge.js";
import {
  MOTION_LEVELS,
  SCENE_BY_ID,
  WALLPAPER_TIMES,
  availableWinterScenes,
  isNightClock,
  sceneMotionFor,
  wallpaperCapabilities,
} from "../constants.js";
import {
  checkSvg,
  chevronLeftSvg,
  chevronRightSvg,
  clear,
  createButton,
  createCard,
  createChoiceRow,
  createHeading,
  createNote,
  createSegments,
  createSwitch,
  fullscreenSvg,
  getActiveDialog,
  h,
  iconMask,
  isPointerPressed,
  minusSvg,
  onPointerRelease,
  openDialog,
  playIconSvg,
  plusSvg,
  preserveDialogFocus,
  sparklesSvg,
  stopIconSvg,
  warningTriangleSvg,
} from "../dom.js";

const PREVIEW_TIMES = [
  { id: "day", title: word("Day") },
  { id: "night", title: word("Night") },
];

const BACK_AS_STILL =
  word("Turning it off brings a slideshow or Windows Spotlight back as a still picture.");

function previewLabel(title, time) {
  return time === "day" ? tr("{0}, day preview", title) : tr("{0}, night preview", title);
}

export function renderWallpaperTab({
  state,
  hostInfo,
  wallpaperTimeMode = "auto",
  uiState,
  send,
  getSnapshot,
  onRegisterModalUpdater,
  requestRender,
}) {
  const caps = wallpaperCapabilities(state);
  const scenes = availableWinterScenes(state);
  const nodes = [];

  // 1. Main Wallpaper switch card
  let wpNote = null;
  if (state.wallpaper) {
    if (wallpaperTimeMode === "day") {
      wpNote =
        tr("Always shows the daytime scene. Turn Winter Wallpaper off to restore your previous pictures.");
    } else if (wallpaperTimeMode === "night") {
      wpNote =
        tr("Always shows the night scene at any hour. Turn Winter Wallpaper off to restore your previous pictures.");
    } else {
      wpNote =
        tr("The wallpaper changes with the time of day. Turn it off to restore your previous pictures.");
    }
  } else if (scenes.length > 0 && !caps.canApply) {
    wpNote = tr("You can still preview and save a scene without changing your desktop.");
  } else if (scenes.length > 0) {
    if (wallpaperTimeMode === "day") {
      wpNote = tr("Always Day is saved. Turn on Winter Wallpaper to keep the daytime scene on every display.");
    } else if (wallpaperTimeMode === "night") {
      wpNote = tr("Always Night is saved. Turn on Winter Wallpaper to keep the night scene on every display.");
    } else {
      wpNote = tr("Choose a scene to save it. Turn on Winter Wallpaper to use it on the desktop of each display.");
    }
    wpNote += " " + tr(BACK_AS_STILL);
  } else if (state.wallpaper_available) {
    wpNote =
      tr("Changes with the time of day. Turning it off restores your previous desktop pictures.");
  } else if (!state.wallpaper_blocker) {
    wpNote = tr("This build has no wallpapers bundled yet.");
  }

  nodes.push(
    createCard(
      "gap-4",
      createHeading(tr("Wallpaper")),
      createSwitch({
        label: tr("Winter Wallpaper"),
        checked: Boolean(state.wallpaper),
        disabled: !caps.canToggle,
        focusId: "wp-toggle",
        title: tr("Puts the winter wallpaper on every display."),
        onChange: (on) => send({ type: "set_wallpaper", on }),
      }),
      scenes.length > 0 || state.wallpaper_available
        ? h(
            "div",
            { className: "top-rule" },
            createChoiceRow({
              label: tr("Time of Day"),
              choices: WALLPAPER_TIMES,
              value: wallpaperTimeMode,
              disabled: caps.changing,
              focusPrefix: "wp-time-mode",
              title:
                tr("Follow the clock automatically, or keep the wallpaper locked to daytime or night."),
              onChange: (next) => {
                if (!caps.changing && next !== wallpaperTimeMode) {
                  if (next === "day" || next === "night") {
                    uiState.wallpaperTime = next;
                    uiState.wallpaperTimeUserSet = false;
                  } else if (!uiState.wallpaperTimeUserSet) {
                    uiState.wallpaperTime = isNightClock() ? "night" : "day";
                  }
                  sendSetWallpaperTime(next);
                }
              },
            })
          )
        : null,
      state.wallpaper_blocker
        ? h(
            "div",
            { className: "inline-warning" },
            warningTriangleSvg(16),
            h("span", { text: state.wallpaper_blocker })
          )
        : null,
      wpNote ? createNote(wpNote) : null
    )
  );

  // 2. Preview & 2×2 Gallery card
  if (scenes.length > 0) {
    const selectedId = state.wallpaper_scene || "aurora-fjord";
    const currentScene = scenes.find((s) => s.id === selectedId) || scenes[0];
    const resolveDefaultPreviewTime = () => {
      if (wallpaperTimeMode === "night") return "night";
      if (wallpaperTimeMode === "day") return "day";
      return isNightClock() ? "night" : "day";
    };
    if (!uiState.wallpaperTimeUserSet) {
      uiState.wallpaperTime = resolveDefaultPreviewTime();
    }
    const previewTime = uiState.wallpaperTime || resolveDefaultPreviewTime();

    const selectScene = (sceneId) => {
      if (!caps.canSelectScene || sceneId === state.wallpaper_scene) return;
      send({ type: "set_wallpaper_scene", scene: sceneId });
    };

    const openExpanded = (sceneId) => {
      openWallpaperPreviewModal({
        initialSceneId: sceneId,
        initialTime: previewTime,
        getSnapshot,
        send,
        onRegisterUpdater: onRegisterModalUpdater,
        onCloseTime: (finalTime) => {
          if (
            (finalTime === "day" || finalTime === "night") &&
            uiState.wallpaperTime !== finalTime
          ) {
            uiState.wallpaperTime = finalTime;
            uiState.wallpaperTimeUserSet = true;
            requestRender();
          }
        },
      });
    };

    const heroUrl = wallpaperPreviewUrl(hostInfo, currentScene.id, previewTime);
    const heroImg = h("img", {
      className: "wp-hero-img",
      src: heroUrl,
      alt: previewLabel(tr(currentScene.title), previewTime),
      title: tr("Enlarge {0}", tr(currentScene.title)),
      crossOrigin: "anonymous",
      draggable: "false",
      style: { cursor: "pointer" },
      onClick: () => openExpanded(currentScene.id),
    });

    const hero = h(
      "div",
      { className: "wp-hero wp-hero-clickable" },
      heroImg,
      h(
        "button",
        {
          type: "button",
          className: "wp-expand-btn",
          "aria-label": tr("Enlarge {0}", tr(currentScene.title)),
          title: tr("Enlarge {0}", tr(currentScene.title)),
          dataset: { focusId: "wp-enlarge-hero" },
          onClick: (e) => {
            e.stopPropagation();
            openExpanded(currentScene.id);
          },
        },
        iconMask("expand", 15, 15)
      )
    );

    const activeIdx = Math.max(
      0,
      scenes.findIndex((s) => s.id === selectedId)
    );
    const tileButtons = [];
    const cols = scenes.length > 2 ? 2 : 1;

    const wasChanging = Boolean(uiState.lastWallpaperChanging);
    uiState.lastWallpaperChanging = caps.changing;
    const shouldRestoreGalleryFocus =
      Boolean(uiState.pendingGalleryFocusId) &&
      !caps.changing &&
      caps.canSelectScene &&
      (wasChanging || uiState.pendingGalleryFocusId === `wp-scene:${selectedId}`);
    if (shouldRestoreGalleryFocus) {
      uiState.pendingGalleryFocusId = null;
    }

    const gallery = h(
      "div",
      {
        className: caps.canSelectScene ? "wp-gallery" : "wp-gallery disabled",
        role: "radiogroup",
        "aria-label": tr("Winter scene"),
      },
      ...scenes.map((scene, idx) => {
        const active = scene.id === selectedId;
        const thumbUrl = wallpaperPreviewUrl(hostInfo, scene.id, previewTime);
        const tileBtn = h(
          "button",
          {
            type: "button",
            role: "radio",
            "aria-checked": String(active),
            tabIndex: !caps.canSelectScene ? -1 : idx === activeIdx ? 0 : -1,
            disabled: !caps.canSelectScene,
            className: active ? "wp-tile active" : "wp-tile",
            dataset: { focusId: `wp-scene:${scene.id}` },
            onClick: () => {
              uiState.pendingGalleryFocusId = null;
              selectScene(scene.id);
            },
            onKeyDown: (e) => {
              if (!caps.canSelectScene || scenes.length < 2) return;
              let nextIdx = null;
              if (e.key === "ArrowRight") {
                nextIdx = (idx + 1) % scenes.length;
              } else if (e.key === "ArrowLeft") {
                nextIdx = (idx - 1 + scenes.length) % scenes.length;
              } else if (e.key === "ArrowDown") {
                if (idx + cols < scenes.length) {
                  nextIdx = idx + cols;
                } else {
                  nextIdx = idx % cols;
                }
              } else if (e.key === "ArrowUp") {
                if (idx - cols >= 0) {
                  nextIdx = idx - cols;
                } else {
                  const col = idx % cols;
                  const lastRowStart = Math.floor((scenes.length - 1) / cols) * cols;
                  nextIdx =
                    lastRowStart + col < scenes.length
                      ? lastRowStart + col
                      : Math.max(0, lastRowStart - cols + col);
                }
              } else if (e.key === "Home") {
                nextIdx = 0;
              } else if (e.key === "End") {
                nextIdx = scenes.length - 1;
              }
              if (nextIdx === null || nextIdx === idx) return;
              e.preventDefault();
              const next = scenes[nextIdx];
              if (tileButtons[nextIdx] && tileButtons[nextIdx].isConnected) {
                tileButtons[nextIdx].focus();
              }
              if (next.id !== state.wallpaper_scene) {
                uiState.pendingGalleryFocusId = `wp-scene:${next.id}`;
                send({ type: "set_wallpaper_scene", scene: next.id });
              }
            },
          },
          h(
            "div",
            { className: "wp-tile-thumb" },
            h("img", {
              src: thumbUrl,
              alt: "",
              "aria-hidden": "true",
              crossOrigin: "anonymous",
              draggable: "false",
            })
          ),
          h("span", { className: "wp-tile-title", text: tr(scene.title) })
        );
        tileButtons.push(tileBtn);
        return h(
          "div",
          { className: "wp-tile-wrap" },
          tileBtn,
          h(
            "button",
            {
              type: "button",
              className: "wp-expand-btn small wp-tile-expand-hover",
              "aria-label": tr("Enlarge {0}", tr(scene.title)),
              title: tr("Enlarge {0}", tr(scene.title)),
              dataset: { focusId: `wp-enlarge:${scene.id}` },
              onClick: (e) => {
                e.stopPropagation();
                openExpanded(scene.id);
              },
            },
            iconMask("expand", 13, 13)
          )
        );
      })
    );

    if (shouldRestoreGalleryFocus) {
      const targetBtn = tileButtons[activeIdx];
      queueMicrotask(() => {
        if (!targetBtn || !targetBtn.isConnected || targetBtn.disabled || getActiveDialog()) {
          return;
        }
        const active = document.activeElement;
        const focusLostOrOnGallery =
          !active ||
          active === document.body ||
          active === document.documentElement ||
          (active.dataset && String(active.dataset.focusId || "").startsWith("wp-scene:"));
        if (focusLostOrOnGallery) {
          targetBtn.focus({ preventScroll: true });
        }
      });
    }

    nodes.push(
      createCard(
        "gap-12",
        h(
          "div",
          { className: "col", style: { gap: "4px" } },
          h(
            "div",
            { className: "row card-header-row" },
            createHeading(tr("Preview Lighting")),
            h(
              "div",
              { style: { width: "148px" } },
              createSegments({
                label: tr("Preview Lighting"),
                choices: PREVIEW_TIMES,
                value: previewTime,
                focusPrefix: "wp-time",
                title: tr("Only previews day or night thumbnails here without changing your desktop."),
                onChange: (next) => {
                  uiState.wallpaperTime = next;
                  uiState.wallpaperTimeUserSet = true;
                  requestRender();
                },
              })
            )
          ),
          createNote(
            tr("Changes these previews only, not your desktop."),
            "wp-preview-caption"
          )
        ),
        hero,
        gallery
      )
    );
  }

  // 3. Scene Motion card
  if (caps.selected && caps.motion !== null) {
    const sceneMeta = SCENE_BY_ID[caps.selected];
    let motionNote = tr(sceneMeta.motionDescription) + " ";
    if (wallpaperTimeMode === "day") {
      motionNote += tr("The lights stay out while Time of Day is set to Day. Reduced motion keeps the scene still.");
    } else if (wallpaperTimeMode === "night") {
      motionNote += tr("The lights stay on at any hour while Time of Day is set to Night. Reduced motion keeps the scene still.");
    } else {
      motionNote += tr("Reduced motion keeps the scene still.");
    }
    const motionItems = [
      h(
        "div",
        { className: "row card-header-row" },
        h(
          "div",
          { className: "row-start" },
          createHeading(tr("Scene Motion"))
        ),
        createSwitch({
          label: null,
          inline: true,
          compact: true,
          checked: Boolean(caps.motion),
          disabled: caps.changing,
          ariaLabel: tr("Scene Motion, {0}", tr(sceneMeta.title)),
          focusId: "wp-motion-switch",
          title: tr("Turns motion on or off for all supported scenes.") + " " + motionNote,
          onChange: (on) => send({ type: "set_wallpaper_motion", on }),
        })
      ),
      createNote(motionNote),
    ];

    if (state.wallpaper_motion_level != null) {
      motionItems.push(
        h(
          "div",
          { className: "col top-rule", style: { gap: "6px" } },
          createChoiceRow({
            label: tr("Motion Level"),
            choices: MOTION_LEVELS,
            value: state.wallpaper_motion_level,
            disabled: !caps.canSelectMotionLevel,
            focusPrefix: "wp-motion-level",
            title: tr("Saves the motion level for all supported scenes."),
            onChange: (level) => {
              if (caps.canSelectMotionLevel && level !== state.wallpaper_motion_level) {
                send({ type: "set_wallpaper_motion_level", level });
              }
            },
          }),
          createNote(tr("All supported scenes share these settings. Try them in the enlarged preview."))
        )
      );
    }

    if (state.wallpaper_motion_details != null) {
      motionItems.push(
        h(
          "div",
          { className: "col top-rule", style: { gap: "4px" } },
          createSwitch({
            label: tr("Extra Details"),
            checked: Boolean(state.wallpaper_motion_details),
            disabled: !caps.canSelectMotionDetails,
            ariaLabel: tr("Extra Details, {0}", tr(sceneMeta.title)),
            focusId: "wp-motion-details",
            title: tr("Applies to all supported scenes.") + " " + tr(sceneMeta.detailsDescription),
            onChange: (on) => {
              if (caps.canSelectMotionDetails && on !== state.wallpaper_motion_details) {
                send({ type: "set_wallpaper_motion_details", on });
              }
            },
          }),
          createNote(tr(sceneMeta.detailsDescription))
        )
      );
    }

    nodes.push(createCard("gap-4", ...motionItems));
  }

  return nodes;
}

/**
 * Expanded WallpaperPreview modal with 1×–3× zoom, drag pan, double-click zoom,
 * keyboard arrows, and live WebGL2 shader preview (`AuroraWebGLPreview`).
 */
export function openWallpaperPreviewModal({
  initialSceneId,
  initialTime,
  getSnapshot,
  send,
  onRegisterUpdater,
  onCloseTime = null,
}) {
  let sceneId = initialSceneId;
  let time = initialTime;
  let zoomFactor = 1;
  let panX = 0;
  let panY = 0;
  let isFullscreen = false;

  // Local trial motion state (scoped to scene + lighting)
  let motionOverride = null; // null | boolean
  let trialLevel = null; // null | "gentle" | "natural" | "vivid"
  let trialDetails = null; // null | boolean

  let glPreview = null;
  let resizeObserver = null;
  let controlsResizeObserver = null;
  let imgElRef = null;
  let initRafId = null;
  let naturalW = 3840;
  let naturalH = 2160;
  let layerW = 0;
  let layerH = 0;
  let imageLoaded = false;
  let imageFailed = false;

  const isKeyboardEvent = (e) => Boolean(e && (e.type === "keydown" || e.detail === 0));

  const resetTrial = () => {
    motionOverride = null;
    trialLevel = null;
    trialDetails = null;
  };

  const resetZoom = () => {
    zoomFactor = 1;
    panX = 0;
    panY = 0;
  };

  const clampPan = (nx, ny, vw, vh) => {
    const lw = layerW > 0 ? layerW : vw;
    const lh = layerH > 0 ? layerH : vh;
    const edgeX = Math.max(0, (lw * zoomFactor - vw) / 2);
    const edgeY = Math.max(0, (lh * zoomFactor - vh) / 2);
    return [
      Math.min(edgeX, Math.max(-edgeX, nx)),
      Math.min(edgeY, Math.max(-edgeY, ny)),
    ];
  };

  const scaleTo = (target, anchorX, anchorY, vw, vh) => {
    const next = Math.min(3, Math.max(1, target));
    const ratio = next / zoomFactor;
    zoomFactor = next;
    const dx = (ratio - 1) * (panX - (anchorX - 0.5) * vw);
    const dy = (ratio - 1) * (panY - (anchorY - 0.5) * vh);
    [panX, panY] = clampPan(panX + dx, panY + dy, vw, vh);
  };

  let syncMotionFn = () => {};
  let renderControlsFn = () => {};
  let loadCurrentImageFn = () => {};
  let syncLayerSizeFn = () => {};
  let applyTransformFn = () => {};
  let computePlayingFn = () => null;
  let cancelDragFn = () => {};
  let syncControlsHeightFn = () => {};
  let viewportEl = null;
  let dialogEl = null;

  const setFullscreen = (next, focusBtn = false) => {
    const flag = Boolean(next);
    if (flag === isFullscreen) return;
    cancelDragFn();
    isFullscreen = flag;
    if (dialogEl) {
      dialogEl.classList.toggle("is-fullscreen", isFullscreen);
    }
    sendSetPreviewMode(isFullscreen ? "fullscreen" : "expanded");
    renderControlsFn(focusBtn ? "wp-modal-fullscreen" : null);
    syncControlsHeightFn();
  };

  const moveScene = (step) => {
    const snap = getSnapshot();
    const scenes = snap.state ? availableWinterScenes(snap.state) : [];
    if (scenes.length < 2) return;
    const idx = scenes.findIndex((s) => s.id === sceneId);
    const nextIdx = (Math.max(0, idx) + step + scenes.length) % scenes.length;
    sceneId = scenes[nextIdx].id;
    resetZoom();
    resetTrial();
    loadCurrentImageFn();
    renderControlsFn();
  };

  let updaterDeferred = false;
  let disposed = false;

  const unregister = onRegisterUpdater(() => {
    syncMotionFn();
    if (isPointerPressed()) {
      if (!updaterDeferred) {
        updaterDeferred = true;
        onPointerRelease(() => {
          updaterDeferred = false;
          if (!disposed) {
            syncMotionFn();
            renderControlsFn();
          }
        });
      }
      return;
    }
    renderControlsFn();
  });

  openDialog({
    className: "dark-surface preview-wide",
    backdropClassName: "preview-backdrop",
    focusContainerOnPointer: true,
    onCleanup: () => {
      disposed = true;
      cancelDragFn();
      if (initRafId !== null) {
        cancelAnimationFrame(initRafId);
        initRafId = null;
      }
      if (imgElRef) {
        imgElRef.onload = null;
        imgElRef.onerror = null;
        imgElRef = null;
      }
      unregister();
      if (resizeObserver) {
        resizeObserver.disconnect();
        resizeObserver = null;
      }
      if (controlsResizeObserver) {
        controlsResizeObserver.disconnect();
        controlsResizeObserver = null;
      }
      if (glPreview) {
        glPreview.dispose();
        glPreview = null;
      }
      sendSetPreviewMode("normal");
      if (onCloseTime) {
        onCloseTime(time);
      }
    },
    onKeyDownExtra: (e) => {
      if (e.key === "Escape") {
        if (isFullscreen) {
          e.preventDefault();
          setFullscreen(false, false);
          return true;
        }
        return false;
      }
      if (
        e.key === "F11" ||
        ((e.key === "f" || e.key === "F") && !e.ctrlKey && !e.altKey && !e.metaKey)
      ) {
        if (
          e.key !== "F11" &&
          e.target &&
          typeof e.target.closest === "function" &&
          e.target.closest("input, select, textarea")
        ) {
          return false;
        }
        e.preventDefault();
        setFullscreen(!isFullscreen, false);
        return true;
      }
      if ((e.key === " " || e.code === "Space") && !e.ctrlKey && !e.altKey && !e.metaKey) {
        const onInteractive = Boolean(
          e.target &&
            typeof e.target.closest === "function" &&
            e.target.closest(
              'button, a[href], input, select, textarea, [role="button"], [role="radio"], [role="switch"], [role="tab"]'
            )
        );
        if (!onInteractive) {
          const playing = computePlayingFn();
          if (playing !== null) {
            e.preventDefault();
            motionOverride = !playing;
            syncMotionFn();
            renderControlsFn();
            return true;
          }
        }
      }
      const inControl = Boolean(
        e.target &&
          typeof e.target.closest === "function" &&
          e.target.closest('[role="radiogroup"], [role="tablist"], input, select, textarea')
      );
      if (
        (e.key === "PageUp" || e.key === "[") &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey
      ) {
        if (inControl) return false;
        e.preventDefault();
        moveScene(-1);
        return true;
      }
      if (
        (e.key === "PageDown" || e.key === "]") &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey
      ) {
        if (inControl) return false;
        e.preventDefault();
        moveScene(1);
        return true;
      }
      if (
        e.key === "ArrowLeft" ||
        e.key === "ArrowRight" ||
        e.key === "ArrowUp" ||
        e.key === "ArrowDown"
      ) {
        if (inControl) return false;
        if (zoomFactor > 1) {
          e.preventDefault();
          const r = viewportEl ? viewportEl.getBoundingClientRect() : { width: 1280, height: 720 };
          const baseStep = Math.round(Math.max(48, Math.min(r.width, r.height) * 0.12));
          const step = e.shiftKey ? baseStep * 2 : baseStep;
          let nx = panX;
          let ny = panY;
          if (e.key === "ArrowLeft") nx += step;
          else if (e.key === "ArrowRight") nx -= step;
          else if (e.key === "ArrowUp") ny += step;
          else if (e.key === "ArrowDown") ny -= step;
          [panX, panY] = clampPan(nx, ny, r.width, r.height);
          applyTransformFn();
          return true;
        }
        if (e.key === "ArrowLeft") {
          e.preventDefault();
          moveScene(-1);
          return true;
        }
        if (e.key === "ArrowRight") {
          e.preventDefault();
          moveScene(1);
          return true;
        }
      }
      if (e.key === "+" || e.key === "=") {
        e.preventDefault();
        const r = viewportEl ? viewportEl.getBoundingClientRect() : { width: 1280, height: 720 };
        scaleTo(zoomFactor + 0.5, 0.5, 0.5, r.width, r.height);
        applyTransformFn();
        renderControlsFn();
        return true;
      }
      if (e.key === "-") {
        e.preventDefault();
        const r = viewportEl ? viewportEl.getBoundingClientRect() : { width: 1280, height: 720 };
        scaleTo(zoomFactor - 0.5, 0.5, 0.5, r.width, r.height);
        applyTransformFn();
        renderControlsFn();
        return true;
      }
      if (e.key === "0") {
        e.preventDefault();
        resetZoom();
        applyTransformFn();
        renderControlsFn();
        return true;
      }
      if ((e.key === "p" || e.key === "P") && e.ctrlKey && e.shiftKey) {
        e.preventDefault();
        const playing = computePlayingFn();
        if (playing !== null) {
          motionOverride = !playing;
          syncMotionFn();
          renderControlsFn();
        }
        return true;
      }
      return false;
    },
    renderContent(dialog, handle) {
      dialogEl = dialog;
      sendSetPreviewMode("expanded");

      const imgEl = h("img", {
        className: "wp-preview-img",
        crossOrigin: "anonymous",
        draggable: "false",
      });
      imgElRef = imgEl;
      const glCanvas = h("canvas", {
        className: "wp-preview-gl",
        "aria-hidden": "true",
      });

      const layerEl = h("div", { className: "wp-preview-layer" }, imgEl, glCanvas);

      const overlaySlot = h("div");
      const fallbackNote = h("div", {
        className: "wp-placeholder",
        hidden: true,
      });

      viewportEl = h(
        "div",
        {
          className: "wp-preview-viewport",
        },
        layerEl,
        fallbackNote,
        overlaySlot
      );

      applyTransformFn = () => {
        layerEl.style.transform = `translate(-50%, -50%) translate(${panX}px, ${panY}px) scale(${zoomFactor})`;
        viewportEl.classList.toggle("zoomed", zoomFactor > 1);
      };

      syncLayerSizeFn = () => {
        if (!viewportEl) return;
        const vw = viewportEl.clientWidth;
        const vh = viewportEl.clientHeight;
        if (vw <= 0 || vh <= 0) return;
        const aspect = naturalW > 0 && naturalH > 0 ? naturalW / naturalH : 16 / 9;
        let w = vw;
        let hPx = vw / aspect;
        if (hPx > vh) {
          hPx = vh;
          w = vh * aspect;
        }
        layerW = w;
        layerH = hPx;
        layerEl.style.width = `${w}px`;
        layerEl.style.height = `${hPx}px`;
        [panX, panY] = clampPan(panX, panY, vw, vh);
        applyTransformFn();
      };

      applyTransformFn();

      // Direct zoom button refs so wheel zoom updates in-place without rebuilding DOM at 60–120 Hz.
      let zoomOutBtn = null;
      let zoomFitBtn = null;
      let zoomInBtn = null;

      const syncZoomControls = () => {
        if (zoomOutBtn) zoomOutBtn.disabled = zoomFactor <= 1;
        if (zoomInBtn) zoomInBtn.disabled = zoomFactor >= 3;
        if (zoomFitBtn) {
          const labelText = zoomFactor === 1 ? tr("Fit") : tr("{0}%", Math.round(zoomFactor * 100));
          const span = zoomFitBtn.querySelector("span");
          if (span) {
            span.textContent = labelText;
          } else {
            zoomFitBtn.textContent = labelText;
          }
        }
      };

      // Pointer drag pan & double-click zoom
      let dragging = false;
      let activePointerId = null;
      let startClientX = 0;
      let startClientY = 0;
      let startPanX = 0;
      let startPanY = 0;

      const endDrag = (e = null) => {
        if (!dragging) return;
        if (e && e.pointerId != null && activePointerId !== null && e.pointerId !== activePointerId) {
          return;
        }
        const pid = activePointerId;
        dragging = false;
        activePointerId = null;
        viewportEl.classList.remove("dragging");
        if (pid !== null && (!e || e.type !== "lostpointercapture")) {
          try {
            viewportEl.releasePointerCapture(pid);
          } catch {
            // Ignore release errors if capture was already lost.
          }
        }
      };
      cancelDragFn = () => endDrag(null);

      viewportEl.addEventListener("pointerdown", (e) => {
        if (e.pointerType === "mouse" && e.button !== 0) return;
        if (e.target.closest(".wp-motion-pill")) return;
        dialog.focus({ preventScroll: true });
        if (zoomFactor <= 1) return;
        dragging = true;
        activePointerId = e.pointerId;
        startClientX = e.clientX;
        startClientY = e.clientY;
        startPanX = panX;
        startPanY = panY;
        viewportEl.classList.add("dragging");
        try {
          viewportEl.setPointerCapture(e.pointerId);
        } catch {
          // Ignore synthetic or unsupported pointer capture.
        }
      });

      viewportEl.addEventListener("pointermove", (e) => {
        if (!dragging || e.pointerId !== activePointerId) return;
        if (e.pointerType === "mouse" && (e.buttons & 1) === 0) {
          endDrag(e);
          return;
        }
        const rect = viewportEl.getBoundingClientRect();
        [panX, panY] = clampPan(
          startPanX + (e.clientX - startClientX),
          startPanY + (e.clientY - startClientY),
          rect.width,
          rect.height
        );
        applyTransformFn();
      });

      viewportEl.addEventListener("pointerup", endDrag);
      viewportEl.addEventListener("pointercancel", endDrag);
      viewportEl.addEventListener("lostpointercapture", endDrag);

      viewportEl.addEventListener("dblclick", (e) => {
        if (e.target.closest(".wp-motion-pill")) return;
        const rect = viewportEl.getBoundingClientRect();
        const ax = (e.clientX - rect.left) / Math.max(1, rect.width);
        const ay = (e.clientY - rect.top) / Math.max(1, rect.height);
        scaleTo(zoomFactor > 1 ? 1 : 2, ax, ay, rect.width, rect.height);
        applyTransformFn();
        syncZoomControls();
      });

      viewportEl.addEventListener(
        "wheel",
        (e) => {
          if (
            e.target &&
            typeof e.target.closest === "function" &&
            e.target.closest(".wp-motion-pill")
          ) {
            return;
          }
          e.preventDefault();
          const rect = viewportEl.getBoundingClientRect();
          if (rect.width <= 0 || rect.height <= 0) return;
          let dy = e.deltaY;
          if (e.deltaMode === 1) dy *= 16;
          else if (e.deltaMode === 2) dy *= rect.height;
          if (!Number.isFinite(dy) || dy === 0) return;
          const ax = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
          const ay = Math.min(1, Math.max(0, (e.clientY - rect.top) / rect.height));
          const factor = Math.exp(-dy * 0.0018);
          const prevZoom = zoomFactor;
          const nextZoom = Math.min(3, Math.max(1, zoomFactor * factor));
          const snapped = nextZoom < 1.02 && dy > 0 ? 1 : nextZoom;
          if (snapped === prevZoom) return;
          scaleTo(snapped, ax, ay, rect.width, rect.height);
          if (zoomFactor === 1) {
            panX = 0;
            panY = 0;
          }
          applyTransformFn();
          syncZoomControls();
        },
        { passive: false }
      );

      if (isWebGL2Available()) {
        try {
          glPreview = new AuroraWebGLPreview(glCanvas);
        } catch {
          glPreview = null;
        }
      }

      const controlsBox = h("div", { className: "wp-preview-controls" });
      dialog.appendChild(viewportEl);
      dialog.appendChild(controlsBox);

      syncControlsHeightFn = () => {
        if (disposed || !controlsBox || !dialog) return;
        const hPx = Math.ceil(controlsBox.getBoundingClientRect().height);
        if (hPx > 0) {
          dialog.style.setProperty("--controls-h", `${hPx}px`);
        }
      };

      if (typeof ResizeObserver !== "undefined") {
        resizeObserver = new ResizeObserver(() => {
          syncLayerSizeFn();
        });
        resizeObserver.observe(viewportEl);

        controlsResizeObserver = new ResizeObserver(() => {
          syncControlsHeightFn();
        });
        controlsResizeObserver.observe(controlsBox);
      }

      loadCurrentImageFn = () => {
        const snap = getSnapshot();
        const entry = wallpaperPreviewEntry(snap.hostInfo, sceneId);
        naturalW = entry && entry.width ? entry.width : 3840;
        naturalH = entry && entry.height ? entry.height : 2160;
        imageLoaded = false;
        imageFailed = false;
        fallbackNote.hidden = true;
        imgEl.hidden = false;
        syncLayerSizeFn();

        const url = wallpaperPreviewUrl(snap.hostInfo, sceneId, time);
        imgEl.onload = () => {
          if (disposed) return;
          imageLoaded = true;
          imageFailed = false;
          if (imgEl.naturalWidth > 0 && imgEl.naturalHeight > 0) {
            naturalW = imgEl.naturalWidth;
            naturalH = imgEl.naturalHeight;
          }
          syncLayerSizeFn();
          syncMotionFn();
          renderControlsFn();
        };
        imgEl.onerror = () => {
          if (disposed) return;
          imageLoaded = false;
          imageFailed = true;
          imgEl.hidden = true;
          fallbackNote.hidden = false;
          syncMotionFn();
          renderControlsFn();
        };
        imgEl.src = url;
        syncMotionFn();
      };

      computePlayingFn = () => {
        const snap = getSnapshot();
        if (!snap.state || !glPreview || snap.reduceMotion || imageFailed) {
          return null;
        }
        const savedMotion = sceneMotionFor(snap.state, sceneId);
        if (savedMotion === null) return null;
        return motionOverride !== null ? motionOverride : savedMotion;
      };

      syncMotionFn = () => {
        if (!glPreview) return;
        const snap = getSnapshot();
        const playing = computePlayingFn();
        const active = Boolean(playing && snap.visible && imageLoaded);
        const level = trialLevel ?? (snap.state?.wallpaper_motion_level || "gentle");
        const details =
          trialDetails !== null
            ? trialDetails
            : Boolean(snap.state?.wallpaper_motion_details);

        glPreview.setParams({
          active,
          sceneId,
          day: time === "day",
          level,
          wind: snap.state?.wind || "Breeze",
          details,
          imageWidth: naturalW,
          imageHeight: naturalH,
        });
      };

      renderControlsFn = (preferredFocusId = null) => {
        preserveDialogFocus(
          dialog,
          () => {
            const snap = getSnapshot();
            const state = snap.state;
            const scenes = state ? availableWinterScenes(state) : [];
            const caps = state ? wallpaperCapabilities(state) : null;
            const sceneMeta = SCENE_BY_ID[sceneId] || { id: sceneId, title: sceneId, detailsDescription: "" };

            dialog.setAttribute("aria-label", tr("Wallpaper preview"));
            fallbackNote.textContent = tr("Preview unavailable");
            viewportEl.title = tr("Scroll or double-click to zoom. Drag to pan.");
            imgEl.alt = previewLabel(tr(sceneMeta.title), time);
            const sceneMotion = state ? sceneMotionFor(state, sceneId) : null;
            const canEditSceneMotion = Boolean(state && caps && sceneMotion === true && !caps.changing);
            const canSaveMotionLevel = canEditSceneMotion && state.wallpaper_motion_level != null;
            const canSaveMotionDetails = canEditSceneMotion && state.wallpaper_motion_details != null;

            // Bottom-right motion overlay pill
            clear(overlaySlot);
            const playing = computePlayingFn();
            if (playing !== null && state) {
              const effectiveLevel = trialLevel ?? (state.wallpaper_motion_level || "gentle");
              // The extra details are plays of lamplight.
              const hasDetails = time === "night" && state.wallpaper_motion_details != null;
              const effectiveDetails = hasDetails
                ? (trialDetails !== null ? trialDetails : Boolean(state.wallpaper_motion_details))
                : false;

              const canSaveMotion =
                sceneId === state.wallpaper_scene &&
                ((trialLevel !== null &&
                  canSaveMotionLevel &&
                  trialLevel !== state.wallpaper_motion_level) ||
                  (trialDetails !== null &&
                    canSaveMotionDetails &&
                    trialDetails !== state.wallpaper_motion_details));

              const pillChildren = [];
              if (canSaveMotion) {
                pillChildren.push(
                  createButton(tr("Save Motion"), {
                    primary: true,
                    compact: true,
                    focusId: "wp-modal-save-level",
                    title: tr("Save these motion settings for all supported scenes."),
                    onClick: (e) => {
                      if (
                        trialLevel !== null &&
                        canSaveMotionLevel &&
                        trialLevel !== state.wallpaper_motion_level
                      ) {
                        send({ type: "set_wallpaper_motion_level", level: trialLevel });
                      }
                      if (
                        trialDetails !== null &&
                        canSaveMotionDetails &&
                        trialDetails !== state.wallpaper_motion_details
                      ) {
                        send({ type: "set_wallpaper_motion_details", on: trialDetails });
                      }
                      trialLevel = null;
                      trialDetails = null;
                      const nextFocus = isKeyboardEvent(e)
                        ? state.wallpaper_motion_level != null
                          ? `wp-modal-motion-level:${effectiveLevel}`
                          : "wp-modal-play"
                        : null;
                      renderControlsFn(nextFocus);
                    },
                  })
                );
              }

              if (state.wallpaper_motion_level != null) {
                pillChildren.push(
                  createSegments({
                    label: tr("{0} preview motion level", tr(sceneMeta.title)),
                    choices: MOTION_LEVELS,
                    value: effectiveLevel,
                    focusPrefix: "wp-modal-motion-level",
                    title: tr("Try a motion level without changing your desktop."),
                    onChange: (next, e) => {
                      trialLevel = next;
                      motionOverride = true;
                      syncMotionFn();
                      renderControlsFn(isKeyboardEvent(e) ? `wp-modal-motion-level:${next}` : null);
                    },
                  })
                );
              }

              if (hasDetails) {
                const dTitle = effectiveDetails
                  ? tr("Hide Extra Details in Preview")
                  : tr("Show Extra Details in Preview");
                pillChildren.push(
                  h(
                    "button",
                    {
                      type: "button",
                      className: effectiveDetails ? "wp-pill-icon-btn active" : "wp-pill-icon-btn",
                      "aria-label": dTitle,
                      "aria-pressed": String(effectiveDetails),
                      title: tr("{0}. {1}", dTitle, tr(sceneMeta.detailsDescription)),
                      dataset: { focusId: "wp-modal-details" },
                      onClick: (e) => {
                        trialDetails = !effectiveDetails;
                        motionOverride = true;
                        syncMotionFn();
                        renderControlsFn(isKeyboardEvent(e) ? "wp-modal-details" : null);
                      },
                    },
                    sparklesSvg(15)
                  )
                );
              }

              const playTitle = playing
                ? tr("Stop {0} Preview", tr(sceneMeta.title))
                : tr("Play {0} Preview", tr(sceneMeta.title));
              pillChildren.push(
                h(
                  "button",
                  {
                    type: "button",
                    className: "wp-pill-icon-btn",
                    "aria-label": playTitle,
                    title: tr("{0} (Space or Ctrl+Shift+P)", playTitle),
                    dataset: { focusId: "wp-modal-play" },
                    onClick: (e) => {
                      motionOverride = !playing;
                      syncMotionFn();
                      renderControlsFn(isKeyboardEvent(e) ? "wp-modal-play" : null);
                    },
                  },
                  playing ? stopIconSvg(12) : playIconSvg(12)
                )
              );

              overlaySlot.appendChild(h("div", { className: "wp-motion-pill" }, ...pillChildren));
            }

            // Control bar below viewport
            clear(controlsBox);

            const navGroup = h(
              "div",
              { className: "wp-nav-group" },
              createButton(null, {
                compact: true,
                className: "icon-only",
                icon: chevronLeftSvg(14),
                disabled: scenes.length < 2,
                ariaLabel: tr("Previous Scene"),
                title: tr("Previous scene (←, PageUp, or [)"),
                focusId: "wp-modal-prev",
                onClick: () => moveScene(-1),
              }),
              createButton(null, {
                compact: true,
                className: "icon-only",
                icon: chevronRightSvg(14),
                disabled: scenes.length < 2,
                ariaLabel: tr("Next Scene"),
                title: tr("Next scene (→, PageDown, or ])"),
                focusId: "wp-modal-next",
                onClick: () => moveScene(1),
              }),
              h("span", {
                className: "wp-scene-title",
                text: tr(sceneMeta.title),
              })
            );

            const actionGroup = [
              state && sceneId === state.wallpaper_scene
                ? h("span", { className: "wp-selected-badge" }, checkSvg(13), h("span", { text: tr("Selected") }))
                : state && caps && caps.canSelectScene
                  ? createButton(state.wallpaper ? tr("Apply Scene") : tr("Select Scene"), {
                      compact: true,
                      focusId: "wp-modal-select",
                      onClick: () => {
                        send({ type: "set_wallpaper_scene", scene: sceneId });
                        if (
                          trialLevel !== null &&
                          canSaveMotionLevel &&
                          trialLevel !== state.wallpaper_motion_level
                        ) {
                          send({ type: "set_wallpaper_motion_level", level: trialLevel });
                        }
                        if (
                          trialDetails !== null &&
                          canSaveMotionDetails &&
                          trialDetails !== state.wallpaper_motion_details
                        ) {
                          send({ type: "set_wallpaper_motion_details", on: trialDetails });
                        }
                        trialLevel = null;
                        trialDetails = null;
                        handle.close();
                      },
                    })
                  : null,
              createButton(tr("Done"), {
                primary: true,
                compact: true,
                focusId: "wp-modal-done",
                onClick: () => handle.close(),
              }),
            ];

            const timePicker = h(
              "div",
              { style: { width: "136px" } },
              createSegments({
                label: tr("Preview lighting"),
                choices: PREVIEW_TIMES,
                value: time,
                focusPrefix: "wp-modal-time",
                onChange: (next, e) => {
                  time = next;
                  resetTrial();
                  loadCurrentImageFn();
                  renderControlsFn(isKeyboardEvent(e) ? `wp-modal-time:${next}` : null);
                },
              })
            );

            zoomOutBtn = createButton(null, {
              compact: true,
              className: "icon-only",
              icon: minusSvg(12),
              disabled: zoomFactor <= 1,
              ariaLabel: tr("Zoom Out"),
              title: tr("Zoom out (-)"),
              focusId: "wp-modal-zoom-out",
              onClick: (e) => {
                const r = viewportEl.getBoundingClientRect();
                scaleTo(zoomFactor - 0.5, 0.5, 0.5, r.width, r.height);
                applyTransformFn();
                renderControlsFn(
                  isKeyboardEvent(e)
                    ? zoomFactor <= 1
                      ? "wp-modal-zoom-fit"
                      : "wp-modal-zoom-out"
                    : null
                );
              },
            });

            zoomFitBtn = createButton(
              zoomFactor === 1 ? tr("Fit") : tr("{0}%", Math.round(zoomFactor * 100)),
              {
                compact: true,
                ariaLabel: tr("Fit to Window"),
                title: tr("Fit to window (0)"),
                className: "tabular wp-zoom-fit-btn",
                focusId: "wp-modal-zoom-fit",
                onClick: (e) => {
                  resetZoom();
                  applyTransformFn();
                  renderControlsFn(isKeyboardEvent(e) ? "wp-modal-zoom-fit" : null);
                },
              }
            );

            zoomInBtn = createButton(null, {
              compact: true,
              className: "icon-only",
              icon: plusSvg(12),
              disabled: zoomFactor >= 3,
              ariaLabel: tr("Zoom In"),
              title: tr("Zoom in (+)"),
              focusId: "wp-modal-zoom-in",
              onClick: (e) => {
                const r = viewportEl.getBoundingClientRect();
                scaleTo(zoomFactor + 0.5, 0.5, 0.5, r.width, r.height);
                applyTransformFn();
                renderControlsFn(
                  isKeyboardEvent(e)
                    ? zoomFactor >= 3
                      ? "wp-modal-zoom-fit"
                      : "wp-modal-zoom-in"
                    : null
                );
              },
            });

            const zoomGroup = h(
              "div",
              { className: "wp-zoom-group" },
              zoomOutBtn,
              zoomFitBtn,
              zoomInBtn
            );

            const fullscreenBtn = createButton(null, {
              compact: true,
              className: "icon-only",
              ariaLabel: isFullscreen ? tr("Exit Full Screen") : tr("Full Screen"),
              title: isFullscreen
                ? tr("Exit full screen (F, F11, or Esc)")
                : tr("Full screen (F or F11)"),
              focusId: "wp-modal-fullscreen",
              icon: fullscreenSvg(15, isFullscreen),
              onClick: (e) => setFullscreen(!isFullscreen, isKeyboardEvent(e)),
            });
            fullscreenBtn.setAttribute("aria-pressed", String(isFullscreen));

            controlsBox.appendChild(
              h(
                "div",
                { className: "wp-preview-bar" },
                navGroup,
                h(
                  "div",
                  { className: "wp-preview-center" },
                  timePicker,
                  zoomGroup,
                  fullscreenBtn
                ),
                h("div", { className: "row-actions" }, ...actionGroup)
              )
            );
            syncControlsHeightFn();
          },
          preferredFocusId
        );
      };

      loadCurrentImageFn();
      renderControlsFn();
      initRafId = requestAnimationFrame(() => {
        initRafId = null;
        if (disposed) return;
        syncLayerSizeFn();
        syncControlsHeightFn();
      });
    },
  });
}
