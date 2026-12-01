<script setup lang="ts">
/**
 * CupApp.vue — Giao diện Web chạy trên màn hình dọc 1080×2400 của Cốc ("Lyra trong cốc")
 * ========================================================================================
 * Phần 1 (`D9`): chỉ hiển thị avatar trên nền đen tuyệt đối (#000000), dùng lại `VRMEngine`
 * và `useSpeakerPlayback`, nối các khung Body Link v1: `VISEME`, `STATE`, `SPEAKER_OUT`, `FLUSH`,
 * kết nối `liva-cup-bridge` theo hợp đồng localhost `QD-CUP-CLIENT` (`get_status` / `status`).
 */
import { onMounted, onUnmounted, ref } from 'vue';
import VRMEngine from '../components/VRMEngine.vue';
import { setAvatarRimState } from '../composables/useAvatarRimState';
import { calculateClockOffset } from '../composables/useAvatarWorkerBridge';
import { useSpeakerPlayback } from '../composables/useSpeakerPlayback';
import type { VisemeCue } from '../utils/speakerFrame';
import { SpeakerEpochGate } from '../utils/speakerFrame';
import {
  noteChunkScheduled,
  resetVisemes,
  setVisemeClock,
  setVisemeTimeline,
} from '../utils/phonemeLipSync';
import { logger } from '../utils/logger';
import type { BodyLinkEnvelope } from './bodyLinkCodec';
import {
  DEFAULT_CUP_BRIDGE_WS_URL,
  MockCupTransport,
  readCupSessionToken,
  WebSocketCupTransport,
  type CupControlErrorInbound,
  type CupControlInbound,
  type CupControlStatusInbound,
  type CupTransport,
} from './CupTransport';
import {
  encodeSpeakerPayloadFromBodyLink,
  mapBodyLinkVisemes,
  mapBrainStateToRimState,
} from './cupAudioBridge';

interface CupAvatarEngineApi {
  startAudioLipSync?: (analyser: AnalyserNode) => void;
  stopAudioLipSync?: () => void;
  onBargeIn?: () => void;
  setThinking?: (active: boolean) => void;
  setVisemeTimeline?: (turnEpoch: number, cues: VisemeCue[]) => void;
  scheduleChunk?: (startTimeSec: number, durationSec: number) => void;
  syncClock?: (clockOffset: number) => void;
  flush?: (seqId?: number) => void;
  resetVisemes?: () => void;
}

const props = defineProps<{
  /** Cho phép tiêm transport trong test (mặc định tạo WebSocketCupTransport tới 127.0.0.1:9444/ws). */
  transport?: CupTransport;
  /** Token phiên tuỳ chọn khi nhúng trong test (ưu tiên `<meta name="liva-cup-token">` khi chạy thật). */
  token?: string;
  /** URL WebSocket cầu nối cục bộ (mặc định `ws://127.0.0.1:9444/ws`). */
  wsUrl?: string;
}>();

const engineRef = ref<CupAvatarEngineApi | null>(null);
const modelConfig = ref({
  filename: 'models/vrm/Liva.vrm',
  path: 'models/vrm/Liva.vrm',
  format: 'vrm',
});
const bridgeStatus = ref<CupControlStatusInbound | null>(null);
const bridgeError = ref<CupControlErrorInbound | null>(null);

const epochGate = new SpeakerEpochGate();

const speaker = useSpeakerPlayback({
  channel: '[Cup]',
  preRollBufferSec: 0.04,
  useMasterGain: false,
  enableAnalyser: true,
  onChunkScheduled: ({ startTimeSec, durationSec }) => {
    noteChunkScheduled(startTimeSec, durationSec);
    engineRef.value?.scheduleChunk?.(startTimeSec, durationSec);
  },
  onPlaybackStarted: () => {
    setVisemeClock(() => speaker.getContext()?.currentTime ?? null);
    const ctx = speaker.getContext();
    if (ctx && engineRef.value?.syncClock) {
      engineRef.value.syncClock(calculateClockOffset(ctx));
    }
    const analyser = speaker.getAnalyser();
    if (analyser && engineRef.value?.startAudioLipSync) {
      engineRef.value.startAudioLipSync(analyser);
    }
  },
  onQueueDrained: () => {
    engineRef.value?.stopAudioLipSync?.();
  },
});

function resolveDefaultTransport(): CupTransport {
  if (props.transport) return props.transport;

  const explicitToken = props.token?.trim() ?? '';
  const rawDevToken = import.meta.env.DEV
    ? (import.meta.env as Record<string, string | boolean | undefined>).VITE_LIVA_CUP_TOKEN
    : undefined;
  const token =
    explicitToken ||
    readCupSessionToken({
      isDev: import.meta.env.DEV,
      devToken: typeof rawDevToken === 'string' ? rawDevToken : undefined,
    });

  let wsUrl = props.wsUrl ?? DEFAULT_CUP_BRIDGE_WS_URL;
  let useMock = false;

  if (import.meta.env.DEV && typeof window !== 'undefined' && window.location?.search) {
    const params = new URLSearchParams(window.location.search);
    if (!props.wsUrl && params.get('ws')) {
      wsUrl = params.get('ws') ?? wsUrl;
    }
    useMock = params.get('mock') === '1';
  }

  if (useMock) {
    return new MockCupTransport();
  }
  return new WebSocketCupTransport({ url: wsUrl, token });
}

