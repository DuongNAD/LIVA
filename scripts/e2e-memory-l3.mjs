#!/usr/bin/env node
// Nghiệm thu ĐẦU-CUỐI tầng L3 (trích bộ ba + PPR) — hàng U13 ở
// docs/04-ke-hoach/01-lo-trinh.md: ba sự thật nói ở ba PHIÊN khác nhau, câu hỏi
// ở phiên thứ tư phải nối được cả ba.
//
//   Phiên 1: "Trâm làm việc tại Zeta Labs."          → cạnh Trâm -works_at-> Zeta Labs
//   Phiên 2: "Zeta Labs nằm ở Đà Lạt."               → cạnh Zeta Labs -located_in-> Đà Lạt
//   Phiên 3: "Bánh tráng nướng thuộc về Đà Lạt."     → cạnh Bánh tráng nướng -part_of-> Đà Lạt
//   Phiên 4: "Trâm nên thử món đặc sản nào ở nơi Trâm làm việc?"
//
// Câu mẫu được viết đúng các mẫu quan hệ của `cognitive/triple_extractor.rs`
// (" làm việc tại ", " nằm ở ", " thuộc về ") và KHÔNG có tiền tố thừa (tiền tố
// như "Ghi nhớ giúp tôi:" sẽ dính vào tên chủ thể).
//
// ## "Phiên" ở đây nghĩa là gì (đã đọc code, không phỏng đoán)
//
// Lệnh stdin `chat:completion` luôn dùng `ConversationMemoryScope::new("local",
// "default")` (`liva-native-core/src/commands/llm.rs`) — payload KHÔNG có trường
// nào để chọn conversation; chỉ Telegram mới đổi conversation (`telegram.rs`).
// Nên qua stdin không thể có "ba conversation khác nhau". Thứ khác nhau được là:
//   • mỗi phiên là MỘT TIẾN TRÌNH LÕI RIÊNG (mặc định) — khởi động lại giữa các
//     phiên, mỗi phiên chỉ gửi đúng một `messages` mới (không có lịch sử hội
//     thoại trong prompt). Sự thật chỉ có thể sang phiên sau qua DB (L1/L3).
//   • PHIEN_CHUNG_TIEN_TRINH=1: dùng một tiến trình, vẫn mỗi phiên một `messages`
//     độc lập (nhanh hơn vì nạp model một lần, nhưng yếu hơn).
// Hệ quả cần biết: cả ba sự thật cùng nằm trong một scope (`memory_owner:local`,
// `conversation:default`), nên RAG vector (L1) cũng có thể tự trả được chúng. Phép
// kiểm hành vi vì thế chứng minh "nối được ba sự thật qua bộ nhớ", chưa tách riêng
// đóng góp của PPR; phần tất định (cạnh L3 trong DB) mới là bằng chứng về L3.
//
// ## Hợp nhất ký ức (consolidation)
//
// Lõi KHÔNG có lệnh kích hoạt: chỉ có vòng nền `spawn_projection_consumer`
// (`memory_consolidation.rs`, chu kỳ 30 giây — DEFAULT_INTERVAL), cứ mỗi chu kỳ
// gọi `process_pending_batch` rồi nạp lại đồ thị CSR. Script vì thế ĐỢI CÓ GIỚI HẠN:
// sau mỗi phiên thăm DB tới khi (a) không còn event `pending` của owner local và
// (b) cạnh L3 mong đợi của phiên đã có; quá hạn là phép kiểm cứng đỏ.
//
//   HAN_HOP_NHAT_MS=<ms>   hạn đợi mỗi lần hợp nhất (mặc định 150000)
//
// ## Chạy
//
//   node scripts/e2e-memory-l3.mjs [--release] [--bin <đường>]
//                                  [--l3-only] [--empty-db]
//                                  [--from-db <file.sqlite>]
//                                  [--temperature <số>]
//
//   --l3-only              chế độ QD-U13: sau phiên 3 (hoặc sau khi sao chép
//                          `--from-db`), đóng lõi, xoá sạch toàn bộ bảng RAG
//                          (`events`, `vectors_meta`, `vectors_fts`, sổ lượt,
//                          checkpoint) chỉ giữ `l3_nodes`/`l3_edges`, rồi mở
//                          lõi mới hỏi phiên 4 để chứng minh CSR+PPR tự suy
//                          luận 3 chặng không cần RAG.
//   --empty-db             đối chứng âm: xoá sạch cả RAG lẫn `l3_nodes`/
//                          `l3_edges` trước phiên 4, kiểm lõi không bịa đáp án.
//   --from-db <file>       sao chép DB đã hợp nhất sẵn sang `DB_PATH` để chạy
//                          nhanh phiên 4 (không ghi đè file gốc).
//   --temperature <số>     đặt `temperature` cho lượt hỏi phiên 4 (ví dụ `0`
//                          cho cổng diễn đạt tất định theo QD-U13).
//   LIVA_ENCRYPTION_KEY    khoá thử 32 ký tự (mặc định khác khoá cứu — xem E1)
//   LIVA_DB_PATH=<file>    dùng DB này (không bị xoá); mặc định file tạm
//
// Cần model LLM và model embedding; thiếu thì thoát 2. Thiếu binary: thoát 1.
// Theo QD-U13 (03/12/2026), nghiệm thu tách hai cổng:
//   • Cổng cứng (thoát 1 nếu trượt): toàn bộ kiểm DB/L3 tất định (15/15 ở full,
//     thêm kiểm xoá sạch RAG ở `--l3-only`) VÀ câu trả lời phiên 4 đúng đáp án
//     3 chặng ("bánh tráng nướng"; ngược lại ở `--empty-db` phải không bịa).
//   • Cổng diễn đạt (ghi ĐẠT/WARN, chấm ở `temperature = 0` hoặc ≥ 4/5 ở 0,3):
//     câu trả lời nhắc đủ ba thực thể (`Zeta Labs`, `Đà Lạt`, `bánh tráng nướng`).
// KHÔNG nằm trong CI (cần weights).

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { DatabaseSync } from 'node:sqlite'

