/**
 * C45 (`BODYLINK-FUZZ`): Kiểm thử ngẫu nhiên có seed cố định cho codec TypeScript
 * `liva-ui/src/cup/bodyLinkCodec.ts` (không thêm gói npm).
 *
 * Ba tính chất bắt buộc giống phía Rust (`crates/liva-body-link/tests/proptest_codec.rs`):
 * 1. Round-trip đủ 18 loại khung + giải mã luồng nhiều khung cắt mảnh tuỳ ý.
 * 2. Đầu vào đối nghịch (byte ngẫu nhiên, khung cắt cụt, payload_len khai gian tới 4 GiB,
 *    version sai, flags != 0, opcode lạ gồm 0x05, payload ngẫu nhiên dưới header hợp lệ):
 *    trả lỗi có cấu trúc, không throw ngoại lệ lạ, không cấp phát theo length khai gian.
 * 3. Giới hạn kích thước khung được tôn trọng sát biên `max` và `max + 1` trên cả 18 opcode.
 */
import { describe, expect, it } from 'vitest';
import {
  BodyLinkCodecError,
  decodeEnvelope,
  decodeEnvelopeFromBuffer,
  encodeEnvelope,
  FrameType,
  HEADER_BYTES,
  MAX_MIC_IN_PAYLOAD_BYTES,
  MAX_PAYLOAD_BYTES,
  MAX_SPEAKER_OUT_PAYLOAD_BYTES,
  maxPayloadBytesForFrameType,
  PROTOCOL_VERSION_MAJOR,
  type BodyLinkMessage,
  type BrainState,
  type FlushReason,
  type FrameTypeCode,
  type PresenceSource,
  type PresenceState,
  type ProtocolErrorCode,
  type VisemeKind,
} from '../../src/cup/bodyLinkCodec';

const SEED = 0xc452026;

const ALL_OPCODES: readonly FrameTypeCode[] = [
  FrameType.MIC_IN,
  FrameType.SPEAKER_OUT,
  FrameType.FLUSH,
  FrameType.ACK_PLAYING,
  FrameType.VISEME,
  FrameType.HELLO,
  FrameType.HELLO_ACK,
  FrameType.PING,
  FrameType.PONG,
  FrameType.ERROR,
  FrameType.PAIR_START,
  FrameType.PAIR_CHALLENGE,
  FrameType.PAIR_CONFIRM,
  FrameType.PAIR_RESULT,
  FrameType.STATE,
  FrameType.PRESENCE,
  FrameType.MIC_STATUS,
  FrameType.MCP_MESSAGE,
];

const VALID_OPCODE_SET = new Set<number>(ALL_OPCODES);

const FLUSH_REASONS: readonly FlushReason[] = ['barge_in', 'user_stop', 'turn_superseded', 'error'];
const VISEME_KINDS: readonly VisemeKind[] = ['aa', 'ee', 'ih', 'oh', 'ou', 'nil'];
const BRAIN_STATES: readonly BrainState[] = ['idle', 'listening', 'thinking', 'speaking', 'interrupted'];
const PRESENCE_STATES: readonly PresenceState[] = ['present', 'away'];
const PRESENCE_SOURCES: readonly PresenceSource[] = ['mmwave', 'pir', 'vision', 'manual'];
const ERROR_CODES: readonly ProtocolErrorCode[] = [
  'ERR_UNSUPPORTED_VERSION',
  'ERR_INVALID_FRAME',
  'ERR_HANDSHAKE_REQUIRED',
  'ERR_UNAUTHORIZED',
  'ERR_PAIR_DISABLED',
  'ERR_PAIR_INVALID',
  'ERR_PAIR_LOCKED',
  'ERR_DEVICE_BUSY',
  'ERR_SESSION_SUPERSEDED',
  'ERR_HEARTBEAT_TIMEOUT',
  'ERR_BACKPRESSURE',
  'ERR_INTERNAL',
];

