/**
 * bodyLinkCodec.ts — Body Link v1 binary & JSON frame encoder/decoder (TypeScript)
 * =================================================================================
 * Khớp 1-1 với đặc tả `docs/04-ke-hoach/10-body-link-spec.md` §3–§4 và
 * crate Rust `crates/liva-body-link` (header 12 byte Little-Endian, 17 opcode).
 */

export const PROTOCOL_VERSION_MAJOR = 1;
export const PROTOCOL_VERSION_MINOR = 0;
export const HEADER_BYTES = 12;
export const CAPABILITY_MIC_STATUS = 'mic_status_v1';

export const MAX_PAYLOAD_BYTES = 262_144;
export const MAX_MIC_IN_PAYLOAD_BYTES = 65_536;
export const MAX_SPEAKER_OUT_PAYLOAD_BYTES = 131_072;

export const FrameType = {
  MIC_IN: 0x01,
  SPEAKER_OUT: 0x02,
  FLUSH: 0x03,
  ACK_PLAYING: 0x04,
  VISEME: 0x06,
  HELLO: 0x10,
  HELLO_ACK: 0x11,
  PING: 0x12,
  PONG: 0x13,
  ERROR: 0x14,
  PAIR_START: 0x15,
  PAIR_CHALLENGE: 0x16,
  PAIR_CONFIRM: 0x17,
  PAIR_RESULT: 0x18,
  STATE: 0x20,
  PRESENCE: 0x21,
  MIC_STATUS: 0x22,
  MCP_MESSAGE: 0x30,
} as const;

export type FrameTypeCode = (typeof FrameType)[keyof typeof FrameType];

export type FrameTypeName =
  | 'MIC_IN'
  | 'SPEAKER_OUT'
  | 'FLUSH'
  | 'ACK_PLAYING'
  | 'VISEME'
  | 'HELLO'
  | 'HELLO_ACK'
  | 'PING'
  | 'PONG'
  | 'ERROR'
  | 'PAIR_START'
  | 'PAIR_CHALLENGE'
  | 'PAIR_CONFIRM'
  | 'PAIR_RESULT'
  | 'STATE'
  | 'PRESENCE'
  | 'MIC_STATUS'
  | 'MCP_MESSAGE';

const CODE_TO_NAME: Record<number, FrameTypeName> = {
  [FrameType.MIC_IN]: 'MIC_IN',
  [FrameType.SPEAKER_OUT]: 'SPEAKER_OUT',
  [FrameType.FLUSH]: 'FLUSH',
  [FrameType.ACK_PLAYING]: 'ACK_PLAYING',
  [FrameType.VISEME]: 'VISEME',
  [FrameType.HELLO]: 'HELLO',
  [FrameType.HELLO_ACK]: 'HELLO_ACK',
  [FrameType.PING]: 'PING',
  [FrameType.PONG]: 'PONG',
  [FrameType.ERROR]: 'ERROR',
  [FrameType.PAIR_START]: 'PAIR_START',
  [FrameType.PAIR_CHALLENGE]: 'PAIR_CHALLENGE',
  [FrameType.PAIR_CONFIRM]: 'PAIR_CONFIRM',
  [FrameType.PAIR_RESULT]: 'PAIR_RESULT',
  [FrameType.STATE]: 'STATE',
  [FrameType.PRESENCE]: 'PRESENCE',
  [FrameType.MIC_STATUS]: 'MIC_STATUS',
  [FrameType.MCP_MESSAGE]: 'MCP_MESSAGE',
};

export function frameTypeName(code: number): FrameTypeName | null {
  return CODE_TO_NAME[code] ?? null;
}

export function maxPayloadBytesForFrameType(frameType: FrameTypeCode): number {
  switch (frameType) {
    case FrameType.MIC_IN:
      return MAX_MIC_IN_PAYLOAD_BYTES;
    case FrameType.SPEAKER_OUT:
      return MAX_SPEAKER_OUT_PAYLOAD_BYTES;
    case FrameType.FLUSH:
      return 5;
    case FrameType.ACK_PLAYING:
      return 8;
    case FrameType.PING:
    case FrameType.PONG:
      return 16;
    default:
      return MAX_PAYLOAD_BYTES;
  }
}

export type CodecErrorCode =
  | 'unsupported_version'
  | 'non_zero_flags'
  | 'unknown_opcode'
  | 'payload_too_large'
  | 'invalid_payload_length'
  | 'invalid_payload'
  | 'invalid_json';

export class BodyLinkCodecError extends Error {
  readonly code: CodecErrorCode;
  readonly frameType: number | null;

  constructor(code: CodecErrorCode, message: string, frameType: number | null = null) {
    super(message);
    this.name = 'BodyLinkCodecError';
    this.code = code;
    this.frameType = frameType;
  }
}

export type FlushReason = 'barge_in' | 'user_stop' | 'turn_superseded' | 'error';

