#!/usr/bin/env node
/**
 * e2e-cup-local.mjs — Chạy E2E đầy đủ "Lyra trong cốc" cục bộ trên 1 máy (không cần phần cứng Pi)
 * =================================================================================================
 * Chuỗi thật từ đầu tới cuối:
 *   liva-native-core (LIVA_CUP_ENABLE=1 + --features test-voice-hooks)
 *     <-- TLS 1.3 mTLS + ghép đôi SPAKE2 -->
 *   liva-cup-bridge (loopback HTTP/WS)
 *     <-- http://127.0.0.1:<port>/cup.html + ws://.../ws (subprotocol liva-cup-v1) -->
 *   Chromium headless (Playwright + fake mic WAV)
 *
 * Kiểm chứng tuần tự:
 *   1. Ghép đôi SPAKE2 thật (hỗ trợ `--corrupt-pair-code` cho đối chứng âm).
 *   2. Thu âm từ WAV giả lập qua nút Bấm để nói -> `MIC_IN` tới lõi.
 *   3. Lượt 1 trả `STATE`, `VISEME` (trước `SPEAKER_OUT`), `SPEAKER_OUT`, và `ACK_PLAYING` quay về lõi.
 *   4. Lượt 2 nói chen giữa lúc đang phát -> `SpeechSustained` -> `FLUSH(reason=barge_in)` cắt sạch lượt.
 *   5. `cup:unpair` từ dashboard -> ngắt phiên ngay, trang chuyển `reconnecting`/ngủ và không nối lại được.
 *
 * Dùng:
 *   node scripts/e2e-cup-local.mjs
 *   node scripts/e2e-cup-local.mjs --report-json /tmp/m32.json
 *   node scripts/e2e-cup-local.mjs --corrupt-pair-code
 */

import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { chromium } from 'playwright';

const ROOT = path.resolve(import.meta.dirname, '..');
const argv = process.argv.slice(2);
const readArg = (flag) => {
  const idx = argv.indexOf(flag);
  return idx >= 0 && idx + 1 < argv.length ? argv[idx + 1] : null;
};

const EXE = process.platform === 'win32' ? '.exe' : '';
const CORE_BIN = path.resolve(ROOT, readArg('--core-bin') || path.join('target', 'debug', `liva-native-core${EXE}`));
const BRIDGE_BIN = path.resolve(ROOT, readArg('--bridge-bin') || path.join('target', 'debug', `liva-cup-bridge${EXE}`));
const WEB_DIR = path.resolve(ROOT, readArg('--web-dir') || path.join('liva-ui', 'dist'));
const REPORT_JSON = readArg('--report-json') ? path.resolve(readArg('--report-json')) : null;
const CORRUPT_PAIR_CODE = argv.includes('--corrupt-pair-code');
const CHROME_BIN = readArg('--chrome-bin') || process.env.LIVA_E2E_CHROME_BIN || null;

function findCachedPlaywrightExecutable() {
  const roots = [];
  if (process.env.PLAYWRIGHT_BROWSERS_PATH && process.env.PLAYWRIGHT_BROWSERS_PATH !== '0') {
    roots.push(path.resolve(process.env.PLAYWRIGHT_BROWSERS_PATH));
  }
  if (process.platform === 'darwin') {
    roots.push(path.join(os.homedir(), 'Library', 'Caches', 'ms-playwright'));
  } else if (process.platform === 'win32') {
    const localAppData = process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local');
    roots.push(path.join(localAppData, 'ms-playwright'));
  } else {
    roots.push(path.join(process.env.XDG_CACHE_HOME || path.join(os.homedir(), '.cache'), 'ms-playwright'));
  }

  const exeCandidates = (dirName) => {
    if (dirName.startsWith('chromium_headless_shell-')) {
      return [
        path.join('chrome-headless-shell-mac-arm64', 'chrome-headless-shell'),
        path.join('chrome-headless-shell-mac-x64', 'chrome-headless-shell'),
        path.join('chrome-headless-shell-win64', 'chrome-headless-shell.exe'),
        path.join('chrome-headless-shell-linux', 'chrome-headless-shell'),
        path.join('chrome-linux', 'headless_shell'),
      ];
    }
    return [
      path.join('chrome-mac-arm64', 'Google Chrome for Testing.app', 'Contents', 'MacOS', 'Google Chrome for Testing'),
      path.join('chrome-mac', 'Chromium.app', 'Contents', 'MacOS', 'Chromium'),
      path.join('chrome-win64', 'chrome.exe'),
      path.join('chrome-win', 'chrome.exe'),
      path.join('chrome-linux', 'chrome'),
    ];
  };

  for (const root of roots) {
    if (!fs.existsSync(root)) continue;
    let entries;
    try {
      entries = fs.readdirSync(root, { withFileTypes: true });
    } catch {
      continue;
    }
    const dirs = entries
      .filter((d) => d.isDirectory() && /^(chromium_headless_shell|chromium)-\d+$/.test(d.name))
      .sort((a, b) => {
        const prefA = a.name.startsWith('chromium_headless_shell-') ? 1 : 0;
        const prefB = b.name.startsWith('chromium_headless_shell-') ? 1 : 0;
        if (prefA !== prefB) return prefB - prefA;
        const revA = Number.parseInt(a.name.split('-').pop() || '0', 10);
        const revB = Number.parseInt(b.name.split('-').pop() || '0', 10);
        return revB - revA;
      });
    for (const dir of dirs) {
      for (const rel of exeCandidates(dir.name)) {
        const full = path.join(root, dir.name, rel);
        if (fs.existsSync(full)) return full;
      }
    }
  }
  return null;
}

