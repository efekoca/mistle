/**
 * Shared constants, scene metadata, tree definitions, and state selectors matching Mac HomeCore.
 */

import { spoken, tr, word } from "./words.js";
export const ART_ORIGIN = "https://art.mistle.local";
export const WALLPAPERS_ORIGIN = "https://wallpapers.mistle.local";

export const SETTINGS_TABS = [
  { id: "snow", title: word("Snow"), icon: "fall" },
  { id: "objects", title: word("Objects"), icon: "objects" },
  { id: "wallpaper", title: word("Wallpaper"), icon: "picture" },
  { id: "general", title: word("General"), icon: "settings" },
];

export const FLAKE_MODES = [
  { id: "natural", title: word("Natural") },
  { id: "subtle", title: word("Subtle") },
  { id: "rich", title: word("Rich") },
];

export const FLAKE_SIZES = [
  { id: "small", title: word("Small") },
  { id: "medium", title: word("Medium") },
];

export const OBJECT_LAYERS = [
  { id: "behind", title: word("Behind") },
  { id: "moving", title: word("While Moving") },
  { id: "front", title: word("In Front") },
];

export const SNOWMAN_STYLES = [
  { id: "plain", title: word("Plain") },
  { id: "top_hat", title: word("Top Hat") },
  { id: "beanie", title: word("Beanie") },
];

export const MOTION_LEVELS = [
  { id: "gentle", title: word("Gentle") },
  { id: "natural", title: word("Natural") },
  { id: "vivid", title: word("Vivid") },
];

export const WALLPAPER_TIMES = [
  { id: "auto", title: word("Auto") },
  { id: "day", title: word("Day") },
  { id: "night", title: word("Night") },
];

export const CAT_COATS = [
  { id: "ginger", title: word("Ginger"), swatch: "#E89149" },
  { id: "grey", title: word("Gray"), swatch: "#919BAA" },
  { id: "black", title: word("Black"), swatch: "#252835" },
  { id: "white", title: word("White"), swatch: "#FFFCF4" },
];

export const TREE_LIGHTS = [
  { id: "off", title: word("Off") },
  { id: "warm", title: word("Warm") },
  { id: "color", title: word("Color") },
];

/** What the string of lights does, like the button on a real one. */
export const TREE_LIGHT_MODES = [
  { id: "steady", title: word("Steady") },
  { id: "twinkle", title: word("Twinkle") },
  { id: "fade", title: word("Fade") },
  { id: "chase", title: word("Chase") },
  { id: "mix", title: word("Mix") },
];

export const TREE_ARRANGEMENTS = [
  { id: "mine", title: word("Mine") },
  { id: "hearth", title: word("Hearth") },
  { id: "frost", title: word("Frost") },
  { id: "candlelight", title: word("Candlelight") },
];

export const TREE_PRESET_SLOTS = {
  hearth: [1, 0, 0, 7, 1, 3, 9, 0, 0, 0, 7, 1, 11],
  frost: [0, 4, 2, 0, 8, 0, 12, 2, 6, 4, 0, 0, 10],
  candlelight: [0, 0, 0, 4, 0, 7, 0, 11, 0, 3, 0, 12, 0],
};

export const TREE_ORNAMENT_NAMES = [
  word("Empty"),
  word("Cranberry bauble"),
  word("Blue bauble"),
  word("Honey bauble"),
  word("Pearl bauble"),
  word("Cranberry pinecone"),
  word("Blue pinecone"),
  word("Gold bell"),
  word("Ivory bell"),
  word("Red bow"),
  word("Blue bow"),
  word("Gold star"),
  word("Ivory snowflake"),
];

/** 13 ornament anchor points in the 130 × 200 tree coordinate system. */
export const TREE_SLOTS = [
  [53, 52], [75, 53], [42, 79], [66, 86], [87, 79],
  [34, 107.5], [62, 117], [94, 110], [26, 136], [67, 148],
  [96, 141], [37, 168], [93, 168],
];

