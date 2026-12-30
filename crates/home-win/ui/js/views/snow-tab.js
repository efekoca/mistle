/**
 * Tab 1 — Snow (Effects status + Break row, Snowfall controls, Displays, Windows & Taskbar).
 */

import { tr, word } from "../words.js";
import {
  FLAKE_MODES,
  FLAKE_SIZES,
  computeBreakControls,
  disambiguateScreenNames,
  normalizeWindowsStatus,
  stripStatusSaveSuffix,
} from "../constants.js";
import {
  createButton,
  createCard,
  createChoiceRow,
  createHeading,
  createNote,
  createSegments,
  createSwitch,
  eolinMark,
  h,
  iconImg,
  iconMask,
} from "../dom.js";

const RESTING_WIND_NOTE =
  word("Rises and settles through the day; stays steady on battery, in Power Saver, or with reduced motion.");
const STEADY_WIND_NOTE = word("Your wind stays the same all day.");
const AUTOMATIC_NOTE =
  word("Snow and wind come and go by themselves, with clear spells between. Choosing a density or a wind turns this off.");
const FLAKE_STYLE_HINT =
  word("Natural uses only soft flakes. Subtle adds a few crystals. Rich makes the crystals stand out.");

function getCustomBreakError(raw, limit) {
  const trimmed = String(raw || "").trim();
  if (!trimmed) return null;
  if (!/^\d+$/.test(trimmed)) {
    return tr("Enter a whole number of minutes.");
  }
  const n = Number.parseInt(trimmed, 10);
  if (!Number.isSafeInteger(n) || n < 1 || n > limit) {
    return tr("Enter a number from 1 to {0}.", limit);
  }
  return null;
}

export function renderSnowTab({
  state,
  isDark,
  reduceMotion = false,
  uiState,
  send,
  getLatestState,
  requestRender,
}) {
  const nodes = [];
  nodes.push(renderEffectsCard({ state, isDark, uiState, send, requestRender }));
  nodes.push(renderSnowfallCard({ state, reduceMotion, send }));
  nodes.push(renderDisplaysCard({ state, send }));
  nodes.push(renderWindowsTaskbarCard({ state, uiState, send, getLatestState, requestRender }));
  return nodes;
}

function renderEffectsCard({ state, isDark, uiState, send, requestRender }) {
  const breakControls = computeBreakControls(state);
  if (breakControls && breakControls.endTime && uiState.customBreakOpen) {
    uiState.customBreakOpen = false;
  }

  const statusHeadline = tr(stripStatusSaveSuffix(state.status) || word("Snowing"));

  const header = h(
    "div",
    { className: "effects-header header-wash" },
    eolinMark(68, isDark, "effects-eolin"),
    h(
      "div",
      { className: "effects-status-group" },
      createNote(tr("Status")),
      h("div", { className: "effects-status-text", text: statusHeadline })
    ),
    h(
      "div",
      { className: "effects-toggle-col" },
      h("span", { className: "effects-toggle-label", text: tr("Effects"), "aria-hidden": "true" }),
      createSwitch({
        label: null,
        checked: !state.paused,
        inline: true,
        compact: true,
        ariaLabel: tr("Enable Effects"),
        focusId: "snow-enable-effects",
        title:
          state.break_until_ms == null
            ? tr("Pauses or resumes effects on every display without changing your wallpaper.")
            : tr("Turning effects on ends this break and clears any manual pause."),
        onChange: (enabled) => send({ type: "set_paused", paused: !enabled }),
      })
    )
  );

  const showBody = breakControls !== null || state.paused || state.paused_manually === true;
  if (!showBody) {
    return createCard("flush", header);
  }

  const bodyItems = [];
  if (breakControls) {
    bodyItems.push(renderBreakRow({ breakControls, uiState, send, requestRender }));
  }
  if (state.paused_manually === true) {
    bodyItems.push(
      createNote(tr("Effects stay paused after the break. Turn Effects back on to resume now."))
    );
  } else if (state.paused) {
    bodyItems.push(
      createNote(tr("Effects are hidden on every display. Your wallpaper stays as set."))
    );
  }

  return createCard("flush", header, h("div", { className: "effects-body" }, ...bodyItems));
}

