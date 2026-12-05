#!/usr/bin/env node
// e2e-live-models.mjs — kiểm NỘI DUNG TTS và vision với model thật (G3.7 đuôi).
//
// Script anh em của `scripts/e2e-gateway-ci.mjs`:
//   - TTS: bật bề mặt OpenAI cục bộ trên cổng loopback tạm (`LIVA_OPENAI_PORT`),
//     gọi `POST /v1/audio/speech` (cùng đường `TtsManager::synthesis_plan` ->
//     `plan.synthesize` với `voice:tts_speak` nhưng trả WAV thật thay vì chỉ
//     đẩy ra loa) rồi kiểm định dạng WAV, sample rate khớp backend đang nạp,
//     độ dài hợp lý, và tín hiệu không im lặng (RMS + đỉnh + tỉ lệ mẫu khác 0).
//   - Vision: sinh ảnh PNG 256x256 cố định (nửa trái đỏ #E01818, nửa phải vàng
//     #F5D014), gọi `vision:ask` qua IPC stdin (`temperature: 0`), rồi kiểm câu
//     trả lời chứa đủ hai nhóm từ khoá màu biết trước (EN hoặc VI).
//   - Thiếu model nào thì BỎ QUA phần đó và ghi rõ lý do thay vì báo xanh giả
//     hay làm đỏ máy không có model.
//
// Cách dùng:
//   node scripts/e2e-live-models.mjs                     # binary debug, cwd repo
//   node scripts/e2e-live-models.mjs --release           # binary release
//   node scripts/e2e-live-models.mjs --bin <exe> --cwd <thư mục chứa models+data>
//   node scripts/e2e-live-models.mjs --vision-expect purple,cyan  # ghi đè từ khoá vision (tiện chạy NC)
//   node scripts/e2e-live-models.mjs --require-live               # trượt nếu TTS hoặc vision bị bỏ qua do thiếu model
//   node scripts/e2e-live-models.mjs --json                       # in thêm JSON tổng kết
//
// Thoát 1 nếu có phép kiểm ĐÃ CHẠY nào trượt. Thoát 0 nếu mọi phép đã chạy đều
// đạt (kể cả khi một hoặc cả hai phần bị bỏ qua do thiếu model).

import { spawn } from 'node:child_process'
import crypto from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import net from 'node:net'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import zlib from 'node:zlib'

const ROOT = path.resolve(import.meta.dirname, '..')

