/**
 * Typed WebView2 bridge matching crates/home-win/src/protocol.rs (UiToHost / HostToUi).
 */

const webview = typeof window !== "undefined" && window.chrome && window.chrome.webview
  ? window.chrome.webview
  : null;

let nextRequestId = 1;
let nextJobId = 1;

const pendingActions = new Map();
const pendingClipboard = new Map();
const exportListeners = new Map();
const pendingSharedRings = new Map();
const releasedBuffers = new WeakSet();
const messageHandlers = new Set();

function allocRequestId() {
  return nextRequestId++;
}

export function allocExportJobId() {
  return nextJobId++;
}

export function hasNativeBridge() {
  return webview !== null;
}

export function postRaw(message) {
  if (webview) {
    webview.postMessage(message);
  }
}

export function sendReady() {
  postRaw({ type: "ready" });
}

export function sendCloseWindow() {
  postRaw({ type: "close_window" });
}

export function sendCommand(command) {
  postRaw({ type: "send_command", command });
}

export function sendSetWallpaperTime(time) {
  postRaw({ type: "set_wallpaper_time", time });
}

export function sendSetTreeGifts(gifts) {
  postRaw({ type: "set_tree_gifts", gifts });
}

export function sendReconnect() {
  postRaw({ type: "reconnect" });
}

export function sendSetTourCompleted(completed) {
  postRaw({ type: "set_tour_completed", completed: Boolean(completed) });
}

export function sendSetPreviewMode(mode) {
  postRaw({ type: "set_preview_mode", mode });
}

function requestAction(payload, { timeoutMs = 60_000 } = {}) {
  const request_id = allocRequestId();
  return new Promise((resolve) => {
    if (!webview) {
      resolve({ ok: false, error: "Native host bridge unavailable." });
      return;
    }
    const timer =
      timeoutMs > 0
        ? setTimeout(() => {
            pendingActions.delete(request_id);
            resolve({ ok: false, error: "Request timed out." });
          }, timeoutMs)
        : null;
    pendingActions.set(request_id, (res) => {
      if (timer !== null) clearTimeout(timer);
      resolve(res);
    });
    postRaw({ ...payload, request_id });
  });
}

export function requestStartAgent() {
  return requestAction({ type: "start_agent" });
}

export function requestOpenStartupSettings() {
  return requestAction({ type: "open_startup_settings" });
}

export function requestShowCrashReport(reportMs) {
  return requestAction({ type: "show_crash_report", report_ms: reportMs });
}

export function requestCopyCrashReport(reportMs) {
  return requestAction({ type: "copy_crash_report", report_ms: reportMs });
}

export function requestCopyText(text) {
  return requestAction({ type: "copy_text", text: String(text) });
}

export function requestReadClipboardText() {
  const request_id = allocRequestId();
  return new Promise((resolve) => {
    if (!webview) {
      resolve(null);
      return;
    }
    const timer = setTimeout(() => {
      pendingClipboard.delete(request_id);
      resolve(null);
    }, 10_000);
    pendingClipboard.set(request_id, (text) => {
      clearTimeout(timer);
      resolve(text);
    });
    postRaw({ type: "read_clipboard_text", request_id });
  });
}

export function requestCopyPng(pngBase64) {
  return requestAction({ type: "copy_png", png_base64: pngBase64 });
}

export function requestSavePng(suggestedName, pngBase64) {
  return requestAction(
    {
      type: "save_png",
      suggested_name: suggestedName,
      png_base64: pngBase64,
    },
    { timeoutMs: 0 }
  );
}

export function requestOpenLastSavedPostcard() {
  return requestAction({ type: "open_last_saved_postcard" });
}

export function requestShowLastSavedPostcard() {
  return requestAction({ type: "show_last_saved_postcard" });
}

export function releaseSharedBuffer(buffer) {
  if (!buffer || releasedBuffers.has(buffer)) return;
  releasedBuffers.add(buffer);
  if (webview && typeof webview.releaseBuffer === "function") {
    try {
      webview.releaseBuffer(buffer);
    } catch {
      // Ignore already-released or detached shared buffer errors.
    }
  }
}

export function beginMp4Export({
  jobId,
  width,
  height,
  fps,
  totalFrames,
  suggestedName,
  onSharedRing,
  onProgress,
  onDone,
}) {
  const listener = { onSharedRing, onProgress, onDone, sharedBuffer: null };
  exportListeners.set(jobId, listener);
  const pending = pendingSharedRings.get(jobId);
  if (pending) {
    pendingSharedRings.delete(jobId);
    listener.sharedBuffer = pending.buffer;
    if (listener.onSharedRing) {
      listener.onSharedRing(pending);
    }
  }
  postRaw({
    type: "begin_mp4_export",
    job_id: jobId,
    width,
    height,
    fps,
    total_frames: totalFrames,
    suggested_name: suggestedName,
  });
}