/** Mulberry32 PRNG tất định cho fuzz test lặp lại chính xác 100% giữa các máy. */
function makeRng(seed: number) {
  let state = seed >>> 0;
  const nextU32 = (): number => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return (t ^ (t >>> 14)) >>> 0;
  };
  const int = (min: number, maxInclusive: number): number =>
    min + (nextU32() % (maxInclusive - min + 1));
  const pick = <T>(arr: readonly T[]): T => arr[int(0, arr.length - 1)];
  const bytes = (len: number): Uint8Array => {
    const out = new Uint8Array(len);
    for (let i = 0; i < len; i += 1) out[i] = nextU32() & 0xff;
    return out;
  };
  const hex = (byteCount: number): string => {
    let s = '';
    const chars = '0123456789abcdef';
    for (let i = 0; i < byteCount * 2; i += 1) {
      s += chars[nextU32() & 0xf];
    }
    return s;
  };
  const ascii = (minLen: number, maxLen: number): string => {
    const len = int(minLen, maxLen);
    let s = '';
    for (let i = 0; i < len; i += 1) {
      s += String.fromCharCode(int(0x21, 0x7e));
    }
    return s;
  };
  return { nextU32, int, pick, bytes, hex, ascii };
}

type Rng = ReturnType<typeof makeRng>;

function buildHeader(ver: number, op: number, flags: number, seqId: number, payloadLen: number): Uint8Array {
  const buf = new Uint8Array(HEADER_BYTES);
  const view = new DataView(buf.buffer);
  buf[0] = ver & 0xff;
  buf[1] = op & 0xff;
  view.setUint16(2, flags & 0xffff, true);
  view.setUint32(4, seqId >>> 0, true);
  view.setUint32(8, payloadLen >>> 0, true);
  return buf;
}