const FLUSH_REASON_TO_BYTE: Record<FlushReason, number> = {
  barge_in: 0,
  user_stop: 1,
  turn_superseded: 2,
  error: 3,
};

const BYTE_TO_FLUSH_REASON: Record<number, FlushReason> = {
  0: 'barge_in',
  1: 'user_stop',
  2: 'turn_superseded',
  3: 'error',
};

export type VisemeKind = 'aa' | 'ee' | 'ih' | 'oh' | 'ou' | 'nil';

export interface BodyLinkVisemeCue {
  v: VisemeKind;
  t_ms: number;
}

export type BrainState = 'idle' | 'listening' | 'thinking' | 'speaking' | 'interrupted';
export type PresenceState = 'present' | 'away';
export type PresenceSource = 'mmwave' | 'pir' | 'vision' | 'manual';

export type ProtocolErrorCode =
  | 'ERR_UNSUPPORTED_VERSION'
  | 'ERR_INVALID_FRAME'
  | 'ERR_HANDSHAKE_REQUIRED'
  | 'ERR_UNAUTHORIZED'
  | 'ERR_PAIR_DISABLED'
  | 'ERR_PAIR_INVALID'
  | 'ERR_PAIR_LOCKED'
  | 'ERR_DEVICE_BUSY'
  | 'ERR_SESSION_SUPERSEDED'
  | 'ERR_HEARTBEAT_TIMEOUT'
  | 'ERR_BACKPRESSURE'
  | 'ERR_INTERNAL';

export interface MicInData {
  timestamp_ms: number | bigint;
  samples: number[];
}

export interface SpeakerOutData {
  turn_epoch: number;
  chunk_seq: number;
  sample_rate: number;
  samples: number[];
}

export interface FlushData {
  min_turn_epoch: number;
  reason: FlushReason;
}

export interface AckPlayingData {
  turn_epoch: number;
  played_seq_id: number;
}

export interface VisemeData {
  turn_epoch: number;
  base_seq_id: number;
  visemes: BodyLinkVisemeCue[];
}

export interface HelloData {
  protocol_major: number;
  protocol_minor: number;
  device_id: string;
  device_name: string;
  auth_token: string;
  capabilities: string[];
}

export interface HelloAckData {
  protocol_major: number;
  protocol_minor: number;
  server_id: string;
  heartbeat_interval_ms: number;
  max_payload_bytes: number;
  capabilities: string[];
}

export interface HeartbeatData {
  nonce: number | bigint;
  timestamp_ms: number | bigint;
}

export interface ErrorData {
  code: ProtocolErrorCode;
  message: string;
  fatal: boolean;
  ref_seq_id?: number;
}

export interface PairStartData {
  protocol_major: number;
  device_id: string;
  device_name: string;
  spake_msg_a: string;
}

export interface PairChallengeData {
  spake_msg_b: string;
}

export interface PairConfirmData {
  client_confirm: string;
}

export interface PairResultData {
  accepted: boolean;
  device_id: string;
  device_token: string;
  pinned_cert_sha256: string;
  server_confirm: string;
}

export interface StateData {
  state: BrainState;
  turn_epoch: number;
  detail?: string;
}

export interface PresenceData {
  state: PresenceState;
  source: PresenceSource;
  confidence?: number;
  timestamp_ms: number | bigint;
}

export interface MicStatusData {
  mic_muted: boolean;
  seq: number | bigint;
}

export interface McpMessageData {
  payload: Record<string, unknown>;
}

export type BodyLinkMessage =
  | { type: 'mic_in'; data: MicInData }
  | { type: 'speaker_out'; data: SpeakerOutData }
  | { type: 'flush'; data: FlushData }
  | { type: 'ack_playing'; data: AckPlayingData }
  | { type: 'viseme'; data: VisemeData }
  | { type: 'hello'; data: HelloData }
  | { type: 'hello_ack'; data: HelloAckData }
  | { type: 'ping'; data: HeartbeatData }
  | { type: 'pong'; data: HeartbeatData }
  | { type: 'error'; data: ErrorData }
  | { type: 'pair_start'; data: PairStartData }
  | { type: 'pair_challenge'; data: PairChallengeData }
  | { type: 'pair_confirm'; data: PairConfirmData }
  | { type: 'pair_result'; data: PairResultData }
  | { type: 'state'; data: StateData }
  | { type: 'presence'; data: PresenceData }
  | { type: 'mic_status'; data: MicStatusData }
  | { type: 'mcp_message'; data: McpMessageData };

export interface BodyLinkEnvelope {
  seq_id: number;
  frame_type: FrameTypeName;
  message: BodyLinkMessage;
}

export interface RawBodyLinkFrame {
  version: number;
  frame_type: FrameTypeCode;
  flags: number;
  seq_id: number;
  payload: Uint8Array;
}

export type StreamDecodeResult =
  | { status: 'ok'; envelope: BodyLinkEnvelope; consumed: number }
  | { status: 'incomplete' }
  | { status: 'error'; error: BodyLinkCodecError };

