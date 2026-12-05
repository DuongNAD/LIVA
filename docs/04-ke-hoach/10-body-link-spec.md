---
title: "Đặc tả giao thức Body Link v1 (Lyra trong cốc — giai đoạn 2)"
updated: 2026-12-05
commit: 497ba586
status: living
covers:
  - liva-native-core/src/webrtc/frame.rs
  - liva-native-core/src/tts/viseme.rs
  - liva-native-core/src/webrtc/voice_coordinator.rs
  - liva-native-core/src/cup/audio.rs
  - liva-native-core/src/cup/server.rs
  - liva-native-core/src/mcp/client.rs
  - liva-native-core/src/mcp/protocol.rs
---

# Đặc tả giao thức Body Link v1 (Lyra trong cốc — giai đoạn 2)

Tài liệu này là bản đặc tả dây dẫn (wire protocol) cho **Body Link v1** — giao thức hai chiều giữa **Cốc phần cứng ("thân thể" của Lyra)** và **LIVA ("bộ não" trên máy Windows)** qua Wi-Fi LAN trong giai đoạn 2 của dự án "Lyra trong cốc" (`QD-CUP-P2`). Đây là đầu ra của bước **B1** (đã chốt toàn bộ các điểm thiết kế Q1–Q8 theo **`QD-BODYLINK`** ngày 01/12/2026 ở [Mục 9](#9-các-quyết-định-đã-chốt-theo-qd-bodylink)); các bước **B2–B5** (crate giao thức, `liva-sim`, CI 3 hệ điều hành, TLS 1.3 và ghép đôi SPAKE2) sẽ hiện thực đúng đặc tả này.

> **Ranh giới thiết kế:** Đặc tả này chỉ mô tả giao thức và các giao diện biên; **không sửa** mã nguồn trong `liva-native-core` ở đợt M15. Các tham chiếu tới mã nguồn LIVA hiện tại dùng để bảo đảm hợp đồng dây dẫn ánh xạ thẳng 1-1 khi nối vào lõi ở thẻ sau.
>
> **Trạng thái B6a & B6b:** B6a (`liva-native-core/src/cup/server.rs`) và định tuyến âm thanh B6b (`liva-native-core/src/cup/audio.rs`) đã được nối vào `liva-native-core`. Trên dây dẫn: `SpeakerOut.chunk_seq` giữ nguyên `seq_id` khung lõi (`N23b`/`N23c`, tách khỏi `Envelope.seq_id`); `MIC_IN` đi qua hàng đợi 64 gói (tràn bỏ gói mới nhất, trả `ERR_BACKPRESSURE` không chí mạng để không nghẽn `PING`/`FLUSH`); `SPEAKER_OUT`/`VISEME` giữ backpressure thật qua `VoiceAsyncMediaSink` và `FLUSH` đi qua `FlushSignal` nguyên tử; `hardware_aec` tắt AEC3 riêng cho phiên Cốc theo `QD-CUP-SPEAKER` (cốc không có `hardware_aec` dùng `SelfEchoCanceller::push_render`, tinh chỉnh trễ lớn ~150 ms là việc nối tiếp).

---

## 1. Bối cảnh, phạm vi & 5 luật bất biến

### 1.1 Kiến trúc vật lý

- **Cốc (Body / Client):** Raspberry Pi 5, màn hình AMOLED hiển thị avatar 3D (giao diện web cục bộ), dãy micro XVF3800, loa, vòng LED, cảm biến/vi điều khiển ESP32.
- **LIVA (Brain / Server):** Ứng dụng LIVA chạy trên máy Windows người dùng (chứa `liva-native-core`, LLM, STT, TTS, bộ nhớ).
- **Kênh liên lạc:** Mạng Wi-Fi LAN nội bộ, chia làm hai luồng logic trên **cùng một kết nối vật lý**:
  1. **Body Link:** âm thanh mic/loa, ngắt lời (`FLUSH`), xác nhận phát (`ACK_PLAYING`), khẩu hình (`VISEME`), trạng thái thoại (`STATE`), hiện diện (`PRESENCE`), heartbeat & lỗi.
  2. **MCP (Model Context Protocol):** lệnh điều khiển phần cứng cốc (LED, màn hình, cử chỉ/độ sáng, cảm biến ESP32) theo JSON-RPC 2.0, lồng trong cùng kết nối TLS.

```mermaid
flowchart LR
  subgraph Cup["Cốc (Raspberry Pi 5 + Linux)"]
    UI["Giao diện web 3D (AMOLED)"]
    Bridge["Tiến trình cầu nối cục bộ (liva-cup-bridge)"]
    HW["XVF3800 Mic 16kHz / Loa / ESP32 MCP Server"]
    UI <-->|"HTTP/WS localhost:9444 (token phiên)"| Bridge
    HW <-->|"Audio I2S/ALSA + Serial/SPI"| Bridge
  end

  subgraph Brain["Máy LIVA (Windows / Mac & Linux cho liva-sim)"]
    Server["LIVA Body Link Server (1 cổng TCP+TLS 1.3)"]
    Core["VoiceCoordinator + MCP Client (hoặc liva-sim)"]
    Server <-->|"Khung đã giải mã"| Core
  end

  Bridge -->|"1 kết nối TCP + TLS 1.3 dài hạn (ghim cert_sha256)"| Server
```

### 1.2 Năm luật bất biến của kế hoạch (`QD-CUP-P2`)

1. **Crate riêng, sạch phụ thuộc OS nặng:** Mã giao thức Body Link nằm trong crate riêng (`crates/liva-body-link`), **không** phụ thuộc `windows-sys`, llama.cpp hay Tauri, **không** dùng `unsafe`. CI chạy trên Windows, macOS và Linux (cùng họ Raspberry Pi OS).
2. **Giả lập dùng chính crate thật:** `liva-sim` (bước B3) build trực tiếp từ chính crate giao thức đó — tuyệt đối không viết lại bộ đóng/mở khung bằng JavaScript hay ngôn ngữ khác cho mục đích test.
3. **Ranh giới hệ điều hành qua trait nhỏ:** Mọi thao tác phụ thuộc OS (cất khoá/chứng chỉ, mở firewall, chống ngủ) đi qua một giao diện trait nhỏ; bản Windows làm thật ở bước tích hợp, bản macOS/Linux trả lỗi `Unsupported` rõ ràng.
4. **Chỉ cốc chủ động nối tới LIVA trên một cổng duy nhất:** Máy LIVA chỉ lắng nghe **1 cổng TCP/TLS**, không chủ động kết nối ra LAN để tìm cốc. Cả âm thanh lẫn lệnh MCP từ LIVA xuống cốc đều đi ngược lại trên chính kết nối TLS mà cốc đã mở.
5. **Phát triển chéo nền tảng:** Máy macOS chạy được ngay client cốc, `liva-sim` và UI 3D; chỉ LIVA lõi đầy đủ với AI nặng mới cần máy Windows.

---

## 2. Tầng vận chuyển (Transport Layer)

| Thuộc tính | Quy định / Giá trị | Trạng thái | Lý do kỹ thuật |
|---|---|---|---|
| **Giao thức nền** | TCP + TLS 1.3 (`rustls`) | Chuẩn v1 | Đảm bảo thứ tự FIFO cho cặp `VISEME` → `SPEAKER_OUT` và `FLUSH`; tránh phụ thuộc OpenSSL trên 3 OS/Pi 5 |
| **ALPN** | `"liva-body-link/1"` | Chuẩn v1 | Từ chối sớm kết nối nhầm giao thức ngay ở bước TLS handshake |
| **Socket flag** | `TCP_NODELAY = true` | Bắt buộc | Tránh thuật toán Nagle giữ gói audio `20 ms` / `FLUSH` thêm tới `40–200 ms` |
| **Cổng mặc định phía LIVA** | **`TCP 9443`** (`LIVA_BODY_LINK_PORT`) | **`[Đề xuất]`** | Không đụng các cổng cũ/hiện có (`8000` `liva_eval`, `8002` WS cũ bỏ ở `f041c08`, `9222` CDP, `5173` Vite, `1420` Tauri) và không cần quyền root/admin trên Linux/macOS |
| **Trạng thái mặc định** | Tắt cho tới khi người dùng bật tính năng Cốc (`QD-BODYLINK` Q8) | Đã chốt v1 | Giữ nguyên bề mặt mạng tối giản mặc định của LIVA; Windows Firewall chỉ mở Private và gỡ khi tắt |
| **Số kết nối hoạt động** | **1 kết nối hoạt động/phiên LIVA** (`QD-BODYLINK` Q2) | Đã chốt v1 | Cùng `device_id` thì kết nối mới thay kết nối cũ (`ERR_SESSION_SUPERSEDED`); thiết bị khác bị từ chối khi đang bận (`ERR_DEVICE_BUSY`) |
| **Chế độ phát triển B3** | TCP thuần **chỉ** `loopback` (`127.0.0.1`/`::1`) sau feature/cờ dev (`QD-BODYLINK` Q5) | Đã chốt B3 | Phải từ chối mọi địa chỉ khác loopback (có test); sản phẩm chính thức & B5 luôn bắt buộc TLS 1.3 + SPAKE2 |

### 2.1 Vì sao dùng khung nhị phân trên TLS thay vì WebSocket hay QUIC

- **Không overhead HTTP Upgrade & masking:** Thiết bị nhúng trên Pi 5 đẩy chunk mic 50 gói/giây không phải xử lý HTTP header hay XOR-mask mỗi payload; tiêu đề cố định 12 byte ít tốn CPU và bộ nhớ hơn hẳn.
- **Đảm bảo thứ tự giữa luồng audio và khẩu hình:** Hiện tại LIVA gửi `OP_VISME` ngay trước `OP_SPEAKER_OUT` trên cùng một kênh FIFO (`liva-native-core/src/webrtc/pipeline.rs#VoiceOutbound::blocking_send_speaker_if_current`). Một luồng TCP/TLS duy nhất giữ nguyên thứ tự tới cốc mà không phải đồng bộ chéo nhiều stream như QUIC.
- **Chặn cạn bộ nhớ ngay từ header:** Đọc đủ 12 byte đầu là biết ngay `payload_len`; khung vượt trần bị ngắt trước khi cấp phát heap.

### 2.2 Hàng đợi ưu tiên gửi (chống Head-of-Line blocking)

Bên gửi (cả LIVA và cốc) phải dùng bộ lập lịch gửi theo **3 mức ưu tiên** trước khi ghi vào stream TLS (tương ứng cách tách `control_tx` và `speaker_tx` trong `liva-native-core/src/webrtc/pipeline.rs#VoiceOutbound::new`):

1. **Mức 1 — Điều khiển khẩn (cao nhất):** `FLUSH`, `PING`, `PONG`, `ERROR`. Không bao giờ bị nghẽn sau hàng đợi PCM hay JSON-RPC lớn.
2. **Mức 2 — Thời gian thực (thoại):** `MIC_IN`, `VISEME`, `SPEAKER_OUT`, `ACK_PLAYING`. Bắt buộc giữ nguyên thứ tự FIFO giữa `VISEME` và `SPEAKER_OUT` trong cùng `turn_epoch`. Khi hàng đợi mức 2 đầy ở phía phát, ngắt lượt và phát `ERR_BACKPRESSURE` hoặc `FLUSH` thay vì để trễ tích luỹ nhiều giây.
3. **Mức 3 — Trạng thái & MCP:** `HELLO`, `HELLO_ACK`, `PAIR_START`, `PAIR_CHALLENGE`, `PAIR_CONFIRM`, `PAIR_RESULT`, `STATE`, `PRESENCE`, `MIC_STATUS`, `MCP_MESSAGE`.

---

## 3. Cấu trúc khung nhị phân & Đánh phiên bản giao thức

### 3.1 Định dạng khung trên dây (Little-Endian, header 12 byte)

Mọi thông điệp trên Body Link đều được bọc trong cấu trúc **Frame** có độ dài tường minh (mở rộng từ thiết kế 9 byte của `liva-native-core/src/webrtc/frame.rs#VoiceFrame::encode` để có thêm `version` và `flags`, đồng thời căn biên 4 byte tự nhiên):

```text
 0                   1                   2                   3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|  version (1B) | frame_type(1B)|         flags (u16 LE)        |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                        seq_id (u32 LE)                        |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                     payload_len (u32 LE)                      |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                   payload (payload_len bytes)                 |
|                             ...                               |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

| Trường | Độ dài | Kiểu | Ý nghĩa |
|---|---|---|---|
| `version` | 1 byte | `u8` | Phiên bản chính của giao thức. Với v1 bắt buộc bằng `0x01` |
| `frame_type` | 1 byte | `u8` | Mã loại gói (opcode), xem [Mục 4](#4-danh-mục-các-loại-gói-opcodes--payload-contract) |
| `flags` | 2 byte | `u16 LE` | Cờ khung. **v1 bảo lưu bằng `0x0000`**; mọi bit khác `0` phải bị từ chối ở v1 |
| `seq_id` | 4 byte | `u32 LE` | Số thứ tự khung tăng đơn điệu theo từng chiều (`0, 1, 2, ...`, wrapping mod 2³²) để đối chiếu lỗi (`ref_seq_id`) và log |
| `payload_len` | 4 byte | `u32 LE` | Số byte phần `payload` tiếp theo |
| `payload` | `N` byte | `[u8; N]` | Dữ liệu nhị phân hoặc JSON UTF-8 tuỳ theo `frame_type` |

### 3.2 Giới hạn kích thước & Luật giải mã an toàn (cho test B2)

- **Trần chung `[Đề xuất]`:** `MAX_PAYLOAD_BYTES = 262_144` (**256 KiB**). Con số này đủ chứa một chunk audio 100 ms ở tốc độ cao hoặc một payload `MCP_MESSAGE` kích thước lớn (ví dụ kết quả `tools/list` / `tools/call`), đồng thời nhỏ hơn mức `1 MiB` của nội trình IPC trong `liva-native-core/src/webrtc/frame.rs#VoiceFrame::decode` để bảo vệ RAM thiết bị nhúng.
- **Trần theo từng loại gói `[Đề xuất]`:**
  - `MIC_IN`: tối đa `65_536` byte (≥ `8 + 2` byte, phần PCM chẵn).
  - `SPEAKER_OUT`: tối đa `131_072` byte (≥ `12 + 2` byte, phần PCM chẵn).
  - `FLUSH`: cố định **đúng `5` byte**.
  - `ACK_PLAYING`: cố định **đúng `8` byte**.
  - `PING`, `PONG`: cố định **đúng `16` byte**.
  - Các khung JSON (`VISEME`, `HELLO`, `HELLO_ACK`, `ERROR`, `PAIR_START`, `PAIR_CHALLENGE`, `PAIR_CONFIRM`, `PAIR_RESULT`, `STATE`, `PRESENCE`, `MIC_STATUS`, `MCP_MESSAGE`): `2..=262_144` byte và phải là JSON hợp lệ.
- **Bất biến bộ giải mã (Decoder invariants):**
  1. **Khung cụt không được ăn buffer:** Khi buffer có `< 12` byte hoặc `< 12 + payload_len` byte, `decode` phải trả `Ok(None)` và giữ nguyên vị trí đọc của buffer (đúng bất biến trong `liva-native-core/src/webrtc/frame.rs#VoiceFrame::decode`).
  2. **Kiểm tra độ dài và trường header trước khi cấp phát:** Nếu `payload_len > MAX_PAYLOAD_BYTES` (hoặc vượt trần riêng của `frame_type`), từ chối **trước** khi sao chép/cấp phát payload.
  3. **`version != 0x01`:** Trả lỗi rõ `UnsupportedVersion` (khi nối mạng gửi `ERROR` mã `ERR_UNSUPPORTED_VERSION` rồi đóng).
  4. **`flags != 0x0000`, `frame_type` lạ, hoặc kích thước payload cố định sai / payload JSON sai:** Trả lỗi rõ `InvalidFrame` (gửi `ERROR` mã `ERR_INVALID_FRAME`).

### 3.3 Đánh phiên bản giao thức (Protocol Versioning)

- **Phiên bản chính (`protocol_major`, ví dụ `1`):** Nằm ở `header.version` và ALPN `"liva-body-link/1"`. Thay đổi bố cục header 12 byte, đổi ngữ nghĩa opcode sẵn có hoặc bỏ khả năng tương thích ngược bắt buộc phải tăng `major`.
- **Phiên bản phụ (`protocol_minor`, ví dụ `0`) & `capabilities`:** Thương lượng trong `HELLO` / `HELLO_ACK`. Phiên bản dùng chung là `min(client_minor, server_minor)` và giao `capabilities` của hai bên.
- **Quy tắc tương thích ngược trong cùng `major = 1`:**
  - Chỉ được thêm **trường JSON tuỳ chọn** vào các gói JSON hoặc thêm **opcode mới** đi kèm khả năng bật bằng `capabilities`.
  - Bên nhận phải bỏ qua các trường JSON lạ không bắt buộc khi phân tích thông điệp hợp lệ ở cùng `major = 1`.

---

## 4. Danh mục các loại gói (Opcodes & Payload Contract)

Bảng tổng hợp tất cả `frame_type` của Body Link v1:

| Opcode | Tên | Chiều đi | Định dạng payload | Ánh xạ trong LIVA |
|---|---|---|---|---|
| `0x01` | `MIC_IN` | Cốc → LIVA | Nhị phân | `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk` |
| `0x02` | `SPEAKER_OUT` | LIVA → Cốc | Nhị phân | `liva-native-core/src/webrtc/frame.rs#speaker_frames` |
| `0x03` | `FLUSH` | Hai chiều | Nhị phân (5 B) | `liva-native-core/src/webrtc/frame.rs#SpeakerEpochGate::accepts` |
| `0x04` | `ACK_PLAYING` | Cốc → LIVA | Nhị phân (8 B) | `liva-native-core/src/webrtc/frame.rs#parse_ack_playing` |
| `0x05` | *(Bảo lưu)* | — | — | Giữ chỗ tương ứng `OP_WAKE_PROBE` trong `liva-native-core/src/webrtc/frame.rs`; v1 từ chối như opcode chưa dùng |
| `0x06` | `VISEME` | LIVA → Cốc | JSON UTF-8 | `liva-native-core/src/tts/viseme.rs#build_viseme_timeline` |
| `0x10` | `HELLO` | Cốc → LIVA | JSON UTF-8 | Bắt tay mở phiên sau TLS |
| `0x11` | `HELLO_ACK` | LIVA → Cốc | JSON UTF-8 | Xác nhận phiên & thông số vận hành |
| `0x12` | `PING` | Hai chiều | Nhị phân (16 B) | Keepalive / đo RTT |
| `0x13` | `PONG` | Hai chiều | Nhị phân (16 B) | Hồi đáp keepalive |
| `0x14` | `ERROR` | Hai chiều | JSON UTF-8 | Báo lỗi có cấu trúc |
| `0x15` | `PAIR_START` | Cốc → LIVA | JSON UTF-8 | Bắt đầu ghép đôi SPAKE2 gửi `spake_msg_a` (xem [Mục 6](#6-ghép-đôi-spake2-tin-chứng-chỉ-tự-ký--bảo-mật)) |
| `0x16` | `PAIR_CHALLENGE` | LIVA → Cốc | JSON UTF-8 | LIVA trả `spake_msg_b` (chưa gửi bằng chứng khoá) |
| `0x17` | `PAIR_CONFIRM` | Cốc → LIVA | JSON UTF-8 | Cốc gửi `client_confirm` chứng minh cùng nắm mã 6 số |
| `0x18` | `PAIR_RESULT` | LIVA → Cốc | JSON UTF-8 | Kết quả ghép đôi, `server_confirm` & cấp `device_token` |
| `0x20` | `STATE` | LIVA → Cốc | JSON UTF-8 | `liva-native-core/src/webrtc/pipeline.rs#PipelineState` |
| `0x21` | `PRESENCE` | Cốc → LIVA | JSON UTF-8 | Cảm biến có người / người rời đi trên cốc |
| `0x22` | `MIC_STATUS` | Cốc → LIVA | JSON UTF-8 | Trạng thái nút tắt mic phần cứng từ cốc (bật bằng capability `"mic_status_v1"`, M38) |
| `0x30` | `MCP_MESSAGE` | Hai chiều | JSON UTF-8 (JSON-RPC 2.0) | `liva-native-core/src/mcp/protocol.rs#JsonRpcRequest::new` |

---

### 4.1 `0x01` — `MIC_IN` (âm thanh micro 16 kHz PCM)

- **Chiều:** Cốc → LIVA.
- **Payload nhị phân:**
  ```text
  [timestamp_ms: u64 LE (8 B)][pcm_s16le: [i16 LE]...]
  ```
- **Ràng buộc:**
  - Chuẩn âm thanh cố định (**đã chốt v1 theo `QD-BODYLINK` Q4**): **chỉ `pcm_s16le`** — **16 000 Hz, 1 kênh (mono), signed 16-bit Little-Endian (`i16 LE`)** — khớp tuyệt đối đầu vào 16 kHz của DSP/AEC (`liva-native-core/src/webrtc/aec.rs`) và Silero VAD (`liva-native-core/src/webrtc/vad.rs`). Trường phiên bản trong `HELLO` để dành nếu các bản giao thức tương lai cần định dạng khác.
  - Dùng `i16 LE` trên Wi-Fi thay vì `f32 LE` giảm 50% băng thông mic (từ `512 kbps` xuống `256 kbps`) và khớp chuẩn PCM phần cứng I2S từ XVF3800.
  - Phần `pcm_s16le` phải có độ dài **chia hết cho 2** và `>= 2 byte` (tối thiểu 1 mẫu).
  - **Kích thước chunk khuyến nghị `[Đề xuất]`:** **20 ms = 320 mẫu = 640 byte PCM** (tổng payload 648 byte, 50 gói/giây). Lý do: `320` mẫu là bội số nguyên của khung AEC `10 ms` (`160` mẫu @ 16 kHz trong `liva-native-core/src/webrtc/aec.rs`), nạp chẵn vào bộ đệm Silero VAD (`160` / `256` / `512` mẫu tại `liva-native-core/src/webrtc/vad.rs`), và cho độ trễ gói hoá ≤ `20 ms`.
  - Khi nối vào lõi ở thẻ sau, LIVA chuyển mỗi mẫu `i16` sang `f32` bằng `(sample as f32) / 32768.0` rồi gọi `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk`.

### 4.2 `0x02` — `SPEAKER_OUT` (giọng ra từ LIVA)

- **Chiều:** LIVA → Cốc.
- **Payload nhị phân:**
  ```text
  [turn_epoch: u32 LE (4 B)][chunk_seq: u32 LE (4 B)][sample_rate: u32 LE (4 B)][pcm_s16le: [i16 LE]...]
  ```
- **Ý nghĩa & Ràng buộc:**
  - `turn_epoch`: số thứ tự lượt nói của LIVA; cốc dùng để đối chiếu `FLUSH` và `ACK_PLAYING`.
  - `chunk_seq`: đánh số lại từ `0` trong mỗi `turn_epoch`, khớp `seq_id` từng chunk của `liva-native-core/src/webrtc/frame.rs#speaker_frames` và dùng làm neo cho `ACK_PLAYING` / `VISEME.base_seq_id`.
  - `sample_rate`: tần số lấy mẫu (Hz), **bắt buộc `> 0`** (TTS của LIVA hiện phát `22_050 Hz` với Piper hoặc `24_000 Hz` với VieNeu/Kokoro).
  - `pcm_s16le`: **chỉ mono `i16 LE`** (đã chốt theo `QD-BODYLINK` Q4), độ dài phần PCM chia hết cho `2` và `>= 2 byte` (LIVA lượng tử hoá `f32` ở `[-1.0, 1.0]` sang `i16` có bão hoà; cốc có bộ resample nội bộ ra DAC loa nếu phần cứng chạy 16/48 kHz).
  - **Kích thước chunk khuyến nghị `[Đề xuất]`:** `~100 ms` mỗi gói (khớp `SPEAKER_FRAME_DURATION_MS = 100` trong `liva-native-core/src/webrtc/frame.rs#speaker_frames`).

### 4.3 `0x03` — `FLUSH` (ngắt lời / huỷ phát tức thì)

- **Chiều:** Hai chiều (chủ yếu **LIVA → Cốc** khi phát hiện người dùng nói chen `barge-in` hoặc đổi lượt; **Cốc → LIVA** khi người dùng bấm nút im lặng / chạm dừng trên cốc).
- **Payload nhị phân cố định 5 byte:**
  ```text
  [min_turn_epoch: u32 LE (4 B)][reason: u8 (1 B)]
  ```
- **Mã `reason`:**
  - `0`: `barge_in` (người dùng nói cắt ngang).
  - `1`: `user_stop` (lệnh dừng thủ công / nút cứng).
  - `2`: `turn_superseded` (lượt mới đè lượt cũ).
  - `3`: `error` (huỷ do lỗi pipeline).
- **Quy tắc xử lý (giữ nguyên bất biến `liva-native-core/src/webrtc/frame.rs#SpeakerEpochGate::observe_flush` và `liva-native-core/src/webrtc/frame.rs#SpeakerEpochGate::accepts`):**
  - Khi nhận `FLUSH(min_turn_epoch)` từ LIVA: cốc cập nhật `floor_epoch = max(floor_epoch, min_turn_epoch)`, lập tức xoá bộ đệm loa + hàng đợi `VISEME` đang chờ của các epoch `< min_turn_epoch` (hoặc dừng hẳn lượt đang phát), đưa khẩu hình về trung tính (`nil`), và **loại bỏ** mọi gói `SPEAKER_OUT` / `VISEME` đến muộn có `turn_epoch < floor_epoch`.
  - Khi LIVA nhận `FLUSH(turn_epoch, reason=1)` từ Cốc: LIVA gọi ngắt lượt hiện tại (`VoiceCoordinator::interrupt`).

### 4.4 `0x04` — `ACK_PLAYING` (báo đã phát tới đâu)

- **Chiều:** Cốc → LIVA.
- **Payload nhị phân cố định 8 byte:**
  ```text
  [turn_epoch: u32 LE (4 B)][played_seq_id: u32 LE (4 B)]
  ```
- **Ngữ nghĩa:** Cốc gửi ngay khi **mẫu cuối cùng** của gói `SPEAKER_OUT(turn_epoch, played_seq_id)` đã được đẩy ra phần cứng phát (không gửi sớm khi mới nhận từ socket).
- **Ánh xạ vào lõi:** Tương ứng trực tiếp với `liva-native-core/src/webrtc/frame.rs#parse_ack_playing` và `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::on_client_frame` để LIVA biết chính xác người dùng đã nghe hết mệnh đề nào trước khi bị ngắt lời.

### 4.5 `0x06` — `VISEME` (khẩu hình đồng bộ lời nói)

- **Chiều:** LIVA → Cốc.
- **Payload JSON UTF-8:**
  ```json
  {
    "turn_epoch": 7,
    "base_seq_id": 0,
    "visemes": [
      { "v": "nil", "t_ms": 0 },
      { "v": "aa", "t_ms": 109 },
      { "v": "oh", "t_ms": 280 }
    ]
  }
  ```
- **Ràng buộc:**
  - `turn_epoch`: `u32` (chuẩn hoá cùng kiểu `u32` với `SPEAKER_OUT`, `FLUSH`, `ACK_PLAYING` và `STATE`; lưu ý `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceIpcEvent` nội bộ hiện dùng `u64`, khi qua cầu nối v1 ép về `u32` nhất quán).
  - `base_seq_id`: `chunk_seq` của gói `SPEAKER_OUT` đầu tiên thuộc mệnh đề này.
  - `visemes`: danh sách **khác rỗng**; phần tử `v` thuộc tập 6 nhãn `{"aa", "ee", "ih", "oh", "ou", "nil"}` khớp `liva-native-core/src/tts/viseme.rs#Viseme::from_phoneme` (bên nhận gặp nhãn lạ phải coi là `"nil"` chứ không crash); `t_ms` là số nguyên không âm tính từ mẫu PCM đầu tiên của `base_seq_id`, tăng ngặt qua từng mốc giống `liva-native-core/src/tts/viseme.rs#build_viseme_timeline`.
  - **Thứ tự trên dây:** LIVA bắt buộc gửi `VISEME(turn_epoch, base_seq_id)` **trước** gói `SPEAKER_OUT(turn_epoch, base_seq_id)` trên cùng kênh TCP/TLS. Với lượt TTS không có chuỗi phoneme (ví dụ fallback Kokoro), LIVA không gửi `VISEME`; cốc tự chuyển về hoạt ảnh mở miệng theo biên độ RMS.

### 4.6 `0x10` `HELLO` & `0x11` `HELLO_ACK` (bắt tay phiên làm việc)

- Sau khi TLS 1.3 thành công, khung đầu tiên cốc gửi **phải** là `HELLO` (trừ khi mở phiên chỉ để ghép đôi bằng `PAIR_START`). Mọi khung khác (`MIC_IN`, `MCP_MESSAGE`, …) gửi trước khi `HELLO`/`HELLO_ACK` hoàn tất phải bị từ chối bằng `ERROR(ERR_HANDSHAKE_REQUIRED, fatal: true)` và đóng kết nối.
- **Payload `HELLO` (Cốc → LIVA, JSON UTF-8):**
  ```json
  {
    "protocol_major": 1,
    "protocol_minor": 0,
    "device_id": "cup-01-a1b2c3",
    "device_name": "Lyra Cup Bàn Làm Việc",
    "auth_token": "<64 hex chars (256-bit)>",
    "capabilities": ["audio_s16le", "viseme_v1", "mcp_2024_11_05", "presence_v1", "hardware_aec"]
  }
  ```
- **Payload `HELLO_ACK` (LIVA → Cốc, JSON UTF-8):**
  ```json
  {
    "protocol_major": 1,
    "protocol_minor": 0,
    "server_id": "liva-win-desktop",
    "heartbeat_interval_ms": 10000,
    "max_payload_bytes": 262144,
    "capabilities": ["audio_s16le", "viseme_v1", "mcp_2024_11_05", "presence_v1"]
  }
  ```
- **Xác thực & năng lực (`QD-BODYLINK` Q6):**
  - LIVA băm `SHA-256(auth_token)` và so sánh thời gian hằng với bản băm đã lưu của `device_id`. Sai, thiếu, chưa ghép đôi hoặc đã thu hồi → trả `ERROR(ERR_UNAUTHORIZED, fatal: true)` rồi đóng kết nối.
  - Cốc gửi luồng `MIC_IN` 16 kHz, LIVA chạy `WakeGate`. Khi `HELLO.capabilities` mang cờ `"hardware_aec"`, LIVA **tắt AEC3 phần mềm cho riêng phiên đó** (tránh xử lý chồng hai lớp khử vọng khi XVF3800 đã khử vọng phần cứng).

### 4.7 `0x12` `PING` & `0x13` `PONG` (Heartbeat)

- **Chiều:** Hai chiều (mặc định cốc gửi `PING`, LIVA trả `PONG`; hai bên đều phải trả lời `PING` của bên kia).
- **Payload nhị phân cố định 16 byte:**
  ```text
  [nonce: u64 LE (8 B)][timestamp_ms: u64 LE (8 B)]
  ```
- `PONG` sao chép nguyên vẹn đúng `16 byte` (`nonce` + `timestamp_ms`) của gói `PING` tương ứng.
- **Ngưỡng thời gian `[Đề xuất]`:**
  - Chu kỳ gửi `PING`: **`10 000 ms` (`10 s`)** khi đường truyền rỗi (có thể giữ đều cả khi đang truyền audio để phát hiện treo Wi-Fi một chiều).
  - Hạn chờ một `PONG`: **`5 000 ms` (`5 s`)**.
  - Ngưỡng chết kết nối: **3 nhịp `PING` liên tiếp không có `PONG` (`~30 s`)** → đóng kết nối với mã `ERR_HEARTBEAT_TIMEOUT`, dừng phát và chạy vòng lặp kết nối lại.

### 4.8 `0x14` `ERROR`

- **Chiều:** Hai chiều.
- **Payload JSON UTF-8:**
  ```json
  {
    "code": "ERR_INVALID_FRAME",
    "message": "mô tả ngắn gọn không chứa bí mật",
    "fatal": true,
    "ref_seq_id": 42
  }
  ```
- **Danh mục mã lỗi chuẩn v1:**
  - `ERR_UNSUPPORTED_VERSION`: `header.version` hoặc `protocol_major` không được hỗ trợ (`fatal: true`).
  - `ERR_INVALID_FRAME`: `flags != 0`, `frame_type` không xác định, `payload_len` vượt trần hoặc payload sai khuôn (`fatal: true` với lỗi phá vỡ khung dòng byte; có thể `false` nếu chỉ sai nội dung khung JSON rời).
  - `ERR_HANDSHAKE_REQUIRED`: gửi gói nghiệp vụ trước khi hoàn tất `HELLO`/`HELLO_ACK` (`fatal: true`).
  - `ERR_UNAUTHORIZED`: `device_id` lạ hoặc `auth_token` sai/bị thu hồi (`fatal: true`).
  - `ERR_PAIR_DISABLED`: gửi `PAIR_START`/`PAIR_CONFIRM` khi LIVA không mở cửa sổ ghép đôi (`fatal: true`).
  - `ERR_PAIR_INVALID`: khung ghép đôi sai khuôn hoặc `client_confirm` sai (`fatal: true` ở v1 vì **một lần sai huỷ mã ngay lập tức**).
  - `ERR_PAIR_LOCKED`: mã ghép đôi đã bị huỷ/hết TTL 120 s (hoặc vừa sai một lần — bắt buộc tạo mã mới trên LIVA; `fatal: true`).
  - `ERR_DEVICE_BUSY`: một cốc khác (`device_id` khác) đang giữ phiên hoạt động duy nhất của LIVA (`fatal: true`, theo `QD-BODYLINK` Q2).
  - `ERR_SESSION_SUPERSEDED`: cùng `device_id` vừa xác thực từ một kết nối mới (`fatal: true` gửi về kết nối cũ trước khi đóng).
  - `ERR_HEARTBEAT_TIMEOUT`: quá hạn giữ kết nối (`fatal: true`).
  - `ERR_BACKPRESSURE`: hàng đợi âm thanh/lệnh đầy (`fatal: false` hoặc kèm `FLUSH`).
  - `ERR_INTERNAL`: lỗi nội bộ bất thường không phân loại được (`fatal` tuỳ tình huống; không được rò rỉ đường dẫn khoá hoặc stack nhạy cảm).

### 4.9 `0x20` `STATE` (trạng thái nghe / nghĩ / nói)

- **Chiều:** LIVA → Cốc.
- **Payload JSON UTF-8:**
  ```json
  {
    "state": "speaking",
    "turn_epoch": 7,
    "detail": "tts_streaming"
  }
  ```
- **Bảng ánh xạ từ `liva-native-core/src/webrtc/pipeline.rs#PipelineState`:**

| `PipelineState` trong LIVA | Giá trị `state` trên Body Link | Hành vi gợi ý trên Cốc (AMOLED + LED) |
|---|---|---|
| `Idle` | `"idle"` | Nhịp thở LED nhẹ, avatar trạng thái nghỉ |
| `VadStart`, `VadEnd` | `"listening"` | Hiệu ứng đang nghe (sáng dịu theo hướng mic) |
| `SttProcessing`, `LlmGenerating` | `"thinking"` | Hiệu ứng đang suy nghĩ / chờ trả lời |
| `TtsSpeaking` | `"speaking"` | Đồng bộ ánh sáng/trạng thái nói cùng `VISEME` |
| `Interrupted` | `"interrupted"` | Cắt hiệu ứng nói, chuyển ngay sang lắng nghe |

### 4.10 `0x21` `PRESENCE` (sự kiện có người / người rời đi)

- **Chiều:** Cốc → LIVA.
- **Payload JSON UTF-8:**
  ```json
  {
    "state": "present",
    "source": "mmwave",
    "confidence": 0.92,
    "timestamp_ms": 1764590400123
  }
  ```
- **Hành vi phía LIVA (`QD-BODYLINK` Q3 — đã chốt):** `PRESENCE` chỉ cập nhật trạng thái hiện diện và mức sẵn sàng của đường mic/VAD; **tuyệt đối không** tự kích một lượt LLM hay phát âm thanh chào chủ động (lời chào chủ động thuộc vòng lặp chủ động U29 làm sau).
- **Quy tắc chống nhiễu phía cốc `[Đề xuất]`:** Cốc phải khử rung (debounce) cảm biến trước khi bắn gói qua Wi-Fi: chuyển `away → present` sau **500 ms** xác nhận ổn định; chuyển `present → away` sau **15 000 ms (15 s)** liên tục không thấy người (tránh người ngồi yên đọc sách bị báo `away` rồi `present` liên tục).
- `source` thuộc một trong `{"mmwave", "pir", "vision", "manual"}`; `confidence` (`0.0..=1.0`) là tuỳ chọn.

### 4.10a `0x22` `MIC_STATUS` (trạng thái tắt mic phần cứng trên cốc — `QD-BODYLINK-MUTED`)

- **Chiều:** **Chỉ một chiều Cốc → LIVA** (cầu nối `liva-cup-bridge` phát trực tiếp từ `MicMuteState`; tuyệt đối không cho trang web `cup.html` giả mạo qua `local_ws` và lõi LIVA không có bất kỳ lệnh nào bật lại mic từ xa).
- **Thương lượng tương thích ngược (§3.3):** Giữ `protocol_major = 1`, `protocol_minor = 0`. Hai bên quảng bá capability `"mic_status_v1"` (`crates/liva-body-link/src/frame.rs#CAPABILITY_MIC_STATUS`) trong `HELLO` và `HELLO_ACK`:
  - **Cầu nối mới ↔ Lõi cũ** (không có `"mic_status_v1"` trong `HELLO_ACK`): cầu nối bỏ qua việc gửi `0x22`, giữ nguyên kết nối và vẫn chặn `MIC_IN` cục bộ khi nút tắt mic bật.
  - **Cầu nối cũ ↔ Lõi mới** (không gửi `0x22`): lõi khởi tạo `MicMuteTracker` ở `None` (`micMuted: null` = "không rõ", tuyệt đối không giả định `false` là "đang bật").
- **Payload JSON UTF-8 (`crates/liva-body-link/src/message.rs#MicStatusPayload::validate`):**
  ```json
  {
    "mic_muted": true,
    "seq": 1
  }
  ```
- **Quy tắc thứ tự & chu kỳ gửi:**
  - `seq` là số nguyên dương (`u64 >= 1`) tăng đơn điệu trên cầu nối; `seq == 0` bị từ chối ở lớp giải mã.
  - Cầu nối gửi một khung `MIC_STATUS` ngay sau `HELLO_ACK` và mỗi khi nút tắt mic đổi trạng thái.
  - Lõi (`liva-native-core/src/cup/server.rs#MicMuteTracker::apply`) bỏ qua mọi bản tin có `seq <= last_seq`, chỉ chấp nhận `seq > last_seq`, và đặt lại `micMuted: null` khi phiên ngắt kết nối.
  - Mỗi lần cập nhật hợp lệ, lõi phát sự kiện Tauri IPC `"cup:status"` (`liva-desktop/src-tauri/src/lib.rs#CUP_STATUS_EVENT`) với ảnh chụp `CupStatus` (`micMuted`, `micMuteSeq`, `statusSeq`).

### 4.11 `0x30` `MCP_MESSAGE` (kênh MCP lồng trong kết nối)

- **Vai trò:** Trên cùng kết nối Body Link đã ghép đôi, **LIVA đóng vai MCP Client** và **Cốc đóng vai MCP Server** để điều khiển phần cứng cốc (LED, màn hình AMOLED, âm lượng loa, thông số ESP32). Điều này tuân thủ Luật 4 ("chỉ cốc chủ động nối tới LIVA; lệnh MCP tới cốc chạy trên chính kết nối đó").
- **Payload UTF-8 JSON:** Mỗi khung `MCP_MESSAGE` chứa **đúng một** bản tin JSON-RPC 2.0 đơn (object `{ "jsonrpc": "2.0", ... }`), tương thích hoàn toàn với các kiểu `liva-native-core/src/mcp/protocol.rs#JsonRpcRequest::new`, `liva-native-core/src/mcp/protocol.rs#JsonRpcResponse::success` và `liva-native-core/src/mcp/protocol.rs#JsonRpcNotification`. **Không** dùng JSON-RPC batch array ở v1.
- **Thứ tự MCP handshake:**
  1. Ngay sau khi nhận `HELLO_ACK` (và hai bên cùng có capability `"mcp_2024_11_05"`), LIVA gửi `initialize` với `"protocolVersion": "2024-11-05"` (khớp `liva-native-core/src/mcp/client.rs#CLIENT_PROTOCOL_VERSION`).
  2. Cốc trả kết quả `initialize` (khai báo `serverInfo`, `capabilities: { "tools": {} }`).
  3. LIVA gửi notification `notifications/initialized`, sau đó gọi `tools/list` và `tools/call` theo lượt hội thoại.
- **Chính sách tool phía Cốc & `ExecPolicy` (`QD-BODYLINK` Q7 — đã chốt):**
  - Mọi tool MCP của cốc dùng tiền tố **`cup_*`**, tách biệt hoàn toàn khỏi các tool trong `liva-native-core/src/mcp/server.rs`.
  - **Tự chạy (không cần hỏi):** `cup_set_led`, `cup_set_expression`, `cup_get_status`.
  - **Luôn hỏi người dùng (`ask`):** bất kỳ tool nào chạm camera, micro hoặc âm lượng.
  - **Không có ở v1:** bản 1 **không có** tool chụp ảnh từ camera.
- **Giới hạn vận hành `[Đề xuất]`:**
  - Số request MCP đang chờ song song tối đa: **`16`** (`in-flight` mỗi chiều).
  - Timeout mỗi request MCP: **`30 000 ms` (`30 s`)**, khớp `DEFAULT_TIMEOUT_MS` trong `liva-native-core/src/mcp/client.rs`.
  - Lệch `id` hoặc quá hạn: rút pending key tương tự `pending` map trong `liva-native-core/src/mcp/client.rs`.

---

## 5. Vòng đời kết nối & Biểu đồ tuần tự

```mermaid
sequenceDiagram
  autonumber
  participant Cup as "Cốc (liva-cup-bridge)"
  participant Brain as "LIVA Server (TCP 9443 + TLS 1.3)"

  Cup->>Brain: Kết nối TCP + TLS 1.3 (ALPN: liva-body-link/1, kiểm pin cert_sha256)
  Cup->>Brain: HELLO (protocol_major=1, minor=0, device_id, auth_token)
  Brain-->>Cup: HELLO_ACK (heartbeat_interval_ms=10000, max_payload_bytes=262144)

  Brain->>Cup: MCP_MESSAGE ("initialize", protocolVersion="2024-11-05")
  Cup-->>Brain: MCP_MESSAGE (JsonRpcResponse OK)
  Brain->>Cup: MCP_MESSAGE ("notifications/initialized")

  Cup->>Brain: PRESENCE (state="present")
  loop Luồng mic 20 ms
    Cup->>Brain: MIC_IN (16 kHz mono i16 LE)
  end
  Brain-->>Cup: STATE (state="listening", turn_epoch=7)
  Brain-->>Cup: STATE (state="thinking", turn_epoch=7)
  Brain-->>Cup: STATE (state="speaking", turn_epoch=7)

  Brain-->>Cup: VISEME (turn_epoch=7, base_seq_id=0, visemes=[...])
  Brain-->>Cup: SPEAKER_OUT (turn_epoch=7, chunk_seq=0, sample_rate=24000, pcm)
  Cup->>Brain: ACK_PLAYING (turn_epoch=7, played_seq_id=0)

  Note over Cup,Brain: Người dùng nói chen (barge-in)
  Brain-->>Cup: FLUSH (min_turn_epoch=8, reason=barge_in)
  Brain-->>Cup: STATE (state="interrupted", turn_epoch=8)

  Cup->>Brain: PING (nonce, timestamp_ms)
  Brain-->>Cup: PONG (nonce, timestamp_ms)
```

### 5.1 Phục hồi khi rớt kết nối Wi-Fi

- Khi mất kết nối TLS hoặc hết hạn heartbeat:
  1. Cốc ngừng phát âm thanh đang đệm, đặt khẩu hình về `"nil"`, huỷ các request MCP đang treo phía local UI với trạng thái mất kết nối.
  2. LIVA gọi `flush` / huỷ lượt thoại đang gắn với kết nối đó và giải phóng slot phiên.
  3. Cốc tự kết nối lại theo **backoff mũ `[Đề xuất]`**: bắt đầu `500 ms`, nhân đôi sau mỗi lần thất bại tới trần `10 000 ms`, cộng nhiễu ngẫu nhiên (jitter) `±20%`. Khi `HELLO` thành công lại, hai bên mở phiên mới với trạng thái sạch (`STATE("idle")`, đồng bộ lại `MCP tools/list`).

---

## 6. Ghép đôi SPAKE2, tin chứng chỉ tự ký & bảo mật

Mạng Wi-Fi gia đình không có CA công cộng đáng tin cho địa chỉ IP LAN động, và trình duyệt web (UI 3D chạy trên màn hình AMOLED của cốc) sẽ chặn kết nối WSS/TLS tới chứng chỉ tự ký nếu không cài đặt phức tạp. Do đó thiết kế dùng kiến trúc **tiến trình cầu nối + ghim vân tay chứng chỉ hai chiều + PAKE (`SPAKE2`)**:

### 6.1 Vai trò tiến trình cầu nối trên cốc (`liva-cup-bridge`)

- **Chiều ra mạng (Cốc → LIVA):** `liva-cup-bridge` giữ duy nhất 1 kết nối TLS 1.3 tới `host:9443`. Thay vì kiểm tra tên miền CA công cộng (vốn gãy mỗi khi router DHCP cấp IP mới cho máy Windows), trình kiểm tra chứng chỉ `ServerCertVerifier` tuỳ biến trong `rustls` tính `SHA-256` của chứng chỉ lá định dạng DER bên LIVA (`fp_liva = peer_cert_sha256`) và đối chiếu khớp chặt với `pinned_cert_sha256` đã lưu lúc ghép đôi. Đồng thời cốc cũng trình chứng chỉ TLS tự ký của chính nó (vân tay `fp_cup`) trong TLS handshake để ghép đôi và xác thực hai chiều.
- **Chiều nội bộ (`localhost` trên cốc):** UI web 3D (chạy trong Chromium/WebView cục bộ trên Pi 5) **không** kết nối thẳng qua Wi-Fi tới LIVA mà nối tới `liva-cup-bridge` qua **`http://127.0.0.1:9444`** / **`ws://127.0.0.1:9444`** (`[Đề xuất]`), xác thực bằng một secret token ngẫu nhiên chỉ dùng trong phiên khởi động cục bộ đó. Nhờ vậy UI web không bao giờ dính cảnh báo chứng chỉ tự ký và không thể tự ý mở port ra ngoài máy cốc.

### 6.2 Chứng chỉ tự ký hai bên (không phụ thuộc IP LAN)

- Lần đầu bật Body Link Server trên LIVA (hoặc lần đầu chạy `liva-cup-bridge` trên cốc), mỗi bên tự tạo 1 cặp khoá & chứng chỉ tự ký **ECDSA P-256** (hoặc **Ed25519**) thời hạn dài và lưu riêng khoá bí mật qua trait OS (`KeyStore` ở [Mục 7](#7-ranh-giới-os-luật-3--lộ-trình-b2b5)).
- Định danh mật mã của LIVA là `fp_liva = SHA-256(liva_cert_der)` và của cốc là `fp_cup = SHA-256(cup_cert_der)` (mỗi cái 32 byte / 64 ký tự hex), **không** cột vào IP `192.168.x.y`. Cốc tìm IP mới của LIVA qua cấu hình mới hoặc mDNS/gợi ý người dùng nhưng vẫn phải kiểm khớp đúng `fp_liva` đã ghim.

### 6.3 Luồng ghép đôi SPAKE2 qua cổng `9443` ràng buộc chứng chỉ hai chiều (`QD-BODYLINK` Q1)

> **Vì sao bỏ `HMAC(code, fp)` và chuyển sang PAKE (`SPAKE2`, crate `spake2`):** Nếu chỉ gửi `HMAC-SHA256(mã_6_số, ...)` qua dây, bất kỳ ai bắt được gói tin đều có thể thử ngoại tuyến $10^6$ mã trong vài giây. Dùng **SPAKE2** (PAKE cân bằng với nhóm `Ed25519Group`) ép mọi lần đoán phải thực hiện một vòng trao đổi trực tiếp với máy bên kia; chỉ 1 lần sai là mã bị huỷ ngay.

Cả ghép đôi lần đầu lẫn phiên thường đều chạy qua **cùng một cổng TCP `9443`** để không vi phạm Luật 4 ("máy LIVA chỉ mở một cổng"):

1. **Mở cửa sổ ghép đôi (bên LIVA):** Mặc định server **tắt** ghép đôi (`ERR_PAIR_DISABLED`). Chỉ khi người dùng chủ động bấm "Ghép đôi Cốc mới" trên LIVA, LIVA mới sinh bằng CSPRNG một **mã ghép đôi 6 chữ số (`XXX-XXX`)** (cộng mã QR tuỳ chọn `liva-pair://v1?host=<ip>&port=9443&fp=<fp_liva>&code=<code6>`):
   - **Thời hạn sống (TTL — đã chốt):** **`120 s`**.
   - **Giới hạn đoán sai (đã chốt theo `QD-BODYLINK`):** **một lần sai là huỷ mã ngay lập tức** (`MAX_PAIR_ATTEMPTS = 1`). Sai → LIVA huỷ mã, trả `ERROR(ERR_PAIR_LOCKED, fatal: true)` và đóng socket; người dùng phải bấm tạo mã mới trên LIVA.
   - **Dùng một lần:** Ghép đôi thành công là vô hiệu hoá mã ngay.

2. **Vòng 1 SPAKE2 + ràng buộc dấu vân tay chứng chỉ hai chiều (`PAIR_START` `0x15` ↔ `PAIR_CHALLENGE` `0x16`):**
   - Trong phiên TLS 1.3 ghép đôi, cả hai bên lấy dấu vân tay chứng chỉ lá DER trực tiếp từ TLS handshake hiện tại: `fp_cup` (32 B) và `fp_liva` (32 B).
   - Thiết lập phiên SPAKE2 (`Ed25519Group`) với mật khẩu là mã 6 số chuẩn hoá (`password = utf8(code6)`), danh tính hai phía gắn cứng dấu vân tay chứng chỉ của **cả hai bên**:
     - `id_a = b"liva-cup:" || fp_cup`
     - `id_b = b"liva-brain:" || fp_liva`
   - Cốc sinh thông điệp SPAKE2 vòng 1 (`spake_msg_a`) và gửi **`PAIR_START` (`0x15`)**:
     ```json
     {
       "protocol_major": 1,
       "device_id": "cup-01-a1b2c3",
       "device_name": "Lyra Cup Bàn Làm Việc",
       "spake_msg_a": "<hex>"
     }
     ```
   - LIVA kiểm cửa sổ ghép đôi còn hiệu lực trong TTL 120 s và còn 1 lượt thử, tự sinh vòng SPAKE2 phía server cho ra `(spake_msg_b, K_pake)` rồi trả **`PAIR_CHALLENGE` (`0x16`)**:
     ```json
     {
       "spake_msg_b": "<hex>"
     }
     ```
     *(Lưu ý an toàn: `PAIR_CHALLENGE` **chỉ** chứa `spake_msg_b`, chưa gửi giá trị kiểm chứng khoá của server — nếu server gửi tag kiểm chứng trước thì kẻ tấn công đóng vai cốc chọn vô hướng $x$ có thể dò mật khẩu ngoại tuyến sau khi nhận `PAIR_CHALLENGE`.)*

3. **Vòng 2 xác nhận khoá & cấp phát token (`PAIR_CONFIRM` `0x17` ↔ `PAIR_RESULT` `0x18`):**
   - Cốc kết thúc SPAKE2 lấy `K_pake`, dựng `transcript`:
     ```text
     transcript = "liva-body-link-pake-v1" || 0x00 || fp_cup(32B) || fp_liva(32B) || msg_a || msg_b || utf8(device_id)
     client_confirm = HMAC-SHA256(K_pake, "client-confirm" || 0x00 || transcript)
     server_confirm = HMAC-SHA256(K_pake, "server-confirm" || 0x00 || transcript)
     ```
   - Cốc gửi **`PAIR_CONFIRM` (`0x17`)**:
     ```json
     {
       "client_confirm": "<64 hex chars>"
     }
     ```
   - LIVA so sánh thời gian hằng (`subtle::ConstantTimeEq`) `client_confirm` nhận được với `expected_client_confirm` tính từ `K_pake` của chính LIVA.
     - **Nếu sai:** lập tức **huỷ mã ghép đôi hiện tại** (hết hiệu lực vĩnh viễn), trả `ERROR(ERR_PAIR_LOCKED, fatal: true)` và đóng kết nối.
     - **Nếu đúng:** LIVA vô hiệu hoá mã ghép đôi, sinh `device_token` ngẫu nhiên **256-bit (64 hex chars)** bằng CSPRNG, lưu `{device_id, device_name, token_sha256 = SHA-256(device_token), client_cert_sha256 = fp_cup, paired_at}` qua `KeyStore`, và trả về **`PAIR_RESULT` (`0x18`)**:
       ```json
       {
         "accepted": true,
         "device_id": "cup-01-a1b2c3",
         "device_token": "<64 hex chars>",
         "pinned_cert_sha256": "<64 hex chars>",
         "server_confirm": "<64 hex chars>"
       }
       ```
   - Cốc kiểm tra `server_confirm` khớp thời gian hằng (xác nhận LIVA cũng nắm đúng mã 6 số và không bị MiTM ở đầu kia), rồi lưu `{host, port, pinned_cert_sha256 = fp_liva, device_id, device_token}` xuống cấu hình cục bộ (quyền đọc chỉ chủ sở hữu `0600`). Từ kết nối tiếp theo trở đi, cốc chỉ nối bằng `HELLO` + `pin fp_liva` + `auth_token` (cùng chứng chỉ cốc `fp_cup`).

4. **Thu hồi (Unpair) & Thiết bị lạ:**
   - Thiết bị lạ không biết mã ghép đôi hợp lệ hoặc không có `auth_token` khớp `token_sha256` trên LIVA đều bị từ chối ở `HELLO` (`ERR_UNAUTHORIZED`) hoặc `PAIR_START`/`PAIR_CONFIRM` (`ERR_PAIR_DISABLED` / `ERR_PAIR_LOCKED`).
   - Người dùng bấm "Gỡ cốc" trên LIVA → xoá bản ghi `token_sha256` & `client_cert_sha256` của `device_id` đó; nếu đang nối thì LIVA gửi `ERROR(ERR_UNAUTHORIZED, fatal: true)` và đóng socket tức thì.

---

## 7. Ranh giới OS (Luật 3) & Lộ trình B2–B5

### 7.1 Giao diện OS tối giản (`KeyStore`, `FirewallGuard`, `SleepInhibitor`)

Để tuân thủ Luật 1 & Luật 3, crate giao thức `crates/liva-body-link` thuần giao thức và TLS `rustls`, hoàn toàn **không** gọi API Win32/macOS trực tiếp. Mọi năng lực đặc thù hệ điều hành đi qua 3 trait nhỏ:

| Trait | Nhiệm vụ | Bản Windows (tích hợp sau) | Bản macOS / Linux (M15) |
|---|---|---|---|
| `KeyStore` | Lưu/đọc khoá riêng TLS, `client_cert_sha256` & bảng `token_sha256` | DPAPI + ACL thư mục người dùng | Ở bản lõi desktop trả `Err(OsUnsupported)` theo Luật 3; với `liva-sim` dùng kho tạm trong bộ nhớ / thư mục test chỉ rõ bởi cờ CLI |
| `FirewallGuard` | Mở rule TCP port chỉ cho mạng **Private**, và **gỡ** khi tắt tính năng Cốc (`QD-BODYLINK` Q8) | `netsh` / COM Windows Firewall | Trả `Err(OsUnsupported)` |
| `SleepInhibitor` | Giữ máy không ngủ khi đang giữ phiên cốc hoạt động | `SetThreadExecutionState` | Trả `Err(OsUnsupported)` |

### 7.2 Bốn bước triển khai tiếp theo (tổng quan từ M15)

| Bước | Thành phần chính | Đầu ra / Cổng kiểm chính | Trạng thái chốt spec (`QD-BODYLINK`) |
|---|---|---|---|
| **B2** | `crates/liva-body-link` thêm vào `Cargo.toml` gốc | Codec đầy đủ mọi frame, `testdata/*.bin` + `*.json` dùng chung Rust/TS, test round-trip + từ chối khung cụt/dài sai/loại lạ/version lạ; 0 `unsafe`, 0 dep OS | Đã mở khoá theo Q1 (`PAIR_START..RESULT`), Q4 (`i16 LE`) |
| **B3** | Binary `liva-sim` (hoặc `crates/liva-body-sim`) | Server giả lập phát WAV mẫu + `VISEME`, nhận mic, mô phỏng `STATE`, đáp `PING`, ngắt ngay khi nhận `FLUSH`, test E2E trong `cargo test` trên 3 OS; chế độ TCP thuần nằm sau feature/cờ dev và **phải từ chối** mọi địa chỉ ngoài loopback (có test) | Đã mở khoá theo Q5, Q7 (`cup_*`) |
| **B4** | `.github/workflows/body-link.yml` | Chạy `cargo fmt --check`, `clippy -D warnings`, `cargo test` trên `windows-latest`, `macos-latest`, `ubuntu-latest` khi đổi crate hoặc workflow | Độc lập |
| **B5** | TLS 1.3 + ghép đôi SPAKE2 + pin vân tay | Chứng minh thiết bị lạ không nối được, dấu vân tay chứng chỉ sai bị TLS verifier từ chối, đoán sai **1 lần** là huỷ mã ngay | Đã mở khoá theo Q1, Q2, Q8 |

---

## 8. Bảng tổng hợp các thông số giao thức

| Thông số | Giá trị | Trạng thái | Lý do chọn |
|---|---|---|---|
| Cổng Body Link phía LIVA | `TCP 9443` (`LIVA_BODY_LINK_PORT`) | `[Đề xuất]` | Tránh xung đột các cổng cũ/hiện hành (`8000`, `8002`, `9222`, `5173`, `1420`); không cần quyền admin |
| Cổng cầu nối nội bộ trên cốc | `127.0.0.1:9444` | `[Đề xuất]` | Tách biệt UI web khỏi TLS tự ký ngoài Wi-Fi; chỉ bind loopback |
| Header khung | `12 byte` Little-Endian | Chuẩn v1 | Đủ `version` + `frame_type` + `flags` + `seq_id` + `payload_len`, căn biên 4 byte |
| Trần `payload_len` chung | `262_144 B` (`256 KiB`) | `[Đề xuất]` | Đủ lớn cho `MCP_MESSAGE` `tools/list` và audio chunk; an toàn RAM cho thiết bị nhúng |
| Định dạng PCM & chunk `MIC_IN` | Chỉ `i16 LE` mono (`20 ms` = `320` mẫu = `640 B` mic) | **Đã chốt Q4** (`20 ms` `[Đề xuất]`) | Giảm 50% băng thông Wi-Fi, chia hết khung AEC `10 ms` (`160` mẫu) |
| Chunk `SPEAKER_OUT` | `~100 ms`, `i16 LE` | **Đã chốt Q4** (`~100 ms` `[Đề xuất]`) | Khớp `SPEAKER_FRAME_DURATION_MS = 100` trong `liva-native-core/src/webrtc/frame.rs` |
| Chu kỳ / timeout `PING` | Chu kỳ `10 s`, timeout `5 s`, chết sau `3` lần (`30 s`) | `[Đề xuất]` | Phát hiện đứt Wi-Fi trong ≤ 30 s mà không tạo nhiễu lưu lượng khi rỗi |
| Backoff kết nối lại | `500 ms` → `10 000 ms`, jitter `±20%` | `[Đề xuất]` | Phục hồi dưới 1 s với rớt Wi-Fi chớp nhoáng, không bão handshake khi LIVA khởi động lại |
| Ghép đôi SPAKE2 | 6 chữ số (`XXX-XXX`) + QR, TTL `120 s`, **sai 1 lần huỷ mã** | **Đã chốt Q1** | Chống dò ngoại tuyến $10^6$ mã, ràng buộc dấu vân tay TLS hai phía |
| `PRESENCE` debounce & hành vi | `500 ms` (`present`), `15 000 ms` (`away`), không kích LLM | **Đã chốt Q3** (ms `[Đề xuất]`) | Chống chớp trạng thái cảm biến; không tự phát sinh lượt thoại ngoài U29 |
| Trần MCP lồng kênh | `16` in-flight, timeout `30 000 ms` | `[Đề xuất]` | Khớp `DEFAULT_TIMEOUT_MS` ở `liva-native-core/src/mcp/client.rs` |

---

## 9. Các quyết định đã chốt theo `QD-BODYLINK`

Toàn bộ 8 câu hỏi mở ở bản nháp đầu đã được lead chốt trong `QD-BODYLINK` (01/12/2026) để mở khoá ngay bước **B2–B5**:

1. **Q1 — Ghép đôi (`SPAKE2` + dấu vân tay hai phía, sai 1 lần huỷ mã):** Giữ mã 6 chữ số `XXX-XXX` cộng QR, nhưng xác nhận bằng **PAKE (`SPAKE2`, crate `spake2`)** ràng buộc dấu vân tay chứng chỉ của **cả hai bên**; mã sống `120 s`; **một lần sai là huỷ mã ngay lập tức** (bỏ đề xuất `HMAC` và giới hạn 5 lần thử vì `HMAC` dễ bị dò ngoại tuyến $10^6$ mã).
2. **Q2 — Một kết nối hoạt động:** V1 chỉ cho **1 kết nối hoạt động**. Cùng `device_id` thì kết nối mới thay kết nối cũ (`ERR_SESSION_SUPERSEDED`); thiết bị khác bị từ chối khi đang bận (`ERR_DEVICE_BUSY`).
3. **Q3 — Hành vi `PRESENCE`:** Chỉ cập nhật trạng thái hiện diện và mức sẵn sàng của mic/VAD; **không** tự kích lượt LLM (lời chào chủ động thuộc U29 làm sau).
4. **Q4 — Định dạng PCM:** Chỉ dùng **`i16 LE` (`pcm_s16le`)** ở v1; trường phiên bản trong `HELLO` để dành nếu sau này cần định dạng khác.
5. **Q5 — Chế độ B3 trước B5:** B3 được dùng TCP thuần chỉ trên loopback; chế độ không mã hoá **phải từ chối mọi địa chỉ không phải loopback** (có test chứng minh), và nằm sau feature hoặc cờ dành cho phát triển. B5 bọc TLS 1.3 + SPAKE2.
6. **Q6 — Wake word & `hardware_aec`:** Cốc gửi `MIC_IN` 16 kHz, LIVA chạy `WakeGate`. `HELLO` mang cờ `"hardware_aec"`; khi cờ bật, LIVA tắt AEC3 phần mềm **cho riêng phiên đó**.
7. **Q7 — Bộ tool MCP cốc & `ExecPolicy`:** Dùng tiền tố **`cup_*`** tách khỏi `mcp/server.rs`. `cup_set_led`, `cup_set_expression`, `cup_get_status` được tự chạy; tool chạm camera, micro hay âm lượng luôn hỏi người dùng; **bản 1 không có tool chụp ảnh từ camera**.
8. **Q8 — Server mặc định & Firewall Windows:** Server Body Link **tắt mặc định**, chỉ bật khi người dùng bật tính năng Cốc; rule Windows Firewall chỉ mở cho mạng **Private** và **gỡ khi tắt tính năng**.

> *Lưu ý ngoài phạm vi dây dẫn:* Theo `DECISIONS.md` (`QD-CUP-P2`), việc **chọn nhân vật VRM** cho màn hình AMOLED vẫn thuộc quyết định của chủ dự án (`OWNER-GATE`).

---

## Liên quan

- [01-lo-trinh.md](./01-lo-trinh.md) — lộ trình tổng thể và danh sách thẻ đang mở
- [01-tong-quan-va-tam-nhin.md](../01-kien-truc/01-tong-quan-va-tam-nhin.md) — kiến trúc tổng quan và bề mặt mạng hiện hữu của LIVA
- [02-nguyen-ly-cognitive-actor.md](../01-kien-truc/02-nguyen-ly-cognitive-actor.md) — đường thoại `VoiceCoordinator` → `WebRTCActor` → `SpokenTracker`
- [04-giao-thuc-ipc-tauri-v2.md](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md) — giao thức IPC Tauri v2 và các sự kiện `VoiceIpcEvent`
- [01-liva-native-core.md](../02-thanh-phan/01-liva-native-core.md) — mô tả chi tiết `liva-native-core`
- [README.md](../README.md) — mục lục và quy ước viết tài liệu LIVA
