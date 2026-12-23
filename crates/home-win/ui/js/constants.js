/**
 * Shared constants, scene metadata, tree definitions, and state selectors matching Mac HomeCore.
 */

export const ART_ORIGIN = "https://art.mistle.local";
export const WALLPAPERS_ORIGIN = "https://wallpapers.mistle.local";

export const SETTINGS_TABS = [
  { id: "snow", title: "Snow", icon: "fall" },
  { id: "objects", title: "Objects", icon: "objects" },
  { id: "wallpaper", title: "Wallpaper", icon: "picture" },
  { id: "general", title: "General", icon: "settings" },
];

export const FLAKE_MODES = [
  { id: "natural", title: "Natural" },
  { id: "subtle", title: "Subtle" },
  { id: "rich", title: "Rich" },
];

export const FLAKE_SIZES = [
  { id: "small", title: "Small" },
  { id: "medium", title: "Medium" },
];

export const WINDOW_SNOW = [
  { id: "full", title: "Full Snow" },
  { id: "soft", title: "Soft Snow" },
  { id: "off", title: "No Snow" },
];

export const OBJECT_LAYERS = [
  { id: "behind", title: "Behind" },
  { id: "moving", title: "While Moving" },
  { id: "front", title: "In Front" },
];

export const SNOWMAN_STYLES = [
  { id: "plain", title: "Plain" },
  { id: "top_hat", title: "Top Hat" },
  { id: "beanie", title: "Beanie" },
];

export const MOTION_LEVELS = [
  { id: "gentle", title: "Gentle" },
  { id: "natural", title: "Natural" },
  { id: "vivid", title: "Vivid" },
];

export const WALLPAPER_TIMES = [
  { id: "auto", title: "Auto" },
  { id: "day", title: "Day" },
  { id: "night", title: "Night" },
];

export const CAT_COATS = [
  { id: "ginger", title: "Ginger", swatch: "#E89149" },
  { id: "grey", title: "Gray", swatch: "#919BAA" },
  { id: "black", title: "Black", swatch: "#252835" },
  { id: "white", title: "White", swatch: "#FFFCF4" },
];

export const TREE_LIGHTS = [
  { id: "off", title: "Off" },
  { id: "warm", title: "Warm" },
  { id: "color", title: "Color" },
];

/** What the string of lights does, like the button on a real one. */
export const TREE_LIGHT_MODES = [
  { id: "steady", title: "Steady" },
  { id: "twinkle", title: "Twinkle" },
  { id: "fade", title: "Fade" },
  { id: "chase", title: "Chase" },
  { id: "mix", title: "Mix" },
];

export const TREE_ARRANGEMENTS = [
  { id: "mine", title: "Mine" },
  { id: "hearth", title: "Hearth" },
  { id: "frost", title: "Frost" },
  { id: "candlelight", title: "Candlelight" },
];

export const TREE_PRESET_SLOTS = {
  hearth: [1, 0, 0, 7, 1, 3, 9, 0, 0, 0, 7, 1, 11],
  frost: [0, 4, 2, 0, 8, 0, 12, 2, 6, 4, 0, 0, 10],
  candlelight: [0, 0, 0, 4, 0, 7, 0, 11, 0, 3, 0, 12, 0],
};

export const TREE_ORNAMENT_NAMES = [
  "Empty",
  "Cranberry bauble",
  "Blue bauble",
  "Honey bauble",
  "Pearl bauble",
  "Cranberry pinecone",
  "Blue pinecone",
  "Gold bell",
  "Ivory bell",
  "Red bow",
  "Blue bow",
  "Gold star",
  "Ivory snowflake",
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
  { id: 1, name: "Ruby & Gold", shortName: "Ruby", width: 34, height: 34, tile: [1, 8, 34, 34] },
  { id: 2, name: "Sapphire & Mint", shortName: "Sapphire", width: 28, height: 40, tile: [37, 2, 28, 40] },
  { id: 3, name: "Mint & Ruby", shortName: "Mint", width: 40, height: 30, tile: [67, 12, 40, 30] },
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
    title: "Alpine Village",
    motionCode: 1,
    motionDescription:
      "Clouds, valley mist and chimney smoke drift at any hour. At sunset and at night, windows and streetlamps flicker.",
    detailsDescription: "Powder snow blows off the ridge at sunset and at night.",
  },
  {
    id: "pine-valley",
    title: "Pine Valley",
    motionCode: 2,
    motionDescription:
      "Clouds and chimney smoke drift above the glinting lake at any hour. At sunset and at night, the dock lantern shimmers on the water.",
    detailsDescription: "Thin mist drifts across the lake at sunset and at night.",
  },
  {
    id: "aurora-fjord",
    title: "Aurora Fjord",
    motionCode: 0,
    motionDescription:
      "Clouds drift and the water glints at any hour. At sunset and at night, the aurora moves and the lighthouse flashes.",
    detailsDescription:
      "The lighthouse casts a golden reflection on the water at sunset and at night.",
  },
  {
    id: "lantern-bridge",
    title: "Lantern Bridge",
    motionCode: 3,
    motionDescription:
      "Clouds and mist drift past the peaks at any hour. At sunset and at night, lanterns flicker and their reflections ripple on the water.",
    detailsDescription: "Snowflakes glint in the lamplight at sunset and at night.",
  },
];

