<script setup lang="ts">
/**
 * CupApp.vue — Giao diện Web chạy trên màn hình dọc 1080×2400 của Cốc ("Lyra trong cốc")
 * ========================================================================================
 * - Phần 1 (`D9`): nền đen tuyệt đối (#000000), dùng lại `VRMEngine` & `useSpeakerPlayback`,
 *   nối các khung Body Link v1 (`VISEME`, `STATE`, `SPEAKER_OUT`, `FLUSH`), kết nối
 *   `liva-cup-bridge` theo hợp đồng localhost `QD-CUP-CLIENT`.
 * - Phần 2 (`D20`):
 *   - Hiển thị đủ trạng thái nối (`connecting`, `reconnecting`, `unpaired`, `connected`) và ghép đôi;
 *   - Mất kết nối với LIVA -> nhân vật "ngủ" (`relaxed`) và màn tối dần; tự tỉnh (`neutral`) khi nối lại;
 *   - Nút nói (bấm để nói, giữ >= 650 ms để tắt/mở mic) qua nút màn hình hoặc phím `Space`;
 *   - `PRESENCE` từ nhận diện mặt cục bộ (`useFaceTracking`) khử rung 500 ms có mặt / 15 000 ms vắng mặt,
 *     chỉ gửi sự kiện `presence` (`source: 'vision'`), không gửi hình ảnh.
 * - Phần 3 (`D27`):
 *   - Đèn báo "đang nghe" trên màn hình khi micro mở (`micMode === 'talking'`) hoặc nhận `STATE: listening`;
 *   - Màn hình tối dần nhiều nấc khi vắng người lâu theo `PRESENCE` và sáng lại ngay khi có người/chạm;
 *   - Trang thông tin nhỏ (IP, trạng thái ghép đôi, phiên bản) mở bằng cử chỉ vuốt/chạm 3 lần hoặc phím `I`/`F1`.
 */
import { computed, onMounted, onUnmounted, ref, unref, watch } from 'vue';
import VRMEngine from '../components/VRMEngine.vue';
import { setAvatarRimState } from '../composables/useAvatarRimState';
import { attachFontSizeStorageSync, initFontSize } from '../composables/useFontSize';
import { calculateClockOffset } from '../composables/useAvatarWorkerBridge';
import { useFaceTracking, type UseFaceTrackingReturn } from '../composables/useFaceTracking';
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
import type { BodyLinkEnvelope, BrainState, PresenceData, PresenceState } from './bodyLinkCodec';
import {
  DEFAULT_CUP_BRIDGE_WS_URL,
  MockCupTransport,
  readCupSessionToken,
  WebSocketCupTransport,
  type CupBridgeConnectionStatus,
  type CupConnectionState,
  type CupControlErrorInbound,
  type CupControlInbound,
  type CupControlMcpUiRequestInbound,
  type CupControlStatusInbound,
  type CupTransport,
} from './CupTransport';
import {
  encodeSpeakerPayloadFromBodyLink,
  mapBodyLinkVisemes,
  mapBrainStateToRimState,
} from './cupAudioBridge';
import { deriveCupUiState } from './cupConnectionState';
import CupInfoOverlay from './CupInfoOverlay.vue';
import {
  buildCupInfoSnapshot,
  CUP_APP_VERSION,
  CupInfoGestureDetector,
  deriveCupListeningIndicator,
  resolveInfoShortcutAction,
} from './cupInfoPanel';
import {
  CupMcpUiDelegate,
  DEFAULT_CAMERA_NOTICE_MESSAGE,
  DEFAULT_CAMERA_TOOL_ENABLED,
  type CapturedJpegFrame,
  type CupCameraNoticeState,
  type CupExpressionName,
} from './cupMcpDelegate';
import { CupPresenceTracker } from './cupPresence';
import {
  AMOLED_TRUE_BLACK_HEX,
  CupAmoledGuardController,
  type CupAmoledGuardSnapshot,
} from './cupAmoledGuard';
import { createCupMicCapture } from './cupMicCapture';
import { CupScreenDimmerController, type CupScreenDimSnapshot } from './cupScreenDimmer';
import { CupTalkButtonController, type CupMicMode } from './cupTalkButton';
import {
  resolveCupRenderProfile,
  type AvatarRenderProfileConfig,
  type CupRenderProfileName,
} from './cupRenderProfile';
import {
  formatCupFpsHudLine,
  getCupFpsMonitor,
  isCupFpsHudEnabled,
  type CupFpsSnapshot,
} from './cupFpsMonitor';
import {
  formatCupFpsWindowProgressLine,
  formatCupFpsWindowSummaryLines,
  parseCupFpsWindowSeconds,
  type CupFpsWindowSnapshot,
} from './cupFpsWindow';
import { isCupStatusBarVisible, resolveCupUiMode } from './cupBorderless';
import {
  formatRemainingMs,
  parseCupTimerDetail,
  type CupTimerBannerState,
} from '../composables/useTimerNotifications';

interface CupAvatarEngineApi {
  startAudioLipSync?: (analyser: AnalyserNode) => void;
  stopAudioLipSync?: () => void;
  onBargeIn?: () => void;
  setThinking?: (active: boolean) => void;
  setExpression?: (emotion: string, intensity?: number, holdMs?: number) => void;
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
  /** Cho phép tiêm composable nhận diện mặt giả trong test (mặc định dùng `useFaceTracking`). */
  faceTracking?: UseFaceTrackingReturn;
  /** Độ trễ trước khi màn hình tối nhẹ sau khi `PRESENCE` vắng mặt (ms, tuỳ chỉnh trong test). */
  awayDimStartMs?: number;
  /** Độ trễ trước khi màn hình tối sâu sau khi `PRESENCE` vắng mặt (ms, tuỳ chỉnh trong test). */
  awayDeepDimMs?: number;
  /** Phiên bản hiển thị trong trang thông tin nhỏ. */
  appVersion?: string;
  /** Tắt cứng ở v1 (`false`, QD-BODYLINK Q7 & QD-D21-CUP-MCP); chỉ bật ở GĐ5 / test riêng tư. */
  cameraToolEnabled?: boolean;
  /** Trạng thái nắp che camera vật lý GĐ5 (nếu có cảm biến). */
  shutterClosed?: boolean;
  /** Cho phép tiêm hàm chụp đúng 1 khung ảnh khi kiểm thử GĐ5. */
  capturePhotoFrame?: (opts: { maxWidth: number; quality: number }) => Promise<CapturedJpegFrame | null>;
  /** Hồ sơ hiển thị (`'pi'` cho Raspberry Pi 5 hoặc `'default'`); mặc định đọc từ `?profile=` hoặc `<meta name="liva-cup-profile">`. */
  renderProfile?: CupRenderProfileName;
  /** Chu kỳ dịch điểm ảnh chống lưu ảnh AMOLED (ms, tuỳ chỉnh trong test). */
  amoledShiftIntervalMs?: number;
  /** Bán kính dịch điểm ảnh AMOLED (px, luôn bị kẹp trần `AMOLED_PIXEL_SHIFT_MAX_PX`). */
  amoledShiftRadiusPx?: number;
  /** Thời gian rảnh trước khi làm mờ phần tử tĩnh trên màn AMOLED (ms, tuỳ chỉnh trong test). */
  amoledStaticFadeIdleMs?: number;
  /** Bật/tắt dòng đo FPS góc màn hình (`?fps=1`, mặc định tắt — đọc `FPS_METRICS` thật từ worker). */
  fpsHud?: boolean;
  /** Cửa sổ đo FPS theo giây (`?fps=1&fpswin=600`, mặc định tắt — chốt bảng tổng kết cho K74). */
  fpsWindowSec?: number | null;
}>();

