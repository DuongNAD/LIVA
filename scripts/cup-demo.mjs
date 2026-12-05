#!/usr/bin/env node
/**
 * cup-demo.mjs — Chạy 1 lệnh "Cốc Lyra ảo" không cần Raspberry Pi (K14)
 * ======================================================================
 * Khởi chạy chuỗi thật trên loopback:
 *   liva-sim (--tls --pair, Body Link v1 TLS 1.3 mTLS + SPAKE2)
 *     <-- TLS 1.3 mTLS -->
 *   liva-cup-bridge (http://127.0.0.1:9444/cup.html + ws://127.0.0.1:9444/ws)
 *     <-- trình duyệt của chủ dự án -->
 *
 * Dùng:
 *   npm run cup:demo
 *   npm run cup:demo -- --profile pi
 *   npm run cup:demo -- --no-open
 *   npm run cup:demo -- --smoke
 *   npm run cup:demo -- --manual-pair
 */

import { execFile, execFileSync, spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(import.meta.dirname, '..');
const LOOPBACK_HOST = '127.0.0.1';
const DEFAULT_BRIDGE_PORT = 9444;
const DEFAULT_SIM_PORT = 0;
const DEFAULT_TIMEOUT_MS = 25_000;
const WS_GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';
const WS_SUBPROTOCOL = 'liva-cup-v1';
const WS_TOKEN_PREFIX = 'liva-token.';
const TOKEN_RE = /^[A-Za-z0-9._~-]{16,}$/;
const ANSI_RE = /\x1b\[[0-9;]*m/g;

/** Loại bỏ chuỗi ANSI màu do tracing_subscriber xuất ra. */
export function stripAnsi(text) {
  return String(text ?? '').replace(ANSI_RE, '');
}

/** Phân tích và kiểm tra nghiêm ngặt các tham số dòng lệnh của cup-demo. */
export function parseArgs(argv, rootDir = ROOT) {
  const opts = {
    help: false,
    bridgePort: DEFAULT_BRIDGE_PORT,
    simPort: DEFAULT_SIM_PORT,
    profile: 'default',
    release: false,
    rebuild: false,
    skipBuild: false,
    manualPair: false,
    noOpen: false,
    smoke: false,
    timeoutMs: DEFAULT_TIMEOUT_MS,
    simBin: null,
    bridgeBin: null,
    webDir: path.join(rootDir, 'liva-ui', 'dist'),
    wav: null,
    visemes: null,
  };

  const readValue = (index, flag) => {
    if (index + 1 >= argv.length) {
      throw new Error(`Thiếu giá trị cho tham số ${flag}`);
    }
    return argv[index + 1];
  };

  const parsePort = (raw, flag, allowZero) => {
    if (!/^\d+$/.test(raw)) {
      throw new Error(`${flag} phải là số nguyên cổng hợp lệ (nhận '${raw}')`);
    }
    const num = Number(raw);
    const min = allowZero ? 0 : 1;
    if (!Number.isInteger(num) || num < min || num > 65535) {
      throw new Error(`${flag} phải nằm trong khoảng ${min}..65535 (nhận ${raw})`);
    }
    return num;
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
    } else if (arg === '--manual-pair') {
      opts.manualPair = true;
    } else if (arg === '--no-open') {
      opts.noOpen = true;
    } else if (arg === '--smoke') {
      opts.smoke = true;
      opts.noOpen = true;
    } else if (arg === '--bridge-port') {
      opts.bridgePort = parsePort(readValue(i, arg), arg, false);
      i += 1;
    } else if (arg.startsWith('--bridge-port=')) {
      opts.bridgePort = parsePort(arg.slice('--bridge-port='.length), '--bridge-port', false);
    } else if (arg === '--sim-port') {
      opts.simPort = parsePort(readValue(i, arg), arg, true);
      i += 1;
    } else if (arg.startsWith('--sim-port=')) {
      opts.simPort = parsePort(arg.slice('--sim-port='.length), '--sim-port', true);
    } else if (arg === '--profile') {
      opts.profile = readValue(i, arg);
      i += 1;
    } else if (arg.startsWith('--profile=')) {
      opts.profile = arg.slice('--profile='.length);
    } else if (arg === '--timeout-ms') {
      const raw = readValue(i, arg);
      const num = Number(raw);
      if (!/^\d+$/.test(raw) || !Number.isInteger(num) || num < 1000 || num > 120_000) {
        throw new Error(`--timeout-ms phải nằm trong 1000..120000 (nhận '${raw}')`);
      }
      opts.timeoutMs = num;
      i += 1;
    } else if (arg.startsWith('--timeout-ms=')) {
      const raw = arg.slice('--timeout-ms='.length);
      const num = Number(raw);
      if (!/^\d+$/.test(raw) || !Number.isInteger(num) || num < 1000 || num > 120_000) {
        throw new Error(`--timeout-ms phải nằm trong 1000..120000 (nhận '${raw}')`);
      }
      opts.timeoutMs = num;
    } else if (arg === '--sim-bin') {
      opts.simBin = path.resolve(rootDir, readValue(i, arg));
      i += 1;
    } else if (arg.startsWith('--sim-bin=')) {
      opts.simBin = path.resolve(rootDir, arg.slice('--sim-bin='.length));
    } else if (arg === '--bridge-bin') {
      opts.bridgeBin = path.resolve(rootDir, readValue(i, arg));
      i += 1;
    } else if (arg.startsWith('--bridge-bin=')) {
      opts.bridgeBin = path.resolve(rootDir, arg.slice('--bridge-bin='.length));
    } else if (arg === '--web-dir') {
      opts.webDir = path.resolve(rootDir, readValue(i, arg));
      i += 1;
    } else if (arg.startsWith('--web-dir=')) {
      opts.webDir = path.resolve(rootDir, arg.slice('--web-dir='.length));
    } else if (arg === '--wav') {
      opts.wav = path.resolve(rootDir, readValue(i, arg));
      i += 1;
    } else if (arg.startsWith('--wav=')) {
      opts.wav = path.resolve(rootDir, arg.slice('--wav='.length));
    } else if (arg === '--visemes') {
      opts.visemes = path.resolve(rootDir, readValue(i, arg));
      i += 1;
    } else if (arg.startsWith('--visemes=')) {
      opts.visemes = path.resolve(rootDir, arg.slice('--visemes='.length));
    } else {
      throw new Error(`Tham số không được hỗ trợ: ${arg}`);
    }
  }

  if (opts.profile !== 'default' && opts.profile !== 'pi') {
    throw new Error(`--profile chỉ nhận 'default' hoặc 'pi' (nhận '${opts.profile}')`);
  }
  if ((opts.wav && !opts.visemes) || (!opts.wav && opts.visemes)) {
    throw new Error('Phải truyền cả --wav và --visemes cùng lúc');
  }
  if (opts.rebuild && opts.skipBuild) {
    throw new Error('Không thể bật đồng thời --rebuild và --skip-build');
  }

  return opts;
}

/** Xác định đường dẫn binary liva-sim và liva-cup-bridge (tôn trọng CARGO_TARGET_DIR). */
export function resolveBinaryPaths(opts, env = process.env, rootDir = ROOT, platform = process.platform) {
  const exe = platform === 'win32' ? '.exe' : '';
  const targetDir = env.CARGO_TARGET_DIR?.trim()
    ? path.resolve(rootDir, env.CARGO_TARGET_DIR.trim())
    : path.join(rootDir, 'target');
  const profileDir = opts.release ? 'release' : 'debug';
  return {
    targetDir,
    simBin: opts.simBin || path.join(targetDir, profileDir, `liva-sim${exe}`),
    bridgeBin: opts.bridgeBin || path.join(targetDir, profileDir, `liva-cup-bridge${exe}`),
  };
}

/** Trích xuất server_fp, pairing_code và cổng loopback từ log của liva-sim. */
export function parseSimOutputLine(rawLine, state = { serverFp: null, pairingCode: null, simPort: null }) {
  const line = stripAnsi(rawLine);
  const next = { ...state };

  const fpMatch = /\bserver_fp=([0-9a-fA-F]{64})\b/.exec(line);
  if (fpMatch) {
    next.serverFp = fpMatch[1].toLowerCase();
  }

  const codeMatch = /\bpairing_code=(\d{3}-\d{3})\b/.exec(line);
  if (codeMatch) {
    next.pairingCode = codeMatch[1];
  }

  const addrMatch = /\baddr=127\.0\.0\.1:(\d{1,5})\b/.exec(line);
  if (addrMatch) {
    const port = Number(addrMatch[1]);
    if (Number.isInteger(port) && port >= 1 && port <= 65535) {
      next.simPort = port;
    }
  }

  return next;
}

/** Đọc token phiên từ thẻ <meta name="liva-cup-token" content="..."> do bridge chèn vào cup.html. */
export function extractCupSessionToken(html) {
  const text = String(html ?? '');
  const metaTagRe = /<meta\b[^>]*>/gi;
  let match;
  while ((match = metaTagRe.exec(text)) !== null) {
    const tag = match[0];
    const nameMatch = /\bname\s*=\s*(?:"([^"]*)"|'([^']*)')/i.exec(tag);
    const name = (nameMatch?.[1] ?? nameMatch?.[2] ?? '').trim().toLowerCase();
    if (name !== 'liva-cup-token') continue;

    const contentMatch = /\bcontent\s*=\s*(?:"([^"]*)"|'([^']*)')/i.exec(tag);
    const token = (contentMatch?.[1] ?? contentMatch?.[2] ?? '').trim();
    if (!TOKEN_RE.test(token)) {
      throw new Error('Thẻ meta liva-cup-token rỗng hoặc chứa ký tự không hợp lệ');
    }
    return token;
  }
  throw new Error('Không tìm thấy thẻ <meta name="liva-cup-token"> trong cup.html');
}

