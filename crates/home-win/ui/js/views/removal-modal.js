/**
 * 4-Step Prepare to Uninstall Mistle Wizard Modal matching RemovalFlow.swift + RemovalSheet.swift,
 * with auto-skip for Step 1 when Launch at Login is already off and Windows uninstall instructions.
 */

import { sendCloseWindow } from "../bridge.js";
import { disambiguateScreenNames } from "../constants.js";
import {
  announceStatus,
  checkSvg,
  clear,
  createButton,
  createCard,
  createHeading,
  createNote,
  h,
  isPointerPressed,
  onPointerRelease,
  openDialog,
  preserveDialogFocus,
} from "../dom.js";

const STEPS = [
  { id: "login", num: 1, title: "Turn Off Launch at Login", command: { type: "set_launch_at_login", on: false } },
  { id: "wallpaper", num: 2, title: "Restore Previous Wallpapers", command: { type: "set_wallpaper", on: false } },
  { id: "pause", num: 3, title: "Pause Effects", command: { type: "set_paused", paused: true } },
  { id: "quit", num: 4, title: "Quit Mistle", command: { type: "quit" } },
];

function commandsEqual(a, b) {
  if (!a || !b || a.type !== b.type) return false;
  if (a.type === "set_launch_at_login" || a.type === "set_wallpaper") return a.on === b.on;
  if (a.type === "set_paused") return a.paused === b.paused;
  return true;
}

