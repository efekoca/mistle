/**
 * Tab 4 — General (Launch at Login, Crash Report, Tour, What Mistle Uses, About, Reset & Uninstall).
 */

import {
  requestCopyCrashReport,
  requestOpenStartupSettings,
  requestShowCrashReport,
} from "../bridge.js";
import {
  announceStatus,
  createButton,
  createCard,
  createHeading,
  createNote,
  createSwitch,
  eolinMark,
  h,
  iconMask,
  openConfirmDialog,
  warningTriangleSvg,
} from "../dom.js";
import { openRemovalWizardModal } from "./removal-modal.js";

const privacyItems = (cat) => [
  {
    icon: "layout",
    title: "Window & taskbar layout",
    detail:
      "Positions, sizes and app names. Never titles or contents.",
  },
  {
    icon: "pointer",
    title: "Pointer position",
    detail: "Used to brush snow piles and grab desktop objects.",
  },
  {
    icon: "mouse",
    title: "Window movement",
    detail: "Windows tells Mistle when you move a window, so its snow can follow.",
  },
  {
    icon: "window",
    title: "Foreground app",
    detail: "Used to pause automatically for games and full-screen apps.",
  },
  {
    icon: "battery",
    title: "Power state",
    detail: "Used to reduce snowfall on battery or in Windows Power Saver.",
  },
  {
    icon: "timer",
    title: "Local time",
    detail: "Used for time-of-day winter scenes.",
  },
  {
    icon: "idle",
    title: "Idle time",
    detail: `Used to time Hesper’s visits and keep ${cat} calm while you work.`,
  },
  {
    icon: "microphone",
    title: "Microphone status",
    detail: `Checked only while the purr is on, so ${cat} stays quiet during calls. Mistle never listens.`,
  },
];