/** Tạo URL trang cốc loopback (tuyệt đối không đặt token hay PIN trên URL). */
export function buildDemoUrl(bridgePort, profile = 'default') {
  if (!Number.isInteger(bridgePort) || bridgePort < 1 || bridgePort > 65535) {
    throw new Error(`Cổng bridge không hợp lệ: ${bridgePort}`);
  }
  if (profile !== 'default' && profile !== 'pi') {
    throw new Error(`Profile không hợp lệ: ${profile}`);
  }
  const suffix = profile === 'pi' ? '?profile=pi' : '';
  return `http://${LOOPBACK_HOST}:${bridgePort}/cup.html${suffix}`;
}

/** Tạo lệnh mở trình duyệt an toàn (chỉ cho phép URL http://127.0.0.1:<port>/cup.html...). */
export function browserOpenSpec(url, platform = process.platform) {
  const parsed = new URL(url);
  if (parsed.protocol !== 'http:' || parsed.hostname !== LOOPBACK_HOST || parsed.pathname !== '/cup.html') {
    throw new Error(`Từ chối mở URL ngoài trang cốc loopback: ${url}`);
  }
  if (platform === 'darwin') {
    return { command: 'open', args: [url] };
  }
  if (platform === 'win32') {
    return { command: 'rundll32.exe', args: ['url.dll,FileProtocolHandler', url] };
  }
  return { command: 'xdg-open', args: [url] };
}

