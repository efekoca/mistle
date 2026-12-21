/**
 * Offline asset cache for https://art.mistle.local and https://wallpapers.mistle.local.
 * Every image loads with crossOrigin="anonymous" so <canvas> never taints.
 */

import { ART_ORIGIN, WALLPAPERS_ORIGIN } from "./constants.js";

export { ART_ORIGIN };

const TREE_ATLAS_URL = `${ART_ORIGIN}/Tree.png`;
const GIFTS_ATLAS_URL = `${ART_ORIGIN}/Gifts.png`;
const SNOWMAN_ATLAS_URL = `${ART_ORIGIN}/Snowman.png`;

const imageCache = new Map();
let cachedTreeAtlas = null;
let cachedGiftsAtlas = null;
let cachedSnowmanAtlas = null;
let tokensPromise = null;
let flakesPromise = null;

export function loadImage(url) {
  if (!url) return Promise.reject(new Error("Missing image URL."));
  const cached = imageCache.get(url);
  if (cached) return cached;

  const promise = new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.decoding = "async";
    img.onload = () => {
      if (url === TREE_ATLAS_URL) cachedTreeAtlas = img;
      else if (url === GIFTS_ATLAS_URL) cachedGiftsAtlas = img;
      else if (url === SNOWMAN_ATLAS_URL) cachedSnowmanAtlas = img;
      resolve(img);
    };
    img.onerror = () => {
      imageCache.delete(url);
      reject(new Error(`Could not load image: ${url}`));
    };
    img.src = url;
  });

  imageCache.set(url, promise);
  return promise;
}

export function loadTreeAtlas() {
  return loadImage(TREE_ATLAS_URL);
}

export function loadGiftsAtlas() {
  return loadImage(GIFTS_ATLAS_URL);
}

export function loadSnowmanAtlas() {
  return loadImage(SNOWMAN_ATLAS_URL);
}

export function getCachedTreeAtlas() {
  return cachedTreeAtlas;
}

export function getCachedGiftsAtlas() {
  return cachedGiftsAtlas;
}

export function getCachedSnowmanAtlas() {
  return cachedSnowmanAtlas;
}

export function loadTokens() {
  if (!tokensPromise) {
    tokensPromise = fetch(`${ART_ORIGIN}/tokens.json`)
      .then((res) => (res.ok ? res.json() : null))
      .catch(() => null);
  }
  return tokensPromise;
}

/**
 * Loads and parses flakes.json + flakes.svg into normalized (-0.5..+0.5) Path2D crystal geometry.
 */
export function loadFlakeCrystals() {
  if (!flakesPromise) {
    flakesPromise = (async () => {
      const [jsonRes, svgRes] = await Promise.all([
        fetch(`${ART_ORIGIN}/flakes.json`),
        fetch(`${ART_ORIGIN}/flakes.svg`),
      ]);
      if (!jsonRes.ok || !svgRes.ok) {
        throw new Error("The crystal artwork is unavailable. Reinstall Mistle to restore it.");
      }
      const manifest = await jsonRes.json();
      const svgText = await svgRes.text();
      const doc = new DOMParser().parseFromString(svgText, "image/svg+xml");
      const symbols = Array.from(doc.querySelectorAll("symbol"));
      if (symbols.length !== manifest.flakes.length || !(manifest.cell > 0)) {
        throw new Error("The crystal artwork is unavailable. Reinstall Mistle to restore it.");
      }

      const all = [];
      const small = [];
      for (let i = 0; i < manifest.flakes.length; i++) {
        const flake = manifest.flakes[i];
        const sym = symbols[i];
        if (!sym || sym.getAttribute("id") !== flake.id) {
          throw new Error("The crystal artwork is unavailable. Reinstall Mistle to restore it.");
        }
        const pathEl = sym.querySelector("path");
        const d = pathEl ? pathEl.getAttribute("d") : null;
        const path = d ? parseNormalizedPolygonPath(d, manifest.cell) : null;
        if (!path) {
          throw new Error("The crystal artwork is unavailable. Reinstall Mistle to restore it.");
        }
        all.push(path);
        if (flake.smallPool) small.push(path);
      }
      if (small.length === 0) {
        throw new Error("The crystal artwork is unavailable. Reinstall Mistle to restore it.");
      }
      return { manifest, all, small };
    })().catch((err) => {
      flakesPromise = null;
      throw err;
    });
  }
  return flakesPromise;
}

/**
 * Parses closed M/L/Z polygon paths from flakes.svg into a unit-centered Path2D (-0.5..+0.5).
 */
function parseNormalizedPolygonPath(d, cell) {
  const path = new Path2D();
  const tokens = d.match(/[MLZ]|-?\d+(?:\.\d+)?/g);
  if (!tokens || tokens.length === 0) return null;
  let i = 0;
  let hasSubpath = false;
  while (i < tokens.length) {
    const cmd = tokens[i++];
    if (cmd === "M") {
      const x = Number(tokens[i++]);
      const y = Number(tokens[i++]);
      if (!Number.isFinite(x) || !Number.isFinite(y)) return null;
      path.moveTo(x / cell - 0.5, y / cell - 0.5);
      hasSubpath = true;
    } else if (cmd === "L") {
      const x = Number(tokens[i++]);
      const y = Number(tokens[i++]);
      if (!Number.isFinite(x) || !Number.isFinite(y)) return null;
      path.lineTo(x / cell - 0.5, y / cell - 0.5);
    } else if (cmd === "Z") {
      path.closePath();
    } else {
      return null;
    }
  }
  return hasSubpath ? path : null;
}

/**
 * Resolves the wallpaper preview URL for (sceneId, "day" | "night") using host_info.wallpapers_available,
 * with fallback to art.mistle.local/wallpapers/winter/<scene>/preview-<time>.jpg for dev checkouts.
 */
export function wallpaperPreviewUrl(hostInfo, sceneId, time) {
  const list = hostInfo && Array.isArray(hostInfo.wallpapers_available)
    ? hostInfo.wallpapers_available
    : [];
  const entry = list.find((item) => item.scene === sceneId);
  if (entry) {
    const file = time === "night" ? entry.night_file : entry.day_file;
    if (file) {
      return `${WALLPAPERS_ORIGIN}/${encodeURIComponent(file)}`;
    }
  }
  return `${ART_ORIGIN}/wallpapers/winter/${encodeURIComponent(sceneId)}/preview-${time}.jpg`;
}

export function wallpaperPreviewEntry(hostInfo, sceneId) {
  const list = hostInfo && Array.isArray(hostInfo.wallpapers_available)
    ? hostInfo.wallpapers_available
    : [];
  return list.find((item) => item.scene === sceneId) || null;
}

/**
 * Encodes a Uint8Array (e.g. RGBA pixel data) into standard base64 without call-stack overflow.
 */
export function bytesToBase64(bytes) {
  if (typeof bytes.toBase64 === "function") {
    return bytes.toBase64();
  }
  const chunkSize = 0x8000;
  const parts = [];
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const sub = bytes.subarray(i, Math.min(i + chunkSize, bytes.length));
    parts.push(String.fromCharCode.apply(null, sub));
  }
  return btoa(parts.join(""));
}