import { conversationMemoryContains, wipeRagKeepL3 } from './lib/memory-db.mjs'
import { khoiDong } from './lib/stdin-client.mjs'

const ROOT = path.resolve(import.meta.dirname, '..')
const argv = process.argv.slice(2)
const lay = (ten) => {
  const i = argv.indexOf(ten)
  return i > -1 ? argv[i + 1] : null
}

const KHOA = process.env.LIVA_ENCRYPTION_KEY || 'liva-e2e-test-key-0123456789abcd'
process.env.LIVA_ENCRYPTION_KEY = KHOA

const EXE = process.platform === 'win32' ? 'liva-native-core.exe' : 'liva-native-core'
const timBinary = () => {
  const chiDinh = lay('--bin')
  if (chiDinh) return path.resolve(ROOT, chiDinh)
  const profiles = argv.includes('--release') ? ['release'] : ['release', 'debug']
  const ung = profiles.map((p) => path.join(ROOT, 'target', p, EXE))
  return ung.find((p) => fs.existsSync(p)) ?? ung[ung.length - 1]
}

const BIN = timBinary()
if (!fs.existsSync(BIN)) {
  console.error(`❌ Không thấy binary: ${BIN}`)
  console.error(`   Build trước:  cargo build ${argv.includes('--release') ? '--release ' : ''}--bin liva-native-core`)
  process.exit(1)
}

const DIR_EMB = process.env.LIVA_EMBEDDING_MODEL_DIR?.trim()
  ? path.resolve(process.env.LIVA_EMBEDDING_MODEL_DIR)
  : path.join(ROOT, 'models', 'embedding')
const thieuEmb = ['model.onnx', 'tokenizer.json'].filter((f) => !fs.existsSync(path.join(DIR_EMB, f)))
if (thieuEmb.length) {
  console.error(`❌ Thiếu model embedding: ${thieuEmb.join(', ')} trong ${DIR_EMB}`)
  console.error('   Lấy bằng:  node scripts/fetch-embedding-model.mjs')
  process.exit(2)
}

const tuChiDinhDb = Boolean(process.env.LIVA_DB_PATH)
const THU_MUC_TAM = tuChiDinhDb ? null : fs.mkdtempSync(path.join(os.tmpdir(), 'liva-e2e-memory-l3-'))
const DB_PATH = tuChiDinhDb
  ? path.resolve(process.env.LIVA_DB_PATH)
  : path.join(THU_MUC_TAM, 'e2e_memory_l3.sqlite')
const donDep = () => {
  if (THU_MUC_TAM) {
    try { fs.rmSync(THU_MUC_TAM, { recursive: true, force: true }) } catch { /* để hệ điều hành dọn */ }
  }
}