const LOOPBACK_PREVIEW_HOSTS = new Set(['127.0.0.1', 'localhost', '::1', '[::1]']);

const frameRef = ref<HTMLElement | null>(null);
const engineRef = ref<CupAvatarEngineApi | null>(null);
const presenceVideoRef = ref<HTMLVideoElement | null>(null);
const renderProfileConfig: AvatarRenderProfileConfig = resolveCupRenderProfile({
  profileProp: props.renderProfile,
});
const fpsHudEnabled = props.fpsHud !== undefined ? props.fpsHud : isCupFpsHudEnabled();
const resolvedFpsWindowSec =
  props.fpsWindowSec !== undefined
    ? props.fpsWindowSec !== null && Number.isFinite(props.fpsWindowSec) && props.fpsWindowSec >= 1
      ? Math.floor(props.fpsWindowSec)
      : null
    : parseCupFpsWindowSeconds();
if (fpsHudEnabled && resolvedFpsWindowSec !== null) {
  const existingWin = getCupFpsMonitor().getWindowSnapshot();
  if (!existingWin || existingWin.durationSec !== resolvedFpsWindowSec) {
    getCupFpsMonitor().configureWindow(resolvedFpsWindowSec);
  }
}
const fpsSnapshot = ref<CupFpsSnapshot | null>(
  fpsHudEnabled ? getCupFpsMonitor().getSnapshot() : null,
);
const fpsWindowSnapshot = ref<CupFpsWindowSnapshot | null>(
  fpsHudEnabled ? getCupFpsMonitor().getWindowSnapshot() : null,
);
const fpsHudText = computed(() => formatCupFpsHudLine(fpsSnapshot.value));
const fpsWindowProgressText = computed(() =>
  fpsWindowSnapshot.value ? formatCupFpsWindowProgressLine(fpsWindowSnapshot.value) : '',
);
const fpsWindowSummaryLines = computed(() =>
  fpsWindowSnapshot.value?.status === 'completed'
    ? formatCupFpsWindowSummaryLines(fpsWindowSnapshot.value)
    : [],
);
const modelConfig = ref({
  filename: 'models/vrm/Liva.vrm',
  path: 'models/vrm/Liva.vrm',
  format: 'vrm',
});
const bridgeStatus = ref<CupControlStatusInbound | null>(null);
const bridgeError = ref<CupControlErrorInbound | null>(null);

const epochGate = new SpeakerEpochGate();
const MAX_PENDING_SPEAKER_ACKS = 256;
const pendingSpeakerAcks: Array<{ turnEpoch: number; chunkSeq: number }> = [];
let outboundSeqId = 1;
const nextSeqId = (): number => {
  const id = outboundSeqId;
  outboundSeqId = (outboundSeqId + 1) >>> 0 || 1;
  return id;
};

