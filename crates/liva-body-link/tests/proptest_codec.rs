#![forbid(unsafe_code)]
//! C45 (`BODYLINK-FUZZ`): Property-based & fuzz tests cho bộ mã hoá/giải mã Body Link v1.
//!
//! Ba nhóm tính chất bảo mật và bền vững bắt buộc:
//! 1. **Round-trip đủ 17 loại khung** (`MIC_IN` .. `MCP_MESSAGE`) kể cả khi luồng byte bị
//!    cắt ghép thành các mảnh nhỏ tuỳ ý.
//! 2. **Đầu vào đối nghịch (fuzz):** byte ngẫu nhiên, khung cắt cụt, `payload_len` khai gian
//!    (lên tới `u32::MAX` = 4 GiB), phiên bản sai, cờ khác 0, opcode lạ (kể cả `0x05`),
//!    payload ngẫu nhiên dưới header hợp lệ — tuyệt đối không `panic!`, không cấp phát
//!    theo độ dài do bên gửi khai, và giữ nguyên buffer khi khung chưa đủ byte.
//! 3. **Giới hạn kích thước khung:** kiểm sát biên `max` và `max + 1` trên toàn bộ 17 opcode
//!    ở cả chiều `encode` lẫn `decode`.

use bytes::{BufMut, Bytes, BytesMut};
use liva_body_link::{
    AckPlaying, BodyLinkMessage, BrainState, CodecError, ErrorCode, ErrorPayload, Flush,
    FlushReason, FrameType, HEADER_BYTES, HeartbeatPacket, Hello, HelloAck,
    MAX_MIC_IN_PAYLOAD_BYTES, MAX_PAYLOAD_BYTES, MAX_SPEAKER_OUT_PAYLOAD_BYTES, McpMessage, MicIn,
    PROTOCOL_VERSION_MAJOR, PairChallenge, PairConfirm, PairResult, PairStart, PresencePayload,
    PresenceSource, PresenceState, RawFrame, SpeakerOut, StatePayload, Viseme, VisemeCue,
    VisemeKind, decode_envelope, encode_envelope, pcm_f32_to_i16, pcm_i16_to_f32,
};
use proptest::prelude::*;
use serde_json::{Map, Value, json};

// ── Bộ sinh chiến lược (strategies) cho 17 loại khung hợp lệ ─────────────────

fn arb_printable_non_empty(max_len: usize) -> impl Strategy<Value = String> {
    // Ký tự in được không phải ký tự điều khiển (tương thích cả N5 của PR #81: <= 64 byte, không control char).
    prop::collection::vec(prop::char::range('!', '~'), 1..=max_len)
        .prop_map(|chars| chars.into_iter().collect())
}

fn arb_utf8_text(max_len: usize) -> impl Strategy<Value = String> {
    let pool = prop_oneof![
        prop::char::range(' ', '~'),
        Just('ă'),
        Just('â'),
        Just('đ'),
        Just('ê'),
        Just('ô'),
        Just('ơ'),
        Just('ư'),
        Just('ớ'),
        Just('ệ'),
    ];
    prop::collection::vec(pool, 0..=max_len).prop_map(|chars| chars.into_iter().collect())
}

fn arb_hex_string(bytes_len: impl Strategy<Value = usize>) -> impl Strategy<Value = String> {
    bytes_len
        .prop_flat_map(|n| prop::collection::vec(any::<u8>(), n..=n))
        .prop_map(hex::encode)
}

fn arb_hex_exact(bytes_len: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(any::<u8>(), bytes_len..=bytes_len).prop_map(hex::encode)
}

fn arb_frame_type() -> impl Strategy<Value = FrameType> {
    prop::sample::select(FrameType::ALL.to_vec())
}

fn arb_flush_reason() -> impl Strategy<Value = FlushReason> {
    prop_oneof![
        Just(FlushReason::BargeIn),
        Just(FlushReason::UserStop),
        Just(FlushReason::TurnSuperseded),
        Just(FlushReason::Error),
    ]
}

