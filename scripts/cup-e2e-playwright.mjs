#!/usr/bin/env node
/**
 * cup-e2e-playwright.mjs — Kiểm thử E2E trang cốc `cup.html` bằng Playwright (K16)
 * ================================================================================
 * Chạy 1 lệnh từ checkout sạch (`npm run test:cup-e2e`), tự dựng `liva-ui/dist`,
 * `liva-sim` và `liva-cup-bridge` nếu chưa có (không tự cài Playwright), rồi kiểm
 * trực tiếp trên trình duyệt Chromium thật (headless) chuỗi:
 *   `liva-sim (--tls --pair)` <-- TLS 1.3 mTLS + SPAKE2 --> `liva-cup-bridge` <-- HTTP/WS --> `cup.html`
 *
 * Ba trạng thái hiển thị bắt buộc được kiểm trên DOM thật của `cup.html`:
 *   1. Đang nghe (`listening`): gửi 1 khung `MIC_IN` Body Link v1 -> `liva-sim` phát `STATE: listening`
 *      -> kiểm `[data-testid="cup-listening-indicator"]` ("Đang nghe") hiển thị.
 *   2. Đang nói (`speaking`): gửi tiếp 2 khung `MIC_IN` (đủ ngưỡng `mic_trigger_frames = 3`) ->
 *      `liva-sim` phát `STATE: thinking` -> `STATE: speaking` + `VISEME` + `SPEAKER_OUT`
 *      -> kiểm `[data-testid="cup-speaking-indicator"]` ("Đang nói") hiển thị và về `idle` khi xong.
 *   3. Mic tắt (`mic muted`): nhấn giữ nút nói `[data-testid="cup-talk-button"]` >= 650 ms
 *      -> kiểm `[data-testid="cup-mic-muted-banner"]` ("Mic đang tắt") hiển thị, sau đó bấm ngắn để mở lại.
 */