function renderBreakRow({ breakControls, uiState, send, requestRender }) {
  if (breakControls.endTime) {
    const { endTime, pausedManually } = breakControls;
    const status = pausedManually ? tr("Break ends at {0}", endTime) : tr("Effects resume at {0}", endTime);
    const [before, after] = status.split(endTime);
    return h(
      "div",
      { className: "row-wrap" },
      h(
        "span",
        { className: "tabular", style: { fontSize: "12px", fontWeight: "500" } },
        before,
        h("span", { className: "break-time-accent", text: endTime }),
        after || null
      ),
      createButton(tr("End Break"), {
        primary: true,
        compact: true,
        focusId: "break-end",
        icon: iconMask("timer", 15, 15),
        title: breakControls.pausedManually
          ? tr("Ends the break; effects stay paused.")
          : tr("Resumes effects now."),
        onClick: () => send({ type: "end_break" }),
      })
    );
  }

  const presetButtons = breakControls.presets.map((minutes) =>
    createButton(minutes === 60 ? tr("1 hour") : tr("{0} min", minutes), {
      compact: true,
      focusId: `break-preset-${minutes}`,
      ariaLabel: tr("Take a break for {0} minutes", minutes),
      onClick: () => {
        uiState.customBreakOpen = false;
        send({ type: "start_break", minutes });
      },
    })
  );

  presetButtons.push(
    createButton(tr("Custom…"), {
      compact: true,
      focusId: "break-custom-toggle",
      className: uiState.customBreakOpen ? "active" : "",
      ariaLabel: tr("Choose a custom break duration"),
      ariaExpanded: String(Boolean(uiState.customBreakOpen)),
      onClick: () => {
        uiState.customBreakOpen = !uiState.customBreakOpen;
        if (uiState.customBreakOpen) {
          uiState.customBreakInput = "";
        }
        requestRender(
          uiState.customBreakOpen ? "break-custom-input" : "break-custom-toggle"
        );
      },
    })
  );

  const row = h(
    "div",
    { className: "col", style: { gap: "6px" } },
    h("span", { className: "break-row-label", text: tr("Take a Break") }),
    h("div", { className: "break-preset-row" }, ...presetButtons)
  );

  if (uiState.customBreakOpen) {
    const parsedMinutes = breakControls.parseMinutes(uiState.customBreakInput);
    const initialError = getCustomBreakError(uiState.customBreakInput, breakControls.limit);
    const submitCustom = () => {
      const mins = breakControls.parseMinutes(uiState.customBreakInput);
      if (mins === null) return;
      uiState.customBreakOpen = false;
      uiState.customBreakInput = "";
      send({ type: "start_break", minutes: mins });
      requestRender("break-custom-toggle");
    };

    const startBtn = createButton(tr("Start Break"), {
      primary: true,
      compact: true,
      disabled: parsedMinutes === null,
      focusId: "break-custom-start",
      onClick: submitCustom,
    });

    const errorHintEl = h("p", {
      id: "break-custom-error",
      className: "field-hint-error",
      role: "alert",
      text: initialError || "",
      hidden: !initialError,
    });

    const placeholder = tr("Minutes");
    const inputEl = h("input", {
      type: "text",
      inputMode: "numeric",
      className: "text-input tabular",
      placeholder,
      value: uiState.customBreakInput,
      "aria-label": tr("Break duration in minutes (1 to {0})", breakControls.limit),
      "aria-invalid": initialError ? "true" : null,
      "aria-describedby": "break-custom-error",
      size: placeholder.length,
      dataset: { focusId: "break-custom-input" },
      onInput: (e) => {
        uiState.customBreakInput = e.target.value;
        startBtn.disabled = breakControls.parseMinutes(uiState.customBreakInput) === null;
        const err = getCustomBreakError(uiState.customBreakInput, breakControls.limit);
        if (err) {
          if (errorHintEl.textContent !== err) errorHintEl.textContent = err;
          errorHintEl.hidden = false;
          inputEl.setAttribute("aria-invalid", "true");
        } else {
          if (errorHintEl.textContent !== "") errorHintEl.textContent = "";
          errorHintEl.hidden = true;
          inputEl.removeAttribute("aria-invalid");
        }
      },
      onKeyDown: (e) => {
        if (e.isComposing) return;
        if (e.key === "Enter") {
          e.preventDefault();
          submitCustom();
        } else if (e.key === "Escape") {
          e.preventDefault();
          uiState.customBreakOpen = false;
          requestRender("break-custom-toggle");
        }
      },
    });

    row.appendChild(
      h(
        "div",
        { className: "break-custom-panel", role: "group", "aria-label": tr("Custom break duration") },
        createNote(tr("Enter 1 to {0} minutes.", breakControls.limit)),
        h(
          "div",
          { className: "row-actions" },
          inputEl,
          startBtn,
          createButton(tr("Cancel"), {
            ghost: true,
            compact: true,
            focusId: "break-custom-cancel",
            onClick: () => {
              uiState.customBreakOpen = false;
              requestRender("break-custom-toggle");
            },
          })
        ),
        errorHintEl
      )
    );
  }

  return row;
}

