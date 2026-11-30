#!/usr/bin/env node
// Đo các lượt sinh của lõi LLM với model THẬT qua nhiều lượt liền nhau, để biết
// KV-cache dùng lại được bao nhiêu prefix giữa các lượt và lượt ấm nhanh hơn
// lượt nguội bao nhiêu.
//
// Nguồn số liệu: dòng `llm turn` mà `liva-native-core/src/llm/engine.rs#log_llm_turn`
// in ở mức INFO mỗi lượt (prompt_tokens, reused_prefix_tokens, prefill_tokens,
// prefill_ms, completion_tokens, stop_reason). Script gom các dòng đó từ stderr của
// lõi theo thứ tự rồi ghép với từng lượt `chat:completion`.
//
// Kịch bản:
//   A (cùng hội thoại): N lượt nối tiếp, mỗi lượt gửi toàn bộ lịch sử + câu hỏi mới.
//   B (hội thoại mới):  2 lượt độc lập, mỗi lượt chỉ một câu hỏi.
//
// Dùng:
//   node scripts/llm-turn-bench.mjs --bin target/release/liva-native-core
//   node scripts/llm-turn-bench.mjs --bin <exe> --turns 8 --json --timeout-s 900
//
// Thoát 0 = xong; 1 = lỗi; 2 = không có model. Không ghi file, DB chạy trong RAM.

import { spawn } from 'node:child_process'
import path from 'node:path'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'

const CAU_HOI = [
  'Hai cộng hai bằng mấy? Chỉ trả lời bằng con số.',
  'Thủ đô của Việt Nam là gì? Trả lời ngắn.',
  'Định nghĩa ngắn gọn: "cache" là gì?',
  'Ba nhân bảy bằng bao nhiêu?',
  'Một năm có bao nhiêu tháng?',
  'Nước sôi ở bao nhiêu độ C?',
  'Hãy nêu một màu cơ bản.',
  'Mười trừ bốn còn mấy?',
]

