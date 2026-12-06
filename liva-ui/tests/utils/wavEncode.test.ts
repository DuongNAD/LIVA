import { describe, expect, it } from 'vitest';
import {
  concatFloat32Chunks,
  encodePcm16MonoWav,
  isValidWavHeader,
  MAX_CLONE_WAV_BYTES,
  MAX_VOICE_NAME_LEN,
  uint8ToBase64,
  validateVoiceCloneName,
  validateWavBytes,
} from '../../src/utils/wavEncode';

describe('wavEncode helpers (D25 / QD-U17B)', () => {
  it('encodes mono Float32 PCM samples into a valid 16-bit RIFF/WAVE buffer with clamping', () => {
    const samples = new Float32Array([-1.5, -1.0, 0, 0.5, 1.0, 2.0, Number.NaN]);
    const wav = encodePcm16MonoWav(samples, 16000);

    expect(wav.byteLength).toBe(44 + samples.length * 2);
    expect(isValidWavHeader(wav)).toBe(true);

    const view = new DataView(wav.buffer, wav.byteOffset, wav.byteLength);
    expect(view.getUint16(20, true)).toBe(1); // PCM
    expect(view.getUint16(22, true)).toBe(1); // Mono
    expect(view.getUint32(24, true)).toBe(16000);
    expect(view.getUint16(34, true)).toBe(16);
    expect(view.getUint32(40, true)).toBe(samples.length * 2);

    // Clamped sample checks
    expect(view.getInt16(44, true)).toBe(-32768);
    expect(view.getInt16(46, true)).toBe(-32768);
    expect(view.getInt16(48, true)).toBe(0);
    expect(view.getInt16(52, true)).toBe(32767);
    expect(view.getInt16(54, true)).toBe(32767);
    expect(view.getInt16(56, true)).toBe(0); // NaN -> 0
  });

  it('concatenates Float32 chunks and converts bytes to standard Base64 round-trip', () => {
    const merged = concatFloat32Chunks([
      new Float32Array([0.1, 0.2]),
      new Float32Array([-0.3]),
    ]);
    expect(merged.length).toBe(3);
    expect(merged[0]).toBeCloseTo(0.1, 5);
    expect(merged[2]).toBeCloseTo(-0.3, 5);

    const wav = encodePcm16MonoWav(merged, 24000);
    const b64 = uint8ToBase64(wav);
    const decoded = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    expect(Array.from(decoded)).toEqual(Array.from(wav));
  });

  it('validates custom voice names matching Rust enroll.rs rules', () => {
    expect(validateVoiceCloneName('Giọng Của Tôi 01')).toBeNull();
    expect(validateVoiceCloneName('   ')).toContain('trống');
    expect(validateVoiceCloneName('a'.repeat(MAX_VOICE_NAME_LEN))).toBeNull();
    expect(validateVoiceCloneName('a'.repeat(MAX_VOICE_NAME_LEN + 1))).toContain('quá dài');
    expect(validateVoiceCloneName('bad/name')).toContain('không hợp lệ');
    expect(validateVoiceCloneName('bad\\name')).toContain('không hợp lệ');
    expect(validateVoiceCloneName('bad\x00name')).toContain('không hợp lệ');
  });

  it('validates WAV headers and 10 MB size ceiling', () => {
    expect(validateWavBytes(null)).toContain('Chưa có mẫu');
    expect(validateWavBytes(new Uint8Array(0))).toContain('Chưa có mẫu');
    expect(validateWavBytes(new Uint8Array([1, 2, 3, 4]))).toContain('WAV');

    const badHeader = new Uint8Array(64);
    badHeader.set([0x4f, 0x67, 0x67, 0x53]); // OggS
    expect(isValidWavHeader(badHeader)).toBe(false);
    expect(validateWavBytes(badHeader)).toContain('RIFF/WAVE');

    const valid = encodePcm16MonoWav(new Float32Array(32), 16000);
    expect(validateWavBytes(valid)).toBeNull();

    // Oversized fake buffer with valid RIFF/WAVE magic
    const huge = new Uint8Array(MAX_CLONE_WAV_BYTES + 1);
    huge.set(valid.subarray(0, 44), 0);
    expect(validateWavBytes(huge)).toContain('10 MB');
  });
});