// eslint-disable-next-line no-control-regex
const ANSI_RE = /\x1b\[[0-9;]*m/g

// Câu một mệnh đề không dấu phẩy giữa câu: `EspeakDaemon::phonemize`
// (`liva-native-core/src/tts/espeak.rs:151`) hiện chỉ đọc một dòng đầu ra của
// `espeak-ng`, mà `espeak-ng` xuống dòng ở mỗi dấu phẩy. Dùng một mệnh đề giúp
// kiểm đủ câu trên cả VieNeu lẫn Piper; lỗi cắt mệnh đề được báo riêng.
export const DEFAULT_TTS_TEXT =
  'Xin chào tôi là trợ lý giọng nói trên máy tính của bạn.'

export const DEFAULT_VISION_PROMPT =
  'What are the two solid colors shown in this image? Reply briefly with only the color names in English.'

export const ALLOWED_TTS_SAMPLE_RATES = [16000, 22050, 24000, 48000]

export const DEFAULT_VISION_KEYWORDS = [
  {
    name: 'red',
    pattern: /\b(?:red|crimson|scarlet)\b|(?<![\p{L}\p{N}])đỏ(?![\p{L}\p{N}])/iu,
  },
  {
    name: 'yellow',
    pattern: /\b(?:yellow|gold|amber)\b|(?<![\p{L}\p{N}])vàng(?![\p{L}\p{N}])/iu,
  },
]

function escapeRegex(str) {
  return str.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/**
 * Phân tích danh sách từ khoá vision truyền qua `--vision-expect k1,k2,...`
 * thành các nhóm kiểm khớp theo ranh giới chữ/số Unicode (tiện kiểm thử NC
 * mà không cần sửa mã nguồn). Trả `DEFAULT_VISION_KEYWORDS` nếu đầu vào rỗng.
 */
export function parseVisionExpectGroups(raw) {
  if (raw === null || raw === undefined || String(raw).trim() === '') {
    return DEFAULT_VISION_KEYWORDS
  }
  const tokens = String(raw)
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
  if (tokens.length === 0) {
    throw new Error('--vision-expect không chứa từ khoá hợp lệ nào')
  }
  return tokens.map((token) => ({
    name: token,
    pattern: new RegExp(`(?<![\\p{L}\\p{N}])${escapeRegex(token)}(?![\\p{L}\\p{N}])`, 'iu'),
  }))
}

/**
 * Kiểm tra điều kiện `--require-live`: trả danh sách lỗi nếu TTS hoặc vision bị bỏ qua.
 */
export function evaluateRequireLive(summary, requireLive = false) {
  if (!requireLive) return []
  const errors = []
  if (summary?.tts?.status !== 'passed') {
    errors.push(`TTS chưa đạt với model thật (status=${summary?.tts?.status ?? 'unknown'})`)
  }
  if (summary?.vision?.status !== 'passed') {
    errors.push(`Vision chưa đạt với model thật (status=${summary?.vision?.status ?? 'unknown'})`)
  }
  return errors
}

const VISION_REJECT_RE =
  /Simulated response|You are LIVA|No model loaded|No mmproj|cannot view images|unable to see/i

/** Gỡ mã màu ANSI của `tracing-subscriber` để khớp regex ổn định trên stderr. */
export function stripAnsi(text) {
  return String(text ?? '').replace(ANSI_RE, '')
}

/**
 * Resolve đường dẫn tương đối giống `paths::resolve_resource_path`:
 * tuyệt đối giữ nguyên; tương đối thử `workdir`, `..`, `../..`, `LIVA_HOME`.
 */
function findExistingResource(relOrAbs, workdir, env = process.env) {
  const trimmed = String(relOrAbs ?? '').trim()
  if (!trimmed) return null
  if (path.isAbsolute(trimmed)) {
    return fs.existsSync(trimmed) ? trimmed : null
  }
  const bases = [
    workdir,
    path.resolve(workdir, '..'),
    path.resolve(workdir, '../..'),
  ]
  const livaHome = String(env.LIVA_HOME ?? '').trim()
  if (livaHome) bases.push(livaHome)
  for (const base of bases) {
    const candidate = path.resolve(base, trimmed)
    if (fs.existsSync(candidate)) return candidate
  }
  return null
}

/**
 * Xác định backend TTS thực sự sẵn sàng theo thứ tự ưu tiên runtime:
 * VieNeu (48 kHz) → Piper (sample rate từ log nạp giọng, thường 22050 Hz) → Kokoro (24 kHz).
 *
 * Trả `null` khi không có backend TTS nào có model trên máy (bỏ qua sạch).
 */
export function detectTtsBackendFromLogs(stderr, env = process.env, workdir = ROOT) {
  const clean = stripAnsi(stderr)

  const vieneuMatch = /VieNeu-TTS premium tier enabled \(voice '([^']+)'\)/.exec(clean)
  if (vieneuMatch) {
    return {
      backend: 'vieneu',
      detail: `voice '${vieneuMatch[1]}'`,
      expectedSampleRate: 48000,
      source: 'stderr',
    }
  }

  const piperRe = /Loaded Piper voice\s+(.+?)\s+\((\d+)\s*Hz\)/g
  const piperVoices = []
  let m
  while ((m = piperRe.exec(clean)) !== null) {
    piperVoices.push({ path: m[1].trim(), sampleRate: Number(m[2]) })
  }
  if (piperVoices.length > 0) {
    // Mặc định văn bản kiểm thử là tiếng Việt nên ưu tiên giọng `vi*` nếu có.
    const picked =
      piperVoices.find((v) => /(?:^|[\\/])vi/i.test(v.path.replace(/^"|"$/g, ''))) ||
      piperVoices[0]
    return {
      backend: 'piper',
      detail: `${picked.path} (${picked.sampleRate} Hz)`,
      expectedSampleRate: picked.sampleRate,
      source: 'stderr',
    }
  }

  // Kokoro nạp lười khi gọi lần đầu; chỉ coi là có khi CẢ file model và voice .bin đều tồn tại.
  const kokoroModel = findExistingResource(
    env.LIVA_TTS_MODEL_PATH || 'models/kokoro-v1.0.onnx',
    workdir,
    env,
  )
  const kokoroVoice = findExistingResource(
    env.LIVA_TTS_VOICE_PATH || 'models/af_heart.bin',
    workdir,
    env,
  )
  if (kokoroModel && kokoroVoice) {
    return {
      backend: 'kokoro',
      detail: `${path.basename(kokoroModel)} + ${path.basename(kokoroVoice)}`,
      expectedSampleRate: 24000,
      source: 'disk',
    }
  }

  return null
}

/**
 * Phân tích buffer WAV 16-bit PCM (walk đúng danh sách RIFF sub-chunk).
 * Tính độ dài (giây), RMS, đỉnh biên độ (0..1) và tỉ lệ mẫu khác 0.
 */
export function parseWav(buffer) {
  if (!Buffer.isBuffer(buffer) && !(buffer instanceof Uint8Array)) {
    return { ok: false, error: 'Đầu vào không phải Buffer/Uint8Array' }
  }
  const buf = Buffer.isBuffer(buffer) ? buffer : Buffer.from(buffer)
  if (buf.length < 44) {
    return { ok: false, error: `WAV quá ngắn (${buf.length} byte < 44)` }
  }
  if (buf.toString('ascii', 0, 4) !== 'RIFF') {
    return { ok: false, error: 'Thiếu chữ ký RIFF ở byte 0..4' }
  }
  if (buf.toString('ascii', 8, 12) !== 'WAVE') {
    return { ok: false, error: 'Thiếu chữ ký WAVE ở byte 8..12' }
  }

  let fmt = null
  let dataChunk = null
  let offset = 12
  while (offset + 8 <= buf.length) {
    const id = buf.toString('ascii', offset, offset + 4)
    const size = buf.readUInt32LE(offset + 4)
    const payloadStart = offset + 8
    const payloadEnd = payloadStart + size
    if (payloadEnd > buf.length) {
      return {
        ok: false,
        error: `Chunk '${id}' khai ${size} byte nhưng vượt độ dài buffer (${buf.length})`,
      }
    }
    if (id === 'fmt ') {
      if (size < 16) {
        return { ok: false, error: `Chunk fmt quá ngắn (${size} byte < 16)` }
      }
      fmt = {
        audioFormat: buf.readUInt16LE(payloadStart),
        numChannels: buf.readUInt16LE(payloadStart + 2),
        sampleRate: buf.readUInt32LE(payloadStart + 4),
        byteRate: buf.readUInt32LE(payloadStart + 8),
        blockAlign: buf.readUInt16LE(payloadStart + 12),
        bitsPerSample: buf.readUInt16LE(payloadStart + 14),
      }
    } else if (id === 'data') {
      dataChunk = { offset: payloadStart, size }
    }
    // RIFF yêu cầu chunk lẻ byte có 1 byte đệm chẵn.
    offset = payloadEnd + (size % 2)
  }

  if (!fmt) return { ok: false, error: 'Thiếu chunk fmt' }
  if (!dataChunk) return { ok: false, error: 'Thiếu chunk data' }
  if (fmt.audioFormat !== 1) {
    return { ok: false, error: `audioFormat=${fmt.audioFormat} (cần 1 = PCM không nén)` }
  }
  if (fmt.numChannels !== 1) {
    return { ok: false, error: `numChannels=${fmt.numChannels} (cần 1 = mono)` }
  }
  if (fmt.bitsPerSample !== 16) {
    return { ok: false, error: `bitsPerSample=${fmt.bitsPerSample} (cần 16-bit)` }
  }
  if (fmt.sampleRate === 0) {
    return { ok: false, error: 'sampleRate=0 không hợp lệ' }
  }
  if (dataChunk.size === 0 || dataChunk.size % 2 !== 0) {
    return {
      ok: false,
      error: `Kích thước chunk data không hợp lệ (${dataChunk.size} byte)`,
    }
  }

  const sampleCount = dataChunk.size / 2
  let sumSq = 0
  let peak = 0
  let nonZero = 0
  for (let i = 0; i < sampleCount; i++) {
    const raw = buf.readInt16LE(dataChunk.offset + i * 2)
    if (raw !== 0) nonZero += 1
    const norm = Math.abs(raw) / 32768
    sumSq += norm * norm
    if (norm > peak) peak = norm
  }

  const rms = Math.sqrt(sumSq / sampleCount)
  const durationSec = sampleCount / fmt.sampleRate
  const nonZeroRatio = nonZero / sampleCount

  return {
    ok: true,
    ...fmt,
    dataOffset: dataChunk.offset,
    dataSize: dataChunk.size,
    sampleCount,
    durationSec,
    rms,
    peak,
    nonZeroRatio,
  }
}

/**
 * Kiểm chất lượng âm thanh TTS: định dạng WAV, sample rate, độ dài hợp lý, không im lặng.
 */
export function validateTtsWav(buffer, options = {}) {
  const {
    expectedSampleRate = null,
    allowedSampleRates = ALLOWED_TTS_SAMPLE_RATES,
    minDurationSec = 0.4,
    maxDurationSec = 20.0,
    minRms = 0.005,
    minPeak = 0.05,
    minNonZeroRatio = 0.15,
  } = options

  const parsed = parseWav(buffer)
  if (!parsed.ok) {
    return {
      ok: false,
      metrics: null,
      checks: {
        headerValid: false,
        sampleRateValid: false,
        durationValid: false,
        notSilent: false,
      },
      errors: [parsed.error],
    }
  }

  const errors = []
  const rateAllowed = allowedSampleRates.includes(parsed.sampleRate)
  const rateMatchesExpected =
    expectedSampleRate === null || parsed.sampleRate === expectedSampleRate
  const sampleRateValid = rateAllowed && rateMatchesExpected
  if (!sampleRateValid) {
    errors.push(
      `sampleRate=${parsed.sampleRate} Hz không khớp (cho phép: ${allowedSampleRates.join('/')}${
        expectedSampleRate !== null ? `, kỳ vọng backend: ${expectedSampleRate} Hz` : ''
      })`,
    )
  }

  const durationValid =
    parsed.durationSec >= minDurationSec && parsed.durationSec <= maxDurationSec
  if (!durationValid) {
    errors.push(
      `độ dài ${parsed.durationSec.toFixed(3)}s nằm ngoài khoảng [${minDurationSec}, ${maxDurationSec}]s`,
    )
  }

  const notSilent =
    parsed.rms >= minRms &&
    parsed.peak >= minPeak &&
    parsed.nonZeroRatio >= minNonZeroRatio
  if (!notSilent) {
    errors.push(
      `âm thanh quá nhỏ hoặc im lặng (rms=${parsed.rms.toFixed(4)} < ${minRms}, peak=${parsed.peak.toFixed(4)} < ${minPeak}, nonZero=${(parsed.nonZeroRatio * 100).toFixed(1)}%)`,
    )
  }

  return {
    ok: errors.length === 0,
    metrics: parsed,
    checks: {
      headerValid: true,
      sampleRateValid,
      durationValid,
      notSilent,
    },
    errors,
  }
}

// ─── Sinh PNG cố định không phụ thuộc thư viện ngoài ────────────────────────

const CRC32_TABLE = (() => {
  const table = new Uint32Array(256)
  for (let n = 0; n < 256; n++) {
    let c = n
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    }
    table[n] = c >>> 0
  }
  return table
})()

