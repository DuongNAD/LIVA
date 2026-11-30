// Máy khách IPC stdin/stdout cho binary `liva-native-core` — dùng cho các bộ
// e2e cần chạy lõi THẬT mà không mở cổng mạng nào.
//
// Giao thức (docs/01-kien-truc/04-giao-thuc-ipc-tauri-v2.md mục 6): mỗi dòng
// vào là `{"id","command","payload"}`; mỗi dòng ra là `{"id","status":"ok"|"error",
// "data"?,"error"?}`. Mảnh luồng của `chat:completion` với `stream:true` cũng là
// dòng riêng, cùng `id`, có `data.token` (và không có `data.text`).
//
// Lõi thoát khi stdin gặp EOF, nên stdin phải giữ mở suốt phiên và `dong()` mới
// là chỗ đóng nó.

import { spawn } from 'node:child_process'

/**
 * Spawn lõi và trả về một client.
 *
 * @param {object} o
 * @param {string} o.bin   đường dẫn binary
 * @param {string} [o.cwd] thư mục làm việc (gốc repo, để dò `models/embedding`)
 * @param {Record<string,string>} [o.env] biến môi trường thêm vào
 */
export const khoiDong = ({ bin, cwd, env = {} }) => {
  const core = spawn(bin, [], {
    cwd,
    // stdin PHẢI là pipe và giữ mở: EOF = lõi tắt.
    stdio: ['pipe', 'pipe', 'pipe'],
    env: { ...process.env, ...env },
  })

  let stderr = ''
  core.stderr.on('data', (d) => { stderr += d })

  let daThoat = false
  let maThoat = null
  let dangDong = false
  const choTraLoi = new Map() // id -> { xong, manh }
  const nguoiNgheThoat = []

  const huyTatCa = (ly) => {
    for (const [id, cho] of choTraLoi) cho.xong({ id, status: 'closed', error: ly, manh: cho.manh })
    choTraLoi.clear()
  }

  core.on('error', (e) => {
    daThoat = true
    huyTatCa(`không spawn được lõi: ${e.message}`)
    nguoiNgheThoat.forEach((f) => f())
  })
  core.on('exit', (ma) => {
    daThoat = true
    maThoat = ma
    huyTatCa(`lõi thoát (mã ${ma})`)
    nguoiNgheThoat.forEach((f) => f())
  })
  core.stdin.on('error', () => { /* EPIPE khi lõi đã chết — exit handler lo */ })

  let buf = ''
  core.stdout.on('data', (d) => {
    buf += d
    let i
    while ((i = buf.indexOf('\n')) >= 0) {
      const dong = buf.slice(0, i).trim()
      buf = buf.slice(i + 1)
      if (!dong) continue
      let m
      try { m = JSON.parse(dong) } catch { continue } // log lẫn vào stdout
      const cho = choTraLoi.get(m?.id)
      if (!cho) continue
      const data = m.data
      // Mảnh luồng: có `token` mà không có `text` (phản hồi cuối mới mang `text`).
      if (data && typeof data.token === 'string' && data.text === undefined) {
        if (!data.done) cho.manh.push(data.token)
        continue
      }
      choTraLoi.delete(m.id)
      cho.xong({ ...m, manh: cho.manh })
    }
  })

  let dem = 0
  /**
   * Gửi một lệnh, chờ dòng trả lời cuối có đúng `id`.
   * Trả `{id,status,data?,error?,manh}`; `status` là `'timeout'` khi quá hạn và
   * `'closed'` khi lõi chết giữa chừng. Không bao giờ reject.
   */
  const goi = (command, payload = {}, hanGio = 30000) =>
    new Promise((resolve) => {
      const id = `e2e-${++dem}`
      if (daThoat) return resolve({ id, status: 'closed', error: `lõi đã thoát (mã ${maThoat})`, manh: [] })
      const hen = setTimeout(() => {
        const cho = choTraLoi.get(id)
        choTraLoi.delete(id)
        resolve({ id, status: 'timeout', error: `không hồi âm trong ${hanGio}ms`, manh: cho?.manh ?? [] })
      }, hanGio)
      choTraLoi.set(id, {
        manh: [],
        xong: (m) => { clearTimeout(hen); resolve(m) },
      })
      core.stdin.write(JSON.stringify({ id, command, payload }) + '\n')
    })

  /** Chờ tới khi stderr khớp `mau`, lõi thoát, hoặc quá hạn. Trả true nếu khớp. */
  const doiStderr = (mau, hanGio) =>
    new Promise((resolve) => {
      if (mau.test(stderr)) return resolve(true)
      const t0 = Date.now()
      const vong = setInterval(() => {
        if (mau.test(stderr)) { clearInterval(vong); resolve(true) }
        else if (daThoat || Date.now() - t0 >= hanGio) { clearInterval(vong); resolve(false) }
      }, 250)
    })

  /** Đóng sạch: EOF trên stdin, đợi lõi tự thoát, quá hạn thì SIGKILL. */
  const dong = async (hanGio = 10000) => {
    if (dangDong) return
    dangDong = true
    if (daThoat) return
    const thoat = new Promise((r) => nguoiNgheThoat.push(r))
    try { core.stdin.end() } catch { /* đã đóng */ }
    const het = await Promise.race([thoat.then(() => true), new Promise((r) => setTimeout(() => r(false), hanGio))])
    if (!het) {
      try { core.kill('SIGKILL') } catch { /* đã chết */ }
      await Promise.race([thoat, new Promise((r) => setTimeout(r, 2000))])
    }
  }

  // Thoát đột ngột (Ctrl-C, process.exit) vẫn không để lõi mồ côi.
  process.on('exit', () => {
    if (!daThoat) { try { core.kill('SIGKILL') } catch { /* đã chết */ } }
  })

  return {
    goi,
    doiStderr,
    dong,
    stderr: () => stderr,
    daThoat: () => daThoat,
    maThoat: () => maThoat,
  }
}
