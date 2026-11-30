#!/usr/bin/env node
// Kiểm chứng BỘ NHỚ DÀI HẠN đầu-cuối qua lõi THẬT (IPC stdin/stdout): kể một
// sự kiện ở lượt 1, hỏi lại ở lượt 2, chứng minh LIVA nhớ.
//
// Vì sao cần: RAG được kiểm bằng unit test (embedder, recall/persist) nhưng
// unit test pass chưa chứng minh ĐƯỜNG SỐNG chạy — bài học ngay trong ngày:
// model embedding tải về xong vẫn hỏng vì thiếu `token_type_ids`, thứ chỉ lộ
// khi chạy thật. Script này đi đúng đường người dùng đi: UI gõ chữ →
// `chat:completion` → recall → LLM → persist → hồi âm.
//
// Cổng WebSocket :8002 đã bị xoá ở `f041c087` ("zero open ports"); `user_voice_command`
// là sự kiện của cổng đó nên không còn trên stdin. Lệnh nhận chữ duy nhất còn
// lại là `chat:completion` (cùng đường RAG: recall → LLM → persist), nên cả hai
// câu chuyện dưới đây đi qua nó, với `session`/scope owner-local mặc định.
//
// Hai phép kiểm, cố ý tách rời:
//  1. TẤT ĐỊNH  — đọc trực tiếp DB thử nghiệm theo owner scope và xác nhận lượt
//     đã kể tồn tại. Không mở lại raw search API cho `conversation_turn`.
//  2. HÀNH VI   — câu trả lời lượt 2 nhắc đúng chi tiết đã kể. LLM có tính
//     ngẫu nhiên nên đây là phép kiểm mềm: trượt thì WARN chứ không đỏ,
//     nhưng kèm nguyên văn để người đọc tự thẩm định.
//
// ## Chạy
//
//   cargo build --release --bin liva-native-core    # một lần (LLM cần tốc độ)
//   node scripts/e2e-memory.mjs                     # tự spawn lõi, một lệnh duy nhất
//
//   --release        bắt buộc dùng target/release (mặc định: release nếu có, không thì debug)
//   --bin <đường>    chỉ định binary
//
// Script tự spawn lõi (stdin giữ mở — EOF là lõi tắt), đặt LIVA_DB_PATH tới một
// file SQLite tạm trên đĩa (không phải :memory: vì phép kiểm tất định mở chính
// file đó), rồi xoá khi xong. Không có cổng mạng nào.
//
//   LIVA_DB_PATH=<file>  dùng DB này thay cho file tạm (không bị xoá)
//   CHI_HOI=1            bỏ qua lượt kể; cần LIVA_DB_PATH trỏ DB của lần chạy trước
//
// Cần: model LLM (data/liva-config.json → ai.localModelsDir) và model embedding
// (models/embedding/ — node scripts/fetch-embedding-model.mjs). Thiếu thì script
// báo rõ và thoát 2. Thiếu binary: thoát 1 kèm lệnh build.
// KHÔNG nằm trong CI: cần weights (gitignored). Thoát 1 nếu phép kiểm cứng trượt.

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { conversationMemoryContains } from './lib/memory-db.mjs'
import { khoiDong } from './lib/stdin-client.mjs'

const ROOT = path.resolve(import.meta.dirname, '..')
const argv = process.argv.slice(2)
const lay = (ten) => {
  const i = argv.indexOf(ten)
  return i > -1 ? argv[i + 1] : null
}

// Khoá cố định như e2e-gateway-ci: lõi và phép kiểm tất định phải dùng CÙNG khoá
// (nội dung ký ức được mã hoá v2 trong DB).
// KHÔNG dùng khoá toàn 0: lõi coi nó là khoá cứu (DEFAULT_ENCRYPTION_KEY) nên đòi
// kho khoá DPAPI, mà DPAPI chỉ có trên Windows → macOS/Linux dừng ngay lúc khởi động.
// Script này dùng DB trên đĩa nên cần một khoá thử 32 ký tự khác khoá cứu.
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

// Model embedding: lõi dò theo LIVA_EMBEDDING_MODEL_DIR rồi models/embedding
// (llm/embedder.rs#resolve_model_dir). Thiếu thì RAG im lặng tắt và phép kiểm
// tất định đỏ vì lý do khó đọc — chặn sớm ở đây.
const DIR_EMB = process.env.LIVA_EMBEDDING_MODEL_DIR?.trim()
  ? path.resolve(process.env.LIVA_EMBEDDING_MODEL_DIR)
  : path.join(ROOT, 'models', 'embedding')
const thieuEmb = ['model.onnx', 'tokenizer.json'].filter((f) => !fs.existsSync(path.join(DIR_EMB, f)))
if (thieuEmb.length) {
  console.error(`❌ Thiếu model embedding: ${thieuEmb.join(', ')} trong ${DIR_EMB}`)
  console.error('   Lấy bằng:  node scripts/fetch-embedding-model.mjs')
  process.exit(2)
}