export const SCENE_BY_ID = Object.fromEntries(WINTER_SCENES.map((s) => [s.id, s]));

export const POSTCARD_ASPECTS = [
  { id: "landscape", label: "16:9", spoken: "Landscape, 16 by 9", width: 2560, height: 1440 },
  { id: "portrait", label: "9:16", spoken: "Portrait, 9 by 16", width: 1440, height: 2560 },
];

export const POSTCARD_CLIP_DURATIONS = [
  { id: 4, title: "4s" },
  { id: 6, title: "6s" },
  { id: 10, title: "10s" },
  { id: 15, title: "15s" },
];

export const POSTCARD_CLIP_FPS = [
  { id: 24, title: "24 fps" },
  { id: 30, title: "30 fps" },
  { id: 60, title: "60 fps" },
];

export function titleOf(list, id) {
  const item = list.find((entry) => entry.id === id);
  return item ? item.title : String(id ?? "");
}

export function isNightClock(date = new Date()) {
  const mins = date.getHours() * 60 + date.getMinutes();
  return mins < 6 * 60 + 30 || mins >= 17 * 60 + 30;
}

export function normalizeWindowsStatus(status) {
  if (status === null || status === undefined) return "";
  return String(status).replace(/Paused for Mission Control/g, "Paused for Task View");
}

export function stripStatusSaveSuffix(status) {
  const normalized = normalizeWindowsStatus(status);
  const idx = normalized.indexOf(" · ");
  return idx >= 0 ? normalized.slice(0, idx) : normalized;
}

export function disambiguateScreenNames(screens) {
  if (!Array.isArray(screens)) return [];
  const counts = new Map();
  return screens.map((screen) => {
    const raw = screen && (screen.name || screen.key);
    const base = raw ? String(raw) : "Display";
    const seen = counts.get(base) || 0;
    counts.set(base, seen + 1);
    return seen > 0 ? `${base} (${seen + 1})` : base;
  });
}

export function unavailableDisplayReason(state) {
  const base = stripStatusSaveSuffix(state.status);
  if (
    (state.screens.length > 0 && state.screens.every((s) => !s.on)) ||
    base === "Off on every screen"
  ) {
    return "Turn on a display in Snow.";
  }
  switch (base) {
    case "Paused for game":
      return "Paused while a game is active.";
    case "Paused for thermal limit":
      return "Paused while this PC cools down.";
    case "Paused for full screen":
      return "Paused while an app is in full screen.";
    case "Paused for Task View":
    case "Paused for Mission Control":
      return "Paused during Task View.";
    case "Starting":
      return "Waiting for displays to start.";
    case "Paused":
      return "Effects are paused on every display.";
    default:
      return "Waiting for snow on an active display.";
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
    const hh = String(deadline.getHours()).padStart(2, "0");
    const mm = String(deadline.getMinutes()).padStart(2, "0");
    endTime = `${hh}:${mm}`;
  }
  return {
    limit,
    deadline,
    endTime,
    pausedManually,
    presets,
    statusLabel: pausedManually ? "Break ends at" : "Effects resume at",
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
    reason = "Resume effects first.";
  } else if (state.screens.length > 0 && !state.screens.some((s) => s.on)) {
    reason = "Turn on a display in Snow first.";
  } else if (screen && screen.paused_reason) {
    reason = normalizeWindowsStatus(screen.paused_reason);
  } else if (counts == null) {
    reason = "Waiting for snowball counts.";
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
      hint = "Lift the top ball off a snowman to take it apart.";
    } else if (counts.loose <= 0) {
      hint = "Select Make a Snowball to drop one on your desktop.";
    } else if (counts.loose === 1) {
      hint = "Roll it through snow to grow it, then make a second snowball.";
    } else {
      hint = "Drop one snowball onto another, or select Stack Snowballs.";
    }
  }

  const target = screen ? screen.displayName : "the display under the pointer";
  return {
    screens,
    screen,
    hint,
    canMake,
    canStack,
    canSeparate,
    makeHint: reason ?? (full ? "This display is full." : `Drops a snowball on ${target}.`),
    stackHint:
      reason ?? (canStack ? `Stacks snowballs on ${target}.` : `Make two snowballs on ${target} first.`),
    separateHint:
      reason ?? (canSeparate ? `Lifts the top ball on ${target}.` : `Build a snowman on ${target} first.`),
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
  let buttonTitle = "Remove Snowballs…";
  if (screen?.snowballs && offerHere) {
    const c = screen.snowballs;
    const balls = c.loose === 1 ? "1 Snowball" : `${c.loose} Snowballs`;
    const stacks = c.snowmen === 1 ? "1 Snowman" : `${c.snowmen} Snowmen`;
    if (c.loose === 0) buttonTitle = `Remove ${stacks}…`;
    else if (c.snowmen === 0) buttonTitle = `Remove ${balls}…`;
    else buttonTitle = `Remove ${balls} and ${stacks}…`;
  }
  const parts = [];
  if (offerHere) {
    parts.push(
      screen
        ? `“This Display” is ${screen.displayName || screen.name}.`
        : "“This Display” means the display under your pointer when Mistle receives the request."
    );
  }
  if (offerAll) {
    parts.push("“All Displays” includes disconnected displays.");
  }
  parts.push("Your trees stay in place.");
  return {
    screen,
    offerHere,
    offerAll,
    empty,
    buttonTitle,
    message: parts.join(" "),
  };
}

