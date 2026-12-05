---
title: "Crate liva-body-link và liva-body-sim: giao thức Body Link v1"
updated: 2026-12-05
commit: ae9936c7
status: living
covers:
  - crates/liva-body-link/Cargo.toml
  - crates/liva-body-link/src/frame.rs
  - crates/liva-body-link/src/message.rs
  - crates/liva-body-link/src/pairing.rs
  - crates/liva-body-link/src/tls.rs
  - crates/liva-body-link/src/platform.rs
  - crates/liva-body-link/src/transport.rs
  - crates/liva-body-link/src/error.rs
  - crates/liva-body-sim/Cargo.toml
  - crates/liva-body-sim/src/main.rs
  - crates/liva-body-sim/src/server.rs
  - crates/liva-body-sim/src/client.rs
---

# Crate `liva-body-link` và `liva-body-sim`: giao thức Body Link v1

`crates/liva-body-link` là thư viện thuần Rust (edition 2024, 0 `unsafe`, không phụ thuộc OS) định nghĩa giao thức dây dẫn **Body Link v1**, mã hoá khung nhị phân 12 byte, xác thực TLS 1.3 mTLS ghim vân tay SHA-256, ghép đôi mật mã SPAKE2, và các trait ranh giới hệ điều hành giữa lõi LIVA và phần cứng ngoài ("Lyra trong cốc"). `crates/liva-body-sim` (binary `liva-sim`) là máy chủ/khách giả lập xây trực tiếp trên `liva-body-link` dùng cho kiểm thử E2E và phát triển cục bộ không cần phần cứng Pi. Tài liệu này mô tả hiện trạng tại commit `b9a0bef5`, đã gồm phần gia cố máy chủ Body Link M27 (`4a3dc6b7`), bộ proptest C45 (`82c59484`) và khung trạng thái tắt mic M38 (`0e25bb53`, PR #148) vào `main` sau bản viết đầu ở `ef3607db` (đặc tả gốc nằm tại [10-body-link-spec.md](../04-ke-hoach/10-body-link-spec.md)).

## 1. Vai trò và vị trí trong workspace

- **`liva-body-link`** (`crates/liva-body-link/Cargo.toml:1-29`) dùng chung bởi cả ba đầu mút:
  1. máy chủ Body Link trong lõi (`liva-native-core/src/cup/server.rs#CupServer::start`) — **[MỘT PHẦN]**: tắt mặc định, chỉ mở khi đặt `LIVA_CUP_ENABLE`;
  2. cầu nối trên cốc (`crates/liva-cup-bridge/src/lib.rs#BridgeServer::start`) — **[OK]** (xem [10-liva-cup-bridge.md](./10-liva-cup-bridge.md));
  3. bộ giả lập kiểm thử (`crates/liva-body-sim/src/server.rs#SimServer::bind_tls`, `crates/liva-body-sim/src/client.rs#SimClient::connect_tls_pinned`) — **[OK]**.
- **Phụ thuộc mật mã gọn và thuần Rust:** `rustls 0.23.46` (`default-features = false`, chỉ bật `ring` + `std`), `rcgen 0.14` (`crypto`, `ring`, `zeroize`), `spake2 0.4`, `hmac 0.13`, `sha2`, `subtle 2`, `zeroize 1` (`crates/liva-body-link/Cargo.toml:8-22`), kèm `[dev-dependencies]` `proptest 1` (`MIT OR Apache-2.0`) cho bộ kiểm thử fuzz codec.
- **Tương thích biên mã phía web:** bộ mã hoá TypeScript tại `liva-ui/src/cup/bodyLinkCodec.ts` bám cùng 18 opcode (từ M38 có `0x22 MIC_STATUS`) và bộ test vector dùng chung trong `crates/liva-body-link/testdata/`.

## 2. Khung nhị phân 12 byte và 18 loại khung (Body Link v1)

Mọi gói trên dây dẫn dùng đầu khung cố định **12 byte Little-Endian** (`crates/liva-body-link/src/frame.rs#HEADER_BYTES`, `crates/liva-body-link/src/frame.rs#RawFrame::encode`, `crates/liva-body-link/src/frame.rs#RawFrame::decode`):

```
Byte 0       : version (u8, bắt buộc = PROTOCOL_VERSION_MAJOR = 1)
Byte 1       : frame_type (u8, thuộc FrameType::ALL — 18 opcode)
Byte 2..4    : flags (u16 LE, bắt buộc = 0 ở v1)
Byte 4..8    : seq_id (u32 LE)
Byte 8..12   : payload_len (u32 LE, <= frame_type.max_payload_bytes() <= MAX_PAYLOAD_BYTES)
Byte 12..    : payload (payload_len byte)
```

- Các hằng số dây dẫn chính (`crates/liva-body-link/src/frame.rs:7-22`): `PROTOCOL_VERSION_MAJOR = 1`, `PROTOCOL_VERSION_MINOR = 0`, `DEFAULT_PORT = 9443`, `DEFAULT_LOCAL_BRIDGE_PORT = 9444`, `DEFAULT_HEARTBEAT_INTERVAL_MS = 10_000`, `DEFAULT_PAIR_TTL_SECS = 120`, `MAX_PAIR_ATTEMPTS = 1`, `MAX_PAYLOAD_BYTES = 262_144` (256 KiB), `MAX_MIC_IN_PAYLOAD_BYTES = 65_536`, `MAX_SPEAKER_OUT_PAYLOAD_BYTES = 131_072`, `ALPN_PROTOCOL = b"liva-body-link/1"`.
- Mã `0x05` cố ý không nằm trong `FrameType` (`crates/liva-body-link/src/frame.rs:25-27`) để giữ chỗ tương ứng `OP_WAKE_PROBE` của lõi và bị từ chối bằng `CodecError::UnknownOpcode(0x05)`.

| Nhóm | Mã (`FrameType`) | Tên (`as_str`) | Kiểu payload (`message.rs`) | Trần payload (`max_payload_bytes`) |
|---|---|---|---|---|
| Âm thanh & đồng bộ | `0x01` | `MIC_IN` | `MicIn` (nhị phân: `u64` timestamp_ms + PCM `i16` mono) | `65_536` B |
| Âm thanh & đồng bộ | `0x02` | `SPEAKER_OUT` | `SpeakerOut` (nhị phân: `turn_epoch`, `chunk_seq`, `sample_rate`, PCM `i16`) | `131_072` B |
| Âm thanh & đồng bộ | `0x03` | `FLUSH` | `Flush` (nhị phân 5 B: `min_turn_epoch: u32`, `reason: FlushReason`) | `5` B |
| Âm thanh & đồng bộ | `0x04` | `ACK_PLAYING` | `AckPlaying` (nhị phân 8 B: `turn_epoch: u32`, `played_seq_id: u32`) | `8` B |
| Âm thanh & đồng bộ | `0x06` | `VISEME` | `Viseme` (JSON: `turn_epoch`, `base_seq_id`, danh sách `VisemeCue` / `VisemeKind`) | `262_144` B |
| Phiên & sống | `0x10` | `HELLO` | `Hello` (JSON: phiên bản, `device_id`, `auth_token`, `capabilities`) | `262_144` B |
| Phiên & sống | `0x11` | `HELLO_ACK` | `HelloAck` (JSON: `accepted`, `session_id`, `capabilities`, `heartbeat_interval_ms`) | `262_144` B |
| Phiên & sống | `0x12` | `PING` | `HeartbeatPacket` (nhị phân 16 B) | `16` B |
| Phiên & sống | `0x13` | `PONG` | `HeartbeatPacket` (nhị phân 16 B) | `16` B |
| Phiên & sống | `0x14` | `ERROR` | `ErrorPayload` (JSON: `code: ErrorCode`, `message`) | `262_144` B |
| Ghép đôi | `0x15` | `PAIR_START` | `PairStart` (JSON: `device_name`, thông điệp SPAKE2 khách) | `262_144` B |
| Ghép đôi | `0x16` | `PAIR_CHALLENGE` | `PairChallenge` (JSON: thông điệp SPAKE2 chủ + nonce) | `262_144` B |
| Ghép đôi | `0x17` | `PAIR_CONFIRM` | `PairConfirm` (JSON: HMAC xác nhận khoá chung) | `262_144` B |
| Ghép đôi | `0x18` | `PAIR_RESULT` | `PairResult` (JSON: `accepted`, `device_id`, `device_token`, `pinned_cert_sha256`, `server_confirm` là HMAC máy chủ) | `262_144` B |
| Trạng thái | `0x20` | `STATE` | `StatePayload` (JSON: `BrainState`, `turn_epoch`, `detail`) | `262_144` B |
| Trạng thái | `0x21` | `PRESENCE` | `PresencePayload` (JSON: `PresenceState`, `PresenceSource`, `confidence`) | `262_144` B |
| Trạng thái | `0x22` | `MIC_STATUS` | `MicStatusPayload` (JSON: `mic_muted`, `seq` ≥ 1, bỏ qua trường lạ; chỉ chiều Cốc → LIVA, chỉ gửi khi cả hai phía quảng bá khả năng `mic_status_v1` = `CAPABILITY_MIC_STATUS` trong `HELLO`/`HELLO_ACK`, M38) | `262_144` B |
| Mở rộng | `0x30` | `MCP_MESSAGE` | `McpMessage` (JSON-RPC 2.0 bọc trong đường truyền Body Link) | `262_144` B |

Hàm đóng/mở cấp cao: `crates/liva-body-link/src/message.rs#encode_envelope`, `crates/liva-body-link/src/message.rs#decode_envelope`, kiểm tra `device_id` (`crates/liva-body-link/src/message.rs#MAX_DEVICE_ID_LEN` = 64 byte, `crates/liva-body-link/src/message.rs#validate_device_id` chặn rỗng, quá dài và ký tự điều khiển; `fmt::Debug` của `Hello` và `PairResult` che `[REDACTED]` cho token), và chuyển đổi PCM `crates/liva-body-link/src/message.rs#pcm_i16_to_f32` / `crates/liva-body-link/src/message.rs#pcm_f32_to_i16`. **[OK]**

## 3. TLS 1.3 mTLS và ghép đôi SPAKE2

### 3.1. TLS 1.3 & ghim vân tay (`tls.rs`)

- Mỗi bên tự sinh cặp khoá Ed25519 / chứng chỉ X.509 tự ký qua `crates/liva-body-link/src/tls.rs#SelfSignedIdentity::generate` (`IdentityRole::Server` hoặc `IdentityRole::Client`), tái nạp từ DER bằng `SelfSignedIdentity::from_der` (bọc `Zeroizing` cho khoá PKCS#8 ngay khi vào hàm và truy cập không sao chép qua `crates/liva-body-link/src/tls.rs#SelfSignedIdentity::private_key_pkcs8_der_bytes`).
- Cấu hình TLS (`crates/liva-body-link/src/tls.rs#build_server_config`, `crates/liva-body-link/src/tls.rs#build_client_config`) ép **chỉ TLS 1.3**, ALPN `b"liva-body-link/1"`, SNI cố định `BODY_LINK_SNI = "liva.body-link.local"`, và so vân tay SHA-256 ở thời gian hằng (`crates/liva-body-link/src/tls.rs#ct_eq_32`):
  - `ServerCertPolicy`: `Pinned(CertFingerprint)` (ghim vân tay chứng chỉ máy chủ).
  - `ClientCertPolicy`: yêu cầu chứng chỉ khách (mTLS) khớp danh sách vân tay đã ghép, hoặc chấp nhận tạm trong cửa sổ ghép đôi để ràng buộc vào bản ghi SPAKE2 (`extract_peer_fingerprint`).
- Chế độ TCP không TLS chỉ được phép trên loopback khi qua kiểm tra `crates/liva-body-link/src/transport.rs#validate_plaintext_loopback_addr` (từ chối mọi địa chỉ khác loopback). **[OK]**

### 3.2. Ghép đôi 6 chữ số SPAKE2 (`pairing.rs`)

1. Chủ dự án mở cửa sổ ghép đôi (`crates/liva-body-link/src/pairing.rs#PairingWindow::open`) sinh mã 6 chữ số (`generate_pairing_code`, `Zeroizing<String>`), hết hạn sau `DEFAULT_PAIR_TTL_SECS = 120` s, tối đa `MAX_PAIR_ATTEMPTS = 1` lần thử (`PairingWindow::claim_attempt` tự đóng cửa sổ ngay sau 1 lần dùng để chặn dò vét).
2. Chuỗi trao đổi 4 khung trên kênh TLS 1.3 đã ghim vân tay máy chủ (mã QR do `format_pairing_qr_uri` tạo):
   - Khách gọi `ClientPairingSession::start` → gửi `PAIR_START` (`0x15`);
   - Máy chủ gọi `ServerPairingSession::respond` (ràng buộc cả vân tay TLS chủ và khách) → trả `PAIR_CHALLENGE` (`0x16`);
   - Khách gọi `ClientPairingSession::handle_challenge` → gửi `PAIR_CONFIRM` (`0x17`);
   - Máy chủ gọi `ServerPairingSession::verify_confirm` → cấp `device_token` (`generate_device_token`, lưu băm SHA-256 `hash_auth_token` / kiểm hằng thời gian `verify_auth_token`) và trả `PAIR_RESULT` (`0x18`); khách xác minh chữ ký máy chủ bằng `ClientPairingSession::verify_result`. **[OK]**
3. `device_id` được kiểm ở cả hai đầu ghép đôi (`ClientPairingSession::start`, `ServerPairingSession::respond`) và lúc kiểm khung `HELLO`, `PAIR_START`, `PAIR_RESULT`, cùng một hàm `crates/liva-body-link/src/message.rs#validate_device_id`: không rỗng, tối đa `MAX_DEVICE_ID_LEN` = 64 byte, không chứa ký tự điều khiển. Sai thì ghép đôi trả `PairingError::InvalidMessage`, còn giải mã khung trả `CodecError::InvalidPayload`. **[OK]**
4. Bí mật không lộ qua `Debug`: `Hello` che `auth_token`, `PairResult` và `PairedCredentials` che `device_token`, `PairingWindow` che mã ghép đôi (đều in `[REDACTED]`). Hai giá trị xác nhận HMAC của phiên ghép đôi và byte khoá riêng PKCS#8 của `SelfSignedIdentity` nằm trong `Zeroizing` (xoá khi giải phóng); `SelfSignedIdentity::private_key_pkcs8_der_bytes` trả tham chiếu tới byte đó, không nhân bản. **[OK]**

## 4. Ranh giới trait hệ điều hành (`platform.rs`)

`crates/liva-body-link/src/platform.rs` khai báo 3 trait để phần lõi giữ sạch khỏi phụ thuộc nền tảng:

- `crates/liva-body-link/src/platform.rs#KeyStore`: lưu/đọc/xoá bí mật thiết bị;
- `crates/liva-body-link/src/platform.rs#FirewallGuard`: mở/đóng luật tường lửa cổng Body Link;
- `crates/liva-body-link/src/platform.rs#SleepInhibitor`: giữ máy không ngủ khi đang phục vụ cốc.

Bản cài đặt sẵn trong crate chỉ là `UnsupportedPlatform` (`crates/liva-body-link/src/platform.rs:30`) trả `PlatformError::Unsupported` (**[MỘT PHẦN]**: triển khai cụ thể nằm ở lớp ứng dụng như `liva-native-core/src/cup/store.rs` hoặc `liva-cup-bridge/src/store.rs`).

## 5. Bộ giả lập `liva-body-sim` (`liva-sim`)

`crates/liva-body-sim` cung cấp binary `liva-sim` (`crates/liva-body-sim/src/main.rs:15-52`) cùng thư viện `SimServer` (`crates/liva-body-sim/src/server.rs#SimServer::bind_plaintext_loopback`, `crates/liva-body-sim/src/server.rs#SimServer::bind_tls`) và `SimClient` (`crates/liva-body-sim/src/client.rs#SimClient::connect_tls_pinned`) để chạy thử luồng ghép đôi, phát WAV mẫu + viseme, `FLUSH`, `PRESENCE` và gọi MCP trên máy phát triển.

| Cờ dòng lệnh `liva-sim` | Mặc định | Tác dụng (`crates/liva-body-sim/src/main.rs:21-51`) |
|---|---|---|
| `--bind <ADDR>` | `127.0.0.1:9443` | Địa chỉ lắng nghe |
| `--tls` | `false` | Bật TLS 1.3 mTLS + SPAKE2 (không dùng chung với `--insecure-loopback-dev`) |
| `--pair` | `false` | Tự mở cửa sổ ghép đôi 120 s khi bật `--tls` (không in mã PIN ra `info!` mặc định, `SEC-CUP-06`) |
| `--print-pin` | `false` | Cờ opt-in in `[DEV-SIM-ONLY] pairing_code=... qr_uri=...` ra `stderr` khi dùng cùng `--tls --pair` (`SEC-CUP-06`) |
| `--insecure-loopback-dev` | `false` | Chạy TCP thuần chỉ trên loopback để phát triển (`QD-BODYLINK` Q5) |
| `--token <STR>` | `dev-sim-token` | Token xác thực phát triển cho chế độ `--insecure-loopback-dev` |
| `--wav <PATH>` | *(nhúng sẵn)* | Tệp WAV PCM16 mono thay cho mẫu `testdata/sample_reply.wav` |
| `--visemes <PATH>` | *(nhúng sẵn)* | Tệp JSON viseme đi kèm `--wav` |
| `--pace-ms <MS>` | `100` | Nhịp phát mỗi khung loa 100 ms |

## 6. Kiểm thử có sẵn

- **`crates/liva-body-link/tests/fixtures.rs`:** đối chiếu toàn bộ 18 fixture hợp lệ (`valid_*.bin`/`.json`, gồm `valid_mic_status` từ M38) và 9 fixture sai định dạng (`invalid_version`, `invalid_flags`, `invalid_opcode`, `invalid_reserved_opcode_0x05`, `invalid_length_over_max`, `invalid_odd_pcm_length`, `invalid_flush_length`, `invalid_truncated_header`, `invalid_truncated_payload`) trong `crates/liva-body-link/testdata/`. **[OK]**
- **Unit test nội bộ** trong `frame.rs`, `message.rs`, `pairing.rs`, `tls.rs`, `transport.rs` (kiểm mã hoá/giải mã, vòng đời SPAKE2, từ chối mã sai/hết hạn, che bí mật trong `Debug`, từ chối `device_id` quá dài, ghim vân tay TLS, chặn địa chỉ không phải loopback). Từ M27 có thêm `crates/liva-body-link/src/message.rs#hello_and_pair_result_debug_redact_tokens`, `crates/liva-body-link/src/message.rs#device_id_length_boundary_enforced`, `crates/liva-body-link/src/pairing.rs#pairing_window_and_credentials_debug_redact_secrets` và `crates/liva-body-link/src/pairing.rs#pairing_rejects_oversized_device_id`. **[OK]**
- **`crates/liva-body-link/tests/proptest_codec.rs`** (C45, dev-dependency `proptest`): 9 test thuộc tính. Gồm: round-trip 17 loại khung, kể cả luồng byte bị cắt thành mảnh tuỳ ý (bộ sinh `arb_body_link_message` viết trước M38 nên chưa sinh `MIC_STATUS`); byte ngẫu nhiên, khung cắt cụt, `payload_len` khai gian tới `u32::MAX`, phiên bản/opcode/cờ sai và payload ngẫu nhiên dưới header hợp lệ đều không `panic!`, không cấp phát theo độ dài bên gửi khai, giữ nguyên buffer khi khung chưa đủ byte; chuyển đổi PCM an toàn với mọi giá trị; và biên `max`/`max + 1` của mọi opcode trong `FrameType::ALL` (18 từ M38) ở hai chiều `encode`/`decode`. Bản TypeScript tương ứng là `liva-ui/tests/cup/bodyLinkFuzz.test.ts` (seed cố định). **[OK]**
- **`crates/liva-body-sim/tests/e2e.rs`** và **`crates/liva-body-sim/tests/e2e_tls_pairing.rs`:** kiểm vòng đầy đủ `SimClient` ↔ `SimServer` ở cả chế độ loopback dev và TLS 1.3 mTLS + SPAKE2. **[OK]**
- CI chạy qua job `Body Link & Cup Bridge` trên 3 hệ điều hành (Ubuntu, Windows, macOS).

## 7. Giới hạn còn lại

- `crates/liva-body-link/src/platform.rs` chỉ cung cấp `UnsupportedPlatform`; chưa có cài đặt `FirewallGuard` / `SleepInhibitor` mặc định trong crate này (**[MỘT PHẦN]**).
- Giao thức hiện ghim `PROTOCOL_VERSION_MAJOR = 1`, `PROTOCOL_VERSION_MINOR = 0`; mọi trường mở rộng đi qua cơ chế thương lượng `capabilities` trong `HELLO`/`HELLO_ACK` và opcode mới trên cùng v1. Trạng thái tắt mic phần cứng gửi ngược lên lõi đã đi đúng đường này ở M38 (`mic_status_v1` + `0x22 MIC_STATUS`); lõi chỉ hiển thị trạng thái đó, không có lệnh nào điều khiển ngược mic của cốc.
- Máy chủ Body Link trong lõi (`liva-native-core/src/cup/server.rs`) vẫn tắt mặc định (`LIVA_CUP_ENABLE` chưa bật) và mặc định bind `127.0.0.1:9443`.

## Liên quan

- [Crate liva-cup-bridge](./10-liva-cup-bridge.md) — cầu nối chạy trên Raspberry Pi kết nối `cup.html` với Body Link v1
- [Đặc tả giao thức Body Link v1](../04-ke-hoach/10-body-link-spec.md)
- [Tổng quan kiến trúc](../01-kien-truc/01-tong-quan-va-tam-nhin.md)
- [Hướng dẫn người dùng Cốc Lyra](../03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md)
