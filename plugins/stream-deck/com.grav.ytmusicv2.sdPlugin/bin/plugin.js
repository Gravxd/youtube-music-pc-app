"use strict";

// YTM Desktop — Elgato Stream Deck Plugin (Zero-dependency Node.js 20 runtime)
// Talks directly to the YTM Desktop daemon's local HTTP IPC server on 127.0.0.1:47831.

const net = require("node:net");
const crypto = require("node:crypto");
const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");

const DAEMON_HOST = "127.0.0.1";
const DAEMON_PORT = 47831;
const REQUEST_TIMEOUT = 4000;
const COMMAND_TIMEOUT = 10000;
const RECONNECT_MIN = 1000;
const RECONNECT_MAX = 5000;
const VOLUME_STEP = 0.04;
const ARTWORK_CACHE_SIZE = 16;
const ARTWORK_ATTEMPTS = 3;
const ARTWORK_RETRY_DELAY = 1500;
const ARTWORK_FAIL_COOLDOWN = 30000;
const WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

const ACTION_PLAY_PAUSE = "com.grav.ytmusicv2.play-pause";
const ACTION_NEXT = "com.grav.ytmusicv2.next";
const ACTION_PREVIOUS = "com.grav.ytmusicv2.previous";
const ACTION_LIKE = "com.grav.ytmusicv2.like";
const ACTION_MUTE = "com.grav.ytmusicv2.mute";
const ACTION_VOLUME_DIAL = "com.grav.ytmusicv2.volume-dial";
const ACTION_PLAY_PLAYLIST = "com.grav.ytmusicv2.play-playlist";

const KEY_COMMANDS = {
  [ACTION_PLAY_PAUSE]: "toggle_play",
  [ACTION_NEXT]: "next",
  [ACTION_PREVIOUS]: "previous",
  [ACTION_LIKE]: "toggle_like",
  [ACTION_MUTE]: "toggle_mute",
  [ACTION_VOLUME_DIAL]: "toggle_mute",
};

function parseArgs(argv) {
  const out = {};
  for (let i = 2; i < argv.length - 1; i++) {
    if (argv[i].startsWith("-")) {
      out[argv[i].slice(1)] = argv[i + 1];
      i++;
    }
  }
  return out;
}

// Minimal, spec-compliant RFC 6455 WebSocket client over node:net (works across all Node 20 builds)
class MiniWebSocket {
  constructor(port, onMessage, onOpen, onClose) {
    this.onMessage = onMessage;
    this.onOpen = onOpen;
    this.onClose = onClose;
    this.buf = Buffer.alloc(0);
    this.upgraded = false;
    this.fragments = [];
    this.expectedAccept = "";

    this.socket = net.createConnection({ host: "127.0.0.1", port }, () => {
      const key = crypto.randomBytes(16).toString("base64");
      this.expectedAccept = crypto
        .createHash("sha1")
        .update(key + WS_GUID)
        .digest("base64");
      const req = [
        "GET / HTTP/1.1",
        `Host: 127.0.0.1:${port}`,
        "Upgrade: websocket",
        "Connection: Upgrade",
        `Sec-WebSocket-Key: ${key}`,
        "Sec-WebSocket-Version: 13",
        "",
        "",
      ].join("\r\n");
      this.socket.write(req);
    });

    this.socket.on("data", (chunk) => this._onData(chunk));
    this.socket.on("close", () => this.onClose && this.onClose());
    this.socket.on("error", () => {});
  }

  sendJson(obj) {
    this.sendFrame(0x1, Buffer.from(JSON.stringify(obj), "utf8"));
  }

  sendFrame(opcode, payload) {
    if (!this.upgraded || this.socket.destroyed) return;
    const len = payload.length;
    const mask = crypto.randomBytes(4);
    let header;
    if (len < 126) {
      header = Buffer.alloc(2);
      header[0] = 0x80 | opcode;
      header[1] = 0x80 | len;
    } else if (len < 65536) {
      header = Buffer.alloc(4);
      header[0] = 0x80 | opcode;
      header[1] = 0x80 | 126;
      header.writeUInt16BE(len, 2);
    } else {
      header = Buffer.alloc(10);
      header[0] = 0x80 | opcode;
      header[1] = 0x80 | 127;
      header.writeBigUInt64BE(BigInt(len), 2);
    }
    const masked = Buffer.allocUnsafe(len);
    for (let i = 0; i < len; i++) {
      masked[i] = payload[i] ^ mask[i & 3];
    }
    this.socket.write(Buffer.concat([header, mask, masked]));
  }