function crc32(bytes) {
  let c = 0xffffffff
  for (let i = 0; i < bytes.length; i++) {
    c = CRC32_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8)
  }
  return (c ^ 0xffffffff) >>> 0
}

function makePngChunk(type, data) {
  const typeBuf = Buffer.from(type, 'ascii')
  const lenBuf = Buffer.alloc(4)
  lenBuf.writeUInt32BE(data.length, 0)
  const crcInput = Buffer.concat([typeBuf, data])
  const crcBuf = Buffer.alloc(4)
  crcBuf.writeUInt32BE(crc32(crcInput), 0)
  return Buffer.concat([lenBuf, crcInput, crcBuf])
}

/**
 * Sinh ảnh PNG 8-bit RGB cố định: nửa trái đỏ đậm (#E01818), nửa phải vàng đậm (#F5D014).
 * Tất định từng byte, không cần file nhị phân trong git.
 */
export function buildRedYellowTestPng(width = 256, height = 256) {
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])

  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(width, 0)
  ihdr.writeUInt32BE(height, 4)
  ihdr[8] = 8 // bit depth
  ihdr[9] = 2 // color type: Truecolor RGB
  ihdr[10] = 0 // compression
  ihdr[11] = 0 // filter
  ihdr[12] = 0 // interlace

  const rowStride = 1 + width * 3 // 1 filter byte (0 = None) + RGB pixels
  const raw = Buffer.alloc(rowStride * height)
  const splitX = Math.floor(width / 2)
  for (let y = 0; y < height; y++) {
    const rowBase = y * rowStride
    raw[rowBase] = 0
    for (let x = 0; x < width; x++) {
      const px = rowBase + 1 + x * 3
      if (x < splitX) {
        raw[px] = 0xe0
        raw[px + 1] = 0x18
        raw[px + 2] = 0x18
      } else {
        raw[px] = 0xf5
        raw[px + 1] = 0xd0
        raw[px + 2] = 0x14
      }
    }
  }

  const compressed = zlib.deflateSync(raw, { level: 6 })
  return Buffer.concat([
    signature,
    makePngChunk('IHDR', ihdr),
    makePngChunk('IDAT', compressed),
    makePngChunk('IEND', Buffer.alloc(0)),
  ])
}