/** Dựng gói HTTP/1.1 Upgrade WebSocket chuẩn Phương án A (Origin + Sec-WebSocket-Protocol). */
export function buildWsUpgradeRequest({ host = LOOPBACK_HOST, port, wsKey, token }) {
  if (host !== LOOPBACK_HOST) {
    throw new Error(`Chỉ cho phép nối WebSocket tới loopback ${LOOPBACK_HOST}`);
  }
  if (!TOKEN_RE.test(token)) {
    throw new Error('Token phiên WebSocket không hợp lệ');
  }
  const lines = [
    'GET /ws HTTP/1.1',
    `Host: ${host}:${port}`,
    `Origin: http://${host}:${port}`,
    'Upgrade: websocket',
    'Connection: Upgrade',
    `Sec-WebSocket-Key: ${wsKey}`,
    'Sec-WebSocket-Version: 13',
    `Sec-WebSocket-Protocol: ${WS_SUBPROTOCOL}, ${WS_TOKEN_PREFIX}${token}`,
    '',
    '',
  ];
  return lines.join('\r\n');
}

/** Xác thực phản hồi HTTP 101 của cầu nối (kiểm Sec-WebSocket-Accept và không echo token). */
export function verifyWsUpgradeResponse(rawHeaderBlock, wsKey) {
  const lines = String(rawHeaderBlock ?? '').split('\r\n');
  const statusLine = lines[0] ?? '';
  if (!/^HTTP\/1\.1\s+101\b/i.test(statusLine)) {
    throw new Error(`Nâng cấp WebSocket thất bại: ${statusLine || '(phản hồi rỗng)'}`);
  }
  const headers = new Map();
  for (let i = 1; i < lines.length; i += 1) {
    const idx = lines[i].indexOf(':');
    if (idx <= 0) continue;
    const k = lines[i].slice(0, idx).trim().toLowerCase();
    const v = lines[i].slice(idx + 1).trim();
    headers.set(k, v);
  }

  const expectedAccept = crypto
    .createHash('sha1')
    .update(`${wsKey}${WS_GUID}`)
    .digest('base64');
  const actualAccept = headers.get('sec-websocket-accept');
  if (actualAccept !== expectedAccept) {
    throw new Error('Sec-WebSocket-Accept không khớp khoá bắt tay');
  }

  const negotiated = headers.get('sec-websocket-protocol') ?? '';
  if (negotiated.includes(WS_TOKEN_PREFIX)) {
    throw new Error('Cầu nối phản hồi lại subprotocol chứa token phiên');
  }
  if (negotiated !== WS_SUBPROTOCOL) {
    throw new Error(`Subprotocol thương lượng không đúng (nhận '${negotiated}', cần '${WS_SUBPROTOCOL}')`);
  }
}