  _onData(chunk) {
    this.buf = Buffer.concat([this.buf, chunk]);
    if (!this.upgraded) {
      const idx = this.buf.indexOf("\r\n\r\n");
      if (idx === -1) return;
      const head = this.buf.subarray(0, idx).toString("latin1");
      const lines = head.split("\r\n");
      const statusOk = /^HTTP\/1\.1\s+101\b/i.test(lines[0] || "");
      const acceptLine = lines.find((l) => /^sec-websocket-accept\s*:/i.test(l));
      const acceptVal = acceptLine ? acceptLine.split(":").slice(1).join(":").trim() : "";
      if (!statusOk || acceptVal !== this.expectedAccept) {
        this.socket.destroy();
        return;
      }
      this.buf = this.buf.subarray(idx + 4);
      this.upgraded = true;
      if (this.onOpen) this.onOpen();
    }
    this._drainFrames();
  }

  _drainFrames() {
    while (this.buf.length >= 2) {
      const b0 = this.buf[0];
      const b1 = this.buf[1];
      const fin = (b0 & 0x80) !== 0;
      const opcode = b0 & 0x0f;
      const masked = (b1 & 0x80) !== 0;
      let payloadLen = b1 & 0x7f;
      let offset = 2;

      if (payloadLen === 126) {
        if (this.buf.length < 4) return;
        payloadLen = this.buf.readUInt16BE(2);
        offset = 4;
      } else if (payloadLen === 127) {
        if (this.buf.length < 10) return;
        payloadLen = Number(this.buf.readBigUInt64BE(2));
        offset = 10;
      }

      const maskLen = masked ? 4 : 0;
      if (this.buf.length < offset + maskLen + payloadLen) return;

      const maskKey = masked ? this.buf.subarray(offset, offset + 4) : null;
      const raw = Buffer.from(
        this.buf.subarray(offset + maskLen, offset + maskLen + payloadLen)
      );
      this.buf = this.buf.subarray(offset + maskLen + payloadLen);

      if (maskKey) {
        for (let i = 0; i < raw.length; i++) {
          raw[i] ^= maskKey[i & 3];
        }
      }

      if (opcode === 0x8) {
        this.socket.end();
        return;
      }
      if (opcode === 0x9) {
        this.sendFrame(0xa, raw);
        continue;
      }
      if (opcode === 0xa) continue;

      if (opcode === 0x1 || opcode === 0x2) {
        this.fragments = [raw];
      } else if (opcode === 0x0) {
        this.fragments.push(raw);
      } else {
        continue;
      }

      if (fin && this.fragments.length > 0) {
        const text = Buffer.concat(this.fragments).toString("utf8");
        this.fragments = [];
        let msg;
        try {
          msg = JSON.parse(text);
        } catch {
          continue;
        }
        if (this.onMessage) {
          try {
            this.onMessage(msg);
          } catch (err) {
            console.error("Stream Deck message handler error:", err);
          }
        }
      }
    }
  }
}

function readDaemonToken() {
  try {
    const appData = process.env.APPDATA;
    if (!appData) return null;
    const raw = fs
      .readFileSync(path.join(appData, "grav", "YTMDesktop", "data", "ipc.token"), "utf8")
      .trim();
    return raw.length >= 48 ? raw : null;
  } catch {
    return null;
  }
}

function openRequest(method, reqPath, headers = {}, timeout = REQUEST_TIMEOUT) {
  const token = readDaemonToken();
  return http.request({
    host: DAEMON_HOST,
    port: DAEMON_PORT,
    path: reqPath,
    method,
    agent: false,
    timeout,
    headers: token ? { ...headers, "X-YTMV2-Token": token } : headers,
  });
}

