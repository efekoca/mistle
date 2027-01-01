/**
 * Mistle Home for Windows — WebView2 frontend entry point.
 * Connects to the Rust host via js/bridge.js, synchronizes theme/accessibility/visibility,
 * and renders Connection chrome, Tour banner, and the 4 Mac-parity tabs.
 */

import { speak, spoken, tr } from "./js/words.js";
import { loadTokens } from "./js/assets.js";
import {
  onHostMessage,
  requestStartAgent,
  sendCommand,
  sendReady,
  sendReconnect,
  sendSetTourCompleted,
  sendSetTreeGifts,
} from "./js/bridge.js";
import {
  DEFAULT_TREE_GIFTS,
  availableTabs,
  normalizeTreeGifts,
} from "./js/constants.js";
import {
  announceStatus,
  clear,
  closeSvg,
  createButton,
  createSegments,
  eolinGlyphSvg,
  getActiveDialog,
  h,
  isPointerPressed,
  onPointerRelease,
  warningTriangleSvg,
} from "./js/dom.js";
import { openTreeEditorModal } from "./js/tree-render.js";
import { renderGeneralTab } from "./js/views/general-tab.js";
import { PostcardController, renderObjectsTab } from "./js/views/objects-tab.js";
import { renderSnowTab } from "./js/views/snow-tab.js";
import { TOUR_STEPS, renderTourBanner } from "./js/views/tour.js";
import { renderWallpaperTab } from "./js/views/wallpaper-tab.js";

speak(spoken());

const mqDark = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
const mqForcedColors = window.matchMedia ? window.matchMedia("(forced-colors: active)") : null;
const mqReduceMotion = window.matchMedia
  ? window.matchMedia("(prefers-reduced-motion: reduce)")
  : null;

const initialTreeGifts = normalizeTreeGifts(DEFAULT_TREE_GIFTS);

const store = {
  connection: { kind: "connecting" },
  protocolVersion: 3,
  hostInfo: null,
  state: null,
  wallpaperTimeMode: "auto",
  treeGifts: initialTreeGifts,
  visible: true,
  activeTab: "snow",
  showTour: false,
  tourPage: 0,
  transientError: null,
  startingAgent: false,
  uiState: {
    customBreakOpen: false,
    customBreakInput: "",
    snowballScreen: null,
    tourPreviewing: false,
    lastTourPreviewing: false,
    memoryTrying: false,
    lastMemoryPreviewing: false,
    lastMemoryKey: null,
    sizeDrafts: {},
    windowSnowDraft: null,
    windowSnowTimer: null,
    treePositionReset: false,
    treePositionResetTimer: null,
    treeGifts: initialTreeGifts,
    recipeInput: "",
    catNameDraft: null,
    recipeCopied: false,
    recipeCopiedTimer: null,
    recipeFeedback: null,
    recipeFeedbackIsError: false,
    pendingRecipeTryUntil: 0,
    wallpaperTime: "day",
    wallpaperTimeUserSet: false,
    pendingGalleryFocusId: null,
    crashReportMs: null,
    crashFeedback: null,
  },
};

const modalUpdaters = new Set();
let renderScheduled = false;
let renderDeferredForPointer = false;
let imeComposing = false;
let renderDeferredForIme = false;
let pendingFocusId = null;
let lastStateJson = null;
let lastRenderedTab = null;
let pendingScrollTop = false;
let pendingScrollSelector = null;

const postcard = new PostcardController(() => scheduleRender());

function isDarkTheme() {
  if (store.hostInfo && typeof store.hostInfo.dark_mode === "boolean") {
    return store.hostInfo.dark_mode;
  }
  return Boolean(mqDark && mqDark.matches);
}

function isHighContrast() {
  return Boolean(
    (store.hostInfo && store.hostInfo.high_contrast) ||
      (mqForcedColors && mqForcedColors.matches)
  );
}

function isReduceMotion() {
  return Boolean(
    (store.hostInfo && store.hostInfo.reduce_motion) ||
      (mqReduceMotion && mqReduceMotion.matches)
  );
}

let loadedTokens = null;

