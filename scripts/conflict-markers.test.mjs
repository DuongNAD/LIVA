// Test cho cổng chặn dấu xung đột git (D38: scripts/lib/conflict-markers.mjs + docs-check.mjs).
//
// Lưu ý: mọi chuỗi dấu xung đột trong file test này được ghép động bằng `.repeat(7)`
// để chính file test không chứa dòng marker trần ở cột 0.

import { test } from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { execFileSync } from 'node:child_process'
import {
  findConflictMarkersInText,
  hasBinaryExtension,
  isBinaryBuffer,
  scanTrackedFilesForConflictMarkers,
} from './lib/conflict-markers.mjs'

const OPEN = '<'.repeat(7)
const MID = '='.repeat(7)
const CLOSE = '>'.repeat(7)
const REPO = path.resolve(import.meta.dirname, '..')

test('văn bản sạch và các mẫu không phải dấu xung đột không bị báo nhầm', () => {
  const sample = [
    '# Tiêu đề bình thường',
    '  ' + OPEN + ' thụt đầu dòng không phải marker ở cột 0',
    '  ' + MID,
    '='.repeat(8), // 8 dấu '=' (đường kẻ dài hơn 7)
    MID + 'text', // dính chữ ngay sau 7 dấu '='
    '<'.repeat(6) + ' thiếu 1 ký tự',
    '>'.repeat(8) + ' thừa 1 ký tự',
    'const x = a === b;',
  ].join('\n')

  assert.deepEqual(findConflictMarkersInText(sample), [])
})

test('tiêu đề Markdown setext H1 7 dấu = đứng độc lập không bị báo nhầm', () => {
  assert.deepEqual(findConflictMarkersInText(`Heading\n${MID}\nBody\n`), [])
  assert.deepEqual(findConflictMarkersInText(`Heading\r\n${MID}\r\nBody\r\n`), [])
  assert.deepEqual(findConflictMarkersInText(`a\n${MID}`), [])
})

test('bắt đủ 3 loại dấu xung đột trên cả LF, CRLF (Windows), cuối file không newline và xung đột lồng nhau', () => {
  const crlfSample = [
    'dòng thường',
    `${OPEN} HEAD`,
    'nhánh A',
    MID,
    'nhánh B',
    `${CLOSE} origin/main`,
  ].join('\r\n')

  const hits = findConflictMarkersInText(crlfSample)
  assert.equal(hits.length, 3)
  assert.deepEqual(
    hits.map((h) => [h.line, h.marker]),
    [
      [2, OPEN],
      [4, MID],
      [6, CLOSE],
    ],
  )

  // Dòng ngăn cách ở cuối file không có \n bên trong khối xung đột đang mở
  const eofHits = findConflictMarkersInText(`${OPEN} HEAD\na\n${MID}`)
  assert.deepEqual(
    eofHits.map((h) => [h.line, h.marker]),
    [
      [1, OPEN],
      [3, MID],
    ],
  )

  // Xung đột lồng nhau: giữ đủ mọi dấu và chỉ reset sau dấu đóng ngoài cùng
  const nested = [
    `${OPEN} HEAD`,
    'a',
    MID,
    `${OPEN} branch`,
    'b',
    MID,
    'c',
    `${CLOSE} branch`,
    `${CLOSE} origin/main`,
    'Heading sau xung đột',
    MID,
  ].join('\n')
  assert.deepEqual(
    findConflictMarkersInText(nested).map((h) => [h.line, h.marker]),
    [
      [1, OPEN],
      [3, MID],
      [4, OPEN],
      [6, MID],
      [8, CLOSE],
      [9, CLOSE],
    ],
  )
})

test('bỏ qua bộ đệm nhị phân (có byte NUL) và phần mở rộng testdata nhị phân', () => {
  const binWithMarker = Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x00, 0x0a]),
    Buffer.from(`${OPEN} HEAD\n${MID}\n${CLOSE} main\n`, 'utf8'),
  ])
  assert.equal(isBinaryBuffer(binWithMarker), true)
  assert.equal(isBinaryBuffer(Buffer.from('plain utf8 text\n', 'utf8')), false)

  assert.equal(hasBinaryExtension('testdata/clip.vrma'), true)
  assert.equal(hasBinaryExtension('testdata/audio.wav'), true)
  assert.equal(hasBinaryExtension('testdata/sample.bin'), true)
  assert.equal(hasBinaryExtension('docs/README.md'), false)
  assert.equal(hasBinaryExtension('liva-native-core/src/lib.rs'), false)
})

test('quét repo git thật: bỏ qua file nhị phân & untracked, chặn file tracked có marker (NC)', () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'liva-conflict-gate-'))
  try {
    execFileSync('git', ['init', '-q'], { cwd: tmpDir })
    execFileSync('git', ['config', 'user.email', 'test@example.com'], { cwd: tmpDir })
    execFileSync('git', ['config', 'user.name', 'Test'], { cwd: tmpDir })

    // 1. File văn bản sạch (tracked)
    fs.writeFileSync(path.join(tmpDir, 'clean.md'), '# Sạch\nNội dung bình thường.\n', 'utf8')
    // 2. Testdata nhị phân có byte NUL lẫn chuỗi marker (tracked)
    fs.writeFileSync(
      path.join(tmpDir, 'testdata.dat'),
      Buffer.concat([Buffer.from([0x00, 0x01]), Buffer.from(`\n${OPEN} HEAD\n${MID}\n`, 'utf8')]),
    )
    // 3. Testdata có đuôi nhị phân .bin không chứa byte NUL nhưng có chuỗi marker (tracked)
    fs.writeFileSync(path.join(tmpDir, 'raw.bin'), `${OPEN} HEAD\n${MID}\n`, 'utf8')
    // 4. File chưa được git theo dõi có marker (untracked -> bỏ qua)
    fs.writeFileSync(path.join(tmpDir, 'untracked.txt'), `${OPEN} HEAD\n${MID}\n${CLOSE} main\n`, 'utf8')

    execFileSync('git', ['add', 'clean.md', 'testdata.dat', 'raw.bin'], { cwd: tmpDir })

    const passScan = scanTrackedFilesForConflictMarkers(tmpDir)
    assert.equal(passScan.scannedFiles, 1)
    assert.equal(passScan.skippedBinary, 2)
    assert.deepEqual(passScan.findings, [])

    // Negative control: thêm dấu xung đột vào file được git theo dõi -> PHẢI bắt được
    fs.writeFileSync(
      path.join(tmpDir, 'clean.md'),
      `# Có xung đột\r\n${OPEN} HEAD\r\nA\r\n${MID}\r\nB\r\n${CLOSE} origin/main\r\n`,
      'utf8',
    )

    const failScan = scanTrackedFilesForConflictMarkers(tmpDir)
    assert.equal(failScan.findings.length, 3)
    assert.deepEqual(
      failScan.findings.map((f) => [f.file, f.line, f.marker]),
      [
        ['clean.md', 2, OPEN],
        ['clean.md', 4, MID],
        ['clean.md', 6, CLOSE],
      ],
    )
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }
})

test('repo LIVA hiện tại sạch dấu xung đột git', () => {
  const scan = scanTrackedFilesForConflictMarkers(REPO)
  assert.ok(scan.scannedFiles > 100, `phải quét được hàng trăm file văn bản (thực tế: ${scan.scannedFiles})`)
  assert.deepEqual(scan.findings, [])
})
