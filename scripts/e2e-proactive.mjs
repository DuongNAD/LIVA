#!/usr/bin/env node
// U29b: chạy lõi THẬT với LIVA_PROACTIVE=1 và chứng minh nó tự mở lời đúng MỘT
// lần, không ai gõ lệnh chat nào.
//
// Cách làm: Sirius/Vega là `scripts/e2e-sirius-mock.mjs` (MCP stdio giả, nội dung
// bịa) qua file `LIVA_MCP_CONFIG` tạm. Lõi chờ `LIVA_PROACTIVE_TICK_SECS` giây
// (tối thiểu MIN_TICK_SECS = 10 trong liva-native-core/src/proactive.rs) giữa các
// tick; mỗi tick chạy `learning_hub::refresh` → báo cáo `urgent` → một báo cáo
// `proactive_reminder`. Script chờ tới khi log có ít nhất BA tick `ran`, rồi gọi
// `reports:list` và kiểm. Không cần model, không mạng, DB trong RAM.
//
// Dùng:
//   node scripts/e2e-proactive.mjs [--release] [--bin đường/dẫn]
//
// Thoát 1 nếu có điều kiện hỏng.

import { spawn } from 'node:child_process'
import path from 'node:path'
import fs from 'node:fs'
import os from 'node:os'

const ROOT = path.resolve(import.meta.dirname, '..')
const argv = process.argv.slice(2)
const lay = (ten) => {
  const i = argv.indexOf(ten)
  return i > -1 ? argv[i + 1] : null
}
const profile = argv.includes('--release') ? 'release' : 'debug'
const exe = process.platform === 'win32' ? 'liva-native-core.exe' : 'liva-native-core'
const BIN = path.resolve(ROOT, lay('--bin') || path.join('target', profile, exe))

// Khớp MIN_TICK_SECS của proactive.rs (`n.max(MIN_TICK_SECS)`).
const TICK_SECS = 10
const SO_TICK_CAN = 3
// 3 tick × 10 s = 30 s, cộng dư cho khởi động và tick bị bỏ vì tải.
const HAN_CHO_MS = 120_000
const HAN_TONG_MS = 170_000

if (!fs.existsSync(BIN)) {
  console.error(`Không thấy binary: ${BIN}`)
  console.error(`Build trước:  cargo build ${profile === 'release' ? '--release ' : ''}--bin liva-native-core`)
  process.exit(1)
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'liva-e2e-proactive-'))
const mock = path.join(ROOT, 'scripts', 'e2e-sirius-mock.mjs')
const cfgPath = path.join(tmp, 'mcp_config.json')
fs.writeFileSync(
  cfgPath,
  JSON.stringify({
    mcpServers: {
      sirius: { command: process.execPath, args: [mock, 'sirius'] },
      vega: { command: process.execPath, args: [mock, 'vega'] },
    },
  }),
)

const core = spawn(BIN, [], {
  cwd: ROOT,
  // stdin phải là pipe mở: EOF làm lõi thoát.
  stdio: ['pipe', 'pipe', 'pipe'],
  env: {
    ...process.env,
    LIVA_DB_IN_MEMORY: '1',
    LIVA_ENCRYPTION_KEY: process.env.LIVA_ENCRYPTION_KEY || '00000000000000000000000000000000',
    RUST_LOG: 'info',
    LIVA_PROACTIVE: '1',
    // Vô hiệu hoá governor: máy dev đang bận/toàn màn hình không được làm tick bị bỏ.
    LIVA_GAME_MODE: 'off',
    LIVA_BUSY_CPU_PERCENT: '0',
    LIVA_BUSY_GPU_PERCENT: '0',
    LIVA_PROACTIVE_TICK_SECS: String(TICK_SECS),
    LIVA_MCP_CONFIG: cfgPath,
    // Giá trị bất kỳ: chỉ để learning_hub coi là "đã bật"; mock không đọc file.
    SIRIUS_HUB: 'e2e-hub-gia',
    VEGA_HUB: 'e2e-hub-gia',
    // Chặn đẩy ra ngoài: không Telegram thật, không push, lõi tìm đúng server tên mặc định.
    TELEGRAM_BOT_TOKEN: '',
    TELEGRAM_ALLOWED_IDS: '',
    LIVA_REPORT_PUSH: '0',
    LIVA_SIRIUS_MCP_SERVER: '',
    LIVA_VEGA_MCP_SERVER: '',
  },
})