const speaker = useSpeakerPlayback({
  channel: '[Cup]',
  preRollBufferSec: 0.04,
  useMasterGain: false,
  enableAnalyser: true,
  onChunkScheduled: ({ startTimeSec, durationSec }) => {
    noteChunkScheduled(startTimeSec, durationSec);
    engineRef.value?.scheduleChunk?.(startTimeSec, durationSec);
    while (pendingSpeakerAcks.length > 0 && !epochGate.accepts(pendingSpeakerAcks[0].turnEpoch)) {
      pendingSpeakerAcks.shift();
    }
    const ackTarget = pendingSpeakerAcks.shift();
    if (ackTarget && activeTransport.state === 'connected') {
      try {
        activeTransport.sendFrame(nextSeqId(), {
          type: 'ack_playing',
          data: {
            turn_epoch: ackTarget.turnEpoch,
            played_seq_id: ackTarget.chunkSeq,
          },
        });
      } catch (err) {
        logger.warn(
          '[Cup]',
          `Không gửi được ACK_PLAYING: ${err instanceof Error ? err.message : String(err)}`,
        );
      }
    }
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

interface ResolvedTransport {
  transport: CupTransport;
  demoMockStatus: CupControlStatusInbound | null;
  demoCameraNotice: boolean;
}

function parseDemoMockStatus(params: URLSearchParams): CupControlStatusInbound {
  const raw = params.get('demoState') ?? 'connected';
  const valid: CupBridgeConnectionStatus[] = ['connected', 'reconnecting', 'unpaired', 'connecting', 'pairing'];
  const connection: CupBridgeConnectionStatus = valid.includes(raw as CupBridgeConnectionStatus)
    ? (raw as CupBridgeConnectionStatus)
    : 'connected';
  const paired = connection !== 'unpaired' && connection !== 'pairing';
  return {
    type: 'status',
    connection,
    paired,
    server_host: paired ? '192.168.1.25' : null,
    server_port: paired ? 9443 : null,
    attempt: connection === 'reconnecting' ? 3 : undefined,
    backoff_ms: connection === 'reconnecting' ? 4000 : undefined,
  };
}

function resolveDefaultTransport(): ResolvedTransport {
  if (props.transport) return { transport: props.transport, demoMockStatus: null, demoCameraNotice: false };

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
  let demoMockStatus: CupControlStatusInbound | null = null;
  let demoCameraNotice = false;

  if (
    !props.wsUrl &&
    token &&
    typeof window !== 'undefined' &&
    window.location?.host &&
    window.location.port !== '' &&
    window.location.port !== '5173'
  ) {
    const isHttp = window.location.protocol === 'http:' || window.location.protocol === 'https:';
    const isLoopbackHost = LOOPBACK_PREVIEW_HOSTS.has(window.location.hostname.toLowerCase());
    if (isHttp && isLoopbackHost) {
      const wsProto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
      wsUrl = `${wsProto}//${window.location.host}/ws`;
    }
  }

  if (typeof window !== 'undefined' && window.location?.search) {
    const params = new URLSearchParams(window.location.search);
    if (import.meta.env.DEV && !props.wsUrl && params.get('ws')) {
      wsUrl = params.get('ws') ?? wsUrl;
    }
    const isLoopbackPreview = LOOPBACK_PREVIEW_HOSTS.has(window.location.hostname.toLowerCase());
    // Chỉ cho phép ?mock=1 khi đang chạy cục bộ và KHÔNG có token cầu nối thật (an toàn cho vite preview).
    if (params.get('mock') === '1' && !token && (import.meta.env.DEV || isLoopbackPreview)) {
      useMock = true;
      demoMockStatus = parseDemoMockStatus(params);
      demoCameraNotice = params.get('demoCameraNotice') === '1';
    }
  }

  if (useMock) {
    return { transport: new MockCupTransport(), demoMockStatus, demoCameraNotice };
  }
  return {
    transport: new WebSocketCupTransport({ url: wsUrl, token }),
    demoMockStatus: null,
    demoCameraNotice: false,
  };
}

const resolvedTransport = resolveDefaultTransport();
const activeTransport = resolvedTransport.transport;
const transportState = ref<CupConnectionState>(activeTransport.state);
const hasEverConnected = ref(false);
const connectFailed = ref(false);

const uiState = computed(() =>
  deriveCupUiState(transportState.value, bridgeStatus.value, hasEverConnected.value, connectFailed.value),
);
const isSleeping = computed(() => uiState.value.isSleeping);

// ── Chế độ không viền (cupBorderless.ts): trên cốc thật không vẽ gì chạy dọc mép màn ──
const cupUiMode = resolveCupUiMode({ profile: renderProfileConfig.profile });
const isBorderless = cupUiMode === 'borderless';
const isStatusBarVisible = computed(() =>
  isCupStatusBarVisible({
    uiMode: cupUiMode,
    connectionState: uiState.value.connectionState,
    paired: uiState.value.paired,
  }),
);

// ── Nút nói (bấm để nói, giữ >= 650 ms để tắt/mở mic) & trạng thái khoá mic từ cầu nối (M34) ──
const micMode = ref<CupMicMode>('idle');
const isPressingTalk = ref(false);
const isBridgeMicMuted = computed(() => bridgeStatus.value?.mic_muted === true);
const effectiveMicMode = computed<CupMicMode>(() => (isBridgeMicMuted.value ? 'muted' : micMode.value));
const isMicMuted = computed(() => effectiveMicMode.value === 'muted');
const talkController = new CupTalkButtonController({
  onModeChange: (next) => {
    micMode.value = next;
  },
});

watch(isBridgeMicMuted, (muted) => {
  if (muted) {
    talkController.forceIdleIfTalking();
  }
});

const micButtonLabel = computed(() => {
  if (isBridgeMicMuted.value || micMode.value === 'muted') return 'Mic đang tắt';
  if (micMode.value === 'talking') return 'Đang nói…';
  return 'Bấm để nói';
});

const micButtonHint = computed(() => {
  if (isBridgeMicMuted.value) return 'Đã khoá bằng nút trên đế · bấm nút đế để mở';
  if (micMode.value === 'muted') return 'Bấm nói · Giữ mở mic (Space)';
  if (micMode.value === 'talking') return 'Bấm dừng · Giữ tắt mic (Space)';
  return 'Bấm nói · Giữ tắt mic (Space)';
});

function onTalkPressStart(): void {
  screenDimmer.wakeByInteraction();
  amoledGuard.notifyInteraction();
  if (isBridgeMicMuted.value) return;
  isPressingTalk.value = true;
  talkController.pressStart();
}

function onTalkPressEnd(): void {
  if (!isPressingTalk.value) return;
  isPressingTalk.value = false;
  talkController.pressEnd();
}

function onTalkPressCancel(): void {
  isPressingTalk.value = false;
  talkController.pressCancel();
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
}

function handleWindowKeyDown(event: KeyboardEvent): void {
  if (isEditableElement(event.target)) return;
  amoledGuard.notifyInteraction();
  const infoAction = resolveInfoShortcutAction(event, isInfoOpen.value);
  if (infoAction === 'toggle') {
    event.preventDefault();
    toggleInfoPanel();
    return;
  }
  if (infoAction === 'close') {
    event.preventDefault();
    closeInfoPanel();
    return;
  }
  if (event.code !== 'Space' || event.repeat) return;
  event.preventDefault();
  onTalkPressStart();
}

function handleWindowKeyUp(event: KeyboardEvent): void {
  if (event.code !== 'Space' || isEditableElement(event.target)) return;
  event.preventDefault();
  onTalkPressEnd();
}

function handleWindowBlur(): void {
  onTalkPressCancel();
}

/** Gửi khung PCM 16 kHz (`MIC_IN`) khi và chỉ khi người dùng đang mở nói, mic không bị khoá và LIVA đang kết nối. */
function sendMicSamples(samples: number[], timestampMs: number = Date.now()): boolean {
  if (isBridgeMicMuted.value || micMode.value !== 'talking') return false;
  if (isSleeping.value || uiState.value.connectionState !== 'connected') return false;
  if (activeTransport.state !== 'connected') return false;
  try {
    activeTransport.sendFrame(nextSeqId(), {
      type: 'mic_in',
      data: { timestamp_ms: timestampMs, samples },
    });
    return true;
  } catch (err) {
    logger.warn('[Cup]', `Không gửi được khung MIC_IN: ${err instanceof Error ? err.message : String(err)}`);
    return false;
  }
}

const micCapture = createCupMicCapture({
  onSamples: (samples, timestampMs) => {
    sendMicSamples(samples, timestampMs);
  },
  onError: (err) => {
    logger.warn('[Cup]', `Lỗi thu micro cốc: ${err instanceof Error ? err.message : String(err)}`);
  },
});

watch(
  [effectiveMicMode, () => uiState.value.connectionState, isSleeping],
  ([mode, conn, sleeping]) => {
    if (mode === 'talking' && conn === 'connected' && !sleeping) {
      void micCapture.start();
    } else {
      micCapture.stop();
    }
  },
  { flush: 'post' },
);

// ── Nhận diện hiện diện (`PRESENCE`, khử rung 500 ms / 15 000 ms, không gửi ảnh) ──
const faceTracking = props.faceTracking ?? useFaceTracking();
const presenceState = ref<PresenceState | 'unknown'>('unknown');
const isPresenceCameraOn = computed(() => Boolean(unref(faceTracking.isTracking)));

const presenceTracker = new CupPresenceTracker({
  onEmit: (payload: PresenceData) => {
    presenceState.value = payload.state;
    if (activeTransport.state !== 'connected' || uiState.value.connectionState !== 'connected') {
      return;
    }
    try {
      activeTransport.sendFrame(nextSeqId(), { type: 'presence', data: payload });
    } catch (err) {
      logger.warn('[Cup]', `Không gửi được sự kiện PRESENCE: ${err instanceof Error ? err.message : String(err)}`);
    }
  },
});

const presenceLabel = computed(() => {
  if (!isPresenceCameraOn.value) return 'Hiện diện: tắt';
  if (presenceState.value === 'present') return 'Có người';
  if (presenceState.value === 'away') return 'Vắng mặt';
  return 'Đang quan sát…';
});

async function togglePresenceCamera(): Promise<void> {
  amoledGuard.notifyInteraction();
  if (unref(faceTracking.isTracking)) {
    faceTracking.stopTracking();
    presenceTracker.reset();
    presenceState.value = 'unknown';
    return;
  }
  const videoEl = presenceVideoRef.value;
  if (!videoEl) return;
  await faceTracking.startTracking(videoEl);
}

watch(
  () => {
    const tracking = Boolean(unref(faceTracking.isTracking));
    const data = unref(faceTracking.faceData);
    return [tracking, Boolean(data?.isDetected), data?.confidence ?? 0] as const;
  },
  ([tracking, isDetected, confidence]) => {
    if (!tracking) return;
    presenceTracker.feed({ isDetected, confidence });
  },
);

let hasQueuedAudio = false;
const activeExpression = ref<CupExpressionName>('neutral');
const cameraNotice = ref<CupCameraNoticeState>({
  visible: false,
  phase: 'idle',
  message: '',
});

// ── Uỷ quyền MCP từ `liva-cup-bridge` (`QD-D21-CUP-MCP` Phương án C) ──────────
const mcpDelegate = new CupMcpUiDelegate({
  cameraToolEnabled: props.cameraToolEnabled ?? DEFAULT_CAMERA_TOOL_ENABLED,
  applyExpression: (emotion, intensity, holdMs) => {
    activeExpression.value = emotion;
    engineRef.value?.setExpression?.(emotion, intensity, holdMs);
  },
  getUiState: () => ({
    sleeping: isSleeping.value,
    connectionState: uiState.value.connectionState,
    paired: uiState.value.paired,
    presenceState: presenceState.value,
    activeExpression: activeExpression.value,
    cameraNoticeVisible: cameraNotice.value.visible,
    shutterClosed: props.shutterClosed ?? false,
  }),
  onCameraNoticeChange: (next) => {
    cameraNotice.value = next;
  },
  captureFrame: props.capturePhotoFrame,
});

async function handleMcpUiRequest(request: CupControlMcpUiRequestInbound): Promise<void> {
  const response = await mcpDelegate.handleRequest(request);
  if (!isMounted || activeTransport.state !== 'connected') return;
  try {
    activeTransport.sendControl(response);
  } catch (err) {
    logger.warn(
      '[Cup]',
      `Không gửi được mcp_ui_response (${request.req_id}): ${err instanceof Error ? err.message : String(err)}`,
    );
  }
}

// ── Phần 3 (D27): Đèn báo "đang nghe", tối màn theo PRESENCE & trang thông tin nhỏ ──
const brainState = ref<BrainState | null>(null);
const cupTimerOverlay = ref<Exclude<CupTimerBannerState, { mode: 'clear' }> | null>(null);
const dismissCupTimerOverlay = () => {
  cupTimerOverlay.value = null;
};
const listeningIndicator = computed(() =>
  deriveCupListeningIndicator({
    micMode: effectiveMicMode.value,
    brainState: brainState.value,
    isSleeping: isSleeping.value,
    connectionState: uiState.value.connectionState,
  }),
);
const isBrainSpeaking = computed(
  () =>
    !isSleeping.value &&
    uiState.value.connectionState === 'connected' &&
    brainState.value === 'speaking',
);

const screenDimmer = new CupScreenDimmerController({
  dimStartDelayMs: props.awayDimStartMs,
  deepDimDelayMs: props.awayDeepDimMs,
  onChange: (next) => {
    dimSnapshot.value = next;
  },
});
const dimSnapshot = ref<CupScreenDimSnapshot>(screenDimmer.getSnapshot());
const isPresenceDimmed = computed(() => dimSnapshot.value.isDimmed && !isSleeping.value);

// ── Chống lưu ảnh AMOLED (D49): dịch điểm ảnh vòng tròn + mờ phần tử tĩnh khi rảnh ──
const amoledGuard = new CupAmoledGuardController({
  shiftIntervalMs: props.amoledShiftIntervalMs,
  shiftRadiusPx: props.amoledShiftRadiusPx,
  staticFadeIdleMs: props.amoledStaticFadeIdleMs,
  autoStart: false,
  onChange: (next) => {
    amoledSnapshot.value = next;
  },
});
const amoledSnapshot = ref<CupAmoledGuardSnapshot>(amoledGuard.getSnapshot());
const amoledFrameStyle = computed<Record<string, string>>(() => ({
  transform: `translate3d(${amoledSnapshot.value.shiftX}px, ${amoledSnapshot.value.shiftY}px, 0)`,
  '--cup-amoled-static-opacity': String(amoledSnapshot.value.staticElementsOpacity),
}));

function wakeScreen(): void {
  screenDimmer.wakeByInteraction();
  amoledGuard.notifyInteraction();
}

watch(presenceState, (next) => {
  screenDimmer.updatePresence(next);
});

watch(
  () => listeningIndicator.value.active || brainState.value === 'speaking',
  (active) => {
    if (active) {
      screenDimmer.wakeByInteraction();
      amoledGuard.notifyStateChange();
    }
  },
);

watch(
  () => [
    uiState.value.connectionState,
    uiState.value.paired,
    effectiveMicMode.value,
    brainState.value,
    isSleeping.value,
  ],
  () => {
    amoledGuard.notifyStateChange();
  },
);

const isInfoOpen = ref(false);
const infoGesture = new CupInfoGestureDetector();
const cupHostDisplay = computed(() => {
  if (typeof window !== 'undefined' && window.location?.host) {
    return window.location.host;
  }
  return '127.0.0.1:9444';
});
const infoSnapshot = computed(() =>
  buildCupInfoSnapshot({
    bridgeStatus: bridgeStatus.value,
    uiState: uiState.value,
    cupHost: cupHostDisplay.value,
    appVersion: props.appVersion ?? CUP_APP_VERSION,
  }),
);

function openInfoPanel(): void {
  screenDimmer.wakeByInteraction();
  amoledGuard.notifyInteraction();
  isInfoOpen.value = true;
}

function closeInfoPanel(): void {
  isInfoOpen.value = false;
}

function toggleInfoPanel(): void {
  if (isInfoOpen.value) {
    closeInfoPanel();
  } else {
    openInfoPanel();
  }
}

function getFrameRelativePoint(event: PointerEvent): { x: number; y: number } {
  const rect = frameRef.value?.getBoundingClientRect();
  if (!rect || (rect.width === 0 && rect.height === 0)) {
    return { x: event.clientX, y: event.clientY };
  }
  return { x: event.clientX - rect.left, y: event.clientY - rect.top };
}

function handleFramePointerDown(event: PointerEvent): void {
  screenDimmer.wakeByInteraction();
  amoledGuard.notifyInteraction();
  infoGesture.beginSwipe(getFrameRelativePoint(event));
}

function handleFramePointerUp(event: PointerEvent): void {
  const action = infoGesture.endSwipe(getFrameRelativePoint(event), isInfoOpen.value);
  if (action === 'open') {
    openInfoPanel();
  } else if (action === 'close') {
    closeInfoPanel();
  }
}

function handleFramePointerCancel(): void {
  infoGesture.cancelSwipe();
}

function handleStatusBarTap(): void {
  screenDimmer.wakeByInteraction();
  amoledGuard.notifyInteraction();
  if (infoGesture.recordTopTap() === 'toggle') {
    toggleInfoPanel();
  }
}

// ── Ngủ / tự tỉnh khi mất hoặc phục hồi kết nối LIVA (GĐ5) ───────────────────
watch(isSleeping, (sleeping, wasSleeping) => {
  if (sleeping) {
    micCapture.stop();
    brainState.value = null;
    talkController.forceIdleIfTalking();
    pendingSpeakerAcks.length = 0;
    if (hasQueuedAudio) {
      speaker.flush();
      hasQueuedAudio = false;
    }
    resetVisemes();
    setAvatarRimState('idle');
    engineRef.value?.setThinking?.(false);
    activeExpression.value = 'relaxed';
    engineRef.value?.setExpression?.('relaxed');
  } else if (wasSleeping) {
    activeExpression.value = 'neutral';
    engineRef.value?.setExpression?.('neutral');
  }
});

const unsubscribers: Array<() => void> = [];
let isMounted = false;
let prevHtmlBg: string | null = null;
let prevBodyBg: string | null = null;

function handleControl(message: CupControlInbound): void {
  switch (message.type) {
    case 'status':
      bridgeStatus.value = message;
      bridgeError.value = null;
      if (message.connection === 'connected') {
        hasEverConnected.value = true;
      }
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
          `Ghép đôi thất bại (${message.error_code ?? 'unknown'}): ${message.message ?? ''}`,
        );
      }
      break;
    case 'mcp_ui_request':
      void handleMcpUiRequest(message);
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
      const { state, detail } = message.data;
      brainState.value = state;
      setAvatarRimState(mapBrainStateToRimState(state));
      engineRef.value?.setThinking?.(state === 'thinking');
      const parsedTimer = parseCupTimerDetail(detail);
      if (parsedTimer) {
        cupTimerOverlay.value = parsedTimer.mode === 'clear' ? null : parsedTimer;
      }
      if (state === 'interrupted') {
        pendingSpeakerAcks.length = 0;
        speaker.flush();
        resetVisemes();
        engineRef.value?.flush?.();
      }
      break;
    }

    case 'speaker_out': {
      if (!epochGate.accepts(message.data.turn_epoch)) return;
      if (message.data.samples.length === 0 || message.data.sample_rate <= 0) return;
      const payload = encodeSpeakerPayloadFromBodyLink(message.data);
      if (pendingSpeakerAcks.length >= MAX_PENDING_SPEAKER_ACKS) {
        pendingSpeakerAcks.shift();
      }
      pendingSpeakerAcks.push({
        turnEpoch: message.data.turn_epoch,
        chunkSeq: message.data.chunk_seq,
      });
      hasQueuedAudio = true;
      void speaker.enqueueSpeakerPayload(payload);
      break;
    }

    case 'flush': {
      epochGate.observeFlush(message.data.min_turn_epoch);
      pendingSpeakerAcks.length = 0;
      resetVisemes();
      hasQueuedAudio = false;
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
  initFontSize();
  unsubscribers.push(attachFontSizeStorageSync());
  amoledGuard.start();
  if (renderProfileConfig.profile === 'pi' && typeof document !== 'undefined') {
    prevHtmlBg = document.documentElement.style.backgroundColor;
    document.documentElement.style.backgroundColor = AMOLED_TRUE_BLACK_HEX;
    if (document.body) {
      prevBodyBg = document.body.style.backgroundColor;
      document.body.style.backgroundColor = AMOLED_TRUE_BLACK_HEX;
    }
  }
  if (typeof window !== 'undefined') {
    window.addEventListener('keydown', handleWindowKeyDown);
    window.addEventListener('keyup', handleWindowKeyUp);
    window.addEventListener('blur', handleWindowBlur);
  }
  if (fpsHudEnabled) {
    unsubscribers.push(
      getCupFpsMonitor().subscribe((snap) => {
        fpsSnapshot.value = snap;
      }),
      getCupFpsMonitor().subscribeWindow((winSnap) => {
        fpsWindowSnapshot.value = winSnap;
      }),
    );
  }
  unsubscribers.push(
    activeTransport.onEnvelope(handleEnvelope),
    activeTransport.onControl(handleControl),
    activeTransport.onStateChange((next) => {
      transportState.value = next;
      if (next === 'connected') {
        hasEverConnected.value = true;
        connectFailed.value = false;
      }
    }),
    activeTransport.onError((err) => {
      logger.warn('[Cup]', `Transport error: ${err.message}`);
    }),
  );
  void activeTransport
    .connect()
    .then(() => {
      if (!isMounted) return;
      transportState.value = activeTransport.state;
      activeTransport.sendControl({ type: 'get_status' });
      if (resolvedTransport.demoMockStatus && activeTransport instanceof MockCupTransport) {
        activeTransport.emitControl(resolvedTransport.demoMockStatus);
        if (resolvedTransport.demoCameraNotice) {
          activeTransport.emitControl({
            type: 'mcp_ui_request',
            req_id: 'demo-camera-notice',
            action: 'camera_notice',
            params: {
              visible: true,
              phase: 'capturing',
              message: DEFAULT_CAMERA_NOTICE_MESSAGE,
            },
          });
        }
      }
    })
    .catch((err) => {
      if (isMounted) {
        connectFailed.value = true;
        transportState.value = activeTransport.state;
      }
      logger.warn(
        '[Cup]',
        `Không thể kết nối liva-cup-bridge: ${err instanceof Error ? err.message : String(err)}`,
      );
    });
});

onUnmounted(() => {
  isMounted = false;
  if (typeof window !== 'undefined') {
    window.removeEventListener('keydown', handleWindowKeyDown);
    window.removeEventListener('keyup', handleWindowKeyUp);
    window.removeEventListener('blur', handleWindowBlur);
  }
  while (unsubscribers.length > 0) {
    const unsub = unsubscribers.pop();
    unsub?.();
  }
  micCapture.stop();
  pendingSpeakerAcks.length = 0;
  talkController.dispose();
  presenceTracker.dispose();
  screenDimmer.dispose();
  amoledGuard.dispose();
  if (renderProfileConfig.profile === 'pi' && typeof document !== 'undefined') {
    if (prevHtmlBg !== null) {
      document.documentElement.style.backgroundColor = prevHtmlBg;
      prevHtmlBg = null;
    }
    if (document.body && prevBodyBg !== null) {
      document.body.style.backgroundColor = prevBodyBg;
      prevBodyBg = null;
    }
  }
  infoGesture.reset();
  mcpDelegate.dispose();
  if (unref(faceTracking.isTracking)) {
    faceTracking.stopTracking();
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
  uiState,
  isSleeping,
  micMode,
  isBridgeMicMuted,
  isMicMuted,
  presenceState,
  isPresenceCameraOn,
  activeExpression,
  cameraNotice,
  mcpDelegate,
  sendMicSamples,
  togglePresenceCamera,
  brainState,
  isBrainSpeaking,
  listeningIndicator,
  dimSnapshot,
  isPresenceDimmed,
  amoledSnapshot,
  isInfoOpen,
  infoSnapshot,
  openInfoPanel,
  closeInfoPanel,
  toggleInfoPanel,
  wakeScreen,
  renderProfile: renderProfileConfig,
  fpsHudEnabled,
  fpsSnapshot,
  fpsWindowSnapshot,
});
</script>

<template>
  <main
    class="cup-stage"
    :class="{ 'cup-stage--pi': renderProfileConfig.disableBackdropBlur }"
    data-testid="cup-stage"
    :data-render-profile="renderProfileConfig.profile"
    :data-true-black="String(renderProfileConfig.profile === 'pi')"
    :data-ui-mode="cupUiMode"
  >
    <div
      ref="frameRef"
      class="cup-frame"
      :class="{
        'cup-frame--sleeping': isSleeping,
        'cup-frame--listening': listeningIndicator.active,
        'cup-frame--speaking': isBrainSpeaking,
        'cup-frame--presence-dimming': !isSleeping && dimSnapshot.level === 'dimming',
        'cup-frame--presence-dimmed': !isSleeping && dimSnapshot.level === 'dimmed',
        'cup-frame--static-faded': amoledSnapshot.staticElementsFaded,
        'cup-frame--borderless': isBorderless,
      }"
      :style="amoledFrameStyle"
      data-testid="cup-frame"
      :data-sleeping="String(isSleeping)"
      :data-listening="String(listeningIndicator.active)"
      :data-speaking="String(isBrainSpeaking)"
      :data-brain-state="brainState ?? 'idle'"
      :data-dim-level="dimSnapshot.level"
      :data-amoled-shift="`${amoledSnapshot.shiftX},${amoledSnapshot.shiftY}`"
      :data-amoled-static-faded="String(amoledSnapshot.staticElementsFaded)"
      @pointerdown="handleFramePointerDown"
      @pointerup="handleFramePointerUp"
      @pointercancel="handleFramePointerCancel"
    >
      <div class="cup-avatar-layer">
        <VRMEngine
          ref="engineRef"
          :model-config="modelConfig"
          :full-screen="true"
          :screen-pos="{ x: 0.5, y: 0.96 }"
          :avatar-scale="0.72"
          :render-profile="renderProfileConfig"
        />
      </div>

      <!-- Thanh trạng thái nối & ghép đôi (D20; chạm 3 lần để mở trang thông tin D27) -->
      <header
        class="cup-status-bar"
        :class="{ 'cup-status-bar--hidden': !isStatusBarVisible }"
        data-testid="cup-status-bar"
        :data-visible="String(isStatusBarVisible)"
        :data-ui-state="uiState.connectionState"
        :data-paired="String(uiState.paired)"
        :data-sleeping="String(isSleeping)"
        @click="handleStatusBarTap"
      >
        <span class="cup-pill" :class="`cup-pill--${uiState.connectionState}`" data-testid="cup-connection-pill">
          <span class="cup-dot" />
          {{ uiState.connectionLabel }}
          <span v-if="uiState.reconnectDetail" class="cup-pill-sub">({{ uiState.reconnectDetail }})</span>
        </span>
        <span class="cup-pill cup-pill--paired" :class="{ 'cup-pill--unpaired-tag': !uiState.paired }" data-testid="cup-paired-pill">
          {{ uiState.pairedLabel }}
        </span>
      </header>

      <!-- Dòng số liệu FPS góc màn hình (chỉ hiện khi bật ?fps=1; kèm ?fpswin=600 hiện bảng tổng kết K74) -->
      <div
        v-if="fpsHudEnabled"
        class="cup-fps-hud"
        :class="{ 'cup-fps-hud--summary': fpsWindowSnapshot?.status === 'completed' }"
        data-testid="cup-fps-hud"
        role="status"
        aria-live="off"
      >
        <template v-if="fpsWindowSnapshot?.status === 'completed'">
          <div class="cup-fps-summary" data-testid="cup-fps-window-summary">
            <div
              v-for="(line, idx) in fpsWindowSummaryLines"
              :key="idx"
              :class="idx === 0 ? 'cup-fps-summary-title' : 'cup-fps-summary-row'"
            >
              {{ line }}
            </div>
          </div>
        </template>
        <template v-else-if="fpsWindowSnapshot">
          <div>{{ fpsHudText }}</div>
          <div class="cup-fps-window-progress" data-testid="cup-fps-window-progress">
            {{ fpsWindowProgressText }}
          </div>
        </template>
        <template v-else>
          {{ fpsHudText }}
        </template>
      </div>

      <!-- Biểu ngữ cảnh báo rõ ràng khi mic đang tắt (nút phần cứng trên đế hoặc khoá mic cục bộ, M34) -->
      <div
        v-if="isMicMuted"
        class="cup-mic-muted-banner"
        data-testid="cup-mic-muted-banner"
        :data-source="isBridgeMicMuted ? 'hardware' : 'ui'"
        role="status"
        aria-live="polite"
      >
        <span class="cup-mic-muted-dot" aria-hidden="true" />
        <span class="cup-mic-muted-label">Mic đang tắt</span>
        <span class="cup-mic-muted-detail">
          {{ isBridgeMicMuted ? 'Đã khoá bằng nút trên đế' : 'Nhấn giữ hoặc bấm để mở lại' }}
        </span>
      </div>

      <!-- Đèn báo "đang nghe" trên màn hình khi mic mở hoặc LIVA đang lắng nghe (D27) -->
      <div
        v-if="listeningIndicator.active"
        class="cup-listening-banner"
        :class="{ 'cup-listening-banner--mic': listeningIndicator.micOpen }"
        data-testid="cup-listening-indicator"
        :data-listening="String(listeningIndicator.active)"
        :data-mic-open="String(listeningIndicator.micOpen)"
        :data-source="listeningIndicator.source"
        role="status"
        aria-live="polite"
      >
        <span class="cup-listening-led" data-testid="cup-listening-led" aria-hidden="true" />
        <span class="cup-listening-label">{{ listeningIndicator.label }}</span>
        <span class="cup-listening-detail">{{ listeningIndicator.detail }}</span>
      </div>

      <!-- Biểu ngữ "đang nói" trên màn hình khi LIVA đang phát lời đáp (`STATE: speaking`, K16) -->
      <div
        v-if="isBrainSpeaking && !listeningIndicator.active && !isMicMuted"
        class="cup-speaking-banner"
        data-testid="cup-speaking-indicator"
        :data-speaking="String(isBrainSpeaking)"
        role="status"
        aria-live="polite"
      >
        <span class="cup-speaking-led" data-testid="cup-speaking-led" aria-hidden="true" />
        <span class="cup-speaking-label">Đang nói</span>
        <span class="cup-speaking-detail">Lyra đang trả lời</span>
      </div>

      <!-- K27 (BL-02): Đếm ngược / báo thức trên màn Cốc qua trường `STATE.detail` có sẵn -->
      <button
        v-if="cupTimerOverlay"
        type="button"
        class="cup-timer-overlay"
        :class="`cup-timer-overlay--${cupTimerOverlay.mode}`"
        data-testid="cup-timer-overlay"
        :data-timer-mode="cupTimerOverlay.mode"
        :data-timer-id="cupTimerOverlay.id"
        role="alert"
        aria-live="assertive"
        @click="dismissCupTimerOverlay"
      >
        <span class="cup-timer-label">
          {{
            cupTimerOverlay.mode === 'fired'
              ? cupTimerOverlay.kind === 'alarm'
                ? '⏰ Báo thức'
                : '⏰ Hết giờ'
              : '⏳ Đếm ngược'
          }}: {{ cupTimerOverlay.label }}
        </span>
        <span v-if="cupTimerOverlay.mode === 'countdown'" class="cup-timer-clock" data-testid="cup-timer-clock">
          {{ formatRemainingMs(cupTimerOverlay.remainingMs) }}
        </span>
      </button>

      <!-- Biểu ngữ cảnh báo riêng tư khi camera sắp/đang chụp theo yêu cầu MCP (QD-D21-CUP-MCP) -->
      <div
        v-if="cameraNotice.visible"
        class="cup-camera-notice"
        data-testid="cup-camera-notice"
        :data-phase="cameraNotice.phase"
        role="alert"
        aria-live="assertive"
      >
        <span class="cup-camera-notice-dot" aria-hidden="true" />
        <span class="cup-camera-notice-text">{{ cameraNotice.message }}</span>
      </div>

      <!-- Lớp phủ ngủ & màn tối dần khi mất kết nối LIVA (GĐ5) -->
      <div v-if="isSleeping" class="cup-sleep-overlay" data-testid="cup-sleep-overlay" role="status">
        <span class="cup-sleep-zzz" aria-hidden="true">Z z z</span>
        <span class="cup-sleep-text">Lyra đang nghỉ — chờ nối lại với LIVA</span>
      </div>

      <!-- Lớp làm tối dần khi vắng người lâu theo PRESENCE (D27) -->
      <div
        v-if="isPresenceDimmed"
        class="cup-presence-dim-overlay"
        :class="`cup-presence-dim-overlay--${dimSnapshot.level}`"
        data-testid="cup-presence-dim-overlay"
        :data-dim-level="dimSnapshot.level"
        :data-brightness="String(dimSnapshot.brightness)"
        role="status"
      >
        <span v-if="dimSnapshot.level === 'dimmed'" class="cup-presence-dim-hint">
          Vắng người · chạm màn hình hoặc tiến lại gần để sáng lại
        </span>
      </div>

      <!-- Trang thông tin nhỏ: IP, ghép đôi, phiên bản (mở bằng cử chỉ hoặc phím I / F1, D27) -->
      <CupInfoOverlay
        v-if="isInfoOpen"
        :info="infoSnapshot"
        @close="closeInfoPanel"
      />

      <!-- Cụm điều khiển đáy: nút nói / giữ tắt mic + nhận diện hiện diện cục bộ -->
      <footer class="cup-controls" data-testid="cup-controls">
        <button
          type="button"
          class="cup-presence-btn"
          :class="{ 'cup-presence-btn--active': isPresenceCameraOn }"
          data-testid="cup-presence-toggle"
          :data-presence="presenceState"
          :aria-pressed="isPresenceCameraOn"
          @click="togglePresenceCamera"
        >
          <span class="cup-presence-dot" :class="`cup-presence-dot--${presenceState}`" />
          <span data-testid="cup-presence-pill">{{ presenceLabel }}</span>
        </button>

        <button
          type="button"
          class="cup-talk-btn"
          :class="[`cup-talk-btn--${effectiveMicMode}`, { 'cup-talk-btn--pressing': isPressingTalk }]"
          data-testid="cup-talk-button"
          :data-mic-mode="effectiveMicMode"
          :aria-pressed="effectiveMicMode === 'talking'"
          @pointerdown.prevent="onTalkPressStart"
          @pointerup="onTalkPressEnd"
          @pointercancel="onTalkPressCancel"
          @pointerleave="onTalkPressCancel"
        >
          <span class="cup-talk-label">{{ micButtonLabel }}</span>
          <span class="cup-talk-hint">{{ micButtonHint }}</span>
        </button>
      </footer>

      <video
        ref="presenceVideoRef"
        class="cup-presence-video"
        muted
        playsinline
        aria-hidden="true"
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
  will-change: transform;
  font-family: system-ui, -apple-system, 'Segoe UI', sans-serif;
}