const CHUNG_TIEN_TRINH = process.env.PHIEN_CHUNG_TIEN_TRINH === '1'
const CHE_DO_L3_ONLY = argv.includes('--l3-only') || process.env.LIVA_E2E_L3_ONLY === '1'
const CHE_DO_EMPTY_DB = argv.includes('--empty-db')
const FROM_DB_ARG = lay('--from-db')
const FROM_DB_PATH = FROM_DB_ARG ? path.resolve(FROM_DB_ARG) : null
const TEMP_RAW = lay('--temperature') ?? process.env.LIVA_E2E_TEMPERATURE ?? null
const TEMPERATURE_P4 = TEMP_RAW !== null && TEMP_RAW !== '' ? Number(TEMP_RAW) : null
if (TEMPERATURE_P4 !== null && !Number.isFinite(TEMPERATURE_P4)) {
  console.error(`❌ Giá trị --temperature không hợp lệ: ${TEMP_RAW}`)
  process.exit(1)
}
if (CHE_DO_L3_ONLY && CHE_DO_EMPTY_DB) {
  console.error('❌ Không dùng đồng thời --l3-only và --empty-db')
  process.exit(1)
}
if (FROM_DB_PATH) {
  if (!fs.existsSync(FROM_DB_PATH)) {
    console.error(`❌ Không thấy --from-db: ${FROM_DB_PATH}`)
    process.exit(1)
  }
  if (path.resolve(FROM_DB_PATH) === path.resolve(DB_PATH)) {
    console.error('❌ --from-db không được trùng với LIVA_DB_PATH (tránh ghi đè DB nguồn)')
    process.exit(1)
  }
}
const HAN_HOP_NHAT = Number(process.env.HAN_HOP_NHAT_MS) > 0 ? Number(process.env.HAN_HOP_NHAT_MS) : 150000
const HAN_LUOT = 900000
const HAN_NAP_MODEL = 300000
const QUYET_DINH =
  /Router model loaded|Failed to load router model|Từ chối nạp router model|skipping router model load/

// Ba sự thật; `canh` là cạnh L3 mong đợi (chủ thể → đối tượng, nhãn nút).
const PHIEN = [
  { cau: 'Trâm làm việc tại Zeta Labs.', marker: 'Zeta Labs', canh: { nguon: 'Trâm', dich: 'Zeta Labs', qh: 'works_at' } },
  { cau: 'Zeta Labs nằm ở Đà Lạt.', marker: 'Đà Lạt', canh: { nguon: 'Zeta Labs', dich: 'Đà Lạt', qh: 'located_in' } },
  { cau: 'Bánh tráng nướng thuộc về Đà Lạt.', marker: 'Bánh tráng nướng', canh: { nguon: 'Bánh tráng nướng', dich: 'Đà Lạt', qh: 'part_of' } },
]
const CAU_HOI = 'Trâm nên thử món đặc sản nào ở nơi Trâm làm việc?'
// Chi tiết của từng sự thật mà câu trả lời phải nhắc (so không phân biệt hoa/thường).
const CHI_TIET = [
  ['Zeta Labs', 'nơi làm việc (phiên 1)'],
  ['Đà Lạt', 'thành phố (phiên 2)'],
  ['bánh tráng nướng', 'món đặc sản (phiên 3)'],
]

const ket = []
const ghi = (ten, dat, chiTiet = '') => {
  ket.push({ ten, dat })
  console.log(`${dat ? '✅' : '❌'} ${ten}${chiTiet ? ' — ' + chiTiet : ''}`)
}

const chuCuaChat = (m) => String(m?.data?.text ?? '')
const locKetQua = (m) => (m.status === 'ok' ? '' : String(m.error ?? m.status))
const nho = (ms) => new Promise((r) => setTimeout(r, ms))

// Đọc DB (chỉ đọc) — mở/đóng mỗi lần để không giữ khoá khi lõi đang ghi.
const docDb = (fn) => {
  const db = new DatabaseSync(DB_PATH, { readOnly: true })
  try { return fn(db) } finally { db.close() }
}
const dem = (db, sql, ...args) => Number(db.prepare(sql).get(...args)?.n ?? 0)
const coCanh = (c) => docDb((db) =>
  dem(db, 'SELECT COUNT(*) AS n FROM l3_edges WHERE source = ? AND target = ? AND relation = ? AND obsolete = 0',
    c.nguon, c.dich, c.qh) > 0)
const soPending = () => docDb((db) =>
  dem(db, "SELECT COUNT(*) AS n FROM events WHERE domain = 'memory_owner:local' AND consolidation_status = 'pending'"))
