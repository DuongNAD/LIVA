import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("vue", () => ({
  onUnmounted: vi.fn(),
}));

vi.mock("../../src/utils/logger", () => ({
  logger: {
    warn: vi.fn(),
  },
}));

import { useSpeakerPlayback } from "../../src/composables/useSpeakerPlayback";
import { logger } from "../../src/utils/logger";

describe("useSpeakerPlayback", () => {
  const decodeAudioData = vi.fn().mockRejectedValue(new Error("not encoded audio"));
  const sources: AudioBufferSourceNodeMock[] = [];
  const gains: GainNodeMock[] = [];
  const analysers: AnalyserNodeMock[] = [];

  class AudioBufferSourceNodeMock {
    buffer: AudioBuffer | null = null;
    onended: (() => void) | null = null;
    connect = vi.fn();
    start = vi.fn();
    stop = vi.fn();
  }

  interface GainNodeMock {
    connect: ReturnType<typeof vi.fn>;
    context: unknown;
    gain: {
      value: number;
      cancelScheduledValues: ReturnType<typeof vi.fn>;
      setTargetAtTime: ReturnType<typeof vi.fn>;
      setValueAtTime: ReturnType<typeof vi.fn>;
      linearRampToValueAtTime: ReturnType<typeof vi.fn>;
    };
  }

  interface AnalyserNodeMock {
    connect: ReturnType<typeof vi.fn>;
    disconnect: ReturnType<typeof vi.fn>;
    fftSize: number;
    smoothingTimeConstant: number;
    frequencyBinCount: number;
    getByteFrequencyData: ReturnType<typeof vi.fn>;
  }

  class AudioContextMock {
    state: AudioContextState = "running";
    currentTime = 0;
    destination = {} as AudioNode;

    decodeAudioData = decodeAudioData;
    resume = vi.fn().mockResolvedValue(undefined);
    close = vi.fn().mockResolvedValue(undefined);
    createAnalyser = vi.fn(() => {
      const analyser: AnalyserNodeMock = {
        connect: vi.fn(),
        disconnect: vi.fn(),
        fftSize: 2048,
        smoothingTimeConstant: 0.8,
        frequencyBinCount: 1024,
        getByteFrequencyData: vi.fn(),
      };
      analysers.push(analyser);
      return analyser;
    });
    createGain = vi.fn(() => {
      const gain: GainNodeMock = {
        connect: vi.fn(),
        context: this,
        gain: {
          value: 1,
          cancelScheduledValues: vi.fn(),
          setTargetAtTime: vi.fn(),
          setValueAtTime: vi.fn(),
          linearRampToValueAtTime: vi.fn(),
        },
      };
      gains.push(gain);
      return gain;
    });
    createBuffer = vi.fn((_channels: number, length: number, sampleRate: number) => ({
      duration: length / sampleRate,
      copyToChannel: vi.fn(),
    }));
    createBufferSource = vi.fn(() => {
      const source = new AudioBufferSourceNodeMock();
      sources.push(source);
      return source;
    });
  }

  beforeEach(() => {
    decodeAudioData.mockClear();
    sources.length = 0;
    gains.length = 0;
    analysers.length = 0;
    vi.stubGlobal("AudioContext", AudioContextMock);
  });

  /** Một chunk PCM hợp lệ: [turn_epoch u32][sample_rate u32][1 mẫu f32]. */
  function pcmChunk(): Uint8Array {
    const payload = new Uint8Array(12);
    const view = new DataView(payload.buffer);
    view.setUint32(0, 7, true);
    view.setUint32(4, 16000, true);
    view.setFloat32(8, 0.5, true);
    return payload;
  }

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("drops malformed OP_SPEAKER_OUT instead of decoding it as MP3", async () => {
    const speaker = useSpeakerPlayback();

    await speaker.enqueueSpeakerPayload(new Uint8Array([0xff, 0xfb, 0x90, 0x64]));

    expect(decodeAudioData).not.toHaveBeenCalled();
    expect(speaker.getContext()).toBeNull();
  });

  it("schedules PCM, drains callbacks, flushes, unblocks, and closes", async () => {
    const onPlaybackStarted = vi.fn();
    const onPlaybackFinished = vi.fn();
    const onQueueDrained = vi.fn();
    const onSourceStarted = vi.fn();
    const speaker = useSpeakerPlayback({
      useMasterGain: true,
      graceTimeoutMs: 0,
      onPlaybackStarted,
      onPlaybackFinished,
      onQueueDrained,
      onSourceStarted,
    });
    const payload = new Uint8Array(12);
    const view = new DataView(payload.buffer);
    view.setUint32(0, 7, true);
    view.setUint32(4, 16000, true);
    view.setFloat32(8, 0.5, true);

    await speaker.enqueueSpeakerPayload(payload);
    expect(speaker.isPlaying()).toBe(true);
    expect(speaker.hasActiveSources()).toBe(true);
    expect(onPlaybackStarted).toHaveBeenCalledOnce();
    expect(onSourceStarted).toHaveBeenCalledOnce();

    speaker.setMasterVolume(0.2);
    sources[0].onended?.();
    expect(speaker.isPlaying()).toBe(false);
    expect(onPlaybackFinished).toHaveBeenCalledOnce();
    expect(onQueueDrained).toHaveBeenCalledOnce();

    await speaker.enqueueSpeakerPayload(payload);
    speaker.flush();
    expect(speaker.isBlocked()).toBe(false);
    expect(sources[1].stop).toHaveBeenCalledOnce();
    speaker.stop();
    expect(speaker.isBlocked()).toBe(true);
    speaker.unblock();
    expect(speaker.isBlocked()).toBe(false);
    speaker.close();
    expect(speaker.getContext()).toBeNull();
  });

  it("applies 15ms linear gain rampdown before stopping audio during barge-in / stop", async () => {
    const speaker = useSpeakerPlayback({ useMasterGain: true });
    await speaker.enqueueSpeakerPayload(pcmChunk());

    expect(sources).toHaveLength(1);
    expect(gains).toHaveLength(1);

    const masterGain = gains[0];
    speaker.stop();

    expect(masterGain.gain.setValueAtTime).toHaveBeenCalledWith(1, 0);
    expect(masterGain.gain.linearRampToValueAtTime).toHaveBeenCalledWith(0, 0.015);
    expect(sources[0].stop).toHaveBeenCalledWith(0.015);
  });

  // ── U24 · lỗi 1: nguồn âm từng mắc song song ─────────────────────────────
  // Bản cũ để lip-sync tự nối `source → analyser → destination` BÊN CẠNH
  // `source → masterGain → destination`. Cùng một buffer về đích hai đường:
  // tiếng to gấp đôi, và `setMasterVolume()` chỉ hạ được một nhánh nên
  // audio_ducking không bao giờ hạ hết. Test này khoá đồ thị về MỘT đường.
  it("nối analyser TRONG chuỗi ra, không mắc song song với masterGain", async () => {
    const speaker = useSpeakerPlayback({ useMasterGain: true, enableAnalyser: true });

    await speaker.enqueueSpeakerPayload(pcmChunk());

    expect(analysers).toHaveLength(1);
    expect(gains).toHaveLength(1);

    // source → analyser (đúng một đích, và KHÔNG phải destination/gain)
    expect(sources[0].connect).toHaveBeenCalledTimes(1);
    expect(sources[0].connect).toHaveBeenCalledWith(analysers[0]);

    // analyser → masterGain → destination
    expect(analysers[0].connect).toHaveBeenCalledTimes(1);
    expect(analysers[0].connect).toHaveBeenCalledWith(gains[0]);
    expect(gains[0].connect).toHaveBeenCalledTimes(1);
    expect(gains[0].connect).toHaveBeenCalledWith(speaker.getContext()!.destination);

    // Hệ quả phải giữ được: mọi đường tới loa đều đi qua masterGain, nên
    // setMasterVolume() hạ được TOÀN BỘ tiếng chứ không còn nhánh lọt.
    const destination = speaker.getContext()!.destination;
    expect(sources[0].connect).not.toHaveBeenCalledWith(destination);
    expect(analysers[0].connect).not.toHaveBeenCalledWith(destination);
  });

  // ── U24 · lỗi 2: analyser từng bị dựng lại mỗi chunk ──────────────────────
  // Chunk được xếp lịch TRƯỚC khi kêu (nextStartTime nằm ở tương lai), nên một
  // analyser dựng lại theo từng chunk sẽ đọc nguồn còn im và làm miệng đóng
  // giữa lượt nói. Analyser phải sống theo AudioContext, không theo chunk.
  it("giữ đúng MỘT analyser qua nhiều chunk, không tháo giữa chừng", async () => {
    const speaker = useSpeakerPlayback({ useMasterGain: true, enableAnalyser: true });

    await speaker.enqueueSpeakerPayload(pcmChunk());
    await speaker.enqueueSpeakerPayload(pcmChunk());
    await speaker.enqueueSpeakerPayload(pcmChunk());

    expect(sources).toHaveLength(3);
    expect(analysers).toHaveLength(1);
    expect(analysers[0].disconnect).not.toHaveBeenCalled();
    expect(speaker.getAnalyser()).toBe(analysers[0]);

    // Cả ba chunk đổ vào cùng một analyser.
    for (const source of sources) {
      expect(source.connect).toHaveBeenCalledWith(analysers[0]);
    }

    // Barge-in dừng nguồn nhưng KHÔNG được phá analyser — phá là đứt tiếng cho
    // lượt sau, vì analyser nay nằm trong chuỗi chứ không còn là nhánh phụ.
    speaker.flush();
    expect(analysers[0].disconnect).not.toHaveBeenCalled();
    expect(speaker.getAnalyser()).toBe(analysers[0]);
  });

  it("không dựng analyser khi enableAnalyser tắt (đường App.vue)", async () => {
    const speaker = useSpeakerPlayback({ useMasterGain: true });

    await speaker.enqueueSpeakerPayload(pcmChunk());

    expect(analysers).toHaveLength(0);
    expect(speaker.getAnalyser()).toBeNull();
    expect(sources[0].connect).toHaveBeenCalledWith(gains[0]);
  });

  it("schedules decoded audio and drops a decode invalidated by flush", async () => {
    const decoded = { duration: 1 } as AudioBuffer;
    decodeAudioData.mockResolvedValueOnce(decoded);
    const speaker = useSpeakerPlayback();
    await speaker.enqueueEncodedAudio(new ArrayBuffer(4));
    expect(sources).toHaveLength(1);

    let resolveDecode!: (buffer: AudioBuffer) => void;
    decodeAudioData.mockReturnValueOnce(new Promise((resolve) => { resolveDecode = resolve; }));
    const pending = speaker.enqueueEncodedAudio(new ArrayBuffer(8));
    speaker.flush();
    resolveDecode(decoded);
    await pending;
    expect(sources).toHaveLength(1);
  });

  it("applies default 40ms pre-roll jitter buffer to first chunk and gapless back-to-back to second chunk", async () => {
    const scheduledChunks: { startTimeSec: number; durationSec: number }[] = [];
    const speaker = useSpeakerPlayback({
      onChunkScheduled: (info) => scheduledChunks.push(info),
    });

    await speaker.enqueueSpeakerPayload(pcmChunk());
    await speaker.enqueueSpeakerPayload(pcmChunk());

    expect(sources).toHaveLength(2);
    // First chunk starts at currentTime (0) + 0.040s calibrated pre-roll
    expect(sources[0].start).toHaveBeenCalledWith(0.04);
    expect(scheduledChunks[0].startTimeSec).toBeCloseTo(0.04);

    // Second chunk starts immediately after first chunk ends: 0.04 + duration (1/16000)
    const expectedSecondStart = 0.04 + 1 / 16000;
    expect(sources[1].start).toHaveBeenCalledWith(expectedSecondStart);
    expect(scheduledChunks[1].startTimeSec).toBeCloseTo(expectedSecondStart);
  });

  it("respects custom preRollBufferSec configuration", async () => {
    const speakerCustom = useSpeakerPlayback({ preRollBufferSec: 0.25 });
    await speakerCustom.enqueueSpeakerPayload(pcmChunk());
    expect(sources[0].start).toHaveBeenCalledWith(0.25);

    sources.length = 0;
    const speakerZero = useSpeakerPlayback({ preRollBufferSec: 0 });
    await speakerZero.enqueueSpeakerPayload(pcmChunk());
    expect(sources[0].start).toHaveBeenCalledWith(0);
  });

  it("holds playing state across 350ms grace period and eliminates second pre-roll on next clause", async () => {
    vi.useFakeTimers();
    try {
      const onPlaybackFinished = vi.fn();
      const speaker = useSpeakerPlayback({ onPlaybackFinished });

      await speaker.enqueueSpeakerPayload(pcmChunk());
      expect(speaker.isPlaying()).toBe(true);
      expect(sources[0].start).toHaveBeenCalledWith(0.04);

      // Chunk 1 finishes playing
      sources[0].onended?.();

      // During 350ms grace period: playing remains true
      expect(speaker.isPlaying()).toBe(true);
      expect(onPlaybackFinished).not.toHaveBeenCalled();

      // Advance 200ms (within grace window): Chunk 2 arrives
      vi.advanceTimersByTime(200);
      await speaker.enqueueSpeakerPayload(pcmChunk());

      // Chunk 2 must NOT add another 40ms pre-roll because playing was kept true
      // It starts immediately after Chunk 1's end: 0.04 + 1/16000
      expect(sources[1].start).toHaveBeenCalledWith(0.04 + 1 / 16000);

      // Chunk 2 ends
      sources[1].onended?.();
      expect(speaker.isPlaying()).toBe(true);

      // Now advance 350ms past the grace timeout
      vi.advanceTimersByTime(350);
      expect(speaker.isPlaying()).toBe(false);
      expect(onPlaybackFinished).toHaveBeenCalledOnce();
    } finally {
      vi.useRealTimers();
    }
  });

  // ── N23c: voice:ack_playing khi chunk phát hết tự nhiên ───────────────────

  it("N23c ca 1: chunk phát hết tự nhiên gọi onChunkEnded đúng một lần với turnEpoch và seqId", async () => {
    const onChunkEnded = vi.fn();
    const speaker = useSpeakerPlayback({ graceTimeoutMs: 0, onChunkEnded });

    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 42 });
    expect(sources).toHaveLength(1);

    sources[0].onended?.();
    // Gọi lặp onended không được nhân đôi ack
    sources[0].onended?.();

    expect(onChunkEnded).toHaveBeenCalledTimes(1);
    expect(onChunkEnded).toHaveBeenCalledWith({ turnEpoch: 7, seqId: 42 });
  });

  it("N23c ca 2: chunk bị dừng bởi flush, stop hoặc close không gọi onChunkEnded (kể cả khi source.onended nổ sau stop)", async () => {
    const onChunkEnded = vi.fn();
    const speaker = useSpeakerPlayback({ graceTimeoutMs: 0, onChunkEnded });

    // flush()
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 10 });
    speaker.flush();
    sources[0].onended?.();

    // stop()
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 11 });
    speaker.stop();
    sources[1].onended?.();

    // close()
    speaker.unblock();
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 12 });
    speaker.close();
    sources[2].onended?.();

    expect(onChunkEnded).not.toHaveBeenCalled();
  });

  it("N23c ca 3: hai chunk liên tiếp phát hết gửi hai ack đúng thứ tự seqId; chunk bị flush về sau không gửi", async () => {
    const ended: Array<{ turnEpoch: number; seqId: number }> = [];
    const speaker = useSpeakerPlayback({
      graceTimeoutMs: 0,
      onChunkEnded: (ack) => ended.push(ack),
    });

    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 10 });
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 11 });
    expect(sources).toHaveLength(2);

    sources[0].onended?.();
    expect(ended).toEqual([{ turnEpoch: 7, seqId: 10 }]);

    sources[1].onended?.();
    expect(ended).toEqual([
      { turnEpoch: 7, seqId: 10 },
      { turnEpoch: 7, seqId: 11 },
    ]);

    // Ca ngắt giữa chừng: chunk đầu xong tự nhiên -> ack, chunk sau bị flush -> không ack
    ended.length = 0;
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 20 });
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 21 });
    sources[2].onended?.();
    speaker.flush();
    sources[3].onended?.();
    expect(ended).toEqual([{ turnEpoch: 7, seqId: 20 }]);
  });

  it("N23c ca 4: vắng seqId hoặc seqId không hợp lệ thì không gọi onChunkEnded và không đoán id", async () => {
    const onChunkEnded = vi.fn();
    const speaker = useSpeakerPlayback({ graceTimeoutMs: 0, onChunkEnded });

    await speaker.enqueueSpeakerPayload(pcmChunk());
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: undefined });
    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: -1 });
    expect(sources).toHaveLength(3);

    sources[0].onended?.();
    sources[1].onended?.();
    sources[2].onended?.();

    expect(onChunkEnded).not.toHaveBeenCalled();
  });

  it("N23c ca 5: lỗi trong onChunkEnded chỉ ghi log, không làm hỏng drain hay phát tiếp", async () => {
    vi.mocked(logger.warn).mockClear();
    const onQueueDrained = vi.fn();
    const onPlaybackFinished = vi.fn();
    const speaker = useSpeakerPlayback({
      graceTimeoutMs: 0,
      onQueueDrained,
      onPlaybackFinished,
      onChunkEnded: () => {
        throw new Error("IPC down");
      },
    });

    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 5 });
    expect(() => sources[0].onended?.()).not.toThrow();
    expect(logger.warn).toHaveBeenCalled();
    expect(onQueueDrained).toHaveBeenCalledOnce();
    expect(onPlaybackFinished).toHaveBeenCalledOnce();

    await speaker.enqueueSpeakerPayload(pcmChunk(), { seqId: 6 });
    expect(sources).toHaveLength(2);
  });

  it("K88: áp initialVolume ngay lúc tạo masterGain để tránh giật 1.0 ở chunk đầu", async () => {
    const speaker = useSpeakerPlayback({ useMasterGain: true, initialVolume: 0.4 });

    await speaker.enqueueSpeakerPayload(pcmChunk());

    expect(gains).toHaveLength(1);
    expect(gains[0].gain.value).toBeCloseTo(0.4, 6);
    expect(speaker.getUserVolume()).toBeCloseTo(0.4, 6);
  });

  it("K88: tách userVolume khỏi audio_ducking — nhả ducking trả đúng userVolume thay vì 1.0", async () => {
    const speaker = useSpeakerPlayback({ useMasterGain: true });
    await speaker.enqueueSpeakerPayload(pcmChunk());
    const gain = gains[0].gain;

    speaker.setUserVolume(0.4);
    expect(gain.setTargetAtTime).toHaveBeenLastCalledWith(0.4, 0, 0.05);

    // Barge-in ducking 50%: hiệu lực = 0.4 * 0.5 = 0.2
    speaker.setMasterVolume(0.5);
    expect(gain.setTargetAtTime).toHaveBeenLastCalledWith(0.2, 0, 0.05);

    // Nhả ducking về 1.0: hiệu lực phải quay về 0.4, KHÔNG vọt lên 1.0
    speaker.setMasterVolume(1.0);
    expect(gain.setTargetAtTime).toHaveBeenLastCalledWith(0.4, 0, 0.05);
  });

  it("K88: stop() và flush() gọi cancelScheduledValues rồi khôi phục userVolume, không reset 1.0", async () => {
    vi.useFakeTimers();
    try {
      const speaker = useSpeakerPlayback({ useMasterGain: true, initialVolume: 0.4 });
      await speaker.enqueueSpeakerPayload(pcmChunk());
      const gain = gains[0].gain;

      speaker.flush();
      expect(gain.linearRampToValueAtTime).toHaveBeenCalledWith(0, 0.015);

      vi.advanceTimersByTime(16);
      expect(gain.cancelScheduledValues).toHaveBeenCalledTimes(1);
      expect(gain.setValueAtTime).toHaveBeenLastCalledWith(0.4, 0);
      expect(gain.cancelScheduledValues.mock.invocationCallOrder[0]).toBeLessThan(
        gain.setValueAtTime.mock.invocationCallOrder[
          gain.setValueAtTime.mock.invocationCallOrder.length - 1
        ]
      );

      // stop() khi không có source nào đang chạy cũng giữ nguyên 0.4
      speaker.stop();
      expect(gain.value).toBeCloseTo(0.4, 6);
    } finally {
      vi.useRealTimers();
    }
  });
});