.cup-avatar-layer {
  position: absolute;
  inset: 0;
  opacity: 1;
  filter: none;
  transition: opacity 1.8s ease, filter 1.8s ease;
}

.cup-frame--sleeping .cup-avatar-layer {
  opacity: 0.22;
  filter: brightness(0.35) saturate(0.45);
}

.cup-frame--presence-dimming .cup-avatar-layer {
  opacity: 0.56;
  filter: brightness(0.55);
  transition: opacity 2.2s ease, filter 2.2s ease;
}

.cup-frame--presence-dimmed .cup-avatar-layer {
  opacity: 0.2;
  filter: brightness(0.24) saturate(0.6);
  transition: opacity 2.4s ease, filter 2.4s ease;
}

.cup-frame--listening {
  box-shadow: inset 0 0 0 2px rgba(52, 211, 153, 0.72), inset 0 0 36px rgba(16, 185, 129, 0.28);
}

.cup-status-bar {
  position: absolute;
  top: 20px;
  left: 16px;
  right: 16px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  z-index: 10;
  pointer-events: auto;
  user-select: none;
}

.cup-fps-hud {
  position: absolute;
  top: 62px;
  right: 16px;
  padding: 4px 10px;
  border-radius: 6px;
  background: rgba(0, 0, 0, 0.78);
  border: 1px solid rgba(148, 163, 184, 0.45);
  color: #e2e8f0;
  font-family: ui-monospace, 'SFMono-Regular', Menlo, Consolas, monospace;
  font-size: 11px;
  line-height: 1.3;
  letter-spacing: 0.01em;
  z-index: 12;
  pointer-events: none;
  user-select: none;
  white-space: nowrap;
}