/** 17 string-light bulbs [x, y, colorIndex] in the 130 × 200 tree coordinate system. */
export const TREE_BULBS = [
  [49, 20, 0], [61, 34.5, 1], [62.5, 54.5, 4], [48.5, 64, 3],
  [44, 75.5, 1], [63.5, 87.5, 0], [78, 93, 2], [77, 105, 1],
  [63.5, 112.5, 3], [38, 116, 2], [27.5, 122, 0], [29, 134, 1],
  [39.5, 141, 3], [52, 147.5, 4], [64, 151.5, 0], [77, 154, 2], [97, 154, 1],
];

/** Red, green and blue of the light each palette index gives off. */
export const TREE_BULB_COLORS = [
  [255, 195, 104], [244, 61, 99], [84, 121, 250], [244, 187, 96], [121, 244, 206],
];

export const SMALL_ORNAMENT_SLOTS = new Set([0, 1, 4, 5, 7, 11]);

export const MAX_TREE_GIFTS = 6;
export const MIN_TREE_GIFT_X = -12;
export const MAX_TREE_GIFT_X = 142;

export const TREE_GIFT_STYLES = [
  { id: 1, name: word("Ruby & Gold"), shortName: word("Ruby"), width: 34, height: 34, tile: [1, 8, 34, 34] },
  { id: 2, name: word("Sapphire & Mint"), shortName: word("Sapphire"), width: 28, height: 40, tile: [37, 2, 28, 40] },
  { id: 3, name: word("Mint & Ruby"), shortName: word("Mint"), width: 40, height: 30, tile: [67, 12, 40, 30] },
];

export const DEFAULT_TREE_GIFTS = {
  enabled: true,
  items: [
    { style: 2, x: 16 },
    { style: 3, x: 34 },
    { style: 1, x: 112 },
  ],
};

export function normalizeTreeGifts(raw) {
  if (!raw || typeof raw !== "object") {
    return {
      enabled: DEFAULT_TREE_GIFTS.enabled,
      items: DEFAULT_TREE_GIFTS.items.map((item) => ({ style: item.style, x: item.x })),
    };
  }
  const enabled = Boolean(raw.enabled);
  const rawItems = Array.isArray(raw.items) ? raw.items : [];
  const items = [];
  for (const item of rawItems) {
    if (items.length >= MAX_TREE_GIFTS) break;
    if (!item || typeof item !== "object") continue;
    const style = item.style;
    if (!Number.isInteger(style) || style < 1 || style > 3) continue;
    if (typeof item.x !== "number" || !Number.isFinite(item.x)) continue;
    const clamped = Math.min(MAX_TREE_GIFT_X, Math.max(MIN_TREE_GIFT_X, item.x));
    const rounded = Math.round(clamped * 10) / 10;
    const x = rounded === 0 ? 0 : rounded;
    items.push({ style, x });
  }
  return { enabled, items };
}

export const WINTER_SCENES = [
  {
    id: "alpine-village",
    title: word("Alpine Village"),
    motionCode: 1,
    motionDescription:
      word("Clouds, valley mist and chimney smoke drift at any hour. At sunset and at night, windows and streetlamps flicker."),
    detailsDescription: word("Powder snow blows off the ridge at sunset and at night."),
  },
  {
    id: "pine-valley",
    title: word("Pine Valley"),
    motionCode: 2,
    motionDescription:
      word("Clouds and chimney smoke drift above the glinting lake at any hour. At sunset and at night, the dock lantern shimmers on the water."),
    detailsDescription: word("Thin mist drifts across the lake at sunset and at night."),
  },
  {
    id: "aurora-fjord",
    title: word("Aurora Fjord"),
    motionCode: 0,
    motionDescription:
      word("Clouds drift and the water glints at any hour. At sunset and at night, the aurora moves and the lighthouse flashes."),
    detailsDescription:
      word("The lighthouse casts a golden reflection on the water at sunset and at night."),
  },
  {
    id: "lantern-bridge",
    title: word("Lantern Bridge"),
    motionCode: 3,
    motionDescription:
      word("Clouds and mist drift past the peaks at any hour. At sunset and at night, lanterns flicker and their reflections ripple on the water."),
    detailsDescription: word("Snowflakes glint in the lamplight at sunset and at night."),
  },
];