let stderr = ''
core.stderr.on('data', (d) => {
  stderr += d
})

let daDon = false
const don = () => {
  if (daDon) return
  daDon = true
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
  try {
    fs.rmSync(tmp, { recursive: true, force: true })
  } catch {
    /* thôi */
  }
}
process.on('exit', don)
process.on('SIGINT', () => process.exit(130))
process.on('SIGTERM', () => process.exit(143))
const hanTong = setTimeout(() => {
  console.error('✗ quá thời gian tổng')
  process.exit(1)
}, HAN_TONG_MS)

let lõiThoat = false
core.on('exit', (ma) => {
  lõiThoat = true
  if (!daDon) {
    console.error(`✗ Lõi thoát sớm (mã ${ma})`)
    console.error(stderr.split('\n').filter((l) => /panicked|error/i.test(l)).slice(-5).join('\n'))
    process.exit(1)
  }
})

// ─── Kênh IPC ───────────────────────────────────────────────────────────────
const cho = new Map()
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
    const xong = cho.get(m.id)
    if (xong) {
      cho.delete(m.id)
      xong(m)
    }
  }
})
let dem = 0
const goi = (command, payload = {}, timeoutMs = 15000) =>
  new Promise((resolve) => {
    const id = `proactive-${++dem}`
    const hen = setTimeout(() => {
      cho.delete(id)
      resolve({ id, status: 'timeout' })
    }, timeoutMs)
    cho.set(id, (m) => {
      clearTimeout(hen)
      resolve(m)
    })
    core.stdin.write(JSON.stringify({ id, command, payload }) + '\n')
  })

// eslint-disable-next-line no-control-regex
const boMau = (s) => s.replace(/\x1b\[[0-9;]*m/g, '')
const demTickRan = () => (boMau(stderr).match(/proactive_tick="?ran"?/g) || []).length

// ─── Chờ ≥ 3 tick chạy thật, không gõ gì ─────────────────────────────────────
const t0 = Date.now()
while (demTickRan() < SO_TICK_CAN && Date.now() - t0 < HAN_CHO_MS && !lõiThoat) {
  await new Promise((r) => setTimeout(r, 500))
}
const soTick = demTickRan()

const ket = []
const ghi = (ten, dat, chiTiet = '') => {
  ket.push(dat)
  console.log(`${dat ? '✓' : '✗'} ${ten}${chiTiet ? ' — ' + chiTiet : ''}`)
}

ghi(`Log có ít nhất ${SO_TICK_CAN} tick proactive_tick="ran"`, soTick >= SO_TICK_CAN,
  `${soTick} tick sau ${Math.round((Date.now() - t0) / 1000)} s`)
if (soTick < SO_TICK_CAN) {
  const boQua = boMau(stderr).split('\n').filter((l) => /proactive_tick="?skipped/.test(l)).length
  console.log(`  chẩn đoán: ${boQua} dòng proactive_tick skipped_*`)
}

const ds = await goi('reports:list', { limit: 200 })
const reports = ds?.data?.reports
ghi('reports:list trả ok', ds.status === 'ok' && Array.isArray(reports), String(ds?.status))
const rows = Array.isArray(reports) ? reports : []

const nhac = rows.filter((r) => r.kind === 'proactive_reminder')
ghi('Có đúng MỘT báo cáo kind=proactive_reminder', nhac.length === 1, `${nhac.length} báo cáo`)

const urgent = rows.filter((r) => r.level === 'urgent' && String(r.source).startsWith('learning_hub:'))
ghi('Có báo cáo level=urgent, source learning_hub:* (Sirius giả)', urgent.length >= 1,
  urgent[0] ? `kind=${urgent[0].kind}` : 'không thấy')

ghi('Lời nhắc khoá theo báo cáo urgent (source proactive:urgent:<id>)',
  nhac.length === 1 && urgent.some((u) => nhac[0].source === `proactive:urgent:${u.id}`),
  nhac[0]?.source ?? '')

ghi('Có dòng log proactive_tick (đã chạy)', /proactive_tick="?ran"?/.test(boMau(stderr)))

const panic = stderr.split('\n').filter((l) => /panicked at/.test(l))
ghi('stderr không có panic', panic.length === 0, panic[0] ?? '')

clearTimeout(hanTong)
const hong = ket.filter((x) => !x).length
console.log(`\n${ket.length - hong}/${ket.length} đạt`)
don()
process.exit(hong > 0 ? 1 : 0)