fn arb_viseme_kind() -> impl Strategy<Value = VisemeKind> {
    prop_oneof![
        Just(VisemeKind::Aa),
        Just(VisemeKind::Ee),
        Just(VisemeKind::Ih),
        Just(VisemeKind::Oh),
        Just(VisemeKind::Ou),
        Just(VisemeKind::Nil),
    ]
}

fn arb_error_code() -> impl Strategy<Value = ErrorCode> {
    prop_oneof![
        Just(ErrorCode::ErrUnsupportedVersion),
        Just(ErrorCode::ErrInvalidFrame),
        Just(ErrorCode::ErrHandshakeRequired),
        Just(ErrorCode::ErrUnauthorized),
        Just(ErrorCode::ErrPairDisabled),
        Just(ErrorCode::ErrPairInvalid),
        Just(ErrorCode::ErrPairLocked),
        Just(ErrorCode::ErrDeviceBusy),
        Just(ErrorCode::ErrSessionSuperseded),
        Just(ErrorCode::ErrHeartbeatTimeout),
        Just(ErrorCode::ErrBackpressure),
        Just(ErrorCode::ErrInternal),
    ]
}

fn arb_brain_state() -> impl Strategy<Value = BrainState> {
    prop_oneof![
        Just(BrainState::Idle),
        Just(BrainState::Listening),
        Just(BrainState::Thinking),
        Just(BrainState::Speaking),
        Just(BrainState::Interrupted),
    ]
}

fn arb_presence_state() -> impl Strategy<Value = PresenceState> {
    prop_oneof![Just(PresenceState::Present), Just(PresenceState::Away)]
}

fn arb_presence_source() -> impl Strategy<Value = PresenceSource> {
    prop_oneof![
        Just(PresenceSource::Mmwave),
        Just(PresenceSource::Pir),
        Just(PresenceSource::Vision),
        Just(PresenceSource::Manual),
    ]
}

fn arb_viseme() -> impl Strategy<Value = Viseme> {
    (
        any::<u32>(),
        any::<u32>(),
        arb_viseme_kind(),
        prop::collection::vec((arb_viseme_kind(), 1u64..=5_000u64), 0..=24),
    )
        .prop_map(|(turn_epoch, base_seq_id, first_kind, deltas)| {
            let mut visemes = Vec::with_capacity(1 + deltas.len());
            visemes.push(VisemeCue {
                v: first_kind,
                t_ms: 0,
            });
            let mut cur_t = 0u64;
            for (kind, step) in deltas {
                cur_t = cur_t.saturating_add(step);
                visemes.push(VisemeCue {
                    v: kind,
                    t_ms: cur_t,
                });
            }
            Viseme {
                turn_epoch,
                base_seq_id,
                visemes,
            }
        })
}

fn arb_mcp_message() -> impl Strategy<Value = McpMessage> {
    (
        arb_printable_non_empty(24),
        any::<u32>(),
        arb_utf8_text(32),
        any::<bool>(),
    )
        .prop_map(|(method, id, note, flag)| {
            let mut obj = Map::new();
            obj.insert("jsonrpc".to_string(), Value::String("2.0".to_string()));
            obj.insert("id".to_string(), json!(id));
            obj.insert("method".to_string(), Value::String(method));
            obj.insert(
                "params".to_string(),
                json!({ "note": note, "enabled": flag }),
            );
            McpMessage {
                payload: Value::Object(obj),
            }
        })
}

