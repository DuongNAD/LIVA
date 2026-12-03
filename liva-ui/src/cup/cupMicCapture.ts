/**
 * cupMicCapture.ts — Thu micro PCM 16 kHz mono cho trang `cup.html`
 * ==================================================================
 * Thu âm từ `navigator.mediaDevices.getUserMedia` (WebAudio), nội suy tuyến tính
 * về đúng 16 kHz mono PCM `Int16Array` và cắt thành từng khung 20 ms (`320` mẫu)
 * để gửi qua khung `MIC_IN` (`0x01`) của Body Link v1.
 */

export const CUP_MIC_TARGET_SAMPLE_RATE = 16_000;
export const CUP_MIC_CHUNK_SAMPLES = 320; // 20 ms @ 16 kHz

export interface CupMicCaptureOptions {
  /** Nhận từng khung PCM 16 kHz mono (`samples.length === chunkSamples`). */
  onSamples: (samples: number[], timestampMs: number) => void;
  /** Báo lỗi không ném ra ngoài nếu thiết bị mic hoặc AudioContext thất bại. */
  onError?: (err: unknown) => void;
  /** Số mẫu mỗi khung gửi đi (mặc định 320 = 20 ms @ 16 kHz). */
  chunkSamples?: number;
  /** Tần số lấy mẫu đích (mặc định 16 000 Hz). */
  targetSampleRate?: number;
}

export interface CupMicCaptureHandle {
  start(): Promise<boolean>;
  stop(): void;
  isCapturing(): boolean;
}

/**
 * Nội suy tuyến tính về `targetSampleRate` (mặc định 16 kHz) và lượng tử hoá
 * sang PCM `i16` kẹp trong `[-32768, 32767]`.
 */
export function resampleAndQuantizePcm16(
  input: Float32Array,
  inputSampleRate: number,
  targetSampleRate: number = CUP_MIC_TARGET_SAMPLE_RATE,
): Int16Array {
  if (input.length === 0 || !Number.isFinite(inputSampleRate) || inputSampleRate <= 0) {
    return new Int16Array(0);
  }
  const safeTarget =
    Number.isFinite(targetSampleRate) && targetSampleRate > 0
      ? targetSampleRate
      : CUP_MIC_TARGET_SAMPLE_RATE;

  if (Math.abs(inputSampleRate - safeTarget) < 1) {
    const out = new Int16Array(input.length);
    for (let i = 0; i < input.length; i += 1) {
      out[i] = quantizeSample(input[i]);
    }
    return out;
  }

  const ratio = inputSampleRate / safeTarget;
  const outLen = Math.max(1, Math.floor(input.length / ratio));
  const out = new Int16Array(outLen);
  for (let i = 0; i < outLen; i += 1) {
    const srcPos = i * ratio;
    const idx = Math.floor(srcPos);
    const frac = srcPos - idx;
    const s0 = input[idx] ?? 0;
    const s1 = input[Math.min(idx + 1, input.length - 1)] ?? s0;
    out[i] = quantizeSample(s0 + (s1 - s0) * frac);
  }
  return out;
}

function quantizeSample(raw: number): number {
  if (!Number.isFinite(raw)) return 0;
  const clamped = Math.max(-1, Math.min(1, raw));
  return clamped < 0 ? Math.round(clamped * 32768) : Math.round(clamped * 32767);
}

/** Cắt đủ các khung có kích thước `chunkSize`, giữ lại phần dư chưa đủ ở `pending`. */
export function drainPcmChunks(
  pending: number[],
  chunkSize: number = CUP_MIC_CHUNK_SAMPLES,
): number[][] {
  if (!Number.isInteger(chunkSize) || chunkSize <= 0 || pending.length < chunkSize) {
    return [];
  }
  const chunks: number[][] = [];
  while (pending.length >= chunkSize) {
    chunks.push(pending.splice(0, chunkSize));
  }
  return chunks;
}

