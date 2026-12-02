// Chép 4 DLL runtime VC++ (bản retail x64) cạnh binary trước khi `tauri build` đóng gói.
//
// # Vì sao cần bước này (QD-VCRT, phương án A)
//
// Lõi Rust nhúng llama.cpp và ONNX Runtime (`ort-sys` / `onnxruntime.lib`), cả hai
// đều là mã C++ biên dịch với CRT động (`/MD`). Bản release của `liva-native-core.exe`
// và `liva-desktop.exe` import trực tiếp `MSVCP140.dll`, `MSVCP140_1.dll` (và
// `MSVCP140.dll` kéo bắc cầu `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`). Máy Windows
// sạch chưa cài VC++ Redistributable sẽ không khởi động được ứng dụng nếu thiếu 4 DLL này.
//
// Theo điều khoản Distributable Code của Microsoft Visual Studio
// (https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution và
// https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files),
// bản retail trong `VC\Redist\MSVC\<ver>\x64\Microsoft.VC14x.CRT\` được phép triển khai
// app-local ngay cạnh `.exe`. Tuyệt đối KHÔNG phân phối bản debug (`*d.dll` trong
// `debug_nonredist`) và KHÔNG commit các file DLL này vào git.
//
// # Vì sao đích là thư mục `liva-desktop/src-tauri/vc-runtime` ánh xạ vào `./`
//
// Giống `cuda-redist`: Windows DLL loader tìm trong thư mục chứa `.exe`. Trong
// `tauri.conf.json`, `"vc-runtime": "./"` đặt 4 DLL ngay cạnh `liva-desktop.exe`.
// `liva-desktop/src-tauri/build.rs` tạo sẵn thư mục rỗng để `cargo check --workspace`
// (kể cả trên Linux/macOS) không lỗi `ResourcePathNotFound`.
//
// # Dùng
//
//   node scripts/stage-vc-runtime.mjs                  # dàn dựng, báo lỗi nếu thiếu
//   node scripts/stage-vc-runtime.mjs --check          # chỉ kiểm tìm thấy nguồn redist
//   node scripts/stage-vc-runtime.mjs --verify-staged  # kiểm thư mục đích đã đủ 4 DLL
//   node scripts/stage-vc-runtime.mjs --clean          # xoá thư mục dàn dựng

import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const ROOT = path.resolve(import.meta.dirname, '..')
export const DICH_MAC_DINH = path.join(ROOT, 'liva-desktop', 'src-tauri', 'vc-runtime')

/** Đúng 4 DLL retail x64 đóng kín tập phụ thuộc VC++ của liva-desktop.exe và liva-native-core.exe. */
export const DLL = [
  'msvcp140.dll',
  'msvcp140_1.dll',
  'vcruntime140.dll',
  'vcruntime140_1.dll',
]

const MAU_PHIEN_BAN = /^\d+(?:\.\d+)+$/
const MAU_THU_MUC_CRT = /^Microsoft\.VC(\d+)\.CRT$/i

/** So sánh hai chuỗi phiên bản số dạng "14.52.37029" vs "14.44.35112". Trả về >0 nếu a > b. */
export function soSanhPhienBan(a, b) {
  const pa = String(a || '0').split('.').map((x) => Number.parseInt(x, 10) || 0)
  const pb = String(b || '0').split('.').map((x) => Number.parseInt(x, 10) || 0)
  const n = Math.max(pa.length, pb.length)
  for (let i = 0; i < n; i++) {
    const da = pa[i] ?? 0
    const db = pb[i] ?? 0
    if (da !== db) return da - db
  }
  return 0
}

/** Từ chối tuyệt đối thư mục chứa DLL debug không được phép phân phối hoặc OneCore. */
export function laDuongDanCam(duongDan) {
  const doan = path.resolve(duongDan).split(/[\\/]+/).map((s) => s.toLowerCase())
  return doan.some((s) => s === 'debug_nonredist' || s === 'onecore')
}

function docThuMucAnToan(dir) {
  try {
    return fs.readdirSync(dir, { withFileTypes: true })
  } catch {
    return []
  }
}

/**
 * Kiểm tra một thư mục `Microsoft.VC14x.CRT` có đủ 4 DLL retail (size > 0) hay không.
 * Trả về bản đồ `{ tenThuong: duongDanThat }` nếu đủ, hoặc `{ thieu: [...] }`.
 */