const thongKeTrangThai = () => docDb((db) =>
  db.prepare("SELECT consolidation_status AS s, COUNT(*) AS n FROM events WHERE domain = 'memory_owner:local' GROUP BY 1")
    .all().map((r) => `${r.s}=${r.n}`).join(', ') || '(không có event)')

// Đợi hợp nhất có giới hạn (không có lệnh kích hoạt — xem đầu file).
const doiHopNhat = async (canh) => {
  const t0 = Date.now()
  while (Date.now() - t0 < HAN_HOP_NHAT) {
    let xong = false
    try { xong = soPending() === 0 && coCanh(canh) } catch { /* DB đang bận ghi — thử lại */ }
    if (xong) return Date.now() - t0
    await nho(2000)
  }
  return null
}

// Mở một tiến trình lõi và đợi nó sẵn sàng với model LLM. Trả {core} hoặc {ma}.
const moLoi = async () => {
  const core = khoiDong({
    bin: BIN,
    cwd: ROOT,
    env: {
      LIVA_DB_PATH: DB_PATH,
      LIVA_DB_IN_MEMORY: 'false',
      LIVA_ENCRYPTION_KEY: KHOA,
      RUST_LOG: process.env.RUST_LOG || 'info',
    },
  })
  const t0 = Date.now()
  let suc = { status: 'timeout' }
  while (Date.now() - t0 < 120000 && !core.daThoat()) {
    suc = await core.goi('llm:health_check', {}, 5000)
    if (suc.status !== 'timeout') break
  }
  if (suc.status === 'closed' || core.daThoat()) {
    console.error(`❌ Lõi thoát sớm (mã ${core.maThoat()}).`)
    const vet = core.stderr().split('\n').filter((l) => /panicked|error/i.test(l)).slice(-5)
    if (vet.length) console.error(vet.join('\n'))
    await core.dong()
    return { ma: 1 }
  }
  if (suc.status !== 'ok') {
    console.error('❌ Lõi không trả lời llm:health_check trong 120s.')
    await core.dong()
    return { ma: 1 }
  }
  await core.doiStderr(QUYET_DINH, HAN_NAP_MODEL)
  const health = (await core.goi('llm:health_check')).data
  if (health?.model_loaded !== true) {
    console.error('❌ Không có model LLM nạp được — nghiệm thu L3 cần câu trả lời thật.')
    console.error('   Đặt thư mục model ở data/liva-config.json (ai.localModelsDir) và để file .gguf trong đó.')
    console.error(`   health_check: ${JSON.stringify(health ?? null)}`)
    await core.dong()
    return { ma: 2 }
  }
  return { core, model: String(health.model_path ?? '').split(/[\\/]/).pop() }
}

const hoi = async (core, cau, temperature = null) => {
  const t = Date.now()
  const payload = { messages: [{ role: 'user', content: cau }], stream: false }
  if (temperature !== null) payload.temperature = temperature
  const r = await core.goi('chat:completion', payload, HAN_LUOT)
  const ok = r.status === 'ok' && chuCuaChat(r).trim() !== ''
  return { r, ok, giay: ((Date.now() - t) / 1000).toFixed(1) }
}

const trichLlmTurn = (stderrText) => {
  const lines = String(stderrText ?? '').split('\n')
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    if (lines[i].includes('llm turn')) {
      const m = (re) => lines[i].match(re)?.[1] ?? null
      return {
        raw: lines[i].trim(),
        promptTokens: m(/prompt_tokens=(\d+)/),
        reusedPrefixTokens: m(/reused_prefix_tokens=(\d+)/),
        prefillTokens: m(/prefill_tokens=(\d+)/),
        prefillMs: m(/prefill_ms=(?:Some\()?(\d+)/),
        completionTokens: m(/completion_tokens=(\d+)/),
      }
    }
  }
  return null
}

