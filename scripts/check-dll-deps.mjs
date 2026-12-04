// R6-1: liệt kê DLL mà binary Windows cần (bảng import của PE) và so với danh sách cho phép.
//
// Đọc thẳng định dạng PE bằng Node, không gọi `dumpbin`, nên chạy được trên mọi hệ
// và trong test. Chỉ thấy phụ thuộc load-time (import + delay-import); DLL nạp bằng
// `LoadLibrary` lúc chạy thì không thấy.
//
// Dùng:
//   node scripts/check-dll-deps.mjs <file.exe|file.dll> [--allowlist <file.json>]
// Thoát 0 nếu mọi DLL nằm trong danh sách; 1 nếu có DLL lạ; 2 nếu đọc file lỗi.
// DLL nằm cạnh binary được đọc đệ quy (phụ thuộc của nó cũng được kiểm).

import fs from 'node:fs'
import path from 'node:path'

const DANH_SACH_MAC_DINH = path.join(import.meta.dirname, 'dll-allowlist.json')
// QD-C36: các DLL driver GPU không đi kèm Windows hay bộ cài. Nếu xuất hiện
// trong bảng Import tĩnh (load-time), binary sẽ chết câm 0xC0000135 trước main()
// trên máy không có driver NVIDIA; chúng BẮT BUỘC chỉ được nằm ở Delay Import.
const CHI_CHO_DELAY_LOAD = new Set(['nvcuda.dll'])

/** Đổi RVA sang offset trong file theo bảng section. */
function rvaSangOffset(rva, sections) {
  for (const s of sections) {
    const kichThuoc = s.virtualSize || s.rawSize
    // Chỉ nhận RVA có dữ liệu thật trong file (nằm trong rawSize), tránh đọc sang section khác.
    if (rva >= s.va && rva < s.va + kichThuoc && rva - s.va < s.rawSize) return rva - s.va + s.rawPtr
  }
  return -1
}

function docChuoi(buf, off) {
  if (off < 0 || off >= buf.length) throw new Error('offset tên DLL nằm ngoài file')
  let end = off
  while (end < buf.length && buf[end] !== 0) end++
  return buf.toString('latin1', off, end)
}

/**
 * Trả về chi tiết `{ regular, delay }` các tên DLL trong bảng import thường và
 * bảng delay-import của một buffer PE. Ném Error nếu không phải PE hợp lệ.
 */
export function docImportPEChiTiet(buf) {
  if (buf.length < 0x40 || buf.readUInt16LE(0) !== 0x5a4d) throw new Error('không phải PE: thiếu chữ ký MZ')
  const peOff = buf.readUInt32LE(0x3c)
  if (peOff + 24 > buf.length || buf.readUInt32LE(peOff) !== 0x00004550) {
    throw new Error('không phải PE: thiếu chữ ký PE\\0\\0')
  }
  const soSection = buf.readUInt16LE(peOff + 6)
  const kichThuocOpt = buf.readUInt16LE(peOff + 20)
  const opt = peOff + 24
  const magic = buf.readUInt16LE(opt)
  let dirOff
  if (magic === 0x10b) dirOff = opt + 96
  else if (magic === 0x20b) dirOff = opt + 112
  else throw new Error(`magic optional header lạ: 0x${magic.toString(16)}`)
  const soDir = buf.readUInt32LE(dirOff - 4)

  const sections = []
  const secOff = opt + kichThuocOpt
  for (let i = 0; i < soSection; i++) {
    const o = secOff + i * 40
    if (o + 40 > buf.length) throw new Error('bảng section bị cắt cụt')
    sections.push({
      virtualSize: buf.readUInt32LE(o + 8),
      va: buf.readUInt32LE(o + 12),
      rawSize: buf.readUInt32LE(o + 16),
      rawPtr: buf.readUInt32LE(o + 20),
    })
  }

  const regular = []
  const delay = []
  const dir = (i) => (i < soDir ? { rva: buf.readUInt32LE(dirOff + i * 8), size: buf.readUInt32LE(dirOff + i * 8 + 4) } : { rva: 0, size: 0 })

  // Import thường: mỗi descriptor 20 byte, Name ở +12, kết thúc bằng descriptor toàn 0.
  const imp = dir(1)
  if (imp.rva) {
    let o = rvaSangOffset(imp.rva, sections)
    if (o < 0) throw new Error('RVA bảng import nằm ngoài mọi section')
    for (; o + 20 <= buf.length; o += 20) {
      const nameRva = buf.readUInt32LE(o + 12)
      if (nameRva === 0 && buf.readUInt32LE(o) === 0 && buf.readUInt32LE(o + 16) === 0) break
      regular.push(docChuoi(buf, rvaSangOffset(nameRva, sections)))
    }
  }

  // Delay import: descriptor 32 byte, DllNameRVA ở +4 (Attributes bit 0 = dùng RVA).
  const del = dir(13)
  if (del.rva) {
    let o = rvaSangOffset(del.rva, sections)
    if (o < 0) throw new Error('RVA bảng delay-import nằm ngoài mọi section')
    for (; o + 32 <= buf.length; o += 32) {
      const attr = buf.readUInt32LE(o)
      const nameRva = buf.readUInt32LE(o + 4)
      if (attr === 0 && nameRva === 0) break
      if ((attr & 1) === 0) throw new Error('delay-import kiểu cũ (địa chỉ VA, không phải RVA) không được hỗ trợ')
      delay.push(docChuoi(buf, rvaSangOffset(nameRva, sections)))
    }
  }
  return { regular, delay }
}

