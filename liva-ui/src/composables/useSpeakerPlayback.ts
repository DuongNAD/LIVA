import { onUnmounted } from "vue";
import { logger } from "../utils/logger";
import { parseSpeakerPayload } from "../utils/speakerFrame";

/**
 * useSpeakerPlayback — gapless TTS speaker output queue
 * =====================================================
 * Plays OP_SPEAKER_OUT VoiceFrame payloads from the Rust core:
 * raw PCM ([turn_epoch u32 LE][sample_rate u32 LE][f32 LE mono samples…])
 * on the binary fast path. Malformed binary speaker payloads are dropped;
 * encoded audio is accepted only through the separate JSON audio path.
 *
 * Chunks arrive sequentially per sentence and are scheduled back-to-back on a
 * `nextStartTime` cursor so playback is gapless. All scheduled
 * AudioBufferSourceNodes are tracked so FLUSH/barge-in can stop() them all
 * and reset the cursor.
 */

export interface SpeakerChunkAck {
  turnEpoch: number;
  seqId: number;
}

export interface EnqueueSpeakerMeta {
  seqId?: number;
}

export interface UseSpeakerPlaybackOptions {
  /** Logger channel, e.g. '[App]' or '[Widget]'. */
  channel?: string;
  /** Route playback through a master GainNode (required for audio ducking and user volume). */
  useMasterGain?: boolean;
  /** Initial user-configured TTS volume in [0, 1] (default 1.0). */
  initialVolume?: number;
  /**
   * Pre-roll jitter buffer duration in seconds (default 0.040s = 40ms calibrated for local streaming).
   * Delays the start of the very first chunk in a playback run slightly
   * to absorb network/generation jitter and prevent initial underruns/clicks.
   */
  preRollBufferSec?: number;
  /**
   * Grace period in milliseconds before resetting playing to false after active sources empty (default 350ms).
   * Prevents inter-clause stutter and repeated pre-roll hold when the LLM pauses briefly between clauses.
   */
  graceTimeoutMs?: number;
  /**
   * Insert a persistent AnalyserNode at the head of the output chain so a
   * consumer can drive lip-sync from the audio that is actually audible.
   * Read it with `getAnalyser()`. It lives as long as the AudioContext and is
   * never rebuilt per chunk — see the note on `outputNode()`.
   */
  enableAnalyser?: boolean;
  /** First chunk of a run started playing — e.g. sendMsg("audio_play_started"). */
  onPlaybackStarted?: () => void;
  /** Run finished or was stopped — e.g. sendMsg("audio_play_finished"). */
  onPlaybackFinished?: () => void;
  /** A chunk source was scheduled — drive lip-sync / avatar motion. */
  onSourceStarted?: (ctx: AudioContext, source: AudioBufferSourceNode) => void;
  /**
   * Một chunk PCM đã được xếp lịch phát (VC-8): thời điểm bắt đầu và độ dài
   * theo đồng hồ AudioContext — để neo timeline viseme với audio thật.
   */
  onChunkScheduled?: (info: { startTimeSec: number; durationSec: number }) => void;
  /** Chunk PCM phát hết tự nhiên (không phải stop/flush); dùng để gửi voice:ack_playing (N23c). */
  onChunkEnded?: (info: SpeakerChunkAck) => void;
  /** Queue emptied naturally or playback stopped — stop lip-sync, release voice state. */
  onQueueDrained?: () => void;
}

export interface UseSpeakerPlaybackReturn {
  /** Lazily create the shared AudioContext (does not resume it). */
  ensureContext: () => AudioContext;
  getContext: () => AudioContext | null;
  /** Smoothed ducking factor in [0, 1] (multiplied with userVolume). No-op until master gain exists. */
  setMasterVolume: (volume: number) => void;
  /** User-configured TTS volume in [0, 1] (independent of audio_ducking and stop/flush). */
  setUserVolume: (volume: number) => void;
  /** Current user-configured TTS volume in [0, 1]. */
  getUserVolume: () => number;
  /** OP_SPEAKER_OUT payload → PCM only; malformed binary payloads are dropped. */
  enqueueSpeakerPayload: (payload: Uint8Array, meta?: EnqueueSpeakerMeta) => Promise<void>;
  /** JSON audio path: compressed bytes (MP3) → decodeAudioData → schedule. */
  enqueueEncodedAudio: (data: ArrayBuffer) => Promise<void>;
  /**
   * OP_FLUSH barge-in: stop all scheduled sources and reset the cursor, but
   * keep accepting chunks — frames after a FLUSH belong to the new session.
   */
  flush: () => void;
  /** Stop playback. blockIncomingChunks=true also discards chunks until unblock(). */
  stop: (blockIncomingChunks?: boolean) => void;
  /** Accept chunks again (ai_stream_start / ai_spoken_response). */
  unblock: () => void;
  isBlocked: () => boolean;
  isPlaying: () => boolean;
  hasActiveSources: () => boolean;
  /**
   * The analyser sitting in the output chain, or null when `enableAnalyser`
   * is off or nothing has been scheduled yet. Consumers read from it; they
   * must not connect or disconnect it.
   */
  getAnalyser: () => AnalyserNode | null;
  /** Stop playback and close the AudioContext (component unmount). */
  close: () => void;
}