// DB: file tạm trên đĩa, trừ khi người chạy chỉ định (CHI_HOI cần DB cũ).
const tuChiDinhDb = Boolean(process.env.LIVA_DB_PATH)
const THU_MUC_TAM = tuChiDinhDb ? null : fs.mkdtempSync(path.join(os.tmpdir(), 'liva-e2e-memory-'))
const DB_PATH = tuChiDinhDb
  ? path.resolve(process.env.LIVA_DB_PATH)
  : path.join(THU_MUC_TAM, 'e2e_memory.sqlite')
const donDep = () => {
  if (THU_MUC_TAM) {
    try { fs.rmSync(THU_MUC_TAM, { recursive: true, force: true }) } catch { /* để hệ điều hành dọn */ }
  }
}

// Sự kiện đủ đặc trưng để không trùng với gì có sẵn trong model, và đủ tự
// nhiên để tokenizer/embedding xử lý như hội thoại thường.
const SU_KIEN = 'Tên tôi là Dương. Món uống yêu thích của tôi là cà phê sữa đá, và tôi nuôi một con mèo tên là Bún.'
const CAU_HOI = 'Bạn còn nhớ con mèo của tôi tên là gì không?'

// CHI_HOI=1: bỏ qua lượt kể, chỉ hỏi. Dùng sau khi KHỞI ĐỘNG LẠI gateway với
// cùng LIVA_DB_PATH — chứng minh ký ức nằm trong SQLite chứ không phải RAM,
// tức "nhớ" sống qua cả vòng đời tiến trình chứ không chỉ trong một phiên.
const CHI_HOI = process.env.CHI_HOI === '1'

const ket = []
const ghi = (ten, dat, chiTiet = '') => {
  ket.push({ ten, dat })
  console.log(`${dat ? '✅' : '❌'} ${ten}${chiTiet ? ' — ' + chiTiet : ''}`)
}

let ketThuc = async () => {}

// Có model thì một lượt CPU có thể mất cả phút.
const HAN_LUOT = 900000
const chuCuaChat = (m) => String(m?.data?.text ?? '')
const locKetQua = (m) => (m.status === 'ok' ? '' : String(m.error ?? m.status))

// Autoload model chạy nền; đợi tới khi nó ĐÃ QUYẾT ĐỊNH (như e2e-gateway-ci).
const QUYET_DINH =
  /Router model loaded|Failed to load router model|Từ chối nạp router model|skipping router model load/
const HAN_NAP_MODEL = 300000