function kiemTraThuMucCrt(dir) {
  if (laDuongDanCam(dir)) return { thieu: [...DLL], cam: true }
  const entries = docThuMucAnToan(dir)
  const theoTen = new Map()
  for (const e of entries) {
    if (!e.isFile()) continue
    theoTen.set(e.name.toLowerCase(), path.join(dir, e.name))
  }
  const files = {}
  const thieu = []
  for (const ten of DLL) {
    const p = theoTen.get(ten)
    if (!p) {
      thieu.push(ten)
      continue
    }
    const st = fs.statSync(p)
    if (!st.isFile() || st.size <= 0) {
      thieu.push(ten)
      continue
    }
    files[ten] = p
  }
  return thieu.length ? { thieu } : { files }
}

/**
 * Quét một gốc redist (`VC\Redist\MSVC`, `VC\Redist\MSVC\<ver>`, `<ver>\x64`, hoặc
 * trực tiếp `Microsoft.VC14x.CRT`) để gom mọi ứng viên hợp lệ.
 */
export function timUngVienCrt(goc, nguonNhan) {
  if (!goc || !fs.existsSync(goc) || laDuongDanCam(goc)) return []
  const ungVien = []

  const thuThem = (crtDir, phienBanMsvc, crtSo) => {
    if (laDuongDanCam(crtDir)) return
    const kq = kiemTraThuMucCrt(crtDir)
    if (kq.files) {
      ungVien.push({
        duongDan: crtDir,
        phienBanMsvc: phienBanMsvc || '0',
        crtSo: crtSo || 0,
        nguon: nguonNhan,
        files: kq.files,
      })
    }
  }

  // Trường hợp 1: goc chính là thư mục Microsoft.VC14x.CRT (hoặc thư mục chứa thẳng 4 DLL).
  const baseName = path.basename(goc)
  const khopBase = baseName.match(MAU_THU_MUC_CRT)
  if (khopBase) {
    const parentVer = path.basename(path.dirname(path.dirname(goc)))
    thuThem(goc, MAU_PHIEN_BAN.test(parentVer) ? parentVer : '0', Number(khopBase[1]))
    return ungVien
  }

  // Trường hợp 2: goc là `...\x64` chứa `Microsoft.VC14x.CRT`.
  const quetX64 = (x64Dir, verLabel) => {
    if (!fs.existsSync(x64Dir) || laDuongDanCam(x64Dir)) return
    for (const e of docThuMucAnToan(x64Dir)) {
      if (!e.isDirectory()) continue
      const m = e.name.match(MAU_THU_MUC_CRT)
      if (!m) continue
      thuThem(path.join(x64Dir, e.name), verLabel, Number(m[1]))
    }
  }

  if (baseName.toLowerCase() === 'x64') {
    const parentVer = path.basename(path.dirname(goc))
    quetX64(goc, MAU_PHIEN_BAN.test(parentVer) ? parentVer : '0')
    return ungVien
  }

  // Trường hợp 3: goc là `VC\Redist\MSVC\<ver>` (chứa `x64\Microsoft.VC14x.CRT`).
  const x64TrucTiep = path.join(goc, 'x64')
  if (fs.existsSync(x64TrucTiep)) {
    quetX64(x64TrucTiep, MAU_PHIEN_BAN.test(baseName) ? baseName : '0')
  }

  // Trường hợp 4: goc là `VC\Redist\MSVC` chứa nhiều thư mục phiên bản `<ver>\x64\Microsoft.VC14x.CRT`.
  for (const e of docThuMucAnToan(goc)) {
    if (!e.isDirectory()) continue
    if (e.name.toLowerCase() === 'debug_nonredist' || e.name.toLowerCase() === 'onecore') continue
    if (!MAU_PHIEN_BAN.test(e.name)) continue
    quetX64(path.join(goc, e.name, 'x64'), e.name)
  }

  return ungVien
}