async function launchChromiumWithFallback(launchArgs) {
  if (CHROME_BIN) {
    return chromium.launch({
      headless: true,
      args: launchArgs,
      executablePath: path.resolve(CHROME_BIN),
    });
  }
  try {
    return await chromium.launch({ headless: true, args: launchArgs });
  } catch (primaryErr) {
    const msg = primaryErr instanceof Error ? primaryErr.message : String(primaryErr);
    if (!msg.includes("Executable doesn't exist")) {
      throw primaryErr;
    }
    const cachedExe = findCachedPlaywrightExecutable();
    if (cachedExe) {
      try {
        return await chromium.launch({ headless: true, args: launchArgs, executablePath: cachedExe });
      } catch {
        // Thử tiếp channel hệ thống bên dưới
      }
    }
    const channels = process.platform === 'win32' ? ['chrome', 'msedge'] : ['chrome'];
    for (const channel of channels) {
      try {
        return await chromium.launch({ headless: true, args: launchArgs, channel });
      } catch {
        // Thử channel tiếp theo
      }
    }
    throw primaryErr;
  }
}

const FRAME = {
  MIC_IN: 0x01,
  SPEAKER_OUT: 0x02,
  FLUSH: 0x03,
  ACK_PLAYING: 0x04,
  VISEME: 0x06,
  STATE: 0x20,
};

const FLUSH_REASONS = ['barge_in', 'user_stop', 'turn_superseded', 'error'];
const textDecoder = new TextDecoder('utf-8', { fatal: false });

function reserveLoopbackPort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      if (!addr || typeof addr === 'string') {
        srv.close();
        reject(new Error('Không cấp được cổng loopback'));
        return;
      }
      const { port } = addr;
      srv.close((err) => (err ? reject(err) : resolve(port)));
    });
  });
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function waitFor(fn, timeoutMs, label, intervalMs = 50) {
  const deadline = Date.now() + timeoutMs;
  let lastErr = null;
  while (Date.now() < deadline) {
    try {
      const val = await fn();
      if (val) return val;
    } catch (err) {
      lastErr = err;
    }
    await sleep(intervalMs);
  }
  const suffix = lastErr ? ` (lỗi cuối: ${lastErr instanceof Error ? lastErr.message : String(lastErr)})` : '';
  throw new Error(`Hết thời gian chờ (${timeoutMs} ms): ${label}${suffix}`);
}

/**
 * Sinh tệp WAV mono 16 kHz i16 (6.0 s):
 * - 0.00..0.25s: im lặng
 * - 0.25..0.80s: lượt 1 (peak ~0.48, nhiều hài âm + điều biên 5 Hz để WebAudio AEC không lọc nhầm)
 * - 0.80..2.20s: im lặng (1.40s chờ lõi STT/LLM/TTS + ACK_PLAYING hoàn tất lượt 1)
 * - 2.20..2.75s: lượt 2 (peak ~0.48)
 * - 2.75..3.15s: im lặng (0.40s kích SpeechEnd để lượt 2 vào TtsSpeaking kéo dài 12 mệnh đề ~1.8s)
 * - 3.15..4.10s: ngắt lời barge-in (peak ~0.78 -> kích SpeechSustained -> FLUSH)
 * - 4.10..6.00s: im lặng
 */