export function describeSnowballs(counts) {
  const balls = counts.loose === 1 ? "1 snowball" : `${counts.loose} snowballs`;
  const stacks = counts.snowmen === 1 ? "1 snowman" : `${counts.snowmen} snowmen`;
  if (counts.snowmen === 0) return balls;
  if (counts.loose === 0) return stacks;
  return `${balls} and ${stacks}`;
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
    message = `Reconnect or turn on a display to restore ${describeSnowballs(total)}.`;
  } else if (ready.loose === total.loose && ready.snowmen === total.snowmen) {
    message = `Restore ${describeSnowballs(ready)}.`;
  } else {
    message = `Restore ${describeSnowballs(ready)} now. Reconnect or turn on other displays for the rest.`;
  }
  return { canRestore, message };
}

export function computeCatControls(state) {
  if (state.cat_enabled == null || state.cat_coat == null) return null;
  const enabled = Boolean(state.cat_enabled);
  return {
    enabled,
    coat: state.cat_coat,
    name: state.cat_name,
    placeholder: state.cat_default_name,
    limit: state.cat_name_limit,
    note: `${state.cat_name ?? "The cat"} walks along the bottom of the screen and the taskbar, and plays with snowballs. Click to pet it, or drag to carry it, even onto a window.`,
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
    status = "Resume effects to invite Hesper.";
  } else if (state.snowplow_running === true) {
    status = "Wait for the snowplow to finish.";
  } else if (!available) {
    status = unavailableDisplayReason(state);
  } else if (running) {
    status = "Hesper is visiting…";
  }
  return {
    status,
    automatic,
    canEnd,
    hint: status === null ? "Hesper walks through the snow on one display and raises a lantern." : "",
    footnote: "Hesper may stop by while you’re idle and slips away as soon as you’re back.",
  };
}

export function computeSnowplowControls(state) {
  if (state.snowplow_auto == null || state.snowplow_running == null) return null;
  const automatic = Boolean(state.snowplow_auto);
  const running = Boolean(state.snowplow_running);
  let status = null;
  if (state.paused) {
    status = "Resume effects to run the snowplow.";
  } else if (state.hesper_running === true && state.hesper_available != null) {
    status = "Wait for Hesper to finish visiting.";
  } else if (state.snowplow_available === false) {
    status = unavailableDisplayReason(state);
  } else if (running) {
    status = "Running…";
  }
  return {
    automatic,
    status,
    runHint: status ?? "Pushes settled snow on each enabled display.",
  };
}

export function computeMemorySentence(memory) {
  const count = memory.balls === 3 ? "Three" : "Two";
  const timeMap = {
    morning: "morning",
    day: "afternoon",
    evening: "evening",
    night: "night",
  };
  const time = timeMap[memory.light] || "winter";
  let weather;
  switch (memory.wind) {
    case "Calm":
      weather = `the still ${time} air`;
      break;
    case "Breeze":
      weather = `the ${time} breeze`;
      break;
    case "Windy":
      weather = `the ${time} wind`;
      break;
    case "Blizzard":
      weather = `the ${time} flurries`;
      break;
    default:
      weather = `the ${time} snow`;
      break;
  }
  return `${count} snowballs met in ${weather}.`;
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
