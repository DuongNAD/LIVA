#!/usr/bin/env node
// Kiểm tra thư mục dist của liva-ui sau khi Vite build:
//   1. Không còn file nguồn chưa biên dịch (.ts, .tsx, .mts, .cts, .vue).
//   2. Các bundle .js/.mjs không còn bare specifier `three` hoặc `@pixiv/three-vrm`
//      chưa được Vite/Rollup đóng gói (như lỗi worker chỉ chép file .ts thô).
//
// Dùng:
//   node scripts/check-ui-dist.mjs
//   node scripts/check-ui-dist.mjs --dist liva-ui/dist
//   node scripts/check-ui-dist.mjs --json

import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(import.meta.dirname, '..')
const EXT_CAM = new Set(['.ts', '.tsx', '.mts', '.cts', '.vue'])
const BARE_THREE_RE =
  /(?:^|[;\n}])\s*(?:import|export)\b[^;\n]*\bfrom\s*['"](?:three|@pixiv\/three-vrm)(?:\/[^'"]*)?['"]/

/**
 * Quét đệ quy thư mục dist và kiểm tra file nguồn rò rỉ hoặc specifier trần.
 * @param {string} distDir đường dẫn thư mục dist của UI
 */
export function kiemTraDist(distDir = path.join(ROOT, 'liva-ui', 'dist')) {
  const loi = []
  const fileCam = []
  const fileBareSpecifier = []
  let soFile = 0

  if (!fs.existsSync(distDir)) {
    loi.push(`không thấy thư mục dist: ${distDir}`)
    return { loi, soFile, fileCam, fileBareSpecifier }
  }

  let stat
  try {
    stat = fs.statSync(distDir)
  } catch (e) {
    loi.push(`không đọc được thư mục dist (${distDir}): ${e.message}`)
    return { loi, soFile, fileCam, fileBareSpecifier }
  }
  if (!stat.isDirectory()) {
    loi.push(`đường dẫn dist không phải thư mục: ${distDir}`)
    return { loi, soFile, fileCam, fileBareSpecifier }
  }

  const stack = [distDir]
  while (stack.length > 0) {
    const dir = stack.pop()
    const entries = fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
      a.name.localeCompare(b.name)
    )
    for (const entry of entries) {
      const fullPath = path.join(dir, entry.name)
      if (entry.isDirectory()) {
        stack.push(fullPath)
        continue
      }
      if (!entry.isFile()) continue

      soFile += 1
      const relPosix = path.relative(distDir, fullPath).split(path.sep).join('/')
      const ext = path.extname(entry.name).toLowerCase()

      if (EXT_CAM.has(ext)) {
        fileCam.push(relPosix)
        loi.push(`file nguồn chưa biên dịch trong dist: ${relPosix}`)
        continue
      }

      if (ext === '.js' || ext === '.mjs') {
        const content = fs.readFileSync(fullPath, 'utf8')
        if (BARE_THREE_RE.test(content)) {
          fileBareSpecifier.push(relPosix)
          loi.push(`bundle JS còn specifier trần chưa đóng gói: ${relPosix}`)
        }
      }
    }
  }

  if (soFile === 0) {
    loi.push(`thư mục dist rỗng: ${distDir}`)
  }

  return { loi, soFile, fileCam, fileBareSpecifier }
}

function parseArgs(argv) {
  let distDir = path.join(ROOT, 'liva-ui', 'dist')
  let json = false
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]
    if (arg === '--json') {
      json = true
    } else if (arg === '--dist' && i + 1 < argv.length) {
      distDir = path.resolve(argv[i + 1])
      i += 1
    } else if (arg.startsWith('--dist=')) {
      distDir = path.resolve(arg.slice('--dist='.length))
    }
  }
  return { distDir, json }
}

const isMain =
  Boolean(process.argv[1]) && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)

if (isMain) {
  const { distDir, json } = parseArgs(process.argv.slice(2))
  const kq = kiemTraDist(distDir)
  if (json) {
    console.log(JSON.stringify({ distDir, ...kq }, null, 2))
  } else {
    console.log(
      `check-ui-dist: đã quét ${kq.soFile} file trong ${distDir} (${kq.loi.length} lỗi)`
    )
    for (const msg of kq.loi) {
      console.error(`LỖI: ${msg}`)
    }
  }
  process.exit(kq.loi.length > 0 ? 1 : 0)
}