function syncDocumentSignals() {
  const root = document.documentElement;
  const dark = isDarkTheme();
  const hc = isHighContrast();
  root.dataset.theme = dark ? "dark" : "light";
  root.dataset.highContrast = String(hc);
  root.dataset.reduceMotion = String(isReduceMotion());
  root.dataset.visible = String(Boolean(store.visible));

  if (loadedTokens && !hc) {
    const uiPalette = dark ? loadedTokens.ui?.dark : loadedTokens.ui?.light;
    if (uiPalette?.canvas?.hex) root.style.setProperty("--canvas", uiPalette.canvas.hex);
    if (uiPalette?.card?.hex) root.style.setProperty("--card", uiPalette.card.hex);
    const inkHex = dark ? loadedTokens.core?.pearl?.hex : loadedTokens.core?.ink?.hex;
    if (inkHex) root.style.setProperty("--ink", inkHex);
    if (dark && loadedTokens.core?.silver?.hex) {
      root.style.setProperty("--soft", loadedTokens.core.silver.hex);
    } else if (!dark) {
      root.style.removeProperty("--soft");
    }
    if (dark && loadedTokens.core?.warmLight?.hex) {
      root.style.setProperty("--resume-time", loadedTokens.core.warmLight.hex);
    } else if (!dark) {
      root.style.removeProperty("--resume-time");
    }
  } else {
    root.style.removeProperty("--canvas");
    root.style.removeProperty("--card");
    root.style.removeProperty("--ink");
    root.style.removeProperty("--soft");
    root.style.removeProperty("--resume-time");
  }
}

function getSnapshot() {
  return {
    connection: store.connection,
    protocolVersion: store.protocolVersion,
    hostInfo: store.hostInfo,
    state: store.state,
    wallpaperTimeMode: store.wallpaperTimeMode,
    treeGifts: store.treeGifts,
    visible: store.visible,
    dark: isDarkTheme(),
    highContrast: isHighContrast(),
    reduceMotion: isReduceMotion(),
  };
}

function notifyModals(error = null) {
  const snap = { ...getSnapshot(), error };
  return [...modalUpdaters].map((fn) => fn(snap)).includes(true);
}

function registerModalUpdater(fn) {
  modalUpdaters.add(fn);
  return () => modalUpdaters.delete(fn);
}

function endTourPreviewIfNeeded({ sendEnd = true } = {}) {
  if (!store.uiState.tourPreviewing) return;
  store.uiState.tourPreviewing = false;
  store.uiState.lastTourPreviewing = false;
  if (sendEnd) {
    sendCommand({ type: "end_preview" });
  }
}

function toggleTourFlurryPreview() {
  if (store.uiState.tourPreviewing) {
    endTourPreviewIfNeeded();
    announceStatus(tr("Flurry preview stopped."));
    scheduleRender("tour-try-flurry");
    return;
  }
  const state = store.state;
  if (!state || state.paused) return;
  const densities = Array.isArray(state.densities) ? state.densities : [];
  const winds = Array.isArray(state.winds) ? state.winds : [];
  const heavyDensity = densities.length > 0 ? densities[densities.length - 1] : null;
  const breezyWind = winds.length > 0 ? winds[winds.length - 1] : null;
  if (!heavyDensity && !breezyWind) return;

  store.transientError = null;
  store.uiState.pendingRecipeTryUntil = 0;
  store.uiState.memoryTrying = false;
  store.uiState.tourPreviewing = true;
  store.uiState.lastTourPreviewing = false;
  const cmd = { type: "preview" };
  if (heavyDensity) cmd.density = heavyDensity;
  if (breezyWind) cmd.wind = breezyWind;
  sendCommand(cmd);
  announceStatus(tr("Previewing a snow flurry. Your saved settings are unchanged."));
  scheduleRender("tour-try-flurry");
}

function sendAgentCommand(command) {
  // Clear transient error once the user initiates a new action.
  store.transientError = null;
  if (command?.type !== "preview_recipe") {
    store.uiState.pendingRecipeTryUntil = 0;
  }
  if (store.uiState.tourPreviewing && command) {
    if (command.type === "set_paused" && command.paused) {
      endTourPreviewIfNeeded();
    } else if (
      command.type === "preview" ||
      command.type === "preview_recipe" ||
      command.type === "end_preview" ||
      command.type === "set_density" ||
      command.type === "set_wind" ||
      command.type === "rest_wind" ||
      command.type === "hold_wind" ||
      command.type === "apply_recipe" ||
      command.type === "reset_effects"
    ) {
      store.uiState.tourPreviewing = false;
      store.uiState.lastTourPreviewing = false;
    }
  }
  sendCommand(command);
}

