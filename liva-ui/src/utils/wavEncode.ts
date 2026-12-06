/**
 * Pure WAV encoding, base64 conversion, and input validation helpers for
 * local VieNeu voice cloning (D25 / QD-U17B).
 *
 * Constants mirror `liva-native-core/src/tts/vieneu/enroll.rs` so invalid
 * inputs are rejected immediately in the UI before crossing Tauri IPC.
 */

export const MAX_CLONE_WAV_BYTES = 10 * 1024 * 1024; // 10 MiB (MAX_WAV_BYTES)
export const MAX_VOICE_NAME_LEN = 40; // MAX_VOICE_NAME_LEN
export const MAX_VOICE_DESC_LEN = 200; // commands/voice.rs .take(200)
export const MIN_CLONE_SECS = 1.5; // MIN_SPEECH_SECS
export const MAX_CLONE_SECS = 30.0; // MAX_INPUT_SECS

const WAV_HEADER_BYTES = 44;

/**
 * Checks whether a buffer starts with a valid RIFF/WAVE header (`>= 44` bytes).
 */
export function isValidWavHeader(bytes: Uint8Array): boolean {
  if (bytes.byteLength < WAV_HEADER_BYTES) return false;
  // "RIFF"
  if (bytes[0] !== 0x52 || bytes[1] !== 0x49 || bytes[2] !== 0x46 || bytes[3] !== 0x46) {
    return false;
  }
  // "WAVE"
  if (bytes[8] !== 0x57 || bytes[9] !== 0x41 || bytes[10] !== 0x56 || bytes[11] !== 0x45) {
    return false;
  }
  return true;
}

/**
 * Encodes mono float32 PCM samples (`[-1, 1]`) into a standard 16-bit PCM WAV buffer.
 */
export function encodePcm16MonoWav(samples: Float32Array, sampleRate: number): Uint8Array {
  const safeRate = Math.max(8000, Math.round(sampleRate || 16000));
  const dataBytes = samples.length * 2;
  const buffer = new ArrayBuffer(WAV_HEADER_BYTES + dataBytes);
  const view = new DataView(buffer);

  const writeAscii = (offset: number, text: string) => {
    for (let i = 0; i < text.length; i++) {
      view.setUint8(offset + i, text.charCodeAt(i));
    }
  };

  writeAscii(0, 'RIFF');
  view.setUint32(4, 36 + dataBytes, true);
  writeAscii(8, 'WAVE');
  writeAscii(12, 'fmt ');
  view.setUint32(16, 16, true); // PCM fmt chunk size
  view.setUint16(20, 1, true); // AudioFormat = 1 (PCM)
  view.setUint16(22, 1, true); // NumChannels = 1 (mono)
  view.setUint32(24, safeRate, true); // SampleRate
  view.setUint32(28, safeRate * 2, true); // ByteRate = SampleRate * 1 * 2
  view.setUint16(32, 2, true); // BlockAlign = 2
  view.setUint16(34, 16, true); // BitsPerSample = 16
  writeAscii(36, 'data');
  view.setUint32(40, dataBytes, true);

  let offset = WAV_HEADER_BYTES;
  for (let i = 0; i < samples.length; i++) {
    const raw = samples[i];
    const clamped = Number.isFinite(raw) ? Math.max(-1, Math.min(1, raw)) : 0;
    const pcm16 = clamped < 0 ? Math.round(clamped * 32768) : Math.round(clamped * 32767);
    view.setInt16(offset, pcm16, true);
    offset += 2;
  }

  return new Uint8Array(buffer);
}

/**
 * Concatenates multiple Float32Array chunks recorded from an AudioContext into one array.
 */
export function concatFloat32Chunks(chunks: readonly Float32Array[]): Float32Array {
  let total = 0;
  for (const chunk of chunks) total += chunk.length;
  const merged = new Float32Array(total);
  let pos = 0;
  for (const chunk of chunks) {
    merged.set(chunk, pos);
    pos += chunk.length;
  }
  return merged;
}

/**
 * Converts a Uint8Array into standard Base64 without blowing the call stack on large WAVs.
 */
export function uint8ToBase64(bytes: Uint8Array): string {
  const CHUNK_SIZE = 0x8000;
  let binary = '';
  for (let i = 0; i < bytes.length; i += CHUNK_SIZE) {
    const slice = bytes.subarray(i, Math.min(i + CHUNK_SIZE, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

/**
 * Mirrors `liva-native-core/src/tts/vieneu/enroll.rs#validate_voice_name`.
 * Returns a Vietnamese error message, or `null` when valid.
 */
export function validateVoiceCloneName(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) {
    return 'Tên giọng không được để trống.';
  }
  const chars = Array.from(trimmed);
  if (chars.length > MAX_VOICE_NAME_LEN) {
    return `Tên giọng quá dài (${chars.length} ký tự, tối đa ${MAX_VOICE_NAME_LEN}).`;
  }
  for (const ch of chars) {
    const code = ch.codePointAt(0) ?? 0;
    const isControl = code <= 0x1f || (code >= 0x7f && code <= 0x9f);
    if (isControl || ch === '/' || ch === '\\' || ch === '\0') {
      return 'Tên giọng chứa ký tự không hợp lệ (không dùng dấu gạch chéo hoặc ký tự điều khiển).';
    }
  }
  return null;
}

/**
 * Validates raw WAV bytes before Base64 encoding and IPC submission.
 * Returns a Vietnamese error message, or `null` when valid.
 */
export function validateWavBytes(bytes: Uint8Array | null): string | null {
  if (!bytes || bytes.byteLength === 0) {
    return 'Chưa có mẫu giọng WAV. Hãy thu âm trực tiếp hoặc chọn tệp .wav.';
  }
  if (bytes.byteLength > MAX_CLONE_WAV_BYTES) {
    const sizeMb = (bytes.byteLength / (1024 * 1024)).toFixed(2);
    return `Tệp WAV quá lớn (${sizeMb} MB, tối đa 10 MB).`;
  }
  if (!isValidWavHeader(bytes)) {
    return 'Tệp không đúng định dạng WAV (thiếu tiêu đề RIFF/WAVE).';
  }
  return null;
}