/**
 * Kiểm câu trả lời `vision:ask` có chứa đủ các nhóm từ khoá màu kỳ vọng
 * và không phải chuỗi giả lập / từ chối.
 */
export function evaluateVisionAnswer(text, expectedGroups = DEFAULT_VISION_KEYWORDS) {
  const content = String(text ?? '').trim()
  if (!content) {
    return {
      ok: false,
      matchedGroups: [],
      missingGroups: expectedGroups.map((g) => g.name),
      rejectedReason: 'Câu trả lời rỗng',
    }
  }
  const rejectHit = VISION_REJECT_RE.exec(content)
  if (rejectHit) {
    return {
      ok: false,
      matchedGroups: [],
      missingGroups: expectedGroups.map((g) => g.name),
      rejectedReason: `Câu trả lời chứa mẫu giả lập/từ chối (${rejectHit[0]})`,
    }
  }

  const matchedGroups = []
  const missingGroups = []
  for (const group of expectedGroups) {
    if (group.pattern.test(content)) matchedGroups.push(group.name)
    else missingGroups.push(group.name)
  }

  return {
    ok: missingGroups.length === 0,
    matchedGroups,
    missingGroups,
    rejectedReason: null,
  }
}

/**
 * Kiểm router model + mmproj có sẵn sàng cho `vision:ask` dựa trên
 * `llm:health_check` và `get_preflight_status`.
 */