export function openRemovalWizardModal({ getSnapshot, send, onRegisterUpdater }) {
  const initial = getSnapshot();
  const state0 = initial.state;
  let lastStateRef = state0 ?? null;

  const flow = {
    currentIdx: 0,
    results: {},
    pendingDisplays: [],
    quitConfirmed: false,
    didScrollComplete: false,
    timeoutId: null,
  };

  // Auto-skip Step 1 if Launch at Login is already off (or unavailable)
  if (state0) {
    updatePendingDisplays(flow, state0);
    if (!state0.launch_at_login_available || !state0.launch_at_login) {
      flow.results.login = {
        kind: "done",
        message: "Launch at Login is already off.",
      };
      flow.currentIdx = 1;
    }
  }

  let renderFn = () => {};
  let disposed = false;
  let deferredFocusId = null;
  let renderDeferred = false;

  const requestModalRender = (preferredFocusId = null) => {
    if (disposed) return;
    if (preferredFocusId) deferredFocusId = preferredFocusId;
    if (isPointerPressed()) {
      if (!renderDeferred) {
        renderDeferred = true;
        onPointerRelease(() => {
          renderDeferred = false;
          const nextFocus = deferredFocusId;
          deferredFocusId = null;
          if (!disposed) renderFn(nextFocus);
        });
      }
      return;
    }
    const nextFocus = deferredFocusId;
    deferredFocusId = null;
    renderFn(nextFocus);
  };

  const clearStepTimer = () => {
    if (flow.timeoutId !== null) {
      clearTimeout(flow.timeoutId);
      flow.timeoutId = null;
    }
  };

  const isBusy = () => {
    const step = STEPS[flow.currentIdx];
    const r = flow.results[step.id];
    return Boolean(r && (r.kind === "working" || r.kind === "confirming"));
  };

  const isPreQuitComplete = () =>
    ["login", "wallpaper", "pause"].every(
      (id) => flow.results[id] && flow.results[id].kind === "done"
    );

  const canContinue = () => {
    const step = STEPS[flow.currentIdx];
    return step.id !== "quit" && flow.results[step.id] != null && !isBusy();
  };

  const advance = () => {
    if (flow.currentIdx < STEPS.length - 1) {
      flow.currentIdx++;
    }
  };

  const startCurrentStep = () => {
    if (isBusy()) return;
    const step = STEPS[flow.currentIdx];
    flow.results[step.id] = { kind: "working" };
    clearStepTimer();
    flow.timeoutId = setTimeout(() => {
      flow.timeoutId = null;
      if (isBusy()) {
        failCurrentStep("Mistle didn’t confirm this step. Check the result and try again.");
        // Windows can need longer. The answer still counts when it comes.
        flow.results[step.id].late = true;
      }
    }, 8000);
    send(step.command);
    renderFn();
  };

  const awaitsAnswer = (result) => result && (result.kind === "working" || result.late);

  const failCurrentStep = (message) => {
    const step = STEPS[flow.currentIdx];
    clearStepTimer();
    flow.results[step.id] = { kind: "failed", message };
    announceStatus(`Step ${step.num} failed: ${message}`);
    requestModalRender();
  };

  const receiveSnapshot = (snapshot) => {
    const { state, connection, error } = snapshot;
    if (error) {
      const waiting = isBusy();
      if (waiting) failCurrentStep(error);
      return waiting;
    }

    // If we sent Quit and the agent disconnected, Quit succeeded!
    if (
      flow.results.quit &&
      (awaitsAnswer(flow.results.quit) || flow.quitConfirmed) &&
      connection &&
      connection.kind === "not_running"
    ) {
      const wasQuitConfirmed = flow.quitConfirmed;
      lastStateRef = state ?? null;
      clearStepTimer();
      flow.results.quit = { kind: "done", message: "Mistle has quit." };
      flow.quitConfirmed = true;
      if (!wasQuitConfirmed) {
        announceStatus(
          "Mistle has quit. You can now uninstall it from Windows Settings, Apps, Installed apps."
        );
      }
      requestModalRender("removal-close");
      return;
    }

    if (!state) {
      lastStateRef = null;
      requestModalRender();
      return;
    }

    let resetQuit = false;
    if (
      flow.quitConfirmed &&
      connection &&
      connection.kind === "connected" &&
      !commandsEqual(state.applied, STEPS[3].command)
    ) {
      flow.quitConfirmed = false;
      flow.didScrollComplete = false;
      delete flow.results.quit;
      resetQuit = true;
    }

    const isFreshState = state !== lastStateRef;
    lastStateRef = state;

    if (!isFreshState && !resetQuit) {
      return;
    }

    updatePendingDisplays(flow, state);

    const wasQuitConfirmed = flow.quitConfirmed;
    if (
      awaitsAnswer(flow.results.quit) &&
      commandsEqual(state.applied, STEPS[3].command)
    ) {
      clearStepTimer();
      flow.results.quit = { kind: "done", message: "Mistle is quitting." };
      flow.quitConfirmed = true;
      if (!wasQuitConfirmed) {
        announceStatus(
          "Mistle has quit. You can now uninstall it from Windows Settings, Apps, Installed apps."
        );
      }
    }

    let advanced = false;
    for (let i = 0; i < 3; i++) {
      const step = STEPS[i];
      const existing = flow.results[step.id];
      if (!existing) continue;
      const shouldCheck =
        (awaitsAnswer(existing) && commandsEqual(state.applied, step.command)) ||
        existing.kind === "confirming" ||
        existing.kind === "pending" ||
        existing.kind === "done";
      if (shouldCheck) {
        const prevKind = existing.kind;
        const nextResult = evaluateStep(step.id, state, flow.pendingDisplays);
        flow.results[step.id] = nextResult;
        if (flow.currentIdx === i && nextResult.kind === "done") {
          clearStepTimer();
          advance();
          advanced = true;
          if (prevKind !== "done") {
            announceStatus(`Step ${step.num} complete: ${nextResult.message}`);
          }
        } else if (flow.currentIdx === i && nextResult.kind !== "confirming") {
          clearStepTimer();
          if (nextResult.kind === "failed" && prevKind !== "failed") {
            announceStatus(`Step ${step.num} failed: ${nextResult.message}`);
          } else if (nextResult.kind === "pending" && prevKind !== "pending") {
            announceStatus(
              `Step ${step.num} still pending. If you chose a new picture, you can continue.`
            );
          }
        } else if (nextResult.kind === "done" && prevKind !== "done") {
          announceStatus(`Step ${step.num} complete: ${nextResult.message}`);
        } else if (nextResult.kind === "failed" && prevKind !== "failed") {
          announceStatus(`Step ${step.num} failed: ${nextResult.message}`);
        }
      }
    }

    requestModalRender(
      flow.quitConfirmed ? "removal-close" : advanced ? "removal-primary" : null
    );
  };

  const unregister = onRegisterUpdater(receiveSnapshot);

  openDialog({
    ariaLabel: "Prepare to Uninstall Mistle",
    initialFocus: (dialog) => dialog.querySelector('[data-focus-id="removal-close"]'),
    canClose: () => !isBusy(),
    onCleanup: () => {
      disposed = true;
      clearStepTimer();
      unregister();
    },
    renderContent(dialog, handle) {
      const scroll = h("div", {
        className: "modal-scroll",
        tabIndex: 0,
        dataset: { focusId: "removal-steps" },
      });
      const footer = h("div", { className: "modal-footer modal-actions spread" });
      dialog.appendChild(scroll);
      dialog.appendChild(footer);

      renderFn = (preferredFocusId = null) => {
        preserveDialogFocus(
          dialog,
          () => {
            const snapshot = getSnapshot();
            const { state } = snapshot;
            const currentStep = STEPS[flow.currentIdx];
            const busy = isBusy();
            const allDone = isPreQuitComplete();
            const stepResult = flow.results[currentStep.id];
            // The guide can go on to the next step while a button of this one is held down.
            const inStep = (act) => () => {
              if (STEPS[flow.currentIdx] === currentStep) act();
            };

            const prevScrollTop = scroll.scrollTop;
            clear(scroll);
            scroll.appendChild(createHeading("Prepare to Uninstall Mistle"));
            scroll.appendChild(
              createNote(
                "Mistle restores saved images only where its wallpaper is still showing. Pictures you chose later stay in place. Cropping and placement may change."
              )
            );

            // Steps 1–4 checklist card
            const stepNodes = STEPS.map((step, idx) => {
              const res = flow.results[step.id];
              const isCurrent = flow.currentIdx === idx && !flow.quitConfirmed;
              let statusEl;
              if (!res) {
                statusEl = createNote(isCurrent ? "Ready" : "Waiting");
              } else if (res.kind === "working") {
                statusEl = createNote(step.id === "quit" ? "Quitting Mistle…" : "Working…");
              } else if (res.kind === "confirming") {
                statusEl = createNote("Checking each display…");
              } else if (res.kind === "pending") {
                statusEl = createNote(
                  "Still pending. If you chose a new picture, you can continue. Otherwise, reconnect the display showing Mistle and retry."
                );
              } else if (res.kind === "done") {
                statusEl = createNote(res.message);
              } else {
                statusEl = h("p", { className: "removal-error", text: res.message });
              }

              let badge;
              if (res && res.kind === "done") {
                badge = h(
                  "span",
                  { className: "removal-step-badge is-done", "aria-hidden": "true" },
                  checkSvg(12)
                );
              } else if (res && res.kind === "failed") {
                badge = h("span", {
                  className: "removal-step-badge is-failed",
                  "aria-hidden": "true",
                  text: "!",
                });
              } else if (res && res.kind === "pending") {
                badge = h("span", {
                  className: isCurrent
                    ? "removal-step-badge is-pending is-active"
                    : "removal-step-badge is-pending",
                  "aria-hidden": "true",
                  text: "!",
                });
              } else if (isCurrent) {
                const badgeClass =
                  res && (res.kind === "working" || res.kind === "confirming")
                    ? "removal-step-badge is-active is-working"
                    : "removal-step-badge is-active";
                badge = h(
                  "span",
                  { className: badgeClass, "aria-hidden": "true" },
                  h("span", { className: "removal-step-dot" })
                );
              } else {
                badge = h("span", {
                  className: "removal-step-badge",
                  "aria-hidden": "true",
                  text: String(step.num),
                });
              }

              const extra = [];
              if (
                step.id === "wallpaper" &&
                res != null &&
                (!busy || currentStep.id !== "wallpaper")
              ) {
                for (const line of flow.pendingDisplays) {
                  extra.push(createNote(line));
                }
              }

              const stepClasses = ["removal-step"];
              if (isCurrent) stepClasses.push("is-current");
              if (res && res.kind === "done") stepClasses.push("is-done");
              if (res && res.kind === "failed") stepClasses.push("is-failed");

              return h(
                "div",
                { className: stepClasses.join(" ") },
                h(
                  "div",
                  { className: "removal-step-row" },
                  badge,
                  h(
                    "div",
                    { className: "col removal-step-body" },
                    h("div", {
                      className: "removal-step-title",
                      text: `${step.num}. ${step.title}`,
                    }),
                    statusEl,
                    ...extra
                  )
                )
              );
            });

            scroll.appendChild(createCard("gap-12", ...stepNodes));

            // Step 4 guidance & Windows uninstall instructions
            let completeEl = null;
            if (flow.quitConfirmed) {
              completeEl = h(
                "div",
                { className: "removal-complete" },
                h(
                  "span",
                  { className: "removal-complete-icon", "aria-hidden": "true" },
                  checkSvg(15)
                ),
                h(
                  "div",
                  { className: "col", style: { gap: "4px" } },
                  h("p", {
                    className: "removal-complete-text",
                    text: "Mistle has quit. You can now uninstall it from Windows Settings → Apps → Installed apps.",
                  }),
                  createNote("Or right-click Mistle in the Start menu and select Uninstall.")
                )
              );
              scroll.appendChild(completeEl);
            } else if (currentStep.id === "quit") {
              scroll.appendChild(
                allDone
                  ? h("p", {
                      style: { margin: 0, fontSize: "12.5px" },
                      text: "After quitting, right-click Mistle in the Start menu → Uninstall, or open Settings → Apps → Installed apps.",
                    })
                  : h("p", {
                      className: "removal-error",
                      text: "Some steps are unfinished. Review them before quitting and uninstalling Mistle.",
                    })
              );
            }

            if (!flow.quitConfirmed) {
              if (!state) {
                scroll.appendChild(createNote("Waiting for Mistle to reconnect…"));
              } else if (state.wallpaper_changing === true) {
                scroll.appendChild(createNote("Waiting for Windows to confirm the wallpaper change…"));
              }
            }

            scroll.scrollTop = prevScrollTop;
            if (completeEl && !flow.didScrollComplete) {
              flow.didScrollComplete = true;
              if (typeof completeEl.scrollIntoView === "function") {
                completeEl.scrollIntoView({ block: "nearest" });
              }
            }

            // Sticky footer actions pinned outside .modal-scroll
            clear(footer);
            if (flow.quitConfirmed) {
              footer.className = "modal-footer modal-actions";
              footer.appendChild(
                createButton("Close Mistle Home", {
                  primary: true,
                  disabled: false,
                  focusId: "removal-close",
                  title: "Closes the Mistle Home window.",
                  onClick: () => sendCloseWindow(),
                })
              );
            } else {
              footer.className = "modal-footer modal-actions spread";
              const rightActions = [];
              if (canContinue()) {
                rightActions.push(
                  createButton("Continue", {
                    focusId: "removal-continue",
                    title: "Leaves this step unfinished and moves to the next one.",
                    onClick: inStep(() => {
                      advance();
                      renderFn("removal-primary");
                    }),
                  })
                );
              }

              const primaryLabel = busy
                ? "Working…"
                : stepResult == null
                  ? currentStep.title
                  : "Retry";
              const actionDisabled =
                busy ||
                !state ||
                state.wallpaper_restore_keys == null ||
                state.wallpaper_changing === true;

              rightActions.push(
                createButton(primaryLabel, {
                  primary: true,
                  disabled: actionDisabled,
                  focusId: "removal-primary",
                  onClick: inStep(startCurrentStep),
                })
              );

              footer.appendChild(
                createButton("Close", {
                  primary: false,
                  disabled: busy,
                  focusId: "removal-close",
                  title: "Closes the guide. Completed changes stay in place.",
                  onClick: () => handle.close(),
                })
              );
              footer.appendChild(h("div", { className: "row-actions" }, ...rightActions));
            }
          },
          preferredFocusId
        );
      };

      renderFn();
    },
  });
}

