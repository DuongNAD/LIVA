#!/usr/bin/env node
// Tách tất định bộ việc `lyra-tasks.json` thành hai phần `dev` / `test` (K103 EVAL-MO-RONG).
//
// Cách tách (phân tầng theo nhóm):
// - Với mỗi nhóm, tính khoá `sha256("<hat_giong>:<id>")` cho từng việc rồi xếp tăng dần theo khoá.
// - `round(so_viec_cua_nhom * ti_le_test)` việc đầu tiên thuộc `test`, phần còn lại thuộc `dev`.
// - Khoá chỉ phụ thuộc hạt giống và id, nên chạy lại luôn ra đúng kết quả cũ (idempotent),
//   không phụ thuộc thứ tự việc trong tệp. Thêm việc mới vào một nhóm có thể làm một việc ở
//   ranh giới của chính nhóm đó đổi phần (vì số việc test được làm tròn lại) — nhóm khác không đổi.
//
// Cách dùng:
//   node scripts/eval/tach-dev-test.mjs           # ghi trường "tach" vào lyra-tasks.json
//   node scripts/eval/tach-dev-test.mjs --check   # chỉ kiểm, thoát 1 nếu tệp lệch kết quả tách

import { createHash } from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

/** Hạt giống mặc định; phải trùng `tach_dev_test.hat_giong` trong `lyra-tasks.json`. */
export const HAT_GIONG_MAC_DINH = 20261212
/** Tỉ lệ việc thuộc `test` trong mỗi nhóm; phải trùng `tach_dev_test.ti_le_test`. */
export const TI_LE_TEST_MAC_DINH = 0.3
export const CACH_TACH =
  'phân tầng theo nhóm: xếp việc trong nhóm theo sha256("<hat_giong>:<id>") tăng dần, round(n × ti_le_test) việc đầu là test, còn lại là dev'

const HERE = path.dirname(fileURLToPath(import.meta.url))
export const DUONG_DAN_BO_VIEC = path.join(HERE, 'lyra-tasks.json')

function khoa(hatGiong, id) {
  return createHash('sha256').update(`${hatGiong}:${id}`).digest('hex')
}

/**
 * Tính phần (`dev` | `test`) cho từng việc, phân tầng theo nhóm.
 * @param {Array<{id: string, nhom: string}>} tasks danh sách việc
 * @param {{hat_giong: number, ti_le_test: number}} cauHinh hạt giống và tỉ lệ test
 * @returns {Map<string, 'dev' | 'test'>} ánh xạ id → phần
 */
export function tinhTach(tasks, cauHinh) {
  const { hat_giong: hatGiong, ti_le_test: tiLe } = cauHinh
  const theoNhom = new Map()
  for (const t of tasks) {
    if (!theoNhom.has(t.nhom)) theoNhom.set(t.nhom, [])
    theoNhom.get(t.nhom).push(t.id)
  }
  const ketQua = new Map()
  for (const ids of theoNhom.values()) {
    const xep = [...ids].sort((a, b) => {
      const ka = khoa(hatGiong, a)
      const kb = khoa(hatGiong, b)
      return ka < kb ? -1 : ka > kb ? 1 : a < b ? -1 : 1
    })
    const soTest = Math.round(xep.length * tiLe)
    xep.forEach((id, i) => ketQua.set(id, i < soTest ? 'test' : 'dev'))
  }
  return ketQua
}

// Ghi JSON theo đúng kiểu trình bày sẵn có của lyra-tasks.json: mỗi phần tử trong
// `messages` / `phep_cham` nằm trên một dòng, mảng chuỗi ngắn viết liền.
function motDong(v) {
  if (Array.isArray(v)) return `[${v.map(motDong).join(', ')}]`
  if (v && typeof v === 'object') {
    const cap = Object.entries(v).map(([k, x]) => `${JSON.stringify(k)}: ${motDong(x)}`)
    return `{ ${cap.join(', ')} }`
  }
  return JSON.stringify(v)
}

const THU_TU_KHOA_VIEC = ['id', 'nhom', 'nguon', 'tach', 'messages', 'phep_cham']