const utf8Encoder = new TextEncoder();
const utf8Decoder = new TextDecoder('utf-8', { fatal: true });
const MAX_U64 = 0xffff_ffff_ffff_ffffn;
const MAX_SAFE_BIGINT = BigInt(Number.MAX_SAFE_INTEGER);

function isValidHex(raw: string, exactChars?: number): boolean {
  if (raw.length === 0 || raw.length % 2 !== 0) return false;
  if (exactChars !== undefined && raw.length !== exactChars) return false;
  return /^[0-9a-fA-F]+$/.test(raw);
}

function toBigUint64(value: number | bigint, frameType: number, field: string): bigint {
  if (typeof value === 'bigint') {
    if (value < 0n || value > MAX_U64) {
      throw new BodyLinkCodecError('invalid_payload', `trường '${field}' ngoài miền u64`, frameType);
    }
    return value;
  }
  if (!Number.isFinite(value) || !Number.isInteger(value) || value < 0) {
    throw new BodyLinkCodecError('invalid_payload', `trường '${field}' phải là số nguyên không âm`, frameType);
  }
  return BigInt(value);
}

function fromBigUint64(value: bigint): number | bigint {
  return value <= MAX_SAFE_BIGINT ? Number(value) : value;
}

function assertNonEmpty(op: number, field: string, val: unknown): asserts val is string {
  if (typeof val !== 'string' || val.trim().length === 0) {
    throw new BodyLinkCodecError('invalid_payload', `trường '${field}' không được rỗng`, op);
  }
}

function normalizeViseme(raw: unknown): VisemeKind {
  switch (raw) {
    case 'aa':
    case 'ee':
    case 'ih':
    case 'oh':
    case 'ou':
    case 'nil':
      return raw;
    default:
      return 'nil';
  }
}

function sortJsonKeys(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(sortJsonKeys);
  }
  if (value !== null && typeof value === 'object') {
    const out: Record<string, unknown> = {};
    for (const key of Object.keys(value as Record<string, unknown>).sort()) {
      const entry = (value as Record<string, unknown>)[key];
      if (entry !== undefined) {
        out[key] = sortJsonKeys(entry);
      }
    }
    return out;
  }
  return value;
}

function encodeJsonPayload(op: FrameTypeCode, obj: unknown): Uint8Array {
  const bytes = utf8Encoder.encode(JSON.stringify(obj));
  const max = maxPayloadBytesForFrameType(op);
  if (bytes.byteLength > max) {
    throw new BodyLinkCodecError('payload_too_large', `Payload vượt trần ${max} byte`, op);
  }
  return bytes;
}

function decodeJsonPayload<T>(op: FrameTypeCode, payload: Uint8Array): T {
  let text: string;
  try {
    text = utf8Decoder.decode(payload);
  } catch (err) {
    throw new BodyLinkCodecError('invalid_json', `UTF-8 không hợp lệ: ${String(err)}`, op);
  }
  try {
    return JSON.parse(text) as T;
  } catch (err) {
    throw new BodyLinkCodecError('invalid_json', `JSON không hợp lệ: ${String(err)}`, op);
  }
}

function frameTypeForMessage(message: BodyLinkMessage): FrameTypeCode {
  switch (message.type) {
    case 'mic_in':
      return FrameType.MIC_IN;
    case 'speaker_out':
      return FrameType.SPEAKER_OUT;
    case 'flush':
      return FrameType.FLUSH;
    case 'ack_playing':
      return FrameType.ACK_PLAYING;
    case 'viseme':
      return FrameType.VISEME;
    case 'hello':
      return FrameType.HELLO;
    case 'hello_ack':
      return FrameType.HELLO_ACK;
    case 'ping':
      return FrameType.PING;
    case 'pong':
      return FrameType.PONG;
    case 'error':
      return FrameType.ERROR;
    case 'pair_start':
      return FrameType.PAIR_START;
    case 'pair_challenge':
      return FrameType.PAIR_CHALLENGE;
    case 'pair_confirm':
      return FrameType.PAIR_CONFIRM;
    case 'pair_result':
      return FrameType.PAIR_RESULT;
    case 'state':
      return FrameType.STATE;
    case 'presence':
      return FrameType.PRESENCE;
    case 'mic_status':
      return FrameType.MIC_STATUS;
    case 'mcp_message':
      return FrameType.MCP_MESSAGE;
  }
}