function finishTour() {
  endTourPreviewIfNeeded();
  store.showTour = false;
  sendSetTourCompleted(true);
  scheduleRender(`tab:${store.activeTab}`);
}

function navigateFromTourToTab(nextTab) {
  endTourPreviewIfNeeded();
  store.showTour = false;
  sendSetTourCompleted(true);
  if (store.activeTab !== nextTab) {
    setActiveTab(nextTab);
  } else {
    scheduleRender(`tab:${store.activeTab}`);
  }
}

function previewTabFromTour(nextTab, { scrollSelector = null, focusId = null } = {}) {
  endTourPreviewIfNeeded();
  pendingScrollSelector = scrollSelector;
  if (store.activeTab !== nextTab) {
    setActiveTab(nextTab);
    if (focusId) pendingFocusId = focusId;
  } else {
    scheduleRender(focusId);
  }
}

function openTourTreeEditor() {
  const state = store.state;
  if (!state || !state.tree) return;
  const currentTree = state.tree;
  const currentGifts = store.treeGifts;
  openTreeEditorModal(
    currentTree,
    () => {
      const latest = store.state;
      return latest && latest.tree ? latest.tree.enabled : currentTree.enabled;
    },
    (updated) => sendAgentCommand({ type: "set_tree", tree: updated }),
    {
      initialGifts: currentGifts,
      onSaveGifts: (nextGifts) => sendSetTreeGifts(normalizeTreeGifts(nextGifts)),
      initialMode: "ornaments",
      onRegisterModalUpdater: registerModalUpdater,
      getLatestState: () => store.state,
    }
  );
}

function hideTreeReset() {
  clearTimeout(store.uiState.treePositionResetTimer);
  store.uiState.treePositionReset = false;
}

function confirmTreeReset() {
  const { uiState } = store;
  hideTreeReset();
  uiState.treePositionReset = true;
  announceStatus(tr("Position reset."));
  uiState.treePositionResetTimer = setTimeout(() => {
    uiState.treePositionReset = false;
    scheduleRender();
  }, 2500);
}

function openTour() {
  endTourPreviewIfNeeded();
  if (store.activeTab === "general") {
    store.activeTab = "snow";
  }
  store.tourPage = 0;
  store.showTour = true;
  pendingScrollTop = true;
  scheduleRender("tour-continue");
}

function setActiveTab(nextTab) {
  if (nextTab === store.activeTab) return;
  endTourPreviewIfNeeded();
  store.uiState.pendingRecipeTryUntil = 0;
  store.uiState.pendingGalleryFocusId = null;
  if (store.activeTab === "objects" && store.uiState.memoryTrying) {
    store.uiState.memoryTrying = false;
    sendCommand({ type: "end_preview" });
  }
  if (store.activeTab === "objects") {
    postcard.stopAnimation();
  }
  store.activeTab = nextTab;
  scheduleRender(`tab:${nextTab}`);
}

function scheduleRender(focusId = null) {
  if (focusId) pendingFocusId = focusId;
  if (renderScheduled) return;
  renderScheduled = true;
  requestAnimationFrame(() => {
    renderScheduled = false;
    if (imeComposing) {
      renderDeferredForIme = true;
      return;
    }
    if (isPointerPressed()) {
      if (!renderDeferredForPointer) {
        renderDeferredForPointer = true;
        onPointerRelease(() => {
          renderDeferredForPointer = false;
          scheduleRender();
        });
      }
      return;
    }
    renderApp();
  });
}