function randomMessageForOpcode(rng: Rng, op: FrameTypeCode): BodyLinkMessage {
  switch (op) {
    case FrameType.MIC_IN: {
      const count = rng.int(1, 320);
      const samples = Array.from({ length: count }, () => rng.int(-32768, 32767));
      return { type: 'mic_in', data: { timestamp_ms: rng.int(0, 1_000_000_000), samples } };
    }
    case FrameType.SPEAKER_OUT: {
      const count = rng.int(1, 480);
      const samples = Array.from({ length: count }, () => rng.int(-32768, 32767));
      return {
        type: 'speaker_out',
        data: {
          turn_epoch: rng.nextU32(),
          chunk_seq: rng.nextU32(),
          sample_rate: rng.pick([16000, 24000, 48000]),
          samples,
        },
      };
    }
    case FrameType.FLUSH:
      return { type: 'flush', data: { min_turn_epoch: rng.nextU32(), reason: rng.pick(FLUSH_REASONS) } };
    case FrameType.ACK_PLAYING:
      return { type: 'ack_playing', data: { turn_epoch: rng.nextU32(), played_seq_id: rng.nextU32() } };
    case FrameType.VISEME: {
      const n = rng.int(1, 16);
      const visemes: Array<{ v: VisemeKind; t_ms: number }> = [{ v: rng.pick(VISEME_KINDS), t_ms: 0 }];
      let t = 0;
      for (let i = 1; i < n; i += 1) {
        t += rng.int(10, 250);
        visemes.push({ v: rng.pick(VISEME_KINDS), t_ms: t });
      }
      return { type: 'viseme', data: { turn_epoch: rng.nextU32(), base_seq_id: rng.nextU32(), visemes } };
    }
    case FrameType.HELLO:
      return {
        type: 'hello',
        data: {
          protocol_major: PROTOCOL_VERSION_MAJOR,
          protocol_minor: rng.int(0, 10),
          device_id: rng.ascii(1, 32),
          device_name: rng.ascii(1, 24),
          auth_token: rng.hex(16),
          capabilities: Array.from({ length: rng.int(0, 4) }, () => rng.ascii(2, 16)),
        },
      };
    case FrameType.HELLO_ACK:
      return {
        type: 'hello_ack',
        data: {
          protocol_major: PROTOCOL_VERSION_MAJOR,
          protocol_minor: rng.int(0, 10),
          server_id: rng.ascii(1, 24),
          heartbeat_interval_ms: rng.int(500, 60_000),
          max_payload_bytes: rng.int(1024, MAX_PAYLOAD_BYTES),
          capabilities: Array.from({ length: rng.int(0, 4) }, () => rng.ascii(2, 16)),
        },
      };
    case FrameType.PING:
      return { type: 'ping', data: { nonce: rng.int(0, 1_000_000_000), timestamp_ms: rng.int(0, 1_000_000_000) } };
    case FrameType.PONG:
      return { type: 'pong', data: { nonce: rng.int(0, 1_000_000_000), timestamp_ms: rng.int(0, 1_000_000_000) } };
    case FrameType.ERROR:
      return {
        type: 'error',
        data: {
          code: rng.pick(ERROR_CODES),
          message: rng.ascii(1, 48),
          fatal: rng.int(0, 1) === 1,
          ...(rng.int(0, 1) === 1 ? { ref_seq_id: rng.nextU32() } : {}),
        },
      };
    case FrameType.PAIR_START:
      return {
        type: 'pair_start',
        data: {
          protocol_major: PROTOCOL_VERSION_MAJOR,
          device_id: rng.ascii(1, 32),
          device_name: rng.ascii(1, 24),
          spake_msg_a: rng.hex(rng.int(1, 32)),
        },
      };
    case FrameType.PAIR_CHALLENGE:
      return { type: 'pair_challenge', data: { spake_msg_b: rng.hex(rng.int(1, 32)) } };
    case FrameType.PAIR_CONFIRM:
      return { type: 'pair_confirm', data: { client_confirm: rng.hex(32) } };
    case FrameType.PAIR_RESULT: {
      const accepted = rng.int(0, 1) === 1;
      return {
        type: 'pair_result',
        data: {
          accepted,
          device_id: accepted ? rng.ascii(1, 32) : '',
          device_token: accepted ? rng.hex(32) : '',
          pinned_cert_sha256: rng.hex(32),
          server_confirm: rng.hex(32),
        },
      };
    }
    case FrameType.STATE:
      return {
        type: 'state',
        data: {
          state: rng.pick(BRAIN_STATES),
          turn_epoch: rng.nextU32(),
          ...(rng.int(0, 1) === 1 ? { detail: rng.ascii(1, 32) } : {}),
        },
      };
    case FrameType.PRESENCE:
      return {
        type: 'presence',
        data: {
          state: rng.pick(PRESENCE_STATES),
          source: rng.pick(PRESENCE_SOURCES),
          ...(rng.int(0, 1) === 1 ? { confidence: rng.int(0, 1000) / 1000 } : {}),
          timestamp_ms: rng.int(0, 1_000_000_000),
        },
      };
    case FrameType.MIC_STATUS:
      return {
        type: 'mic_status',
        data: {
          mic_muted: rng.int(0, 1) === 1,
          seq: rng.int(1, 1_000_000),
        },
      };
    case FrameType.MCP_MESSAGE:
      return {
        type: 'mcp_message',
        data: {
          payload: {
            id: rng.int(1, 10_000),
            jsonrpc: '2.0',
            method: rng.ascii(2, 20),
            params: { ok: rng.int(0, 1) === 1, tag: rng.ascii(0, 16) },
          },
        },
      };
  }
}

