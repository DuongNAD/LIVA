// Test cho scripts/stage-vc-runtime.mjs: kiểm dò phiên bản redist mới nhất,
// chặn debug_nonredist/onecore, dàn dựng đúng 4 DLL và fail-closed khi thiếu file.
// Chạy được trên mọi hệ điều hành (Windows, macOS, Linux).
//
// Chạy: node --test scripts/stage-vc-runtime.test.mjs

import { test } from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import {
  DLL,
  soSanhPhienBan,
  laDuongDanCam,
  timThuMucRedist,
  danDung,
  kiemTraDaDanDung,
  donDep,
} from './stage-vc-runtime.mjs'

function thuMucTam() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'liva-vcrt-test-'))
}

function taoThuMucCrtGia(baseDir, ver, crtFolder, files = DLL, extra = []) {
  const dir = path.join(baseDir, ver, 'x64', crtFolder)
  fs.mkdirSync(dir, { recursive: true })
  for (const f of [...files, ...extra]) {
    fs.writeFileSync(path.join(dir, f), `mock:${ver}:${crtFolder}:${f}`)
  }
  return dir
}

test('soSanhPhienBan so theo số học, không theo thứ tự chuỗi', () => {
  assert.ok(soSanhPhienBan('14.52.37029', '14.44.35112') > 0)
  assert.ok(soSanhPhienBan('14.10.1', '14.9.99999') > 0)
  assert.equal(soSanhPhienBan('14.44.35112', '14.44.35112.0'), 0)
  assert.ok(soSanhPhienBan('14.40.33807', '14.44.35112') < 0)
})

test('laDuongDanCam chặn debug_nonredist và onecore bất kể hoa thường', () => {
  assert.equal(laDuongDanCam(path.join('C:', 'VS', 'VC', 'Redist', 'MSVC', '14.44', 'debug_nonredist', 'x64', 'Microsoft.VC143.DebugCRT')), true)
  assert.equal(laDuongDanCam(path.join('C:', 'VS', 'VC', 'Redist', 'MSVC', '14.44', 'OneCore', 'x64', 'Microsoft.VC143.CRT')), true)
  assert.equal(laDuongDanCam(path.join('C:', 'VS', 'VC', 'Redist', 'MSVC', '14.44.35112', 'x64', 'Microsoft.VC143.CRT')), false)
})

test('timThuMucRedist chọn phiên bản MSVC mới nhất (hỗ trợ cả VC143 và VC145/VS 2026)', () => {
  const goc = thuMucTam()
  const vs2022 = path.join(goc, 'vs2022')
  const vs2026 = path.join(goc, 'vs2026')
  taoThuMucCrtGia(path.join(vs2022, 'VC', 'Redist', 'MSVC'), '14.44.35112', 'Microsoft.VC143.CRT')
  const expected = taoThuMucCrtGia(
    path.join(vs2026, 'VC', 'Redist', 'MSVC'),
    '14.52.37029',
    'Microsoft.VC145.CRT',
  )
  // Bỏ thêm thư mục debug_nonredist với số phiên bản cao hơn để chắc chắn bị bỏ qua.
  const debugDir = path.join(vs2026, 'VC', 'Redist', 'MSVC', 'debug_nonredist', 'x64', 'Microsoft.VC145.CRT')
  fs.mkdirSync(debugDir, { recursive: true })
  for (const f of DLL) fs.writeFileSync(path.join(debugDir, f), 'debug')

  const kq = timThuMucRedist({
    env: {},
    vswhereInstalls: [vs2022, vs2026],
    defaultRoots: [],
  })
  assert.equal(kq.loi, undefined)
  assert.equal(kq.chon.duongDan, expected)
  assert.equal(kq.chon.phienBanMsvc, '14.52.37029')
  assert.equal(kq.chon.crtSo, 145)
})

test('VCToolsRedistDir trỏ vào debug_nonredist bị từ chối cứng', () => {
  const goc = thuMucTam()
  const debugDir = path.join(goc, 'debug_nonredist', 'x64', 'Microsoft.VC143.CRT')
  fs.mkdirSync(debugDir, { recursive: true })
  for (const f of DLL) fs.writeFileSync(path.join(debugDir, f), 'debug')

  const kq = timThuMucRedist({
    env: { VCToolsRedistDir: debugDir },
    vswhereInstalls: [],
    defaultRoots: [],
  })
  assert.ok(kq.loi && kq.loi.includes('debug_nonredist'), kq.loi)
})

test('thiếu một DLL trong 4 file bắt buộc → báo lỗi, không chọn nguồn khuyết', () => {
  const goc = thuMucTam()
  const redist = path.join(goc, 'VC', 'Redist', 'MSVC')
  taoThuMucCrtGia(redist, '14.44.35112', 'Microsoft.VC143.CRT', DLL.slice(0, 3))

  const kq = timThuMucRedist({
    env: {},
    vswhereInstalls: [],
    defaultRoots: [redist],
  })
  assert.ok(kq.loi && kq.loi.includes('Không tìm thấy'), kq.loi)
})

test('danDung chỉ chép đúng 4 DLL retail, bỏ file thừa/debug và dọn rác cũ ở đích', () => {
  const goc = thuMucTam()
  const redist = path.join(goc, 'MSVC')
  taoThuMucCrtGia(redist, '14.44.35112', 'Microsoft.VC143.CRT', DLL, [
    'concrt140.dll',
    'vccorlib140.dll',
    'msvcp140d.dll',
  ])

  const dich = path.join(goc, 'out', 'vc-runtime')
  fs.mkdirSync(dich, { recursive: true })
  fs.writeFileSync(path.join(dich, 'msvcp140d.dll'), 'stale-debug')
  fs.writeFileSync(path.join(dich, 'extra.txt'), 'stale')

  const tim = timThuMucRedist({
    env: { VCToolsRedistDir: path.join(redist, '14.44.35112') },
    vswhereInstalls: [],
    defaultRoots: [],
  })
  assert.equal(tim.loi, undefined)

  const kq = danDung(tim.chon, dich)
  assert.equal(kq.daChep.length, 4)

  const tenDich = fs.readdirSync(dich).sort()
  assert.deepEqual(tenDich, [...DLL].sort())
  for (const f of DLL) {
    assert.equal(
      fs.readFileSync(path.join(dich, f), 'utf8'),
      `mock:14.44.35112:Microsoft.VC143.CRT:${f}`,
    )
  }

  assert.equal(kiemTraDaDanDung(dich).hopLe, true)

  // Gỡ 1 DLL -> kiemTraDaDanDung phải báo lỗi.
  fs.rmSync(path.join(dich, 'vcruntime140_1.dll'))
  const sauXoa = kiemTraDaDanDung(dich)
  assert.equal(sauXoa.hopLe, false)
  assert.ok(sauXoa.loi.some((x) => x.includes('vcruntime140_1.dll')))

  // Dọn sạch.
  donDep(dich)
  assert.equal(fs.existsSync(dich), false)
})

test('kiemTraDaDanDung bắt được DLL debug (*d.dll) lọt vào thư mục đích', () => {
  const goc = thuMucTam()
  const dich = path.join(goc, 'vc-runtime')
  fs.mkdirSync(dich, { recursive: true })
  for (const f of DLL) fs.writeFileSync(path.join(dich, f), 'ok')
  fs.writeFileSync(path.join(dich, 'vcruntime140d.dll'), 'bad')

  const kq = kiemTraDaDanDung(dich)
  assert.equal(kq.hopLe, false)
  assert.ok(kq.loi.some((x) => x.includes('vcruntime140d.dll')))
})