function encodeMessagePayload(message: BodyLinkMessage): Uint8Array {
  switch (message.type) {
    case 'mic_in': {
      const op = FrameType.MIC_IN;
      const d = message.data;
      if (d.samples.length === 0) {
        throw new BodyLinkCodecError('invalid_payload_length', 'cần >= 10 byte (>= 1 mẫu i16)', op);
      }
      const byteLen = 8 + d.samples.length * 2;
      if (byteLen > MAX_MIC_IN_PAYLOAD_BYTES) {
        throw new BodyLinkCodecError('payload_too_large', `MIC_IN vượt trần ${MAX_MIC_IN_PAYLOAD_BYTES}`, op);
      }
      const ts = toBigUint64(d.timestamp_ms, op, 'timestamp_ms');
      const buf = new Uint8Array(byteLen);
      const view = new DataView(buf.buffer);
      view.setBigUint64(0, ts, true);
      for (let i = 0; i < d.samples.length; i += 1) {
        view.setInt16(8 + i * 2, d.samples[i], true);
      }
      return buf;
    }

    case 'speaker_out': {
      const op = FrameType.SPEAKER_OUT;
      const d = message.data;
      if (!Number.isInteger(d.sample_rate) || d.sample_rate <= 0) {
        throw new BodyLinkCodecError('invalid_payload', 'sample_rate phải > 0', op);
      }
      if (d.samples.length === 0) {
        throw new BodyLinkCodecError('invalid_payload_length', 'cần >= 14 byte (>= 1 mẫu i16)', op);
      }
      const byteLen = 12 + d.samples.length * 2;
      if (byteLen > MAX_SPEAKER_OUT_PAYLOAD_BYTES) {
        throw new BodyLinkCodecError(
          'payload_too_large',
          `SPEAKER_OUT vượt trần ${MAX_SPEAKER_OUT_PAYLOAD_BYTES}`,
          op
        );
      }
      const buf = new Uint8Array(byteLen);
      const view = new DataView(buf.buffer);
      view.setUint32(0, d.turn_epoch >>> 0, true);
      view.setUint32(4, d.chunk_seq >>> 0, true);
      view.setUint32(8, d.sample_rate >>> 0, true);
      for (let i = 0; i < d.samples.length; i += 1) {
        view.setInt16(12 + i * 2, d.samples[i], true);
      }
      return buf;
    }

    case 'flush': {
      const op = FrameType.FLUSH;
      const reasonByte = FLUSH_REASON_TO_BYTE[message.data.reason];
      if (reasonByte === undefined) {
        throw new BodyLinkCodecError('invalid_payload', 'reason của FLUSH không hợp lệ', op);
      }
      const buf = new Uint8Array(5);
      const view = new DataView(buf.buffer);
      view.setUint32(0, message.data.min_turn_epoch >>> 0, true);
      buf[4] = reasonByte;
      return buf;
    }

    case 'ack_playing': {
      const buf = new Uint8Array(8);
      const view = new DataView(buf.buffer);
      view.setUint32(0, message.data.turn_epoch >>> 0, true);
      view.setUint32(4, message.data.played_seq_id >>> 0, true);
      return buf;
    }

    case 'ping':
    case 'pong': {
      const op = message.type === 'ping' ? FrameType.PING : FrameType.PONG;
      const nonce = toBigUint64(message.data.nonce, op, 'nonce');
      const ts = toBigUint64(message.data.timestamp_ms, op, 'timestamp_ms');
      const buf = new Uint8Array(16);
      const view = new DataView(buf.buffer);
      view.setBigUint64(0, nonce, true);
      view.setBigUint64(8, ts, true);
      return buf;
    }

    case 'viseme': {
      const op = FrameType.VISEME;
      const d = message.data;
      validateVisemeData(d, op);
      return encodeJsonPayload(op, {
        turn_epoch: d.turn_epoch >>> 0,
        base_seq_id: d.base_seq_id >>> 0,
        visemes: d.visemes.map((c) => ({ v: c.v, t_ms: c.t_ms })),
      });
    }

    case 'hello': {
      const op = FrameType.HELLO;
      const d = message.data;
      if (d.protocol_major !== PROTOCOL_VERSION_MAJOR) {
        throw new BodyLinkCodecError('unsupported_version', `version ${d.protocol_major} không hỗ trợ`, op);
      }
      assertNonEmpty(op, 'device_id', d.device_id);
      return encodeJsonPayload(op, {
        protocol_major: d.protocol_major,
        protocol_minor: d.protocol_minor,
        device_id: d.device_id,
        device_name: d.device_name,
        auth_token: d.auth_token,
        capabilities: d.capabilities ?? [],
      });
    }

    case 'hello_ack': {
      const op = FrameType.HELLO_ACK;
      const d = message.data;
      if (d.protocol_major !== PROTOCOL_VERSION_MAJOR) {
        throw new BodyLinkCodecError('unsupported_version', `version ${d.protocol_major} không hỗ trợ`, op);
      }
      assertNonEmpty(op, 'server_id', d.server_id);
      if (d.heartbeat_interval_ms <= 0 || d.max_payload_bytes <= 0) {
        throw new BodyLinkCodecError('invalid_payload', 'heartbeat_interval_ms và max_payload_bytes phải > 0', op);
      }
      return encodeJsonPayload(op, {
        protocol_major: d.protocol_major,
        protocol_minor: d.protocol_minor,
        server_id: d.server_id,
        heartbeat_interval_ms: d.heartbeat_interval_ms,
        max_payload_bytes: d.max_payload_bytes,
        capabilities: d.capabilities ?? [],
      });
    }

    case 'error': {
      const d = message.data;
      const obj: Record<string, unknown> = {
        code: d.code,
        message: d.message,
        fatal: d.fatal,
      };
      if (d.ref_seq_id !== undefined) {
        obj.ref_seq_id = d.ref_seq_id >>> 0;
      }
      return encodeJsonPayload(FrameType.ERROR, obj);
    }

    case 'pair_start': {
      const op = FrameType.PAIR_START;
      const d = message.data;
      if (d.protocol_major !== PROTOCOL_VERSION_MAJOR) {
        throw new BodyLinkCodecError('unsupported_version', `version ${d.protocol_major} không hỗ trợ`, op);
      }
      assertNonEmpty(op, 'device_id', d.device_id);
      if (!isValidHex(d.spake_msg_a)) {
        throw new BodyLinkCodecError('invalid_payload', 'spake_msg_a phải là chuỗi hex chẵn khác rỗng', op);
      }
      return encodeJsonPayload(op, {
        protocol_major: d.protocol_major,
        device_id: d.device_id,
        device_name: d.device_name,
        spake_msg_a: d.spake_msg_a,
      });
    }

    case 'pair_challenge': {
      const op = FrameType.PAIR_CHALLENGE;
      if (!isValidHex(message.data.spake_msg_b)) {
        throw new BodyLinkCodecError('invalid_payload', 'spake_msg_b phải là chuỗi hex chẵn khác rỗng', op);
      }
      return encodeJsonPayload(op, { spake_msg_b: message.data.spake_msg_b });
    }

    case 'pair_confirm': {
      const op = FrameType.PAIR_CONFIRM;
      if (!isValidHex(message.data.client_confirm, 64)) {
        throw new BodyLinkCodecError('invalid_payload', 'client_confirm phải là 64 ký tự hex', op);
      }
      return encodeJsonPayload(op, { client_confirm: message.data.client_confirm });
    }

    case 'pair_result': {
      const op = FrameType.PAIR_RESULT;
      const d = message.data;
      validatePairResult(d, op);
      return encodeJsonPayload(op, {
        accepted: d.accepted,
        device_id: d.device_id,
        device_token: d.device_token,
        pinned_cert_sha256: d.pinned_cert_sha256,
        server_confirm: d.server_confirm,
      });
    }

    case 'state': {
      const d = message.data;
      const obj: Record<string, unknown> = {
        state: d.state,
        turn_epoch: d.turn_epoch >>> 0,
      };
      if (d.detail !== undefined) {
        obj.detail = d.detail;
      }
      return encodeJsonPayload(FrameType.STATE, obj);
    }

    case 'presence': {
      const op = FrameType.PRESENCE;
      const d = message.data;
      if (d.confidence !== undefined && (!Number.isFinite(d.confidence) || d.confidence < 0 || d.confidence > 1)) {
        throw new BodyLinkCodecError('invalid_payload', 'confidence phải nằm trong [0.0, 1.0]', op);
      }
      const obj: Record<string, unknown> = {
        state: d.state,
        source: d.source,
      };
      if (d.confidence !== undefined) {
        obj.confidence = d.confidence;
      }
      obj.timestamp_ms = Number(toBigUint64(d.timestamp_ms, op, 'timestamp_ms'));
      return encodeJsonPayload(op, obj);
    }

    case 'mic_status': {
      const op = FrameType.MIC_STATUS;
      const d = message.data;
      if (typeof d.mic_muted !== 'boolean') {
        throw new BodyLinkCodecError('invalid_payload', 'mic_muted phải là boolean', op);
      }
      const seq = toBigUint64(d.seq, op, 'seq');
      if (seq < 1n) {
        throw new BodyLinkCodecError('invalid_payload', 'seq trong MIC_STATUS phải >= 1', op);
      }
      return encodeJsonPayload(op, {
        mic_muted: d.mic_muted,
        seq: Number(seq),
      });
    }

    case 'mcp_message': {
      const op = FrameType.MCP_MESSAGE;
      validateMcpPayload(message.data.payload, op);
      return encodeJsonPayload(op, sortJsonKeys(message.data.payload));
    }
  }
}