.cup-fps-hud--summary {
  padding: 10px 14px;
  background: rgba(0, 0, 0, 0.92);
  border: 2px solid rgba(52, 211, 153, 0.85);
  color: #f8fafc;
  font-size: 13px;
  line-height: 1.45;
}

.cup-fps-window-progress {
  margin-top: 2px;
  color: #93c5fd;
  font-size: 11px;
}

.cup-fps-summary-title {
  color: #6ee7b7;
  font-weight: 700;
  margin-bottom: 4px;
}

.cup-fps-summary-row {
  color: #f8fafc;
}

.cup-listening-banner {
  position: absolute;
  top: 64px;
  left: 50%;
  transform: translateX(-50%);
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 7px 14px;
  border-radius: 999px;
  background: rgba(6, 78, 59, 0.84);
  border: 1px solid rgba(52, 211, 153, 0.78);
  box-shadow: 0 0 22px rgba(16, 185, 129, 0.45);
  color: #ecfdf5;
  z-index: 14;
  pointer-events: none;
}

.cup-mic-muted-banner {
  position: absolute;
  top: 64px;
  left: 50%;
  transform: translateX(-50%);
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 8px 16px;
  border-radius: 999px;
  background: rgba(127, 29, 29, 0.9);
  border: 1px solid rgba(248, 113, 113, 0.88);
  box-shadow: 0 0 24px rgba(220, 38, 38, 0.5);
  color: #fef2f2;
  z-index: 15;
  pointer-events: none;
  white-space: nowrap;
}