/** Đóng gói khung RFC 6455 phía client (luôn bật bit MASK theo chuẩn). */
export function encodeWsClientFrame(opcode, payloadInput, maskKey = crypto.randomBytes(4)) {
  const payload = Buffer.isBuffer(payloadInput) ? payloadInput : Buffer.from(payloadInput);
  if (!Buffer.isBuffer(maskKey) || maskKey.length !== 4) {
    throw new Error('maskKey phải có đúng 4 byte');
  }
  const len = payload.length;
  let header;
  if (len < 126) {
    header = Buffer.alloc(2);
    header[0] = 0x80 | (opcode & 0x0f);
    header[1] = 0x80 | len;
  } else if (len <= 0xffff) {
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

  const masked = Buffer.alloc(len);
  for (let i = 0; i < len; i += 1) {
    masked[i] = payload[i] ^ maskKey[i & 3];
  }
  return Buffer.concat([header, maskKey, masked]);
}

/** Giải mã từng khung RFC 6455 từ buffer TCP nhận được. */
export function tryDecodeWsFrame(buf) {
  if (buf.length < 2) return null;
  const fin = (buf[0] & 0x80) !== 0;
  const opcode = buf[0] & 0x0f;
  const masked = (buf[1] & 0x80) !== 0;
  let payloadLen = buf[1] & 0x7f;
  let offset = 2;

  if (payloadLen === 126) {
    if (buf.length < offset + 2) return null;
    payloadLen = buf.readUInt16BE(offset);
    offset += 2;
  } else if (payloadLen === 127) {
    if (buf.length < offset + 8) return null;
    const bigLen = buf.readBigUInt64BE(offset);
    if (bigLen > BigInt(Number.MAX_SAFE_INTEGER)) {
      throw new Error('Khung WebSocket vượt quá giới hạn kích thước');
    }
    payloadLen = Number(bigLen);
    offset += 8;
  }

  let maskKey = null;
  if (masked) {
    if (buf.length < offset + 4) return null;
    maskKey = buf.subarray(offset, offset + 4);
    offset += 4;
  }

  if (buf.length < offset + payloadLen) return null;
  const rawPayload = Buffer.from(buf.subarray(offset, offset + payloadLen));
  if (maskKey) {
    for (let i = 0; i < rawPayload.length; i += 1) {
      rawPayload[i] ^= maskKey[i & 3];
    }
  }
  const rest = buf.subarray(offset + payloadLen);
  return { frame: { fin, opcode, payload: rawPayload }, rest };
}

/** Tạo thông báo sẵn sàng thân thiện (không bao giờ nhận hay in PIN/token phiên). */
export function formatReadyBanner({ url, simPort, bridgePort, paired, profile, serverFp }) {
  const fpPrefix = typeof serverFp === 'string' && serverFp.length >= 12 ? serverFp.slice(0, 12) : 'unknown';
  const lines = [
    '',
    '====================================================================',
    '  LYRA CUP DEMO — Cốc ảo sẵn sàng (TLS 1.3 + SPAKE2 trên loopback)',
    '====================================================================',
    `  Trang cốc : ${url}`,
    `  Cầu nối   : http://${LOOPBACK_HOST}:${bridgePort} (WS: ws://${LOOPBACK_HOST}:${bridgePort}/ws)`,
    `  Máy chủ   : liva-sim @ ${LOOPBACK_HOST}:${simPort} (cert ${fpPrefix}...)`,
    `  Trạng thái: ${paired ? 'Đã tự động ghép đôi & nối sẵn' : 'Chưa ghép đôi (--manual-pair)'}`,
    `  Hồ sơ UI  : ${profile}`,
    '  Mẹo dùng  : Bấm nút nói (hoặc phím Space) để thử nói chuyện; phím I/F1 xem thông tin.',
    '  Dừng lại  : Nhấn Ctrl+C (tự tắt liva-sim, liva-cup-bridge và xoá state tạm).',
    '====================================================================',
    `CUP_DEMO_READY url=${url} sim_addr=${LOOPBACK_HOST}:${simPort} bridge_addr=${LOOPBACK_HOST}:${bridgePort} paired=${paired} profile=${profile} fp_prefix=${fpPrefix}`,
  ];
  if (bridgePort !== DEFAULT_BRIDGE_PORT) {
    lines.push(
      `[LƯU Ý] Bản production cup.html kết nối mặc định tới ws://${LOOPBACK_HOST}:${DEFAULT_BRIDGE_PORT}/ws; hãy dùng cổng mặc định ${DEFAULT_BRIDGE_PORT} khi mở trên trình duyệt thật.`
    );
  }
  return lines.join('\n');
}

export function usageText() {
  return [
    'Cách dùng: npm run cup:demo -- [tuỳ chọn]',
    '',
    'Chạy 1 lệnh gồm liva-sim (TLS 1.3 + SPAKE2) + liva-cup-bridge + giao diện cup.html trên trình duyệt.',
    '',
    'Tuỳ chọn:',
    `  --bridge-port <port>   Cổng HTTP/WS cục bộ của bridge (mặc định: ${DEFAULT_BRIDGE_PORT})`,
    '  --sim-port <port>      Cổng TLS của liva-sim (mặc định: 0 = tự chọn cổng trống)',
    '  --profile <default|pi> Hồ sơ hiển thị của cup.html (mặc định: default)',
    '  --wav <path>           File WAV PCM16 mono tuỳ chọn cho câu đáp của liva-sim (đi kèm --visemes)',
    '  --visemes <path>       File JSON viseme tương ứng với --wav',
    '  --release              Dùng/build binary release thay vì debug',
    '  --rebuild              Ép build lại liva-ui và binary Rust dù đã có sẵn',
    '  --skip-build           Không tự chạy npm/cargo build (báo lỗi nếu thiếu artifact)',
    '  --manual-pair          Không tự ghép đôi qua WS (giữ trạng thái chưa ghép đôi)',
    '  --no-open              Không tự mở trình duyệt hệ thống',
    '  --smoke                Tự ghép đôi, kiểm tra kết nối thành công rồi tắt sạch và thoát 0',
    `  --timeout-ms <ms>      Giới hạn chờ khởi động/ghép đôi (mặc định: ${DEFAULT_TIMEOUT_MS})`,
    '  -h, --help             Hiện hướng dẫn này',
  ].join('\n');
}

function runCommandInherited(command, args, { cwd, env }) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, {
      cwd,
      env,
      stdio: 'inherit',
      windowsHide: true,
    });
    child.on('error', reject);
    child.on('exit', (code, signal) => {
      if (code === 0) {
        resolve();
      } else {
        reject(new Error(`Lệnh '${command} ${args.join(' ')}' thất bại (code=${code}, signal=${signal})`));
      }
    });
  });
}

