//! Kiểm thử bộ khung mẫu cố định (`testdata/*.bin` + `testdata/*.json`).

use bytes::{BufMut, BytesMut};
use liva_body_link::{
    AckPlaying, BodyLinkMessage, BrainState, CodecError, ErrorCode, ErrorPayload, Flush,
    FlushReason, FrameType, HEADER_BYTES, HeartbeatPacket, Hello, HelloAck, MAX_PAYLOAD_BYTES,
    McpMessage, MicIn, MicStatusPayload, PairChallenge, PairConfirm, PairResult, PairStart,
    PresencePayload, PresenceSource, PresenceState, SpeakerOut, StatePayload, Viseme, VisemeCue,
    VisemeKind, decode_envelope, encode_envelope,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
struct ValidFixtureSpec {
    name: String,
    valid: bool,
    seq_id: u32,
    frame_type: String,
    message: BodyLinkMessage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExpectedDecodeOutcome {
    Incomplete,
    UnsupportedVersion,
    NonZeroFlags,
    UnknownOpcode,
    PayloadTooLarge,
    InvalidPayloadLength,
}

#[derive(Debug, Serialize, Deserialize)]
struct InvalidFixtureSpec {
    name: String,
    valid: bool,
    expected_error: ExpectedDecodeOutcome,
    preserve_buffer: bool,
    hex: String,
}

fn testdata_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata")
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn header_only(version: u8, op: u8, flags: u16, seq: u32, payload_len: u32) -> Vec<u8> {
    let mut b = BytesMut::with_capacity(HEADER_BYTES);
    b.put_u8(version);
    b.put_u8(op);
    b.put_u16_le(flags);
    b.put_u32_le(seq);
    b.put_u32_le(payload_len);
    b.to_vec()
}

fn valid_specs() -> Vec<ValidFixtureSpec> {
    vec![
        ValidFixtureSpec {
            name: "valid_mic_in".to_string(),
            valid: true,
            seq_id: 1,
            frame_type: "MIC_IN".to_string(),
            message: BodyLinkMessage::MicIn(MicIn {
                timestamp_ms: 1_764_590_400_020,
                samples: vec![0, 256, -256, 1024, -1024],
            }),
        },
        ValidFixtureSpec {
            name: "valid_speaker_out".to_string(),
            valid: true,
            seq_id: 2,
            frame_type: "SPEAKER_OUT".to_string(),
            message: BodyLinkMessage::SpeakerOut(SpeakerOut {
                turn_epoch: 7,
                chunk_seq: 0,
                sample_rate: 24_000,
                samples: vec![120, -120, 480, -480],
            }),
        },
        ValidFixtureSpec {
            name: "valid_flush".to_string(),
            valid: true,
            seq_id: 3,
            frame_type: "FLUSH".to_string(),
            message: BodyLinkMessage::Flush(Flush {
                min_turn_epoch: 8,
                reason: FlushReason::BargeIn,
            }),
        },
        ValidFixtureSpec {
            name: "valid_ack_playing".to_string(),
            valid: true,
            seq_id: 4,
            frame_type: "ACK_PLAYING".to_string(),
            message: BodyLinkMessage::AckPlaying(AckPlaying {
                turn_epoch: 7,
                played_seq_id: 0,
            }),
        },
        ValidFixtureSpec {
            name: "valid_viseme".to_string(),
            valid: true,
            seq_id: 5,
            frame_type: "VISEME".to_string(),
            message: BodyLinkMessage::Viseme(Viseme {
                turn_epoch: 7,
                base_seq_id: 0,
                visemes: vec![
                    VisemeCue {
                        v: VisemeKind::Nil,
                        t_ms: 0,
                    },
                    VisemeCue {
                        v: VisemeKind::Aa,
                        t_ms: 109,
                    },
                    VisemeCue {
                        v: VisemeKind::Oh,
                        t_ms: 280,
                    },
                ],
            }),
        },
        ValidFixtureSpec {
            name: "valid_hello".to_string(),
            valid: true,
            seq_id: 6,
            frame_type: "HELLO".to_string(),
            message: BodyLinkMessage::Hello(Hello {
                protocol_major: 1,
                protocol_minor: 0,
                device_id: "cup-01-a1b2c3".to_string(),
                device_name: "Lyra Cup Desk".to_string(),
                auth_token: "aa".repeat(32),
                capabilities: vec![
                    "audio_s16le".to_string(),
                    "viseme_v1".to_string(),
                    "mcp_2024_11_05".to_string(),
                    "presence_v1".to_string(),
                    "hardware_aec".to_string(),
                ],
            }),
        },
        ValidFixtureSpec {
            name: "valid_hello_ack".to_string(),
            valid: true,
            seq_id: 7,
            frame_type: "HELLO_ACK".to_string(),
            message: BodyLinkMessage::HelloAck(HelloAck {
                protocol_major: 1,
                protocol_minor: 0,
                server_id: "liva-win-desktop".to_string(),
                heartbeat_interval_ms: 10_000,
                max_payload_bytes: 262_144,
                capabilities: vec![
                    "audio_s16le".to_string(),
                    "viseme_v1".to_string(),
                    "mcp_2024_11_05".to_string(),
                    "presence_v1".to_string(),
                ],
            }),
        },
        ValidFixtureSpec {
            name: "valid_ping".to_string(),
            valid: true,
            seq_id: 8,
            frame_type: "PING".to_string(),
            message: BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 0x0102_0304_0506_0708,
                timestamp_ms: 1_764_590_401_000,
            }),
        },
        ValidFixtureSpec {
            name: "valid_pong".to_string(),
            valid: true,
            seq_id: 9,
            frame_type: "PONG".to_string(),
            message: BodyLinkMessage::Pong(HeartbeatPacket {
                nonce: 0x0102_0304_0506_0708,
                timestamp_ms: 1_764_590_401_000,
            }),
        },
        ValidFixtureSpec {
            name: "valid_error".to_string(),
            valid: true,
            seq_id: 10,
            frame_type: "ERROR".to_string(),
            message: BodyLinkMessage::Error(ErrorPayload {
                code: ErrorCode::ErrDeviceBusy,
                message: "LIVA đang kết nối với một cốc khác".to_string(),
                fatal: true,
                ref_seq_id: Some(6),
            }),
        },
        ValidFixtureSpec {
            name: "valid_pair_start".to_string(),
            valid: true,
            seq_id: 11,
            frame_type: "PAIR_START".to_string(),
            message: BodyLinkMessage::PairStart(PairStart {
                protocol_major: 1,
                device_id: "cup-01-a1b2c3".to_string(),
                device_name: "Lyra Cup Desk".to_string(),
                spake_msg_a: "deadbeef01020304".to_string(),
            }),
        },
        ValidFixtureSpec {
            name: "valid_pair_challenge".to_string(),
            valid: true,
            seq_id: 12,
            frame_type: "PAIR_CHALLENGE".to_string(),
            message: BodyLinkMessage::PairChallenge(PairChallenge {
                spake_msg_b: "cafebabe05060708".to_string(),
            }),
        },
        ValidFixtureSpec {
            name: "valid_pair_confirm".to_string(),
            valid: true,
            seq_id: 13,
            frame_type: "PAIR_CONFIRM".to_string(),
            message: BodyLinkMessage::PairConfirm(PairConfirm {
                client_confirm: "11".repeat(32),
            }),
        },
        ValidFixtureSpec {
            name: "valid_pair_result".to_string(),
            valid: true,
            seq_id: 14,
            frame_type: "PAIR_RESULT".to_string(),
            message: BodyLinkMessage::PairResult(PairResult {
                accepted: true,
                device_id: "cup-01-a1b2c3".to_string(),
                device_token: "22".repeat(32),
                pinned_cert_sha256: "33".repeat(32),
                server_confirm: "44".repeat(32),
            }),
        },
        ValidFixtureSpec {
            name: "valid_state".to_string(),
            valid: true,
            seq_id: 15,
            frame_type: "STATE".to_string(),
            message: BodyLinkMessage::State(StatePayload {
                state: BrainState::Speaking,
                turn_epoch: 7,
                detail: Some("tts_streaming".to_string()),
            }),
        },
        ValidFixtureSpec {
            name: "valid_presence".to_string(),
            valid: true,
            seq_id: 16,
            frame_type: "PRESENCE".to_string(),
            message: BodyLinkMessage::Presence(PresencePayload {
                state: PresenceState::Present,
                source: PresenceSource::Mmwave,
                confidence: Some(0.95),
                timestamp_ms: 1_764_590_402_500,
            }),
        },
        ValidFixtureSpec {
            name: "valid_mic_status".to_string(),
            valid: true,
            seq_id: 18,
            frame_type: "MIC_STATUS".to_string(),
            message: BodyLinkMessage::MicStatus(MicStatusPayload {
                mic_muted: true,
                seq: 1,
            }),
        },
        ValidFixtureSpec {
            name: "valid_mcp_message".to_string(),
            valid: true,
            seq_id: 17,
            frame_type: "MCP_MESSAGE".to_string(),
            message: BodyLinkMessage::McpMessage(McpMessage {
                payload: json!({
                    "jsonrpc": "2.0",
                    "id": "1",
                    "method": "tools/call",
                    "params": {
                        "name": "cup_set_led",
                        "arguments": { "mode": "thinking" }
                    }
                }),
            }),
        },
    ]
}

