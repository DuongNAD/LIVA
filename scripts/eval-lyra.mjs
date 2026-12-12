#!/usr/bin/env node
// Chạy bộ đánh giá chất lượng câu trả lời của Lyra trên binary + model THẬT (K44 / BL-60 / N80).
//
// Nguyên tắc:
// - Spawn binary `liva-native-core` qua đường IPC stdin/stdout (DB trong RAM, không ghi file vào repo).
// - Chấm hoàn toàn bằng code trong `scripts/eval/graders.mjs` (không dùng model/API chấm).
// - Ghép dòng log `llm turn` từ stderr để lấy `prompt_tokens`, `reused_prefix_tokens`,
//   `prefill_ms`, `completion_tokens`, `stop_reason`.
// - Không có model: thoát mã 2 và in rõ lý do, không in "đạt".
//
// Cách dùng:
//   node scripts/eval-lyra.mjs --release
//   node scripts/eval-lyra.mjs --bin path/to/liva-native-core.exe --trials 3 --temperature 0.7
//   node scripts/eval-lyra.mjs --release --group dap_an_kiem_duoc --json
//   node scripts/eval-lyra.mjs --release --tach test   # chỉ chạy phần test (dev | test; mặc định: tất cả)
//   node scripts/eval-lyra.mjs --help

import { spawn } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { chamViec, tongHopKetQua } from './eval/graders.mjs'

