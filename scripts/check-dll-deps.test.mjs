// Test cho check-dll-deps: dựng file PE tối thiểu có bảng import rồi kiểm script đọc đúng.
//
// Chạy: node --test scripts/check-dll-deps.test.mjs

import { test } from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { docImportPE, docImportPEChiTiet, napDanhSach, quetPhuThuoc } from './check-dll-deps.mjs'

const SCRIPT = path.join(import.meta.dirname, 'check-dll-deps.mjs')

/**
 * Dựng PE tối thiểu: DOS header, PE header, optional header (PE32 hoặc PE32+),
 * một section `.idata` chứa bảng import cho các DLL `ten`.
 */
function dungPE(ten, { pe32plus = true, delay = [] } = {}) {
  const peOff = 0x80
  const optSize = pe32plus ? 240 : 224
  const secOff = peOff + 24 + optSize
  const rawPtr = 0x200
  const va = 0x1000
  const bangSize = (ten.length + 1) * 20
  let nameOff = bangSize
  const tenOff = ten.map((t) => { const o = nameOff; nameOff += t.length + 1; return o })
  // Bảng delay-import (descriptor 32 byte, kết thúc bằng descriptor 0) và tên của nó nằm sau tên import.
  const delayOff = nameOff
  nameOff += (delay.length + 1) * 32
  const delayTenOff = delay.map((t) => { const o = nameOff; nameOff += t.length + 1; return o })
  const rawSize = Math.ceil(nameOff / 0x200) * 0x200
  const buf = Buffer.alloc(rawPtr + rawSize)
  buf.writeUInt16LE(0x5a4d, 0)
  buf.writeUInt32LE(peOff, 0x3c)
  buf.writeUInt32LE(0x00004550, peOff)
  buf.writeUInt16LE(pe32plus ? 0x8664 : 0x14c, peOff + 4)
  buf.writeUInt16LE(1, peOff + 6)
  buf.writeUInt16LE(optSize, peOff + 20)
  const opt = peOff + 24
  buf.writeUInt16LE(pe32plus ? 0x20b : 0x10b, opt)
  const dirOff = opt + (pe32plus ? 112 : 96)
  buf.writeUInt32LE(16, dirOff - 4)
  buf.writeUInt32LE(va, dirOff + 8) // data directory 1 = import
  buf.writeUInt32LE(bangSize, dirOff + 12)
  buf.write('.idata', secOff, 'latin1')
  buf.writeUInt32LE(rawSize, secOff + 8)
  buf.writeUInt32LE(va, secOff + 12)
  buf.writeUInt32LE(rawSize, secOff + 16)
  buf.writeUInt32LE(rawPtr, secOff + 20)
  if (delay.length) {
    buf.writeUInt32LE(va + delayOff, dirOff + 13 * 8) // data directory 13 = delay import
    buf.writeUInt32LE((delay.length + 1) * 32, dirOff + 13 * 8 + 4)
    delay.forEach((t, i) => {
      buf.writeUInt32LE(1, rawPtr + delayOff + i * 32) // Attributes bit 0: dùng RVA
      buf.writeUInt32LE(va + delayTenOff[i], rawPtr + delayOff + i * 32 + 4)
      buf.write(t + '\0', rawPtr + delayTenOff[i], 'latin1')
    })
  }
  ten.forEach((t, i) => {
    buf.writeUInt32LE(va + tenOff[i], rawPtr + i * 20 + 12)
    buf.writeUInt32LE(va + 0x800, rawPtr + i * 20) // OriginalFirstThunk khác 0
    buf.write(t + '\0', rawPtr + tenOff[i], 'latin1')
  })
  return buf
}

function thuMucTam() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'liva-dll-test-'))
}

function chay(file, ...them) {
  return spawnSync(process.execPath, [SCRIPT, file, ...them], { encoding: 'utf8' })
}

test('đọc đúng 2 DLL từ PE32+ và PE32', () => {
  for (const pe32plus of [true, false]) {
    assert.deepEqual(docImportPE(dungPE(['KERNEL32.dll', 'foo.dll'], { pe32plus })), ['KERNEL32.dll', 'foo.dll'])
  }
})

test('không phải PE thì ném lỗi', () => {
  assert.throws(() => docImportPE(Buffer.from('hello world, not a pe file at all............................')))
})

test('không có chữ ký MZ (đủ dài) thì ném lỗi', () => {
  assert.throws(() => docImportPE(Buffer.alloc(0x200)), /MZ/)
})