function ytmusicv2Request(method, reqPath, bodyObj, timeout = REQUEST_TIMEOUT) {
  return new Promise((resolve, reject) => {
    const payload = bodyObj ? JSON.stringify(bodyObj) : "";
    const req = openRequest(
      method,
      reqPath,
      payload
        ? {
            "Content-Type": "application/json",
            "Content-Length": Buffer.byteLength(payload),
          }
        : {},
      timeout
    );
    req.on("response", (res) => {
      const chunks = [];
      res.on("data", (c) => chunks.push(c));
      res.on("error", reject);
      res.on("end", () => {
        if (res.statusCode >= 200 && res.statusCode < 300) {
          resolve(Buffer.concat(chunks));
        } else {
          reject(new Error(`HTTP ${res.statusCode}`));
        }
      });
    });
    req.on("timeout", () => req.destroy(new Error("timeout")));
    req.on("error", reject);
    req.end(payload);
  });
}

const args = parseArgs(process.argv);
const port = Number(args.port);
const pluginUUID = args.pluginUUID;
const registerEvent = args.registerEvent;

if (!port || !pluginUUID || !registerEvent) {
  process.exit(1);
}

const DIAL_ICONS = {
  volume: loadIcon("dial-volume@2x.png"),
  muted: loadIcon("dial-muted@2x.png"),
};

// Visible keys and dials: context -> { action, isEncoder, sent, playRenderKey }
const instances = new Map();

// Latest PlayerSnapshot, or null while YTM Desktop is offline
let snapshot = null;

function loadIcon(file) {
  try {
    const png = fs.readFileSync(path.join(__dirname, "..", "imgs", file));
    return `data:image/png;base64,${png.toString("base64")}`;
  } catch {
    return undefined;
  }
}

/* YTM Desktop connection */

let reconnectDelay = RECONNECT_MIN;
let reconnectTimer = null;
let streamActive = false;

function setSnapshot(next) {
  snapshot = next;
  renderAll();
}

async function fetchStatus() {
  try {
    return JSON.parse((await ytmusicv2Request("GET", "/status")).toString("utf8"));
  } catch {
    return null;
  }
}

function connectEvents() {
  clearTimeout(reconnectTimer);
  reconnectTimer = null;
  streamActive = true;

  let closed = false;
  let received = false;

  const onClosed = async () => {
    if (closed) return;
    closed = true;
    streamActive = false;
    reconnectTimer = setTimeout(connectEvents, reconnectDelay);
    reconnectDelay = Math.min(reconnectDelay * 2, RECONNECT_MAX);

    const status = await fetchStatus();
    if (!streamActive) setSnapshot(status);
  };

  const onEvent = (eventName, data) => {
    // High-frequency position ticks don't affect Stream Deck buttons or dials
    if (eventName === "position") return;
    try {
      const next = JSON.parse(data);
      received = true;
      setSnapshot(next);
    } catch {
      // ignore malformed events
    }
  };

  const req = openRequest("GET", "/events", { Accept: "text/event-stream" });
  req.on("timeout", () => req.destroy(new Error("timeout")));
  req.on("error", onClosed);
  req.on("close", onClosed);
  req.on("response", async (res) => {
    res.on("error", onClosed);
    if (res.statusCode !== 200) {
      res.resume();
      req.destroy();
      return;
    }

    // The stream may stay quiet while nothing is playing
    req.setTimeout(0);
    reconnectDelay = RECONNECT_MIN;
    readEventStream(res, onEvent);

    const status = await fetchStatus();
    if (status && !received && !closed) setSnapshot(status);
  });
  req.end();
}

function readEventStream(res, onEvent) {
  let buf = "";
  let eventName = "message";
  let data = [];
  res.setEncoding("utf8");
  res.on("data", (chunk) => {
    const lines = (buf + chunk).split("\n");
    buf = lines.pop();
    for (const raw of lines) {
      const line = raw.endsWith("\r") ? raw.slice(0, -1) : raw;
      if (line.startsWith("event:")) {
        eventName = line.slice(6).trim() || "message";
      } else if (line.startsWith("data:")) {
        data.push(line.startsWith("data: ") ? line.slice(6) : line.slice(5));
      } else if (line === "") {
        if (data.length > 0) {
          onEvent(eventName, data.join("\n"));
          data = [];
        }
        eventName = "message";
      }
    }
  });
}

async function sendCommand(command) {
  await ytmusicv2Request("POST", "/command", command, COMMAND_TIMEOUT);
  if (!streamActive) {
    reconnectDelay = RECONNECT_MIN;
    connectEvents();
  }
}