/**
 * Legacy MP3 chunks carry ~100ms of encoder padding, so they are overlapped
 * slightly. Raw PCM chunks are sample-exact and must be scheduled gaplessly.
 */
const LEGACY_MP3_OVERLAP_S = 0.1;

/** Default calibrated pre-roll buffer for local streaming: 40ms (0.040s) */
const DEFAULT_PRE_ROLL_BUFFER_SEC = 0.04;
/** Default grace period: 350ms to absorb inter-clause LLM generation pauses */
const DEFAULT_GRACE_TIMEOUT_MS = 350;

function clampGain(value: number): number {
  if (!Number.isFinite(value)) return 1.0;
  if (value < 0) return 0;
  if (value > 1) return 1;
  return value;
}

export function useSpeakerPlayback(
  options: UseSpeakerPlaybackOptions = {}
): UseSpeakerPlaybackReturn {
  const channel = options.channel ?? "[SpeakerPlayback]";
  const graceTimeoutMs = options.graceTimeoutMs ?? DEFAULT_GRACE_TIMEOUT_MS;
  const configuredPreRoll = options.preRollBufferSec ?? DEFAULT_PRE_ROLL_BUFFER_SEC;

  let audioCtx: AudioContext | null = null;
  let masterGain: GainNode | null = null;
  let analyser: AnalyserNode | null = null;
  /** Âm lượng người dùng cấu hình [0, 1], tách biệt hoàn toàn với hệ số ducking (K88 / N61). */
  let userVolume = clampGain(options.initialVolume ?? 1.0);
  /** Hệ số hạ âm lượng tạm khi barge-in (`audio_ducking`), độc lập với `userVolume`. */
  let duckVolume = 1.0;
  const effectiveGain = (): number => clampGain(userVolume * duckVolume);
  /** Gapless scheduling cursor: earliest time the next chunk may start. */
  let nextStartTime = 0;
  let activeSources: AudioBufferSourceNode[] = [];
  const stoppedSources = new WeakSet<AudioBufferSourceNode>();
  let graceTimer: ReturnType<typeof setTimeout> | null = null;
  /** Bumped on stop/flush so in-flight async decodes drop their stale chunk. */
  let queueEpoch = 0;
  let blocked = false;
  let playing = false;

  function ensureContext(): AudioContext {
    if (!audioCtx) {
      const AudioContextCls =
        globalThis.AudioContext ||
        (globalThis as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      audioCtx = new AudioContextCls();
    }
    return audioCtx;
  }

  /** Tail of the output chain: the ducking/volume gain when enabled, else the speakers. */
  function sinkNode(ctx: AudioContext): AudioNode {
    if (options.useMasterGain) {
      if (!masterGain) {
        masterGain = ctx.createGain();
        // Áp ngay âm lượng hiệu lực ngay lúc dựng node để tránh giật tiếng 1.0 ở chunk đầu.
        masterGain.gain.value = effectiveGain();
        masterGain.connect(ctx.destination);
      }
      return masterGain;
    }
    return ctx.destination;
  }

  /**
   * Head of the output chain. Every scheduled source connects HERE and nowhere
   * else, so the graph stays a single route to the speakers:
   *   `source → analyser → masterGain → destination`
   *
   * The analyser sits *inside* that chain rather than hanging off the source as
   * a second branch. A parallel tap looks harmless but is not: the same buffer
   * would reach the destination twice (summed, ~2x amplitude), and
   * `setMasterVolume()` would attenuate only one of the two routes, so audio
   * ducking could never fully duck. It is also built once per context — never
   * per chunk — because chunks are scheduled ahead of playback, so a
   * per-chunk analyser spends most of its life attached to a source that has
   * not started making sound yet.
   */
  function outputNode(ctx: AudioContext): AudioNode {
    if (!options.enableAnalyser) return sinkNode(ctx);
    if (!analyser) {
      analyser = ctx.createAnalyser();
      analyser.connect(sinkNode(ctx));
    }
    return analyser;
  }

  function isValidU32(value: unknown): value is number {
    return (
      typeof value === "number" &&
      Number.isInteger(value) &&
      value >= 0 &&
      value <= 0xffffffff
    );
  }

  function handleSourceEnded(source: AudioBufferSourceNode, ackMeta?: SpeakerChunkAck): void {
    const wasStopped = stoppedSources.has(source);
    activeSources = activeSources.filter((item) => item !== source);
    if (wasStopped) return;

    if (ackMeta && options.onChunkEnded) {
      try {
        options.onChunkEnded(ackMeta);
      } catch (err: unknown) {
        logger.warn(
          channel,
          "onChunkEnded callback error:",
          err instanceof Error ? err.message : String(err)
        );
      }
    }

    if (activeSources.length > 0) return;

    if (graceTimeoutMs <= 0) {
      if (options.onQueueDrained) options.onQueueDrained();
      if (playing) {
        playing = false;
        if (options.onPlaybackFinished) options.onPlaybackFinished();
      }
      return;
    }

    // Start 350ms grace timeout before dropping playing state
    if (graceTimer) {
      clearTimeout(graceTimer);
    }
    graceTimer = setTimeout(() => {
      graceTimer = null;
      if (activeSources.length === 0) {
        if (options.onQueueDrained) options.onQueueDrained();
        if (playing) {
          playing = false;
          if (options.onPlaybackFinished) options.onPlaybackFinished();
        }
      }
    }, graceTimeoutMs);
  }

  function scheduleBuffer(
    ctx: AudioContext,
    audioBuffer: AudioBuffer,
    overlap: number,
    ackMeta?: SpeakerChunkAck,
  ): { startTimeSec: number; durationSec: number } {
    // Clear pending grace timer since new audio is being scheduled
    if (graceTimer) {
      clearTimeout(graceTimer);
      graceTimer = null;
    }

    const source = ctx.createBufferSource();
    source.buffer = audioBuffer;
    source.connect(outputNode(ctx));
    let endedHandled = false;
    source.onended = () => {
      if (endedHandled) return;
      endedHandled = true;
      handleSourceEnded(source, ackMeta);
    };

    const isFirstInRun = !playing && activeSources.length === 0;
    const preRoll = isFirstInRun ? configuredPreRoll : 0;
    if (nextStartTime < ctx.currentTime + preRoll) {
      nextStartTime = ctx.currentTime + preRoll;
    }
    activeSources.push(source);

    if (!playing && activeSources.length === 1) {
      playing = true;
      if (options.onPlaybackStarted) options.onPlaybackStarted();
    }

    const startTimeSec = nextStartTime;
    source.start(startTimeSec);
    nextStartTime += audioBuffer.duration - overlap;

    if (options.onSourceStarted) options.onSourceStarted(ctx, source);
    return { startTimeSec, durationSec: audioBuffer.duration };
  }

  async function enqueueSpeakerPayload(
    payload: Uint8Array,
    meta?: EnqueueSpeakerMeta
  ): Promise<void> {
    if (blocked) return;

    const chunk = parseSpeakerPayload(payload);
    if (!chunk) {
      logger.warn(channel, "Dropping malformed OP_SPEAKER_OUT payload");
      return;
    }

    const ackMeta: SpeakerChunkAck | undefined = isValidU32(meta?.seqId)
      ? { turnEpoch: chunk.turnEpoch, seqId: meta.seqId }
      : undefined;

    try {
      const ctx = ensureContext();
      const epoch = queueEpoch;
      if (ctx.state === "suspended") {
        await ctx.resume();
      }
      if (epoch !== queueEpoch || blocked) return;

      const audioBuffer = ctx.createBuffer(1, chunk.samples.length, chunk.sampleRate);
      audioBuffer.copyToChannel(chunk.samples, 0);
      // VC-8: chỉ chunk PCM mới neo timeline viseme (MP3 legacy không có cặp
      // timeline đi kèm).
      const scheduled = scheduleBuffer(ctx, audioBuffer, 0, ackMeta);
      if (options.onChunkScheduled) {
        options.onChunkScheduled({
          startTimeSec: scheduled.startTimeSec,
          durationSec: scheduled.durationSec,
        });
      }
    } catch (err: unknown) {
      logger.warn(channel, "Speaker PCM playback error:", err instanceof Error ? err.message : String(err));
    }
  }

  async function enqueueEncodedAudio(data: ArrayBuffer): Promise<void> {
    if (blocked) return;

    try {
      const ctx = ensureContext();
      const epoch = queueEpoch;
      if (ctx.state === "suspended") {
        await ctx.resume();
      }
      const audioBuffer = await ctx.decodeAudioData(data);
      if (epoch !== queueEpoch || blocked) return;
      scheduleBuffer(ctx, audioBuffer, LEGACY_MP3_OVERLAP_S);
    } catch (err: unknown) {
      logger.warn(channel, "Audio decode/playback error:", err instanceof Error ? err.message : String(err));
    }
  }

  function stop(blockIncomingChunks = true): void {
    if (blockIncomingChunks) {
      blocked = true;
    }

    if (graceTimer) {
      clearTimeout(graceTimer);
      graceTimer = null;
    }

    queueEpoch++;
    const sources = activeSources;
    activeSources = [];
    for (const source of sources) {
      stoppedSources.add(source);
    }

    if (audioCtx && masterGain && sources.length > 0) {
      const now = audioCtx.currentTime;
      try {
        if (typeof masterGain.gain.setValueAtTime === "function") {
          masterGain.gain.setValueAtTime(masterGain.gain.value, now);
        }
        if (typeof masterGain.gain.linearRampToValueAtTime === "function") {
          masterGain.gain.linearRampToValueAtTime(0, now + 0.015);
        }
      } catch {
        // Fallback if audio param method fails
      }

      for (const source of sources) {
        try {
          source.stop(now + 0.015);
        } catch {
          try {
            source.stop();
          } catch {
            // Source may already have ended or may not have reached its scheduled start.
          }
        }
      }

      const currentGain = masterGain;
      const currentCtx = audioCtx;
      setTimeout(() => {
        if (currentGain) {
          const restored = effectiveGain();
          try {
            if (currentCtx && typeof currentGain.gain.cancelScheduledValues === "function") {
              currentGain.gain.cancelScheduledValues(currentCtx.currentTime);
            }
            if (typeof currentGain.gain.setValueAtTime === "function" && currentCtx) {
              currentGain.gain.setValueAtTime(restored, currentCtx.currentTime);
            } else {
              currentGain.gain.value = restored;
            }
          } catch {
            currentGain.gain.value = restored;
          }
        }
      }, 16);
    } else {
      for (const source of sources) {
        try {
          source.stop();
        } catch {
          // Source may already have ended or may not have reached its scheduled start.
        }
      }
      if (masterGain) masterGain.gain.value = effectiveGain();
    }

    nextStartTime = audioCtx ? audioCtx.currentTime : 0;

    if (options.onQueueDrained) options.onQueueDrained();
    if (playing) {
      playing = false;
      if (options.onPlaybackFinished) options.onPlaybackFinished();
    }
  }

  function flush(): void {
    stop(false);
  }

  function unblock(): void {
    blocked = false;
  }

  function applyGainTarget(): void {
    if (!masterGain) return;
    const target = effectiveGain();
    if (typeof masterGain.gain.setTargetAtTime === "function") {
      masterGain.gain.setTargetAtTime(target, masterGain.context.currentTime, 0.05);
    } else {
      masterGain.gain.value = target;
    }
  }

  function setMasterVolume(volume: number): void {
    duckVolume = clampGain(volume);
    applyGainTarget();
  }

  function setUserVolume(volume: number): void {
    userVolume = clampGain(volume);
    applyGainTarget();
  }

  function close(): void {
    stop();
    if (audioCtx && audioCtx.state !== "closed") {
      audioCtx.close().catch(() => {
        // Context already closing/closed — nothing to release.
      });
    }
    audioCtx = null;
    masterGain = null;
    analyser = null;
  }

  onUnmounted(close);

  return {
    ensureContext,
    getContext: () => audioCtx,
    setMasterVolume,
    setUserVolume,
    getUserVolume: () => userVolume,
    enqueueSpeakerPayload,
    enqueueEncodedAudio,
    flush,
    stop,
    unblock,
    isBlocked: () => blocked,
    isPlaying: () => playing,
    hasActiveSources: () => activeSources.length > 0,
    getAnalyser: () => analyser,
    close,
  };
}
