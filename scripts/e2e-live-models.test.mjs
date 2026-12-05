// Unit tests cho scripts/e2e-live-models.mjs (G3.7 đuôi).
// Không cần model thật hay binary lõi: kiểm trực tiếp parser WAV, ngưỡng chất
// lượng âm thanh, bộ dò backend TTS từ stderr có ANSI, bộ sinh PNG cố định,
// bộ kiểm từ khoá vision (kèm đối chứng âm), và bộ dò sẵn sàng vision.

import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import {
  DEFAULT_VISION_KEYWORDS,
  buildRedYellowTestPng,
  detectTtsBackendFromLogs,
  detectVisionAvailability,
  evaluateRequireLive,
  evaluateVisionAnswer,
  parseVisionExpectGroups,
  parseWav,
  stripAnsi,
  validateTtsWav,
} from './e2e-live-models.mjs'

/** Dựng WAV 16-bit mono hợp lệ giống `openai_api::wav_tu_f32` (hoặc chèn extra chunk). */
function makePcm16Wav({ sampleRate = 22050, samples = [], extraChunks = [] } = {}) {
  const numChannels = 1
  const bitsPerSample = 16
  const byteRate = sampleRate * numChannels * (bitsPerSample / 8)
  const blockAlign = numChannels * (bitsPerSample / 8)
  const dataSize = samples.length * 2

  const fmtBody = Buffer.alloc(16)
  fmtBody.writeUInt16LE(1, 0) // PCM
  fmtBody.writeUInt16LE(numChannels, 2)
  fmtBody.writeUInt32LE(sampleRate, 4)
  fmtBody.writeUInt32LE(byteRate, 8)
  fmtBody.writeUInt16LE(blockAlign, 12)
  fmtBody.writeUInt16LE(bitsPerSample, 14)

  const fmtChunk = Buffer.concat([Buffer.from('fmt '), uint32le(16), fmtBody])

  const dataBody = Buffer.alloc(dataSize)
  for (let i = 0; i < samples.length; i++) {
    const clamped = Math.max(-1, Math.min(1, samples[i]))
    dataBody.writeInt16LE(Math.round(clamped * 32767), i * 2)
  }
  const dataChunk = Buffer.concat([Buffer.from('data'), uint32le(dataSize), dataBody])

  const extra = extraChunks.map(({ id, body }) => {
    const pad = body.length % 2 === 1 ? Buffer.from([0]) : Buffer.alloc(0)
    return Buffer.concat([Buffer.from(id, 'ascii'), uint32le(body.length), body, pad])
  })

  const payload = Buffer.concat([Buffer.from('WAVE'), fmtChunk, ...extra, dataChunk])
  return Buffer.concat([Buffer.from('RIFF'), uint32le(payload.length), payload])
}

function uint32le(n) {
  const b = Buffer.alloc(4)
  b.writeUInt32LE(n, 0)
  return b
}

function makeSineSamples(sampleRate, durationSec, freqHz = 440, amplitude = 0.4) {
  const count = Math.round(sampleRate * durationSec)
  const out = new Array(count)
  for (let i = 0; i < count; i++) {
    out[i] = amplitude * Math.sin((2 * Math.PI * freqHz * i) / sampleRate)
  }
  return out
}

test('parseWav & validateTtsWav: chấp nhận WAV PCM 16-bit mono hợp lệ (Piper 22050 & VieNeu 48000)', () => {
  const wavPiper = makePcm16Wav({
    sampleRate: 22050,
    samples: makeSineSamples(22050, 1.5, 440, 0.35),
  })
  const resPiper = validateTtsWav(wavPiper, { expectedSampleRate: 22050 })
  assert.equal(resPiper.ok, true, resPiper.errors.join('; '))
  assert.equal(resPiper.metrics.sampleRate, 22050)
  assert.ok(Math.abs(resPiper.metrics.durationSec - 1.5) < 0.001)
  assert.ok(resPiper.metrics.rms > 0.2)
  assert.ok(resPiper.metrics.peak > 0.34)

  const wavVieNeu = makePcm16Wav({
    sampleRate: 48000,
    samples: makeSineSamples(48000, 2.0, 300, 0.25),
    extraChunks: [{ id: 'LIST', body: Buffer.from('odd') }], // 3 byte → cần padding 1 byte
  })
  const resVieNeu = validateTtsWav(wavVieNeu, { expectedSampleRate: 48000 })
  assert.equal(resVieNeu.ok, true, resVieNeu.errors.join('; '))
  assert.equal(resVieNeu.metrics.sampleRate, 48000)
})