test('đọc cả DLL trong bảng delay-import', () => {
  assert.deepEqual(docImportPE(dungPE(['kernel32.dll'], { delay: ['late.dll'] })), ['kernel32.dll', 'late.dll'])
  assert.deepEqual(docImportPEChiTiet(dungPE(['kernel32.dll'], { delay: ['late.dll'] })), {
    regular: ['kernel32.dll'],
    delay: ['late.dll'],
  })
})

test('QD-C36: nvcuda.dll import tĩnh → FAIL (mã 1); delay-load → PASS (mã 0)', () => {
  const d = thuMucTam()
  const staticExe = path.join(d, 'cuda-static.exe')
  fs.writeFileSync(staticExe, dungPE(['KERNEL32.dll', 'nvcuda.dll']))
  const kqStatic = quetPhuThuoc(staticExe, napDanhSach())
  assert.deepEqual(kqStatic.la, [])
  assert.deepEqual(kqStatic.chiDelayViPham, ['nvcuda.dll'])
  const rStatic = chay(staticExe)
  assert.equal(rStatic.status, 1)
  assert.match(rStatic.stderr, /nvcuda\.dll/i)
  assert.match(rStatic.stderr, /delay-load/i)

  const delayExe = path.join(d, 'cuda-delay.exe')
  fs.writeFileSync(delayExe, dungPE(['KERNEL32.dll'], { delay: ['nvcuda.dll'] }))
  const kqDelay = quetPhuThuoc(delayExe, napDanhSach())
  assert.deepEqual(kqDelay.la, [])
  assert.deepEqual(kqDelay.chiDelayViPham, [])
  const rDelay = chay(delayExe)
  assert.equal(rDelay.status, 0, rDelay.stderr)
  assert.match(rDelay.stdout, /\[ok, delay-load\] nvcuda\.dll/)
})

test('webview2loader.dll không nằm trong danh sách cho phép', () => {
  const d = thuMucTam()
  const f = path.join(d, 'a.exe')
  fs.writeFileSync(f, dungPE(['kernel32.dll', 'WebView2Loader.dll']))
  const r = chay(f)
  assert.equal(r.status, 1)
  assert.match(r.stderr, /webview2loader\.dll/i)
})

test('DLL trong danh sách (kể cả api-ms-win-) → mã 0', () => {
  const d = thuMucTam()
  const f = path.join(d, 'a.exe')
  fs.writeFileSync(f, dungPE(['kernel32.dll', 'api-ms-win-crt-runtime-l1-1-0.dll']))
  const r = chay(f)
  assert.equal(r.status, 0, r.stderr)
  assert.match(r.stdout, /kernel32\.dll/)
})

test('DLL ngoài danh sách → mã 1 và in tên', () => {
  const d = thuMucTam()
  const f = path.join(d, 'a.exe')
  fs.writeFileSync(f, dungPE(['KERNEL32.dll', 'khong_cho_phep.dll']))
  const r = chay(f)
  assert.equal(r.status, 1)
  assert.match(r.stderr, /khong_cho_phep\.dll/)
})

test('nhóm vc-runtime-dong-kem và directml.dll được cho phép; bản debug (*d.dll) vẫn bị chặn', () => {
  const d = thuMucTam()
  const okExe = path.join(d, 'ok.exe')
  fs.writeFileSync(
    okExe,
    dungPE([
      'KERNEL32.dll',
      'directml.dll',
      'MSVCP140.dll',
      'MSVCP140_1.dll',
      'VCRUNTIME140.dll',
      'VCRUNTIME140_1.dll',
    ]),
  )
  const rOk = chay(okExe)
  assert.equal(rOk.status, 0, rOk.stderr)

  const dbgExe = path.join(d, 'dbg.exe')
  fs.writeFileSync(dbgExe, dungPE(['KERNEL32.dll', 'vcruntime140d.dll', 'msvcp140d.dll']))
  const rDbg = chay(dbgExe)
  assert.equal(rDbg.status, 1)
  assert.match(rDbg.stderr, /vcruntime140d\.dll/i)
})

test('đệ quy vào DLL nằm cạnh binary', () => {
  const d = thuMucTam()
  const f = path.join(d, 'a.exe')
  fs.writeFileSync(f, dungPE(['kernel32.dll', 'cudart64_12.dll']))
  fs.writeFileSync(path.join(d, 'cudart64_12.dll'), dungPE(['kernel32.dll', 'phu_thuoc_la.dll']))
  const kq = quetPhuThuoc(f, napDanhSach())
  assert.deepEqual(kq.la, ['phu_thuoc_la.dll'])
  assert.equal(chay(f).status, 1)
})

test('file không đọc được → mã 2', () => {
  const d = thuMucTam()
  const f = path.join(d, 'x.exe')
  fs.writeFileSync(f, 'khong phai pe')
  assert.equal(chay(f).status, 2)
})