/* Artwork */

// video_id -> { url: string | null, failedAt: number }
const artworkCache = new Map();

function getArtwork(videoId) {
  const entry = artworkCache.get(videoId);
  if (!entry || (entry.url === null && entry.failedAt > 0 && Date.now() - entry.failedAt > ARTWORK_FAIL_COOLDOWN)) {
    if (artworkCache.size >= ARTWORK_CACHE_SIZE && !artworkCache.has(videoId)) {
      artworkCache.delete(artworkCache.keys().next().value);
    }
    artworkCache.set(videoId, { url: null, failedAt: 0 });
    loadArtwork(videoId, 1);
    return null;
  }
  return entry.url;
}

async function loadArtwork(videoId, attempt) {
  const image = await ytmusicv2Request("GET", "/artwork/current").then(toDataUrl, () => null);

  if (snapshot?.current_track?.video_id !== videoId) {
    if (artworkCache.get(videoId)?.url === null) artworkCache.delete(videoId);
    return;
  }
  if (image) {
    artworkCache.set(videoId, { url: image, failedAt: 0 });
    renderAll();
  } else if (attempt < ARTWORK_ATTEMPTS) {
    setTimeout(loadArtwork, ARTWORK_RETRY_DELAY, videoId, attempt + 1);
  } else {
    artworkCache.set(videoId, { url: null, failedAt: Date.now() });
  }
}

function toDataUrl(buf) {
  let mime = null;
  if (buf.length > 3 && buf.readUInt32BE(0) === 0x89504e47) mime = "image/png";
  else if (buf.length > 3 && buf.readUIntBE(0, 3) === 0xffd8ff) mime = "image/jpeg";
  return mime && `data:${mime};base64,${buf.toString("base64")}`;
}

/* Rendering */

// Counts CJK / full-width code points as width 2 so non-Latin titles don't overflow the 144px key
function charWidth(ch) {
  const cp = ch.codePointAt(0) || 0;
  if (
    (cp >= 0x1100 && cp <= 0x115f) ||
    (cp >= 0x2e80 && cp <= 0xa4cf) ||
    (cp >= 0xac00 && cp <= 0xd7a3) ||
    (cp >= 0xf900 && cp <= 0xfaff) ||
    (cp >= 0xfe10 && cp <= 0xfe6f) ||
    (cp >= 0xff00 && cp <= 0xff60) ||
    (cp >= 0xffe0 && cp <= 0xffe6) ||
    (cp >= 0x20000 && cp <= 0x2fffd)
  ) {
    return 2;
  }
  return 1;
}

function displayWidth(text) {
  let w = 0;
  for (const ch of text) w += charWidth(ch);
  return w;
}

function truncate(text, maxWidth) {
  if (displayWidth(text) <= maxWidth) return text;
  let out = "";
  let w = 0;
  for (const ch of text) {
    const cw = charWidth(ch);
    if (w + cw > maxWidth - 1) break;
    out += ch;
    w += cw;
  }
  return `${out.trimEnd()}…`;
}

// Drops suffixes such as "(Official Video)" or "[Remastered]"
function cleanTitle(title) {
  return title.replace(/\s*[([][^)\]]*[)\]]/g, "").trim() || title;
}

function volumePercent() {
  return Math.round(Math.min(1, Math.max(0, snapshot?.volume ?? 0)) * 100);
}

function currentState(action) {
  switch (action) {
    case ACTION_PLAY_PAUSE:
      return snapshot?.is_playing ? 1 : 0;
    case ACTION_LIKE:
      return snapshot?.current_track?.like_status === "liked" ? 1 : 0;
    case ACTION_MUTE:
    case ACTION_VOLUME_DIAL:
      return snapshot?.muted ? 1 : 0;
    default:
      return null;
  }
}

function update(context, instance, event, payload) {
  const key = JSON.stringify(payload);
  if (instance.sent[event] === key) return;
  instance.sent[event] = key;
  ws.sendJson({ event, context, payload });
}

function escapeXml(text) {
  return String(text)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&apos;");
}

function splitAtWidth(text, maxWidth) {
  let left = "";
  let right = "";
  let w = 0;
  let split = false;
  for (const ch of text) {
    const cw = charWidth(ch);
    if (!split && w + cw <= maxWidth) {
      left += ch;
      w += cw;
    } else {
      split = true;
      right += ch;
    }
  }
  return [left, right];
}