/** Gọi `vswhere.exe` (nếu có trên Windows) để lấy mọi thư mục cài đặt VS / Build Tools. */
function goiVswhere(env = process.env) {
  const pf86 = env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)'
  const vswhere = path.join(pf86, 'Microsoft Visual Studio', 'Installer', 'vswhere.exe')
  if (!fs.existsSync(vswhere)) return []

  const chay = (args) => {
    const r = spawnSync(vswhere, args, { encoding: 'utf8', windowsHide: true })
    if (r.status !== 0 || !r.stdout) return []
    return r.stdout
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean)
  }

  const uuTien = chay([
    '-all',
    '-products',
    '*',
    '-requires',
    'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
    '-property',
    'installationPath',
  ])
  const tatCa = chay(['-all', '-products', '*', '-property', 'installationPath'])
  return [...new Set([...uuTien, ...tatCa])]
}

/** Quét các gốc cài đặt Visual Studio / Build Tools phổ biến trên Windows. */
function gocMacDinhWindows(env = process.env) {
  const ketQua = []
  const them = (p) => {
    if (fs.existsSync(p)) ketQua.push(p)
  }

  them('C:\\BuildTools\\VC\\Redist\\MSVC')
  for (const base of [
    env.ProgramFiles || 'C:\\Program Files',
    env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)',
  ]) {
    const vsRoot = path.join(base, 'Microsoft Visual Studio')
    if (!fs.existsSync(vsRoot)) continue
    for (const nam of docThuMucAnToan(vsRoot)) {
      if (!nam.isDirectory()) continue
      const namDir = path.join(vsRoot, nam.name)
      for (const ban of docThuMucAnToan(namDir)) {
        if (!ban.isDirectory()) continue
        them(path.join(namDir, ban.name, 'VC', 'Redist', 'MSVC'))
      }
    }
  }
  return [...new Set(ketQua)]
}

/**
 * Tìm thư mục CRT redist chính thức mới nhất có đủ 4 DLL retail x64.
 * Thứ tự: `VCToolsRedistDir` → `vswhere.exe` → đường dẫn mặc định của VS / Build Tools.
 */
export function timThuMucRedist({
  env = process.env,
  vswhereInstalls = null,
  defaultRoots = null,
} = {}) {
  // 1. VCToolsRedistDir (do VS Developer Prompt / MSBuild đặt) — ưu tiên tuyệt đối.
  if (env.VCToolsRedistDir && env.VCToolsRedistDir.trim()) {
    const raw = env.VCToolsRedistDir.trim()
    if (laDuongDanCam(raw)) {
      return {
        loi: `VCToolsRedistDir trỏ vào thư mục cấm (debug_nonredist/onecore): ${raw}`,
      }
    }
    const uv = timUngVienCrt(raw, 'VCToolsRedistDir')
    if (uv.length) {
      uv.sort((a, b) => soSanhPhienBan(b.phienBanMsvc, a.phienBanMsvc) || b.crtSo - a.crtSo)
      return { chon: uv[0] }
    }
    return {
      loi: `VCToolsRedistDir không chứa đủ 4 DLL retail x64 (${DLL.join(', ')}): ${raw}`,
    }
  }

  // 2. Gom từ vswhere + đường dẫn mặc định rồi chọn phiên bản MSVC redist lớn nhất
  // (trên CI windows-2025-vs2026 là VS 18 / 14.52+, máy local có thể là VS 2022 / 14.44).
  const ungVien = []
  const installs = vswhereInstalls ?? goiVswhere(env)
  for (const inst of installs) {
    const redistRoot = path.join(inst, 'VC', 'Redist', 'MSVC')
    ungVien.push(...timUngVienCrt(redistRoot, `vswhere (${inst})`))
  }

  const defaults = defaultRoots ?? gocMacDinhWindows(env)
  for (const root of defaults) {
    ungVien.push(...timUngVienCrt(root, `mặc định (${root})`))
  }

  if (!ungVien.length) {
    return {
      loi:
        'Không tìm thấy thư mục redist VC++ chính thức chứa đủ 4 DLL retail x64 ' +
        `(${DLL.join(', ')}). Cài thành phần C++ Redistributable trong Visual Studio / Build Tools ` +
        'hoặc đặt biến môi trường VCToolsRedistDir.',
    }
  }

  ungVien.sort((a, b) => soSanhPhienBan(b.phienBanMsvc, a.phienBanMsvc) || b.crtSo - a.crtSo)
  return { chon: ungVien[0] }
}