function renderSnowfallCard({ state, reduceMotion = false, send }) {
  const items = [createHeading(tr("Snow"))];
  const automatic = state.automatic_weather === true;

  if (state.snowfall != null) {
    items.push(
      h(
        "div",
        { className: "col", style: { gap: "4px" } },
        createSwitch({
          label: h(
            "span",
            { className: "row-start" },
            iconMask("fall", 18, 18),
            h("span", { text: tr("Snowfall") })
          ),
          checked: state.snowfall,
          focusId: "snow-snowfall",
          title: tr("Stops the falling snow and keeps everything else on the desktop."),
          onChange: (on) => send({ type: "set_snowfall", on }),
        }),
        createSwitch({
          label: h(
            "span",
            { className: "row-start" },
            iconMask("weather", 18, 18),
            h("span", { text: tr("Automatic") })
          ),
          checked: automatic,
          ariaDescribedBy: "snow-automatic-note",
          focusId: "snow-automatic",
          onChange: (on) => send({ type: "set_automatic_weather", on }),
        }),
        h("p", { id: "snow-automatic-note", className: "note", text: tr(AUTOMATIC_NOTE) })
      )
    );
  }

  // Density 5-segment radio group
  items.push(
    h(
      "div",
      { className: "col", style: { gap: "8px" } },
      h("span", { className: "field-label", text: tr("Density"), "aria-hidden": "true" }),
      createSegments({
        label: tr("Density"),
        choices: state.densities || [],
        value: automatic ? null : state.density,
        allowReselect: state.snowfall === false || state.previewing,
        kind: "density",
        focusPrefix: "snow-density",
        onChange: (name) => send({ type: "set_density", name }),
      })
    )
  );

  // Snowflake Style & Crystal Size (optional v3 fields)
  if (state.flake_mode != null) {
    const mode = state.flake_mode;
    const flakeItems = [
      createChoiceRow({
        label: tr("Snowflake Style"),
        choices: FLAKE_MODES,
        value: mode,
        focusPrefix: "snow-flake-mode",
        title: tr(FLAKE_STYLE_HINT),
        onChange: (next) => {
          if (next !== mode) send({ type: "set_flake_mode", mode: next });
        },
      }),
    ];

    if (state.flake_size != null) {
      const natural = mode === "natural";
      const sizeHint = natural
        ? tr("Choose Subtle or Rich to adjust crystal size.")
        : tr("Changes the size of crystals only.");
      flakeItems.push(
        createChoiceRow({
          label: tr("Crystal Size"),
          choices: FLAKE_SIZES,
          value: state.flake_size,
          disabled: natural,
          focusPrefix: "snow-flake-size",
          title: sizeHint,
          onChange: (next) => {
            if (!natural && next !== state.flake_size) {
              send({ type: "set_flake_size", size: next });
            }
          },
        })
      );
    }

    flakeItems.push(
      createNote(
        mode === "natural" && state.flake_size != null
          ? tr("Natural uses only soft flakes. Choose Subtle or Rich to adjust crystal size.")
          : tr(FLAKE_STYLE_HINT)
      )
    );
    items.push(h("div", { className: "col top-rule", style: { gap: "8px" } }, ...flakeItems));
  }

  // Wind 4-segment radio group + Keep Steady / Let It Rest
  const windHeaderRight = [];
  const resting = automatic ? null : state.wind_resting;
  if (resting === true) {
    windHeaderRight.push(
      createButton(tr("Keep Steady"), {
        compact: true,
        focusId: "snow-wind-mode",
        title: tr("Keeps the breeze as it is now, all day."),
        onClick: () => {
          if (state.wind_held == null) {
            send({ type: "set_wind", name: state.wind });
          } else {
            send({ type: "hold_wind" });
          }
        },
      })
    );
  } else if (resting === false && !state.previewing) {
    windHeaderRight.push(
      createButton(tr("Let It Rest"), {
        compact: true,
        focusId: "snow-wind-mode",
        title: tr("Returns to a breeze that rises and settles through the day."),
        onClick: () => send({ type: "rest_wind" }),
      })
    );
  }

  const windHeldBySystem = Boolean(state.power_saving || reduceMotion);
  const windBadgeText =
    resting === true
      ? windHeldBySystem
        ? tr("Held")
        : tr("Varying")
      : resting === false
        ? tr("Steady")
        : null;

  const windBadge = windBadgeText
    ? h("span", {
        id: "wind-mode-badge",
        className: "status-pill",
        text: windBadgeText,
        title:
          resting === true && windHeldBySystem
            ? tr("Wind stays steady while Power Saver or reduced motion is active.")
            : null,
      })
    : null;

  const windNodes = [
    h(
      "div",
      { className: "row" },
      h(
        "div",
        { className: "row-start", style: { gap: "6px" } },
        h("span", { className: "field-label", text: tr("Wind"), "aria-hidden": "true" }),
        windBadge
      ),
      ...windHeaderRight
    ),
    createSegments({
      label: tr("Wind"),
      choices: state.winds || [],
      value: automatic ? null : state.wind,
      allowReselect: resting || state.wind_held || state.previewing,
      kind: "wind",
      focusPrefix: "snow-wind",
      ariaDescribedBy: windBadge ? "wind-mode-badge" : null,
      onChange: (name) => send({ type: "set_wind", name }),
    }),
  ];

  if (resting === true) {
    windNodes.push(createNote(tr(RESTING_WIND_NOTE)));
  } else if (resting === false && !state.previewing) {
    windNodes.push(createNote(tr(STEADY_WIND_NOTE)));
  }
  items.push(h("div", { className: "col top-rule", style: { gap: "8px" } }, ...windNodes));

  // Frame Rate
  const fpsNotes = [];
  if (state.fps === 60) {
    fpsNotes.push(tr("60 fps uses more battery."));
  }
  if (state.power_saving) {
    fpsNotes.push(
      tr("Snowfall is lighter to save power while your PC is on battery or in Power Saver.")
    );
  }

  items.push(
    h(
      "div",
      { className: "col top-rule", style: { gap: "6px" } },
      createChoiceRow({
        label: tr("Frame Rate"),
        choices: state.frame_rates || [15, 20, 30, 60],
        value: state.fps,
        focusPrefix: "snow-fps",
        title: tr("Sets how often snow updates each second."),
        getValue: (v) => v,
        getTitle: (v) => tr("{0} fps", v),
        onChange: (fps) => send({ type: "set_fps", fps }),
      }),
      fpsNotes.length > 0 ? createNote(fpsNotes.join(" ")) : null
    )
  );

  return createCard("gap-12", ...items);
}