// Wraps a track title cleanly onto 1 or 2 short lines using visual width
function wrapTitle(text, maxPerLine = 13, maxLines = 2) {
  const words = String(text || "").trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const lines = [];
  let cur = "";

  for (const word of words) {
    if (!cur) {
      if (displayWidth(word) > maxPerLine) {
        if (lines.length === maxLines - 1) {
          lines.push(truncate(word, maxPerLine));
          return lines;
        }
        const [head, tail] = splitAtWidth(word, maxPerLine);
        lines.push(head);
        cur = tail;
      } else {
        cur = word;
      }
      continue;
    }

    const candidate = `${cur} ${word}`;
    if (displayWidth(candidate) <= maxPerLine) {
      cur = candidate;
    } else if (lines.length === maxLines - 1) {
      lines.push(truncate(candidate, maxPerLine));
      return lines;
    } else {
      lines.push(cur);
      cur = word;
    }
  }

  if (cur) lines.push(truncate(cur, maxPerLine));
  return lines.slice(0, maxLines);
}

function buildPlayPauseSvg(artworkUrl, title, playing) {
  const lines = wrapTitle(title, 13, 2);
  const badgeColor = playing ? "#ff0033" : "#27272c";
  const badgeGlyph = playing
    ? `<rect x="106.5" y="75.5" width="3.8" height="11" rx="1.4" fill="#ffffff"/>
       <rect x="112.7" y="75.5" width="3.8" height="11" rx="1.4" fill="#ffffff"/>`
    : `<polygon points="108.5,75.2 117.8,81 108.5,86.8" fill="#ffffff"/>`;

  const artBlock = artworkUrl
    ? `<image href="${artworkUrl}" x="24" y="10" width="96" height="80" preserveAspectRatio="xMidYMid slice" clip-path="url(#artClip)"/>`
    : `<rect x="24" y="10" width="96" height="80" rx="12" fill="#1b1b20"/>
       <circle cx="72" cy="50" r="21" fill="#ff0033"/>
       <circle cx="72" cy="50" r="15.5" fill="none" stroke="#ffffff" stroke-width="2.2" stroke-opacity="0.92"/>
       <polygon points="68,42.8 79.5,50 68,57.2" fill="#ffffff"/>`;

  const textBlock =
    lines.length === 1
      ? `<text x="72" y="120" text-anchor="middle" fill="#f4f4f5" font-family="Segoe UI, Arial, sans-serif" font-size="16" font-weight="700">${escapeXml(lines[0])}</text>`
      : lines.length >= 2
        ? `<text x="72" y="112" text-anchor="middle" fill="#f4f4f5" font-family="Segoe UI, Arial, sans-serif" font-size="14.5" font-weight="700">${escapeXml(lines[0])}</text>
           <text x="72" y="131" text-anchor="middle" fill="#d4d4d8" font-family="Segoe UI, Arial, sans-serif" font-size="14.5" font-weight="600">${escapeXml(lines[1])}</text>`
        : "";

  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">
  <defs>
    <clipPath id="artClip"><rect x="24" y="10" width="96" height="80" rx="12"/></clipPath>
  </defs>
  <rect width="144" height="144" fill="#0e0e11"/>
  ${artBlock}
  <rect x="24" y="10" width="96" height="80" rx="12" fill="none" stroke="#ffffff" stroke-opacity="0.14" stroke-width="1.5"/>
  <circle cx="111.5" cy="81" r="13.5" fill="${badgeColor}" stroke="#0e0e11" stroke-width="2.5"/>
  ${badgeGlyph}
  ${textBlock}
</svg>`;

  return `data:image/svg+xml;base64,${Buffer.from(svg, "utf8").toString("base64")}`;
}

function renderPlayPause(context, instance) {
  const track = snapshot?.current_track;
  const playing = Boolean(snapshot?.is_playing);

  if (!snapshot) {
    instance.playRenderKey = null;
    update(context, instance, "setImage", { target: 0 });
    update(context, instance, "setTitle", { title: "Offline", target: 0 });
    return;
  }

  if (track?.title) {
    const artwork = getArtwork(track.video_id);
    const cleaned = cleanTitle(track.title);
    const renderKey = `${track.video_id}|${artwork ? artwork.length : 0}|${cleaned}|${playing ? 1 : 0}`;
    if (instance.playRenderKey !== renderKey) {
      instance.playRenderKey = renderKey;
      const svg = buildPlayPauseSvg(artwork, cleaned, playing);
      update(context, instance, "setImage", { image: svg, target: 0 });
    }
    update(context, instance, "setTitle", { title: "", target: 0 });
    return;
  }

  instance.playRenderKey = null;
  update(context, instance, "setImage", { target: 0 });
  update(context, instance, "setTitle", { title: playing ? "Pause" : "Play", target: 0 });
}

function renderVolume(context, instance) {
  const percent = volumePercent();
  const muted = Boolean(snapshot?.muted);
  const value = !snapshot ? "Offline" : muted ? "Muted" : `${percent}%`;

  if (!instance.isEncoder) {
    update(context, instance, "setTitle", { title: value, target: 0 });
    return;
  }

  const track = snapshot?.current_track;
  update(context, instance, "setFeedback", {
    title: track?.title ? truncate(cleanTitle(track.title), 22) : "YTM Desktop",
    icon: muted ? DIAL_ICONS.muted : DIAL_ICONS.volume,
    value,
    indicator: { value: muted ? 0 : percent },
  });
}

function render(context, instance) {
  const state = currentState(instance.action);
  if (state !== null && !instance.isEncoder) {
    update(context, instance, "setState", { state });
  }
  if (instance.action === ACTION_PLAY_PAUSE) renderPlayPause(context, instance);
  else if (instance.action === ACTION_VOLUME_DIAL) renderVolume(context, instance);
}

function renderAll() {
  for (const [context, instance] of instances) render(context, instance);
}

/* Input */

let pendingTicks = 0;
let volumeBusy = false;

async function adjustVolume(context, ticks) {
  pendingTicks += ticks;
  if (volumeBusy) return;
  volumeBusy = true;
  try {
    while (pendingTicks !== 0) {
      const delta = pendingTicks * VOLUME_STEP;
      pendingTicks = 0;
      await sendCommand({ type: "adjust_volume", delta });
    }
  } catch {
    pendingTicks = 0;
    ws.sendJson({ event: "showAlert", context });
  } finally {
    volumeBusy = false;
  }
}

function parsePlaylistId(input) {
  const text = String(input || "").trim();
  const match = /[?&]list=([\w-]+)/.exec(text);
  if (match) return match[1];
  return /^[\w-]+$/.test(text) ? text : null;
}

async function runCommand(context, command, showOk) {
  try {
    await sendCommand(command);
    if (showOk) ws.sendJson({ event: "showOk", context });
  } catch {
    ws.sendJson({ event: "showAlert", context });
  }
}

function onKeyDown(action, context, payload) {
  if (action === ACTION_PLAY_PLAYLIST) {
    const { playlistId, shuffle } = payload.settings || {};
    const id = parsePlaylistId(playlistId);
    if (!id) {
      ws.sendJson({ event: "showAlert", context });
      return;
    }
    const command = { type: "play_playlist", playlist_id: id, shuffle: Boolean(shuffle) };
    runCommand(context, command, true);
    return;
  }

  const desired = payload.userDesiredState;
  if (payload.isInMultiAction && snapshot && desired === currentState(action)) return;

  const type = KEY_COMMANDS[action];
  if (type) runCommand(context, { type });
}

const ws = new MiniWebSocket(
  port,
  ({ event, action, context, payload = {} }) => {
    if (event === "willAppear") {
      const instance = {
        action,
        isEncoder: payload.controller === "Encoder",
        sent: {},
        playRenderKey: null,
      };
      instances.set(context, instance);
      render(context, instance);
    } else if (event === "willDisappear") {
      instances.delete(context);
    } else if (event === "keyDown") {
      onKeyDown(action, context, payload);
    } else if (event === "dialRotate") {
      adjustVolume(context, payload.ticks || 0);
    } else if (event === "dialDown" || event === "touchTap") {
      runCommand(context, { type: "toggle_mute" });
    }
  },
  () => {
    ws.sendJson({ event: registerEvent, uuid: pluginUUID });
    connectEvents();
  },
  () => process.exit(0)
);
