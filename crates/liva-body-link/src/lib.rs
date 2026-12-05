#![forbid(unsafe_code)]
//! `liva-body-link` — Codec giao thức dây dẫn Body Link v1 (giai đoạn 2 "Lyra trong cốc").
//!
//! Crate thuần giao thức, không dùng `unsafe`, không phụ thuộc `windows-sys`, `llama-cpp-2`
//! hay `tauri`, biên dịch và kiểm thử đồng nhất trên Windows, macOS và Linux.

pub mod error;
pub mod frame;
pub mod message;
pub mod pairing;
pub mod platform;
pub mod tls;
pub mod transport;

pub use error::{CodecError, ErrorCode, PlatformError};
pub use frame::{
    ALPN_PROTOCOL, CAPABILITY_MIC_STATUS, DEFAULT_HEARTBEAT_INTERVAL_MS, DEFAULT_LOCAL_BRIDGE_PORT,
    DEFAULT_PAIR_TTL_SECS, DEFAULT_PORT, FrameType, HEADER_BYTES, MAX_MIC_IN_PAYLOAD_BYTES,
    MAX_PAIR_ATTEMPTS, MAX_PAYLOAD_BYTES, MAX_SPEAKER_OUT_PAYLOAD_BYTES, PROTOCOL_VERSION_MAJOR,
    PROTOCOL_VERSION_MINOR, RawFrame,
};
pub use message::{
    AckPlaying, BodyLinkMessage, BrainState, Envelope, ErrorPayload, Flush, FlushReason,
    HeartbeatPacket, Hello, HelloAck, MAX_DEVICE_ID_LEN, McpMessage, MicIn, MicStatusPayload,
    PairChallenge, PairConfirm, PairResult, PairStart, PresencePayload, PresenceSource,
    PresenceState, SpeakerOut, StatePayload, Viseme, VisemeCue, VisemeKind, decode_envelope,
    encode_envelope, pcm_f32_to_i16, pcm_i16_to_f32, validate_device_id,
};
pub use pairing::{
    ClientPairingSession, PairedCredentials, PairedDeviceRecord, PairingError, PairingWindow,
    ServerPairingSession, format_pairing_qr_uri, generate_device_token, generate_pairing_code,
    hash_auth_token, normalize_pairing_code, verify_auth_token,
};
pub use platform::{FirewallGuard, KeyStore, SleepInhibitor, UnsupportedPlatform};
pub use tls::{
    BODY_LINK_SNI, CertFingerprint, ClientCertPolicy, IdentityRole, SelfSignedIdentity,
    ServerCertPolicy, TlsError, body_link_server_name, build_client_config, build_server_config,
    cert_fingerprint_sha256, ct_eq_32, extract_peer_fingerprint, fingerprint_to_hex,
    parse_fingerprint_hex, ring_crypto_provider,
};
pub use transport::validate_plaintext_loopback_addr;

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::{BufMut, BytesMut};
    use serde_json::json;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    fn sample_messages() -> Vec<BodyLinkMessage> {
        vec![
            BodyLinkMessage::MicIn(MicIn {
                timestamp_ms: 1_764_590_400_123,
                samples: vec![0, 512, -512, i16::MAX, i16::MIN],
            }),
            BodyLinkMessage::SpeakerOut(SpeakerOut {
                turn_epoch: 7,
                chunk_seq: 0,
                sample_rate: 24_000,
                samples: vec![120, -240, 360, -480],
            }),
            BodyLinkMessage::Flush(Flush {
                min_turn_epoch: 8,
                reason: FlushReason::BargeIn,
            }),
            BodyLinkMessage::AckPlaying(AckPlaying {
                turn_epoch: 7,
                played_seq_id: 2,
            }),
            BodyLinkMessage::Viseme(Viseme {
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
            BodyLinkMessage::Hello(Hello {
                protocol_major: 1,
                protocol_minor: 0,
                device_id: "cup-01-a1b2c3".to_string(),
                device_name: "Lyra Cup Bàn Làm Việc".to_string(),
                auth_token: "a".repeat(64),
                capabilities: vec![
                    "audio_s16le".to_string(),
                    "viseme_v1".to_string(),
                    "mcp_2024_11_05".to_string(),
                    "presence_v1".to_string(),
                    "hardware_aec".to_string(),
                ],
            }),
            BodyLinkMessage::HelloAck(HelloAck {
                protocol_major: 1,
                protocol_minor: 0,
                server_id: "liva-win-desktop".to_string(),
                heartbeat_interval_ms: 10_000,
                max_payload_bytes: 262_144,
                capabilities: vec!["audio_s16le".to_string(), "viseme_v1".to_string()],
            }),
            BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 0x0102_0304_0506_0708,
                timestamp_ms: 1_764_590_401_000,
            }),
            BodyLinkMessage::Pong(HeartbeatPacket {
                nonce: 0x0102_0304_0506_0708,
                timestamp_ms: 1_764_590_401_000,
            }),
            BodyLinkMessage::Error(ErrorPayload {
                code: ErrorCode::ErrPairLocked,
                message: "mã ghép đôi đã bị huỷ sau 1 lần sai".to_string(),
                fatal: true,
                ref_seq_id: Some(9),
            }),
            BodyLinkMessage::PairStart(PairStart {
                protocol_major: 1,
                device_id: "cup-01-a1b2c3".to_string(),
                device_name: "Lyra Cup".to_string(),
                spake_msg_a: "deadbeef0102".to_string(),
            }),
            BodyLinkMessage::PairChallenge(PairChallenge {
                spake_msg_b: "cafebabe0304".to_string(),
            }),
            BodyLinkMessage::PairConfirm(PairConfirm {
                client_confirm: "1".repeat(64),
            }),
            BodyLinkMessage::PairResult(PairResult {
                accepted: true,
                device_id: "cup-01-a1b2c3".to_string(),
                device_token: "2".repeat(64),
                pinned_cert_sha256: "3".repeat(64),
                server_confirm: "4".repeat(64),
            }),
            BodyLinkMessage::State(StatePayload {
                state: BrainState::Speaking,
                turn_epoch: 7,
                detail: Some("tts_streaming".to_string()),
            }),
            BodyLinkMessage::Presence(PresencePayload {
                state: PresenceState::Present,
                source: PresenceSource::Mmwave,
                confidence: Some(0.92),
                timestamp_ms: 1_764_590_402_500,
            }),
            BodyLinkMessage::MicStatus(MicStatusPayload {
                mic_muted: true,
                seq: 1,
            }),
            BodyLinkMessage::McpMessage(McpMessage {
                payload: json!({
                    "jsonrpc": "2.0",
                    "id": "cup-req-1",
                    "method": "tools/call",
                    "params": { "name": "cup_set_led", "arguments": { "mode": "listening" } }
                }),
            }),
        ]
    }

    fn raw_wire(
        version: u8,
        frame_type: u8,
        flags: u16,
        seq_id: u32,
        payload_len: u32,
        payload: &[u8],
    ) -> BytesMut {
        let mut buf = BytesMut::with_capacity(HEADER_BYTES + payload.len());
        buf.put_u8(version);
        buf.put_u8(frame_type);
        buf.put_u16_le(flags);
        buf.put_u32_le(seq_id);
        buf.put_u32_le(payload_len);
        buf.put_slice(payload);
        buf
    }

    #[test]
    fn round_trip_moi_loai_goi_va_dong_byte_lien_tiep() {
        let messages = sample_messages();
        assert_eq!(messages.len(), FrameType::ALL.len());

        let mut stream = BytesMut::new();
        for (idx, msg) in messages.iter().enumerate() {
            let encoded = encode_envelope(idx as u32, msg).expect("encode hợp lệ");
            stream.extend_from_slice(&encoded);
        }

        // Giải mã liên tiếp cả 17 khung từ cùng một luồng byte
        for (idx, expected) in messages.iter().enumerate() {
            let env = decode_envelope(&mut stream)
                .expect("decode hợp lệ")
                .expect("phải đủ khung");
            assert_eq!(env.seq_id, idx as u32);
            assert_eq!(&env.message, expected);
        }
        assert!(stream.is_empty());

        // Kiểm thêm giải mã từng byte một cho một gói có payload vừa binary vừa JSON
        let single = encode_envelope(77, &messages[4]).unwrap();
        let mut trickle = BytesMut::new();
        for &b in &single[..single.len() - 1] {
            trickle.put_u8(b);
            let before = trickle.len();
            assert_eq!(decode_envelope(&mut trickle).unwrap(), None);
            assert_eq!(trickle.len(), before);
        }
        trickle.put_u8(*single.last().unwrap());
        let env = decode_envelope(&mut trickle).unwrap().unwrap();
        assert_eq!(env.seq_id, 77);
        assert_eq!(env.message, messages[4]);
    }

    #[test]
    fn tu_choi_khung_cut_va_giu_nguyen_buffer() {
        for len in 0..HEADER_BYTES {
            let mut buf = BytesMut::from(&vec![0xAAu8; len][..]);
            assert_eq!(RawFrame::decode(&mut buf).unwrap(), None);
            assert_eq!(buf.len(), len);
        }

        let valid = encode_envelope(
            1,
            &BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 1,
                timestamp_ms: 2,
            }),
        )
        .unwrap();
        let mut partial = BytesMut::from(&valid[..valid.len() - 1]);
        let before = partial.len();
        assert_eq!(decode_envelope(&mut partial).unwrap(), None);
        assert_eq!(partial.len(), before);
    }

    #[test]
    fn tu_choi_phien_ban_co_va_opcode_la() {
        for bad_ver in [0u8, 2, 255] {
            let mut buf = raw_wire(bad_ver, FrameType::Flush as u8, 0, 1, 5, &[0; 5]);
            assert_eq!(
                decode_envelope(&mut buf),
                Err(CodecError::UnsupportedVersion(bad_ver))
            );
        }

        for bad_flags in [1u16, 0x0080, 0xFFFF] {
            let mut buf = raw_wire(1, FrameType::Flush as u8, bad_flags, 1, 5, &[0; 5]);
            assert_eq!(
                decode_envelope(&mut buf),
                Err(CodecError::NonZeroFlags(bad_flags))
            );
        }

        for bad_op in [0x00u8, 0x05, 0x07, 0x31, 0xFF] {
            let mut buf = raw_wire(1, bad_op, 0, 1, 0, &[]);
            assert_eq!(
                decode_envelope(&mut buf),
                Err(CodecError::UnknownOpcode(bad_op))
            );
        }
    }

    #[test]
    fn tu_choi_do_dai_vuot_tran_hoac_sai_khun() {
        // Kích thước khổng lồ phải bị từ chối ngay ở header mà không cấp phát
        for bad_len in [MAX_PAYLOAD_BYTES as u32 + 1, u32::MAX] {
            let mut buf = raw_wire(1, FrameType::McpMessage as u8, 0, 0, bad_len, &[]);
            assert!(matches!(
                decode_envelope(&mut buf),
                Err(CodecError::PayloadTooLarge { .. })
            ));
        }

        // Giới hạn riêng của MIC_IN (65_536) và FLUSH (5)
        let mut over_mic = raw_wire(
            1,
            FrameType::MicIn as u8,
            0,
            0,
            MAX_MIC_IN_PAYLOAD_BYTES as u32 + 2,
            &[],
        );
        assert!(matches!(
            decode_envelope(&mut over_mic),
            Err(CodecError::PayloadTooLarge { .. })
        ));

        let mut bad_flush_len = raw_wire(1, FrameType::Flush as u8, 0, 0, 4, &[0; 4]);
        assert!(matches!(
            decode_envelope(&mut bad_flush_len),
            Err(CodecError::InvalidPayloadLength { .. })
        ));

        let mut bad_flush_reason = raw_wire(1, FrameType::Flush as u8, 0, 0, 5, &[1, 0, 0, 0, 99]);
        assert!(matches!(
            decode_envelope(&mut bad_flush_reason),
            Err(CodecError::InvalidPayload { .. })
        ));

        let mut odd_mic = raw_wire(1, FrameType::MicIn as u8, 0, 0, 9, &[0; 9]);
        assert!(matches!(
            decode_envelope(&mut odd_mic),
            Err(CodecError::InvalidPayloadLength { .. })
        ));

        let mut zero_rate = raw_wire(
            1,
            FrameType::SpeakerOut as u8,
            0,
            0,
            14,
            &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0],
        );
        assert!(matches!(
            decode_envelope(&mut zero_rate),
            Err(CodecError::InvalidPayload { .. })
        ));
    }

    #[test]
    fn kiem_hop_le_json_viseme_presence_mcp_pake() {
        // Nhãn viseme lạ phải tự rơi về Nil, còn chuỗi không tăng ngặt t_ms bị từ chối
        let mut unknown_viseme = raw_wire(
            1,
            FrameType::Viseme as u8,
            0,
            1,
            0,
            br#"{"turn_epoch":1,"base_seq_id":0,"visemes":[{"v":"zz","t_ms":0}]}"#,
        );
        let len = (unknown_viseme.len() - HEADER_BYTES) as u32;
        unknown_viseme[8..12].copy_from_slice(&len.to_le_bytes());
        let env = decode_envelope(&mut unknown_viseme).unwrap().unwrap();
        assert_eq!(
            env.message,
            BodyLinkMessage::Viseme(Viseme {
                turn_epoch: 1,
                base_seq_id: 0,
                visemes: vec![VisemeCue {
                    v: VisemeKind::Nil,
                    t_ms: 0
                }],
            })
        );

        let bad_viseme = BodyLinkMessage::Viseme(Viseme {
            turn_epoch: 1,
            base_seq_id: 0,
            visemes: vec![
                VisemeCue {
                    v: VisemeKind::Aa,
                    t_ms: 0,
                },
                VisemeCue {
                    v: VisemeKind::Oh,
                    t_ms: 0,
                },
            ],
        });
        assert!(bad_viseme.to_raw(1).is_err());

        // MCP batch array bị từ chối ở v1
        let bad_mcp = BodyLinkMessage::McpMessage(McpMessage {
            payload: json!([{"jsonrpc": "2.0", "id": "1", "method": "ping"}]),
        });
        assert!(bad_mcp.to_raw(1).is_err());

        // PAIR_CONFIRM độ dài hex sai bị từ chối
        let bad_pair = BodyLinkMessage::PairConfirm(PairConfirm {
            client_confirm: "abcd".to_string(),
        });
        assert!(bad_pair.to_raw(1).is_err());

        // Presence confidence ngoài [0, 1] bị từ chối
        let bad_presence = BodyLinkMessage::Presence(PresencePayload {
            state: PresenceState::Present,
            source: PresenceSource::Vision,
            confidence: Some(1.5),
            timestamp_ms: 1,
        });
        assert!(bad_presence.to_raw(1).is_err());

        // MIC_STATUS yêu cầu seq >= 1 và bỏ qua trường JSON lạ tương thích ngược (§3.3)
        let bad_mic_status = BodyLinkMessage::MicStatus(MicStatusPayload {
            mic_muted: true,
            seq: 0,
        });
        assert!(matches!(
            bad_mic_status.to_raw(1),
            Err(CodecError::InvalidPayload {
                frame_type: 0x22,
                ..
            })
        ));

        let extra_json = br#"{"mic_muted":true,"seq":42,"future_source":"gpio17"}"#;
        let mut raw = raw_wire(
            PROTOCOL_VERSION_MAJOR,
            FrameType::MicStatus as u8,
            0,
            99,
            extra_json.len() as u32,
            extra_json,
        );
        let decoded = decode_envelope(&mut raw)
            .expect("trường JSON lạ không bắt buộc phải được bỏ qua (§3.3)")
            .expect("khung đầy đủ");
        assert_eq!(decoded.seq_id, 99);
        assert_eq!(
            decoded.message,
            BodyLinkMessage::MicStatus(MicStatusPayload {
                mic_muted: true,
                seq: 42,
            })
        );
    }

    #[test]
    fn kiem_loopback_b3_va_ranh_gioi_os() {
        assert!(
            validate_plaintext_loopback_addr(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                9443
            ))
            .is_ok()
        );
        assert!(
            validate_plaintext_loopback_addr(SocketAddr::new(
                IpAddr::V6(Ipv6Addr::LOCALHOST),
                9443
            ))
            .is_ok()
        );

        for non_loopback in [
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 9443),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)), 9443),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 9443),
        ] {
            assert!(
                validate_plaintext_loopback_addr(non_loopback).is_err(),
                "{non_loopback} phải bị từ chối ở chế độ không mã hoá"
            );
        }

        let plat = UnsupportedPlatform;
        assert!(matches!(
            plat.load_secret("body_link_key"),
            Err(PlatformError::Unsupported { .. })
        ));
        assert!(matches!(
            plat.ensure_private_port_allowed(DEFAULT_PORT),
            Err(PlatformError::Unsupported { .. })
        ));
        assert!(matches!(
            plat.acquire_awake_lock(),
            Err(PlatformError::Unsupported { .. })
        ));
    }

    #[test]
    fn kiem_chuyen_doi_pcm_i16_f32() {
        let f32s = pcm_i16_to_f32(&[0, 16_384, -32_768]);
        assert!((f32s[0] - 0.0).abs() < 1e-6);
        assert!((f32s[1] - 0.5).abs() < 1e-6);
        assert!((f32s[2] + 1.0).abs() < 1e-6);

        let i16s = pcm_f32_to_i16(&[-1.5, -1.0, 0.0, 1.0, 1.5, f32::NAN]);
        assert_eq!(i16s, vec![i16::MIN, i16::MIN, 0, i16::MAX, i16::MAX, 0]);
    }
}