fn invalid_cases() -> Vec<(InvalidFixtureSpec, Vec<u8>)> {
    let mut trunc_payload = header_only(1, FrameType::Flush as u8, 0, 1, 5);
    trunc_payload.extend_from_slice(&[8, 0, 0]);

    let mut bad_flush_len = header_only(1, FrameType::Flush as u8, 0, 2, 4);
    bad_flush_len.extend_from_slice(&[8, 0, 0, 0]);

    let mut odd_pcm = header_only(1, FrameType::MicIn as u8, 0, 3, 9);
    odd_pcm.extend_from_slice(&[0u8; 9]);

    let mut bad_ver = header_only(2, FrameType::Flush as u8, 0, 4, 5);
    bad_ver.extend_from_slice(&[1, 0, 0, 0, 0]);

    let mut bad_flags = header_only(1, FrameType::Flush as u8, 0x0001, 5, 5);
    bad_flags.extend_from_slice(&[1, 0, 0, 0, 0]);

    let cases_raw = [
        (
            "invalid_truncated_header",
            ExpectedDecodeOutcome::Incomplete,
            true,
            vec![0x01, 0x03, 0x00, 0x00, 0x01],
        ),
        (
            "invalid_truncated_payload",
            ExpectedDecodeOutcome::Incomplete,
            true,
            trunc_payload,
        ),
        (
            "invalid_version",
            ExpectedDecodeOutcome::UnsupportedVersion,
            false,
            bad_ver,
        ),
        (
            "invalid_flags",
            ExpectedDecodeOutcome::NonZeroFlags,
            false,
            bad_flags,
        ),
        (
            "invalid_opcode",
            ExpectedDecodeOutcome::UnknownOpcode,
            false,
            header_only(1, 0xFE, 0, 6, 0),
        ),
        (
            "invalid_reserved_opcode_0x05",
            ExpectedDecodeOutcome::UnknownOpcode,
            false,
            header_only(1, 0x05, 0, 7, 0),
        ),
        (
            "invalid_length_over_max",
            ExpectedDecodeOutcome::PayloadTooLarge,
            false,
            header_only(
                1,
                FrameType::McpMessage as u8,
                0,
                8,
                (MAX_PAYLOAD_BYTES as u32) + 1,
            ),
        ),
        (
            "invalid_flush_length",
            ExpectedDecodeOutcome::InvalidPayloadLength,
            false,
            bad_flush_len,
        ),
        (
            "invalid_odd_pcm_length",
            ExpectedDecodeOutcome::InvalidPayloadLength,
            false,
            odd_pcm,
        ),
    ];

    cases_raw
        .into_iter()
        .map(|(name, expected_error, preserve_buffer, bytes)| {
            (
                InvalidFixtureSpec {
                    name: name.to_string(),
                    valid: false,
                    expected_error,
                    preserve_buffer,
                    hex: to_hex(&bytes),
                },
                bytes,
            )
        })
        .collect()
}

