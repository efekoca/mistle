/**
 * General tab: new versions. Only Linux has this card; elsewhere the store or the system updates.
 */

import { createButton, createCard, createHeading, createNote, createSwitch, h } from "../dom.js";

export function updatesCards(updates, send) {
  if (!updates) return [];
  const version = updates.available_version;
  const when = { dateStyle: "medium", timeStyle: "short" };
  const checked = updates.last_check_ms
    ? `Last checked ${new Date(updates.last_check_ms).toLocaleString("en", when)}`
    : "No checks yet.";
  const label = version ? "Install Update…" : "Check Now";
  const busy = version ? "Installing…" : "Checking…";
  return [
    createCard(
      "gap-8",
      createHeading("Updates"),
      createSwitch({
        label: "Check for Updates Automatically",
        checked: updates.automatic,
        focusId: "general-updates-automatic",
        title: "Asks getmistle.app once a day whether there is a new version.",
        onChange: (on) => send({ type: "set_automatic_checks", on }),
      }),
      version
        ? h("div", { style: { fontWeight: "500" }, text: `Mistle ${version} is available.` })
        : null,
      h(
        "div",
        { className: "row" },
        createNote(checked),
        createButton(updates.can_check ? label : busy, {
          compact: true,
          disabled: !updates.can_check,
          focusId: "general-updates-check",
          onClick: () => send({ type: "check_for_updates" }),
        })
      )
    ),
  ];
}
