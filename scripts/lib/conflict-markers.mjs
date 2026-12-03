// Quét dấu xung đột git còn sót (`<<<<<<<`, `=======`, `>>>>>>>`) trong các file
// văn bản được git theo dõi.
//
// Vì sao không dùng `git grep -E '^(<<<<<<<|=======|>>>>>>>)( |$)'` thẳng:
// trên Windows với `core.autocrlf=true`, dòng `=======\r\n` có `\r` trước `$`
// nên `git grep` bỏ lọt dòng ngăn cách giữa hai nhánh. Chuẩn hoá `\r\n` -> `\n`
// bảo đảm kết quả giống hệt nhau trên Linux CI và máy Windows.

import fs from 'node:fs'
import path from 'node:path'
import { execFileSync } from 'node:child_process'

export const CONFLICT_OPEN_RE = /^<<<<<<<( |$)/
export const CONFLICT_MID_RE = /^=======( |$)/
export const CONFLICT_CLOSE_RE = /^>>>>>>>( |$)/
export const CONFLICT_MARKER_RE = /^(<<<<<<<|=======|>>>>>>>)( |$)/

const BINARY_PROBE_BYTES = 8192
const SINGLE_READ_MAX_BYTES = 4 * 1024 * 1024

const BINARY_EXTENSIONS = new Set([
  '.png', '.jpg', '.jpeg', '.gif', '.webp', '.ico', '.icns', '.bmp',
  '.wav', '.mp3', '.ogg', '.flac', '.pcm', '.mp4', '.webm',
  '.fbx', '.glb', '.vrm', '.vrma', '.onnx', '.bin',
  '.pdf', '.zip', '.gz', '.tar', '.7z',
  '.woff', '.woff2', '.ttf', '.otf',
  '.exe', '.dll', '.so', '.dylib', '.node',
])

/** Heuristic kiểm tra bộ đệm nhị phân giống git (`buffer_is_binary`: có byte NUL). */
export function isBinaryBuffer(buf, length = buf.length) {
  const limit = Math.min(length, buf.length, BINARY_PROBE_BYTES)
  for (let i = 0; i < limit; i++) {
    if (buf[i] === 0) return true
  }
  return false
}

/** Kiểm tra phần mở rộng thuộc nhóm dữ liệu/tài sản nhị phân. */
export function hasBinaryExtension(relPath) {
  const ext = path.extname(relPath).toLowerCase()
  return ext !== '' && BINARY_EXTENSIONS.has(ext)
}

/**
 * Tìm mọi dòng dấu xung đột git trong chuỗi văn bản (đã chuẩn hoá CRLF/CR).
 *
 * - `<<<<<<<` và `>>>>>>>` ở cột 0 luôn bị báo lỗi.
 * - `=======` chỉ bị báo lỗi khi đang nằm trong một khối `<<<<<<<` đang mở,
 *   nhờ vậy tiêu đề setext H1 hợp lệ trong Markdown (`Heading\n=======\n`)
 *   không bị báo nhầm, trong khi khối xung đột thật (kể cả xung đột lồng nhau)
 *   vẫn bị bắt đủ cả 3 dòng.
 *
 * Trả về danh sách `{ line, marker, snippet }` với `line` đánh số từ 1.
 */
export function findConflictMarkersInText(text) {
  const normalized = text.replace(/\r\n/g, '\n')
  const lines = normalized.split('\n')
  const hits = []
  let openDepth = 0
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].endsWith('\r') ? lines[i].slice(0, -1) : lines[i]
    if (CONFLICT_OPEN_RE.test(line)) {
      openDepth++
      hits.push({ line: i + 1, marker: '<<<<<<<', snippet: line.slice(0, 80) })
    } else if (CONFLICT_MID_RE.test(line)) {
      if (openDepth > 0) {
        hits.push({ line: i + 1, marker: '=======', snippet: line.slice(0, 80) })
      }
    } else if (CONFLICT_CLOSE_RE.test(line)) {
      if (openDepth > 0) openDepth--
      hits.push({ line: i + 1, marker: '>>>>>>>', snippet: line.slice(0, 80) })
    }
  }
  return hits
}

/**
 * Quét toàn bộ file được git theo dõi trong `repoDir` (bỏ qua gitlink, thư mục,
 * file đã xoá khỏi cây làm việc và file nhị phân).
 */
export function scanTrackedFilesForConflictMarkers(repoDir, options = {}) {
  const trackedFiles = Array.isArray(options.files)
    ? options.files
    : execFileSync('git', ['ls-files', '-z'], {
        cwd: repoDir,
        maxBuffer: 64 * 1024 * 1024,
      })
        .toString('utf8')
        .split('\0')
        .filter(Boolean)

  const probe = Buffer.allocUnsafe(BINARY_PROBE_BYTES)
  const findings = []
  let scannedFiles = 0
  let skippedBinary = 0

  for (const relPath of trackedFiles) {
    const abs = path.join(repoDir, relPath)
    let stat
    try {
      stat = fs.lstatSync(abs)
    } catch {
      continue
    }
    if (!stat.isFile()) continue

    if (hasBinaryExtension(relPath)) {
      skippedBinary++
      continue
    }

    let text
    if (stat.size <= SINGLE_READ_MAX_BYTES) {
      const buf = fs.readFileSync(abs)
      if (isBinaryBuffer(buf, buf.length)) {
        skippedBinary++
        continue
      }
      text = buf.toString('utf8')
    } else {
      const fd = fs.openSync(abs, 'r')
      let bytesRead = 0
      try {
        bytesRead = fs.readSync(fd, probe, 0, BINARY_PROBE_BYTES, 0)
      } finally {
        fs.closeSync(fd)
      }
      if (isBinaryBuffer(probe, bytesRead)) {
        skippedBinary++
        continue
      }
      text = fs.readFileSync(abs, 'utf8')
    }

    scannedFiles++
    const hits = findConflictMarkersInText(text)
    for (const hit of hits) {
      findings.push({
        file: relPath.split(path.sep).join('/'),
        line: hit.line,
        marker: hit.marker,
        snippet: hit.snippet,
      })
    }
  }

  return { scannedFiles, skippedBinary, findings }
}