function resolveNpmRunner(env = process.env, platform = process.platform) {
  if (env.npm_execpath && fs.existsSync(env.npm_execpath)) {
    return { command: process.execPath, prefixArgs: [env.npm_execpath] };
  }
  if (platform === 'win32') {
    return { command: 'cmd.exe', prefixArgs: ['/d', '/s', '/c', 'npm'] };
  }
  return { command: 'npm', prefixArgs: [] };
}

async function ensureArtifactsBuilt(opts, bins) {
  const cupHtmlPath = path.join(opts.webDir, 'cup.html');
  const needUiBuild = opts.rebuild || !fs.existsSync(cupHtmlPath);
  const needRustBuild = opts.rebuild || !fs.existsSync(bins.simBin) || !fs.existsSync(bins.bridgeBin);

  if (opts.skipBuild) {
    if (!fs.existsSync(cupHtmlPath)) {
      throw new Error(`Thiếu ${cupHtmlPath} (--skip-build đang bật). Hãy chạy: npm run build:ui`);
    }
    if (!fs.existsSync(bins.simBin)) {
      throw new Error(`Thiếu binary ${bins.simBin} (--skip-build đang bật).`);
    }
    if (!fs.existsSync(bins.bridgeBin)) {
      throw new Error(`Thiếu binary ${bins.bridgeBin} (--skip-build đang bật).`);
    }
    return;
  }

  if (needUiBuild) {
    console.error('[cup-demo] Chưa có liva-ui/dist/cup.html — đang build giao diện (npm run build:ui)...');
    const npm = resolveNpmRunner();
    await runCommandInherited(npm.command, [...npm.prefixArgs, 'run', 'build:ui'], {
      cwd: ROOT,
      env: process.env,
    });
    if (!fs.existsSync(cupHtmlPath)) {
      throw new Error(`Build xong nhưng vẫn không thấy ${cupHtmlPath}`);
    }
  }

  if (needRustBuild) {
    const cargoArgs = ['build', '-j', '2', '-p', 'liva-body-sim', '-p', 'liva-cup-bridge'];
    if (opts.release) cargoArgs.push('--release');
    console.error(`[cup-demo] Đang biên dịch liva-sim và liva-cup-bridge (cargo ${cargoArgs.join(' ')})...`);
    const cargoEnv = {
      ...process.env,
      CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS || '2',
    };
    await runCommandInherited('cargo', cargoArgs, {
      cwd: ROOT,
      env: cargoEnv,
    });
    if (!fs.existsSync(bins.simBin) || !fs.existsSync(bins.bridgeBin)) {
      throw new Error(`Biên dịch xong nhưng thiếu binary (${bins.simBin} hoặc ${bins.bridgeBin})`);
    }
  }
}