function renderApp() {
  syncDocumentSignals();

  const root = document.getElementById("app");
  if (!root) return;

  // Capture focus & scroll state before replacing content
  const prevScrollEl = root.querySelector(".scroll-body");
  const prevScrollTop = prevScrollEl ? prevScrollEl.scrollTop : 0;
  const inUse = (selector) => (prevScrollTop > 0 ? prevScrollEl.querySelector(selector) : null);
  const held = inUse(":focus-visible") ?? inUse("[data-focus-id]:hover");
  const heldTop = held?.getBoundingClientRect().top;
  const activeEl = document.activeElement;
  const inApp = Boolean(activeEl && root.contains(activeEl));
  let focusTargetId = pendingFocusId;
  let selectionStart = null;
  let selectionEnd = null;
  let selectionDirection = null;
  if (!focusTargetId && inApp && activeEl.dataset && activeEl.dataset.focusId) {
    focusTargetId = activeEl.dataset.focusId;
  }
  if (
    inApp &&
    activeEl.tagName === "INPUT" &&
    activeEl.type === "text" &&
    (!focusTargetId || focusTargetId === activeEl.dataset?.focusId)
  ) {
    selectionStart = activeEl.selectionStart;
    selectionEnd = activeEl.selectionEnd;
    selectionDirection = activeEl.selectionDirection || "none";
  }
  pendingFocusId = null;

  if (activeEl?.dataset?.focusId === "cat-name" && store.activeTab !== "objects") {
    activeEl.blur();
  }
  clear(root);

  if (!store.state) {
    lastRenderedTab = null;
    pendingScrollTop = false;
    postcard.stopAnimation();
    root.appendChild(renderConnectionScreen());
    restoreFocus(root, focusTargetId, selectionStart, selectionEnd, selectionDirection, inApp);
    return;
  }

  const state = store.state;
  const tabs = availableTabs(state);
  if (!tabs.some((t) => t.id === store.activeTab)) {
    store.activeTab = "snow";
  }

  // Tab bar chrome (Win32 native window draws the titlebar)
  const chrome = h(
    "header",
    { className: "app-chrome" },
    h(
      "div",
      { className: "tabs-wrap" },
      createSegments({
        label: tr("Settings"),
        choices: tabs,
        value: store.activeTab,
        kind: "tabs",
        focusPrefix: "tab",
        tabIdPrefix: "tab-",
        panelIdPrefix: "tabpanel-",
        onChange: (next) => setActiveTab(next),
      })
    )
  );

  // Error banners (persistent state.settings_error + dismissible transient Error)
  const banners = [];
  if (state.settings_error) {
    banners.push(
      h(
        "div",
        { className: "error-banner", role: "alert" },
        warningTriangleSvg(16),
        h("span", { className: "error-banner-text", text: state.settings_error })
      )
    );
  }
  if (store.transientError) {
    banners.push(
      h(
        "div",
        { className: "error-banner", role: "alert" },
        warningTriangleSvg(16),
        h("span", { className: "error-banner-text", text: store.transientError }),
        h(
          "button",
          {
            type: "button",
            className: "error-banner-close",
            "aria-label": tr("Dismiss error"),
            dataset: { focusId: "error-banner-close" },
            onClick: () => {
              store.transientError = null;
              scheduleRender();
            },
          },
          closeSvg(12)
        )
      )
    );
  }
  if (banners.length > 0) {
    chrome.appendChild(h("div", { className: "error-stack" }, ...banners));
  }

  // Optional non-blocking first-run Tour banner rendered at the top of .scroll-body
  const tourNode = store.showTour
    ? renderTourBanner({
        page: store.tourPage,
        state,
        hostInfo: store.hostInfo,
        treeGifts: store.treeGifts,
        tourPreviewing: Boolean(store.uiState.tourPreviewing),
        canExploreObjects: tabs.some((t) => t.id === "objects"),
        canExploreWallpaper: tabs.some((t) => t.id === "wallpaper"),
        onSetPage: (nextPage, { viaDot = false } = {}) => {
          const prevPage = store.tourPage;
          const clamped = Math.max(0, Math.min(TOUR_STEPS.length - 1, nextPage));
          if (clamped !== 0) {
            endTourPreviewIfNeeded();
          }
          store.tourPage = clamped;
          const step = TOUR_STEPS[clamped];
          if (step) {
            announceStatus(tr("Step {0} of {1}: {2}", clamped + 1, TOUR_STEPS.length, tr(step.title)));
          }
          const focusTarget = viaDot
            ? `tour-dot:${clamped}`
            : clamped >= TOUR_STEPS.length - 1
              ? "tour-done"
              : clamped < prevPage && clamped > 0
                ? "tour-back"
                : "tour-continue";
          scheduleRender(focusTarget);
        },
        onFinish: finishTour,
        onOpenTreeEditor: openTourTreeEditor,
        onPreviewWallpaperTab: () =>
          previewTabFromTour("wallpaper", { focusId: "tour-try-wallpaper" }),
        onPreviewPostcard: () =>
          previewTabFromTour("objects", {
            scrollSelector: ".postcard-stage",
            focusId: "postcard-stage",
          }),
        onExploreObjects: () => navigateFromTourToTab("objects"),
        onSendCommand: sendAgentCommand,
        onToggleFlurryPreview: toggleTourFlurryPreview,
      })
    : null;

  // Active tab content
  const dark = isDarkTheme();
  const reduceMotion = isReduceMotion();
  let tabNodes = [];

  if (store.activeTab === "snow") {
    postcard.stopAnimation();
    tabNodes = renderSnowTab({
      state,
      isDark: dark,
      reduceMotion,
      uiState: store.uiState,
      send: sendAgentCommand,
      getLatestState: () => store.state,
      requestRender: (fid) => scheduleRender(fid),
    });
  } else if (store.activeTab === "objects") {
    tabNodes = renderObjectsTab({
      state,
      hostInfo: store.hostInfo,
      wallpaperTimeMode: store.wallpaperTimeMode,
      treeGifts: store.treeGifts,
      visible: store.visible,
      reduceMotion,
      uiState: store.uiState,
      postcard,
      send: sendAgentCommand,
      sendSetTreeGifts,
      getLatestState: () => store.state,
      getLatestTreeGifts: () => store.treeGifts,
      onRegisterModalUpdater: registerModalUpdater,
      requestRender: (fid) => scheduleRender(fid),
    });
  } else if (store.activeTab === "wallpaper") {
    postcard.stopAnimation();
    tabNodes = renderWallpaperTab({
      state,
      hostInfo: store.hostInfo,
      wallpaperTimeMode: store.wallpaperTimeMode,
      uiState: store.uiState,
      send: sendAgentCommand,
      getSnapshot,
      onRegisterModalUpdater: registerModalUpdater,
      requestRender: (fid) => scheduleRender(fid),
    });
  } else {
    postcard.stopAnimation();
    tabNodes = renderGeneralTab({
      state,
      hostInfo: store.hostInfo,
      isDark: dark,
      showTour: store.showTour,
      uiState: store.uiState,
      send: sendAgentCommand,
      onOpenTour: openTour,
      onError: (message) => {
        store.transientError = message;
        announceStatus(message);
        scheduleRender();
      },
      getSnapshot,
      onRegisterModalUpdater: registerModalUpdater,
      requestRender: (fid) => scheduleRender(fid),
    });
  }

  const activeTabMeta = tabs.find((t) => t.id === store.activeTab);
  const activeTabTitle = activeTabMeta ? tr(activeTabMeta.title) : store.activeTab;

  const tabPanel = h(
    "div",
    {
      id: `tabpanel-${store.activeTab}`,
      className: "tab-panel-body",
      role: "tabpanel",
      "aria-labelledby": `tab-${store.activeTab}`,
    },
    ...tabNodes
  );

  const scrollBody = h(
    "main",
    {
      className: "scroll-body",
      "aria-label": tr("{0} settings", activeTabTitle),
    },
    tourNode,
    tabPanel
  );

  const syncChromeScrolled = () => {
    chrome.classList.toggle("is-scrolled", scrollBody.scrollTop > 2);
  };
  scrollBody.addEventListener("scroll", syncChromeScrolled, { passive: true });

  root.appendChild(chrome);
  root.appendChild(scrollBody);

  const toTop = pendingScrollTop || store.activeTab !== lastRenderedTab;
  scrollBody.scrollTop = toTop ? 0 : prevScrollTop;
  // The control in use, by keyboard or pointer, stays in place when something above comes or goes.
  const heldNow = held && !toTop ? findByFocusId(scrollBody, held.dataset.focusId) : null;
  if (heldNow) scrollBody.scrollTop += heldNow.getBoundingClientRect().top - heldTop;
  pendingScrollTop = false;
  const targetSelector = pendingScrollSelector;
  pendingScrollSelector = null;
  if (targetSelector) {
    const match = scrollBody.querySelector(targetSelector);
    const scrollTarget = match ? match.closest(".card") || match : null;
    if (scrollTarget && typeof scrollTarget.scrollIntoView === "function") {
      scrollTarget.scrollIntoView({ block: "start", behavior: "auto" });
    }
  }
  lastRenderedTab = store.activeTab;
  syncChromeScrolled();
  restoreFocus(root, focusTargetId, selectionStart, selectionEnd, selectionDirection, inApp);
}