.cup-mic-muted-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: #f87171;
  box-shadow: 0 0 10px rgba(248, 113, 113, 0.9);
  flex-shrink: 0;
}

.cup-mic-muted-label {
  font-size: 13px;
  font-weight: 700;
  letter-spacing: 0.02em;
}

.cup-mic-muted-detail {
  font-size: 11px;
  color: rgba(254, 226, 226, 0.9);
}

.cup-listening-banner--mic {
  background: rgba(4, 120, 87, 0.9);
  border-color: rgba(110, 231, 183, 0.92);
  box-shadow: 0 0 28px rgba(16, 185, 129, 0.65);
}

.cup-listening-led {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: #34d399;
  box-shadow: 0 0 10px #34d399, 0 0 20px rgba(52, 211, 153, 0.9);
  animation: cup-led-pulse 1.2s ease-in-out infinite;
}

.cup-listening-label {
  font-size: 12.5px;
  font-weight: 700;
  letter-spacing: 0.02em;
}

.cup-listening-detail {
  font-size: 11px;
  color: rgba(209, 250, 229, 0.9);
}

.cup-speaking-banner {
  position: absolute;
  top: 64px;
  left: 50%;
  transform: translateX(-50%);
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 7px 14px;
  border-radius: 999px;
  background: rgba(12, 74, 110, 0.88);
  border: 1px solid rgba(56, 189, 248, 0.82);
  box-shadow: 0 0 22px rgba(14, 165, 233, 0.45);
  color: #f0f9ff;
  z-index: 14;
  pointer-events: none;
  white-space: nowrap;
}

