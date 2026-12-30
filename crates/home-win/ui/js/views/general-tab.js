/**
 * Tab 4 — General (Launch at Login, Crash Report, Tour, What Mistle Uses, About, Reset & Uninstall).
 */

import { spoken, tr } from "../words.js";
import {
  requestCopyCrashReport,
  requestOpenStartupSettings,
  requestShowCrashReport,
} from "../bridge.js";
import {
  announceStatus,
  createButton,
  createCard,
  createChoiceRow,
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
    title: tr("Window & taskbar layout"),
    detail: tr("Positions, sizes and app names. Never titles or contents."),
  },
  {
    icon: "pointer",
    title: tr("Pointer position"),
    detail: tr("Used to brush snow piles and grab desktop objects."),
  },
  {
    icon: "mouse",
    title: tr("Window movement"),
    detail: tr("Windows tells Mistle when you move a window, so its snow can follow."),
  },
  {
    icon: "window",
    title: tr("Foreground app"),
    detail: tr("Used to pause automatically for games and full-screen apps."),
  },
  {
    icon: "battery",
    title: tr("Power state"),
    detail: tr("Used to reduce snowfall on battery or in Windows Power Saver."),
  },
  {
    icon: "timer",
    title: tr("Local time"),
    detail: tr("Used for time-of-day winter scenes."),
  },
  {
    icon: "idle",
    title: tr("Idle time"),
    detail: cat == null
      ? tr("Used to time Hesper’s visits and keep the cat calm while you work.")
      : tr("Used to time Hesper’s visits and keep {0} calm while you work.", cat),
  },
  {
    icon: "microphone",
    title: tr("Microphone status"),
    detail: cat == null
      ? tr("Checked only while the purr is on, so the cat stays quiet during calls. Mistle never listens.")
      : tr("Checked only while the purr is on, so {0} stays quiet during calls. Mistle never listens.", cat),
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

  // 1. Language and Launch at Login
  const requiresApproval = state.launch_at_login_requires_approval === true;
  const loginItems = [
    createHeading(tr("General")),
    state.language ? createChoiceRow({
      label: tr("Language"),
      choices: ["en", "tr"],
      value: state.language,
      focusPrefix: "general-language",
      getTitle: (code) => code === "en" ? "English" : "Türkçe",
      onChange: (language) => send({ type: "set_language", language }),
    }) : null,
    createSwitch({
      label: tr("Launch at Login"),
      checked: Boolean(state.launch_at_login),
      disabled: !state.launch_at_login_available || requiresApproval,
      focusId: "general-launch-login",
      title: tr("Starts Mistle automatically when you sign in to Windows."),
      onChange: (on) => send({ type: "set_launch_at_login", on }),
    }),
  ];

  if (requiresApproval) {
    loginItems.push(
      createNote(
        tr("Windows Startup is disabled or awaiting approval. Turn on Mistle in Settings → Apps → Startup.")
      ),
      h(
        "div",
        { style: { paddingTop: "6px" } },
        createButton(tr("Open Startup Apps"), {
          link: true,
          className: "link-flush",
          focusId: "general-open-startup",
          icon: iconMask("link", 14, 14),
          onClick: async () => {
            const friendlyError = () =>
              tr("Couldn’t open Windows Startup Apps settings. Open Settings → Apps → Startup manually.");
            try {
              const res = await requestOpenStartupSettings();
              if (!res || !res.ok) {
                if (onError) onError(friendlyError());
              }
            } catch {
              if (onError) onError(friendlyError());
            }
          },
        })
      )
    );
  } else {
    loginItems.push(
      createNote(
        state.launch_at_login_available
          ? tr("Starts Mistle automatically when you sign in to Windows.")
          : tr("Launch at Login is unavailable or disabled by system policy.")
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
          createHeading(tr("Crash Report"))
        ),
        h("p", {
          style: { margin: 0, fontSize: "13px" },
          text: tr("Mistle quit unexpectedly on {0}.", dateStr),
        }),
        h(
          "div",
          { className: "row-actions" },
          createButton(tr("Show Report"), {
            compact: true,
            focusId: "crash-show",
            title: tr("Reveals the local report in File Explorer."),
            onClick: async () => {
              try {
                const res = await requestShowCrashReport(ms);
                if (res && res.ok) {
                  const hadFeedback = Boolean(uiState.crashFeedback);
                  uiState.crashFeedback = null;
                  if (hadFeedback) requestRender();
                } else {
                  uiState.crashFeedback = () => res?.error || tr("The report is no longer available.");
                  announceStatus(uiState.crashFeedback());
                  requestRender();
                }
              } catch (err) {
                uiState.crashFeedback = () => err?.message || tr("The report is no longer available.");
                announceStatus(uiState.crashFeedback());
                requestRender();
              }
            },
          }),
          createButton(tr("Copy Report"), {
            compact: true,
            focusId: "crash-copy",
            title: tr("Copies the plain text report to the clipboard."),
            onClick: async () => {
              try {
                const res = await requestCopyCrashReport(ms);
                uiState.crashFeedback = () => res?.ok
                  ? tr("Report copied.")
                  : res?.error || tr("Couldn’t copy the report.");
              } catch (err) {
                uiState.crashFeedback = () => err?.message || tr("Couldn’t copy the report.");
              }
              announceStatus(uiState.crashFeedback());
              requestRender();
            },
          }),
          createButton(tr("Dismiss"), {
            compact: true,
            focusId: "crash-dismiss",
            title: tr("Marks the report as reviewed and keeps the local file."),
            onClick: () => send({ type: "dismiss_crash_report", report_ms: ms }),
          })
        ),
        uiState.crashFeedback ? createNote(uiState.crashFeedback()) : null,
        createNote(tr("Dismissing hides this notice and keeps the local report file."))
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
        createHeading(tr("Tour")),
        createNote(tr("Interactive 4-step guide to Mistle."))
      ),
      createButton(showTour ? tr("Restart Tour") : tr("Take the Tour Again"), {
        compact: true,
        focusId: "general-tour-again",
        title: tr("Shows the introduction at the top of Settings."),
        onClick: onOpenTour,
      })
    )
  );

  // 4. Privacy / What Mistle Uses
  const privacyRows = privacyItems(state.cat_name).map((item) =>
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
        text: tr("No internet access, no telemetry, no screen recording, and no keyboard monitoring."),
      }),
      createNote(
        tr("Settings and optional crash reports stay in your app data folder on this PC. Nothing leaves it.")
      )
    )
  );

  nodes.push(
    createCard("gap-4", createHeading(tr("What Mistle Uses")), ...privacyRows, privacyFooter)
  );

  // 5. About
  const appVersion = hostInfo && hostInfo.app_version ? hostInfo.app_version : "0.0.0 (dev)";
  nodes.push(
    createCard(
      "gap-8",
      createHeading(tr("About")),
      h(
        "div",
        { className: "row" },
        h("span", { text: tr("Version") }),
        h("span", { className: "note selectable tabular", text: appVersion })
      )
    )
  );

  // 6. Maintenance (Reset Effects & Prepare to Uninstall)
  if (state.wallpaper_restore_keys != null) {
    nodes.push(
      createCard(
        "gap-12",
        createHeading(tr("Reset and Removal")),
        h(
          "div",
          { className: "row-wrap maintenance-row" },
          h(
            "div",
            { className: "col maintenance-row-copy" },
            h("div", { className: "subheading", text: tr("Reset Effects") }),
            createNote(tr("Restore the default look of your effects."))
          ),
          createButton(tr("Reset Effects…"), {
            compact: true,
            focusId: "general-reset-effects",
            title: tr("Review what will change before resetting."),
            onClick: () => {
              openConfirmDialog(() => ({
                title: tr("Reset Effects?"),
                bodyNodes: [
                  h(
                    "div",
                    { className: "confirm-section" },
                    h("h3", { className: "confirm-section-title", text: tr("Resets") }),
                    h(
                      "ul",
                      { className: "confirm-list" },
                      h("li", { text: tr("The Snowfall and Automatic switches") }),
                      h("li", {
                        text: tr("Snow density, wind, snowflake style, crystal size, and frame rate"),
                      }),
                      h("li", { text: tr("Reading comfort and window layer") }),
                      h("li", { text: tr("Wallpaper motion level and extra details") })
                    )
                  ),
                  h(
                    "div",
                    { className: "confirm-section" },
                    h("h3", { className: "confirm-section-title", text: tr("Keeps") }),
                    h(
                      "ul",
                      { className: "confirm-list" },
                      h("li", { text: tr("Your tree, snowballs, snowmen, and memories") }),
                      h("li", {
                        text: state.cat_name == null
                          ? tr("The desktop cat, tree gifts, and wallpaper time-of-day setting")
                          : tr("{0}, tree gifts, and wallpaper time-of-day setting", state.cat_name),
                      }),
                      h("li", { text: tr("Displays, wallpaper and scene, and the motion switch") }),
                      h("li", {
                        text: tr("Launch at Login, Taskbar Support, Keep Windows Clean, Hesper and snowplow automation, breaks, and pause"),
                      })
                    )
                  ),
                ],
                buttons: [
                  { label: tr("Cancel"), role: "cancel", primary: true },
                  {
                    label: tr("Reset Effects"),
                    destructive: true,
                    onClick: () => send({ type: "reset_effects" }),
                  },
                ],
              }));
            },
          })
        ),
        h(
          "div",
          { className: "row-wrap maintenance-row top-rule" },
          h(
            "div",
            { className: "col maintenance-row-copy" },
            h("div", { className: "subheading", text: tr("Prepare to Uninstall") }),
            createNote(tr("Step-by-step cleanup before you uninstall Mistle."))
          ),
          createButton(tr("Prepare to Uninstall…"), {
            compact: true,
            focusId: "general-prepare-uninstall",
            title: tr("Opens a step-by-step guide. You choose when to quit."),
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
    return new Intl.DateTimeFormat(spoken(), {
      year: "numeric",
      month: "short",
      day: "numeric",
    }).format(new Date(ms));
  } catch {
    return new Date(ms).toDateString();
  }
}