function renderConnectionScreen() {
  const kind = store.connection ? store.connection.kind : "connecting";

  if (kind === "version_mismatch") {
    const agentVer = store.connection.agent_version;
    return h(
      "main",
      { className: "connection-screen", role: "main" },
      h("div", { className: "connection-icon warn" }, warningTriangleSvg(38)),
      h("h1", { className: "connection-title", text: tr("Mistle Version Mismatch") }),
      h("p", {
        className: "connection-detail",
        text: tr("Quit Mistle from the system tray, then reopen the updated app."),
      }),
      h("p", {
        className: "connection-meta tabular selectable",
        text: tr("Agent protocol v{0}, Home protocol v{1}", agentVer, store.protocolVersion),
      }),
      h(
        "div",
        { className: "connection-actions" },
        createButton(tr("Try Again"), {
          primary: true,
          focusId: "conn-retry",
          onClick: () => sendReconnect(),
        })
      )
    );
  }

  if (kind === "not_running") {
    const canStart = Boolean(store.hostInfo && store.hostInfo.can_start_agent);
    return h(
      "main",
      { className: "connection-screen", role: "main" },
      h("div", { className: "connection-icon soft" }, eolinGlyphSvg(40, true)),
      h("h1", { className: "connection-title", text: tr("Mistle isn’t running") }),
      h("p", {
        className: "connection-detail",
        text: tr("Settings appear here while Mistle is running."),
      }),
      store.transientError
        ? h(
            "div",
            { className: "error-banner connection-error-banner", role: "alert" },
            warningTriangleSvg(16),
            h("span", { className: "error-banner-text", text: store.transientError }),
            h(
              "button",
              {
                type: "button",
                className: "error-banner-close",
                "aria-label": tr("Dismiss error"),
                dataset: { focusId: "conn-error-banner-close" },
                onClick: () => {
                  store.transientError = null;
                  scheduleRender();
                },
              },
              closeSvg(12)
            )
          )
        : null,
      h(
        "div",
        { className: "connection-actions" },
        canStart
          ? createButton(store.startingAgent ? tr("Starting…") : tr("Start Mistle"), {
              primary: true,
              disabled: store.startingAgent,
              focusId: "conn-start",
              onClick: async () => {
                store.startingAgent = true;
                store.transientError = null;
                scheduleRender();
                try {
                  const res = await requestStartAgent();
                  if (!res || !res.ok) {
                    store.startingAgent = false;
                    store.transientError = (res && res.error) || tr("Couldn’t start Mistle.");
                    scheduleRender();
                  } else if (store.connection && store.connection.kind !== "not_running") {
                    store.startingAgent = false;
                    scheduleRender();
                  }
                } catch (err) {
                  store.startingAgent = false;
                  store.transientError =
                    (err && err.message) || tr("Couldn’t start Mistle.");
                  scheduleRender();
                }
              },
            })
          : null,
        createButton(tr("Try Again"), {
          focusId: "conn-retry",
          onClick: () => {
            store.startingAgent = false;
            store.transientError = null;
            sendReconnect();
          },
        })
      )
    );
  }

  // Connecting (or Connected awaiting initial State snapshot)
  return h(
    "main",
    { className: "connection-screen", role: "main" },
    h("div", { className: "connection-icon" }, eolinGlyphSvg(40, false)),
    h("h1", { className: "connection-title", text: tr("Connecting to Mistle…") }),
    h("p", {
      className: "connection-detail",
      text: tr("Checking for Mistle on this PC."),
    }),
    h("div", { className: "spinner", "aria-hidden": "true" })
  );
}

