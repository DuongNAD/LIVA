#!/usr/bin/env node
// MCP server stdio GIẢ đóng vai Sirius VÀ Vega — bia thử cho `e2e-proactive.mjs`.
//
// TOÀN BỘ nội dung trả về là BỊA, dựng tay theo khuôn mà các hàm `parse_*` trong
// `liva-native-core/src/learning_hub.rs` chấp nhận (xem fixture
// `liva-native-core/tests/fixtures/learning_hub/`). Không phải dữ liệu học thật
// của ai. Script không đọc file nào: chỉ đọc stdin, ghi stdout/stderr.
//
// Ba tool chỉ đọc (`READ_ONLY_TOOLS`): sirius_deadlines, sirius_today, vega_due.
// Sirius có đúng MỘT việc P0 quá hạn → `refresh` ghi một báo cáo `urgent`.
//
// Chạy tay:
//   echo {"jsonrpc":"2.0","id":"1","method":"tools/list"} | node scripts/e2e-sirius-mock.mjs

import { createInterface } from 'node:readline'

// stderr: vòng thử lại khi EAGAIN (macOS đặt O_NONBLOCK cho pipe) — xem
// e2e-mcp-server.mjs. Log ngắn nên dùng ghi đồng bộ có thử lại là đủ.
import { writeSync } from 'node:fs'
const ghiLog = (msg) => {
  const buf = Buffer.from(`[sirius-mock] ${msg}\n`)
  let da = 0
  for (let thu = 0; da < buf.length && thu < 1000; thu += 1) {
    try {
      da += writeSync(2, buf, da)
    } catch (e) {
      if (e.code !== 'EAGAIN') return
    }
  }
}

const gui = (obj) => process.stdout.write(`${JSON.stringify(obj)}\n`)
const ketQua = (id, result) => gui({ jsonrpc: '2.0', id, result })
const loi = (id, code, message) => gui({ jsonrpc: '2.0', id, error: { code, message } })
const text = (t) => ({ content: [{ type: 'text', text: t }], isError: false })

// Một việc P0 quá hạn, không có mục "khẩn cấp dưới 24 giờ" → pressing() = 1.
const DEADLINES = `# Kiểm tra hạn chót (2026-01-01 09:00, Thứ Năm)

## Quá hạn: 1 mục (cảnh báo trước mọi việc khác)
- Mẫu/TASKS.md: 1

- [P0] Việc giả để thử vòng lặp chủ động (Mau/TASKS.md:1), quá hạn 2 ngày, id t_mock

## Khẩn cấp, dưới 24 giờ: 0 mục

## Dưới 48 giờ: 0 mục
`

const TODAY = `# Hôm nay (2026-01-01, Thứ năm)

## Lịch theo tuần mẫu (Giai đoạn 1, Thứ năm)
- Chính: Việc giả, 30 phút (mẫu: "Giả")
- Phụ: Nghỉ (mẫu: "Nghỉ")

## Hôm nay đã học
- Tổng: 0 phút học, 0 phút meta (0 phiên).
- Mức tối thiểu hằng ngày: 60 phút (còn 60 phút)
`

// Hàng đợi rỗng: không sinh báo cáo thẻ, nên chỉ có đúng một nguồn urgent.
const VEGA = `Vega Due Queue for 2026-01-01:
- Total in queue: 0 (0 overdue, 0 due today, 0 new)
- 7-day forecast: 0, 0, 0, 0, 0, 0, 0

Queue items (0):
`

const TOOLS = [
  { name: 'sirius_deadlines', description: 'Giả: hạn chót', inputSchema: { type: 'object' } },
  { name: 'sirius_today', description: 'Giả: hôm nay', inputSchema: { type: 'object' } },
  { name: 'vega_due', description: 'Giả: thẻ đến hạn', inputSchema: { type: 'object' } },
]
const NOI_DUNG = { sirius_deadlines: DEADLINES, sirius_today: TODAY, vega_due: VEGA }

const xuLy = (msg) => {
  const { id, method, params } = msg
  switch (method) {
    case 'initialize':
      ketQua(id, {
        protocolVersion: params?.protocolVersion ?? '2024-11-05',
        capabilities: { tools: {} },
        serverInfo: { name: 'liva-sirius-mock', version: '0.1.0' },
      })
      return
    case 'notifications/initialized':
      return
    case 'tools/list':
      ketQua(id, { tools: TOOLS })
      return
    case 'tools/call': {
      const t = NOI_DUNG[params?.name]
      if (t === undefined) loi(id, -32602, `khong co tool '${params?.name}'`)
      else ketQua(id, text(t))
      return
    }
    default:
      // Notification lạ (không có id) thì bỏ qua; request lạ thì báo lỗi.
      if (id !== undefined) loi(id, -32601, `khong ho tro method '${method}'`)
  }
}

ghiLog(`san sang (stdio), vai=${process.argv[2] ?? 'chung'}`)

createInterface({ input: process.stdin }).on('line', (line) => {
  const t = line.trim()
  if (!t) return
  let msg
  try {
    msg = JSON.parse(t)
  } catch {
    return
  }
  try {
    xuLy(msg)
  } catch (e) {
    ghiLog(`loi: ${e.message}`)
    if (msg && msg.id !== undefined) loi(msg.id, -32603, `mock loi noi bo: ${e.message}`)
  }
})