fn arb_body_link_message() -> impl Strategy<Value = BodyLinkMessage> {
    prop_oneof![
        // 0x01 MIC_IN
        (any::<u64>(), prop::collection::vec(any::<i16>(), 1..=640)).prop_map(
            |(timestamp_ms, samples)| BodyLinkMessage::MicIn(MicIn {
                timestamp_ms,
                samples,
            })
        ),
        // 0x02 SPEAKER_OUT
        (
            any::<u32>(),
            any::<u32>(),
            1u32..=192_000u32,
            prop::collection::vec(any::<i16>(), 1..=960),
        )
            .prop_map(|(turn_epoch, chunk_seq, sample_rate, samples)| {
                BodyLinkMessage::SpeakerOut(SpeakerOut {
                    turn_epoch,
                    chunk_seq,
                    sample_rate,
                    samples,
                })
            }),
        // 0x03 FLUSH
        (any::<u32>(), arb_flush_reason()).prop_map(|(min_turn_epoch, reason)| {
            BodyLinkMessage::Flush(Flush {
                min_turn_epoch,
                reason,
            })
        }),
        // 0x04 ACK_PLAYING
        (any::<u32>(), any::<u32>()).prop_map(|(turn_epoch, played_seq_id)| {
            BodyLinkMessage::AckPlaying(AckPlaying {
                turn_epoch,
                played_seq_id,
            })
        }),
        // 0x06 VISEME
        arb_viseme().prop_map(BodyLinkMessage::Viseme),
        // 0x10 HELLO
        (
            any::<u16>(),
            arb_printable_non_empty(48),
            arb_utf8_text(48),
            arb_utf8_text(64),
            prop::collection::vec(arb_printable_non_empty(20), 0..=6),
        )
            .prop_map(
                |(protocol_minor, device_id, device_name, auth_token, capabilities)| {
                    BodyLinkMessage::Hello(Hello {
                        protocol_major: PROTOCOL_VERSION_MAJOR,
                        protocol_minor,
                        device_id,
                        device_name,
                        auth_token,
                        capabilities,
                    })
                }
            ),
        // 0x11 HELLO_ACK
        (
            any::<u16>(),
            arb_printable_non_empty(32),
            1u64..=3_600_000u64,
            1u32..=(MAX_PAYLOAD_BYTES as u32),
            prop::collection::vec(arb_printable_non_empty(20), 0..=6),
        )
            .prop_map(
                |(
                    protocol_minor,
                    server_id,
                    heartbeat_interval_ms,
                    max_payload_bytes,
                    capabilities,
                )| {
                    BodyLinkMessage::HelloAck(HelloAck {
                        protocol_major: PROTOCOL_VERSION_MAJOR,
                        protocol_minor,
                        server_id,
                        heartbeat_interval_ms,
                        max_payload_bytes,
                        capabilities,
                    })
                }
            ),
        // 0x12 PING
        (any::<u64>(), any::<u64>()).prop_map(|(nonce, timestamp_ms)| {
            BodyLinkMessage::Ping(HeartbeatPacket {
                nonce,
                timestamp_ms,
            })
        }),
        // 0x13 PONG
        (any::<u64>(), any::<u64>()).prop_map(|(nonce, timestamp_ms)| {
            BodyLinkMessage::Pong(HeartbeatPacket {
                nonce,
                timestamp_ms,
            })
        }),
        // 0x14 ERROR
        (
            arb_error_code(),
            arb_utf8_text(80),
            any::<bool>(),
            prop::option::of(any::<u32>()),
        )
            .prop_map(|(code, message, fatal, ref_seq_id)| {
                BodyLinkMessage::Error(ErrorPayload {
                    code,
                    message,
                    fatal,
                    ref_seq_id,
                })
            }),
        // 0x15 PAIR_START
        (
            arb_printable_non_empty(48),
            arb_utf8_text(48),
            arb_hex_string(1usize..=64usize),
        )
            .prop_map(|(device_id, device_name, spake_msg_a)| {
                BodyLinkMessage::PairStart(PairStart {
                    protocol_major: PROTOCOL_VERSION_MAJOR,
                    device_id,
                    device_name,
                    spake_msg_a,
                })
            }),
        // 0x16 PAIR_CHALLENGE
        arb_hex_string(1usize..=64usize)
            .prop_map(|spake_msg_b| BodyLinkMessage::PairChallenge(PairChallenge { spake_msg_b })),
        // 0x17 PAIR_CONFIRM
        arb_hex_exact(32).prop_map(|client_confirm| BodyLinkMessage::PairConfirm(PairConfirm {
            client_confirm
        })),
        // 0x18 PAIR_RESULT
        (
            any::<bool>(),
            arb_printable_non_empty(48),
            arb_hex_exact(32),
            arb_hex_exact(32),
            arb_hex_exact(32),
        )
            .prop_map(
                |(accepted, device_id, device_token, pinned_cert_sha256, server_confirm)| {
                    BodyLinkMessage::PairResult(PairResult {
                        accepted,
                        device_id: if accepted { device_id } else { String::new() },
                        device_token: if accepted {
                            device_token
                        } else {
                            String::new()
                        },
                        pinned_cert_sha256,
                        server_confirm,
                    })
                }
            ),
        // 0x20 STATE
        (
            arb_brain_state(),
            any::<u32>(),
            prop::option::of(arb_utf8_text(48)),
        )
            .prop_map(|(state, turn_epoch, detail)| {
                BodyLinkMessage::State(StatePayload {
                    state,
                    turn_epoch,
                    detail,
                })
            }),
        // 0x21 PRESENCE
        (
            arb_presence_state(),
            arb_presence_source(),
            prop::option::of((0u16..=1000u16).prop_map(|n| f32::from(n) / 1000.0)),
            any::<u64>(),
        )
            .prop_map(|(state, source, confidence, timestamp_ms)| {
                BodyLinkMessage::Presence(PresencePayload {
                    state,
                    source,
                    confidence,
                    timestamp_ms,
                })
            }),
        // 0x30 MCP_MESSAGE
        arb_mcp_message().prop_map(BodyLinkMessage::McpMessage),
    ]
}