// eslint-disable-next-line no-control-regex
const ANSI = /\x1b\[[0-9;]*m/g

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

const TRO_GIUP = `Cách dùng: node scripts/eval-lyra.mjs [tuỳ chọn]

Chạy bộ việc scripts/eval/lyra-tasks.json trên binary liva-native-core + model thật, chấm bằng scripts/eval/graders.mjs.

Tuỳ chọn:
  --release              dùng target/release/liva-native-core (mặc định target/debug)
  --bin <đường dẫn>      chỉ định binary
  --cwd <thư mục>        thư mục làm việc của binary (mặc định gốc repo)
  --tasks <tệp>          tệp bộ việc (mặc định scripts/eval/lyra-tasks.json)
  --trials <k>           số lần chạy mỗi việc (mặc định 3)
  --temperature <số>     nhiệt độ lấy mẫu (mặc định của lõi)
  --group <nhóm>         chỉ chạy một nhóm
  --tach <dev|test>      chỉ chạy phần dev hoặc test (trường "tach"; mặc định: tất cả)
  --limit <n>            chỉ chạy n việc đầu sau khi lọc
  --timeout-s <giây>     thời hạn tổng (mặc định 1800)
  --print-failures <n>   số mẫu trượt in ra (mặc định 10)
  --json                 in JSON ra stdout
  --help                 in trợ giúp này

Mã thoát: 0 chạy xong, 1 lỗi, 2 không có model.`

function docThamSo(argv) {
  const lay = (ten) => {
    const i = argv.indexOf(ten)
    return i > -1 ? argv[i + 1] : null
  }
  const profile = argv.includes('--release') ? 'release' : 'debug'
  const binName = process.platform === 'win32' ? 'liva-native-core.exe' : 'liva-native-core'
  const trials = lay('--trials') === null ? 3 : Number(lay('--trials'))
  const tempRaw = lay('--temperature')
  const temperature = tempRaw === null ? null : Number(tempRaw)
  const timeoutS = lay('--timeout-s') === null ? 1800 : Number(lay('--timeout-s'))
  const limitRaw = lay('--limit')
  const limit = limitRaw === null ? null : Number(limitRaw)
  const printFailuresRaw = lay('--print-failures')
  const printFailures = printFailuresRaw === null ? 10 : Number(printFailuresRaw)

  return {
    bin: lay('--bin') || path.join('target', profile, binName),
    cwd: lay('--cwd'),
    tasksPath: lay('--tasks') || path.join('scripts', 'eval', 'lyra-tasks.json'),
    trials,
    temperature,
    timeoutS,
    group: lay('--group'),
    tach: lay('--tach'),
    limit,
    printFailures,
    json: argv.includes('--json'),
  }
}

function inBangTomTat(summary, meta) {
  const pct = (v) => `${(v * 100).toFixed(1)}%`
  const num = (v) => (v === null || v === undefined ? '-' : String(v))
  console.log(`\n═══ KẾT QUẢ ĐÁNH GIÁ LYRA (model thật) ═══`)
  console.log(
    `Model: ${meta.model_path || '(không rõ)'} | trials=${meta.trials} | temperature=${meta.temperature_used}`,
  )
  console.log('')
  const rows = [
    ...Object.entries(summary.theo_nhom).map(([nhom, s]) => ({ nhom, ...s })),
    { nhom: 'TỔNG CỘNG', ...summary.tong },
  ]
  const cols = [
    ['nhom', 'Nhóm'],
    ['so_viec', 'Việc'],
    ['so_lan', 'Lượt'],
    ['pass_at_1', 'pass@1'],
    ['pass_pow_k', `pass^${meta.trials}`],
    ['avg_completion_tokens', 'tok_TB'],
    ['avg_prefill_ms', 'prefill_ms'],
    ['avg_wall_ms', 'wall_ms'],
  ]
  const fmt = (row, k) => {
    if (k === 'pass_at_1' || k === 'pass_pow_k') return pct(row[k])
    return num(row[k])
  }
  const widths = cols.map(([k, title]) =>
    Math.max(title.length, ...rows.map((r) => fmt(r, k).length)),
  )
  const pad = (val, w, left) => (left ? val.padEnd(w) : val.padStart(w))
  console.log(cols.map(([, title], i) => pad(title, widths[i], i === 0)).join('  '))
  console.log(widths.map((w) => '-'.repeat(w)).join('  '))
  for (const r of rows) {
    console.log(cols.map(([k], i) => pad(fmt(r, k), widths[i], i === 0)).join('  '))
  }
}

async function chay(opts) {
  const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
  const BIN = path.resolve(ROOT, opts.bin)
  const TASKS_FILE = path.resolve(ROOT, opts.tasksPath)
  const WORKDIR = opts.cwd ? path.resolve(opts.cwd) : ROOT

  if (!fs.existsSync(BIN)) {
    console.error(`Không thấy binary: ${BIN}`)
    return 1
  }
  if (!fs.existsSync(TASKS_FILE)) {
    console.error(`Không thấy file bộ việc: ${TASKS_FILE}`)
    return 1
  }
  if (!fs.existsSync(WORKDIR)) {
    console.error(`Không thấy thư mục làm việc (--cwd): ${WORKDIR}`)
    return 1
  }

  const parsedSuite = JSON.parse(fs.readFileSync(TASKS_FILE, 'utf8'))
  let tasks = Array.isArray(parsedSuite.tasks) ? parsedSuite.tasks : []
  if (opts.group) {
    tasks = tasks.filter((t) => t.nhom === opts.group)
  }
  if (opts.tach) {
    tasks = tasks.filter((t) => t.tach === opts.tach)
  }
  if (opts.limit !== null) {
    tasks = tasks.slice(0, opts.limit)
  }
  if (tasks.length === 0) {
    console.error('Không có việc nào khớp bộ lọc để chạy.')
    return 1
  }

  const core = spawn(BIN, [], {
    cwd: WORKDIR,
    stdio: ['pipe', 'pipe', 'pipe'],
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

  let stderr = ''
  let dongLoDo = ''
  const luot = []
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
      try {
        m = JSON.parse(dong)
      } catch {
        continue
      }
      const data = m?.data
      if (data && typeof data.token === 'string' && data.text === undefined) continue
      const xong = choTraLoi.get(m.id)
      if (xong) {
        choTraLoi.delete(m.id)
        xong(m)
      }
    }
  })

  const goi = (command, payload = {}, timeoutMs = 30000) =>
    new Promise((resolve) => {
      const id = `eval-${++dem}`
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
  const conLai = () => opts.timeoutS * 1000 - (Date.now() - t0)
  const quaGio = () => conLai() <= 0

  core.on('exit', (ma) => {
    if (!dangTat) {
      console.error(`Lõi thoát sớm (mã ${ma}).`)
      const vet = stderr
        .split('\n')
        .filter((l) => /panicked|error/i.test(l))
        .slice(-5)
      if (vet.length) console.error(vet.join('\n'))
      process.exit(1)
    }
  })

  try {
    let suc = { status: 'timeout' }
    while (!quaGio()) {
      suc = await goi('llm:health_check', {}, 5000)
      if (suc.status !== 'timeout') break
    }
    if (suc.status !== 'ok') {
      console.error('Lõi không trả lời llm:health_check trong thời hạn.')
      return 1
    }

    const quyetDinh =
      /Router model loaded|Failed to load router model|Từ chối nạp router model|skipping router model load/
    while (!quaGio() && !quyetDinh.test(stderr)) await cho(500)

    const health = (await goi('llm:health_check')).data
    if (health?.model_loaded !== true) {
      const lyDo = stderr
        .replace(ANSI, '')
        .split('\n')
        .filter((l) => quyetDinh.test(l) || /router|model|liva-config/i.test(l))
        .slice(-5)
      console.error(
        'KHÔNG CÓ MODEL (model_loaded=false / "No model loaded") — không thể đánh giá model thật (mã thoát 2).',
      )
      if (lyDo.length) console.error(lyDo.join('\n'))
      return 2
    }

    const taskResults = []
    for (let ti = 0; ti < tasks.length; ti++) {
      const task = tasks[ti]
      const trialsOut = []
      for (let k = 0; k < opts.trials; k++) {
        if (quaGio()) {
          console.error(`Hết thời hạn ${opts.timeoutS}s tại việc ${task.id} lần ${k + 1}.`)
          return 1
        }
        const truoc = luot.length
        const payload = { messages: task.messages, stream: false }
        if (opts.temperature !== null) payload.temperature = opts.temperature
        const ts = Date.now()
        const resp = await goi('chat:completion', payload, Math.max(5000, conLai()))
        const wallMs = Date.now() - ts

        if (resp.status === 'error' && /No model loaded/.test(String(resp.error ?? ''))) {
          console.error('Lõi trả "No model loaded" giữa chừng — không thể đánh giá (mã thoát 2).')
          return 2
        }
        if (resp.status !== 'ok') {
          console.error(`Việc ${task.id} (lần ${k + 1}) lỗi IPC: ${resp.status} ${resp.error ?? ''}`)
          return 1
        }

        for (let w = 0; w < 40 && luot.length <= truoc; w++) await cho(50)
        const lg = luot[truoc] ?? {}
        const reply = String(resp.data?.text ?? '')
        const graded = chamViec(task, reply)

        trialsOut.push({
          trial: k + 1,
          dat: graded.dat,
          reply,
          phep_cham: graded.ket_qua,
          prompt_tokens: lg.prompt_tokens ?? resp.data?.usage?.prompt_tokens ?? null,
          reused_prefix_tokens: lg.reused_prefix_tokens ?? null,
          prefill_tokens: lg.prefill_tokens ?? null,
          prefill_ms: lg.prefill_ms ?? null,
          completion_tokens: lg.completion_tokens ?? resp.data?.usage?.completion_tokens ?? null,
          stop_reason: lg.stop_reason ?? null,
          wall_ms: wallMs,
        })
      }
      if (!opts.json) {
        const okCount = trialsOut.filter((t) => t.dat).length
        console.error(
          `[${ti + 1}/${tasks.length}] ${task.id} (${task.nhom}): ${okCount}/${opts.trials}`,
        )
      }
      taskResults.push({
        id: task.id,
        nhom: task.nhom,
        nguon: task.nguon,
        trials: trialsOut,
      })
    }

    const summary = tongHopKetQua(taskResults)
    const meta = {
      bin: BIN,
      model_path: health?.model_path ?? '',
      n_ctx: health?.n_ctx ?? null,
      n_gpu_layers: health?.n_gpu_layers ?? null,
      trials: opts.trials,
      temperature_used: opts.temperature === null ? 'default (0.7)' : opts.temperature,
      total_wall_s: Number(((Date.now() - t0) / 1000).toFixed(1)),
    }

    if (opts.json) {
      console.log(JSON.stringify({ meta, summary, results: taskResults }, null, 2))
    } else {
      inBangTomTat(summary, meta)
      const failures = []
      for (const r of taskResults) {
        for (const t of r.trials) {
          if (!t.dat) {
            failures.push({
              id: r.id,
              nhom: r.nhom,
              trial: t.trial,
              reply: t.reply,
              failed_checks: t.phep_cham.filter((c) => !c.dat),
            })
          }
        }
      }
      if (failures.length > 0 && opts.printFailures > 0) {
        console.log(`\n── Mẫu trượt (${Math.min(failures.length, opts.printFailures)}/${failures.length}) ──`)
        for (const f of failures.slice(0, opts.printFailures)) {
          const reasons = f.failed_checks.map((c) => `${c.loai}(${c.chi_tiet})`).join(', ')
          console.log(`• ${f.id} [${f.nhom}] #${f.trial} | lý do: ${reasons}`)
          console.log(`  reply: ${JSON.stringify(f.reply)}`)
        }
      }
    }
    return 0
  } finally {
    tat()
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.argv.includes('--help') || process.argv.includes('-h')) {
    console.log(TRO_GIUP)
    process.exit(0)
  }
  const opts = docThamSo(process.argv.slice(2))
  if (opts.tach !== null && opts.tach !== 'dev' && opts.tach !== 'test') {
    console.error('--tach phải là dev hoặc test.')
    process.exit(1)
  }
  if (!Number.isInteger(opts.trials) || opts.trials < 1 || !(opts.timeoutS > 0)) {
    console.error('--trials phải là số nguyên >= 1 và --timeout-s phải > 0.')
    process.exit(1)
  }
  if (opts.temperature !== null && (!Number.isFinite(opts.temperature) || opts.temperature < 0)) {
    console.error('--temperature phải là số >= 0.')
    process.exit(1)
  }
  const ma = await chay(opts)
  process.exit(ma)
}