// eslint-disable-next-line no-control-regex
const ANSI = /\x1b\[[0-9;]*m/g

/**
 * Đọc một dòng log `llm turn` của `tracing`. Trả object hoặc `null` nếu dòng
 * không phải dòng đó. Chịu được mã màu ANSI.
 */
export function parseLlmTurnLine(line) {
  const s = String(line ?? '').replace(ANSI, '')
  if (!/\bllm turn\b/.test(s)) return null
  const lay = (ten) => {
    const m = new RegExp(`(?:^|\\s)${ten}=(\\S+)`).exec(s)
    return m ? m[1] : null
  }
  const so = (ten) => {
    const v = lay(ten)
    return v !== null && /^\d+$/.test(v) ? Number(v) : null
  }
  const promptTokens = so('prompt_tokens')
  const reused = so('reused_prefix_tokens')
  const prefillTokens = so('prefill_tokens')
  const completion = so('completion_tokens')
  if (promptTokens === null || reused === null || prefillTokens === null || completion === null) {
    return null
  }
  const pm = lay('prefill_ms')
  let prefillMs = null
  const some = pm && /^Some\((\d+)\)$/.exec(pm)
  if (some) prefillMs = Number(some[1])
  else if (pm && /^\d+$/.test(pm)) prefillMs = Number(pm)
  return {
    prompt_tokens: promptTokens,
    reused_prefix_tokens: reused,
    prefill_tokens: prefillTokens,
    prefill_ms: prefillMs,
    completion_tokens: completion,
    stop_reason: lay('stop_reason'),
  }
}

const cho = (ms) => new Promise((r) => setTimeout(r, ms))

function inBang(hang) {
  const cot = [
    ['luot', 'Lượt'],
    ['kich_ban', 'KB'],
    ['prompt_tokens', 'prompt'],
    ['reused_prefix_tokens', 'reused'],
    ['prefill_tokens', 'prefill'],
    ['prefill_ms', 'prefill_ms'],
    ['completion_tokens', 'compl'],
    ['stop_reason', 'stop'],
    ['wall_ms', 'wall_ms'],
  ]
  const o = (v) => (v === null || v === undefined ? '-' : String(v))
  const rong = cot.map(([k, t]) => Math.max(t.length, ...hang.map((h) => o(h[k]).length)))
  const dong = (f) => cot.map((c, i) => f(c).padStart(rong[i])).join('  ')
  const ra = [dong(([, t]) => t), dong(([, , ]) => '').replace(/ /g, '-')]
  ra[1] = rong.map((w) => '-'.repeat(w)).join('  ')
  for (const h of hang) ra.push(dong(([k]) => o(h[k])))
  return ra.join('\n')
}

async function chay({ bin, turns, json, timeoutS }) {
  const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
  const BIN = path.resolve(ROOT, bin)
  if (!fs.existsSync(BIN)) {
    console.error(`Không thấy binary: ${BIN}`)
    return 1
  }
  const core = spawn(BIN, [], {
    cwd: ROOT,
    stdio: ['pipe', 'pipe', 'pipe'], // stdin phải là pipe và giữ mở
    env: {
      ...process.env,
      LIVA_DB_IN_MEMORY: '1',
      LIVA_ENCRYPTION_KEY: process.env.LIVA_ENCRYPTION_KEY || '00000000000000000000000000000000',
      RUST_LOG: 'info',
    },
  })

  let dangTat = false
  const tat = () => {
    if (dangTat) return
    dangTat = true
    try { core.stdin.end() } catch { /* đã đóng */ }
    try { core.kill('SIGKILL') } catch { /* đã chết */ }
  }
  process.on('exit', tat)
  process.on('SIGINT', () => process.exit(130))

  let stderr = ''
  let dongLoDo = ''
  const luot = [] // các dòng `llm turn` đã parse, theo thứ tự
  core.stderr.on('data', (d) => {
    stderr += d
    dongLoDo += d
    let i
    while ((i = dongLoDo.indexOf('\n')) >= 0) {
      const p = parseLlmTurnLine(dongLoDo.slice(0, i))
      dongLoDo = dongLoDo.slice(i + 1)
      if (p) luot.push(p)
    }
  })

  const choTraLoi = new Map()
  let dem = 0
  let buf = ''
  core.stdout.on('data', (d) => {
    buf += d
    let i
    while ((i = buf.indexOf('\n')) >= 0) {
      const dong = buf.slice(0, i).trim()
      buf = buf.slice(i + 1)
      if (!dong) continue
      let m
      try { m = JSON.parse(dong) } catch { continue }
      const data = m?.data
      if (data && typeof data.token === 'string' && data.text === undefined) continue // mẩu stream
      const xong = choTraLoi.get(m.id)
      if (xong) {
        choTraLoi.delete(m.id)
        xong(m)
      }
    }
  })
  const goi = (command, payload = {}, timeoutMs = 30000) =>
    new Promise((resolve) => {
      const id = `bench-${++dem}`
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

  const t0 = Date.now()
  const conLai = () => timeoutS * 1000 - (Date.now() - t0)
  const quaGio = () => conLai() <= 0
  let thoatSom = null
  core.on('exit', (ma) => {
    if (!dangTat) {
      thoatSom = ma
      console.error(`Lõi thoát sớm (mã ${ma}).`)
      const vet = stderr.split('\n').filter((l) => /panicked|error/i.test(l)).slice(-5)
      if (vet.length) console.error(vet.join('\n'))
      process.exit(1)
    }
  })

  try {
    // Chờ lõi trả lời.
    let suc = { status: 'timeout' }
    while (!quaGio()) {
      suc = await goi('llm:health_check', {}, 5000)
      if (suc.status !== 'timeout') break
    }
    if (suc.status !== 'ok') {
      console.error('Lõi không trả lời health_check trong thời hạn.')
      return 1
    }
    // Chờ autoload quyết định rồi mới đọc trạng thái model.
    const quyetDinh =
      /Router model loaded|Failed to load router model|Từ chối nạp router model|skipping router model load/
    while (!quaGio() && !quyetDinh.test(stderr)) await cho(500)
    const health = (await goi('llm:health_check')).data
    if (health?.model_loaded !== true) {
      console.error('Không có model (model_loaded=false / "No model loaded") — không đo được.')
      return 2
    }

    const hang = []
    // Gửi một lượt, đo thời gian, ghép với dòng `llm turn` mới nhất.
    const mot = async (kichBan, stt, messages) => {
      const truoc = luot.length
      const ts = Date.now()
      const r = await goi('chat:completion', { messages, stream: false }, Math.max(1000, conLai()))
      const wall = Date.now() - ts
      if (r.status === 'error' && /No model loaded/.test(String(r.error ?? ''))) {
        console.error('Lõi trả "No model loaded" — không đo được.')
        return { thoat: 2 }
      }
      if (r.status !== 'ok') {
        console.error(`Lượt ${stt} (${kichBan}) lỗi: ${r.status} ${r.error ?? ''}`)
        return { thoat: 1 }
      }
      // Dòng log có thể tới muộn hơn phản hồi một chút.
      for (let i = 0; i < 40 && luot.length <= truoc; i++) await cho(50)
      const lg = luot[truoc] ?? {}
      hang.push({
        luot: stt,
        kich_ban: kichBan,
        prompt_tokens: lg.prompt_tokens ?? r.data?.usage?.prompt_tokens ?? null,
        reused_prefix_tokens: lg.reused_prefix_tokens ?? null,
        prefill_tokens: lg.prefill_tokens ?? null,
        prefill_ms: lg.prefill_ms ?? null,
        completion_tokens: lg.completion_tokens ?? null,
        stop_reason: lg.stop_reason ?? null,
        wall_ms: wall,
      })
      return { text: String(r.data?.text ?? '') }
    }

    let stt = 0
    // Kịch bản A: cùng hội thoại.
    const lichSu = []
    for (let i = 0; i < turns; i++) {
      lichSu.push({ role: 'user', content: CAU_HOI[i % CAU_HOI.length] })
      const kq = await mot('A', ++stt, lichSu)
      if (kq.thoat) return kq.thoat
      lichSu.push({ role: 'assistant', content: kq.text })
    }
    // Kịch bản B: hai hội thoại mới.
    for (let i = 0; i < 2; i++) {
      const kq = await mot('B', ++stt, [{ role: 'user', content: CAU_HOI[(i + 2) % CAU_HOI.length] }])
      if (kq.thoat) return kq.thoat
    }

    if (json) console.log(JSON.stringify({ turns, rows: hang }, null, 2))
    else {
      console.log(inBang(hang))
      if (luot.length !== hang.length) {
        console.log(`\nLưu ý: ${luot.length} dòng "llm turn" cho ${hang.length} lượt — ghép theo thứ tự có thể lệch.`)
      }
    }
    return 0
  } finally {
    void thoatSom
    tat()
  }
}

function docThamSo(argv) {
  const lay = (ten) => {
    const i = argv.indexOf(ten)
    return i > -1 ? argv[i + 1] : null
  }
  const turns = lay('--turns') === null ? 5 : Number(lay('--turns'))
  const timeoutS = lay('--timeout-s') === null ? 600 : Number(lay('--timeout-s'))
  return {
    bin: lay('--bin') || path.join('target', 'debug', 'liva-native-core.exe'),
    turns,
    timeoutS,
    json: argv.includes('--json'),
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const a = docThamSo(process.argv.slice(2))
  if (!Number.isInteger(a.turns) || a.turns < 1 || !(a.timeoutS > 0)) {
    console.error('--turns phải là số nguyên ≥ 1 và --timeout-s phải > 0.')
    process.exit(1)
  }
  const ma = await chay(a)
  process.exit(ma)
}