function generateFakeMicWav(wavPath) {
  const sampleRate = 16_000;
  const durationSec = 6.0;
  const totalSamples = Math.floor(sampleRate * durationSec);
  const pcm = Buffer.alloc(44 + totalSamples * 2);

  pcm.write('RIFF', 0);
  pcm.writeUInt32LE(36 + totalSamples * 2, 4);
  pcm.write('WAVE', 8);
  pcm.write('fmt ', 12);
  pcm.writeUInt32LE(16, 16);
  pcm.writeUInt16LE(1, 20);
  pcm.writeUInt16LE(1, 22);
  pcm.writeUInt32LE(sampleRate, 24);
  pcm.writeUInt32LE(sampleRate * 2, 28);
  pcm.writeUInt16LE(2, 32);
  pcm.writeUInt16LE(16, 34);
  pcm.write('data', 36);
  pcm.writeUInt32LE(totalSamples * 2, 40);

  const envelopeAt = (t) => {
    if (t >= 0.25 && t < 0.80) return 0.48;
    if (t >= 2.20 && t < 2.75) return 0.48;
    if (t >= 3.15 && t < 4.10) return 0.78;
    return 0;
  };

  const harmonics = [
    [150, 0.35],
    [300, 0.28],
    [450, 0.18],
    [600, 0.12],
    [900, 0.07],
  ];

  for (let i = 0; i < totalSamples; i += 1) {
    const t = i / sampleRate;
    const amp = envelopeAt(t);
    let val = 0;
    if (amp > 0) {
      const syllabic = 0.72 + 0.28 * Math.sin(2 * Math.PI * 5 * t);
      let carrier = 0;
      for (const [freq, weight] of harmonics) {
        carrier += weight * Math.sin(2 * Math.PI * freq * t);
      }
      val = Math.max(-0.98, Math.min(0.98, amp * syllabic * carrier));
    }
    const i16 = val < 0 ? Math.round(val * 32768) : Math.round(val * 32767);
    pcm.writeInt16LE(i16, 44 + i * 2);
  }

  fs.writeFileSync(wavPath, pcm);
}

/** Giải mã 12-byte header Body Link v1 (phải khớp `bodyLinkCodec.ts`). */
function decodeBodyLinkBinary(rawInput) {
  const buf = rawInput instanceof Uint8Array ? rawInput : new Uint8Array(rawInput);
  if (buf.byteLength < 12) return null;
  const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  if (buf[0] !== 1) return null;
  const frameType = buf[1];
  const seqId = view.getUint32(4, true);
  const payloadLen = view.getUint32(8, true);
  if (buf.byteLength < 12 + payloadLen) return null;
  const payload = buf.subarray(12, 12 + payloadLen);
  const pView = new DataView(payload.buffer, payload.byteOffset, payload.byteLength);

  if (frameType === FRAME.SPEAKER_OUT && payload.byteLength >= 14) {
    return {
      op: frameType,
      seqId,
      turnEpoch: pView.getUint32(0, true),
      chunkSeq: pView.getUint32(4, true),
      sampleRate: pView.getUint32(8, true),
      sampleCount: (payload.byteLength - 12) / 2,
    };
  }
  if (frameType === FRAME.FLUSH && payload.byteLength === 5) {
    return {
      op: frameType,
      seqId,
      minTurnEpoch: pView.getUint32(0, true),
      reason: FLUSH_REASONS[payload[4]] || `unknown_${payload[4]}`,
    };
  }
  if (frameType === FRAME.ACK_PLAYING && payload.byteLength === 8) {
    return {
      op: frameType,
      seqId,
      turnEpoch: pView.getUint32(0, true),
      playedSeqId: pView.getUint32(4, true),
    };
  }
  if (frameType === FRAME.VISEME) {
    const json = JSON.parse(textDecoder.decode(payload));
    return {
      op: frameType,
      seqId,
      turnEpoch: json.turn_epoch,
      baseSeqId: json.base_seq_id,
      cueCount: Array.isArray(json.visemes) ? json.visemes.length : 0,
    };
  }
  if (frameType === FRAME.STATE) {
    const json = JSON.parse(textDecoder.decode(payload));
    return {
      op: frameType,
      seqId,
      state: json.state,
      turnEpoch: json.turn_epoch,
      detail: json.detail ?? null,
    };
  }
  return { op: frameType, seqId, payloadLen };
}

function attachLineReader(stream, onLine) {
  let buf = '';
  stream.on('data', (chunk) => {
    buf += chunk.toString('utf8');
    let nl;
    while ((nl = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, nl).trim();
      buf = buf.slice(nl + 1);
      if (line) onLine(line);
    }
  });
}