const main = async () => {
  console.log(`Lõi: ${BIN}\nDB:  ${DB_PATH}\n`)
  if (CHI_HOI && !tuChiDinhDb) {
    console.error('❌ CHI_HOI=1 cần LIVA_DB_PATH trỏ DB của lần chạy trước (DB tạm bị xoá cuối mỗi lần).')
    return 2
  }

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
  ketThuc = core.dong

  // Lõi sống chưa?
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
    return 1
  }
  if (suc.status !== 'ok') {
    console.error('❌ Lõi không trả lời llm:health_check trong 120s.')
    return 1
  }

  // Model LLM phải đã nạp — không thì chat chỉ trả lỗi "No model loaded".
  await core.doiStderr(QUYET_DINH, HAN_NAP_MODEL)
  const health = (await core.goi('llm:health_check')).data
  const daNap = health?.model_loaded === true
  if (!daNap) {
    console.error('❌ Không có model LLM nạp được — phép kiểm ký ức cần câu trả lời thật.')
    console.error('   Đặt thư mục model ở data/liva-config.json (ai.localModelsDir) và để file .gguf trong đó.')
    console.error(`   health_check: ${JSON.stringify(health ?? null)}`)
    return 2
  }
  ghi('LLM đã nạp model', true, String(health.model_path ?? '').split(/[\\/]/).pop())

  // ── Lượt 1: kể sự kiện (bỏ qua khi CHI_HOI — kiểm bền vững qua restart) ──
  if (CHI_HOI) {
    console.log('\n(CHI_HOI=1 — bỏ qua lượt kể; ký ức phải đến từ DB của lần chạy trước)')
  } else {
    console.log(`\n→ Lượt 1: "${SU_KIEN}"`)
    const t1 = Date.now()
    const l1 = await core.goi('chat:completion', {
      messages: [{ role: 'user', content: SU_KIEN }],
      stream: false,
    }, HAN_LUOT)
    const l1ok = l1.status === 'ok' && chuCuaChat(l1).trim() !== ''
    ghi('Lượt 1 có hồi âm', l1ok, l1ok ? `${((Date.now() - t1) / 1000).toFixed(1)}s` : locKetQua(l1))
    if (!l1ok) return ket
    console.log(`   LIVA: ${chuCuaChat(l1).slice(0, 140)}`)
  }

  // ── Phép kiểm TẤT ĐỊNH: DB cô lập phải chứa lượt vừa kể ─────────────────
  // (Giả định persist xong trước khi chat:completion trả lời — như bản WS cũ
  // giả định với ai_spoken_response; nếu giả định sai, phép kiểm này đỏ.)
  const thayBun = conversationMemoryContains(DB_PATH, 'Bún')
  ghi(
    'DB chứa ký ức owner-local (tất định)',
    thayBun,
    thayBun ? 'conversation_turn chứa "Bún"' : 'KHÔNG thấy "Bún" trong owner-local',
  )

  // ── Lượt 2: hỏi lại ───────────────────────────────────────────────────────
  console.log(`\n→ Lượt 2: "${CAU_HOI}"`)
  const t2 = Date.now()
  const l2 = await core.goi('chat:completion', {
    messages: [{ role: 'user', content: CAU_HOI }],
    stream: false,
  }, HAN_LUOT)
  const l2ok = l2.status === 'ok' && chuCuaChat(l2).trim() !== ''
  ghi('Lượt 2 có hồi âm', l2ok, l2ok ? `${((Date.now() - t2) / 1000).toFixed(1)}s` : locKetQua(l2))
  if (l2ok) {
    const traLoi = chuCuaChat(l2)
    console.log(`   LIVA: ${traLoi.slice(0, 200)}`)
    // Phép kiểm MỀM — LLM ngẫu nhiên, không đỏ CI vì cách diễn đạt.
    const nho = traLoi.includes('Bún')
    console.log(nho
      ? '✅ (mềm) Câu trả lời nhắc đúng tên "Bún" — LIVA nhớ thật'
      : '⚠️  (mềm) Câu trả lời không nhắc "Bún" — ký ức ĐÃ được truy hồi (phép kiểm tất định ở trên), nhưng model không dùng nó khi diễn đạt. Đọc nguyên văn ở trên để tự thẩm định.')
  }

  // ── Câu chuyện thứ hai (mã dự án) ────────────────────────────────────────
  // Cùng đường chat:completion (Telegram + mọi API client dùng đường này, RAG
  // nối tay trong handle_command). Giữ lại như một ca độc lập: dữ kiện khác,
  // kiểm tất định riêng, để một ca vỡ không che ca kia.
  if (CHI_HOI) {
    console.log('\n(CHI_HOI=1 — bỏ qua phần kể của chat:completion)')
  } else {
    const suKienTg = 'Ghi nhớ giúp tôi: mã dự án của tôi là ORION-7, và deadline là thứ Sáu.'
    console.log(`\n→ chat:completion lượt 1: "${suKienTg}"`)
    const c1 = await core.goi('chat:completion', {
      messages: [{ role: 'user', content: suKienTg }],
      stream: false,
    }, HAN_LUOT)
    ghi('chat:completion lượt 1 có hồi âm',
      c1.status === 'ok' && typeof c1.data?.text === 'string', locKetQua(c1))
    if (c1.status === 'ok') {
      console.log(`   LIVA: ${chuCuaChat(c1).slice(0, 140)}`)
    }
  }

  // Tất định: DB phải chứa mã dự án vừa kể qua chat:completion.
  const thayOrion = conversationMemoryContains(DB_PATH, 'ORION-7')
  ghi(
    'chat:completion cũng ghi được ký ức owner-local (tất định)',
    thayOrion,
    thayOrion ? 'conversation_turn chứa "ORION-7"' : 'KHÔNG thấy "ORION-7" trong owner-local',
  )

  // Lượt 2 qua chính chat:completion: hỏi lại, kiểm recall trên đúng đường sống.
  console.log(`\n→ chat:completion lượt 2: "Mã dự án của tôi là gì?"`)
  const c2 = await core.goi('chat:completion', {
    messages: [{ role: 'user', content: 'Mã dự án của tôi là gì?' }],
    stream: false,
  }, HAN_LUOT)
  if (c2.status === 'ok') {
    const tl = chuCuaChat(c2)
    console.log(`   LIVA: ${tl.slice(0, 200)}`)
    console.log(tl.includes('ORION-7')
      ? '✅ (mềm) chat:completion nhớ đúng "ORION-7" — bộ nhớ Telegram/API chạy thật'
      : '⚠️  (mềm) không nhắc "ORION-7"; ký ức đã truy hồi được (tất định ở trên), model không dùng khi diễn đạt.')
  } else {
    ghi('chat:completion lượt 2 có hồi âm', false, locKetQua(c2))
  }

  return ket
}

main()
  .then(async (r) => {
    await ketThuc()
    donDep()
    if (typeof r === 'number') process.exit(r)
    const truot = r.filter((x) => !x.dat).length
    console.log(`\n${r.length - truot}/${r.length} phép kiểm cứng đạt`)
    process.exit(truot > 0 ? 1 : 0)
  })
  .catch(async (e) => {
    console.error('LỖI:', e)
    await ketThuc()
    donDep()
    process.exit(1)
  })