fn build_header(version: u8, opcode: u8, flags: u16, seq_id: u32, payload_len: u32) -> BytesMut {
    let mut buf = BytesMut::with_capacity(HEADER_BYTES);
    buf.put_u8(version);
    buf.put_u8(opcode);
    buf.put_u16_le(flags);
    buf.put_u32_le(seq_id);
    buf.put_u32_le(payload_len);
    buf
}

// ── Nhóm 1: Round-trip đủ 17 loại khung & cắt ghép luồng byte ────────────────

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn roundtrip_all_17_message_variants(
        seq_id in any::<u32>(),
        msg in arb_body_link_message(),
    ) {
        let wire = encode_envelope(seq_id, &msg).expect("thông điệp hợp lệ phải mã hoá thành công");
        prop_assert!(wire.len() >= HEADER_BYTES);
        prop_assert_eq!(wire[0], PROTOCOL_VERSION_MAJOR);
        prop_assert_eq!(wire[1], msg.frame_type() as u8);
        prop_assert_eq!(u16::from_le_bytes([wire[2], wire[3]]), 0);
        prop_assert_eq!(u32::from_le_bytes([wire[4], wire[5], wire[6], wire[7]]), seq_id);
        let declared_len = u32::from_le_bytes([wire[8], wire[9], wire[10], wire[11]]) as usize;
        prop_assert_eq!(declared_len + HEADER_BYTES, wire.len());
        prop_assert!(declared_len <= msg.frame_type().max_payload_bytes());

        let mut buf = BytesMut::from(&wire[..]);
        let decoded = decode_envelope(&mut buf)
            .expect("khung vừa mã hoá phải giải mã thành công")
            .expect("đủ byte phải trả Some(Envelope)");
        prop_assert_eq!(decoded.seq_id, seq_id);
        prop_assert_eq!(decoded.message, msg);
        prop_assert!(buf.is_empty(), "giải mã xong phải tiêu thụ đúng độ dài khung");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn roundtrip_concatenated_stream_arbitrary_splits(
        items in prop::collection::vec((any::<u32>(), arb_body_link_message()), 1..=5),
        chunk_sizes in prop::collection::vec(1usize..=29usize, 1..=16),
    ) {
        let mut full_wire = BytesMut::new();
        for (seq_id, msg) in &items {
            let encoded = encode_envelope(*seq_id, msg).expect("mã hoá từng khung trong luồng");
            full_wire.extend_from_slice(&encoded);
        }

        let mut rx_buf = BytesMut::new();
        let mut decoded = Vec::new();
        let mut offset = 0usize;
        let mut step = 0usize;
        while offset < full_wire.len() {
            let take = chunk_sizes[step % chunk_sizes.len()].min(full_wire.len() - offset);
            rx_buf.extend_from_slice(&full_wire[offset..offset + take]);
            offset += take;
            step += 1;

            loop {
                let snapshot = rx_buf.clone();
                match decode_envelope(&mut rx_buf) {
                    Ok(Some(env)) => decoded.push(env),
                    Ok(None) => {
                        prop_assert_eq!(&rx_buf[..], &snapshot[..], "Ok(None) không được ăn bớt buffer");
                        break;
                    }
                    Err(e) => {
                        prop_assert!(false, "luồng hợp lệ bị cắt mảnh không được trả lỗi: {e}");
                    }
                }
            }
        }

        prop_assert!(rx_buf.is_empty());
        prop_assert_eq!(decoded.len(), items.len());
        for (got, (exp_seq, exp_msg)) in decoded.iter().zip(items.iter()) {
            prop_assert_eq!(got.seq_id, *exp_seq);
            prop_assert_eq!(&got.message, exp_msg);
        }
    }
}