function fetchCupHtml(bridgePort, timeoutMs) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        host: LOOPBACK_HOST,
        port: bridgePort,
        path: '/cup.html',
        method: 'GET',
        timeout: timeoutMs,
      },
      (res) => {
        const chunks = [];
        res.on('data', (chunk) => chunks.push(chunk));
        res.on('end', () => {
          const body = Buffer.concat(chunks).toString('utf8');
          if (res.statusCode !== 200) {
            reject(new Error(`GET /cup.html trả HTTP ${res.statusCode}`));
            return;
          }
          resolve(body);
        });
      }
    );
    req.on('timeout', () => {
      req.destroy(new Error('Quá thời gian chờ GET /cup.html'));
    });
    req.on('error', reject);
    req.end();
  });
}

async function waitForCupHtmlToken(bridgePort, timeoutMs, isBridgeDead) {
  const deadline = Date.now() + timeoutMs;
  let lastError = null;
  while (Date.now() < deadline) {
    if (isBridgeDead()) {
      throw new Error('liva-cup-bridge đã thoát sớm trước khi phục vụ /cup.html');
    }
    try {
      const html = await fetchCupHtml(bridgePort, Math.min(2000, Math.max(500, deadline - Date.now())));
      return extractCupSessionToken(html);
    } catch (err) {
      lastError = err;
      await new Promise((r) => setTimeout(r, 150));
    }
  }
  throw new Error(`Không lấy được /cup.html từ cầu nối sau ${timeoutMs}ms: ${lastError?.message ?? 'timeout'}`);
}

function pairViaLoopbackWs({ bridgePort, token, simPort, pairingCode, serverFp, timeoutMs }) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection({ host: LOOPBACK_HOST, port: bridgePort });
    const wsKey = crypto.randomBytes(16).toString('base64');
    let settled = false;
    let upgraded = false;
    let recvBuf = Buffer.alloc(0);
    let pairResultOk = false;
    let connectedStatus = null;

    const finish = (err, statusEvent) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (upgraded && !socket.destroyed) {
        try {
          socket.write(encodeWsClientFrame(0x8, Buffer.alloc(0)));
        } catch {
          // Bỏ qua lỗi khi gửi khung đóng
        }
      }
      socket.end();
      socket.destroy();
      if (err) reject(err);
      else resolve(statusEvent);
    };

    const timer = setTimeout(() => {
      finish(new Error(`Quá thời gian chờ ghép đôi tự động (${timeoutMs}ms)`));
    }, timeoutMs);

    socket.on('error', (err) => finish(err));
    socket.on('close', () => {
      if (!settled) {
        finish(new Error('WebSocket ghép đôi đóng trước khi cầu nối đạt trạng thái connected'));
      }
    });

    socket.on('connect', () => {
      const reqText = buildWsUpgradeRequest({
        host: LOOPBACK_HOST,
        port: bridgePort,
        wsKey,
        token,
      });
      socket.write(reqText);
    });

    const handleControlText = (text) => {
      let msg;
      try {
        msg = JSON.parse(text);
      } catch {
        return;
      }
      if (msg.type === 'pairing_result') {
        if (msg.ok !== true) {
          finish(
            new Error(
              `Ghép đôi SPAKE2 thất bại (${msg.error_code ?? 'UNKNOWN'}): ${msg.message ?? 'không rõ lỗi'}`
            )
          );
          return;
        }
        pairResultOk = true;
        if (connectedStatus) {
          finish(null, connectedStatus);
        }
      } else if (msg.type === 'status') {
        if (msg.connection === 'connected' && msg.paired === true) {
          connectedStatus = msg;
          if (pairResultOk) {
            finish(null, connectedStatus);
          }
        }
      } else if (msg.type === 'error' && msg.fatal) {
        finish(new Error(`Lỗi nghiêm trọng từ cầu nối (${msg.code}): ${msg.message}`));
      }
    };

    socket.on('data', (chunk) => {
      recvBuf = Buffer.concat([recvBuf, chunk]);

      if (!upgraded) {
        const headerEnd = recvBuf.indexOf('\r\n\r\n');
        if (headerEnd < 0) return;
        const headerBlock = recvBuf.subarray(0, headerEnd).toString('utf8');
        recvBuf = recvBuf.subarray(headerEnd + 4);
        try {
          verifyWsUpgradeResponse(headerBlock, wsKey);
        } catch (err) {
          finish(err);
          return;
        }
        upgraded = true;
        const pairCmd = JSON.stringify({
          type: 'pair_submit',
          host: LOOPBACK_HOST,
          port: simPort,
          code: pairingCode,
          server_fp: serverFp,
        });
        socket.write(encodeWsClientFrame(0x1, Buffer.from(pairCmd, 'utf8')));
      }

      while (upgraded && !settled) {
        let decoded;
        try {
          decoded = tryDecodeWsFrame(recvBuf);
        } catch (err) {
          finish(err);
          return;
        }
        if (!decoded) break;
        recvBuf = decoded.rest;
        const { opcode, payload } = decoded.frame;
        if (opcode === 0x1) {
          handleControlText(payload.toString('utf8'));
        } else if (opcode === 0x9) {
          // Ping -> Pong
          socket.write(encodeWsClientFrame(0x0a, payload));
        } else if (opcode === 0x8) {
          finish(new Error('Cầu nối đã đóng WebSocket trong lúc ghép đôi'));
          return;
        }
      }
    });
  });
}