async function stopChildGracefully(child, timeoutMs = 4000) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  try {
    child.stdin?.end();
  } catch {
    // Bỏ qua
  }
  child.kill('SIGTERM');
  const start = Date.now();
  while (child.exitCode === null && child.signalCode === null && Date.now() - start < timeoutMs) {
    await sleep(50);
  }
  if (child.exitCode === null && child.signalCode === null) {
    child.kill('SIGKILL');
  }
}

async function main() {
  for (const [label, target, isDir] of [
    ['liva-native-core binary', CORE_BIN, false],
    ['liva-cup-bridge binary', BRIDGE_BIN, false],
    ['liva-ui/dist directory', WEB_DIR, true],
  ]) {
    if (!fs.existsSync(target) || (isDir && !fs.statSync(target).isDirectory())) {
      throw new Error(`Thiếu ${label}: ${target}`);
    }
  }
  if (!fs.existsSync(path.join(WEB_DIR, 'cup.html'))) {
    throw new Error(`Không thấy cup.html trong ${WEB_DIR}`);
  }

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'liva-cup-e2e-'));
  const coreDataDir = path.join(tmpDir, 'core-data');
  const bridgeStateDir = path.join(tmpDir, 'bridge-state');
  const tokenFile = path.join(tmpDir, 'cup-session.token');
  const wavPath = path.join(tmpDir, 'fake-mic.wav');
  fs.mkdirSync(coreDataDir, { recursive: true });
  fs.mkdirSync(bridgeStateDir, { recursive: true });
  generateFakeMicWav(wavPath);

  let core = null;
  let bridge = null;
  let browser = null;
  let observerWs = null;
  const coreEvents = [];
  const coreStderrTail = [];
  const bridgeStderrTail = [];
  const observerControls = [];
  const observerFrames = [];

  try {
    const corePort = await reserveLoopbackPort();
    const bridgePort = await reserveLoopbackPort();

    core = spawn(CORE_BIN, ['--cup-e2e-dashboard'], {
      cwd: ROOT,
      stdio: ['pipe', 'pipe', 'pipe'],
      env: {
        ...process.env,
        LIVA_DATA_DIR: coreDataDir,
        LIVA_DB_IN_MEMORY: '1',
        LIVA_ENCRYPTION_KEY: '00000000000000000000000000000000',
        LIVA_CUP_ENABLE: '1',
        LIVA_CUP_BIND: `127.0.0.1:${corePort}`,
        LIVA_CUP_TEST_VOICE_HOOKS: '1',
        LIVA_CUP_TEST_TTS_DELAY_MS: '150',
        RUST_LOG: process.env.RUST_LOG || 'info',
      },
    });

    const pendingIpc = new Map();
    let ipcSeq = 0;
    attachLineReader(core.stdout, (line) => {
      let parsed;
      try {
        parsed = JSON.parse(line);
      } catch {
        return;
      }
      const resolver = pendingIpc.get(parsed?.id);
      if (resolver) {
        pendingIpc.delete(parsed.id);
        resolver(parsed);
      }
    });
    attachLineReader(core.stderr, (line) => {
      coreStderrTail.push(line);
      if (coreStderrTail.length > 80) coreStderrTail.shift();
      const marker = '[CUP_E2E_EVENT] ';
      const idx = line.indexOf(marker);
      if (idx >= 0) {
        try {
          const ev = JSON.parse(line.slice(idx + marker.length));
          ev.hostTs = performance.now();
          coreEvents.push(ev);
        } catch {
          // Bỏ qua dòng không hợp lệ
        }
      }
    });

    const callCoreIpc = (command, payload = {}, timeoutMs = 15_000) =>
      new Promise((resolve, reject) => {
        if (!core || core.exitCode !== null) {
          reject(new Error(`liva-native-core đã thoát sớm khi gọi ${command}`));
          return;
        }
        const id = `cup-e2e-${++ipcSeq}`;
        const timer = setTimeout(() => {
          pendingIpc.delete(id);
          reject(new Error(`Hết thời gian IPC lõi cho ${command}`));
        }, timeoutMs);
        pendingIpc.set(id, (resp) => {
          clearTimeout(timer);
          resolve(resp);
        });
        core.stdin.write(`${JSON.stringify({ id, command, payload })}\n`);
      });

    // 1. Chờ liva-native-core mở server Body Link
    await waitFor(async () => {
      const resp = await callCoreIpc('cup:status', {});
      if (resp.status !== 'ok') {
        throw new Error(`cup:status lỗi: ${resp.error || JSON.stringify(resp)}`);
      }
      return resp.data?.enabled === true && resp.data?.running === true ? resp.data : null;
    }, 20_000, 'liva-native-core Body Link listening');

    // 2. Khởi chạy liva-cup-bridge phục vụ liva-ui/dist + token
    bridge = spawn(
      BRIDGE_BIN,
      [
        '--ws-bind',
        `127.0.0.1:${bridgePort}`,
        '--state-dir',
        bridgeStateDir,
        '--web-dir',
        WEB_DIR,
        '--session-token-file',
        tokenFile,
        '--max-clients',
        '4',
        '--initial-backoff-ms',
        '300',
        '--max-backoff-ms',
        '1000',
      ],
      {
        cwd: ROOT,
        stdio: ['ignore', 'pipe', 'pipe'],
        env: { ...process.env, RUST_LOG: process.env.RUST_LOG || 'info' },
      },
    );
    attachLineReader(bridge.stderr, (line) => {
      bridgeStderrTail.push(line);
      if (bridgeStderrTail.length > 80) bridgeStderrTail.shift();
    });

    const sessionToken = await waitFor(() => {
      if (!fs.existsSync(tokenFile)) return null;
      const val = fs.readFileSync(tokenFile, 'utf8').trim();
      return val.length >= 16 ? val : null;
    }, 10_000, 'bridge session token file');

    await waitFor(async () => {
      const res = await fetch(`http://127.0.0.1:${bridgePort}/cup.html`);
      if (res.status !== 200) return false;
      const html = await res.text();
      return html.includes('name="liva-cup-token"');
    }, 10_000, 'bridge GET /cup.html 200');

    // 3. Mở Chrome headless với fake mic WAV
    const launchArgs = [
      '--use-fake-ui-for-media-stream',
      '--use-fake-device-for-media-stream',
      `--use-file-for-fake-audio-capture=${wavPath}`,
      '--autoplay-policy=no-user-gesture-required',
    ];
    browser = await launchChromiumWithFallback(launchArgs);
    const context = await browser.newContext({ viewport: { width: 430, height: 932 } });
    const page = await context.newPage();

    const pageErrors = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    await page.addInitScript(() => {
      const OrigWS = window.WebSocket;
      const spyRecords = [];
      const FRAME_NAMES = {
        0x01: 'mic_in',
        0x02: 'speaker_out',
        0x03: 'flush',
        0x04: 'ack_playing',
        0x06: 'viseme',
        0x20: 'state',
      };
      const FLUSH_MAP = ['barge_in', 'user_stop', 'turn_superseded', 'error'];
      const dec = new TextDecoder('utf-8', { fatal: false });
      window.__cupE2eFrames = spyRecords;

      function inspectBinary(dir, data) {
        const bytes = data instanceof ArrayBuffer ? new Uint8Array(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
        if (bytes.byteLength < 12 || bytes[0] !== 1) return;
        const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
        const op = bytes[1];
        const len = view.getUint32(8, true);
        if (bytes.byteLength < 12 + len) return;
        const payload = bytes.subarray(12, 12 + len);
        const pv = new DataView(payload.buffer, payload.byteOffset, payload.byteLength);
        const rec = { dir, opName: FRAME_NAMES[op] || `0x${op.toString(16)}`, ts: performance.now() };
        if (op === 0x02 && payload.byteLength >= 14) {
          rec.turnEpoch = pv.getUint32(0, true);
          rec.chunkSeq = pv.getUint32(4, true);
        } else if (op === 0x03 && payload.byteLength === 5) {
          rec.minTurnEpoch = pv.getUint32(0, true);
          rec.reason = FLUSH_MAP[payload[4]] || 'unknown';
        } else if (op === 0x04 && payload.byteLength === 8) {
          rec.turnEpoch = pv.getUint32(0, true);
          rec.playedSeqId = pv.getUint32(4, true);
        } else if (op === 0x06) {
          try {
            const j = JSON.parse(dec.decode(payload));
            rec.turnEpoch = j.turn_epoch;
          } catch {
            // Bỏ qua
          }
        } else if (op === 0x20) {
          try {
            const j = JSON.parse(dec.decode(payload));
            rec.state = j.state;
            rec.turnEpoch = j.turn_epoch;
          } catch {
            // Bỏ qua
          }
        }
        spyRecords.push(rec);
      }

      window.WebSocket = function SpyWebSocket(url, protocols) {
        const ws = protocols !== undefined ? new OrigWS(url, protocols) : new OrigWS(url);
        const origSend = ws.send.bind(ws);
        ws.send = function (payload) {
          if (payload instanceof ArrayBuffer || ArrayBuffer.isView(payload)) {
            inspectBinary('out', payload);
          }
          return origSend(payload);
        };
        ws.addEventListener('message', (ev) => {
          if (ev.data instanceof ArrayBuffer || ArrayBuffer.isView(ev.data)) {
            inspectBinary('in', ev.data);
          }
        });
        return ws;
      };
      window.WebSocket.prototype = OrigWS.prototype;
      window.WebSocket.CONNECTING = OrigWS.CONNECTING;
      window.WebSocket.OPEN = OrigWS.OPEN;
      window.WebSocket.CLOSING = OrigWS.CLOSING;
      window.WebSocket.CLOSED = OrigWS.CLOSED;
    });

    await page.goto(`http://127.0.0.1:${bridgePort}/cup.html`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('[data-testid="cup-status-bar"][data-paired="false"]', { timeout: 15_000 });

    // 4. Mở observer WS loopback (dùng cùng token hợp lệ, subprotocol Phương án A)
    observerWs = new globalThis.WebSocket(`ws://127.0.0.1:${bridgePort}/ws`, [
      'liva-cup-v1',
      `liva-token.${sessionToken}`,
    ]);
    observerWs.binaryType = 'arraybuffer';
    await new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error('Hết hạn mở observer WebSocket')), 5000);
      observerWs.addEventListener('open', () => {
        clearTimeout(t);
        resolve();
      });
      observerWs.addEventListener('error', () => {
        clearTimeout(t);
        reject(new Error('Lỗi kết nối observer WebSocket'));
      });
    });
    observerWs.addEventListener('message', (ev) => {
      if (typeof ev.data === 'string') {
        try {
          const obj = JSON.parse(ev.data);
          obj.hostTs = performance.now();
          observerControls.push(obj);
        } catch {
          // Bỏ qua
        }
      } else if (ev.data instanceof ArrayBuffer) {
        const dec = decodeBodyLinkBinary(ev.data);
        if (dec) {
          dec.hostTs = performance.now();
          observerFrames.push(dec);
        }
      }
    });

    // 5. Ghép đôi SPAKE2 thật
    const pairStartResp = await callCoreIpc('cup:pair_start', { host: '127.0.0.1' });
    if (pairStartResp.status !== 'ok' || !pairStartResp.data?.code) {
      throw new Error('cup:pair_start thất bại');
    }
    const realCode = String(pairStartResp.data.code);
    const submitCode = CORRUPT_PAIR_CODE ? (realCode === '000000' ? '999999' : '000000') : realCode;
    const tPairStart = performance.now();

    observerWs.send(
      JSON.stringify({
        type: 'pair_submit',
        host: '127.0.0.1',
        port: corePort,
        code: submitCode,
        server_fp: pairStartResp.data.serverFingerprint,
      }),
    );

    const pairingOutcome = await waitFor(
      () => observerControls.find((c) => c.type === 'pairing_result'),
      10_000,
      'SPAKE2 pairing_result',
    );
    if (!pairingOutcome.ok) {
      throw new Error(
        `SPAKE2 pairing bị từ chối (${pairingOutcome.error_code ?? 'ERR'}): ${pairingOutcome.message ?? 'không rõ'}`,
      );
    }

    await page.waitForSelector('[data-testid="cup-status-bar"][data-ui-state="connected"][data-paired="true"]', {
      timeout: 10_000,
    });
    const pairMs = Math.round((performance.now() - tPairStart) * 10) / 10;

    const pairedStatusResp = await callCoreIpc('cup:status', {});
    if (!pairedStatusResp.data?.connected || !pairedStatusResp.data?.activeDeviceId) {
      throw new Error(`cup:status chưa thấy thiết bị nối: ${JSON.stringify(pairedStatusResp.data)}`);
    }

    // 6. Bấm nút nói trên cup.html -> kích fake mic WAV
    const talkBtn = page.locator('[data-testid="cup-talk-button"]');
    const tTalkClick = performance.now();
    await talkBtn.click();
    await waitFor(
      async () => (await talkBtn.getAttribute('data-mic-mode')) === 'talking',
      3000,
      'cup-talk-button chuyển sang talking',
    );

    // 7. Chờ lõi nhận MIC_IN + chạy hết Turn 1 + nhận ACK_PLAYING
    const firstMicCore = await waitFor(
      () => coreEvents.find((e) => e.event === 'mic_in_received' && e.rms >= 0.05),
      8_000,
      'core nhận MIC_IN (rms >= 0.05)',
    );
    const micToFirstCoreRxMs = Math.round((firstMicCore.hostTs - tTalkClick) * 10) / 10;

    const firstVadEnd = await waitFor(
      () => coreEvents.find((e) => e.event === 'vad_speech_end'),
      8_000,
      'core vad_speech_end Turn 1',
    );

    const turn1AckCore = await waitFor(
      () => coreEvents.find((e) => e.event === 'ack_playing' && e.accepted === true),
      10_000,
      'core nhận ACK_PLAYING hợp lệ Turn 1',
    );

    const framesAfterT1 = await page.evaluate(() => window.__cupE2eFrames || []);
    const pageMicInCount = framesAfterT1.filter((f) => f.dir === 'out' && f.opName === 'mic_in').length;
    const pageAckCount = framesAfterT1.filter((f) => f.dir === 'out' && f.opName === 'ack_playing').length;
    if (pageMicInCount === 0) throw new Error('cup.html không phát khung MIC_IN nào');
    if (pageAckCount === 0) throw new Error('cup.html không gửi ACK_PLAYING nào');

    const turn1Epoch = turn1AckCore.turn_epoch;
    const t1VisemeIdx = observerFrames.findIndex((f) => f.op === FRAME.VISEME && f.turnEpoch === turn1Epoch);
    const t1SpkIdx = observerFrames.findIndex((f) => f.op === FRAME.SPEAKER_OUT && f.turnEpoch === turn1Epoch);
    if (t1VisemeIdx < 0 || t1SpkIdx < 0) {
      throw new Error(`Thiếu VISEME/SPEAKER_OUT ở Turn 1 (epoch=${turn1Epoch})`);
    }
    if (t1VisemeIdx >= t1SpkIdx) {
      throw new Error(`VISEME (${t1VisemeIdx}) không đến trước SPEAKER_OUT (${t1SpkIdx})`);
    }

    const firstT1Spk = observerFrames[t1SpkIdx];
    if (firstT1Spk.chunkSeq !== 0) {
      throw new Error(`SPEAKER_OUT chunk đầu tiên phải có chunk_seq=0, nhận ${firstT1Spk.chunkSeq}`);
    }
    await waitFor(
      () => observerFrames.some((f) => f.op === FRAME.STATE && f.state === 'idle' && f.hostTs >= firstT1Spk.hostTs),
      5_000,
      'Turn 1 STATE idle sau SPEAKER_OUT',
    );

    const t1States = new Set(
      observerFrames.filter((f) => f.op === FRAME.STATE).map((f) => f.state),
    );
    for (const needed of ['listening', 'thinking', 'speaking', 'idle']) {
      if (!t1States.has(needed)) {
        throw new Error(`Thiếu STATE '${needed}' ở Turn 1: ${[...t1States].join(',')}`);
      }
    }

    const vadEndToVisemeMs = Math.round((observerFrames[t1VisemeIdx].hostTs - firstVadEnd.hostTs) * 10) / 10;
    const vadEndToSpeakerMs = Math.round((firstT1Spk.hostTs - firstVadEnd.hostTs) * 10) / 10;
    const speakerToAckCoreMs = Math.round((turn1AckCore.hostTs - firstT1Spk.hostTs) * 10) / 10;

    // 8. Turn 2 + Barge-in FLUSH
    const firstT2Spk = await waitFor(
      () => observerFrames.find((f) => f.op === FRAME.SPEAKER_OUT && f.turnEpoch > turn1Epoch),
      10_000,
      'Turn 2 SPEAKER_OUT bắt đầu phát',
    );
    const turn2Epoch = firstT2Spk.turnEpoch;

    const flushFrameObs = await waitFor(
      () =>
        observerFrames.find(
          (f) => f.op === FRAME.FLUSH && f.reason === 'barge_in' && f.minTurnEpoch > turn2Epoch,
        ),
      10_000,
      'FLUSH barge_in ở Turn 2',
    );
    await waitFor(async () => {
      const cur = await page.evaluate(() => window.__cupE2eFrames || []);
      return cur.some((f) => f.dir === 'in' && f.opName === 'flush' && f.reason === 'barge_in');
    }, 5_000, 'cup.html nhận FLUSH barge_in');

    const sustainedCore = [...coreEvents]
      .reverse()
      .find((e) => e.event === 'vad_speech_sustained' && e.hostTs <= flushFrameObs.hostTs + 50);
    const bargeInToFlushMs = sustainedCore
      ? Math.round((flushFrameObs.hostTs - sustainedCore.hostTs) * 10) / 10
      : null;

    await sleep(450);
    const leakedAfterFlush = observerFrames.filter(
      (f) =>
        f.hostTs > flushFrameObs.hostTs + 20 &&
        (f.op === FRAME.SPEAKER_OUT || f.op === FRAME.VISEME) &&
        f.turnEpoch <= turn2Epoch,
    );
    if (leakedAfterFlush.length > 0) {
      throw new Error(`Rò ${leakedAfterFlush.length} khung epoch <= ${turn2Epoch} sau FLUSH`);
    }
    const turn2SpkChunks = observerFrames.filter(
      (f) => f.op === FRAME.SPEAKER_OUT && f.turnEpoch === turn2Epoch,
    ).length;
    if (turn2SpkChunks >= 24) {
      throw new Error(`FLUSH không cắt Turn 2 đủ sớm (turn2SpkChunks=${turn2SpkChunks})`);
    }

    // Dừng nói trước khi test unpair
    if ((await talkBtn.getAttribute('data-mic-mode')) === 'talking') {
      await talkBtn.click();
    }

    // 9. cup:unpair ngắt kết nối và chặn nối lại
    const tUnpairStart = performance.now();
    const unpairResp = await callCoreIpc('cup:unpair', { all: true });
    if (unpairResp.status !== 'ok' || unpairResp.data?.unpaired !== true || unpairResp.data?.disconnectedActive !== true) {
      throw new Error(`cup:unpair không ngắt phiên hoạt động: ${JSON.stringify(unpairResp)}`);
    }

    await page.waitForSelector(
      '[data-testid="cup-status-bar"][data-sleeping="true"][data-ui-state="reconnecting"]',
      { timeout: 8_000 },
    );
    const unpairStatus1 = await callCoreIpc('cup:status', {});
    if (unpairStatus1.data?.connected !== false || (unpairStatus1.data?.pairedDevices?.length ?? 1) !== 0) {
      throw new Error(`cup:status sau unpair vẫn chưa sạch: ${JSON.stringify(unpairStatus1.data)}`);
    }
    const unpairToDisconnectMs = Math.round((performance.now() - tUnpairStart) * 10) / 10;

    // Chờ vượt qua backoff tối đa của bridge (1000 ms) để chắc chắn không tự nối lại được
    await sleep(1100);
    const unpairStatus2 = await callCoreIpc('cup:status', {});
    if (unpairStatus2.data?.connected !== false) {
      throw new Error(`Cốc đã gỡ ghép đôi vẫn nối lại được: ${JSON.stringify(unpairStatus2.data)}`);
    }

    if (pageErrors.length > 0) {
      throw new Error(`Lỗi runtime chưa bắt trên cup.html: ${pageErrors.join('; ')}`);
    }

    const report = {
      status: 'PASS',
      platform: `${process.platform}-${process.arch}`,
      turn1Epoch,
      turn2Epoch,
      counts: {
        pageMicInFrames: pageMicInCount,
        pageAckPlayingFrames: pageAckCount,
        turn1SpeakerChunks: observerFrames.filter((f) => f.op === FRAME.SPEAKER_OUT && f.turnEpoch === turn1Epoch).length,
        turn2SpeakerChunksBeforeFlush: turn2SpkChunks,
        leakedAfterFlush: leakedAfterFlush.length,
      },
      latenciesMs: {
        spake2PairMs: pairMs,
        micClickToFirstCoreRxMs: micToFirstCoreRxMs,
        vadEndToVisemeMs,
        vadEndToFirstSpeakerMs: vadEndToSpeakerMs,
        firstSpeakerToCoreAckMs: speakerToAckCoreMs,
        bargeInSustainedToFlushMs: bargeInToFlushMs,
        unpairToSleepDisconnectMs: unpairToDisconnectMs,
      },
    };

    if (REPORT_JSON) {
      fs.writeFileSync(REPORT_JSON, `${JSON.stringify(report, null, 2)}\n`, 'utf8');
    }
    console.log(JSON.stringify(report, null, 2));
  } catch (err) {
    console.error(`[CUP_E2E_LOCAL FAIL] ${err instanceof Error ? err.stack || err.message : String(err)}`);
    if (coreStderrTail.length > 0) {
      console.error('--- liva-native-core stderr tail ---\n' + coreStderrTail.slice(-25).join('\n'));
    }
    if (bridgeStderrTail.length > 0) {
      console.error('--- liva-cup-bridge stderr tail ---\n' + bridgeStderrTail.slice(-25).join('\n'));
    }
    process.exitCode = 1;
  } finally {
    try {
      observerWs?.close();
    } catch {
      // Bỏ qua
    }
    if (browser) {
      await browser.close().catch(() => {});
    }
    await stopChildGracefully(bridge);
    await stopChildGracefully(core);
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

await main();