// ── Nhóm 2: Fuzz đầu vào đối nghịch — không panic, không cấp phát theo length gian ──

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn fuzz_arbitrary_bytes_never_panic_and_preserve_on_incomplete(
        raw in prop::collection::vec(any::<u8>(), 0..=1024),
    ) {
        let mut raw_buf = BytesMut::from(&raw[..]);
        let res_raw = RawFrame::decode(&mut raw_buf);
        if matches!(res_raw, Ok(None)) {
            prop_assert_eq!(&raw_buf[..], &raw[..]);
        }

        let mut env_buf = BytesMut::from(&raw[..]);
        let res_env = decode_envelope(&mut env_buf);
        if matches!(res_env, Ok(None)) {
            prop_assert_eq!(&env_buf[..], &raw[..]);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Header hợp lệ nhưng `payload_len` khai vượt trần (tới `u32::MAX` = 4 GiB) chỉ kèm
    /// vài chục byte dữ liệu: bộ đọc PHẢI trả `Err(PayloadTooLarge)` ngay lập tức, không
    /// đợi thêm byte (`Ok(None)`), không cấp phát theo `payload_len`, không `panic!`.
    #[test]
    fn fuzz_forged_oversized_length_rejects_immediately_without_allocation(
        ft in arb_frame_type(),
        seq_id in any::<u32>(),
        extra in prop_oneof![
            Just(1u32),
            1u32..=1024u32,
            (MAX_PAYLOAD_BYTES as u32 + 1)..=u32::MAX,
        ],
        trailing in prop::collection::vec(any::<u8>(), 0..=64),
    ) {
        let max_for_type = ft.max_payload_bytes() as u32;
        let forged_len = max_for_type.saturating_add(extra.max(1));
        prop_assume!(forged_len > max_for_type);

        let mut wire = build_header(PROTOCOL_VERSION_MAJOR, ft as u8, 0, seq_id, forged_len);
        wire.extend_from_slice(&trailing);
        let orig = wire.clone();

        let err_raw = RawFrame::decode(&mut wire).expect_err("payload_len vượt trần phải bị từ chối ngay");
        prop_assert!(
            matches!(err_raw, CodecError::PayloadTooLarge { .. }),
            "mong đợi PayloadTooLarge, nhận {err_raw:?}"
        );
        prop_assert_eq!(&wire[..], &orig[..], "từ chối header lỗi không được tiêu thụ buffer");

        let mut wire2 = orig.clone();
        let err_env = decode_envelope(&mut wire2).expect_err("decode_envelope phải từ chối length gian");
        prop_assert!(
            matches!(err_env, CodecError::PayloadTooLarge { .. }),
            "mong đợi PayloadTooLarge, nhận {err_env:?}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Mọi tiền tố cắt cụt (`0..wire.len()`) của một khung hợp lệ đều trả `Ok(None)` và
    /// giữ nguyên buffer byte-for-byte.
    #[test]
    fn fuzz_truncated_valid_frames_return_incomplete_and_keep_buffer(
        seq_id in any::<u32>(),
        msg in arb_body_link_message(),
        cut_ratio in 0usize..=1000usize,
    ) {
        let wire = encode_envelope(seq_id, &msg).expect("encode hợp lệ");
        let cut_len = (wire.len() - 1) * cut_ratio / 1000;
        prop_assert!(cut_len < wire.len());

        let mut buf = BytesMut::from(&wire[..cut_len]);
        let res = decode_envelope(&mut buf).expect("khung cắt cụt không được báo lỗi sớm");
        prop_assert!(res.is_none());
        prop_assert_eq!(&buf[..], &wire[..cut_len]);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Phiên bản != 1, opcode lạ (gồm `0x05`), và flags != 0 đều bị từ chối bằng đúng mã lỗi.
    #[test]
    fn fuzz_bad_version_unknown_opcode_and_nonzero_flags_always_error(
        bad_ver in any::<u8>().prop_filter("version != 1", |&v| v != PROTOCOL_VERSION_MAJOR),
        bad_op in any::<u8>().prop_filter("unknown opcode", |&op| FrameType::try_from(op).is_err()),
        bad_flags in 1u16..=u16::MAX,
        valid_ft in arb_frame_type(),
        seq_id in any::<u32>(),
        payload_len in 0u32..=16u32,
    ) {
        // 1. Bad version
        let mut b_ver = build_header(bad_ver, valid_ft as u8, 0, seq_id, payload_len);
        let e_ver = decode_envelope(&mut b_ver).expect_err("version lạ phải lỗi");
        prop_assert_eq!(e_ver, CodecError::UnsupportedVersion(bad_ver));

        // 2. Unknown opcode (bao gồm 0x05)
        let mut b_op = build_header(PROTOCOL_VERSION_MAJOR, bad_op, 0, seq_id, payload_len);
        let e_op = decode_envelope(&mut b_op).expect_err("opcode lạ phải lỗi");
        prop_assert_eq!(e_op, CodecError::UnknownOpcode(bad_op));

        // 3. Non-zero flags
        let mut b_flg = build_header(PROTOCOL_VERSION_MAJOR, valid_ft as u8, bad_flags, seq_id, payload_len);
        let e_flg = decode_envelope(&mut b_flg).expect_err("flags != 0 phải lỗi");
        prop_assert_eq!(e_flg, CodecError::NonZeroFlags(bad_flags));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Header hợp lệ cho bất kỳ opcode nào + payload ngẫu nhiên: không bao giờ `panic!`,
    /// và nếu tình cờ hợp lệ thì mã hoá lại vẫn thành công.
    #[test]
    fn fuzz_valid_header_with_arbitrary_payload_never_panics(
        ft in arb_frame_type(),
        seq_id in any::<u32>(),
        payload in prop::collection::vec(any::<u8>(), 0..=512),
    ) {
        let mut wire = build_header(PROTOCOL_VERSION_MAJOR, ft as u8, 0, seq_id, payload.len() as u32);
        wire.extend_from_slice(&payload);
        if let Ok(Some(env)) = decode_envelope(&mut wire) {
            prop_assert_eq!(env.seq_id, seq_id);
            prop_assert_eq!(env.message.frame_type(), ft);
            let reencoded = encode_envelope(env.seq_id, &env.message);
            prop_assert!(reencoded.is_ok(), "khung đã giải mã thành công phải mã hoá lại được");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Chuyển đổi PCM `i16 <-> f32` không bao giờ panic kể cả với NaN / Inf / biên `i16::MIN`.
    #[test]
    fn fuzz_pcm_conversions_safe_on_all_values(
        i16s in prop::collection::vec(any::<i16>(), 0..=256),
        f32s in prop::collection::vec(any::<f32>(), 0..=256),
    ) {
        let floats = pcm_i16_to_f32(&i16s);
        prop_assert_eq!(floats.len(), i16s.len());
        for &f in &floats {
            prop_assert!(f.is_finite() && (-1.0..=1.0).contains(&f));
        }
        let ints = pcm_f32_to_i16(&f32s);
        prop_assert_eq!(ints.len(), f32s.len());
    }
}

// ── Nhóm 3: Kiểm tra biên giới hạn kích thước khung cho toàn bộ 17 opcode ────

#[test]
fn frame_size_caps_enforced_for_all_17_opcodes_on_encode_and_decode() {
    for ft in FrameType::ALL {
        let max = ft.max_payload_bytes();
        assert!(
            max <= MAX_PAYLOAD_BYTES,
            "trần của {:?} ({max}) không được vượt MAX_PAYLOAD_BYTES",
            ft
        );

        // Đúng bằng trần `max`: RawFrame::encode và RawFrame::decode đều chấp nhận.
        let at_cap = RawFrame::new(ft, 42, Bytes::from(vec![0u8; max]));
        let wire = at_cap.encode().unwrap_or_else(|e| {
            panic!("RawFrame::encode tại đúng trần {max} cho {ft:?} bị lỗi: {e}")
        });
        let mut buf = BytesMut::from(&wire[..]);
        let decoded = RawFrame::decode(&mut buf)
            .unwrap_or_else(|e| {
                panic!("RawFrame::decode tại đúng trần {max} cho {ft:?} bị lỗi: {e}")
            })
            .expect("đủ byte tại đúng trần phải trả Some");
        assert_eq!(decoded.payload.len(), max);
        assert!(buf.is_empty());

        // Vượt trần đúng 1 byte (`max + 1`): encode và decode đều từ chối bằng PayloadTooLarge.
        let over_cap = RawFrame::new(ft, 42, Bytes::from(vec![0u8; max + 1]));
        assert!(
            matches!(
                over_cap.encode(),
                Err(CodecError::PayloadTooLarge { len, max: m, .. }) if len == max + 1 && m == max
            ),
            "RawFrame::encode({ft:?}, {}) phải trả PayloadTooLarge",
            max + 1
        );

        let mut header_over =
            build_header(PROTOCOL_VERSION_MAJOR, ft as u8, 0, 42, (max + 1) as u32);
        let err = RawFrame::decode(&mut header_over)
            .expect_err("RawFrame::decode vượt trần 1 byte phải từ chối ngay cả khi chưa có thân");
        assert!(
            matches!(err, CodecError::PayloadTooLarge { len, max: m, .. } if len == max + 1 && m == max),
            "RawFrame::decode({ft:?}, {}) trả sai lỗi: {err:?}",
            max + 1
        );
    }

    // Kiểm tra thêm biên mẫu PCM của MIC_IN & SPEAKER_OUT qua encode_envelope.
    let max_mic_samples = (MAX_MIC_IN_PAYLOAD_BYTES - 8) / 2;
    let ok_mic = BodyLinkMessage::MicIn(MicIn {
        timestamp_ms: 1,
        samples: vec![0; max_mic_samples],
    });
    assert!(encode_envelope(1, &ok_mic).is_ok());

    let over_mic = BodyLinkMessage::MicIn(MicIn {
        timestamp_ms: 1,
        samples: vec![0; max_mic_samples + 1],
    });
    assert!(matches!(
        encode_envelope(1, &over_mic),
        Err(CodecError::PayloadTooLarge { .. })
    ));

    let max_spk_samples = (MAX_SPEAKER_OUT_PAYLOAD_BYTES - 12) / 2;
    let ok_spk = BodyLinkMessage::SpeakerOut(SpeakerOut {
        turn_epoch: 1,
        chunk_seq: 1,
        sample_rate: 48_000,
        samples: vec![0; max_spk_samples],
    });
    assert!(encode_envelope(2, &ok_spk).is_ok());

    let over_spk = BodyLinkMessage::SpeakerOut(SpeakerOut {
        turn_epoch: 1,
        chunk_seq: 1,
        sample_rate: 48_000,
        samples: vec![0; max_spk_samples + 1],
    });
    assert!(matches!(
        encode_envelope(2, &over_spk),
        Err(CodecError::PayloadTooLarge { .. })
    ));

    // Kiểm riêng opcode bảo lưu 0x05 bị từ chối.
    let mut op05 = build_header(PROTOCOL_VERSION_MAJOR, 0x05, 0, 1, 0);
    assert_eq!(
        decode_envelope(&mut op05),
        Err(CodecError::UnknownOpcode(0x05))
    );
}