export function renderGeneralTab({
  state,
  hostInfo,
  isDark,
  showTour,
  uiState,
  send,
  onOpenTour,
  onError = null,
  getSnapshot,
  onRegisterModalUpdater,
  requestRender,
}) {
  const nodes = [];

  // 1. Launch at Login
  const requiresApproval = state.launch_at_login_requires_approval === true;
  const loginItems = [
    createHeading("General"),
    createSwitch({
      label: "Launch at Login",
      checked: Boolean(state.launch_at_login),
      disabled: !state.launch_at_login_available || requiresApproval,
      focusId: "general-launch-login",
      title: "Starts Mistle automatically when you sign in to Windows.",
      onChange: (on) => send({ type: "set_launch_at_login", on }),
    }),
  ];

  if (requiresApproval) {
    loginItems.push(
      createNote(
        "Windows Startup is disabled or awaiting approval. Turn on Mistle in Settings → Apps → Startup."
      ),
      h(
        "div",
        { style: { paddingTop: "6px" } },
        createButton("Open Startup Apps", {
          link: true,
          className: "link-flush",
          focusId: "general-open-startup",
          icon: iconMask("link", 14, 14),
          onClick: async () => {
            const friendlyError =
              "Couldn’t open Windows Startup Apps settings. Open Settings → Apps → Startup manually.";
            try {
              const res = await requestOpenStartupSettings();
              if (!res || !res.ok) {
                if (onError) onError(friendlyError);
              }
            } catch {
              if (onError) onError(friendlyError);
            }
          },
        })
      )
    );
  } else {
    loginItems.push(
      createNote(
        state.launch_at_login_available
          ? "Starts Mistle automatically when you sign in to Windows."
          : "Launch at Login is unavailable or disabled by system policy."
      )
    );
  }
  nodes.push(createCard("gap-4", ...loginItems));

  // 2. Crash Report (when present)
  if (typeof state.crash_report_ms === "number") {
    const ms = state.crash_report_ms;
    if (uiState.crashReportMs !== ms) {
      uiState.crashReportMs = ms;
      uiState.crashFeedback = null;
    }
    const dateStr = formatShortDate(ms);
    nodes.push(
      createCard(
        "gap-8",
        h(
          "div",
          { className: "row-start crash-report-header" },
          h("span", { className: "crash-report-icon" }, warningTriangleSvg(16)),
          createHeading("Crash Report")
        ),
        h("p", {
          style: { margin: 0, fontSize: "13px" },
          text: `Mistle quit unexpectedly on ${dateStr}.`,
        }),
        h(
          "div",
          { className: "row-actions" },
          createButton("Show Report", {
            compact: true,
            focusId: "crash-show",
            title: "Reveals the local report in File Explorer.",
            onClick: async () => {
              try {
                const res = await requestShowCrashReport(ms);
                if (res && res.ok) {
                  const hadFeedback = Boolean(uiState.crashFeedback);
                  uiState.crashFeedback = "";
                  if (hadFeedback) requestRender();
                } else {
                  uiState.crashFeedback =
                    (res && res.error) || "The report is no longer available.";
                  announceStatus(uiState.crashFeedback);
                  requestRender();
                }
              } catch (err) {
                uiState.crashFeedback =
                  (err && err.message) || "The report is no longer available.";
                announceStatus(uiState.crashFeedback);
                requestRender();
              }
            },
          }),
          createButton("Copy Report", {
            compact: true,
            focusId: "crash-copy",
            title: "Copies the plain text report to the clipboard.",
            onClick: async () => {
              try {
                const res = await requestCopyCrashReport(ms);
                uiState.crashFeedback =
                  res && res.ok
                    ? "Report copied."
                    : (res && res.error) || "Couldn’t copy the report.";
              } catch (err) {
                uiState.crashFeedback =
                  (err && err.message) || "Couldn’t copy the report.";
              }
              announceStatus(uiState.crashFeedback);
              requestRender();
            },
          }),
          createButton("Dismiss", {
            compact: true,
            focusId: "crash-dismiss",
            title: "Marks the report as reviewed and keeps the local file.",
            onClick: () => send({ type: "dismiss_crash_report", report_ms: ms }),
          })
        ),
        uiState.crashFeedback ? createNote(uiState.crashFeedback) : null,
        createNote("Dismissing hides this notice and keeps the local report file.")
      )
    );
  }

  // 3. Tour promo card
  nodes.push(
    h(
      "section",
      { className: "tour-promo-card header-wash" },
      eolinMark(56, isDark, "tour-promo-eolin"),
      h(
        "div",
        { className: "col tour-promo-copy" },
        createHeading("Tour"),
        createNote("Interactive 4-step guide to Mistle.")
      ),
      createButton(showTour ? "Restart Tour" : "Take the Tour Again", {
        compact: true,
        focusId: "general-tour-again",
        title: "Shows the introduction at the top of Settings.",
        onClick: onOpenTour,
      })
    )
  );

  // 4. Privacy / What Mistle Uses
  const privacyRows = privacyItems(state.cat_name ?? "the cat").map((item) =>
    h(
      "div",
      { className: "privacy-item" },
      iconMask(item.icon, 18, 18, "privacy-icon"),
      h(
        "div",
        { className: "col", style: { gap: "2px" } },
        h("div", { style: { fontWeight: "500" }, text: item.title }),
        createNote(item.detail)
      )
    )
  );

  const privacyFooter = h(
    "div",
    { className: "privacy-footer header-wash-well" },
    iconMask("privacy", 18, 18, "privacy-footer-icon"),
    h(
      "div",
      { className: "col", style: { gap: "2px" } },
      h("p", {
        className: "privacy-footer-title",
        text: "No internet access, no telemetry, no screen recording, and no keyboard monitoring.",
      }),
      createNote(
        "Settings and optional crash reports stay in your app data folder on this PC. Nothing leaves it."
      )
    )
  );

  nodes.push(
    createCard("gap-4", createHeading("What Mistle Uses"), ...privacyRows, privacyFooter)
  );

  // 5. About
  const appVersion = hostInfo && hostInfo.app_version ? hostInfo.app_version : "0.0.0 (dev)";
  nodes.push(
    createCard(
      "gap-8",
      createHeading("About"),
      h(
        "div",
        { className: "row" },
        h("span", { text: "Version" }),
        h("span", { className: "note selectable tabular", text: appVersion })
      )
    )
  );

  // 6. Maintenance (Reset Effects & Prepare to Uninstall)
  if (state.wallpaper_restore_keys != null) {
    nodes.push(
      createCard(
        "gap-12",
        createHeading("Reset and Removal"),
        h(
          "div",
          { className: "row-wrap maintenance-row" },
          h(
            "div",
            { className: "col maintenance-row-copy" },
            h("div", { className: "subheading", text: "Reset Effects" }),
            createNote("Restore the default look of your effects.")
          ),
          createButton("Reset Effects…", {
            compact: true,
            focusId: "general-reset-effects",
            title: "Review what will change before resetting.",
            onClick: () => {
              openConfirmDialog({
                title: "Reset Effects?",
                bodyNodes: [
                  h(
                    "div",
                    { className: "confirm-section" },
                    h("h3", { className: "confirm-section-title", text: "Resets" }),
                    h(
                      "ul",
                      { className: "confirm-list" },
                      h("li", { text: "The Snowfall and Automatic switches" }),
                      h("li", {
                        text: "Snow density, wind, snowflake style, crystal size, and frame rate",
                      }),
                      h("li", { text: "Reading comfort and window layer" }),
                      h("li", { text: "Wallpaper motion level and extra details" })
                    )
                  ),
                  h(
                    "div",
                    { className: "confirm-section" },
                    h("h3", { className: "confirm-section-title", text: "Keeps" }),
                    h(
                      "ul",
                      { className: "confirm-list" },
                      h("li", { text: "Your tree, snowballs, snowmen, and memories" }),
                      h("li", {
                        text: `${state.cat_name ?? "The desktop cat"}, tree gifts, and wallpaper time-of-day setting`,
                      }),
                      h("li", { text: "Displays, wallpaper and scene, and the motion switch" }),
                      h("li", {
                        text: "Launch at Login, Taskbar Support, Keep Windows Clean, Hesper and snowplow automation, breaks, and pause",
                      })
                    )
                  ),
                ],
                buttons: [
                  { label: "Cancel", role: "cancel", primary: true },
                  {
                    label: "Reset Effects",
                    destructive: true,
                    onClick: () => send({ type: "reset_effects" }),
                  },
                ],
              });
            },
          })
        ),
        h(
          "div",
          { className: "row-wrap maintenance-row top-rule" },
          h(
            "div",
            { className: "col maintenance-row-copy" },
            h("div", { className: "subheading", text: "Prepare to Uninstall" }),
            createNote("Step-by-step cleanup before you uninstall Mistle.")
          ),
          createButton("Prepare to Uninstall…", {
            compact: true,
            focusId: "general-prepare-uninstall",
            title: "Opens a step-by-step guide. You choose when to quit.",
            onClick: () => {
              openRemovalWizardModal({
                getSnapshot,
                send,
                onRegisterUpdater: onRegisterModalUpdater,
              });
            },
          })
        )
      )
    );
  }

  return nodes;
}

function formatShortDate(ms) {
  try {
    return new Intl.DateTimeFormat(undefined, {
      year: "numeric",
      month: "short",
      day: "numeric",
    }).format(new Date(ms));
  } catch {
    return new Date(ms).toDateString();
  }
}