/** Tạo bộ thu mic loopback-safe cho `CupApp.vue`. */
export function createCupMicCapture(options: CupMicCaptureOptions): CupMicCaptureHandle {
  const chunkSize = options.chunkSamples ?? CUP_MIC_CHUNK_SAMPLES;
  const targetSampleRate = options.targetSampleRate ?? CUP_MIC_TARGET_SAMPLE_RATE;

  let active = false;
  let startGeneration = 0;
  let stream: MediaStream | null = null;
  let audioCtx: AudioContext | null = null;
  let sourceNode: MediaStreamAudioSourceNode | null = null;
  let processorNode: ScriptProcessorNode | null = null;
  let muteGainNode: GainNode | null = null;
  let pending: number[] = [];

  function cleanupResources(): void {
    if (processorNode) {
      processorNode.onaudioprocess = null;
      try {
        processorNode.disconnect();
      } catch {
        // Bỏ qua lỗi disconnect khi node đã tháo
      }
      processorNode = null;
    }
    if (sourceNode) {
      try {
        sourceNode.disconnect();
      } catch {
        // Bỏ qua
      }
      sourceNode = null;
    }
    if (muteGainNode) {
      try {
        muteGainNode.disconnect();
      } catch {
        // Bỏ qua
      }
      muteGainNode = null;
    }
    if (stream) {
      for (const track of stream.getTracks()) {
        try {
          track.stop();
        } catch {
          // Bỏ qua
        }
      }
      stream = null;
    }
    if (audioCtx) {
      const ctxToClose = audioCtx;
      audioCtx = null;
      if (typeof ctxToClose.close === 'function') {
        void ctxToClose.close().catch(() => {});
      }
    }
    pending = [];
  }

  return {
    isCapturing(): boolean {
      return active;
    },

    async start(): Promise<boolean> {
      if (active) return true;
      if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia) {
        return false;
      }

      const myGen = ++startGeneration;
      active = true;

      try {
        const mediaStream = await navigator.mediaDevices.getUserMedia({
          audio: {
            channelCount: 1,
            sampleRate: targetSampleRate,
            echoCancellation: true,
            noiseSuppression: false,
            autoGainControl: false,
          },
        });

        if (!active || myGen !== startGeneration) {
          for (const track of mediaStream.getTracks()) {
            try {
              track.stop();
            } catch {
              // Bỏ qua
            }
          }
          return false;
        }

        const AudioContextCls =
          globalThis.AudioContext ||
          (globalThis as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
        if (!AudioContextCls) {
          throw new Error('AudioContext không khả dụng');
        }

        const ctx = new AudioContextCls();
        if (ctx.state === 'suspended' && typeof ctx.resume === 'function') {
          await ctx.resume();
        }
        if (!active || myGen !== startGeneration) {
          for (const track of mediaStream.getTracks()) {
            try {
              track.stop();
            } catch {
              // Bỏ qua
            }
          }
          if (typeof ctx.close === 'function') {
            void ctx.close().catch(() => {});
          }
          return false;
        }

        const src = ctx.createMediaStreamSource(mediaStream);
        const proc = ctx.createScriptProcessor(1024, 1, 1);
        const muteGain = ctx.createGain();
        muteGain.gain.value = 0;

        proc.onaudioprocess = (ev: AudioProcessingEvent) => {
          if (!active) return;
          const channelData = ev.inputBuffer.getChannelData(0);
          const pcm = resampleAndQuantizePcm16(channelData, ctx.sampleRate, targetSampleRate);
          for (let i = 0; i < pcm.length; i += 1) {
            pending.push(pcm[i]);
          }
          const ready = drainPcmChunks(pending, chunkSize);
          const now = Date.now();
          for (const chunk of ready) {
            options.onSamples(chunk, now);
          }
        };

        src.connect(proc);
        proc.connect(muteGain);
        muteGain.connect(ctx.destination);

        stream = mediaStream;
        audioCtx = ctx;
        sourceNode = src;
        processorNode = proc;
        muteGainNode = muteGain;
        return true;
      } catch (err) {
        active = false;
        cleanupResources();
        options.onError?.(err);
        return false;
      }
    },

    stop(): void {
      startGeneration += 1;
      active = false;
      cleanupResources();
    },
  };
}
