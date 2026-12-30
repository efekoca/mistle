// Clips: the page draws every picture into memory that it gets from its host, and hears when to
// draw the next. Here the web engine's own encoder takes them, and the program puts what comes of
// it into a file.
const clipEncoder = (host, send, tell) => {
  const SLOTS = 2;
  const SECONDS_TO_KEY = 2;
  let clip = null;
  let tr;
  // A clip that failed here: the program only has to clear it away.
  let failed = null;
  let own = false;

  const news = (message) => {
    own = true;
    tell(message);
    own = false;
  };

  const base64 = (bytes) => {
    let text = "";
    for (let i = 0; i < bytes.length; i += 0x8000) {
      text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    }
    return btoa(text);
  };

  // How bright a point is in HD video, BT.709.
  const light = (point) =>
    (11966 * (point & 255) + 40254 * ((point >> 8) & 255) + 4064 * ((point >> 16) & 255) +
      1081344) >> 16;

  // The page's red, green and blue as HD video has them: the brightness of every point, then the
  // blue and the red of every four. The web engine would take the numbers of older video.
  const converted = (rgbx, width, height) => {
    const from = new Uint32Array(rgbx.buffer, rgbx.byteOffset, width * height);
    const to = new Uint8Array((width * height * 3) / 2);
    let blues = width * height;
    let reds = blues + blues / 4;
    for (let row = 0; row < height; row += 2) {
      for (let i = row * width, end = i + width; i < end; i += 2) {
        const a = from[i];
        const b = from[i + 1];
        const c = from[i + width];
        const d = from[i + width + 1];
        to[i] = light(a);
        to[i + 1] = light(b);
        to[i + width] = light(c);
        to[i + width + 1] = light(d);
        // Side by side, each has room for the sum of four.
        const both = (a & 0xff00ff) + (b & 0xff00ff) + (c & 0xff00ff) + (d & 0xff00ff);
        const red = both & 0xffff;
        const blue = both >> 16;
        const green = ((a >> 8) & 255) + ((b >> 8) & 255) + ((c >> 8) & 255) + ((d >> 8) & 255);
        to[blues++] = (28785 * blue - 6596 * red - 22189 * green + 33685504) >> 18;
        to[reds++] = (28785 * red - 26145 * green - 2640 * blue + 33685504) >> 18;
      }
    }
    return to;
  };

  const settings = ({ width, height, fps }) => ({
    codec: "avc1.640033",
    width,
    height,
    framerate: fps,
    // As on Windows.
    bitrate: Math.min(30e6, Math.max(4e6, (24e6 * width * height * fps) / (2560 * 1440 * 30))),
    avc: { format: "avc" },
  });

  const drop = () => {
    const { encoder } = clip;
    clip = null;
    if (encoder && encoder.state !== "closed") encoder.close();
  };

  const fail = (error) => {
    const { job_id, known } = clip;
    drop();
    if (known) {
      failed = job_id;
      send({ type: "cancel_mp4_export", job_id });
    }
    news({ type: "export_done", job_id, ok: false, cancelled: false, error });
  };

  const begin = async (message) => {
    const mine = { ...message, known: false, encoder: null, waiting: 0, done: 0 };
    clip = mine;
    // The host injects this script before the page and its modules exist.
    ({ tr } = await import(new URL("js/words.js", document.baseURI).href));
    if (clip !== mine) return;
    let can = false;
    try {
      can = (await VideoEncoder.isConfigSupported(settings(message))).supported;
    } catch {}
    if (clip !== mine) return;
    if (!can) return fail(tr("This computer has no H.264 encoder for clips. Save a picture instead."));
    mine.known = true;
    send(message);
  };

  // The page may go on once the encoder has taken a picture.
  const next = (mine) => {
    while (clip === mine && mine.waiting > mine.encoder.encodeQueueSize) {
      mine.waiting -= 1;
      mine.done += 1;
      const fraction = mine.done / mine.total_frames;
      news({ type: "export_progress", job_id: mine.job_id, fraction });
    }
  };

  const start = () => {
    const mine = clip;
    const { job_id, width, height } = mine;
    mine.encoder = new VideoEncoder({
      output: (chunk, about) => {
        if (clip !== mine) return;
        const bytes = new Uint8Array(chunk.byteLength);
        chunk.copyTo(bytes);
        const { description, colorSpace } = (about && about.decoderConfig) || {};
        send({
          type: "clip_picture",
          job_id,
          key: chunk.type === "key",
          data: base64(bytes),
          format: description ? base64(new Uint8Array(description)) : null,
          colours: colorSpace || null,
        });
      },
      error: (e) => {
        if (clip === mine) fail(tr("Couldn’t encode the clip: {0}", e.message));
      },
    });
    mine.encoder.addEventListener("dequeue", () => next(mine));
    mine.encoder.configure(settings(mine));
    const frame_bytes = width * height * 4;
    mine.memory = new ArrayBuffer(SLOTS * frame_bytes);
    const given = new Event("sharedbufferreceived");
    given.additionalData = { type: "mp4_ring", job_id, slots: SLOTS, frame_bytes };
    given.getBuffer = () => mine.memory;
    host.dispatchEvent(given);
  };

  const encode = ({ frame_index, slot }) => {
    const mine = clip;
    const { width, height, fps } = mine;
    const size = width * height * 4;
    try {
      const drawn = new Uint8Array(mine.memory, slot * size, size);
      const picture = new VideoFrame(converted(drawn, width, height), {
        format: "I420",
        colorSpace: { primaries: "bt709", transfer: "bt709", matrix: "bt709", fullRange: false },
        codedWidth: width,
        codedHeight: height,
        timestamp: Math.round((frame_index * 1e6) / fps),
        duration: Math.round(1e6 / fps),
      });
      mine.encoder.encode(picture, { keyFrame: frame_index % (SECONDS_TO_KEY * fps) === 0 });
      picture.close();
    } catch (e) {
      return fail(tr("Couldn’t encode the clip: {0}", e.message));
    }
    mine.waiting += 1;
    queueMicrotask(() => next(mine));
  };

  const finish = async (message) => {
    const mine = clip;
    try {
      await mine.encoder.flush();
    } catch (e) {
      if (clip === mine) fail(tr("Couldn’t encode the clip: {0}", e.message));
      return;
    }
    if (clip === mine) send(message);
  };

  const cancel = (message) => {
    const { job_id, known } = clip;
    drop();
    if (known) send(message);
    else news({ type: "export_done", job_id, ok: false, cancelled: true });
  };

  host.addEventListener("message", (event) => {
    const { type, job_id } = event.data;
    if (own) return;
    if (type === "export_done" && job_id === failed) {
      failed = null;
      event.stopImmediatePropagation();
    } else if (clip && job_id === clip.job_id) {
      if (type === "export_progress") start();
      if (type === "export_done") drop();
    }
  });

  // Whether `message` from the page is dealt with here.
  return (message) => {
    if (message.type === "begin_mp4_export" && !clip) {
      begin(message);
      return true;
    }
    const step = {
      push_mp4_frame_slot: encode,
      finish_mp4_export: finish,
      cancel_mp4_export: cancel,
    }[message.type];
    if (!step || !clip || message.job_id !== clip.job_id) return false;
    step(message);
    return true;
  };
};
