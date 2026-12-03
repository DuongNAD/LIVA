import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  CUP_MIC_CHUNK_SAMPLES,
  createCupMicCapture,
  drainPcmChunks,
  resampleAndQuantizePcm16,
} from '../../src/cup/cupMicCapture';

describe('cupMicCapture.ts (M32 — thu & nén PCM 16 kHz cho cốc)', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('resampleAndQuantizePcm16 giữ nguyên tốc độ 16 kHz và kẹp biên độ [-32768, 32767]', () => {
    const input = new Float32Array([0, 0.5, -0.5, 1.8, -1.8, Number.NaN]);
    const out = resampleAndQuantizePcm16(input, 16_000, 16_000);
    expect(out).toBeInstanceOf(Int16Array);
    expect(out.length).toBe(6);
    expect(out[0]).toBe(0);
    expect(out[1]).toBe(Math.round(0.5 * 32767));
    expect(out[2]).toBe(Math.round(-0.5 * 32768));
    expect(out[3]).toBe(32767);
    expect(out[4]).toBe(-32768);
    expect(out[5]).toBe(0);
  });

  it('resampleAndQuantizePcm16 nội suy từ 48 kHz xuống 16 kHz đúng tỉ lệ 3:1', () => {
    const input = new Float32Array(960);
    for (let i = 0; i < input.length; i += 1) {
      input[i] = Math.sin((2 * Math.PI * 440 * i) / 48_000) * 0.4;
    }
    const out = resampleAndQuantizePcm16(input, 48_000, 16_000);
    expect(out.length).toBe(320);
    const maxAbs = out.reduce((m, s) => Math.max(m, Math.abs(s)), 0);
    expect(maxAbs).toBeGreaterThan(10_000);
    expect(maxAbs).toBeLessThan(15_000);
  });

  it('drainPcmChunks cắt đủ khung 320 mẫu và giữ phần dư', () => {
    const buf = Array.from({ length: CUP_MIC_CHUNK_SAMPLES * 2 + 17 }, (_, i) => i);
    const chunks = drainPcmChunks(buf, CUP_MIC_CHUNK_SAMPLES);
    expect(chunks).toHaveLength(2);
    expect(chunks[0]).toHaveLength(CUP_MIC_CHUNK_SAMPLES);
    expect(chunks[1]).toHaveLength(CUP_MIC_CHUNK_SAMPLES);
    expect(buf).toHaveLength(17);
  });

  it('createCupMicCapture trả false an toàn khi thiếu navigator.mediaDevices', async () => {
    vi.stubGlobal('navigator', {});
    const onSamples = vi.fn();
    const cap = createCupMicCapture({ onSamples });
    expect(await cap.start()).toBe(false);
    expect(cap.isCapturing()).toBe(false);
    expect(onSamples).not.toHaveBeenCalled();
  });

  it('createCupMicCapture thu khung 20 ms qua getUserMedia + AudioContext và dọn sạch khi stop()', async () => {
    const stopTrack = vi.fn();
    const disconnectProc = vi.fn();
    const disconnectSrc = vi.fn();
    const disconnectGain = vi.fn();
    const closeCtx = vi.fn().mockResolvedValue(undefined);
    const fakeProc: {
      onaudioprocess: ((ev: AudioProcessingEvent) => void) | null;
      connect: ReturnType<typeof vi.fn>;
      disconnect: ReturnType<typeof vi.fn>;
    } = {
      onaudioprocess: null,
      connect: vi.fn(),
      disconnect: disconnectProc,
    };

    const getUserMedia = vi.fn().mockResolvedValue({
      getTracks: () => [{ stop: stopTrack }],
    });
    vi.stubGlobal('navigator', { mediaDevices: { getUserMedia } });
    vi.stubGlobal(
      'AudioContext',
      vi.fn(function MockAudioContext() {
        return {
          sampleRate: 48_000,
          state: 'suspended',
          resume: vi.fn().mockResolvedValue(undefined),
          close: closeCtx,
          destination: {},
          createMediaStreamSource: vi.fn(() => ({
            connect: vi.fn(),
            disconnect: disconnectSrc,
          })),
          createScriptProcessor: vi.fn(() => fakeProc),
          createGain: vi.fn(() => ({
            gain: { value: 1 },
            connect: vi.fn(),
            disconnect: disconnectGain,
          })),
        };
      }),
    );

    const onSamples = vi.fn();
    const cap = createCupMicCapture({ onSamples });
    expect(await cap.start()).toBe(true);
    expect(cap.isCapturing()).toBe(true);
    expect(getUserMedia).toHaveBeenCalledTimes(1);

    // Phát 960 mẫu @ 48 kHz -> đúng 1 khung 320 mẫu @ 16 kHz
    const input = new Float32Array(960).fill(0.25);
    fakeProc.onaudioprocess?.({
      inputBuffer: { getChannelData: () => input },
    } as unknown as AudioProcessingEvent);

    expect(onSamples).toHaveBeenCalledTimes(1);
    expect(onSamples.mock.calls[0][0]).toHaveLength(320);

    cap.stop();
    expect(cap.isCapturing()).toBe(false);
    expect(stopTrack).toHaveBeenCalledTimes(1);
    expect(disconnectProc).toHaveBeenCalledTimes(1);
    expect(closeCtx).toHaveBeenCalledTimes(1);
  });
});