export const SCENE_BY_ID = Object.fromEntries(WINTER_SCENES.map((s) => [s.id, s]));

export const POSTCARD_ASPECTS = [
  { id: "landscape", label: word("16:9"), spoken: word("Landscape, 16 by 9"), width: 2560, height: 1440 },
  { id: "portrait", label: word("9:16"), spoken: word("Portrait, 9 by 16"), width: 1440, height: 2560 },
];

export const POSTCARD_CLIP_DURATIONS = [4, 6, 10, 15].map((id) => ({ id }));
export const POSTCARD_CLIP_FPS = [24, 30, 60].map((id) => ({ id }));

export function titleOf(list, id) {
  const item = list.find((entry) => entry.id === id);
  return item ? tr(item.title) : String(id ?? "");
}

export function isNightClock(date = new Date()) {
  const mins = date.getHours() * 60 + date.getMinutes();
  return mins < 6 * 60 + 30 || mins >= 17 * 60 + 30;
}

export function normalizeWindowsStatus(status) {
  if (status === null || status === undefined) return "";
  return String(status).replace(/Paused for Mission Control/g, word("Paused for Task View"));
}

export function stripStatusSaveSuffix(status) {
  const normalized = normalizeWindowsStatus(status);
  const idx = normalized.indexOf(". ");
  return idx >= 0 ? normalized.slice(0, idx) : normalized;
}

export function disambiguateScreenNames(screens) {
  if (!Array.isArray(screens)) return [];
  const counts = new Map();
  return screens.map((screen) => {
    const raw = screen && (screen.name || screen.key);
    const base = raw ? String(raw) : tr("Display");
    const seen = counts.get(base) || 0;
    counts.set(base, seen + 1);
    return seen > 0 ? tr("{0} ({1})", base, seen + 1) : base;
  });
}

export function unavailableDisplayReason(state) {
  const base = stripStatusSaveSuffix(state.status);
  if (
    (state.screens.length > 0 && state.screens.every((s) => !s.on)) ||
    base === "Off on every screen"
  ) {
    return tr("Turn on a display in Snow.");
  }
  switch (base) {
    case "Paused for game":
      return tr("Paused while a game is active.");
    case "Paused for thermal limit":
      return tr("Paused while this PC cools down.");
    case "Paused for full screen":
      return tr("Paused while an app is in full screen.");
    case "Paused for Task View":
    case "Paused for Mission Control":
      return tr("Paused during Task View.");
    case "Starting":
      return tr("Waiting for displays to start.");
    case "Paused":
      return tr("Effects are paused on every display.");
    default:
      return tr("Waiting for snow on an active display.");
  }
}

export function computeBreakControls(state) {
  const limit = state.break_max_minutes;
  if (typeof limit !== "number" || limit <= 0) return null;
  const deadline = typeof state.break_until_ms === "number" ? new Date(state.break_until_ms) : null;
  const pausedManually = state.paused_manually === true;
  const presets = [10, 30, 60].filter((m) => m <= limit);
  let endTime = null;
  if (deadline && !Number.isNaN(deadline.getTime())) {
    endTime = deadline.toLocaleTimeString(spoken(), {
      hour: "2-digit", minute: "2-digit", hourCycle: "h23",
    });
  }
  return {
    limit,
    deadline,
    endTime,
    pausedManually,
    presets,
    parseMinutes(raw) {
      if (deadline) return null;
      const trimmed = String(raw || "").trim();
      if (!/^\d+$/.test(trimmed)) return null;
      const n = Number.parseInt(trimmed, 10);
      if (!Number.isSafeInteger(n) || n < 1 || n > limit) return null;
      return n;
    },
  };
}

export function hasScreenSnowballCounts(state) {
  return Array.isArray(state.screens) && state.screens.some((s) => s.snowballs != null);
}