const activeTransport = resolveDefaultTransport();
const unsubscribers: Array<() => void> = [];
let isMounted = false;

function handleControl(message: CupControlInbound): void {
  switch (message.type) {
    case 'status':
      bridgeStatus.value = message;
      bridgeError.value = null;
      break;
    case 'error':
      bridgeError.value = message;
      logger.warn('[Cup]', `Bridge control error (${message.code}): ${message.message}`);
      break;
    case 'pairing_result':
      if (message.ok) {
        logger.info('[Cup]', `Ghép đôi thành công (${message.device_id ?? 'cup'})`);
      } else {
        logger.warn(
          '[Cup]',
          `Ghép đôi thất bại (${message.error_code ?? 'unknown'}): ${message.message ?? ''}`
        );
      }
      break;
    default:
      break;
  }
}

function handleEnvelope(envelope: BodyLinkEnvelope): void {
  const { message } = envelope;

  switch (message.type) {
    case 'viseme': {
      if (!epochGate.accepts(message.data.turn_epoch)) return;
      const cues = mapBodyLinkVisemes(message.data.visemes);
      setVisemeTimeline(cues);
      engineRef.value?.setVisemeTimeline?.(message.data.turn_epoch, cues);
      break;
    }

    case 'state': {
      const { state } = message.data;
      setAvatarRimState(mapBrainStateToRimState(state));
      engineRef.value?.setThinking?.(state === 'thinking');
      if (state === 'interrupted') {
        speaker.flush();
        resetVisemes();
        engineRef.value?.flush?.();
      }
      break;
    }

    case 'speaker_out': {
      if (!epochGate.accepts(message.data.turn_epoch)) return;
      const payload = encodeSpeakerPayloadFromBodyLink(message.data);
      void speaker.enqueueSpeakerPayload(payload);
      break;
    }

    case 'flush': {
      epochGate.observeFlush(message.data.min_turn_epoch);
      resetVisemes();
      speaker.flush();
      engineRef.value?.flush?.();
      if (message.data.reason === 'barge_in') {
        engineRef.value?.onBargeIn?.();
      }
      break;
    }

    default:
      break;
  }
}

onMounted(() => {
  isMounted = true;
  unsubscribers.push(
    activeTransport.onEnvelope(handleEnvelope),
    activeTransport.onControl(handleControl),
    activeTransport.onError((err) => {
      logger.warn('[Cup]', `Transport error: ${err.message}`);
    })
  );
  void activeTransport
    .connect()
    .then(() => {
      if (isMounted) {
        activeTransport.sendControl({ type: 'get_status' });
      }
    })
    .catch((err) => {
      logger.warn(
        '[Cup]',
        `Không thể kết nối liva-cup-bridge: ${err instanceof Error ? err.message : String(err)}`
      );
    });
});

onUnmounted(() => {
  isMounted = false;
  while (unsubscribers.length > 0) {
    const unsub = unsubscribers.pop();
    unsub?.();
  }
  activeTransport.disconnect();
  resetVisemes();
  speaker.close();
  setAvatarRimState('idle');
});

defineExpose({
  transport: activeTransport,
  handleEnvelope,
  bridgeStatus,
  bridgeError,
});
</script>

<template>
  <main class="cup-stage" data-testid="cup-stage">
    <div class="cup-frame" data-testid="cup-frame">
      <VRMEngine
        ref="engineRef"
        :model-config="modelConfig"
        :full-screen="true"
        :screen-pos="{ x: 0.5, y: 0.96 }"
        :avatar-scale="0.72"
      />
      <div
        v-if="bridgeStatus"
        class="cup-status-indicator"
        data-testid="cup-bridge-status"
        :data-connection="bridgeStatus.connection"
        :data-paired="String(bridgeStatus.paired)"
      >
        {{ bridgeStatus.connection }}
      </div>
    </div>
  </main>
</template>

<style scoped>
.cup-stage {
  width: 100vw;
  height: 100vh;
  margin: 0;
  padding: 0;
  background: #000000;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
}

.cup-frame {
  width: min(100vw, 1080px);
  height: min(100vh, 2400px);
  aspect-ratio: 9 / 20;
  background: #000000;
  position: relative;
  overflow: hidden;
}

.cup-status-indicator {
  position: absolute;
  bottom: 16px;
  left: 50%;
  transform: translateX(-50%);
  color: rgba(255, 255, 255, 0.45);
  font-family: monospace;
  font-size: 11px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  pointer-events: none;
  user-select: none;
}
</style>