/**
 * Trả về mảng tên DLL trong bảng import (và delay-import) của một buffer PE.
 * Ném Error nếu không phải PE hợp lệ.
 */
export function docImportPE(buf) {
  const { regular, delay } = docImportPEChiTiet(buf)
  return [...regular, ...delay]
}

export function napDanhSach(file = DANH_SACH_MAC_DINH) {
  const j = JSON.parse(fs.readFileSync(file, 'utf8'))
  const ten = new Set()
  for (const n of j.nhom ?? []) for (const d of n.dll) ten.add(d.toLowerCase())
  const tienTo = (j.tienTo ?? []).map((t) => t.tienTo.toLowerCase())
  return { ten, tienTo }
}

export function duocPhep(dll, ds) {
  const d = dll.toLowerCase()
  return ds.ten.has(d) || ds.tienTo.some((t) => d.startsWith(t))
}

function timCanh(thuMuc, dll) {
  const d = dll.toLowerCase()
  let ds
  try { ds = fs.readdirSync(thuMuc) } catch { return null }
  const khop = ds.find((f) => f.toLowerCase() === d)
  return khop ? path.join(thuMuc, khop) : null
}

/**
 * Duyệt phụ thuộc của `file`, đệ quy với DLL nằm cạnh binary.
 * Trả về { dll: Map<tênThường, {ten, canh, tu:[], regular:bool, delay:bool}>, la: [tên], chiDelayViPham: [tên] }.
 */
export function quetPhuThuoc(file, ds) {
  const thuMuc = path.dirname(path.resolve(file))
  const dll = new Map()
  const daDoc = new Set()
  const hangDoi = [path.resolve(file)]
  while (hangDoi.length) {
    const cur = hangDoi.shift()
    if (daDoc.has(cur.toLowerCase())) continue
    daDoc.add(cur.toLowerCase())
    const { regular, delay } = docImportPEChiTiet(fs.readFileSync(cur))
    const ghi = (danhSach, laDelay) => {
      for (const t of danhSach) {
        const k = t.toLowerCase()
        const canh = timCanh(thuMuc, t)
        if (!dll.has(k)) dll.set(k, { ten: t, canh: Boolean(canh), tu: [], regular: false, delay: false })
        const muc = dll.get(k)
        muc.tu.push(path.basename(cur))
        if (laDelay) muc.delay = true
        else muc.regular = true
        if (canh) hangDoi.push(canh)
      }
    }
    ghi(regular, false)
    ghi(delay, true)
  }
  const la = [...dll.values()].filter((d) => !duocPhep(d.ten, ds)).map((d) => d.ten)
  const chiDelayViPham = [...dll.values()]
    .filter((d) => d.regular && CHI_CHO_DELAY_LOAD.has(d.ten.toLowerCase()))
    .map((d) => d.ten)
  return { dll, la, chiDelayViPham }
}

function main(argv) {
  let file = null
  let allow = DANH_SACH_MAC_DINH
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--allowlist') allow = argv[++i]
    else file = argv[i]
  }
  if (!file) {
    process.stderr.write('Dùng: node scripts/check-dll-deps.mjs <file.exe|file.dll> [--allowlist <file.json>]\n')
    return 2
  }
  let kq
  try {
    kq = quetPhuThuoc(file, napDanhSach(allow))
  } catch (e) {
    process.stderr.write(`check-dll-deps: không đọc được ${file}: ${e.message}\n`)
    return 2
  }
  process.stdout.write(`check-dll-deps: ${file} cần ${kq.dll.size} DLL:\n`)
  for (const d of kq.dll.values()) {
    const la = kq.la.includes(d.ten)
    const viPhamDelay = kq.chiDelayViPham.includes(d.ten)
    const nhan = la ? 'LẠ' : viPhamDelay ? 'PHẢI DELAY-LOAD' : d.delay && !d.regular ? 'ok, delay-load' : 'ok'
    process.stdout.write(`  [${nhan}] ${d.ten}${d.canh ? ' (cạnh binary)' : ''} <- ${[...new Set(d.tu)].join(', ')}\n`)
  }
  if (kq.la.length) {
    process.stderr.write(`check-dll-deps: DLL ngoài danh sách cho phép: ${kq.la.join(', ')}\n`)
    return 1
  }
  if (kq.chiDelayViPham.length) {
    process.stderr.write(
      `check-dll-deps: DLL bắt buộc phải delay-load (/DELAYLOAD) nhưng đang nằm ở bảng Import tĩnh: ${kq.chiDelayViPham.join(', ')}\n`,
    )
    return 1
  }
  return 0
}

if (process.argv[1] && path.resolve(process.argv[1]) === import.meta.filename) {
  process.exitCode = main(process.argv.slice(2))
}