/** Dò xem binary CLI có hỗ trợ cờ cho trước hay không (dùng để tương thích cả trước và sau SEC-CUP-06 `--print-pin`). */
export function binarySupportsFlag(binPath, flag, execSyncFn = execFileSync) {
  try {
    const out = execSyncFn(binPath, ['--help'], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      windowsHide: true,
    });
    return String(out ?? '').includes(flag);
  } catch (err) {
    const combined = `${err?.stdout ?? ''}\n${err?.stderr ?? ''}`;
    return combined.includes(flag);
  }
}

/** Dựng danh sách đối số cho `liva-sim --tls --pair` (tự bật `--print-pin` khi binary hỗ trợ, SEC-CUP-06). */
export function buildSimArgs(opts, { supportsPrintPin = true } = {}) {
  const args = ['--bind', `${LOOPBACK_HOST}:${opts.simPort}`, '--tls', '--pair'];
  if (supportsPrintPin) {
    args.push('--print-pin');
  }
  if (opts.wav && opts.visemes) {
    args.push('--wav', opts.wav, '--visemes', opts.visemes);
  }
  return args;
}

function spawnSimAndWaitReady(simBin, opts, env) {
  return new Promise((resolve, reject) => {
    const args = buildSimArgs(opts, {
      supportsPrintPin: binarySupportsFlag(simBin, '--print-pin'),
    });

    const child = spawn(simBin, args, {
      cwd: ROOT,
      env,
      stdio: ['ignore', 'pipe', 'pipe'],
      windowsHide: true,
    });

    let state = { serverFp: null, pairingCode: null, simPort: null };
    let ready = false;
    let lineBuf = '';
    const recentErrors = [];

    const timer = setTimeout(() => {
      if (!ready) {
        child.kill('SIGTERM');
        reject(new Error(`liva-sim không sẵn sàng sau ${opts.timeoutMs}ms`));
      }
    }, opts.timeoutMs);

    const onChunk = (chunk) => {
      lineBuf += chunk.toString('utf8');
      const lines = lineBuf.split(/\r?\n/);
      lineBuf = lines.pop() ?? '';
      for (const rawLine of lines) {
        const clean = stripAnsi(rawLine);
        if (/\bERROR\b/i.test(clean) && !clean.includes('pairing_code') && !clean.includes('qr_uri')) {
          recentErrors.push(clean);
          if (recentErrors.length > 5) recentErrors.shift();
        }
        if (!ready) {
          state = parseSimOutputLine(clean, state);
          if (state.serverFp && state.pairingCode && state.simPort) {
            ready = true;
            clearTimeout(timer);
            resolve({ child, ...state });
          }
        }
      }
    };

    child.stdout.on('data', onChunk);
    child.stderr.on('data', onChunk);
    child.on('error', (err) => {
      if (!ready) {
        clearTimeout(timer);
        reject(err);
      }
    });
    child.on('exit', (code, signal) => {
      if (!ready) {
        clearTimeout(timer);
        const detail = recentErrors.length > 0 ? `: ${recentErrors.join(' | ')}` : '';
        reject(new Error(`liva-sim thoát sớm (code=${code}, signal=${signal})${detail}`));
      }
    });
  });
}

async function stopChild(child) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  await new Promise((resolve) => {
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      clearTimeout(killTimer);
      resolve();
    };
    child.once('exit', finish);
    const killTimer = setTimeout(() => {
      try {
        child.kill('SIGKILL');
      } catch {
        // Bỏ qua nếu tiến trình đã thoát
      }
      finish();
    }, 2000);
    try {
      child.kill('SIGTERM');
    } catch {
      finish();
    }
  });
}