function renderDisplaysCard({ state, send }) {
  const screens = Array.isArray(state.screens) ? state.screens : [];
  const displayNames = disambiguateScreenNames(screens);
  const rows = screens.map((screen, idx) => {
    const displayName = displayNames[idx] || screen.name || screen.key;
    const isBuiltIn =
      /^built[- ]in/i.test(screen.name || "") ||
      /internal|laptop|integrated/i.test(screen.name || "");
    const pausedReason =
      screen.on && screen.paused_reason
        ? normalizeWindowsStatus(screen.paused_reason)
        : null;
    const pausedNoteId = pausedReason ? `snow-screen-paused-${idx}` : null;
    const labelContent = h(
      "span",
      { className: "row-start", style: { gap: "12px" } },
      iconImg(isBuiltIn ? "retina" : "studio", 40, 30, { className: "screen-icon" }),
      h("span", { text: displayName })
    );
    return h(
      "div",
      { className: "screen-row" },
      createSwitch({
        label: labelContent,
        checked: Boolean(screen.on),
        ariaLabel: tr("Show snow on {0}", displayName),
        ariaDescribedBy: pausedNoteId,
        focusId: `snow-screen:${screen.key}`,
        onChange: (on) => send({ type: "set_screen", key: screen.key, on }),
      }),
      pausedReason
        ? h("p", {
            id: pausedNoteId,
            className: "note display-paused-note",
            text: pausedReason,
          })
        : null
    );
  });

  return createCard(
    "gap-4",
    createHeading(tr("Displays")),
    ...rows,
    createNote(tr("Each display keeps its snow while it’s off."))
  );
}