export function computeSnowballControls(state, selectedKey) {
  const scoped = hasScreenSnowballCounts(state);
  if (!scoped && state.snowballs == null) return null;

  const allScreens = Array.isArray(state.screens) ? state.screens : [];
  let screens = [];
  if (scoped) {
    const displayNames = disambiguateScreenNames(allScreens);
    screens = allScreens
      .map((display, idx) => ({
        ...display,
        displayName: displayNames[idx],
      }))
      .filter((s) => s.on);
  }

  const screen = screens.find((s) => s.key === selectedKey) || screens[0] || null;
  const counts = scoped ? (screen ? screen.snowballs : null) : state.snowballs;

  let reason = null;
  if (state.paused) {
    reason = tr("Resume effects first.");
  } else if (state.screens.length > 0 && !state.screens.some((s) => s.on)) {
    reason = tr("Turn on a display in Snow first.");
  } else if (screen && screen.paused_reason) {
    reason = normalizeWindowsStatus(screen.paused_reason);
  } else if (counts == null) {
    reason = tr("Waiting for snowball counts.");
  }

  const loose = counts ? counts.loose : 0;
  const snowmen = counts ? counts.snowmen : 0;
  const full = scoped && loose + 2 * snowmen >= 24;
  const canMake = reason === null && !full;
  const canStack = reason === null && (loose >= 2 || (loose >= 1 && snowmen > 0));
  const canSeparate = reason === null && snowmen > 0;

  let hint = reason;
  if (!hint && counts) {
    if (counts.snowmen > 0) {
      hint = tr("Lift the top ball off a snowman to take it apart.");
    } else if (counts.loose <= 0) {
      hint = tr("Select Make a Snowball to drop one on your desktop.");
    } else if (counts.loose === 1) {
      hint = tr("Roll it through snow to grow it, then make a second snowball.");
    } else {
      hint = tr("Drop one snowball onto another, or select Stack Snowballs.");
    }
  }

  const target = screen?.displayName;
  const make = target
    ? tr("Drops a snowball on {0}.", target)
    : tr("Drops a snowball on the display under the pointer.");
  const stack = canStack
    ? target
      ? tr("Stacks snowballs on {0}.", target)
      : tr("Stacks snowballs on the display under the pointer.")
    : target
      ? tr("Make two snowballs on {0} first.", target)
      : tr("Make two snowballs on the display under the pointer first.");
  const separate = canSeparate
    ? target
      ? tr("Lifts the top ball on {0}.", target)
      : tr("Lifts the top ball on the display under the pointer.")
    : target
      ? tr("Build a snowman on {0} first.", target)
      : tr("Build a snowman on the display under the pointer first.");
  return {
    screens,
    screen,
    hint,
    canMake,
    canStack,
    canSeparate,
    makeHint: reason ?? (full ? tr("This display is full.") : make),
    stackHint: reason ?? stack,
    separateHint: reason ?? separate,
  };
}

export function computeSnowballRemoval(state, selectedScreen) {
  const isEmpty = (c) => !c || (c.loose === 0 && c.snowmen === 0);
  if (hasScreenSnowballCounts(state)) {
    const here = selectedScreen?.snowballs || { loose: 0, snowmen: 0 };
    const offerHere = !isEmpty(here);
    const otherConnected = state.screens.some(
      (s) => s.key !== selectedScreen?.key && !isEmpty(s.snowballs)
    );
    const otherTotal =
      state.snowballs != null &&
      (state.snowballs.loose > here.loose || state.snowballs.snowmen > here.snowmen);
    const offerAll = otherConnected || otherTotal;
    const empty = !offerHere && !offerAll;
    return buildRemovalMeta(selectedScreen, offerHere, offerAll, empty);
  }
  if (state.snowballs == null && state.wind_resting == null) return null;
  const empty = isEmpty(state.snowballs);
  const multiple = state.snowballs
    ? state.snowballs.loose > 1 ||
      state.snowballs.snowmen > 1 ||
      (state.snowballs.loose > 0 && state.snowballs.snowmen > 0)
    : true;
  const offerAll = state.screens.length > 1 && multiple;
  return buildRemovalMeta(selectedScreen, true, offerAll, empty);
}