test('validateTtsWav đối chứng âm: từ chối im lặng, sai sample rate, quá ngắn, và header hỏng', () => {
  // 1. Âm thanh toàn 0 (im lặng tuyệt đối)
  const silent = makePcm16Wav({
    sampleRate: 22050,
    samples: new Array(22050).fill(0),
  })
  const resSilent = validateTtsWav(silent, { expectedSampleRate: 22050 })
  assert.equal(resSilent.ok, false)
  assert.equal(resSilent.checks.headerValid, true)
  assert.equal(resSilent.checks.notSilent, false)

  // 2. Sai sample rate so với backend đang nạp (VieNeu 48kHz nhưng WAV ghi 24kHz)
  const wrongRate = makePcm16Wav({
    sampleRate: 24000,
    samples: makeSineSamples(24000, 1.2, 440, 0.4),
  })
  const resRate = validateTtsWav(wrongRate, { expectedSampleRate: 48000 })
  assert.equal(resRate.ok, false)
  assert.equal(resRate.checks.sampleRateValid, false)

  // 3. Quá ngắn (0.1 giây)
  const tooShort = makePcm16Wav({
    sampleRate: 22050,
    samples: makeSineSamples(22050, 0.1, 440, 0.4),
  })
  const resShort = validateTtsWav(tooShort, { expectedSampleRate: 22050 })
  assert.equal(resShort.ok, false)
  assert.equal(resShort.checks.durationValid, false)

  // 4. Dữ liệu không phải WAV
  const bad = parseWav(Buffer.from('{"error":"not a wav"}'))
  assert.equal(bad.ok, false)
})

test('detectTtsBackendFromLogs: ưu tiên VieNeu → Piper (có ANSI) → Kokoro trên đĩa → null khi thiếu', () => {
  const ESC = '\x1b'
  const tmpEmpty = fs.mkdtempSync(path.join(os.tmpdir(), 'liva-live-empty-'))
  try {
    // 1. Có cả VieNeu và Piper trên stderr (kèm ANSI) → VieNeu thắng (48 kHz)
    const stderrVieNeu = [
      `${ESC}[2m2026-12-02T07:00:00Z${ESC}[0m ${ESC}[32m INFO${ESC}[0m liva_native_core::tts: Loaded Piper voice "models/piper/vi_VN-vais1000-medium.onnx" (22050 Hz)`,
      `${ESC}[2m2026-12-02T07:00:01Z${ESC}[0m ${ESC}[32m INFO${ESC}[0m liva_native_core::tts: VieNeu-TTS premium tier enabled (voice 'Trúc Ly')`,
    ].join('\n')
    const d1 = detectTtsBackendFromLogs(stderrVieNeu, {}, tmpEmpty)
    assert.equal(d1?.backend, 'vieneu')
    assert.equal(d1?.expectedSampleRate, 48000)

    // 2. Chỉ có Piper EN và VI → chọn giọng VI và đọc đúng Hz từ log
    const stderrPiper = [
      `INFO Loaded Piper voice "models/piper/en_US-lessac-medium.onnx" (22050 Hz)`,
      `INFO Loaded Piper voice "models/piper/vi_VN-vais1000-medium.onnx" (22050 Hz)`,
    ].join('\n')
    const d2 = detectTtsBackendFromLogs(stderrPiper, {}, tmpEmpty)
    assert.equal(d2?.backend, 'piper')
    assert.equal(d2?.expectedSampleRate, 22050)
    assert.match(d2?.detail ?? '', /vi_VN/)

    // 3. Không có trên stderr và không có Kokoro trên đĩa → null (bỏ qua sạch)
    const d3 = detectTtsBackendFromLogs('INFO boot ok\n', {}, tmpEmpty)
    assert.equal(d3, null)

    // 4. Có đủ cả 2 file Kokoro trên đĩa → phát hiện kokoro 24 kHz
    const modelsDir = path.join(tmpEmpty, 'models')
    fs.mkdirSync(modelsDir, { recursive: true })
    fs.writeFileSync(path.join(modelsDir, 'kokoro-v1.0.onnx'), 'stub')
    fs.writeFileSync(path.join(modelsDir, 'af_heart.bin'), 'stub')
    const d4 = detectTtsBackendFromLogs('INFO boot ok\n', {}, tmpEmpty)
    assert.equal(d4?.backend, 'kokoro')
    assert.equal(d4?.expectedSampleRate, 24000)
  } finally {
    fs.rmSync(tmpEmpty, { recursive: true, force: true })
  }
})

test('buildRedYellowTestPng: sinh PNG 256x256 hợp lệ và tất định', () => {
  const a = buildRedYellowTestPng(256, 256)
  const b = buildRedYellowTestPng(256, 256)
  assert.deepEqual(a, b, 'ảnh sinh ra phải tất định từng byte')
  assert.deepEqual(
    a.subarray(0, 8),
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  )
  assert.equal(a.toString('ascii', 12, 16), 'IHDR')
  assert.equal(a.readUInt32BE(16), 256)
  assert.equal(a.readUInt32BE(20), 256)
  assert.equal(a.toString('ascii', a.length - 8, a.length - 4), 'IEND')
})