export function detectVisionAvailability({ health, preflightItems }) {
  const routerLoaded = health?.model_loaded === true
  const items = Array.isArray(preflightItems) ? preflightItems : []
  const mmprojItem = items.find((item) => /mmproj/i.test(String(item?.name ?? '')))
  const mmprojReady = mmprojItem?.available === true
  const mmprojDetail = mmprojItem
    ? `${mmprojItem.name}: ${mmprojItem.status}`
    : 'không có mục mmproj trong preflight'

  if (!routerLoaded) {
    return {
      available: false,
      routerLoaded,
      mmprojReady,
      mmprojDetail,
      reason: `thiếu router model (model_loaded=${String(health?.model_loaded)})`,
    }
  }
  if (!mmprojReady) {
    return {
      available: false,
      routerLoaded,
      mmprojReady,
      mmprojDetail,
      reason: `thiếu mmproj (${mmprojDetail})`,
    }
  }
  return {
    available: true,
    routerLoaded,
    mmprojReady,
    mmprojDetail,
    reason: null,
  }
}

// ─── Tiện ích mạng cục bộ (không dùng fetch thuần) ──────────────────────────

function allocateLoopbackPort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer()
    srv.unref()
    srv.on('error', reject)
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address()
      const port = typeof addr === 'object' && addr ? addr.port : null
      srv.close((err) => {
        if (err) reject(err)
        else if (!port) reject(new Error('Không cấp phát được cổng loopback'))
        else resolve(port)
      })
    })
  })
}

function httpRequest({ port, method, reqPath, token, body = null, timeoutMs = 120000 }) {
  return new Promise((resolve, reject) => {
    const payload = body !== null ? Buffer.from(body, 'utf8') : null
    const headers = {
      Authorization: `Bearer ${token}`,
      ...(payload
        ? {
            'Content-Type': 'application/json',
            'Content-Length': String(payload.length),
          }
        : {}),
    }
    const req = http.request(
      {
        hostname: '127.0.0.1',
        port,
        path: reqPath,
        method,
        headers,
      },
      (res) => {
        const chunks = []
        res.on('data', (c) => chunks.push(c))
        res.on('end', () => {
          resolve({
            statusCode: res.statusCode ?? 0,
            headers: res.headers,
            body: Buffer.concat(chunks),
          })
        })
      },
    )
    req.setTimeout(timeoutMs, () => {
      req.destroy(new Error(`HTTP timeout sau ${timeoutMs} ms (${method} ${reqPath})`))
    })
    req.on('error', reject)
    if (payload) req.write(payload)
    req.end()
  })
}

