import { readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  BodyLinkCodecError,
  decodeEnvelope,
  decodeEnvelopeFromBuffer,
  encodeEnvelope,
  FrameType,
  MAX_MIC_IN_PAYLOAD_BYTES,
  MAX_SPEAKER_OUT_PAYLOAD_BYTES,
  type BodyLinkMessage,
} from '../../src/cup/bodyLinkCodec';

interface ValidFixture {
  name: string;
  valid: true;
  seq_id: number;
  frame_type: string;
  message: BodyLinkMessage;
}

interface InvalidFixture {
  name: string;
  valid: false;
  expected_error: string;
  preserve_buffer: boolean;
  hex: string;
}

type Fixture = ValidFixture | InvalidFixture;

const TESTDATA_DIR = resolve(__dirname, '../../../crates/liva-body-link/testdata');

/**
 * Đọc JSON fixture mà vẫn giữ nguyên vẹn các số nguyên 64-bit vượt quá
 * `Number.MAX_SAFE_INTEGER` (như trường `nonce` trong `valid_ping`/`valid_pong`).
 */
function parseFixtureJson(rawText: string): Fixture {
  const safeJson = rawText.replace(
    /("nonce"\s*:\s*)(\d+)/g,
    (_, prefix: string, digits: string) => {
      const n = BigInt(digits);
      if (n > BigInt(Number.MAX_SAFE_INTEGER)) {
        return `${prefix}"__BIGINT__${digits}"`;
      }
      return `${prefix}${digits}`;
    }
  );
  const parsed = JSON.parse(safeJson) as Fixture;
  if (parsed.valid && (parsed.message.type === 'ping' || parsed.message.type === 'pong')) {
    const rawNonce = parsed.message.data.nonce as unknown;
    if (typeof rawNonce === 'string' && rawNonce.startsWith('__BIGINT__')) {
      parsed.message.data.nonce = BigInt(rawNonce.slice('__BIGINT__'.length));
    }
  }
  return parsed;
}

function loadAllFixtureNames(): string[] {
  return readdirSync(TESTDATA_DIR)
    .filter((f) => f.endsWith('.json'))
    .map((f) => f.slice(0, -'.json'.length))
    .sort();
}