/**
 * Chép đúng 4 DLL vào thư mục đích, dọn các file cũ không thuộc danh sách để không
 * lọt DLL lạ hoặc bản debug vào bộ cài NSIS.
 */
export function danDung(chon, dich = DICH_MAC_DINH) {
  fs.mkdirSync(dich, { recursive: true })

  // Dọn mọi file lạ còn sót trong thư mục đích (ví dụ *d.dll hoặc DLL thừa từ lần thử trước).
  const tapHopLe = new Set(DLL)
  for (const e of docThuMucAnToan(dich)) {
    if (!tapHopLe.has(e.name.toLowerCase())) {
      fs.rmSync(path.join(dich, e.name), { recursive: true, force: true })
    }
  }

  const daChep = []
  let tongBytes = 0
  for (const ten of DLL) {
    const tu = chon.files[ten]
    const den = path.join(dich, ten)
    const st = fs.statSync(tu)
    fs.copyFileSync(tu, den)
    tongBytes += st.size
    daChep.push({ ten, tu, den, bytes: st.size })
  }
  return { dich, daChep, tongBytes }
}

/** Kiểm tra thư mục đích đã có đủ đúng 4 DLL retail (size > 0) và không lẫn bản debug. */
export function kiemTraDaDanDung(dich = DICH_MAC_DINH) {
  const loi = []
  if (!fs.existsSync(dich)) {
    return { hopLe: false, loi: [`thư mục chưa tồn tại: ${dich}`] }
  }
  const entries = docThuMucAnToan(dich)
  const tenThuc = new Map()
  for (const e of entries) {
    if (!e.isFile()) continue
    const lower = e.name.toLowerCase()
    if (/d\.dll$/i.test(lower)) {
      loi.push(`phát hiện DLL debug không được phép phân phối: ${e.name}`)
    }
    tenThuc.set(lower, path.join(dich, e.name))
  }
  for (const ten of DLL) {
    const p = tenThuc.get(ten)
    if (!p) {
      loi.push(`thiếu ${ten}`)
    } else if (fs.statSync(p).size <= 0) {
      loi.push(`file rỗng: ${ten}`)
    }
  }
  return { hopLe: loi.length === 0, loi }
}

export function donDep(dich = DICH_MAC_DINH) {
  fs.rmSync(dich, { recursive: true, force: true })
}

function main(argv) {
  if (argv.includes('--clean')) {
    donDep(DICH_MAC_DINH)
    console.log(`stage-vc-runtime: đã xoá ${path.relative(ROOT, DICH_MAC_DINH)}`)
    return 0
  }

  if (argv.includes('--verify-staged')) {
    const kq = kiemTraDaDanDung(DICH_MAC_DINH)
    if (!kq.hopLe) {
      console.error(`stage-vc-runtime: kiểm tra thư mục đã dàn dựng thất bại:\n  - ${kq.loi.join('\n  - ')}`)
      return 1
    }
    console.log(`stage-vc-runtime: đã có đủ ${DLL.length} DLL retail trong ${path.relative(ROOT, DICH_MAC_DINH)}`)
    return 0
  }

  const tim = timThuMucRedist()
  if (tim.loi) {
    console.error(`stage-vc-runtime: ${tim.loi}`)
    return 1
  }

  const { chon } = tim
  if (argv.includes('--check')) {
    console.log(
      `stage-vc-runtime: đủ ${DLL.length} DLL retail tại ${chon.duongDan} ` +
        `(MSVC ${chon.phienBanMsvc}, nguồn: ${chon.nguon})`,
    )
    return 0
  }

  const kq = danDung(chon, DICH_MAC_DINH)
  for (const f of kq.daChep) {
    console.log(`  ${f.ten.padEnd(20)} ${(f.bytes / 1024).toFixed(1).padStart(7)} KB`)
  }
  console.log(
    `stage-vc-runtime: ${kq.daChep.length} DLL → ${path.relative(ROOT, kq.dich)} ` +
      `(${(kq.tongBytes / 1024).toFixed(1)} KB, MSVC ${chon.phienBanMsvc}, nguồn: ${chon.duongDan})`,
  )
  return 0
}

const chayTrucTiep =
  process.argv[1] && path.resolve(process.argv[1]) === path.resolve(import.meta.filename)

if (chayTrucTiep) {
  process.exit(main(process.argv.slice(2)))
}
