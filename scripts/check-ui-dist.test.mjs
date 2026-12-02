import { test } from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { kiemTraDist } from './check-ui-dist.mjs'

function taoDistGia(files) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'liva-ui-dist-test-'))
  for (const [rel, content] of Object.entries(files)) {
    const full = path.join(dir, rel)
    fs.mkdirSync(path.dirname(full), { recursive: true })
    fs.writeFileSync(full, content, 'utf8')
  }
  return dir
}

test('đạt khi dist sạch và chỉ có bundle JS đã đóng gói', () => {
  const dir = taoDistGia({
    'widget.html': '<!doctype html><html><body></body></html>',
    'assets/widget-abc123.js': 'import "./vendor-three-xyz.js"; console.log("widget");',
    'assets/vendor-three-xyz.js': 'export class WebGLRenderer {}',
    'assets/avatarWorker-123456.js': 'import { WebGLRenderer } from "./vendor-three-xyz.js"; console.log(WebGLRenderer);',
  })
  try {
    const kq = kiemTraDist(dir)
    assert.deepEqual(kq.loi, [])
    assert.equal(kq.soFile, 4)
    assert.deepEqual(kq.fileCam, [])
    assert.deepEqual(kq.fileBareSpecifier, [])
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('thất bại khi dist còn file .ts (như avatarWorker-*.ts chưa bundle)', () => {
  const dir = taoDistGia({
    'widget.html': '<html></html>',
    'assets/avatarWorker-CNZ0B2uw.ts': 'import * as THREE from "three"; const x: number = 1;',
  })
  try {
    const kq = kiemTraDist(dir)
    assert.equal(kq.loi.length, 1)
    assert.deepEqual(kq.fileCam, ['assets/avatarWorker-CNZ0B2uw.ts'])
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('thất bại khi dist còn file .tsx', () => {
  const dir = taoDistGia({
    'widget.html': '<html></html>',
    'assets/Overlay.tsx': 'export const Overlay = () => <div />;',
  })
  try {
    const kq = kiemTraDist(dir)
    assert.equal(kq.loi.length, 1)
    assert.deepEqual(kq.fileCam, ['assets/Overlay.tsx'])
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('thất bại khi dist còn file .vue', () => {
  const dir = taoDistGia({
    'widget.html': '<html></html>',
    'assets/VRMEngine.vue': '<template><div /></template>',
  })
  try {
    const kq = kiemTraDist(dir)
    assert.equal(kq.loi.length, 1)
    assert.deepEqual(kq.fileCam, ['assets/VRMEngine.vue'])
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('thất bại khi thư mục dist không tồn tại hoặc rỗng', () => {
  const nonExistent = path.join(os.tmpdir(), `liva-missing-dist-${Date.now()}`)
  const kqMissing = kiemTraDist(nonExistent)
  assert.equal(kqMissing.loi.length, 1)

  const emptyDir = taoDistGia({})
  try {
    const kqEmpty = kiemTraDist(emptyDir)
    assert.equal(kqEmpty.loi.length, 1)
    assert.equal(kqEmpty.soFile, 0)
  } finally {
    fs.rmSync(emptyDir, { recursive: true, force: true })
  }
})

test('thất bại khi file .js trong dist còn specifier trần from three hoặc @pixiv/three-vrm', () => {
  const dir = taoDistGia({
    'widget.html': '<html></html>',
    'assets/avatarWorker-raw.js': "import * as THREE from 'three';\nconsole.log(THREE);",
  })
  try {
    const kq = kiemTraDist(dir)
    assert.equal(kq.loi.length, 1)
    assert.deepEqual(kq.fileBareSpecifier, ['assets/avatarWorker-raw.js'])
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})