async function waitForOpenAiReady(port, token, maxWaitMs = 15000) {
  const deadline = Date.now() + maxWaitMs
  while (Date.now() < deadline) {
    try {
      const res = await httpRequest({
        port,
        method: 'GET',
        reqPath: '/v1/models',
        token,
        timeoutMs: 2000,
      })
      if (res.statusCode === 200) return true
    } catch {
      // Server HTTP khởi chạy nền — đợi thêm.
    }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

// ─── Điểm vào CLI ───────────────────────────────────────────────────────────

async function main() {
  const argv = process.argv.slice(2)
  const lay = (ten) => {
    const i = argv.indexOf(ten)
    return i > -1 ? argv[i + 1] : null
  }

  const profile = argv.includes('--release') ? 'release' : 'debug'
  const binName = process.platform === 'win32' ? 'liva-native-core.exe' : 'liva-native-core'
  const BIN = path.resolve(
    ROOT,
    lay('--bin') || path.join('target', profile, binName),
  )
  const WORKDIR = path.resolve(ROOT, lay('--cwd') || ROOT)
  const TTS_TEXT = lay('--tts-text') || DEFAULT_TTS_TEXT
  const TIMEOUT_MS = Number(lay('--timeout-ms') || 180000)
  const EMIT_JSON = argv.includes('--json')
  const REQUIRE_LIVE = argv.includes('--require-live')
  const VISION_EXPECT_RAW = lay('--vision-expect')
  const VISION_IMAGE_PATH = lay('--vision-image')
  let expectedVisionGroups
  try {
    expectedVisionGroups = parseVisionExpectGroups(VISION_EXPECT_RAW)
  } catch (err) {
    console.error(String(err?.message ?? err))
    process.exit(1)
  }
  let customVisionImageBuf = null
  if (VISION_IMAGE_PATH) {
    const resolvedImg = path.resolve(WORKDIR, VISION_IMAGE_PATH)
    if (!fs.existsSync(resolvedImg)) {
      console.error(`Không thấy ảnh --vision-image: ${resolvedImg}`)
      process.exit(1)
    }
    customVisionImageBuf = fs.readFileSync(resolvedImg)
  }

  if (!fs.existsSync(BIN)) {
    console.error(`Không thấy binary: ${BIN}`)
    console.error(
      `Build trước:  cargo build ${profile === 'release' ? '--release ' : ''}--bin liva-native-core -j 2`,
    )
    process.exit(1)
  }

  const openaiPort = lay('--openai-port')
    ? Number(lay('--openai-port'))
    : await allocateLoopbackPort()
  // Token ngẫu nhiên tạm cho phiên kiểm thử (>= 32 ký tự theo openai_api.rs), không in ra log.
  const openaiToken = crypto.randomBytes(32).toString('hex')

  console.log(`Lõi: ${BIN}`)
  console.log(`CWD: ${WORKDIR}`)
  console.log(`OpenAI loopback port: ${openaiPort}\n`)

  const core = spawn(BIN, [], {
    cwd: WORKDIR,
    stdio: ['pipe', 'pipe', 'pipe'],
    env: {
      ...process.env,
      LIVA_DB_IN_MEMORY: '1',
      LIVA_ENCRYPTION_KEY:
        process.env.LIVA_ENCRYPTION_KEY || '00000000000000000000000000000000',
      LIVA_SERVER_HOST: '127.0.0.1',
      LIVA_OPENAI_PORT: String(openaiPort),
      LIVA_OPENAI_TOKEN: openaiToken,
      RUST_LOG: process.env.RUST_LOG || 'info',
    },
  })

  let stderr = ''
  core.stderr.on('data', (d) => {
    stderr += d.toString()
  })

  const choTraLoi = new Map()
  let dem = 0
  let buf = ''
  core.stdout.on('data', (d) => {
    buf += d.toString()
    let i
    while ((i = buf.indexOf('\n')) >= 0) {
      const dong = buf.slice(0, i).trim()
      buf = buf.slice(i + 1)
      if (!dong || !dong.startsWith('{')) continue
      let m
      try {
        m = JSON.parse(dong)
      } catch {
        continue
      }
      const xong = choTraLoi.get(m?.id)
      if (xong) {
        choTraLoi.delete(m.id)
        xong(m)
      }
    }
  })

  const goi = (command, payload = {}, timeoutMs = 30000) =>
    new Promise((resolve) => {
      const id = `live-${++dem}`
      const hen = setTimeout(() => {
        choTraLoi.delete(id)
        resolve({ id, status: 'timeout' })
      }, timeoutMs)
      choTraLoi.set(id, (m) => {
        clearTimeout(hen)
        resolve(m)
      })
      core.stdin.write(JSON.stringify({ id, command, payload }) + '\n')
    })

  let dangTat = false
  const tat = () => {
    if (dangTat) return
    dangTat = true
    try {
      core.stdin.end()
    } catch {
      /* đã đóng */
    }
    try {
      core.kill('SIGKILL')
    } catch {
      /* đã chết */
    }
  }
  process.on('exit', tat)
  process.on('SIGINT', () => process.exit(130))
  core.on('exit', (ma) => {
    if (!dangTat) {
      console.error(`\nLõi thoát sớm (mã ${ma}) — không chạy tiếp được.`)
      const vet = stripAnsi(stderr)
        .split('\n')
        .filter((l) => /panicked|error/i.test(l))
        .slice(-5)
      if (vet.length) console.error(vet.join('\n'))
      process.exit(1)
    }
  })

  const ket = []
  const ghi = (ten, dat, chiTiet = '') => {
    ket.push({ ten, dat, chiTiet })
    console.log(`${dat ? '✅' : '❌'} ${ten}${chiTiet ? ` — ${chiTiet}` : ''}`)
  }
  const loi = (m) => String(m?.error ?? m?.status ?? '')

  // 1. Khởi động IPC và đợi router autoload quyết định.
  const t0 = Date.now()
  let suc = { status: 'timeout' }
  while (Date.now() - t0 < 120000) {
    suc = await goi('llm:health_check', {}, 5000)
    if (suc.status !== 'timeout') break
  }
  ghi('Lõi khởi động và trả lời qua stdin', suc.status === 'ok', `${Date.now() - t0} ms`)
  if (suc.status !== 'ok') {
    tat()
    process.exit(1)
  }

  const quyetDinh =
    /Router model loaded|Failed to load router model|Từ chối nạp router model|skipping router model load/
  for (let i = 0; i < 360 && !quyetDinh.test(stripAnsi(stderr)); i++) {
    await new Promise((r) => setTimeout(r, 500))
  }

  const health = (await goi('llm:health_check', {}, 10000))?.data ?? null
  const preflight = (await goi('get_preflight_status', {}, 15000))?.data ?? null
  const preflightItems = Array.isArray(preflight?.items) ? preflight.items : []

  const summary = {
    binary: BIN,
    workdir: WORKDIR,
    profile,
    tts: { status: 'skipped' },
    vision: { status: 'skipped' },
  }

  // 2. TTS content check qua POST /v1/audio/speech.
  const ttsBackend = detectTtsBackendFromLogs(stderr, process.env, WORKDIR)
  if (!ttsBackend) {
    console.log(
      '⏭️  bỏ qua TTS: thiếu model TTS (không nạp được VieNeu/Piper và không thấy Kokoro trên đĩa)',
    )
    summary.tts = { status: 'skipped', reason: 'no_tts_model' }
  } else {
    const apiUp = await waitForOpenAiReady(openaiPort, openaiToken, 15000)
    ghi(
      'OpenAI loopback /v1/models sẵn sàng cho kiểm TTS',
      apiUp,
      `port=${openaiPort} backend=${ttsBackend.backend} (${ttsBackend.detail})`,
    )
    if (apiUp) {
      const tTts = Date.now()
      try {
        const res = await httpRequest({
          port: openaiPort,
          method: 'POST',
          reqPath: '/v1/audio/speech',
          token: openaiToken,
          body: JSON.stringify({ input: TTS_TEXT, response_format: 'wav' }),
          timeoutMs: TIMEOUT_MS,
        })
        const dtTts = Date.now() - tTts
        const contentType = String(res.headers['content-type'] ?? '')
        const httpOk = res.statusCode === 200 && contentType.includes('audio/wav')
        ghi(
          'TTS POST /v1/audio/speech trả HTTP 200 audio/wav',
          httpOk,
          `status=${res.statusCode} content-type=${contentType} bytes=${res.body.length} (${dtTts} ms)`,
        )

        const val = validateTtsWav(res.body, {
          expectedSampleRate: ttsBackend.expectedSampleRate,
        })
        const m = val.metrics
        ghi(
          'TTS WAV header hợp lệ (RIFF/WAVE 16-bit mono PCM)',
          val.checks.headerValid,
          m
            ? `${m.sampleCount} mẫu, ${m.bitsPerSample}-bit, ${m.numChannels} ch`
            : val.errors[0] ?? '',
        )
        ghi(
          'TTS đúng sample rate của backend đang nạp',
          val.checks.sampleRateValid,
          m
            ? `đo=${m.sampleRate} Hz, kỳ vọng=${ttsBackend.expectedSampleRate} Hz (${ttsBackend.backend})`
            : 'không đọc được header',
        )
        ghi(
          'TTS độ dài âm thanh hợp lý (0.4s..20.0s)',
          val.checks.durationValid,
          m ? `${m.durationSec.toFixed(3)} s` : 'không đọc được header',
        )
        ghi(
          'TTS không im lặng (RMS >= 0.005, peak >= 0.05, nonZero >= 15%)',
          val.checks.notSilent,
          m
            ? `rms=${m.rms.toFixed(4)} peak=${m.peak.toFixed(4)} nonZero=${(m.nonZeroRatio * 100).toFixed(1)}%`
            : 'không đọc được header',
        )
        summary.tts = {
          status: httpOk && val.ok ? 'passed' : 'failed',
          backend: ttsBackend.backend,
          detail: ttsBackend.detail,
          elapsedMs: dtTts,
          bytes: res.body.length,
          sampleRate: m?.sampleRate ?? null,
          expectedSampleRate: ttsBackend.expectedSampleRate,
          durationSec: m ? Number(m.durationSec.toFixed(3)) : null,
          rms: m ? Number(m.rms.toFixed(4)) : null,
          peak: m ? Number(m.peak.toFixed(4)) : null,
          nonZeroRatio: m ? Number(m.nonZeroRatio.toFixed(4)) : null,
          errors: val.errors,
        }
      } catch (err) {
        ghi('TTS POST /v1/audio/speech hoàn tất', false, String(err?.message ?? err))
        summary.tts = {
          status: 'failed',
          backend: ttsBackend.backend,
          error: String(err?.message ?? err),
        }
      }
    } else {
      summary.tts = {
        status: 'failed',
        backend: ttsBackend.backend,
        error: 'OpenAI loopback /v1/models không sẵn sàng sau 15s',
      }
    }
  }

  // 3. Vision content check qua IPC `vision:ask` trên ảnh PNG cố định (đỏ + vàng).
  const visionAvail = detectVisionAvailability({ health, preflightItems })
  if (!visionAvail.available) {
    console.log(`⏭️  bỏ qua vision: ${visionAvail.reason}`)
    summary.vision = { status: 'skipped', reason: visionAvail.reason }
  } else {
    const pngBuf = customVisionImageBuf ?? buildRedYellowTestPng(256, 256)
    const tVis = Date.now()
    const vis = await goi(
      'vision:ask',
      {
        question: DEFAULT_VISION_PROMPT,
        image: pngBuf.toString('base64'),
        temperature: 0.0,
        top_p: 0.9,
      },
      TIMEOUT_MS,
    )
    const dtVis = Date.now() - tVis
    const answerText = String(vis?.data?.text ?? '')
    const rpcOk = vis.status === 'ok' && answerText.trim().length > 0
    ghi(
      'vision:ask trên ảnh cố định trả câu trả lời thật',
      rpcOk,
      rpcOk
        ? `${dtVis} ms — ${JSON.stringify(answerText.replace(/\s+/g, ' ').slice(0, 100))}`
        : `${dtVis} ms — lỗi: ${loi(vis)}`,
    )
    const evalRes = evaluateVisionAnswer(answerText, expectedVisionGroups)
    const expectNames = expectedVisionGroups.map((g) => g.name).join(' + ')
    ghi(
      `vision:ask khớp đủ từ khoá mong đợi (${expectNames})`,
      rpcOk && evalRes.ok,
      evalRes.ok
        ? `khớp=[${evalRes.matchedGroups.join(', ')}]`
        : evalRes.rejectedReason || `thiếu=[${evalRes.missingGroups.join(', ')}]`,
    )
    summary.vision = {
      status: rpcOk && evalRes.ok ? 'passed' : 'failed',
      elapsedMs: dtVis,
      pngBytes: pngBuf.length,
      expectedGroups: expectedVisionGroups.map((g) => g.name),
      answer: answerText.trim(),
      matchedGroups: evalRes.matchedGroups,
      missingGroups: evalRes.missingGroups,
      rejectedReason: evalRes.rejectedReason,
      error: rpcOk ? null : loi(vis),
    }
  }

  // 4. Kiểm cờ --require-live (nếu bật, không cho phép bỏ qua do thiếu model).
  if (REQUIRE_LIVE) {
    const liveErrors = evaluateRequireLive(summary, true)
    ghi(
      'Cả TTS và vision đều chạy đạt với model thật (--require-live)',
      liveErrors.length === 0,
      liveErrors.join('; '),
    )
  }

  // 5. Không panic trong suốt phiên.
  const panics = stripAnsi(stderr)
    .split('\n')
    .filter((l) => /panicked at|Cannot block the current thread/.test(l))
  ghi('stderr không có panic', panics.length === 0, panics[0] ?? '')

  const truot = ket.filter((x) => !x.dat).length
  console.log(
    `\n${ket.length - truot}/${ket.length} đạt (TTS: ${summary.tts.status}, vision: ${summary.vision.status})`,
  )
  if (EMIT_JSON) {
    console.log('\n--- JSON ---')
    console.log(JSON.stringify(summary, null, 2))
  }

  tat()
  process.exit(truot > 0 ? 1 : 0)
}

const isMain =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)

if (isMain) {
  await main()
}