export function pushMp4Frame(jobId, frameIndex, rgbaBase64) {
  postRaw({
    type: "push_mp4_frame",
    job_id: jobId,
    frame_index: frameIndex,
    rgba_base64: rgbaBase64,
  });
}

export function pushMp4FrameSlot(jobId, frameIndex, slot) {
  postRaw({
    type: "push_mp4_frame_slot",
    job_id: jobId,
    frame_index: frameIndex,
    slot,
  });
}

export function finishMp4Export(jobId) {
  postRaw({ type: "finish_mp4_export", job_id: jobId });
}

export function cancelMp4Export(jobId) {
  postRaw({ type: "cancel_mp4_export", job_id: jobId });
}

export function clearMp4ExportListener(jobId) {
  const listener = exportListeners.get(jobId);
  if (listener) {
    exportListeners.delete(jobId);
    const buffer = listener.sharedBuffer;
    listener.sharedBuffer = null;
    if (buffer) releaseSharedBuffer(buffer);
  }
  const pending = pendingSharedRings.get(jobId);
  if (pending) {
    pendingSharedRings.delete(jobId);
    const buffer = pending.buffer;
    pending.buffer = null;
    if (buffer) releaseSharedBuffer(buffer);
  }
}

export function onHostMessage(handler) {
  messageHandlers.add(handler);
  return () => messageHandlers.delete(handler);
}

function dispatchHostMessage(msg) {
  if (!msg || typeof msg !== "object") return;

  switch (msg.type) {
    case "action_result": {
      const cb = pendingActions.get(msg.request_id);
      if (cb) {
        pendingActions.delete(msg.request_id);
        cb({ ok: Boolean(msg.ok), error: msg.error ?? null });
      }
      break;
    }
    case "clipboard_text": {
      const cb = pendingClipboard.get(msg.request_id);
      if (cb) {
        pendingClipboard.delete(msg.request_id);
        cb(typeof msg.text === "string" ? msg.text : null);
      }
      break;
    }
    case "export_progress": {
      const listener = exportListeners.get(msg.job_id);
      if (listener && listener.onProgress) {
        listener.onProgress(msg.fraction);
      }
      break;
    }
    case "export_done": {
      const listener = exportListeners.get(msg.job_id);
      if (listener) {
        exportListeners.delete(msg.job_id);
        const buffer = listener.sharedBuffer;
        listener.sharedBuffer = null;
        if (buffer) releaseSharedBuffer(buffer);
        if (listener.onDone) {
          listener.onDone({
            ok: Boolean(msg.ok),
            cancelled: Boolean(msg.cancelled),
            error: msg.error ?? null,
          });
        }
      }
      const pending = pendingSharedRings.get(msg.job_id);
      if (pending) {
        pendingSharedRings.delete(msg.job_id);
        const buffer = pending.buffer;
        pending.buffer = null;
        if (buffer) releaseSharedBuffer(buffer);
      }
      break;
    }
    default:
      break;
  }

  for (const handler of messageHandlers) {
    handler(msg);
  }
}

if (webview) {
  webview.addEventListener("message", (event) => {
    const data = typeof event.data === "string" ? safeJsonParse(event.data) : event.data;
    dispatchHostMessage(data);
  });

  webview.addEventListener("sharedbufferreceived", (event) => {
    const rawMeta = event ? event.additionalData : null;
    const meta = typeof rawMeta === "string" ? safeJsonParse(rawMeta) : rawMeta;
    if (!meta || meta.type !== "mp4_ring" || typeof meta.job_id !== "number") {
      return;
    }
    const buffer = typeof event.getBuffer === "function" ? event.getBuffer() : null;
    if (!buffer) return;
    const slots = typeof meta.slots === "number" ? meta.slots : 0;
    const frameBytes = typeof meta.frame_bytes === "number" ? meta.frame_bytes : 0;
    if (slots <= 0 || frameBytes <= 0 || buffer.byteLength < slots * frameBytes) {
      releaseSharedBuffer(buffer);
      return;
    }
    const ring = { buffer, slots, frameBytes };
    const listener = exportListeners.get(meta.job_id);
    if (listener) {
      if (listener.sharedBuffer && listener.sharedBuffer !== buffer) {
        const prevBuffer = listener.sharedBuffer;
        listener.sharedBuffer = null;
        releaseSharedBuffer(prevBuffer);
      }
      listener.sharedBuffer = buffer;
      if (listener.onSharedRing) {
        listener.onSharedRing(ring);
      }
    } else {
      const prev = pendingSharedRings.get(meta.job_id);
      if (prev && prev.buffer && prev.buffer !== buffer) {
        const prevBuffer = prev.buffer;
        prev.buffer = null;
        releaseSharedBuffer(prevBuffer);
      }
      pendingSharedRings.set(meta.job_id, ring);
    }
  });
}

function safeJsonParse(text) {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}