describe('bodyLinkCodec.ts — Body Link v1 golden testdata', () => {
  const fixtureNames = loadAllFixtureNames();
  const validFixtures = fixtureNames.filter((n) => n.startsWith('valid_'));
  const invalidFixtures = fixtureNames.filter((n) => n.startsWith('invalid_'));

  it('bao phủ đủ 17 mẫu hợp lệ và 9 mẫu lỗi từ crates/liva-body-link/testdata', () => {
    expect(validFixtures.length).toBeGreaterThanOrEqual(17);
    expect(invalidFixtures.length).toBeGreaterThanOrEqual(9);
    expect(fixtureNames.length).toBe(validFixtures.length + invalidFixtures.length);
  });

  it.each(validFixtures)('mã hoá & giải mã khớp từng byte với %s', (baseName) => {
    const jsonText = readFileSync(resolve(TESTDATA_DIR, `${baseName}.json`), 'utf8');
    const fixture = parseFixtureJson(jsonText);
    expect(fixture.valid).toBe(true);
    if (!fixture.valid) return;

    const bin = new Uint8Array(readFileSync(resolve(TESTDATA_DIR, `${baseName}.bin`)));

    const streamRes = decodeEnvelopeFromBuffer(bin);
    expect(streamRes.status).toBe('ok');
    if (streamRes.status !== 'ok') return;
    expect(streamRes.consumed).toBe(bin.byteLength);
    expect(streamRes.envelope.seq_id).toBe(fixture.seq_id);
    expect(streamRes.envelope.frame_type).toBe(fixture.frame_type);
    expect(streamRes.envelope.message).toEqual(fixture.message);

    const decodedSingle = decodeEnvelope(bin);
    expect(decodedSingle).toEqual(streamRes.envelope);

    const reencoded = encodeEnvelope(fixture.seq_id, fixture.message);
    expect(Buffer.from(reencoded).equals(Buffer.from(bin))).toBe(true);
  });

  it.each(invalidFixtures)('từ chối đúng mã lỗi / giữ buffer cho %s', (baseName) => {
    const jsonText = readFileSync(resolve(TESTDATA_DIR, `${baseName}.json`), 'utf8');
    const fixture = parseFixtureJson(jsonText);
    expect(fixture.valid).toBe(false);
    if (fixture.valid) return;

    const bin = new Uint8Array(readFileSync(resolve(TESTDATA_DIR, `${baseName}.bin`)));
    expect(Buffer.from(bin).toString('hex')).toBe(fixture.hex);

    const res = decodeEnvelopeFromBuffer(bin);
    if (fixture.preserve_buffer) {
      expect(res.status).toBe('incomplete');
      expect(() => decodeEnvelope(bin)).toThrow(BodyLinkCodecError);
    } else {
      expect(res.status).toBe('error');
      if (res.status !== 'error') return;
      expect(res.error).toBeInstanceOf(BodyLinkCodecError);
      expect(res.error.code).toBe(fixture.expected_error);
    }
  });

  it('bảo vệ kích thước trần và chuẩn hoá payload sai', () => {
    expect(() =>
      encodeEnvelope(1, { type: 'mic_in', data: { timestamp_ms: 1000, samples: [] } })
    ).toThrow(BodyLinkCodecError);

    const tooManyMicSamples = new Array((MAX_MIC_IN_PAYLOAD_BYTES - 8) / 2 + 1).fill(0);
    expect(() =>
      encodeEnvelope(1, {
        type: 'mic_in',
        data: { timestamp_ms: 1000, samples: tooManyMicSamples },
      })
    ).toThrow(BodyLinkCodecError);

    expect(() =>
      encodeEnvelope(2, {
        type: 'speaker_out',
        data: { turn_epoch: 1, chunk_seq: 0, sample_rate: 0, samples: [10] },
      })
    ).toThrow(BodyLinkCodecError);

    const tooManySpeakerSamples = new Array((MAX_SPEAKER_OUT_PAYLOAD_BYTES - 12) / 2 + 1).fill(0);
    expect(() =>
      encodeEnvelope(2, {
        type: 'speaker_out',
        data: {
          turn_epoch: 1,
          chunk_seq: 0,
          sample_rate: 24000,
          samples: tooManySpeakerSamples,
        },
      })
    ).toThrow(BodyLinkCodecError);

    expect(() =>
      encodeEnvelope(3, {
        type: 'viseme',
        data: { turn_epoch: 1, base_seq_id: 0, visemes: [{ v: 'aa', t_ms: 10 }] },
      })
    ).toThrow(BodyLinkCodecError);

    expect(() =>
      encodeEnvelope(4, {
        type: 'viseme',
        data: {
          turn_epoch: 1,
          base_seq_id: 0,
          visemes: [
            { v: 'nil', t_ms: 0 },
            { v: 'aa', t_ms: 50 },
            { v: 'oh', t_ms: 50 },
          ],
        },
      })
    ).toThrow(BodyLinkCodecError);

    expect(() =>
      encodeEnvelope(5, {
        type: 'presence',
        data: { state: 'present', source: 'pir', confidence: 1.5, timestamp_ms: 100 },
      })
    ).toThrow(BodyLinkCodecError);

    expect(() =>
      encodeEnvelope(6, {
        type: 'mcp_message',
        data: { payload: { jsonrpc: '1.0', method: 'ping' } },
      })
    ).toThrow(BodyLinkCodecError);

    // Viseme nhãn lạ tự rơi về 'nil' theo spec
    const customVisemePayload = new TextEncoder().encode(
      JSON.stringify({
        turn_epoch: 9,
        base_seq_id: 1,
        visemes: [
          { v: 'nil', t_ms: 0 },
          { v: 'unknown_mouth', t_ms: 42 },
        ],
      })
    );
    const header = new Uint8Array(12 + customVisemePayload.byteLength);
    const dv = new DataView(header.buffer);
    header[0] = 1;
    header[1] = FrameType.VISEME;
    dv.setUint16(2, 0, true);
    dv.setUint32(4, 99, true);
    dv.setUint32(8, customVisemePayload.byteLength, true);
    header.set(customVisemePayload, 12);
    const decoded = decodeEnvelope(header);
    expect(decoded.message).toEqual({
      type: 'viseme',
      data: {
        turn_epoch: 9,
        base_seq_id: 1,
        visemes: [
          { v: 'nil', t_ms: 0 },
          { v: 'nil', t_ms: 42 },
        ],
      },
    });
  });
});