.cup-timer-overlay {
  position: absolute;
  top: 112px;
  left: 50%;
  transform: translateX(-50%);
  display: inline-flex;
  align-items: center;
  gap: 10px;
  padding: 8px 16px;
  border-radius: 999px;
  background: rgba(120, 53, 15, 0.92);
  border: 1px solid rgba(251, 191, 36, 0.9);
  box-shadow: 0 0 24px rgba(245, 158, 11, 0.55);
  color: #fef3c7;
  font-size: 13px;
  font-weight: 700;
  z-index: 18;
  cursor: pointer;
  white-space: nowrap;
}

.cup-timer-overlay--countdown {
  background: rgba(30, 58, 138, 0.9);
  border-color: rgba(96, 165, 250, 0.9);
  box-shadow: 0 0 20px rgba(59, 130, 246, 0.45);
  color: #eff6ff;
}

.cup-timer-clock {
  font-variant-numeric: tabular-nums;
  font-size: 14px;
  letter-spacing: 0.04em;
}

.cup-speaking-led {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: #38bdf8;
  box-shadow: 0 0 10px #38bdf8, 0 0 20px rgba(56, 189, 248, 0.9);
  animation: cup-led-pulse 1.2s ease-in-out infinite;
}

.cup-speaking-label {
  font-size: 12.5px;
  font-weight: 700;
  letter-spacing: 0.02em;
}

.cup-speaking-detail {
  font-size: 11px;
  color: rgba(224, 242, 254, 0.9);
}

@keyframes cup-led-pulse {
  0%,
  100% {
    opacity: 1;
    transform: scale(1);
  }
  50% {
    opacity: 0.45;
    transform: scale(0.84);
  }
}

.cup-presence-dim-overlay {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: flex-end;
  justify-content: center;
  padding: 0 20px 158px;
  pointer-events: none;
  z-index: 7;
  transition: background 2.2s ease;
}

.cup-presence-dim-overlay--dimming {
  background: rgba(0, 0, 0, 0.36);
}

.cup-presence-dim-overlay--dimmed {
  background: rgba(0, 0, 0, 0.74);
}

.cup-presence-dim-hint {
  font-size: 11.5px;
  color: rgba(203, 213, 225, 0.7);
  text-align: center;
  letter-spacing: 0.02em;
}

.cup-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 12px;
  border-radius: 999px;
  font-size: 12px;
  font-weight: 500;
  letter-spacing: 0.02em;
  color: rgba(240, 244, 255, 0.9);
  background: rgba(18, 22, 32, 0.72);
  border: 1px solid rgba(255, 255, 255, 0.14);
  backdrop-filter: blur(8px);
}