function updatePendingDisplays(flow, state) {
  if (!Array.isArray(state.wallpaper_restore_keys)) return;
  const screens = Array.isArray(state.screens) ? state.screens : [];
  const displayNames = disambiguateScreenNames(screens);
  flow.pendingDisplays = state.wallpaper_restore_keys.map((key) => {
    const matchIdx = screens.findIndex((s) => s.key === key);
    if (matchIdx >= 0) {
      const name = displayNames[matchIdx] || screens[matchIdx].name || key;
      return `${name}: check the desktop where you used Mistle.`;
    }
    return `Disconnected display (${key}): reconnect it to retry.`;
  });
}

function evaluateStep(stepId, state, pendingDisplays) {
  switch (stepId) {
    case "login":
      if (!state.launch_at_login_available || !state.launch_at_login) {
        return { kind: "done", message: "Launch at Login is off." };
      }
      return {
        kind: "failed",
        message: "Check Mistle under Settings → Apps → Startup.",
      };
    case "wallpaper":
      if (state.wallpaper_changing === true) {
        return { kind: "confirming" };
      }
      if (!state.wallpaper && Array.isArray(state.wallpaper_restore_keys)) {
        return pendingDisplays.length === 0
          ? { kind: "done", message: "No saved images left to restore." }
          : { kind: "pending" };
      }
      return { kind: "failed", message: "Mistle couldn’t confirm the wallpaper change." };
    case "pause":
      if (
        state.paused &&
        (state.break_until_ms == null || state.paused_manually === true)
      ) {
        return { kind: "done", message: "Effects are paused." };
      }
      return { kind: "failed", message: "Mistle couldn’t confirm a lasting pause." };
    default:
      return { kind: "working" };
  }
}