function findByFocusId(root, focusId) {
  return root.querySelector(`[data-focus-id="${CSS.escape(focusId)}"]`);
}

function restoreFocus(
  root,
  focusId,
  selectionStart,
  selectionEnd,
  selectionDirection,
  wasInApp
) {
  if (getActiveDialog()) return;
  if (focusId) {
    const el = findByFocusId(root, focusId);
    if (el && !el.disabled) {
      el.focus({ preventScroll: true });
      if (
        el.tagName === "INPUT" &&
        el.type === "text" &&
        selectionStart !== null &&
        selectionEnd !== null
      ) {
        try {
          el.setSelectionRange(selectionStart, selectionEnd, selectionDirection || "none");
        } catch {
          // Ignore unsupported input types.
        }
      }
      return;
    }
  }
  if (wasInApp) {
    const fallback =
      root.querySelector('[role="tab"][aria-selected="true"]:not([disabled])') ||
      root.querySelector("button:not([disabled])");
    if (fallback && typeof fallback.focus === "function") {
      fallback.focus({ preventScroll: true });
    }
  }
}

// Subscribe to Rust host messages
onHostMessage((msg) => {
  switch (msg.type) {
    case "host_info": {
      store.hostInfo = msg;
      syncDocumentSignals();
      notifyModals();
      if (msg.start_tour === true) {
        openTour();
      } else {
        scheduleRender();
      }
      break;
    }
    case "connection": {
      store.connection = msg.status || { kind: "connecting" };
      if (typeof msg.protocol_version === "number") {
        store.protocolVersion = msg.protocol_version;
      }
      if (store.connection.kind !== "not_running") {
        store.startingAgent = false;
      }
      if (store.connection.kind !== "connected") {
        store.state = null;
        store.wallpaperTimeMode = "auto";
        store.treeGifts = normalizeTreeGifts(DEFAULT_TREE_GIFTS);
        store.uiState.treeGifts = store.treeGifts;
        lastStateJson = null;
        endTourPreviewIfNeeded({ sendEnd: false });
        store.uiState.memoryTrying = false;
        store.uiState.lastMemoryPreviewing = false;
        store.uiState.wallpaperTimeUserSet = false;
        if (store.uiState.recipeCopiedTimer != null) {
          clearTimeout(store.uiState.recipeCopiedTimer);
          store.uiState.recipeCopiedTimer = null;
        }
        store.uiState.recipeCopied = false;
        hideTreeReset();
        store.uiState.sizeDrafts = {};
        store.uiState.windowSnowDraft = null;
        store.uiState.catNameDraft = null;
        store.uiState.pendingRecipeTryUntil = 0;
        store.uiState.pendingGalleryFocusId = null;
      }
      notifyModals();
      scheduleRender();
      break;
    }
    case "wallpaper_time": {
      if (msg.time === "auto" || msg.time === "day" || msg.time === "night") {
        let changed = false;
        if (msg.time === "day" || msg.time === "night") {
          if (store.uiState.wallpaperTimeUserSet) {
            store.uiState.wallpaperTimeUserSet = false;
            changed = true;
          }
          if (store.uiState.wallpaperTime !== msg.time) {
            store.uiState.wallpaperTime = msg.time;
            changed = true;
          }
        }
        if (msg.time !== store.wallpaperTimeMode) {
          store.wallpaperTimeMode = msg.time;
          changed = true;
        }
        if (changed) {
          notifyModals();
          scheduleRender();
        }
      }
      break;
    }
    case "tree_gifts": {
      const next = normalizeTreeGifts(msg.gifts);
      if (JSON.stringify(next) !== JSON.stringify(store.treeGifts)) {
        store.treeGifts = next;
        store.uiState.treeGifts = next;
        notifyModals();
        scheduleRender();
      }
      break;
    }
    case "agent_message": {
      const inner = msg.message;
      if (!inner || typeof inner !== "object") break;
      if (inner.type === "state") {
        const languageChanged = speak(inner.language);
        const stateJson = JSON.stringify(inner);
        const wasStarting = store.startingAgent;
        store.startingAgent = false;
        // Each applied command acknowledges a request, even when no setting changed.
        if (!languageChanged && stateJson === lastStateJson && !wasStarting && !inner.applied) {
          break;
        }
        const prevChanging = Boolean(store.state && store.state.wallpaper_changing);
        const nextChanging = Boolean(inner.wallpaper_changing);
        if (inner.recipe_trial) {
          store.uiState.memoryTrying = false;
          store.uiState.pendingRecipeTryUntil = 0;
        }
        const activePreview = Boolean(inner.previewing) && !inner.recipe_trial;
        if (store.uiState.tourPreviewing) {
          if (inner.paused) {
            endTourPreviewIfNeeded();
          } else if (store.uiState.lastTourPreviewing && !activePreview) {
            store.uiState.tourPreviewing = false;
          }
        }
        store.uiState.lastTourPreviewing = activePreview;
        lastStateJson = stateJson;
        store.state = inner;
        if (languageChanged) {
          store.transientError = null;
          if (store.uiState.recipeFeedback?.fromAgent) store.uiState.recipeFeedback = null;
          if (postcard.messageIsError) postcard.message = null;
          if (postcard.loadError) postcard.loadedKey = null;
          const live = document.getElementById("live-region");
          if (live) live.textContent = "";
          getActiveDialog()?.refreshLanguage();
        }
        if (inner.applied?.type === "reset_tree_positions") confirmTreeReset();
        // A submitted name stays in its field until the agent has it.
        const catName = store.uiState.catNameDraft;
        if (catName?.sent && (catName.text || inner.cat_default_name) === inner.cat_name) {
          store.uiState.catNameDraft = null;
        }
        let nextFocusId = null;
        if (prevChanging && !nextChanging && store.uiState.pendingGalleryFocusId) {
          if (store.activeTab === "wallpaper") {
            nextFocusId = store.uiState.pendingGalleryFocusId;
          }
          store.uiState.pendingGalleryFocusId = null;
        }
        notifyModals();
        scheduleRender(nextFocusId);
      } else if (inner.type === "error") {
        if (store.uiState.catNameDraft?.sent) store.uiState.catNameDraft = null;
        store.uiState.sizeDrafts = {};
        // It may be the answer to the last of several resets.
        hideTreeReset();
        if (
          Date.now() < (store.uiState.pendingRecipeTryUntil || 0) &&
          store.activeTab === "objects" && inner.message
        ) {
          store.uiState.recipeFeedback = { text: inner.message, isError: true, fromAgent: true };
          store.uiState.pendingRecipeTryUntil = 0;
          announceStatus(inner.message);
          scheduleRender("recipe-input");
          break;
        }
        const error = inner.message || tr("Mistle could not complete that action.");
        if (notifyModals(error)) break;
        store.transientError = error;
        announceStatus(error);
        scheduleRender();
      }
      break;
    }
    case "window_visibility": {
      store.visible = Boolean(msg.visible);
      syncDocumentSignals();
      if (!store.visible) {
        postcard.stopAnimation();
        if (store.uiState.tourPreviewing) {
          endTourPreviewIfNeeded();
          scheduleRender();
        }
      } else if (store.state && store.activeTab === "objects") {
        scheduleRender();
      }
      notifyModals();
      break;
    }
    default:
      break;
  }
});