function ghiViec(t) {
  const khoaViec = [
    ...THU_TU_KHOA_VIEC.filter((k) => k in t),
    ...Object.keys(t).filter((k) => !THU_TU_KHOA_VIEC.includes(k)),
  ]
  const dong = khoaViec.map((k) => {
    const v = t[k]
    if (Array.isArray(v) && v.length > 0 && typeof v[0] === 'object') {
      const phanTu = v.map((x) => `        ${motDong(x)}`).join(',\n')
      return `      ${JSON.stringify(k)}: [\n${phanTu}\n      ]`
    }
    return `      ${JSON.stringify(k)}: ${motDong(v)}`
  })
  return `    {\n${dong.join(',\n')}\n    }`
}

/**
 * Chuyển bộ việc thành chuỗi JSON đúng kiểu trình bày của lyra-tasks.json.
 * @param {object} suite nội dung tệp đã parse
 * @returns {string} văn bản JSON (có xuống dòng cuối)
 */
export function vietBoViec(suite) {
  const dong = Object.entries(suite).map(([k, v]) => {
    if (k === 'tasks') return `  "tasks": [\n${v.map(ghiViec).join(',\n')}\n  ]`
    if (k === 'nhom') return `  "nhom": [\n${v.map((x) => `    ${JSON.stringify(x)}`).join(',\n')}\n  ]`
    return `  ${JSON.stringify(k)}: ${motDong(v)}`
  })
  return `{\n${dong.join(',\n')}\n}\n`
}

/**
 * Gắn trường `tach` cho mọi việc theo cấu hình `tach_dev_test` của bộ việc.
 * @param {object} suite nội dung tệp đã parse (không bị sửa)
 * @returns {object} bản sao có `tach` mới
 */
export function ganTach(suite) {
  const cauHinh = suite.tach_dev_test ?? {
    hat_giong: HAT_GIONG_MAC_DINH,
    ti_le_test: TI_LE_TEST_MAC_DINH,
    cach: CACH_TACH,
  }
  const tach = tinhTach(suite.tasks, cauHinh)
  const truoc = {}
  for (const [k, v] of Object.entries(suite)) {
    if (k === 'tasks') continue
    truoc[k] = v
    if (k === 'nhom' && !('tach_dev_test' in suite)) truoc.tach_dev_test = cauHinh
  }
  return { ...truoc, tasks: suite.tasks.map((t) => ({ ...t, tach: tach.get(t.id) })) }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const kiem = process.argv.includes('--check')
  const goc = fs.readFileSync(DUONG_DAN_BO_VIEC, 'utf8')
  const suite = JSON.parse(goc)
  const cauHinh = suite.tach_dev_test
  if (
    !cauHinh ||
    cauHinh.hat_giong !== HAT_GIONG_MAC_DINH ||
    cauHinh.ti_le_test !== TI_LE_TEST_MAC_DINH
  ) {
    console.error(
      `tach_dev_test trong lyra-tasks.json phải có hat_giong=${HAT_GIONG_MAC_DINH}, ti_le_test=${TI_LE_TEST_MAC_DINH}.`,
    )
    if (kiem) process.exit(1)
  }
  const moi = vietBoViec(ganTach(suite))
  const dem = {}
  for (const t of JSON.parse(moi).tasks) {
    dem[t.nhom] ??= { dev: 0, test: 0 }
    dem[t.nhom][t.tach] += 1
  }
  for (const [nhom, d] of Object.entries(dem)) console.log(`${nhom}: dev=${d.dev} test=${d.test}`)
  if (kiem) {
    if (moi !== goc) {
      console.error('LỆCH: lyra-tasks.json khác kết quả tách tất định — chạy lại không có --check để ghi.')
      process.exit(1)
    }
    console.log('KHỚP: lyra-tasks.json trùng từng byte với kết quả tách tất định (idempotent).')
  } else {
    fs.writeFileSync(DUONG_DAN_BO_VIEC, moi)
    console.log(moi === goc ? 'Không đổi gì.' : 'Đã ghi trường "tach" vào lyra-tasks.json.')
  }
}