function validateVisemeData(d: VisemeData, op: number): void {
  if (!Array.isArray(d.visemes) || d.visemes.length === 0) {
    throw new BodyLinkCodecError('invalid_payload', 'danh sách visemes không được rỗng', op);
  }
  if (d.visemes[0].t_ms !== 0) {
    throw new BodyLinkCodecError('invalid_payload', 'mốc đầu tiên trong visemes phải có t_ms = 0', op);
  }
  for (let i = 1; i < d.visemes.length; i += 1) {
    if (d.visemes[i].t_ms <= d.visemes[i - 1].t_ms) {
      throw new BodyLinkCodecError('invalid_payload', 't_ms trong visemes phải tăng ngặt', op);
    }
  }
}

function validatePairResult(d: PairResultData, op: number): void {
  if (!isValidHex(d.pinned_cert_sha256, 64)) {
    throw new BodyLinkCodecError('invalid_payload', 'pinned_cert_sha256 phải là 64 ký tự hex', op);
  }
  if (!isValidHex(d.server_confirm, 64)) {
    throw new BodyLinkCodecError('invalid_payload', 'server_confirm phải là 64 ký tự hex', op);
  }
  if (d.accepted) {
    assertNonEmpty(op, 'device_id', d.device_id);
    if (!isValidHex(d.device_token, 64)) {
      throw new BodyLinkCodecError('invalid_payload', 'device_token phải là 64 ký tự hex', op);
    }
  }
}