function buildRemovalMeta(screen, offerHere, offerAll, empty) {
  let buttonTitle = tr("Remove Snowballs…");
  if (screen?.snowballs && offerHere) {
    const c = screen.snowballs;
    const balls = c.loose === 1 ? tr("1 Snowball") : tr("{0} Snowballs", c.loose);
    const stacks = c.snowmen === 1 ? tr("1 Snowman") : tr("{0} Snowmen", c.snowmen);
    if (c.loose === 0) buttonTitle = tr("Remove {0}…", stacks);
    else if (c.snowmen === 0) buttonTitle = tr("Remove {0}…", balls);
    else buttonTitle = tr("Remove {0} and {1}…", balls, stacks);
  }
  return { screen, offerHere, offerAll, empty, buttonTitle };
}

export function removalMessage({ screen, offerHere, offerAll }) {
  const parts = [];
  if (offerHere) {
    parts.push(
      screen
        ? tr("“This Display” is {0}.", screen.displayName || screen.name)
        : tr("“This Display” means the display under your pointer when Mistle receives the request.")
    );
  }
  if (offerAll) {
    parts.push(tr("“All Displays” includes disconnected displays."));
  }
  parts.push(tr("Your trees stay in place."));
  return parts.join(" ");
}

export function describeSnowballs(counts) {
  const balls = counts.loose === 1 ? tr("1 snowball") : tr("{0} snowballs", counts.loose);
  const stacks = counts.snowmen === 1 ? tr("1 snowman") : tr("{0} snowmen", counts.snowmen);
  if (counts.snowmen === 0) return balls;
  if (counts.loose === 0) return stacks;
  return tr("{0} and {1}", balls, stacks);
}

export function computeSnowballUndo(state) {
  const total = state.undo_snowballs;
  if (!total || total.loose + total.snowmen <= 0) return null;
  let readyLoose = 0;
  let readySnowmen = 0;
  for (const s of state.screens) {
    if (s.on && s.undo_snowballs) {
      readyLoose += s.undo_snowballs.loose;
      readySnowmen += s.undo_snowballs.snowmen;
    }
  }
  const canRestore = readyLoose + readySnowmen > 0;
  const ready = { loose: readyLoose, snowmen: readySnowmen };
  let message;
  if (!canRestore) {
    message = tr("Reconnect or turn on a display to restore {0}.", describeSnowballs(total));
  } else if (ready.loose === total.loose && ready.snowmen === total.snowmen) {
    message = tr("Restore {0}.", describeSnowballs(ready));
  } else {
    message = tr("Restore {0} now. Reconnect or turn on other displays for the rest.", describeSnowballs(ready));
  }
  return { canRestore, message };
}

export function computeCatControls(state) {
  if (state.cat_enabled == null || state.cat_coat == null) return null;
  const enabled = Boolean(state.cat_enabled);
  return {
    enabled,
    coat: state.cat_coat,
    size: state.cat_size,
    cozyBox: state.cozy_box,
    purr: state.cat_purr,
    name: state.cat_name,
    placeholder: state.cat_default_name,
    limit: state.cat_name_limit,
    note: state.cat_name == null
      ? tr("The cat walks along the bottom of the screen and the taskbar, and plays with snowballs. Click to pet, or drag to carry your cat onto a window.")
      : tr("{0} walks along the bottom of the screen and the taskbar, and plays with snowballs. Click to pet, or drag to carry your cat onto a window.", state.cat_name),
  };
}

export function computeVisitorControls(state) {
  if (state.hesper_running == null || state.hesper_available == null) return null;
  const running = Boolean(state.hesper_running);
  const available = Boolean(state.hesper_available);
  const automatic = state.hesper_auto ?? null;
  const canEnd = running && automatic !== null;
  let status = null;
  if (state.paused) {
    status = tr("Resume effects to invite Hesper.");
  } else if (state.snowplow_running === true) {
    status = tr("Wait for the snowplow to finish.");
  } else if (!available) {
    status = unavailableDisplayReason(state);
  } else if (running) {
    status = tr("Hesper is visiting…");
  }
  return {
    status,
    automatic,
    canEnd,
    hint: status === null ? tr("Hesper walks through the snow on one display and raises a lantern.") : "",
    footnote: tr("Hesper may stop by while you’re idle and slips away as soon as you’re back."),
  };
}

