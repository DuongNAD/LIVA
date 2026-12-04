// Test cho bộ dò trích dẫn tài liệu — riêng nhánh "ngoài repo / gitlink".
//
// Vì sao nhánh này đáng có test trong khi phần còn lại của script thì chưa:
// nó là nhánh **nới lỏng** duy nhất được thêm vào một bộ kiểm mà cả file
// `docs-citations.mjs` sinh ra để diệt kiểu lỗi "luôn xanh". Một nhánh nới
// lỏng viết rộng quá tay sẽ nuốt luôn nhóm `file-khong-ton-tai` — tức mọi lỗi
// gõ nhầm đường dẫn hoá im lặng — và **không ai phát hiện được**, vì triệu
// chứng của nó chính là "cổng vẫn xanh".
//
// Nên hai test dưới đây đi thành một CẶP, và cặp đó mới là phép kiểm:
//   1. đường dẫn dưới gitlink  → PHẢI được bỏ qua  (nếu không, CI đỏ vĩnh viễn)
//   2. đường dẫn gõ nhầm       → PHẢI vẫn báo hỏng (nếu không, cổng thành đồ trang trí)
// Bỏ test (2) thì test (1) một mình sẽ xanh cả khi ai đó nới thành "bỏ qua mọi
// đường dẫn không tồn tại".
//
// Bối cảnh lịch sử: ngày 29/07/2026 `docs-citations` XANH trên máy dev và ĐỎ
// trên CI cho cùng một commit. Máy dev có `models/nemotron-asr/` (repo git lồng
// + LFS, tải out-of-band); git ghi thư mục đó là gitlink (mode 160000) nhưng
// repo không có `.gitmodules`, nên bản checkout của CI chỉ có thư mục RỖNG.
//
// Chạy: node --test scripts/docs-citations.test.mjs
//
// ⚠️ Lưu ý: tính tới 29/07/2026 CI **không** chạy bất kỳ file `scripts/*.test.mjs`
// nào (xem `.github/workflows/test.yml`) — kể cả hai file test đã có từ trước.
// Test này vì thế là lưới an toàn cho người chạy tay, chưa phải một cổng.

import { test } from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import { execFileSync } from 'node:child_process'

const REPO = path.resolve(import.meta.dirname, '..')

/** Thư mục gitlink đầu tiên trong index, hoặc `null` nếu repo không có cái nào. */
function gitlinkDauTien() {
  const ra = execFileSync('git', ['ls-files', '-s'], { cwd: REPO, encoding: 'utf8' })
  const dong = ra.split('\n').find((l) => l.startsWith('160000 '))
  return dong ? dong.split('\t')[1] : null
}

/**
 * Viết một tài liệu tạm dưới `docs/`, chạy bộ dò, rồi xoá.
 *
 * Phải đặt trong `docs/` thật vì bộ dò quét cứng thư mục đó. Xoá trong
 * `finally` để một assert đỏ không bỏ lại rác làm hỏng lần chạy sau — đúng
 * kiểu nhiễu khiến người ta nghi nhầm mã nguồn.
 */
function doVoiTaiLieu(noiDung) {
  const rel = `docs/_test-citations-${process.pid}.md`
  const abs = path.join(REPO, rel)
  fs.writeFileSync(
    abs,
    `---\ntitle: "test tạm"\nupdated: 2026-07-29\nstatus: living\nowns: []\ncovers: []\n---\n# test tạm\n\n${noiDung}\n`,
  )
  try {
    const ra = execFileSync('node', ['scripts/docs-citations.mjs', '--json'], {
      cwd: REPO,
      encoding: 'utf8',
    })
    const bao = JSON.parse(ra)
    return (bao.findings ?? []).filter((f) => f.doc === rel)
  } catch (e) {
    // Thoát 1 khi có neo hỏng — vẫn có JSON trên stdout, đó mới là thứ cần đọc.
    const bao = JSON.parse(e.stdout)
    return (bao.findings ?? []).filter((f) => f.doc === rel)
  } finally {
    fs.rmSync(abs, { force: true })
  }
}

test('toạ độ dưới cây gitlink được bỏ qua, không báo hỏng', () => {
  const gitlink = gitlinkDauTien()
  assert.ok(
    gitlink,
    'repo không còn gitlink nào — test này mất đối tượng, hãy xoá nó thay vì để xanh rỗng',
  )

  // Cố ý trỏ vào một file KHÔNG tồn tại kể cả trên máy dev: nếu test dùng file
  // có thật thì nó sẽ xanh nhờ nhánh hỏi-đĩa cũ, và không kiểm được nhánh mới.
  const ket = doVoiTaiLieu(`Trỏ vào gitlink: \`${gitlink}/khong-ton-tai-o-dau-ca.rs:1\``)

  assert.deepEqual(
    ket,
    [],
    'nội dung dưới gitlink không thể có ở bất kỳ checkout nào ⇒ phải xử như "ngoài repo"',
  )
})

test('đường dẫn gõ nhầm NGOÀI gitlink vẫn phải báo hỏng', () => {
  // `normalize.rs` — thiếu chữ "r" so với `normalizer.rs` có thật. Đây là ca
  // giữ cho nhánh nới lỏng ở trên không bị viết rộng thành "bỏ qua mọi thứ
  // không tồn tại".
  const ket = doVoiTaiLieu('Gõ nhầm: `liva-native-core/src/tts/normalize.rs:1`')

  assert.equal(ket.length, 1, 'đường dẫn không tồn tại ngoài gitlink phải bị bắt')
  assert.equal(ket[0].loai, 'file-khong-ton-tai')
})