import { execFileSync, spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const LOOPBACK_HOST = '127.0.0.1';
const DEFAULT_BRIDGE_PORT = 9444;
const DEFAULT_TIMEOUT_MS = 30_000;
const HOLD_TO_MUTE_TEST_MS = 780;
const WS_GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';
const WS_SUBPROTOCOL = 'liva-cup-v1';
const WS_TOKEN_PREFIX = 'liva-token.';
const PROTOCOL_VERSION_MAJOR = 1;
const FRAME_TYPE_MIC_IN = 0x01;
const HEADER_BYTES = 12;

// eslint-disable-next-line no-control-regex
const ANSI_ESCAPE_RE = /\x1B\[[0-9;]*[A-Za-z]/g;

export function stripAnsi(text) {
  return String(text).replace(ANSI_ESCAPE_RE, '');
}

function parsePort(raw, flagName, allowZero = false) {
  if (!/^\d+$/.test(String(raw))) {
    throw new Error(`${flagName} phải là số cổng hợp lệ (nhận '${raw}')`);
  }
  const port = Number(raw);
  const min = allowZero ? 0 : 1;
  if (!Number.isInteger(port) || port < min || port > 65535) {
    throw new Error(`${flagName} phải nằm trong ${min}..65535 (nhận '${raw}')`);
  }
  return port;
}

export function parseArgs(argv, rootDir = ROOT) {
  const opts = {
    help: false,
    bridgePort: DEFAULT_BRIDGE_PORT,
    simPort: 0,
    release: false,
    rebuild: false,
    skipBuild: false,
    timeoutMs: DEFAULT_TIMEOUT_MS,
    simBin: null,
    bridgeBin: null,
    webDir: path.join(rootDir, 'liva-ui', 'dist'),
    screenshotDir: null,
    headed: false,
  };

  const readVal = (idx, flag) => {
    const val = argv[idx + 1];
    if (val === undefined || val.startsWith('--')) {
      throw new Error(`Thiếu giá trị cho ${flag}`);
    }
    return val;
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') {
      opts.help = true;
    } else if (arg === '--release') {
      opts.release = true;
    } else if (arg === '--rebuild') {
      opts.rebuild = true;
    } else if (arg === '--skip-build') {
      opts.skipBuild = true;
    } else if (arg === '--headed') {
      opts.headed = true;
    } else if (arg === '--bridge-port') {
      opts.bridgePort = parsePort(readVal(i, arg), arg, false);
      i += 1;
    } else if (arg.startsWith('--bridge-port=')) {
      opts.bridgePort = parsePort(arg.slice('--bridge-port='.length), '--bridge-port', false);
    } else if (arg === '--sim-port') {
      opts.simPort = parsePort(readVal(i, arg), arg, true);
      i += 1;
    } else if (arg.startsWith('--sim-port=')) {
      opts.simPort = parsePort(arg.slice('--sim-port='.length), '--sim-port', true);
    } else if (arg === '--timeout-ms') {
      const raw = readVal(i, arg);
      if (!/^\d+$/.test(raw) || Number(raw) < 3000 || Number(raw) > 180_000) {
        throw new Error(`--timeout-ms phải nằm trong 3000..180000 (nhận '${raw}')`);
      }
      opts.timeoutMs = Number(raw);
      i += 1;
    } else if (arg.startsWith('--timeout-ms=')) {
      const raw = arg.slice('--timeout-ms='.length);
      if (!/^\d+$/.test(raw) || Number(raw) < 3000 || Number(raw) > 180_000) {
        throw new Error(`--timeout-ms phải nằm trong 3000..180000 (nhận '${raw}')`);
      }
      opts.timeoutMs = Number(raw);
    } else if (arg === '--sim-bin') {
      opts.simBin = path.resolve(readVal(i, arg));
      i += 1;
    } else if (arg.startsWith('--sim-bin=')) {
      opts.simBin = path.resolve(arg.slice('--sim-bin='.length));
    } else if (arg === '--bridge-bin') {
      opts.bridgeBin = path.resolve(readVal(i, arg));
      i += 1;
    } else if (arg.startsWith('--bridge-bin=')) {
      opts.bridgeBin = path.resolve(arg.slice('--bridge-bin='.length));
    } else if (arg === '--web-dir') {
      opts.webDir = path.resolve(readVal(i, arg));
      i += 1;
    } else if (arg.startsWith('--web-dir=')) {
      opts.webDir = path.resolve(arg.slice('--web-dir='.length));
    } else if (arg === '--screenshot-dir') {
      opts.screenshotDir = path.resolve(readVal(i, arg));
      i += 1;
    } else if (arg.startsWith('--screenshot-dir=')) {
      opts.screenshotDir = path.resolve(arg.slice('--screenshot-dir='.length));
    } else {
      throw new Error(`Tham số không hỗ trợ: ${arg}`);
    }
  }

  return opts;
}

export function printHelp() {
  console.log(`Sử dụng: npm run test:cup-e2e -- [tuỳ chọn]

Tuỳ chọn:
  --bridge-port <port>      Cổng loopback cho liva-cup-bridge (mặc định: 9444)
  --sim-port <port>         Cổng loopback cho liva-sim (mặc định: 0 = tự chọn)
  --skip-build              Không chạy build UI/Rust (dùng sẵn dist & binary)
  --rebuild                 Ép build lại UI và binary Rust
  --release                 Dùng profile release cho binary Rust
  --sim-bin <path>          Đường dẫn binary liva-sim có sẵn
  --bridge-bin <path>       Đường dẫn binary liva-cup-bridge có sẵn
  --web-dir <path>          Thư mục chứa cup.html đã build (mặc định: liva-ui/dist)
  --screenshot-dir <path>   Lưu ảnh chụp 3 trạng thái (đang nghe / đang nói / mic tắt)
  --timeout-ms <ms>         Thời gian chờ mỗi bước (3000..180000, mặc định: 30000)
  --headed                  Mở trình duyệt có cửa sổ để quan sát trực tiếp
  --help, -h                Hiện hướng dẫn này`);
}

/** Mã hoá khung Body Link v1 `MIC_IN` (12 byte header Little-Endian + u64 timestamp + PCM16 LE). */
export function encodeMicInFrame(seqId, samples, timestampMs = BigInt(Date.now())) {
  if (!Array.isArray(samples) && !(samples instanceof Int16Array)) {
    throw new Error('samples phải là mảng số nguyên hoặc Int16Array');
  }
  if (samples.length === 0) {
    throw new Error('MIC_IN cần ít nhất 1 mẫu PCM16');
  }
  const payloadLen = 8 + samples.length * 2;
  const buf = Buffer.alloc(HEADER_BYTES + payloadLen);
  buf[0] = PROTOCOL_VERSION_MAJOR;
  buf[1] = FRAME_TYPE_MIC_IN;
  buf.writeUInt16LE(0, 2); // flags = 0
  buf.writeUInt32LE(seqId >>> 0, 4);
  buf.writeUInt32LE(payloadLen >>> 0, 8);
  buf.writeBigUInt64LE(BigInt(timestampMs), HEADER_BYTES);
  for (let i = 0; i < samples.length; i += 1) {
    const clamped = Math.max(-32768, Math.min(32767, Math.trunc(samples[i])));
    buf.writeInt16LE(clamped, HEADER_BYTES + 8 + i * 2);
  }
  return buf;
}

/** Tạo một khung PCM16 20 ms (320 mẫu ở 16 kHz) có sóng sin nhẹ để kích hoạt `liva-sim`. */
export function makeTestSpeechSamples(sampleCount = 320, amplitude = 2400) {
  const samples = new Int16Array(sampleCount);
  for (let i = 0; i < sampleCount; i += 1) {
    samples[i] = Math.round(Math.sin((2 * Math.PI * 440 * i) / 16000) * amplitude);
  }
  return samples;
}

/** Trích xuất session token từ `<meta name="liva-cup-token" content="...">` trong HTML do bridge phục vụ. */
export function extractSessionToken(html) {
  const match =
    String(html).match(/<meta\s+name=["']liva-cup-token["']\s+content=["']([^"']+)["']/i) ??
    String(html).match(/<meta\s+content=["']([^"']+)["']\s+name=["']liva-cup-token["']/i);
  if (!match || !match[1]?.trim()) {
    throw new Error('Không tìm thấy token trong <meta name="liva-cup-token">');
  }
  return match[1].trim();
}

/** Phân tích log của `liva-sim --tls --pair` để lấy cổng thật và mã PIN 6 số. */
export function parseSimOutput(text) {
  const clean = stripAnsi(text);
  const addrMatch = clean.match(/addr=(127\.0\.0\.1:\d+)/) ?? clean.match(/(127\.0\.0\.1:\d+)/);
  const pinMatch =
    clean.match(/pairing_code=(?:"?)(\d{3})-?(\d{3})(?:"?)/i) ??
    clean.match(/[?&]code=(\d{3})-?(\d{3})(?:&|\s|$)/i) ??
    clean.match(/pin=(?:"?)(\d{3})-?(\d{3})(?:"?)/i) ??
    clean.match(/PIN(?:\s*ghép\s*đôi)?\s*[:=]\s*(\d{3})-?(\d{3})/i);
  return {
    addr: addrMatch ? addrMatch[1] : null,
    pin: pinMatch ? `${pinMatch[1]}${pinMatch[2]}` : null,
  };
}

/** Tìm binary Chromium có sẵn (ưu tiên biến môi trường, rồi bản Playwright mặc định, rồi cache/hệ thống). */
export function resolveChromiumExecutable({
  env = process.env,
  platform = process.platform,
  homeDir = os.homedir(),
  playwrightExecutablePath = null,
  existsSync = fs.existsSync,
  readdirSync = fs.readdirSync,
} = {}) {
  const envPath = env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH?.trim();
  if (envPath) {
    if (!existsSync(envPath)) {
      throw new Error(`PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH không tồn tại: ${envPath}`);
    }
    return envPath;
  }

  if (playwrightExecutablePath && existsSync(playwrightExecutablePath)) {
    return playwrightExecutablePath;
  }

  const pathApi = platform === 'win32' ? path.win32 : path.posix;
  const cacheRoots = [];
  if (env.PLAYWRIGHT_BROWSERS_PATH && env.PLAYWRIGHT_BROWSERS_PATH !== '0') {
    cacheRoots.push(env.PLAYWRIGHT_BROWSERS_PATH);
  }
  if (platform === 'darwin') {
    cacheRoots.push(pathApi.join(homeDir, 'Library', 'Caches', 'ms-playwright'));
  } else if (platform === 'win32') {
    if (env.LOCALAPPDATA) {
      cacheRoots.push(pathApi.join(env.LOCALAPPDATA, 'ms-playwright'));
    }
    cacheRoots.push(pathApi.join(homeDir, 'AppData', 'Local', 'ms-playwright'));
  } else {
    cacheRoots.push(pathApi.join(homeDir, '.cache', 'ms-playwright'));
  }

  for (const root of cacheRoots) {
    if (!existsSync(root)) continue;
    let entries;
    try {
      entries = readdirSync(root).sort().reverse();
    } catch {
      continue;
    }
    for (const entry of entries) {
      if (!entry.startsWith('chromium')) continue;
      const base = pathApi.join(root, entry);
      const relCandidates =
        platform === 'darwin'
          ? [
              pathApi.join('chrome-mac-arm64', 'Google Chrome for Testing.app', 'Contents', 'MacOS', 'Google Chrome for Testing'),
              pathApi.join('chrome-mac', 'Chromium.app', 'Contents', 'MacOS', 'Chromium'),
              pathApi.join('chrome-headless-shell-mac-arm64', 'chrome-headless-shell'),
              pathApi.join('chrome-headless-shell-mac', 'chrome-headless-shell'),
            ]
          : platform === 'win32'
            ? [
                pathApi.join('chrome-win', 'chrome.exe'),
                pathApi.join('chrome-win64', 'chrome.exe'),
                pathApi.join('chrome-headless-shell-win64', 'chrome-headless-shell.exe'),
              ]
            : [
                pathApi.join('chrome-linux', 'chrome'),
                pathApi.join('chrome-linux64', 'chrome'),
                pathApi.join('chrome-headless-shell-linux64', 'chrome-headless-shell'),
              ];
      for (const rel of relCandidates) {
        const full = pathApi.join(base, rel);
        if (existsSync(full)) {
          return full;
        }
      }
    }
  }

  const systemCandidates =
    platform === 'darwin'
      ? [
          '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
          '/Applications/Chromium.app/Contents/MacOS/Chromium',
          '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
        ]
      : platform === 'win32'
        ? [
            'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
            'C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe',
            'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
            'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
          ]
        : [
            '/usr/bin/google-chrome',
            '/usr/bin/chromium',
            '/usr/bin/chromium-browser',
            '/snap/bin/chromium',
          ];

  for (const candidate of systemCandidates) {
    if (existsSync(candidate)) {
      return candidate;
    }
  }

  return null;
}

function binaryExt() {
  return process.platform === 'win32' ? '.exe' : '';
}

function findFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, LOOPBACK_HOST, () => {
      const address = srv.address();
      if (!address || typeof address === 'string') {
        srv.close(() => reject(new Error('Không lấy được cổng trống trên 127.0.0.1')));
        return;
      }
      const { port } = address;
      srv.close((err) => (err ? reject(err) : resolve(port)));
    });
  });
}

function checkPortAvailable(port) {
  return new Promise((resolve) => {
    const srv = net.createServer();
    srv.once('error', () => resolve(false));
    srv.once('listening', () => {
      srv.close(() => resolve(true));
    });
    srv.listen(port, LOOPBACK_HOST);
  });
}

function resolveCargoBinary(crateRelDir, binName, release, explicitPath) {
  if (explicitPath) return explicitPath;
  const profile = release ? 'release' : 'debug';
  const ext = binaryExt();
  const candidates = [];
  if (process.env.CARGO_TARGET_DIR) {
    candidates.push(path.join(process.env.CARGO_TARGET_DIR, profile, `${binName}${ext}`));
  }
  candidates.push(path.join(ROOT, crateRelDir, 'target', profile, `${binName}${ext}`));
  candidates.push(path.join(ROOT, 'target', profile, `${binName}${ext}`));
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return candidates[0];
}

function runSyncCommand(cmd, args, label) {
  console.log(`[cup-e2e] ${label}: ${cmd} ${args.join(' ')}`);
  const env = {
    ...process.env,
    CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS || '2',
    NO_PROXY: '127.0.0.1,localhost',
    no_proxy: '127.0.0.1,localhost',
  };
  if (process.env.CURL_CA_BUNDLE && !env.CARGO_HTTP_CAINFO) {
    env.CARGO_HTTP_CAINFO = process.env.CURL_CA_BUNDLE;
  } else if (process.env.SSL_CERT_FILE && !env.CARGO_HTTP_CAINFO) {
    env.CARGO_HTTP_CAINFO = process.env.SSL_CERT_FILE;
  }
  execFileSync(cmd, args, {
    cwd: ROOT,
    env,
    stdio: 'inherit',
    shell: process.platform === 'win32' && cmd.endsWith('.cmd'),
  });
}

function ensureBuiltArtifacts(opts) {
  const cupHtmlPath = path.join(opts.webDir, 'cup.html');
  let simBin = resolveCargoBinary('crates/liva-body-sim', 'liva-sim', opts.release, opts.simBin);
  let bridgeBin = resolveCargoBinary('crates/liva-cup-bridge', 'liva-cup-bridge', opts.release, opts.bridgeBin);

  if (!opts.skipBuild) {
    if (opts.rebuild || !fs.existsSync(cupHtmlPath)) {
      const npmCmd = process.platform === 'win32' ? 'npm.cmd' : 'npm';
      runSyncCommand(npmCmd, ['run', 'build', '-w', 'liva-ui'], 'Dựng liva-ui/dist');
    }

    const releaseFlag = opts.release ? ['--release'] : [];
    if (!opts.simBin && (opts.rebuild || !fs.existsSync(simBin))) {
      runSyncCommand(
        'cargo',
        ['build', '--manifest-path', 'crates/liva-body-sim/Cargo.toml', '--bin', 'liva-sim', '-j', '2', ...releaseFlag],
        'Biên dịch liva-sim',
      );
      simBin = resolveCargoBinary('crates/liva-body-sim', 'liva-sim', opts.release, null);
    }

    if (!opts.bridgeBin && (opts.rebuild || !fs.existsSync(bridgeBin))) {
      runSyncCommand(
        'cargo',
        ['build', '--manifest-path', 'crates/liva-cup-bridge/Cargo.toml', '--bin', 'liva-cup-bridge', '-j', '2', ...releaseFlag],
        'Biên dịch liva-cup-bridge',
      );
      bridgeBin = resolveCargoBinary('crates/liva-cup-bridge', 'liva-cup-bridge', opts.release, null);
    }
  }

  if (!fs.existsSync(cupHtmlPath)) {
    throw new Error(`Không tìm thấy ${cupHtmlPath}. Hãy bỏ --skip-build hoặc chạy 'npm run build -w liva-ui'.`);
  }
  if (!fs.existsSync(simBin)) {
    throw new Error(`Không tìm thấy binary liva-sim tại ${simBin}.`);
  }
  if (!fs.existsSync(bridgeBin)) {
    throw new Error(`Không tìm thấy binary liva-cup-bridge tại ${bridgeBin}.`);
  }
  return { simBin, bridgeBin, cupHtmlPath };
}

function binarySupportsFlag(binPath, flag) {
  try {
    const out = execFileSync(binPath, ['--help'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
    return out.includes(flag);
  } catch (err) {
    const combined = `${err.stdout ?? ''}\n${err.stderr ?? ''}`;
    return combined.includes(flag);
  }
}

function httpGetText(url, timeoutMs = 5000) {
  return new Promise((resolve, reject) => {
    const req = http.get(url, { timeout: timeoutMs }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const body = Buffer.concat(chunks).toString('utf8');
        if (res.statusCode && res.statusCode >= 200 && res.statusCode < 300) {
          resolve(body);
        } else {
          reject(new Error(`HTTP ${res.statusCode} từ ${url}: ${body.slice(0, 200)}`));
        }
      });
    });
    req.on('timeout', () => req.destroy(new Error(`Hết thời gian chờ HTTP ${url}`)));
    req.on('error', reject);
  });
}

async function waitForCupHtml(bridgePort, timeoutMs) {
  const url = `http://${LOOPBACK_HOST}:${bridgePort}/cup.html`;
  const deadline = Date.now() + timeoutMs;
  let lastErr = null;
  while (Date.now() < deadline) {
    try {
      return await httpGetText(url, 2000);
    } catch (err) {
      lastErr = err;
      await new Promise((r) => setTimeout(r, 150));
    }
  }
  throw new Error(`liva-cup-bridge không phản hồi ${url}: ${lastErr?.message ?? 'timeout'}`);
}

function buildClientWsFrame(opcode, payloadBuf) {
  const payload = Buffer.isBuffer(payloadBuf) ? payloadBuf : Buffer.from(payloadBuf);
  const len = payload.length;
  let header;
  if (len < 126) {
    header = Buffer.alloc(2);
    header[0] = 0x80 | (opcode & 0x0f);
    header[1] = 0x80 | len;
  } else if (len < 65536) {
    header = Buffer.alloc(4);
    header[0] = 0x80 | (opcode & 0x0f);
    header[1] = 0x80 | 126;
    header.writeUInt16BE(len, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x80 | (opcode & 0x0f);
    header[1] = 0x80 | 127;
    header.writeBigUInt64BE(BigInt(len), 2);
  }
  const mask = crypto.randomBytes(4);
  const masked = Buffer.alloc(len);
  for (let i = 0; i < len; i += 1) {
    masked[i] = payload[i] ^ mask[i & 3];
  }
  return Buffer.concat([header, mask, masked]);
}

/** Kết nối WebSocket loopback nhẹ (RFC 6455) để ghép đôi SPAKE2 và gửi khung nhị phân `MIC_IN`. */
function connectLoopbackWs(port, token, timeoutMs) {
  return new Promise((resolve, reject) => {
    const key = crypto.randomBytes(16).toString('base64');
    const expectedAccept = crypto
      .createHash('sha1')
      .update(key + WS_GUID)
      .digest('base64');
    const socket = net.createConnection({ host: LOOPBACK_HOST, port });
    let handshakeDone = false;
    let rawBuf = Buffer.alloc(0);
    const textMessages = [];
    const textWaiters = [];

    const timer = setTimeout(() => {
      if (!handshakeDone) {
        socket.destroy();
        reject(new Error(`Hết thời gian bắt tay WebSocket ws://${LOOPBACK_HOST}:${port}/ws`));
      }
    }, timeoutMs);

    function flushWaiters(msg) {
      for (let i = textWaiters.length - 1; i >= 0; i -= 1) {
        const w = textWaiters[i];
        if (w.predicate(msg)) {
          clearTimeout(w.timer);
          textWaiters.splice(i, 1);
          w.resolve(msg);
        }
      }
    }

    function parseFrames() {
      while (rawBuf.length >= 2) {
        const opcode = rawBuf[0] & 0x0f;
        const masked = (rawBuf[1] & 0x80) !== 0;
        let payloadLen = rawBuf[1] & 0x7f;
        let offset = 2;
        if (payloadLen === 126) {
          if (rawBuf.length < 4) return;
          payloadLen = rawBuf.readUInt16BE(2);
          offset = 4;
        } else if (payloadLen === 127) {
          if (rawBuf.length < 10) return;
          payloadLen = Number(rawBuf.readBigUInt64BE(2));
          offset = 10;
        }
        const maskLen = masked ? 4 : 0;
        if (rawBuf.length < offset + maskLen + payloadLen) return;
        let payload = rawBuf.subarray(offset + maskLen, offset + maskLen + payloadLen);
        if (masked) {
          const maskKey = rawBuf.subarray(offset, offset + 4);
          const unmasked = Buffer.alloc(payloadLen);
          for (let i = 0; i < payloadLen; i += 1) {
            unmasked[i] = payload[i] ^ maskKey[i & 3];
          }
          payload = unmasked;
        }
        rawBuf = rawBuf.subarray(offset + maskLen + payloadLen);

        if (opcode === 0x01) {
          const text = payload.toString('utf8');
          let parsed;
          try {
            parsed = JSON.parse(text);
          } catch {
            parsed = { raw: text };
          }
          textMessages.push(parsed);
          flushWaiters(parsed);
        } else if (opcode === 0x09) {
          socket.write(buildClientWsFrame(0x0a, payload));
        } else if (opcode === 0x08) {
          socket.end();
        }
      }
    }

    socket.on('connect', () => {
      const reqLines = [
        'GET /ws HTTP/1.1',
        `Host: ${LOOPBACK_HOST}:${port}`,
        'Upgrade: websocket',
        'Connection: Upgrade',
        `Origin: http://${LOOPBACK_HOST}:${port}`,
        `Sec-WebSocket-Key: ${key}`,
        'Sec-WebSocket-Version: 13',
        `Sec-WebSocket-Protocol: ${WS_SUBPROTOCOL}, ${WS_TOKEN_PREFIX}${token}`,
        '',
        '',
      ];
      socket.write(reqLines.join('\r\n'));
    });

    socket.on('data', (chunk) => {
      rawBuf = Buffer.concat([rawBuf, chunk]);
      if (!handshakeDone) {
        const sep = rawBuf.indexOf('\r\n\r\n');
        if (sep === -1) return;
        const headerBlock = rawBuf.subarray(0, sep).toString('utf8');
        rawBuf = rawBuf.subarray(sep + 4);
        if (!headerBlock.includes('101') || !headerBlock.includes(expectedAccept)) {
          clearTimeout(timer);
          socket.destroy();
          reject(new Error(`Bắt tay WebSocket thất bại:\n${headerBlock}`));
          return;
        }
        handshakeDone = true;
        clearTimeout(timer);
        parseFrames();
        resolve({
          sendJson(obj) {
            socket.write(buildClientWsFrame(0x01, Buffer.from(JSON.stringify(obj), 'utf8')));
          },
          sendBinary(buf) {
            socket.write(buildClientWsFrame(0x02, buf));
          },
          waitForControl(predicate, waitMs = timeoutMs) {
            for (const existing of textMessages) {
              if (predicate(existing)) return Promise.resolve(existing);
            }
            return new Promise((res, rej) => {
              const t = setTimeout(() => {
                const idx = textWaiters.findIndex((w) => w.resolve === res);
                if (idx >= 0) textWaiters.splice(idx, 1);
                rej(
                  new Error(
                    `Hết thời gian chờ thông điệp điều khiển bridge (đã nhận: ${JSON.stringify(textMessages.slice(-5))})`,
                  ),
                );
              }, waitMs);
              textWaiters.push({ predicate, resolve: res, reject: rej, timer: t });
            });
          },
          close() {
            try {
              socket.write(buildClientWsFrame(0x08, Buffer.alloc(0)));
            } catch {
              // ignore
            }
            socket.destroy();
          },
        });
      } else {
        parseFrames();
      }
    });

    socket.on('error', (err) => {
      clearTimeout(timer);
      if (!handshakeDone) {
        reject(err);
      }
    });
  });
}

async function killChild(child) {
  if (!child || child.exitCode !== null || child.killed) return;
  try {
    child.kill('SIGTERM');
  } catch {
    return;
  }
  await new Promise((resolve) => {
    const timer = setTimeout(() => {
      try {
        child.kill('SIGKILL');
      } catch {
        // ignore
      }
      resolve();
    }, 3000);
    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

async function waitForSimReady(simProc, logsRef, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (simProc.exitCode !== null) {
      throw new Error(`liva-sim thoát sớm (exit ${simProc.exitCode}):\n${logsRef.text}`);
    }
    const parsed = parseSimOutput(logsRef.text);
    if (parsed.addr && parsed.pin) {
      return parsed;
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`Hết thời gian chờ liva-sim xuất addr & PIN:\n${logsRef.text}`);
}

export async function runCupE2e(opts) {
  const { simBin, bridgeBin } = ensureBuiltArtifacts(opts);

  const bridgePortFree = await checkPortAvailable(opts.bridgePort);
  if (!bridgePortFree) {
    throw new Error(
      `Cổng 127.0.0.1:${opts.bridgePort} đang bận. Đóng tiến trình dùng cổng đó hoặc truyền --bridge-port <cổng>.`,
    );
  }

  const { chromium } = await import('playwright');
  const executablePath = resolveChromiumExecutable({
    playwrightExecutablePath: chromium.executablePath(),
  });
  if (!executablePath) {
    throw new Error(
      'Không tìm thấy trình duyệt Chromium có sẵn (chỉ dùng bản sẵn có, không tự cài). ' +
        'Hãy đặt PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH trỏ tới Chrome/Chromium.',
    );
  }

  const simPort = opts.simPort === 0 ? await findFreePort() : opts.simPort;
  const stateDir = fs.mkdtempSync(path.join(os.tmpdir(), 'liva-cup-e2e-'));
  const childEnv = {
    ...process.env,
    NO_COLOR: '1',
    RUST_LOG: 'info',
    NO_PROXY: '127.0.0.1,localhost',
    no_proxy: '127.0.0.1,localhost',
  };

  let simProc = null;
  let bridgeProc = null;
  let wsClient = null;
  let browser = null;
  const simLogs = { text: '' };
  const bridgeLogs = { text: '' };

  const cleanup = async () => {
    if (browser) {
      await browser.close().catch(() => {});
      browser = null;
    }
    if (wsClient) {
      wsClient.close();
      wsClient = null;
    }
    await killChild(bridgeProc);
    bridgeProc = null;
    await killChild(simProc);
    simProc = null;
    fs.rmSync(stateDir, { recursive: true, force: true });
  };

  const onSignal = () => {
    void cleanup().finally(() => process.exit(130));
  };
  process.once('SIGINT', onSignal);
  process.once('SIGTERM', onSignal);

  try {
    // 1. Khởi chạy liva-sim (--tls --pair, hỗ trợ cả trước & sau SEC-CUP-06 --print-pin)
    const simArgs = ['--tls', '--pair', '--bind', `${LOOPBACK_HOST}:${simPort}`, '--pace-ms', '140'];
    if (binarySupportsFlag(simBin, '--print-pin')) {
      simArgs.push('--print-pin');
    }
    simProc = spawn(simBin, simArgs, { env: childEnv, stdio: ['ignore', 'pipe', 'pipe'] });
    simProc.stdout.on('data', (d) => {
      simLogs.text += d.toString('utf8');
    });
    simProc.stderr.on('data', (d) => {
      simLogs.text += d.toString('utf8');
    });

    const simInfo = await waitForSimReady(simProc, simLogs, opts.timeoutMs);
    const [simHost, simPortStr] = simInfo.addr.split(':');
    console.log(`[cup-e2e] liva-sim sẵn sàng tại ${simInfo.addr}`);

    // 2. Khởi chạy liva-cup-bridge phục vụ liva-ui/dist
    const bridgeArgs = [
      '--ws-bind',
      `${LOOPBACK_HOST}:${opts.bridgePort}`,
      '--state-dir',
      stateDir,
      '--web-dir',
      opts.webDir,
      '--max-clients',
      '4',
    ];
    bridgeProc = spawn(bridgeBin, bridgeArgs, { env: childEnv, stdio: ['ignore', 'pipe', 'pipe'] });
    bridgeProc.stdout.on('data', (d) => {
      bridgeLogs.text += d.toString('utf8');
    });
    bridgeProc.stderr.on('data', (d) => {
      bridgeLogs.text += d.toString('utf8');
    });

    const cupHtml = await waitForCupHtml(opts.bridgePort, opts.timeoutMs);
    const sessionToken = extractSessionToken(cupHtml);
    console.log(`[cup-e2e] liva-cup-bridge phục vụ http://${LOOPBACK_HOST}:${opts.bridgePort}/cup.html`);

    // 3. Ghép đôi SPAKE2 thật giữa liva-cup-bridge và liva-sim qua kênh điều khiển WS
    wsClient = await connectLoopbackWs(opts.bridgePort, sessionToken, opts.timeoutMs);
    wsClient.sendJson({ type: 'pair_begin' });
    wsClient.sendJson({
      type: 'pair_submit',
      host: simHost,
      port: Number(simPortStr),
      code: simInfo.pin,
    });
    const pairResult = await wsClient.waitForControl((m) => m.type === 'pairing_result', opts.timeoutMs);
    if (!pairResult.ok) {
      throw new Error(`Ghép đôi SPAKE2 thất bại: ${JSON.stringify(pairResult)}`);
    }
    await wsClient.waitForControl(
      (m) => m.type === 'status' && m.connection === 'connected' && m.paired === true,
      opts.timeoutMs,
    );
    console.log('[cup-e2e] Ghép đôi TLS 1.3 mTLS + SPAKE2 thành công (connected)');

    // 4. Mở cup.html trong Playwright Chromium thật
    const launchArgs = [
      '--autoplay-policy=no-user-gesture-required',
      '--use-fake-ui-for-media-stream',
      '--use-fake-device-for-media-stream',
    ];
    if (process.platform === 'linux') {
      launchArgs.push('--no-sandbox');
    }
    browser = await chromium.launch({
      headless: !opts.headed,
      executablePath,
      args: launchArgs,
    });
    const context = await browser.newContext({ viewport: { width: 1024, height: 600 } });
    const page = await context.newPage();

    const pageErrors = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    const cupUrl = `http://${LOOPBACK_HOST}:${opts.bridgePort}/cup.html`;
    await page.goto(cupUrl, { waitUntil: 'domcontentloaded', timeout: opts.timeoutMs });

    await page.waitForSelector('[data-testid="cup-bridge-status"][data-connection="connected"][data-paired="true"]', {
      timeout: opts.timeoutMs,
    });
    const connText = await page.locator('[data-testid="cup-connection-pill"]').innerText();
    if (!connText.includes('Đã nối LIVA')) {
      throw new Error(`Thanh trạng thái nối không hiện "Đã nối LIVA": '${connText}'`);
    }
    console.log('[cup-e2e] PASS kết nối: cup.html hiển thị "Đã nối LIVA"');

    if (opts.screenshotDir) {
      fs.mkdirSync(opts.screenshotDir, { recursive: true });
    }

    const speechSamples = makeTestSpeechSamples(320);
    let seqId = 1;

    // 5. Trạng thái 1 — ĐANG NGHE (liva-sim nhận khung MIC_IN đầu tiên -> phát STATE: listening)
    wsClient.sendBinary(encodeMicInFrame(seqId++, speechSamples));
    const listeningEl = page.locator('[data-testid="cup-listening-indicator"]');
    await listeningEl.waitFor({ state: 'visible', timeout: opts.timeoutMs });
    const listeningText = await listeningEl.innerText();
    const listeningSource = await listeningEl.getAttribute('data-source');
    const frameListening = await page.locator('[data-testid="cup-frame"]').getAttribute('data-listening');
    const frameBrainListening = await page.locator('[data-testid="cup-frame"]').getAttribute('data-brain-state');
    if (!listeningText.includes('Đang nghe') || listeningSource !== 'brain' || frameListening !== 'true' || frameBrainListening !== 'listening') {
      throw new Error(
        `Trạng thái "Đang nghe" sai: text='${listeningText}', source='${listeningSource}', frameListening='${frameListening}', brainState='${frameBrainListening}'`,
      );
    }
    if (opts.screenshotDir) {
      await page.screenshot({ path: path.join(opts.screenshotDir, 'cup_e2e_1_listening.png') });
    }
    console.log('[cup-e2e] PASS trạng thái 1/3 (Đang nghe): hiển thị "Đang nghe" (source=brain)');

    // 6. Trạng thái 2 — ĐANG NÓI (gửi thêm 2 khung MIC_IN -> đủ 3 khung kích lượt trả lời liva-sim -> STATE: speaking)
    wsClient.sendBinary(encodeMicInFrame(seqId++, speechSamples));
    wsClient.sendBinary(encodeMicInFrame(seqId++, speechSamples));
    const speakingEl = page.locator('[data-testid="cup-speaking-indicator"]');
    await speakingEl.waitFor({ state: 'visible', timeout: opts.timeoutMs });
    const speakingText = await speakingEl.innerText();
    const frameSpeaking = await page.locator('[data-testid="cup-frame"]').getAttribute('data-speaking');
    const frameBrainSpeaking = await page.locator('[data-testid="cup-frame"]').getAttribute('data-brain-state');
    const listeningHiddenDuringSpeak = !(await listeningEl.isVisible());
    if (!speakingText.includes('Đang nói') || frameSpeaking !== 'true' || frameBrainSpeaking !== 'speaking' || !listeningHiddenDuringSpeak) {
      throw new Error(
        `Trạng thái "Đang nói" sai: text='${speakingText}', frameSpeaking='${frameSpeaking}', brainState='${frameBrainSpeaking}', listeningHidden=${listeningHiddenDuringSpeak}`,
      );
    }
    if (opts.screenshotDir) {
      await page.screenshot({ path: path.join(opts.screenshotDir, 'cup_e2e_2_speaking.png') });
    }
    console.log('[cup-e2e] PASS trạng thái 2/3 (Đang nói): hiển thị "Đang nói" (STATE=speaking từ liva-sim)');

    // Chờ liva-sim phát xong clip và trả về STATE: idle
    await page.waitForSelector('[data-testid="cup-frame"][data-brain-state="idle"][data-speaking="false"]', {
      timeout: opts.timeoutMs,
    });
    if (await speakingEl.isVisible()) {
      throw new Error('Biểu ngữ "Đang nói" vẫn hiển thị sau khi liva-sim trở về STATE: idle');
    }

    // 7. Trạng thái 3 — MIC TẮT (nhấn giữ nút nói >= 650 ms -> hiện biểu ngữ "Mic đang tắt")
    const talkBtn = page.locator('[data-testid="cup-talk-button"]');
    const box = await talkBtn.boundingBox();
    if (!box) {
      throw new Error('Không lấy được toạ độ nút nói [data-testid="cup-talk-button"]');
    }
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.waitForTimeout(HOLD_TO_MUTE_TEST_MS);
    await page.mouse.up();

    const mutedBanner = page.locator('[data-testid="cup-mic-muted-banner"]');
    await mutedBanner.waitFor({ state: 'visible', timeout: opts.timeoutMs });
    const mutedText = await mutedBanner.innerText();
    const mutedSource = await mutedBanner.getAttribute('data-source');
    const talkModeMuted = await talkBtn.getAttribute('data-mic-mode');
    const talkTextMuted = await talkBtn.innerText();
    if (
      !mutedText.includes('Mic đang tắt') ||
      mutedSource !== 'ui' ||
      talkModeMuted !== 'muted' ||
      !talkTextMuted.includes('Mic đang tắt') ||
      (await listeningEl.isVisible())
    ) {
      throw new Error(
        `Trạng thái "Mic tắt" sai: banner='${mutedText}', source='${mutedSource}', mode='${talkModeMuted}', btn='${talkTextMuted}'`,
      );
    }
    if (opts.screenshotDir) {
      await page.screenshot({ path: path.join(opts.screenshotDir, 'cup_e2e_3_mic_muted.png') });
    }
    console.log('[cup-e2e] PASS trạng thái 3/3 (Mic tắt): hiển thị "Mic đang tắt" (data-mic-mode=muted)');

    // Kiểm tra bấm ngắn mở lại mic hoạt động bình thường
    await talkBtn.click();
    await mutedBanner.waitFor({ state: 'hidden', timeout: opts.timeoutMs });
    await listeningEl.waitFor({ state: 'visible', timeout: opts.timeoutMs });
    const unmutedMode = await talkBtn.getAttribute('data-mic-mode');
    const unmutedSource = await listeningEl.getAttribute('data-source');
    if (unmutedMode !== 'talking' || unmutedSource !== 'mic') {
      throw new Error(`Mở lại mic thất bại: mode='${unmutedMode}', source='${unmutedSource}'`);
    }
    await talkBtn.click();
    await listeningEl.waitFor({ state: 'hidden', timeout: opts.timeoutMs });
    console.log('[cup-e2e] PASS mở lại mic sau khi tắt (muted -> talking -> idle)');

    if (pageErrors.length > 0) {
      throw new Error(`Phát hiện ${pageErrors.length} pageerror trên cup.html: ${pageErrors.join(' | ')}`);
    }

    return {
      ok: true,
      executablePath,
      bridgePort: opts.bridgePort,
      simAddr: simInfo.addr,
      statesVerified: ['listening', 'speaking', 'mic_muted'],
      pageErrors: 0,
    };
  } catch (err) {
    console.error('[cup-e2e] LỖI:', err instanceof Error ? err.message : String(err));
    if (simLogs.text.trim()) {
      console.error('--- liva-sim logs (cuối) ---\n' + stripAnsi(simLogs.text).slice(-1200));
    }
    if (bridgeLogs.text.trim()) {
      console.error('--- liva-cup-bridge logs (cuối) ---\n' + stripAnsi(bridgeLogs.text).slice(-1200));
    }
    throw err;
  } finally {
    process.removeListener('SIGINT', onSignal);
    process.removeListener('SIGTERM', onSignal);
    await cleanup();
  }
}

function isSameEntryPath(a, b, platform = process.platform) {
  const left = path.resolve(a);
  const right = path.resolve(b);
  return platform === 'win32' ? left.toLowerCase() === right.toLowerCase() : left === right;
}

const isMain = process.argv[1] && isSameEntryPath(process.argv[1], fileURLToPath(import.meta.url));
if (isMain) {
  try {
    const opts = parseArgs(process.argv.slice(2));
    if (opts.help) {
      printHelp();
      process.exit(0);
    }
    const result = await runCupE2e(opts);
    console.log(`[cup-e2e] HOÀN TẤT: ${JSON.stringify(result)}`);
  } catch (err) {
    console.error(`[cup-e2e] THẤT BẠI: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
}