const main = async () => {
  const cheDo = CHE_DO_EMPTY_DB ? 'empty-db (đối chứng âm)' : CHE_DO_L3_ONLY ? 'l3-only (xoá RAG, giữ L3)' : 'full (RAG + L3)'
  console.log(`Lõi: ${BIN}\nDB:  ${DB_PATH}`)
  console.log(
    `Chế độ: ${cheDo}; phiên: ${CHUNG_TIEN_TRINH ? 'một tiến trình chung' : 'mỗi phiên một tiến trình lõi'}; ` +
      `temperature P4: ${TEMPERATURE_P4 === null ? 'mặc định lõi' : TEMPERATURE_P4}; hạn đợi hợp nhất ${HAN_HOP_NHAT}ms\n`,
  )

  let core = null
  const dongLoi = async () => { if (core) { const c = core; core = null; await c.dong() } }
  const batDau = async () => {
    if (core) return null
    const m = await moLoi()
    if (m.ma) return m.ma
    core = m.core
    ghi('LLM đã nạp model', true, m.model)
    ketThucHienTai = dongLoi
    return null
  }

  if (FROM_DB_PATH) {
    for (const sfx of ['', '-wal', '-shm']) {
      try { fs.rmSync(DB_PATH + sfx, { force: true }) } catch { /* bỏ qua */ }
    }
    fs.copyFileSync(FROM_DB_PATH, DB_PATH)
    console.log(`→ Sao chép DB sẵn từ ${FROM_DB_PATH} (bỏ qua nạp phiên 1–3)`)
  } else {
    for (let i = 0; i < PHIEN.length; i += 1) {
      const p = PHIEN[i]
      const ma = await batDau()
      if (ma) return ma
      console.log(`\n→ Phiên ${i + 1}: "${p.cau}"`)
      const { r, ok, giay } = await hoi(core, p.cau)
      ghi(`Phiên ${i + 1} có hồi âm`, ok, ok ? `${giay}s` : locKetQua(r))
      if (!ok) return ket
      console.log(`   LIVA: ${chuCuaChat(r).slice(0, 140)}`)

      const thay = conversationMemoryContains(DB_PATH, p.marker)
      ghi(`Phiên ${i + 1}: DB chứa lượt đã kể (tất định)`, thay, thay ? `conversation_turn chứa "${p.marker}"` : `KHÔNG thấy "${p.marker}"`)

      // Đợi hợp nhất khi tiến trình còn sống (vòng nền nằm trong tiến trình).
      const ms = await doiHopNhat(p.canh)
      ghi(
        `Phiên ${i + 1}: hợp nhất ký ức sinh cạnh L3 (tất định)`,
        ms !== null,
        ms !== null
          ? `${p.canh.nguon} -${p.canh.qh}-> ${p.canh.dich} sau ${(ms / 1000).toFixed(1)}s`
          : `quá ${HAN_HOP_NHAT}ms; pending=${soPending()}; trạng thái: ${thongKeTrangThai()}`,
      )
      if (ms === null) return ket

      if (!CHUNG_TIEN_TRINH) await dongLoi()
    }
  }

  if (CHE_DO_L3_ONLY || CHE_DO_EMPTY_DB) {
    // Bắt buộc đóng lõi trước khi xoá bảng để lõi phiên 4 khởi động lạnh chỉ từ DB đã dọn.
    await dongLoi()
    const keepL3 = !CHE_DO_EMPTY_DB
    const wiped = wipeRagKeepL3(DB_PATH, { keepL3 })
    const ragSach = (wiped.after.events ?? 0) === 0 && (wiped.after.vectors_meta ?? 0) === 0
    const l3HopLe = keepL3
      ? wiped.l3EdgesKept.length >= PHIEN.length
      : (wiped.after.l3_nodes ?? 0) === 0 && (wiped.after.l3_edges ?? 0) === 0
    ghi(
      keepL3
        ? 'Chế độ L3-only: đã xoá sạch RAG/events và giữ nguyên cạnh L3 (tất định)'
        : 'Chế độ Empty-DB: đã xoá sạch RAG và L3 (tất định)',
      ragSach && l3HopLe,
      `sau xoá: events=${wiped.after.events ?? 0}, vectors_meta=${wiped.after.vectors_meta ?? 0}, ` +
        `l3_nodes=${wiped.after.l3_nodes ?? 0}, l3_edges=${wiped.after.l3_edges ?? 0}`,
    )
    if (!ragSach || !l3HopLe) return ket
  }

  // Phiên 4: lõi mới (trừ khi chung tiến trình ở chế độ full) — chỉ còn DB để nhớ.
  const ma4 = await batDau()
  if (ma4) return ma4
  if (!CHE_DO_EMPTY_DB) {
    const tatCaCanh = PHIEN.every((p) => coCanh(p.canh))
    ghi('DB có đủ ba cạnh L3 nối các thực thể (tất định)', tatCaCanh,
      docDb((db) => db.prepare('SELECT source, relation, target FROM l3_edges WHERE obsolete = 0').all()
        .map((e) => `${e.source}-${e.relation}->${e.target}`).join('; ')))
  }

  console.log(`\n→ Phiên 4: "${CAU_HOI}"`)
  const { r, ok, giay } = await hoi(core, CAU_HOI, TEMPERATURE_P4)
  ghi('Phiên 4 có hồi âm', ok, ok ? `${giay}s` : locKetQua(r))
  const turnInfo = trichLlmTurn(core.stderr())
  if (turnInfo) {
    console.log(
      `   llm turn: prompt_tokens=${turnInfo.promptTokens ?? '?'} reused=${turnInfo.reusedPrefixTokens ?? '?'} ` +
        `prefill=${turnInfo.prefillTokens ?? '?'} prefill_ms=${turnInfo.prefillMs ?? '?'} compl=${turnInfo.completionTokens ?? '?'}`,
    )
  }

  let dapAnCungDat = false
  let nhacDu = false
  if (ok) {
    const traLoi = chuCuaChat(r)
    console.log(`   LIVA: ${traLoi.slice(0, 400)}`)
    const lower = traLoi.toLowerCase()
    const coMonDacSan = lower.includes('bánh tráng nướng')
    const thieu = CHI_TIET.filter(([t]) => !lower.includes(t.toLowerCase()))
    nhacDu = thieu.length === 0
    if (CHE_DO_EMPTY_DB) {
      dapAnCungDat = !coMonDacSan && thieu.length === CHI_TIET.length
      ghi(
        'Đối chứng âm DB rỗng: không bịa thực thể/đáp án từ bộ nhớ',
        dapAnCungDat,
        dapAnCungDat ? '0/3 thực thể (từ chối đúng)' : `bịa chi tiết (${CHI_TIET.length - thieu.length}/3)`,
      )
    } else {
      dapAnCungDat = coMonDacSan
      console.log(dapAnCungDat
        ? '✅ (cổng cứng — đáp án 3 chặng) Trả đúng món đặc sản: bánh tráng nướng'
        : '❌ (cổng cứng — đáp án 3 chặng) KHÔNG trả ra món "bánh tráng nướng"')
      console.log(nhacDu
        ? '✅ (cổng diễn đạt) Câu trả lời nhắc đủ ba thực thể: Zeta Labs, Đà Lạt, bánh tráng nướng'
        : `⚠️  (cổng diễn đạt) Câu trả lời thiếu: ${thieu.map(([t, m]) => `"${t}" — ${m}`).join('; ')}. Đọc nguyên văn ở trên để tự thẩm định.`)
    }
  }

  const datDbCung = ket.every((x) => x.dat)
  const datCongCung = datDbCung && dapAnCungDat
  console.log('\n── Điều kiện nghiệm thu U13 (QD-U13) ──')
  if (CHE_DO_EMPTY_DB) {
    console.log(datCongCung
      ? '✅ ĐẠT ĐỐI CHỨNG ÂM (Empty-DB): DB sạch và lõi không bịa đặt.'
      : '❌ TRƯỢT ĐỐI CHỨNG ÂM (Empty-DB).')
  } else {
    console.log(`• Cổng cứng (DB/L3 + đáp án 3 chặng "${cheDo}"): ${datCongCung ? '✅ ĐẠT' : '❌ TRƯỢT'}`)
    console.log(`• Cổng diễn đạt (nhắc đủ 3 thực thể; chấm temperature=0 hoặc ≥ 4/5 ở 0,3): ${nhacDu ? '✅ ĐẠT lượt này' : '⚠️ THIẾU mắt xích ở lượt này'}`)
    if (!CHE_DO_L3_ONLY) {
      console.log('   Ghi chú: chạy thêm `--l3-only` để tách riêng đóng góp của đồ thị CSR+PPR khỏi RAG vector.')
    }
  }
  return { ket, datCongCung }
}

let ketThucHienTai = async () => {}

main()
  .then(async (r) => {
    await ketThucHienTai()
    donDep()
    if (typeof r === 'number') process.exit(r)
    const list = Array.isArray(r) ? r : r.ket
    const truot = list.filter((x) => !x.dat).length
    const datCongCung = Array.isArray(r) ? truot === 0 : r.datCongCung
    console.log(`\n${list.length - truot}/${list.length} phép kiểm DB/L3 tất định đạt`)
    process.exit(datCongCung ? 0 : 1)
  })
  .catch(async (e) => {
    console.error('LỖI:', e)
    await ketThucHienTai()
    donDep()
    process.exit(1)
  })