test('citation checker chỉ lập chỉ mục file được git theo dõi', () => {
  const rel = `tools/wakeword/work/_test-citations-untracked-${process.pid}.rs`
  const abs = path.join(REPO, rel)
  fs.mkdirSync(path.dirname(abs), { recursive: true })
  fs.writeFileSync(abs, 'pub fn untracked_only() {}\n')

  try {
    const ket = doVoiTaiLieu(`File sinh cục bộ không được tính là nguồn: \`${rel}:1\``)
    assert.equal(ket.length, 1, 'file không track phải vắng khỏi chỉ mục citation')
    assert.equal(ket[0].loai, 'file-khong-ton-tai')
  } finally {
    fs.rmSync(abs, { force: true })
  }
})

test('citation checker bỏ qua đúng snapshot FREEZE từ document inventory', () => {
  const raw = execFileSync('node', ['scripts/docs-citations.mjs', '--json'], {
    cwd: REPO,
    encoding: 'utf8',
  })
  const report = JSON.parse(raw)

  // 1. Vùng đông lạnh / lưu trữ phải được ghi nhận và có danh sách files nhất quán
  assert.ok(report.dongBang.docs > 0, 'vùng 99-luu-tru phải được ghi nhận trong dongBang')
  assert.equal(
    report.dongBang.docs,
    report.dongBang.files.length,
    'số lượng dongBang.docs phải khớp với độ dài danh sách dongBang.files',
  )

  // 2. Các snapshot tài liệu lịch sử đã di trú vào docs/99-luu-tru/ phải nằm trong danh sách đóng băng
  assert.ok(
    report.dongBang.files.includes('docs/99-luu-tru/bao-cao-lich-su/00-bao-cao-khao-sat-goc-2026-07.md'),
    'snapshot khảo sát gốc phải nằm trong danh sách tài liệu đóng băng',
  )
  assert.ok(
    report.dongBang.files.includes('docs/99-luu-tru/bao-cao-lich-su/04-de-xuat-tich-hop-openspace.md'),
    'đề xuất OpenSpace đã FREEZE không được so citation với HEAD và phải nằm trong dongBang',
  )
  assert.ok(
    report.dongBang.files.includes('docs/99-luu-tru/ban-ve-va-khao-sat-2026-07/03-duong-ong-thoai.md'),
    'khảo sát voice cũ đã hoàn tất di trú phải được bỏ qua như snapshot trong dongBang',
  )
  assert.ok(
    report.dongBang.files.includes('docs/99-luu-tru/ban-ve-va-khao-sat-2026-07/05-agent-bo-nho-va-tien-hoa.md'),
    'khảo sát agent/memory/evolution cũ phải được bỏ qua như snapshot trong dongBang',
  )

  // 3. Các tài liệu canonical KEEP ở 01-kien-truc, 02-thanh-phan, 03-phat-trien-van-hanh KHÔNG được nằm trong dongBang
  assert.ok(
    !report.dongBang.files.includes('docs/01-kien-truc/01-tong-quan-va-tam-nhin.md'),
    'tài liệu kiến trúc canonical KEEP phải tiếp tục được quét (không thuộc dongBang)',
  )
  assert.ok(
    !report.dongBang.files.includes('docs/02-thanh-phan/01-liva-native-core.md'),
    'tài liệu crate canonical KEEP phải tiếp tục được quét (không thuộc dongBang)',
  )
  assert.ok(
    !report.dongBang.files.includes('docs/03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md'),
    'tài liệu vận hành canonical KEEP phải tiếp tục được quét (không thuộc dongBang)',
  )

  // 4. Kiểm tra tính toàn vẹn của tập tài liệu sống được quét: mọi file .md
  //    trong docs/ ngoài 99-luu-tru/ đều phải được quét, không thiếu cái nào.
  //    Đếm từ đĩa thay vì ghi cứng một con số (từng là 17), vì con số cứng
  //    đỏ mỗi lần thêm một tài liệu mà không nói được gì về lỗi thật.
  const demTaiLieuSong = (dir) =>
    fs.readdirSync(dir, { withFileTypes: true }).reduce((n, e) => {
      if (e.isDirectory()) return e.name === '99-luu-tru' ? n : n + demTaiLieuSong(path.join(dir, e.name))
      return n + (e.name.endsWith('.md') ? 1 : 0)
    }, 0)
  const soTaiLieuSong = demTaiLieuSong(path.join(REPO, 'docs'))
  assert.ok(soTaiLieuSong > 0, 'docs/ phải có tài liệu sống')
  assert.equal(report.docs, soTaiLieuSong, `phải quét đúng ${soTaiLieuSong} tài liệu sống`)
  assert.deepEqual(report.frozenDocsSkipped, [], 'không còn tài liệu FREEZE nào rải rác ngoài docs/99-luu-tru/')
})

test('file còn trong git index nhưng đã bị xoá trên đĩa phải báo file-khong-ton-tai thay vì sập TypeError', () => {
  const relTracked = 'scripts/check-dll-deps.test.mjs'
  const absTracked = path.join(REPO, relTracked)
  const backup = `${absTracked}.m29-bak-${process.pid}`
  assert.ok(fs.existsSync(absTracked), `thiếu fixture git-tracked ${relTracked}`)

  fs.renameSync(absTracked, backup)
  try {
    const ket = doVoiTaiLieu(`File đã xoá trên đĩa: \`${relTracked}:1\``)
    assert.equal(ket.length, 1, 'phải báo 1 lỗi thay vì ném TypeError khi docFile trả null')
    assert.equal(ket[0].loai, 'file-khong-ton-tai')
    assert.equal(ket[0].target, relTracked)
  } finally {
    if (fs.existsSync(backup)) {
      fs.renameSync(backup, absTracked)
    }
  }
})