fn maybe_regenerate_fixtures() {
    if std::env::var("LIVA_BL_REGEN_FIXTURES").as_deref() != Ok("1") {
        return;
    }
    let dir = testdata_dir();
    fs::create_dir_all(&dir).expect("tạo thư mục testdata");

    for spec in valid_specs() {
        let bin = encode_envelope(spec.seq_id, &spec.message).expect("encode mẫu hợp lệ");
        let bin_path = dir.join(format!("{}.bin", spec.name));
        let json_path = dir.join(format!("{}.json", spec.name));
        fs::write(&bin_path, &bin).expect("ghi .bin hợp lệ");
        let json = serde_json::to_string_pretty(&spec).expect("serialize .json hợp lệ");
        fs::write(&json_path, format!("{json}\n")).expect("ghi .json hợp lệ");
    }

    for (spec, bytes) in invalid_cases() {
        let bin_path = dir.join(format!("{}.bin", spec.name));
        let json_path = dir.join(format!("{}.json", spec.name));
        fs::write(&bin_path, &bytes).expect("ghi .bin lỗi");
        let json = serde_json::to_string_pretty(&spec).expect("serialize .json lỗi");
        fs::write(&json_path, format!("{json}\n")).expect("ghi .json lỗi");
    }
}

#[test]
fn kiem_chung_bo_khung_mau_hop_le_va_tu_choi() {
    maybe_regenerate_fixtures();

    let dir = testdata_dir();
    let valid_list = valid_specs();
    assert_eq!(valid_list.len(), FrameType::ALL.len());

    for expected in &valid_list {
        let json_path = dir.join(format!("{}.json", expected.name));
        let bin_path = dir.join(format!("{}.bin", expected.name));

        let spec_text = fs::read_to_string(&json_path)
            .unwrap_or_else(|e| panic!("thiếu {}: {e}", json_path.display()));
        let spec: ValidFixtureSpec = serde_json::from_str(&spec_text)
            .unwrap_or_else(|e| panic!("JSON hỏng ở {}: {e}", json_path.display()));
        assert!(spec.valid, "{} phải là mẫu hợp lệ", expected.name);
        assert_eq!(spec.frame_type, spec.message.frame_type().as_str());

        let disk_bin =
            fs::read(&bin_path).unwrap_or_else(|e| panic!("thiếu {}: {e}", bin_path.display()));
        let re_encoded = encode_envelope(spec.seq_id, &spec.message)
            .unwrap_or_else(|e| panic!("encode lỗi ở {}: {e}", expected.name));
        assert_eq!(
            &re_encoded[..],
            &disk_bin[..],
            "sai lệch byte nhị phân ở {}",
            expected.name
        );

        let mut buf = BytesMut::from(&disk_bin[..]);
        let decoded = decode_envelope(&mut buf)
            .unwrap_or_else(|e| panic!("decode lỗi ở {}: {e}", expected.name))
            .unwrap_or_else(|| panic!("khung bị báo thiếu ở {}", expected.name));
        assert_eq!(decoded.seq_id, spec.seq_id);
        assert_eq!(decoded.message, spec.message);
        assert!(buf.is_empty(), "{} còn dư byte sau decode", expected.name);
    }

    let invalid_list = invalid_cases();
    assert_eq!(invalid_list.len(), 9);
    for (expected, _) in &invalid_list {
        let json_path = dir.join(format!("{}.json", expected.name));
        let bin_path = dir.join(format!("{}.bin", expected.name));

        let spec_text = fs::read_to_string(&json_path)
            .unwrap_or_else(|e| panic!("thiếu {}: {e}", json_path.display()));
        let spec: InvalidFixtureSpec = serde_json::from_str(&spec_text)
            .unwrap_or_else(|e| panic!("JSON hỏng ở {}: {e}", json_path.display()));
        assert!(!spec.valid);

        let disk_bin =
            fs::read(&bin_path).unwrap_or_else(|e| panic!("thiếu {}: {e}", bin_path.display()));
        assert_eq!(
            to_hex(&disk_bin),
            spec.hex,
            "hex không khớp .bin ở {}",
            spec.name
        );

        let mut buf = BytesMut::from(&disk_bin[..]);
        let before = buf.len();
        let res = decode_envelope(&mut buf);

        match spec.expected_error {
            ExpectedDecodeOutcome::Incomplete => {
                assert_eq!(res, Ok(None), "{} phải trả Ok(None)", spec.name);
            }
            ExpectedDecodeOutcome::UnsupportedVersion => {
                assert!(
                    matches!(res, Err(CodecError::UnsupportedVersion(_))),
                    "{} phải báo UnsupportedVersion, thực tế {res:?}",
                    spec.name
                );
            }
            ExpectedDecodeOutcome::NonZeroFlags => {
                assert!(
                    matches!(res, Err(CodecError::NonZeroFlags(_))),
                    "{} phải báo NonZeroFlags, thực tế {res:?}",
                    spec.name
                );
            }
            ExpectedDecodeOutcome::UnknownOpcode => {
                assert!(
                    matches!(res, Err(CodecError::UnknownOpcode(_))),
                    "{} phải báo UnknownOpcode, thực tế {res:?}",
                    spec.name
                );
            }
            ExpectedDecodeOutcome::PayloadTooLarge => {
                assert!(
                    matches!(res, Err(CodecError::PayloadTooLarge { .. })),
                    "{} phải báo PayloadTooLarge, thực tế {res:?}",
                    spec.name
                );
            }
            ExpectedDecodeOutcome::InvalidPayloadLength => {
                assert!(
                    matches!(res, Err(CodecError::InvalidPayloadLength { .. })),
                    "{} phải báo InvalidPayloadLength, thực tế {res:?}",
                    spec.name
                );
            }
        }

        if spec.preserve_buffer {
            assert_eq!(
                buf.len(),
                before,
                "{} không được tiêu thụ buffer",
                spec.name
            );
        }
    }
}