function validateMcpPayload(payload: unknown, op: number): asserts payload is Record<string, unknown> {
  if (payload === null || typeof payload !== 'object' || Array.isArray(payload)) {
    throw new BodyLinkCodecError('invalid_payload', 'MCP_MESSAGE v1 chỉ nhận JSON-RPC 2.0 object đơn', op);
  }
  if ((payload as Record<string, unknown>).jsonrpc !== '2.0') {
    throw new BodyLinkCodecError('invalid_payload', 'thiếu trường jsonrpc="2.0"', op);
  }
}

/** Mã hoá trọn gói một thông điệp Body Link v1 thành khung dây dẫn 12 + N byte. */
export function encodeEnvelope(seqId: number, message: BodyLinkMessage): Uint8Array<ArrayBuffer> {
  const frameType = frameTypeForMessage(message);
  const payload = encodeMessagePayload(message);
  const max = maxPayloadBytesForFrameType(frameType);
  if (payload.byteLength > max) {
    throw new BodyLinkCodecError('payload_too_large', `Payload ${payload.byteLength} > ${max}`, frameType);
  }

  const out = new Uint8Array(HEADER_BYTES + payload.byteLength);
  const view = new DataView(out.buffer);
  out[0] = PROTOCOL_VERSION_MAJOR;
  out[1] = frameType;
  view.setUint16(2, 0, true); // flags = 0x0000
  view.setUint32(4, seqId >>> 0, true);
  view.setUint32(8, payload.byteLength >>> 0, true);
  out.set(payload, HEADER_BYTES);
  return out;
}

/** Giải mã một khung hoàn chỉnh từ đầu buffer `src` (không tiêu thụ nếu khung cụt). */
export function decodeEnvelopeFromBuffer(src: Uint8Array): StreamDecodeResult {
  if (src.byteLength < HEADER_BYTES) {
    return { status: 'incomplete' };
  }

  const view = new DataView(src.buffer, src.byteOffset, src.byteLength);
  const version = src[0];
  if (version !== PROTOCOL_VERSION_MAJOR) {
    return {
      status: 'error',
      error: new BodyLinkCodecError('unsupported_version', `phiên bản ${version} không được hỗ trợ`),
    };
  }

  const opcodeByte = src[1];
  const opName = frameTypeName(opcodeByte);
  if (opName === null) {
    return {
      status: 'error',
      error: new BodyLinkCodecError('unknown_opcode', `opcode 0x${opcodeByte.toString(16)} không xác định`, opcodeByte),
    };
  }
  const frameType = opcodeByte as FrameTypeCode;

  const flags = view.getUint16(2, true);
  if (flags !== 0) {
    return {
      status: 'error',
      error: new BodyLinkCodecError('non_zero_flags', `flags 0x${flags.toString(16)} phải bằng 0`, frameType),
    };
  }

  const seqId = view.getUint32(4, true);
  const payloadLen = view.getUint32(8, true);
  const maxLen = maxPayloadBytesForFrameType(frameType);

  if (payloadLen > MAX_PAYLOAD_BYTES || payloadLen > maxLen) {
    const fixedSizeOp =
      frameType === FrameType.FLUSH ||
      frameType === FrameType.ACK_PLAYING ||
      frameType === FrameType.PING ||
      frameType === FrameType.PONG;
    if (fixedSizeOp && payloadLen <= MAX_PAYLOAD_BYTES) {
      return {
        status: 'error',
        error: new BodyLinkCodecError(
          'invalid_payload_length',
          `payload ${payloadLen} byte không khớp gói kích thước cố định`,
          frameType
        ),
      };
    }
    return {
      status: 'error',
      error: new BodyLinkCodecError('payload_too_large', `payload_len ${payloadLen} vượt trần ${maxLen}`, frameType),
    };
  }

  if (src.byteLength < HEADER_BYTES + payloadLen) {
    return { status: 'incomplete' };
  }

  const payload = src.subarray(HEADER_BYTES, HEADER_BYTES + payloadLen);
  try {
    const message = decodeMessagePayload(frameType, payload);
    return {
      status: 'ok',
      envelope: {
        seq_id: seqId,
        frame_type: opName,
        message,
      },
      consumed: HEADER_BYTES + payloadLen,
    };
  } catch (err) {
    const codecErr =
      err instanceof BodyLinkCodecError
        ? err
        : new BodyLinkCodecError('invalid_payload', String(err), frameType);
    return { status: 'error', error: codecErr };
  }
}