test('evaluateVisionAnswer: khớp cả EN và VI, chặn ranh giới từ và đối chứng âm', () => {
  assert.equal(evaluateVisionAnswer('Red and yellow.').ok, true)
  assert.equal(
    evaluateVisionAnswer('Bên trái là màu đỏ, bên phải là màu vàng.').ok,
    true,
  )
  assert.equal(evaluateVisionAnswer('Crimson on the left, gold on the right.').ok, true)

  // Đối chứng âm: thiếu 1 màu
  const onlyRed = evaluateVisionAnswer('The image is solid red.')
  assert.equal(onlyRed.ok, false)
  assert.deepEqual(onlyRed.missingGroups, ['yellow'])

  // Đối chứng âm: chữ "colored" không được khớp "red"
  const falseSubstr = evaluateVisionAnswer('A colored background with bright yellow.')
  assert.equal(falseSubstr.ok, false)
  assert.deepEqual(falseSubstr.missingGroups, ['red'])

  // Đối chứng âm: phản hồi giả lập hoặc từ chối
  const sim = evaluateVisionAnswer('Simulated response: red and yellow')
  assert.equal(sim.ok, false)
  assert.ok(sim.rejectedReason)

  const empty = evaluateVisionAnswer('   ')
  assert.equal(empty.ok, false)
})

test('detectVisionAvailability: chỉ sẵn sàng khi cả router và mmproj đều thật sự sẵn sàng', () => {
  const ready = detectVisionAvailability({
    health: { model_loaded: true },
    preflightItems: [
      { name: 'Model chat (router GGUF)', available: true, status: 'ok' },
      { name: 'Bộ chiếu thị giác (mmproj)', available: true, status: 'mmproj-F16.gguf' },
    ],
  })
  assert.equal(ready.available, true)

  const noRouter = detectVisionAvailability({
    health: { model_loaded: false },
    preflightItems: [
      { name: 'Bộ chiếu thị giác (mmproj)', available: true, status: 'mmproj-F16.gguf' },
    ],
  })
  assert.equal(noRouter.available, false)
  assert.match(noRouter.reason, /router/i)

  const noMmproj = detectVisionAvailability({
    health: { model_loaded: true },
    preflightItems: [
      { name: 'Bộ chiếu thị giác (mmproj)', available: false, status: 'chưa cấu hình' },
    ],
  })
  assert.equal(noMmproj.available, false)
  assert.match(noMmproj.reason, /mmproj/i)
})

test('stripAnsi: lột sạch escape ANSI', () => {
  assert.equal(stripAnsi('\x1b[32mINFO\x1b[0m ok'), 'INFO ok')
})

test('parseVisionExpectGroups: mặc định, tuỳ chỉnh tiếng Việt/Anh, đối chứng âm và báo lỗi rỗng', () => {
  assert.equal(parseVisionExpectGroups(null), DEFAULT_VISION_KEYWORDS)
  assert.equal(parseVisionExpectGroups('  '), DEFAULT_VISION_KEYWORDS)

  const custom = parseVisionExpectGroups('đỏ, yellow')
  assert.deepEqual(
    custom.map((g) => g.name),
    ['đỏ', 'yellow'],
  )
  assert.equal(evaluateVisionAnswer('Màu đỏ và yellow.', custom).ok, true)

  // Đối chứng âm: đổi từ khoá mong đợi sang màu không có trong ảnh -> kiểm hỏng
  const wrongExpect = parseVisionExpectGroups('purple, cyan')
  const ncRes = evaluateVisionAnswer('Red and yellow.', wrongExpect)
  assert.equal(ncRes.ok, false)
  assert.deepEqual(ncRes.missingGroups, ['purple', 'cyan'])

  // Ranh giới chữ/số: "blueish" không được khớp "blue"
  const blueOnly = parseVisionExpectGroups('blue')
  assert.equal(evaluateVisionAnswer('A blueish surface.', blueOnly).ok, false)

  // Đầu vào chỉ có dấu phẩy phải báo lỗi rõ ràng
  assert.throws(() => parseVisionExpectGroups(', ,'), /không chứa từ khoá/)
})

test('evaluateRequireLive: cho phép skip khi tắt cờ, chặn khi bật --require-live', () => {
  const skipped = {
    tts: { status: 'skipped', reason: 'no_tts_model' },
    vision: { status: 'skipped', reason: 'thiếu router model' },
  }
  assert.deepEqual(evaluateRequireLive(skipped, false), [])
  assert.equal(evaluateRequireLive(skipped, true).length, 2)

  const partial = {
    tts: { status: 'passed' },
    vision: { status: 'skipped' },
  }
  assert.equal(evaluateRequireLive(partial, true).length, 1)

  const passed = {
    tts: { status: 'passed' },
    vision: { status: 'passed' },
  }
  assert.deepEqual(evaluateRequireLive(passed, true), [])
})