describe('Body Link v1 codec seeded fuzz & property tests (C45)', () => {
  it('round-trips 360 seeded random envelopes across all 18 opcodes', () => {
    const rng = makeRng(SEED);
    for (const op of ALL_OPCODES) {
      for (let i = 0; i < 20; i += 1) {
        const seqId = rng.nextU32();
        const message = randomMessageForOpcode(rng, op);
        const wire = encodeEnvelope(seqId, message);
        const decoded = decodeEnvelope(wire);
        expect(decoded.seq_id).toBe(seqId);
        expect(decoded.message).toEqual(message);
      }
    }
  });

  it('decodes 50 multi-frame concatenated streams split at arbitrary byte offsets', () => {
    const rng = makeRng(SEED + 1);
    for (let trial = 0; trial < 50; trial += 1) {
      const count = rng.int(2, 5);
      const expected: Array<{ seqId: number; message: BodyLinkMessage }> = [];
      const parts: Uint8Array[] = [];
      let totalLen = 0;
      for (let i = 0; i < count; i += 1) {
        const seqId = rng.nextU32();
        const message = randomMessageForOpcode(rng, rng.pick(ALL_OPCODES));
        const wire = encodeEnvelope(seqId, message);
        expected.push({ seqId, message });
        parts.push(wire);
        totalLen += wire.byteLength;
      }

      const stream = new Uint8Array(totalLen);
      let pos = 0;
      for (const p of parts) {
        stream.set(p, pos);
        pos += p.byteLength;
      }

      let rx = new Uint8Array(0);
      const got: Array<{ seqId: number; message: BodyLinkMessage }> = [];
      let offset = 0;
      while (offset < stream.byteLength) {
        const take = Math.min(rng.int(1, 37), stream.byteLength - offset);
        const next = new Uint8Array(rx.byteLength + take);
        next.set(rx, 0);
        next.set(stream.subarray(offset, offset + take), rx.byteLength);
        rx = next;
        offset += take;

        for (;;) {
          const res = decodeEnvelopeFromBuffer(rx);
          if (res.status === 'incomplete') break;
          expect(res.status).toBe('ok');
          if (res.status !== 'ok') break;
          got.push({ seqId: res.envelope.seq_id, message: res.envelope.message });
          rx = rx.slice(res.consumed);
        }
      }

      expect(rx.byteLength).toBe(0);
      expect(got).toEqual(expected);
    }
  });

  it('never throws uncaught errors on 500 arbitrary random byte buffers', () => {
    const rng = makeRng(SEED + 2);
    for (let i = 0; i < 500; i += 1) {
      const buf = rng.bytes(rng.int(0, 512));
      const res = decodeEnvelopeFromBuffer(buf);
      expect(['ok', 'incomplete', 'error']).toContain(res.status);
      if (res.status === 'error') {
        expect(res.error).toBeInstanceOf(BodyLinkCodecError);
      }
    }
  });

  it('rejects 200 forged oversized payload_len headers (up to 4 GiB) immediately without allocating', () => {
    const rng = makeRng(SEED + 3);
    for (let i = 0; i < 200; i += 1) {
      const op = rng.pick(ALL_OPCODES);
      const maxLen = maxPayloadBytesForFrameType(op);
      const forgedLen =
        i % 3 === 0
          ? 0xffff_ffff
          : i % 3 === 1
            ? maxLen + 1
            : Math.min(0xffff_ffff, MAX_PAYLOAD_BYTES + rng.int(1, 10_000_000));
      const header = buildHeader(PROTOCOL_VERSION_MAJOR, op, 0, rng.nextU32(), forgedLen);
      const tail = rng.bytes(rng.int(0, 32));
      const buf = new Uint8Array(header.byteLength + tail.byteLength);
      buf.set(header, 0);
      buf.set(tail, header.byteLength);

      const res = decodeEnvelopeFromBuffer(buf);
      expect(res.status).toBe('error');
      if (res.status === 'error') {
        expect(['payload_too_large', 'invalid_payload_length']).toContain(res.error.code);
      }
    }
  });

  it('returns incomplete for 200 truncated valid frames and rejects bad version/opcode/flags', () => {
    const rng = makeRng(SEED + 4);
    for (let i = 0; i < 200; i += 1) {
      const op = rng.pick(ALL_OPCODES);
      const wire = encodeEnvelope(rng.nextU32(), randomMessageForOpcode(rng, op));
      const cut = rng.int(0, wire.byteLength - 1);
      const partial = wire.subarray(0, cut);
      expect(decodeEnvelopeFromBuffer(partial)).toEqual({ status: 'incomplete' });
      expect(() => decodeEnvelope(partial)).toThrow(BodyLinkCodecError);
    }

    // Bad version, unknown opcode (bao gồm 0x05), non-zero flags.
    for (let i = 0; i < 200; i += 1) {
      const op = rng.pick(ALL_OPCODES);
      let badVer = rng.int(0, 255);
      if (badVer === PROTOCOL_VERSION_MAJOR) badVer = 2;
      const rVer = decodeEnvelopeFromBuffer(buildHeader(badVer, op, 0, i, 0));
      expect(rVer.status === 'error' && rVer.error.code === 'unsupported_version').toBe(true);

      let badOp = i === 0 ? 0x05 : rng.int(0, 255);
      while (VALID_OPCODE_SET.has(badOp)) badOp = (badOp + 1) & 0xff;
      const rOp = decodeEnvelopeFromBuffer(buildHeader(PROTOCOL_VERSION_MAJOR, badOp, 0, i, 0));
      expect(rOp.status === 'error' && rOp.error.code === 'unknown_opcode').toBe(true);

      const badFlags = rng.int(1, 0xffff);
      const rFlags = decodeEnvelopeFromBuffer(buildHeader(PROTOCOL_VERSION_MAJOR, op, badFlags, i, 0));
      expect(rFlags.status === 'error' && rFlags.error.code === 'non_zero_flags').toBe(true);
    }
  });

  it('handles 500 valid-header frames with arbitrary random payload bytes without uncaught exceptions', () => {
    const rng = makeRng(SEED + 5);
    for (let i = 0; i < 500; i += 1) {
      const op = rng.pick(ALL_OPCODES);
      const payload = rng.bytes(rng.int(0, 256));
      const header = buildHeader(PROTOCOL_VERSION_MAJOR, op, 0, rng.nextU32(), payload.byteLength);
      const buf = new Uint8Array(HEADER_BYTES + payload.byteLength);
      buf.set(header, 0);
      buf.set(payload, HEADER_BYTES);

      const res = decodeEnvelopeFromBuffer(buf);
      expect(['ok', 'error']).toContain(res.status);
      if (res.status === 'ok') {
        const rewire = encodeEnvelope(res.envelope.seq_id, res.envelope.message);
        expect(rewire.byteLength).toBeGreaterThanOrEqual(HEADER_BYTES);
      }
    }
  });

  it('enforces exact max payload size caps on all 18 opcodes', () => {
    for (const op of ALL_OPCODES) {
      const max = maxPayloadBytesForFrameType(op);
      expect(max).toBeLessThanOrEqual(MAX_PAYLOAD_BYTES);

      const overHeader = buildHeader(PROTOCOL_VERSION_MAJOR, op, 0, 1, max + 1);
      const res = decodeEnvelopeFromBuffer(overHeader);
      expect(res.status).toBe('error');
      if (res.status === 'error') {
        expect(['payload_too_large', 'invalid_payload_length']).toContain(res.error.code);
      }
    }

    // Kiểm tra biên mẫu PCM trên encodeEnvelope cho MIC_IN và SPEAKER_OUT.
    const maxMicSamples = (MAX_MIC_IN_PAYLOAD_BYTES - 8) / 2;
    expect(encodeEnvelope(1, { type: 'mic_in', data: { timestamp_ms: 1, samples: new Array(maxMicSamples).fill(0) } }).byteLength)
      .toBe(HEADER_BYTES + MAX_MIC_IN_PAYLOAD_BYTES);
    expect(() =>
      encodeEnvelope(1, { type: 'mic_in', data: { timestamp_ms: 1, samples: new Array(maxMicSamples + 1).fill(0) } })
    ).toThrow(BodyLinkCodecError);

    const maxSpkSamples = (MAX_SPEAKER_OUT_PAYLOAD_BYTES - 12) / 2;
    expect(
      encodeEnvelope(2, {
        type: 'speaker_out',
        data: { turn_epoch: 1, chunk_seq: 1, sample_rate: 48000, samples: new Array(maxSpkSamples).fill(0) },
      }).byteLength
    ).toBe(HEADER_BYTES + MAX_SPEAKER_OUT_PAYLOAD_BYTES);
    expect(() =>
      encodeEnvelope(2, {
        type: 'speaker_out',
        data: { turn_epoch: 1, chunk_seq: 1, sample_rate: 48000, samples: new Array(maxSpkSamples + 1).fill(0) },
      })
    ).toThrow(BodyLinkCodecError);
  });
});