/** Giải mã một WebSocket binary message đơn lẻ, ném `BodyLinkCodecError` nếu cụt hoặc sai khung. */
export function decodeEnvelope(bytes: Uint8Array | ArrayBuffer): BodyLinkEnvelope {
  const buf = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  const res = decodeEnvelopeFromBuffer(buf);
  if (res.status === 'incomplete') {
    throw new BodyLinkCodecError('invalid_payload_length', 'khung bị cụt trong gói đơn');
  }
  if (res.status === 'error') {
    throw res.error;
  }
  if (res.consumed !== buf.byteLength) {
    throw new BodyLinkCodecError('invalid_payload_length', 'dữ liệu dư sau khung hoàn chỉnh');
  }
  return res.envelope;
}

function decodeMessagePayload(op: FrameTypeCode, payload: Uint8Array): BodyLinkMessage {
  const view = new DataView(payload.buffer, payload.byteOffset, payload.byteLength);

  switch (op) {
    case FrameType.MIC_IN: {
      if (payload.byteLength < 10 || (payload.byteLength - 8) % 2 !== 0) {
        throw new BodyLinkCodecError('invalid_payload_length', `MIC_IN độ dài ${payload.byteLength} không hợp lệ`, op);
      }
      const timestampMs = fromBigUint64(view.getBigUint64(0, true));
      const count = (payload.byteLength - 8) / 2;
      const samples: number[] = new Array(count);
      for (let i = 0; i < count; i += 1) {
        samples[i] = view.getInt16(8 + i * 2, true);
      }
      return { type: 'mic_in', data: { timestamp_ms: timestampMs, samples } };
    }

    case FrameType.SPEAKER_OUT: {
      if (payload.byteLength < 14 || (payload.byteLength - 12) % 2 !== 0) {
        throw new BodyLinkCodecError('invalid_payload_length', `SPEAKER_OUT độ dài ${payload.byteLength} không hợp lệ`, op);
      }
      const turnEpoch = view.getUint32(0, true);
      const chunkSeq = view.getUint32(4, true);
      const sampleRate = view.getUint32(8, true);
      if (sampleRate <= 0) {
        throw new BodyLinkCodecError('invalid_payload', 'sample_rate phải > 0', op);
      }
      const count = (payload.byteLength - 12) / 2;
      const samples: number[] = new Array(count);
      for (let i = 0; i < count; i += 1) {
        samples[i] = view.getInt16(12 + i * 2, true);
      }
      return {
        type: 'speaker_out',
        data: { turn_epoch: turnEpoch, chunk_seq: chunkSeq, sample_rate: sampleRate, samples },
      };
    }

    case FrameType.FLUSH: {
      if (payload.byteLength !== 5) {
        throw new BodyLinkCodecError('invalid_payload_length', 'FLUSH phải đúng 5 byte', op);
      }
      const minTurnEpoch = view.getUint32(0, true);
      const reason = BYTE_TO_FLUSH_REASON[payload[4]];
      if (!reason) {
        throw new BodyLinkCodecError('invalid_payload', `reason ${payload[4]} không hợp lệ`, op);
      }
      return { type: 'flush', data: { min_turn_epoch: minTurnEpoch, reason } };
    }

    case FrameType.ACK_PLAYING: {
      if (payload.byteLength !== 8) {
        throw new BodyLinkCodecError('invalid_payload_length', 'ACK_PLAYING phải đúng 8 byte', op);
      }
      return {
        type: 'ack_playing',
        data: {
          turn_epoch: view.getUint32(0, true),
          played_seq_id: view.getUint32(4, true),
        },
      };
    }

    case FrameType.PING:
    case FrameType.PONG: {
      if (payload.byteLength !== 16) {
        throw new BodyLinkCodecError('invalid_payload_length', 'PING/PONG phải đúng 16 byte', op);
      }
      const data: HeartbeatData = {
        nonce: fromBigUint64(view.getBigUint64(0, true)),
        timestamp_ms: fromBigUint64(view.getBigUint64(8, true)),
      };
      return op === FrameType.PING ? { type: 'ping', data } : { type: 'pong', data };
    }

    case FrameType.VISEME: {
      const raw = decodeJsonPayload<{
        turn_epoch: number;
        base_seq_id: number;
        visemes: Array<{ v: unknown; t_ms: number }>;
      }>(op, payload);
      const normalized: VisemeData = {
        turn_epoch: raw.turn_epoch,
        base_seq_id: raw.base_seq_id,
        visemes: (raw.visemes ?? []).map((c) => ({ v: normalizeViseme(c.v), t_ms: c.t_ms })),
      };
      validateVisemeData(normalized, op);
      return { type: 'viseme', data: normalized };
    }

    case FrameType.HELLO: {
      const raw = decodeJsonPayload<HelloData>(op, payload);
      if (raw.protocol_major !== PROTOCOL_VERSION_MAJOR) {
        throw new BodyLinkCodecError('unsupported_version', `version ${raw.protocol_major} không hỗ trợ`, op);
      }
      assertNonEmpty(op, 'device_id', raw.device_id);
      return {
        type: 'hello',
        data: {
          protocol_major: raw.protocol_major,
          protocol_minor: raw.protocol_minor,
          device_id: raw.device_id,
          device_name: raw.device_name,
          auth_token: raw.auth_token,
          capabilities: raw.capabilities ?? [],
        },
      };
    }

    case FrameType.HELLO_ACK: {
      const raw = decodeJsonPayload<HelloAckData>(op, payload);
      if (raw.protocol_major !== PROTOCOL_VERSION_MAJOR) {
        throw new BodyLinkCodecError('unsupported_version', `version ${raw.protocol_major} không hỗ trợ`, op);
      }
      assertNonEmpty(op, 'server_id', raw.server_id);
      if (!raw.heartbeat_interval_ms || raw.heartbeat_interval_ms <= 0 || !raw.max_payload_bytes || raw.max_payload_bytes <= 0) {
        throw new BodyLinkCodecError('invalid_payload', 'heartbeat_interval_ms và max_payload_bytes phải > 0', op);
      }
      return {
        type: 'hello_ack',
        data: {
          protocol_major: raw.protocol_major,
          protocol_minor: raw.protocol_minor,
          server_id: raw.server_id,
          heartbeat_interval_ms: raw.heartbeat_interval_ms,
          max_payload_bytes: raw.max_payload_bytes,
          capabilities: raw.capabilities ?? [],
        },
      };
    }

    case FrameType.ERROR: {
      const raw = decodeJsonPayload<ErrorData>(op, payload);
      return { type: 'error', data: raw };
    }

    case FrameType.PAIR_START: {
      const raw = decodeJsonPayload<PairStartData>(op, payload);
      if (raw.protocol_major !== PROTOCOL_VERSION_MAJOR) {
        throw new BodyLinkCodecError('unsupported_version', `version ${raw.protocol_major} không hỗ trợ`, op);
      }
      assertNonEmpty(op, 'device_id', raw.device_id);
      if (!isValidHex(raw.spake_msg_a)) {
        throw new BodyLinkCodecError('invalid_payload', 'spake_msg_a phải là chuỗi hex chẵn', op);
      }
      return { type: 'pair_start', data: raw };
    }

    case FrameType.PAIR_CHALLENGE: {
      const raw = decodeJsonPayload<PairChallengeData>(op, payload);
      if (!isValidHex(raw.spake_msg_b)) {
        throw new BodyLinkCodecError('invalid_payload', 'spake_msg_b phải là chuỗi hex chẵn', op);
      }
      return { type: 'pair_challenge', data: raw };
    }

    case FrameType.PAIR_CONFIRM: {
      const raw = decodeJsonPayload<PairConfirmData>(op, payload);
      if (!isValidHex(raw.client_confirm, 64)) {
        throw new BodyLinkCodecError('invalid_payload', 'client_confirm phải là 64 ký tự hex', op);
      }
      return { type: 'pair_confirm', data: raw };
    }

    case FrameType.PAIR_RESULT: {
      const raw = decodeJsonPayload<PairResultData>(op, payload);
      validatePairResult(raw, op);
      return { type: 'pair_result', data: raw };
    }

    case FrameType.STATE: {
      const raw = decodeJsonPayload<StateData>(op, payload);
      return { type: 'state', data: raw };
    }

    case FrameType.PRESENCE: {
      const raw = decodeJsonPayload<PresenceData>(op, payload);
      if (raw.confidence !== undefined && (!Number.isFinite(raw.confidence) || raw.confidence < 0 || raw.confidence > 1)) {
        throw new BodyLinkCodecError('invalid_payload', 'confidence phải trong [0.0, 1.0]', op);
      }
      return { type: 'presence', data: raw };
    }

    case FrameType.MIC_STATUS: {
      const raw = decodeJsonPayload<MicStatusData>(op, payload);
      if (typeof raw.mic_muted !== 'boolean') {
        throw new BodyLinkCodecError('invalid_payload', 'mic_muted phải là boolean', op);
      }
      const seq = toBigUint64(raw.seq, op, 'seq');
      if (seq < 1n) {
        throw new BodyLinkCodecError('invalid_payload', 'seq trong MIC_STATUS phải >= 1', op);
      }
      return {
        type: 'mic_status',
        data: {
          mic_muted: raw.mic_muted,
          seq: fromBigUint64(seq),
        },
      };
    }

    case FrameType.MCP_MESSAGE: {
      const raw = decodeJsonPayload<Record<string, unknown>>(op, payload);
      validateMcpPayload(raw, op);
      return { type: 'mcp_message', data: { payload: raw } };
    }
  }
}