async function runCupDemo(opts) {
  const bins = resolveBinaryPaths(opts);
  await ensureArtifactsBuilt(opts, bins);

  const stateDir = fs.mkdtempSync(path.join(os.tmpdir(), 'liva-cup-demo-'));
  if (process.platform !== 'win32') {
    fs.chmodSync(stateDir, 0o700);
  }

  const childEnv = {
    ...process.env,
    NO_PROXY: '127.0.0.1,localhost',
    no_proxy: '127.0.0.1,localhost',
    RUST_LOG: process.env.RUST_LOG || 'info',
  };

  let simChild = null;
  let bridgeChild = null;
  let bridgeDead = false;
  let cleanedUp = false;

  const cleanup = async () => {
    if (cleanedUp) return;
    cleanedUp = true;
    await stopChild(bridgeChild);
    await stopChild(simChild);
    try {
      fs.rmSync(stateDir, { recursive: true, force: true });
    } catch {
      // Bỏ qua lỗi dọn thư mục tạm
    }
  };

  try {
    console.error('[cup-demo] Đang khởi chạy liva-sim (TLS 1.3 mTLS + SPAKE2)...');
    const sim = await spawnSimAndWaitReady(bins.simBin, opts, childEnv);
    simChild = sim.child;

    console.error(`[cup-demo] Đang khởi chạy liva-cup-bridge trên ${LOOPBACK_HOST}:${opts.bridgePort}...`);
    const bridgeArgs = [
      '--ws-bind',
      `${LOOPBACK_HOST}:${opts.bridgePort}`,
      '--state-dir',
      stateDir,
      '--web-dir',
      opts.webDir,
      '--device-name',
      'liva-cup-demo',
    ];
    bridgeChild = spawn(bins.bridgeBin, bridgeArgs, {
      cwd: ROOT,
      env: childEnv,
      stdio: ['ignore', 'pipe', 'pipe'],
      windowsHide: true,
    });
    const bridgeErrors = [];
    const onBridgeOut = (chunk) => {
      const text = stripAnsi(chunk.toString('utf8'));
      for (const line of text.split(/\r?\n/)) {
        if (/\bERROR\b/i.test(line) && !line.includes('liva-token')) {
          bridgeErrors.push(line);
          if (bridgeErrors.length > 5) bridgeErrors.shift();
        }
      }
    };
    bridgeChild.stdout.on('data', onBridgeOut);
    bridgeChild.stderr.on('data', onBridgeOut);
    bridgeChild.on('exit', () => {
      bridgeDead = true;
    });

    const token = await waitForCupHtmlToken(opts.bridgePort, opts.timeoutMs, () => bridgeDead);
    let paired = false;
    if (!opts.manualPair) {
      console.error('[cup-demo] Đang ghép đôi tự động SPAKE2 giữa liva-cup-bridge và liva-sim...');
      await pairViaLoopbackWs({
        bridgePort: opts.bridgePort,
        token,
        simPort: sim.simPort,
        pairingCode: sim.pairingCode,
        serverFp: sim.serverFp,
        timeoutMs: opts.timeoutMs,
      });
      paired = true;
    }

    const url = buildDemoUrl(opts.bridgePort, opts.profile);
    console.log(
      formatReadyBanner({
        url,
        simPort: sim.simPort,
        bridgePort: opts.bridgePort,
        paired,
        profile: opts.profile,
        serverFp: sim.serverFp,
      })
    );

    if (opts.smoke) {
      await cleanup();
      return;
    }

    if (!opts.noOpen) {
      const spec = browserOpenSpec(url);
      execFile(spec.command, spec.args, { windowsHide: true }, (err) => {
        if (err) {
          console.error(`[cup-demo] Không mở được trình duyệt tự động (${err.message}). Hãy mở thủ công: ${url}`);
        }
      });
    }

    await new Promise((resolve) => {
      const onSignal = (sig) => {
        console.error(`\n[cup-demo] Nhận tín hiệu ${sig}, đang tắt sạch cốc ảo...`);
        resolve();
      };
      process.once('SIGINT', () => onSignal('SIGINT'));
      process.once('SIGTERM', () => onSignal('SIGTERM'));
      simChild.once('exit', (code) => {
        if (!cleanedUp) {
          console.error(`[cup-demo] liva-sim đã dừng (code=${code}), đang đóng phiên demo.`);
          resolve();
        }
      });
      bridgeChild.once('exit', (code) => {
        if (!cleanedUp) {
          const detail = bridgeErrors.length > 0 ? ` (${bridgeErrors.join(' | ')})` : '';
          console.error(`[cup-demo] liva-cup-bridge đã dừng (code=${code})${detail}, đang đóng phiên demo.`);
          resolve();
        }
      });
    });

    await cleanup();
  } catch (err) {
    await cleanup();
    throw err;
  }
}

const isMain =
  Boolean(process.argv[1]) && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMain) {
  let opts;
  try {
    opts = parseArgs(process.argv.slice(2));
  } catch (err) {
    console.error(`[cup-demo] Lỗi tham số: ${err.message}`);
    console.error('Chạy `npm run cup:demo -- --help` để xem hướng dẫn.');
    process.exit(2);
  }

  if (opts.help) {
    console.log(usageText());
    process.exit(0);
  }

  runCupDemo(opts).catch((err) => {
    console.error(`[cup-demo] LỖI: ${err.message}`);
    process.exit(1);
  });
}