.cup-pill-sub {
  opacity: 0.72;
  font-size: 11px;
}

.cup-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: #94a3b8;
}

.cup-pill--connected .cup-dot {
  background: #34d399;
  box-shadow: 0 0 8px rgba(52, 211, 153, 0.75);
}

.cup-pill--connecting .cup-dot {
  background: #38bdf8;
}

.cup-pill--reconnecting .cup-dot {
  background: #f59e0b;
}

.cup-pill--unpaired .cup-dot,
.cup-pill--unpaired-tag {
  border-color: rgba(248, 113, 113, 0.35);
}

.cup-pill--unpaired .cup-dot {
  background: #f87171;
}

.cup-sleep-overlay {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  background: radial-gradient(circle at center, rgba(0, 0, 0, 0.25) 0%, rgba(0, 0, 0, 0.72) 100%);
  pointer-events: none;
  z-index: 8;
}

.cup-sleep-zzz {
  font-size: 28px;
  font-weight: 600;
  letter-spacing: 0.22em;
  color: rgba(148, 197, 255, 0.8);
}

.cup-sleep-text {
  font-size: 13px;
  color: rgba(226, 232, 240, 0.76);
  letter-spacing: 0.03em;
}

.cup-controls {
  position: absolute;
  bottom: 42px;
  left: 16px;
  right: 16px;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  z-index: 12;
}

.cup-presence-btn {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 6px 14px;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  background: rgba(15, 23, 42, 0.72);
  color: rgba(226, 232, 240, 0.85);
  font-size: 12px;
  cursor: pointer;
}

.cup-presence-btn--active {
  border-color: rgba(56, 189, 248, 0.55);
  color: #e0f2fe;
}

.cup-presence-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #64748b;
}

.cup-presence-dot--present {
  background: #34d399;
}

.cup-presence-dot--away {
  background: #fbbf24;
}

.cup-talk-btn {
  width: min(82%, 300px);
  padding: 12px 18px;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.22);
  background: rgba(30, 41, 59, 0.82);
  color: #f8fafc;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  cursor: pointer;
  user-select: none;
  touch-action: manipulation;
  transition: transform 0.12s ease, background 0.2s ease, border-color 0.2s ease;
}

.cup-talk-btn--pressing {
  transform: scale(0.97);
}

.cup-talk-btn--talking {
  background: rgba(16, 185, 129, 0.28);
  border-color: rgba(52, 211, 153, 0.85);
  box-shadow: 0 0 22px rgba(16, 185, 129, 0.35);
}

.cup-talk-btn--muted {
  background: rgba(239, 68, 68, 0.24);
  border-color: rgba(248, 113, 113, 0.8);
}

.cup-talk-label {
  font-size: 14px;
  font-weight: 600;
}

.cup-talk-hint {
  font-size: 11px;
  color: rgba(226, 232, 240, 0.72);
}

.cup-presence-video {
  position: absolute;
  width: 1px;
  height: 1px;
  opacity: 0;
  pointer-events: none;
}

.cup-camera-notice {
  position: absolute;
  top: 64px;
  left: 16px;
  right: 16px;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 10px 16px;
  border-radius: 14px;
  background: rgba(153, 27, 27, 0.92);
  border: 1px solid rgba(252, 165, 165, 0.85);
  box-shadow: 0 0 24px rgba(239, 68, 68, 0.5);
  color: #fef2f2;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.02em;
  z-index: 20;
  pointer-events: none;
}

.cup-camera-notice-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: #fecaca;
  box-shadow: 0 0 10px #ffffff;
  flex-shrink: 0;
}

.cup-camera-notice-text {
  text-align: center;
}

.cup-status-indicator {
  position: absolute;
  bottom: 14px;
  left: 50%;
  transform: translateX(-50%);
  color: rgba(255, 255, 255, 0.45);
  font-family: monospace;
  font-size: 11px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  pointer-events: none;
  user-select: none;
  z-index: 10;
}

/* Hồ sơ hiển thị nhẹ cho Pi 5 (`?profile=pi`, D44): tắt backdrop-filter blur,
 * box-shadow phát sáng nhiều lớp và animation vô hạn trên nền WebGL. */
.cup-stage--pi .cup-pill,
.cup-stage--pi :deep(.cup-info-backdrop) {
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
}

.cup-stage--pi .cup-frame--listening,
.cup-stage--pi .cup-listening-banner,
.cup-stage--pi .cup-listening-banner--mic,
.cup-stage--pi .cup-listening-led,
.cup-stage--pi .cup-speaking-banner,
.cup-stage--pi .cup-speaking-led,
.cup-stage--pi .cup-pill--connected .cup-dot,
.cup-stage--pi .cup-talk-btn--talking,
.cup-stage--pi .cup-camera-notice,
.cup-stage--pi .cup-camera-notice-dot {
  box-shadow: none;
}

.cup-stage--pi .cup-frame--listening {
  outline: 2px solid rgba(52, 211, 153, 0.72);
  outline-offset: -2px;
}

.cup-stage--pi .cup-listening-led,
.cup-stage--pi .cup-speaking-led {
  animation: none;
}

.cup-stage--pi .cup-avatar-layer {
  filter: none;
  transition: opacity 0.25s linear;
}

/* Chống lưu ảnh AMOLED (D49): làm mờ phần tử giao diện tĩnh sau thời gian rảnh
 * (tuyệt đối giữ nguyên opacity 1 cho biểu ngữ cảnh báo riêng tư camera). */
.cup-status-bar,
.cup-controls,
.cup-status-indicator,
.cup-mic-muted-banner,
.cup-listening-banner,
.cup-speaking-banner {
  opacity: var(--cup-amoled-static-opacity, 1);
  transition: opacity 1.2s ease;
}

.cup-stage--pi .cup-status-bar,
.cup-stage--pi .cup-controls,
.cup-stage--pi .cup-status-indicator,
.cup-stage--pi .cup-mic-muted-banner,
.cup-stage--pi .cup-listening-banner,
.cup-stage--pi .cup-speaking-banner {
  transition: opacity 0.25s linear;
}

/* Nền đen thật #000000 ở hồ sơ pi để tắt hoàn toàn điểm ảnh nền trên màn AMOLED DFR1262. */
.cup-stage--pi,
.cup-stage--pi .cup-frame {
  background: #000000;
}

/* Chế độ không viền (`cupBorderless.ts`, mặc định ở hồ sơ pi): không vẽ gì chạy dọc mép màn
 * hay đóng thành hộp chữ nhật, để sau phim khói không lộ hình tấm màn. Đặt cuối khối style
 * và thêm `.cup-stage` phía trước để thắng luật viền xanh `outline` của hồ sơ pi ở trên. */
.cup-stage .cup-frame--borderless.cup-frame--listening {
  box-shadow: none;
  outline: none;
}

.cup-stage .cup-frame--borderless .cup-controls,
.cup-stage .cup-frame--borderless .cup-status-indicator,
.cup-stage .cup-frame--borderless .cup-speaking-banner,
.cup-stage .cup-status-bar--hidden {
  display: none;
}

.cup-stage .cup-frame--borderless .cup-listening-banner,
.cup-stage .cup-frame--borderless .cup-mic-muted-banner {
  background: transparent;
  border-color: transparent;
  box-shadow: none;
}

/* Bỏ hộp đỏ thì giữ chữ "Mic đang tắt" màu đỏ, để vẫn nhận ra ngay là mic đang khoá. */
.cup-stage .cup-frame--borderless .cup-mic-muted-banner {
  color: #fca5a5;
}
</style>