function windowSnowNote(percent) {
  if (percent === 0) {
    return tr("Snow disappears in front of your windows and stays full on the desktop.");
  }
  if (percent === 100) {
    return tr("Snow is as bright in front of your windows as on the desktop.");
  }
  return tr("Snow fades in front of your windows and stays full on the desktop.");
}

function renderReadingComfort({ state, uiState, send, getLatestState, requestRender }) {
  let percent = uiState.windowSnowDraft ?? state.window_snow;
  const value = h("span", { className: "tabular", text: tr("{0}%", percent) });
  const note = h("p", {
    className: "note",
    style: { marginTop: "4px" },
    text: windowSnowNote(percent),
  });

  // Answers to earlier steps still arrive after the last one and must not move the knob.
  const keepDraftUntilAnswersStop = () => {
    const answer = getLatestState()?.window_snow;
    clearTimeout(uiState.windowSnowTimer);
    uiState.windowSnowTimer = setTimeout(() => {
      if (getLatestState()?.window_snow !== answer) {
        keepDraftUntilAnswersStop();
        return;
      }
      uiState.windowSnowDraft = null;
      requestRender();
    }, 500);
  };

  const slider = h("input", {
    type: "range",
    className: "slider-input",
    style: { margin: "0" },
    min: 0,
    max: 100,
    step: 5,
    value: percent,
    "aria-label": tr("Reading Comfort"),
    "aria-valuetext": tr("{0} percent", percent),
    title: tr("Sets how much snow shows in front of windows on every display."),
    dataset: { focusId: "snow-window-snow" },
    onInput: (e) => {
      const next = Number.parseInt(e.target.value, 10);
      if (next === percent) return;
      percent = next;
      value.textContent = tr("{0}%", next);
      note.textContent = windowSnowNote(next);
      e.target.setAttribute("aria-valuetext", tr("{0} percent", next));
      uiState.windowSnowDraft = next;
      keepDraftUntilAnswersStop();
      send({ type: "set_window_snow", percent: next });
    },
  });

  return h(
    "div",
    { className: "col" },
    h(
      "div",
      { className: "row field-label", "aria-hidden": "true" },
      h("span", { text: tr("Reading Comfort") }),
      value
    ),
    slider,
    h(
      "div",
      { className: "row note", "aria-hidden": "true" },
      h("span", { text: tr("No Snow") }),
      h("span", { text: tr("Full Snow") })
    ),
    note
  );
}

function renderWindowsTaskbarCard({ state, uiState, send, getLatestState, requestRender }) {
  const reading = Number.isInteger(state.window_snow)
    ? renderReadingComfort({ state, uiState, send, getLatestState, requestRender })
    : null;

  const keepClean = createSwitch({
    label: h(
      "span",
      { className: "row-start" },
      iconMask("window", 18, 18),
      h("span", { text: tr("Keep Windows Clean") })
    ),
    checked: Boolean(state.keep_windows_clean),
    focusId: "snow-keep-windows-clean",
    title: tr("Snow stops settling on windows."),
    onChange: (on) => send({ type: "set_keep_windows_clean", on }),
  });

  const taskbarOn = state.dock_support !== "off";
  const taskbar = createSwitch({
    label: h(
      "span",
      { className: "row-start" },
      iconMask("dock", 18, 18),
      h("span", { text: tr("Taskbar Support") })
    ),
    checked: taskbarOn,
    focusId: "snow-taskbar-support",
    title: tr("Snow settles along the top edge of the Windows taskbar."),
    onChange: (on) => send({ type: "set_dock_support", on }),
  });

  return createCard(
    "gap-12",
    createHeading(tr("Windows & Taskbar")),
    reading,
    h(
      "div",
      { className: reading ? "col top-rule" : "col", style: { gap: "4px" } },
      keepClean,
      createNote(
        tr("Snow falls off your windows. New snow settles on the taskbar and the bottom of the screen instead."),
        "note-indented"
      )
    ),
    h(
      "div",
      { className: "col top-rule", style: { gap: "4px" } },
      taskbar,
      createNote(
        tr("Snow settles along the top edge of the Windows taskbar and adjusts automatically when the taskbar auto-hides or moves."),
        "note-indented"
      )
    )
  );
}