// React to OS media query updates as backup alongside host_info
for (const mq of [mqDark, mqForcedColors, mqReduceMotion]) {
  if (mq && typeof mq.addEventListener === "function") {
    mq.addEventListener("change", () => {
      syncDocumentSignals();
      notifyModals();
      scheduleRender();
    });
  }
}

document.addEventListener("compositionstart", () => {
  imeComposing = true;
});

document.addEventListener("compositionend", () => {
  imeComposing = false;
  if (renderDeferredForIme) {
    renderDeferredForIme = false;
    scheduleRender();
  }
});

document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    postcard.stopAnimation();
  }
});

// The Auto light of the postcard follows the clock while the card is open.
setInterval(() => {
  if (store.visible && store.state && store.activeTab === "objects" && postcard.lightIsStale) {
    scheduleRender();
  }
}, 60_000);

// Keyboard shortcuts for switching tabs (Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+1..Ctrl+4)
document.addEventListener("keydown", (e) => {
  if (!store.state || getActiveDialog()) return;
  if (!e.ctrlKey || e.altKey || e.metaKey) return;
  const tabs = availableTabs(store.state);
  if (tabs.length < 2) return;

  if (e.key === "Tab") {
    e.preventDefault();
    const idx = Math.max(0, tabs.findIndex((t) => t.id === store.activeTab));
    const delta = e.shiftKey ? -1 : 1;
    const next = tabs[(idx + delta + tabs.length) % tabs.length];
    if (next) setActiveTab(next.id);
    return;
  }

  if (!e.shiftKey && e.key >= "1" && e.key <= "4") {
    const idx = Number.parseInt(e.key, 10) - 1;
    if (idx >= 0 && idx < tabs.length) {
      e.preventDefault();
      setActiveTab(tabs[idx].id);
    }
  }
});

// Load art.mistle.local/tokens.json & start host handshake
loadTokens().then((tokens) => {
  if (tokens) {
    loadedTokens = tokens;
    syncDocumentSignals();
  }
});
syncDocumentSignals();
renderApp();
sendReady();