export function computeSnowplowControls(state) {
  if (state.snowplow_auto == null || state.snowplow_running == null) return null;
  const automatic = Boolean(state.snowplow_auto);
  const running = Boolean(state.snowplow_running);
  let status = null;
  if (state.paused) {
    status = tr("Resume effects to run the snowplow.");
  } else if (state.hesper_running === true && state.hesper_available != null) {
    status = tr("Wait for Hesper to finish visiting.");
  } else if (state.snowplow_available === false) {
    status = unavailableDisplayReason(state);
  } else if (running) {
    status = tr("Running…");
  }
  return {
    automatic,
    status,
    runHint: status ?? tr("Pushes settled snow on each enabled display."),
  };
}

export function computeMemorySentence(memory) {
  const three = memory.balls === 3;
  const time = {
    morning: tr("morning"),
    day: tr("afternoon"),
    evening: tr("evening"),
    night: tr("night"),
  }[memory.light] || tr("winter");
  switch (memory.wind) {
    case "Calm":
      return three
        ? tr("Three snowballs met in the still {0} air.", time)
        : tr("Two snowballs met in the still {0} air.", time);
    case "Breeze":
      return three
        ? tr("Three snowballs met in the {0} breeze.", time)
        : tr("Two snowballs met in the {0} breeze.", time);
    case "Windy":
      return three
        ? tr("Three snowballs met in the {0} wind.", time)
        : tr("Two snowballs met in the {0} wind.", time);
    case "Blizzard":
      return three
        ? tr("Three snowballs met in the {0} flurries.", time)
        : tr("Two snowballs met in the {0} flurries.", time);
    default:
      return three
        ? tr("Three snowballs met in the {0} snow.", time)
        : tr("Two snowballs met in the {0} snow.", time);
  }
}

export function availableTabs(state) {
  const hasObjects =
    computeSnowballControls(state, null) !== null ||
    state.object_layer != null ||
    state.snowman_style != null ||
    state.tree != null ||
    state.memory != null ||
    computeSnowballRemoval(state, null) !== null ||
    state.objects_error != null ||
    computeCatControls(state) !== null ||
    computeVisitorControls(state) !== null ||
    computeSnowplowControls(state) !== null;

  return SETTINGS_TABS.filter((tab) => tab.id !== "objects" || hasObjects);
}

export function availableWinterScenes(state) {
  const list = Array.isArray(state.wallpaper_scenes) ? state.wallpaper_scenes : [];
  return WINTER_SCENES.filter((scene) => list.includes(scene.id));
}

export function sceneMotionFor(state, sceneId) {
  const scenes = Array.isArray(state.wallpaper_scenes) ? state.wallpaper_scenes : [];
  if (!scenes.includes(sceneId)) return null;
  const motionScenes = Array.isArray(state.wallpaper_motion_scenes)
    ? state.wallpaper_motion_scenes
    : null;
  const supported = motionScenes ? motionScenes.includes(sceneId) : sceneId === "aurora-fjord";
  if (!supported) return null;
  return typeof state.wallpaper_motion === "boolean" ? state.wallpaper_motion : null;
}

export function wallpaperCapabilities(state) {
  const canApply = Boolean(state.wallpaper_available) && !state.wallpaper_blocker;
  const changing = state.wallpaper_changing === true;
  const canToggle = !changing && (Boolean(state.wallpaper) || canApply);
  const canSelectScene = !changing && (!state.wallpaper || canApply);
  const selected = state.wallpaper_scene && SCENE_BY_ID[state.wallpaper_scene]
    ? state.wallpaper_scene
    : null;
  const motion = selected ? sceneMotionFor(state, selected) : null;
  const canEditMotion = motion === true && !changing;
  return {
    canApply,
    changing,
    canToggle,
    canSelectScene,
    selected,
    motion,
    canSelectMotionLevel: canEditMotion && state.wallpaper_motion_level != null,
    canSelectMotionDetails: canEditMotion && state.wallpaper_motion_details != null,
  };
}
