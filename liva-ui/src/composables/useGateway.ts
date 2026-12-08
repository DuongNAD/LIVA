import { ref } from "vue";
import { logger } from "../utils/logger";
import { useToast } from "./useToast";
import {
  DEFAULT_VOICE_CORE_LANGUAGE,
  formatVoiceLanguageSyncError,
  mapUiLanguageToVoiceCore,
  type VoiceCoreLanguageCode,
} from "../utils/voiceLanguage";
import {
  createConsentStateSync,
  createInitialObservationConsentState,
  type ConsentIpcToken,
  type ObservationConsentState,
} from "./consentStateSync";
import type {
  LivaConfig,
  AIConfig,
  VoiceConfig,
  SystemStatus,
  SkillInfo,
  TaskItem,
  AvatarModelInfo,
  VoiceProfile,
  TaskPlanReplyPayload,
  IpcClientCommand,
} from "liva-common";

// State lưu trữ kết nối (chỉ chạy qua Tauri IPC sau N4 / QD-N4; không mở WebSocket)
const isConnected = ref(false);

// State Dữ liệu toàn cục (Single Source of Truth cho Dashboard)
// Typed from liva-common — compile-time safety across UI ↔ Gateway boundary
const configData = ref<Partial<LivaConfig>>({});
const aiConfig = ref<Partial<AIConfig>>({});
const voiceStatus = ref<Partial<VoiceConfig>>({});
const voiceProfiles = ref<VoiceProfile[]>([]);

/**
 * Một giọng preset VieNeu — khớp `VoiceInfo` trong `tts/vieneu/mod.rs`.
 * Tên trường giữ nguyên `snake_case` của Rust để khỏi phải ánh xạ hai chiều.
 */
export interface VieNeuVoiceInfo {
  name: string;
  description: string;
  gender: string;
  region: string;
  style: string;
  is_default: boolean;
}

const vieneuVoices = ref<VieNeuVoiceInfo[]>([]);
/** Giọng đang nạp; `null` nghĩa là VieNeu đang tắt, không phải "chưa biết". */
const vieneuCurrent = ref<string | null>(null);
const vieneuEnabled = ref(false);
/** Câu lõi trả về mô tả nó đã làm gì thật (đổi ngay / đã nạp / chỉ ghi cấu hình). */
const vieneuNotice = ref('');

/**
 * Ảnh chụp cài đặt thoại trả về từ `voice:get_settings` / `voice:set_settings` (K88 / N61).
 */
export interface VoiceAudioSettingsSnapshot {
  speechRate: number;
  volume: number;
  inputDeviceId: string;
  wakeSpeechFloor: number;
  wakeModelThreshold: number;
  wakeMode: string;
  wakeUsesModel: boolean;
  envLocked: {
    speechRate: boolean;
    volume: boolean;
    wakeModelThreshold: boolean;
  };
  speechRateBackends: string[];
}

const voiceAudioSettings = ref<VoiceAudioSettingsSnapshot | null>(null);

const applyVoiceAudioSettingsPayload = (payload: unknown) => {
  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return;
  const data = payload as Partial<VoiceAudioSettingsSnapshot> & {
    envLocked?: Partial<VoiceAudioSettingsSnapshot['envLocked']>;
  };
  if (typeof data.speechRate !== 'number' || typeof data.volume !== 'number') return;
  voiceAudioSettings.value = {
    speechRate: data.speechRate,
    volume: data.volume,
    inputDeviceId: typeof data.inputDeviceId === 'string' ? data.inputDeviceId : '',
    wakeSpeechFloor:
      typeof data.wakeSpeechFloor === 'number' && Number.isFinite(data.wakeSpeechFloor)
        ? data.wakeSpeechFloor
        : 0.015,
    wakeModelThreshold:
      typeof data.wakeModelThreshold === 'number' && Number.isFinite(data.wakeModelThreshold)
        ? data.wakeModelThreshold
        : 0.58,
    wakeMode: typeof data.wakeMode === 'string' ? data.wakeMode : 'asr_prefix',
    wakeUsesModel: Boolean(data.wakeUsesModel),
    envLocked: {
      speechRate: Boolean(data.envLocked?.speechRate),
      volume: Boolean(data.envLocked?.volume),
      wakeModelThreshold: Boolean(data.envLocked?.wakeModelThreshold),
    },
    speechRateBackends: Array.isArray(data.speechRateBackends)
      ? data.speechRateBackends.map(String)
      : ['piper', 'kokoro', 'vieneu'],
  };
};

export type { ObservationConsentState };

/**
 * Cổng đồng ý quan sát thụ động (U20). `granted` và `active` mặc định `false`
 * để khớp fail-closed của lõi: cho tới khi có đáp ứng thật, giao diện coi như CHƯA bật.
 */
const consentSync = createConsentStateSync();
const observationConsent = ref<ObservationConsentState>(createInitialObservationConsentState());

const applyConsentEvent = (payload: unknown) => {
  const { state } = consentSync.applyEvent(payload);
  observationConsent.value = state;
};

const applyConsentIpcResponse = (token: ConsentIpcToken, payload: unknown) => {
  const { state } = consentSync.applyIpcResponse(token, payload);
  observationConsent.value = state;
};

const systemStatus = ref<Partial<SystemStatus>>({});
export interface PreflightItem {
  name: string;
  available: boolean | null;
  status: string;
  consequence: string;
}
export interface PreflightReport {
  items: PreflightItem[];
}
const preflightReport = ref<PreflightReport | null>(null);
const applyPreflightPayload = (payload: unknown) => {
  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return;
  const rawItems = (payload as { items?: unknown }).items;
  if (!Array.isArray(rawItems)) return;
  const items: PreflightItem[] = [];
  for (const raw of rawItems) {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) continue;
    const item = raw as Record<string, unknown>;
    if (
      typeof item.name !== 'string' ||
      (typeof item.available !== 'boolean' && item.available !== null) ||
      typeof item.status !== 'string' ||
      typeof item.consequence !== 'string'
    ) continue;
    items.push({
      name: item.name,
      available: item.available,
      status: item.status,
      consequence: item.consequence,
    });
  }
  preflightReport.value = { items };
};
const skillsList = ref<SkillInfo[]>([]);
const tasksList = ref<TaskItem[]>([]);
const avatarModels3D = ref<AvatarModelInfo[]>([]);
const avatarModels2D = ref<AvatarModelInfo[]>([]);
const gpuSetupStatus = ref<string>('');

// Vision (Qwen3-VL "nhìn màn hình") — answer + busy/error state for the UI.
const visionAnswer = ref<string>('');
const visionBusy = ref<boolean>(false);
const visionError = ref<string>('');
let visionTimeout: ReturnType<typeof setTimeout> | null = null;

const finishVision = (text: string, err = '') => {
  if (visionTimeout) { clearTimeout(visionTimeout); visionTimeout = null; }
  visionAnswer.value = text;
  visionError.value = err;
  visionBusy.value = false;
};

// ── Canh chừng màn hình (vision:add_region + get_changed_regions) ──────────
// Đưa `diff_region` — thuật toán được test kỹ nhất core — lên đường chạy thật.
// Trình tự bắt buộc: `vision:capture` TRƯỚC để (1) lấy kích thước khung vật lý
// — `diff_region` TỪ CHỐI vùng vượt biên chứ không tự kẹp, mà CSS px của UI
// lệch DPI so với px vật lý — và (2) mồi luôn baseline so sánh.
const WATCH_REGION_ID = 'ui-watch';

export interface WatchEvent {
  time: string;       // HH:MM:SS cho danh sách trong UI
  difference: number; // tỉ lệ điểm ảnh đổi [0..1]
}

const watchActive = ref<boolean>(false);
const watchStarting = ref<boolean>(false);
const watchError = ref<string>('');
const watchLastDiff = ref<number>(0);
const watchEvents = ref<WatchEvent[]>([]);
let watchTimer: ReturnType<typeof setInterval> | null = null;

const stopWatchTimer = () => {
  if (watchTimer) { clearInterval(watchTimer); watchTimer = null; }
};

export interface MemoryL0Item {
  id?: string;
  role?: string;
  content?: string;
  timestamp?: number;
  userMsg?: string;
  aiReply?: string;
}
export type MemoryFactOrigin = 'user_edited' | 'explicit' | 'inferred' | 'imported';

export interface MemoryFactItem {
  key: string;
  value: string;
  source?: string;
  category?: string;
  memoryStrength: number;
  importance?: number;
  createdAt?: string;
  // Không giải mã được bằng khoá hiện tại (sai LIVA_ENCRYPTION_KEY). Khi true,
  // `value` luôn rỗng (backend không rò ciphertext). Bản gốc vẫn còn trên đĩa.
  locked?: boolean;
  // Siêu dữ liệu bitemporal & nguồn gốc hồ sơ (K57 PR 4 / BL-53 / N77)
  factId?: string;
  subject?: string;
  predicate?: string;
  scope?: string;
  origin?: MemoryFactOrigin | string;
  sensitivity?: string;
  inPromptProfile?: boolean;
  supersededCount?: number;
  sourceTurnId?: string | null;
}

export interface ProfileBlockPreview {
  block: string | null;
  entryCount: number;
  truncatedEntries: number;
  charCount: number;
  maxChars: number;
  estimatedTokens: number;
  blake3Hash: string;
}
export interface MemoryEventItem {
  eventId: string;
  timestamp: number;
  rawUserMsg?: string;
  rawAiReply?: string;
  phi?: { facts?: string[]; entities?: string[] };
  psi?: { sentiment?: string; intent?: string; relational?: string };
  consolidationStatus?: string;
  domain?: string;
  category?: string;
  traceKeywords?: string[] | string;
}
export interface MemoryVectorItem {
  id: string;
  vecId?: string;
  text?: string;
  type?: string;
  domain?: string;
  category?: string;
  distance?: number;
  content?: string;
  traceKeywords?: string[] | string;
  createdAt?: number;
  sourceEventIds?: string[] | string;
}

const memoryData = ref<{
  l0: MemoryL0Item[];
  l0_5: string;
  facts: MemoryFactItem[];
  lockedFactsCount?: number;
  events: MemoryEventItem[];
  vectors: MemoryVectorItem[];
}>({ l0: [], l0_5: "", facts: [], events: [], vectors: [] });

const applyConfigPayload = (payload: unknown) => {
  if (payload && typeof payload === 'object' && !Array.isArray(payload)) {
    configData.value = payload as Partial<LivaConfig>;
  }
};

const applyAIConfigPayload = (payload: unknown) => {
  if (payload && typeof payload === 'object' && !Array.isArray(payload)) {
    aiConfig.value = (payload as { ai?: Partial<AIConfig> }).ai ?? payload as Partial<AIConfig>;
  }
};

const applyVoiceStatusPayload = (payload: unknown) => {
  if (payload && typeof payload === 'object' && !Array.isArray(payload)) {
    voiceStatus.value = (payload as { voice?: Partial<VoiceConfig> }).voice ?? payload as Partial<VoiceConfig>;
  }
};

/**
 * Nhận đáp ứng của `voice:list_vieneu_voices` và `voice:set_vieneu_voice`.
 *
 * Hai lệnh trả cùng hình dạng nên dùng chung bộ nhận. `voices` chỉ có ở lệnh
 * liệt kê, nên chỉ ghi đè danh sách khi mảng thật sự có mặt — nếu không, một
 * lần đổi giọng sẽ xoá sạch danh sách đang hiển thị.
 */
const applyVieneuPayload = (payload: unknown) => {
  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return;
  const data = payload as {
    voices?: VieNeuVoiceInfo[];
    current?: string | null;
    enabled?: boolean;
    applied?: string;
  };
  if (Array.isArray(data.voices)) vieneuVoices.value = data.voices;
  vieneuCurrent.value = data.current ?? null;
  vieneuEnabled.value = Boolean(data.enabled);
  if (typeof data.applied === 'string') vieneuNotice.value = data.applied;
};

// Task Planning Chat — callback registry for inline AI planning (multi-listener Set)
const _taskPlanReplyCallbacks = new Set<(payload: TaskPlanReplyPayload) => void>();

// Skill Check Result — callback registry for self-test results (multi-listener Set)
const _skillCheckResultCallbacks = new Set<(payload: unknown) => void>();

// Bulk Skill Check Complete — callback registry (multi-listener Set)
const _allSkillsCheckCompleteCallbacks = new Set<(payload: unknown) => void>();

// Memory Reset Result — callback registry (multi-listener Set)
const _memoryResetResultCallbacks = new Set<(payload: unknown) => void>();

// Memory Updated — callback registry (multi-listener Set)
const _memoryUpdatedCallbacks = new Set<() => void>();

// AI Expert Suggestion — callback registry (multi-listener Set)
export interface ExpertSuggestionPayload {
  goi_y_expert: boolean;
  do_kho: string;
  user_text?: string;
}
const expertSuggestion = ref<ExpertSuggestionPayload | null>(null);
const _expertSuggestionCallbacks = new Set<(payload: ExpertSuggestionPayload) => void>();

const emitTaskPlanReply = (payload: TaskPlanReplyPayload) => {
  _taskPlanReplyCallbacks.forEach((cb) => {
    try { cb(payload); } catch (e) { logger.error('[useGateway] Error in taskPlanReply callback:', e); }
  });
};

const emitMemoryResetResult = (payload: unknown) => {
  _memoryResetResultCallbacks.forEach((cb) => {
    try { cb(payload); } catch (e) { logger.error('[useGateway] Error in memoryResetResult callback:', e); }
  });
};

const emitMemoryUpdated = () => {
  _memoryUpdatedCallbacks.forEach((cb) => {
    try { cb(); } catch (e) { logger.error('[useGateway] Error in memoryUpdated callback:', e); }
  });
};

const emitExpertSuggestion = (payload: ExpertSuggestionPayload) => {
  _expertSuggestionCallbacks.forEach((cb) => {
    try { cb(payload); } catch (e) { logger.error('[useGateway] Error in expertSuggestion callback:', e); }
  });
};

// User Profile & Onboarding State
const userProfile = ref<Record<string, unknown> | null>(null);
const isProfileLoading = ref<boolean>(true);
const lastSyncedVoiceLanguage = ref<VoiceCoreLanguageCode | null>(null);
let hasSyncedStartupVoiceLang = false;

let isTearingDown = false;

// Gửi message
const mapTauriResponse = (
  event: string,
  res: unknown,
  payload: unknown,
  consentToken?: ConsentIpcToken,
) => {
  switch (event) {
    case 'get_config':
      applyConfigPayload(res);
      break;
    case 'update_config':
      // Prevent { success: true } from wiping configData store
      if (res && typeof res === 'object' && !Array.isArray(res) && ('ai' in res || 'voice' in res || 'general' in res || 'system' in res)) {
        applyConfigPayload(res);
      } else if (payload && typeof payload === 'object' && !Array.isArray(payload)) {
        const patch = payload as Partial<LivaConfig>;
        configData.value = {
          ...configData.value,
          ...patch,
          ...(patch.memory
            ? { memory: { ...(configData.value.memory ?? {}), ...patch.memory } }
            : {}),
        };
      }
      break;
    case 'get_ai_config':
    case 'update_ai_config':
      applyAIConfigPayload(res);
      break;
    case 'get_voice_status':
      applyVoiceStatusPayload(res);
      break;
    case 'get_voice_profiles': {
      const raw = ((res as { profiles?: unknown[] })?.profiles || (Array.isArray(res) ? res : [])) as unknown[];
      voiceProfiles.value = raw.map((p) => {
        if (typeof p === 'string') {
          return { id: p, name: p, language: 'vi-VN', isActive: false };
        }
        return p as VoiceProfile;
      });
      break;
    }
    case 'voice:list_vieneu_voices':
    case 'voice:set_vieneu_voice':
      applyVieneuPayload(res);
      break;
    case 'voice:get_settings':
    case 'voice:set_settings':
      applyVoiceAudioSettingsPayload(res);
      break;
    case 'consent:get':
    case 'consent:grant':
    case 'consent:revoke':
    case 'consent:stats':
    case 'consent:purge':
      applyConsentIpcResponse(consentToken ?? consentSync.beginIpcRequest(event), res);
      break;
    case 'get_system_status':
      systemStatus.value = (res as Partial<SystemStatus>) || {};
      break;
    case 'get_preflight_status':
      applyPreflightPayload(res);
      break;
    case 'get_skills_list':
      skillsList.value = ((res as { skills?: SkillInfo[] })?.skills || (res as SkillInfo[]) || []) as SkillInfo[];
      break;
    case 'get_user_profile': {
      const loadedProfile = (res as Record<string, unknown>) ?? {};
      userProfile.value = loadedProfile;
      isProfileLoading.value = false;
      // K47 (BL-28): đồng bộ ngôn ngữ nghe/nói (STT/TTS) đúng 1 lần sau khi nạp hồ sơ lúc mở app.
      // Chỉ chạy trên Dashboard vì `authorization/mod.rs:144` cấp `voice:set_language` cho DASHBOARD_COMMANDS.
      if (gatewayPrincipal === 'dashboard' && !hasSyncedStartupVoiceLang) {
        hasSyncedStartupVoiceLang = true;
        const rawLang = typeof loadedProfile.language === 'string' && loadedProfile.language.trim()
          ? loadedProfile.language
          : DEFAULT_VOICE_CORE_LANGUAGE;
        void syncStartupVoiceLanguage(rawLang);
      }
      break;
    }
    case 'update_user_profile':
      // Prevent { success: true } from wiping userProfile store
      if (res && typeof res === 'object' && !Array.isArray(res) && ('name' in res || 'language' in res || 'preferences' in res)) {
        userProfile.value = res as Record<string, unknown>;
      } else if (payload && typeof payload === 'object' && !Array.isArray(payload)) {
        userProfile.value = { ...(userProfile.value ?? {}), ...(payload as Record<string, unknown>) };
      }
      isProfileLoading.value = false;
      break;
    case 'get_tasks':
      tasksList.value = ((res as { tasks?: TaskItem[] })?.tasks || (res as TaskItem[]) || []) as TaskItem[];
      break;
    case 'get_avatar_models':
      avatarModels3D.value = (res as { models3d?: AvatarModelInfo[] })?.models3d ?? [];
      avatarModels2D.value = (res as { models2d?: AvatarModelInfo[] })?.models2d ?? [];
      break;
    case 'get_memory_data':
      memoryData.value = (res as typeof memoryData.value) || { l0: [], l0_5: "", facts: [], events: [], vectors: [] };
      break;
    case 'delete_memory_fact':
      if (
        (res as { success?: boolean; dryRun?: boolean })?.success &&
        !(res as { dryRun?: boolean })?.dryRun
      ) {
        const p = payload as { key?: string; factId?: string } | null;
        if (p?.factId || p?.key) {
          memoryData.value.facts = memoryData.value.facts.filter((f) => {
            if (p.factId && f.factId) return f.factId !== p.factId;
            if (p.key) return f.key !== p.key;
            return true;
          });
        }
      }
      break;
    case 'memory:set_fact':
    case 'memory:update_fact':
      if ((res as { success?: boolean })?.success) {
        emitMemoryUpdated();
      }
      break;
    case 'consolidate_memory':
      emitMemoryUpdated();
      break;
    case 'task_plan_chat':
      if (!(payload && typeof payload === 'object' && (payload as Record<string, unknown>).stream === true)) {
        emitTaskPlanReply(res as TaskPlanReplyPayload);
      }
      break;
    case 'reset_memory':
    case 'memory:delete_subject':
      emitMemoryResetResult(res);
      break;
    case 'memory_updated':
      emitMemoryUpdated();
      break;
    case 'vision:ask':
      finishVision((res as { text?: string })?.text ?? '');
      break;
    case 'ai_expert_suggestion':
      expertSuggestion.value = (res as ExpertSuggestionPayload) ?? { goi_y_expert: true, do_kho: 'kho' };
      emitExpertSuggestion(expertSuggestion.value);
      break;
  }
};

const isTauri = typeof window !== "undefined" && (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ !== undefined;

export type GatewayPrincipal = 'widget' | 'dashboard' | 'remote';

const WIDGET_BOOTSTRAP_COMMANDS = [
  'get_config',
  'get_ai_config',
  'get_voice_status',
  'get_voice_profiles',
  'get_system_status',
  'get_user_profile',
  'get_avatar_models',
  'consent:get',
] as const;

const DASHBOARD_BOOTSTRAP_COMMANDS = [
  ...WIDGET_BOOTSTRAP_COMMANDS,
  'consent:stats',
  'get_skills_list',
  'get_tasks',
  'get_memory_data',
] as const;

export const gatewayPrincipalForPath = (pathname: string): GatewayPrincipal => {
  const normalized = pathname.replace(/\/+$/, '');
  const entry = normalized.split('/').pop() ?? '';
  if (entry === '' || entry === 'widget.html') return 'widget';
  if (entry === 'dashboard.html') return 'dashboard';
  return 'remote';
};

export const bootstrapCommandsForPrincipal = (
  principal: GatewayPrincipal,
): readonly string[] => {
  if (principal === 'widget') return WIDGET_BOOTSTRAP_COMMANDS;
  if (principal === 'dashboard') return DASHBOARD_BOOTSTRAP_COMMANDS;
  return [];
};

const gatewayPrincipal: GatewayPrincipal = isTauri
  ? gatewayPrincipalForPath(typeof window === 'undefined' ? '' : window.location.pathname)
  : 'remote';

const CONSENT_BOOTSTRAP_COMMANDS = new Set<string>(['consent:get', 'consent:stats']);

const requestNonConsentBootstrapData = () => {
  for (const command of bootstrapCommandsForPrincipal(gatewayPrincipal)) {
    if (!CONSENT_BOOTSTRAP_COMMANDS.has(command)) {
      sendMsg(command);
    }
  }
};

const requestConsentBootstrapData = () => {
  for (const command of bootstrapCommandsForPrincipal(gatewayPrincipal)) {
    if (CONSENT_BOOTSTRAP_COMMANDS.has(command)) {
      sendMsg(command);
    }
  }
};

// Track active stream unlisten callbacks to prevent memory leaks and support cleanup on destroy
const activeStreamUnlistens = new Map<string, () => void>();
let consentChangedUnlisten: (() => void) | null = null;
let consentChangedPromise: Promise<void> | null = null;
let consentListenEpoch = 0;

const ensureConsentChangedListener = (): Promise<void> => {
  if (!isTauri || consentChangedUnlisten) return Promise.resolve();
  if (consentChangedPromise) return consentChangedPromise;
  const epoch = consentListenEpoch;
  const pending = import('@tauri-apps/api/event')
    .then(({ listen }) =>
      listen('consent:changed', (tauriEvent: { payload: unknown }) => {
        if (epoch !== consentListenEpoch) return;
        applyConsentEvent(tauriEvent.payload);
      }),
    )
    .then((unlisten) => {
      if (isTearingDown || epoch !== consentListenEpoch) {
        unlisten();
        return;
      }
      consentChangedUnlisten = unlisten;
    })
    .catch((err) => {
      logger.warn('[useGateway] Failed to subscribe to consent:changed:', err);
    })
    .finally(() => {
      if (consentChangedPromise === pending) {
        consentChangedPromise = null;
      }
    });
  consentChangedPromise = pending;
  return pending;
};

// Safety timeout (5 minutes) for Tauri IPC streams. Complex LLM task planning
// can stream tokens for several minutes, but any stream should conclude within 5m.
// If done is never emitted (e.g. backend crash/cancellation), we unlisten to prevent leaks.
const TAURI_STREAM_SAFETY_TIMEOUT_MS = 300_000;
const activeStreamTimers = new Map<string, ReturnType<typeof setTimeout>>();

let tauriCorePromise: Promise<typeof import('@tauri-apps/api/core')> | null = null;
const loadTauriCore = () => {
  if (!tauriCorePromise) {
    tauriCorePromise = import('@tauri-apps/api/core');
  }
  return tauriCorePromise;
};

const handleTauriStream = async (
  event: IpcClientCommand | string,
  payload: Record<string, unknown>,
  reqId: string,
) => {
  let unlisten: (() => void) | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  try {
    const { listen } = await import('@tauri-apps/api/event');
    unlisten = await listen(`ipc-stream:${reqId}`, (tauriEvent: { payload: unknown }) => {
      const raw = tauriEvent.payload as Record<string, unknown> | null;
      if (!raw) return;
      logger.debug(`[useGateway] Stream chunk for ${reqId}:`, raw);

      const subData = (raw.data && typeof raw.data === 'object' && !Array.isArray(raw.data))
        ? (raw.data as Record<string, unknown>)
        : null;

      const token = (subData?.token as string | undefined) ??
                    (raw.token as string | undefined) ??
                    (subData?.message as string | undefined) ??
                    (raw.message as string | undefined);

      const isDone = subData?.done === true || raw.done === true;
      const taskId = String(subData?.taskId || subData?.task_id || raw.taskId || raw.task_id || payload.taskId || '');

      if (token !== undefined) {
        emitTaskPlanReply({
          taskId,
          message: token,
          done: isDone,
        });
      } else if (raw.event === 'task_plan_reply' || raw.payload || subData?.payload) {
        const replyPayload = (subData?.payload ?? raw.payload ?? subData ?? raw) as TaskPlanReplyPayload;
        emitTaskPlanReply(replyPayload);
      }

      if (isDone) {
        if (timer) {
          clearTimeout(timer);
          timer = null;
          activeStreamTimers.delete(reqId);
        }
        if (unlisten) {
          unlisten();
          unlisten = null;
          activeStreamUnlistens.delete(reqId);
        }
      }
    });

    if (isTearingDown) {
      if (unlisten) {
        unlisten();
        unlisten = null;
      }
      return;
    }

    activeStreamUnlistens.set(reqId, unlisten);

    timer = setTimeout(() => {
      timer = null;
      activeStreamTimers.delete(reqId);
      if (unlisten) {
        logger.warn(`[useGateway] Stream ${reqId} timed out after ${TAURI_STREAM_SAFETY_TIMEOUT_MS}ms without completion chunk`);
        unlisten();
        unlisten = null;
        activeStreamUnlistens.delete(reqId);
      }
    }, TAURI_STREAM_SAFETY_TIMEOUT_MS);
    activeStreamTimers.set(reqId, timer);

    const { invoke } = await loadTauriCore();
    const res = await invoke('native_ipc_call_stream', { command: event, payload, reqId });
    logger.info(`[useGateway] Tauri IPC stream success: ${event}`, res);
    mapTauriResponse(event as string, res, payload);
  } catch (err) {
    logger.error(`[useGateway] Tauri IPC stream error: ${event}`, err);
    if (timer) {
      clearTimeout(timer);
      timer = null;
      activeStreamTimers.delete(reqId);
    }
    if (unlisten) {
      unlisten();
      unlisten = null;
      activeStreamUnlistens.delete(reqId);
    }
  }
};

const sendMsgAsync = async (event: IpcClientCommand | string, payload: unknown = {}): Promise<unknown> => {
  logger.debug('[useGateway] Sending async event:', event);
  if (!isTauri) {
    const msg = 'Chưa kết nối tới lõi LIVA — không thể lưu thay đổi.';
    logger.warn('[useGateway]', `Cannot send '${event}' — Tauri IPC unavailable outside desktop shell (N4)`);
    throw new Error(msg);
  }
  const { invoke } = await loadTauriCore();
  const res = await invoke('native_ipc_call', { command: event, payload });
  if (res && typeof res === 'object' && !Array.isArray(res)) {
    const rec = res as Record<string, unknown>;
    if (rec.success === false || rec.ok === false) {
      throw new Error(typeof rec.error === 'string' && rec.error.trim() ? rec.error : 'Lõi từ chối yêu cầu lưu.');
    }
  }
  logger.info(`[useGateway] Tauri IPC success: ${event}`, res);
  mapTauriResponse(event, res, payload);
  return res;
};

// Gửi message qua Tauri IPC (không còn đường WebSocket sau N4 / QD-N4)
const sendMsg = (event: IpcClientCommand | string, payload: unknown = {}): boolean => {
  logger.debug('[useGateway] Sending event:', event);
  if (!isTauri) {
    logger.warn('[useGateway]', `Cannot send '${event}' — Tauri IPC unavailable outside desktop shell (N4)`);
    return false;
  }

  const isStream = payload && typeof payload === 'object' && (payload as Record<string, unknown>).stream === true;
  if (isStream) {
    const req_id = `req_${Math.random().toString(36).substring(2, 9)}`;
    handleTauriStream(event, payload as Record<string, unknown>, req_id);
    return true;
  }
  const consentToken =
    typeof event === 'string' && event.startsWith('consent:')
      ? consentSync.beginIpcRequest(event)
      : undefined;
  loadTauriCore().then(({ invoke }) => {
    invoke("native_ipc_call", { command: event, payload })
      .then((res) => {
        logger.info(`[useGateway] Tauri IPC success: ${event}`, res);
        mapTauriResponse(event, res, payload, consentToken);
      })
      .catch((err) => {
        logger.error(`[useGateway] Tauri IPC error: ${event}`, err);
        if (event === 'vision:ask') {
          finishVision('', err instanceof Error ? err.message : String(err));
        }
      });
  });
  return true;
};

const setVoiceLanguageCore = async (uiLang: string): Promise<VoiceCoreLanguageCode> => {
  const coreCode = mapUiLanguageToVoiceCore(uiLang);
  if (!coreCode) {
    throw new Error(`Ngôn ngữ giọng nói không được hỗ trợ: ${String(uiLang)}`);
  }
  await sendMsgAsync('voice:set_language', { language: coreCode });
  lastSyncedVoiceLanguage.value = coreCode;
  return coreCode;
};

const syncStartupVoiceLanguage = async (uiLang: string): Promise<void> => {
  try {
    await setVoiceLanguageCore(uiLang);
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    logger.error('[useGateway] Failed to sync voice language after profile load:', err);
    useToast().error(formatVoiceLanguageSyncError(uiLang, detail));
  }
};

const connect = () => {
  isTearingDown = false;
  if (isTauri) {
    isConnected.value = true;
    isProfileLoading.value = false;
    requestNonConsentBootstrapData();
    // U20-FU: đăng ký xong listener `consent:changed` TRƯỚC khi gửi `consent:get` / `consent:stats`
    // để không bỏ lỡ sự kiện chuyển trạng thái collector trong lúc bootstrap.
    const epoch = consentListenEpoch;
    void ensureConsentChangedListener().finally(() => {
      if (!isTearingDown && epoch === consentListenEpoch) {
        requestConsentBootstrapData();
      }
    });
    return;
  }

  // N4 / QD-N4: bỏ chế độ trình duyệt WebSocket (cổng cũ đã xoá ở f041c087).
  // Ngoài Tauri không mở socket nào; nhả shell ngay để preview/test không kẹt loading.
  isConnected.value = false;
  isProfileLoading.value = false;
  if (!userProfile.value) userProfile.value = {};
  logger.info('[useGateway]', 'Ngoài Tauri: không mở kết nối WebSocket (chỉ hỗ trợ Tauri IPC)');
};

export function useGateway() {
  const init = () => {
    connect();
  };

  const destroy = () => {
    isTearingDown = true;
    isConnected.value = false;
    hasSyncedStartupVoiceLang = false;
    lastSyncedVoiceLanguage.value = null;
    stopWatchTimer();
    if (visionTimeout) {
      clearTimeout(visionTimeout);
      visionTimeout = null;
    }
    for (const timer of activeStreamTimers.values()) {
      clearTimeout(timer);
    }
    activeStreamTimers.clear();
    for (const [reqId, unlisten] of activeStreamUnlistens.entries()) {
      try {
        unlisten();
      } catch (err) {
        logger.warn(`[useGateway] Error unlistening stream ${reqId} on destroy:`, err);
      }
    }
    activeStreamUnlistens.clear();
    consentListenEpoch += 1;
    if (consentChangedUnlisten) {
      try {
        consentChangedUnlisten();
      } catch (err) {
        logger.warn('[useGateway] Error unlistening consent:changed on destroy:', err);
      }
      consentChangedUnlisten = null;
    }
    consentChangedPromise = null;
    consentSync.resetOrdering();
    _taskPlanReplyCallbacks.clear();
    _skillCheckResultCallbacks.clear();
    _allSkillsCheckCompleteCallbacks.clear();
    _memoryResetResultCallbacks.clear();
    _memoryUpdatedCallbacks.clear();
    _expertSuggestionCallbacks.clear();
  };

  const updateConfig = async (newConfig: Partial<LivaConfig>): Promise<void> => {
    await sendMsgAsync('update_config', newConfig);
  };

  const saveUserProfile = async (profile: Record<string, unknown>): Promise<void> => {
    await sendMsgAsync('update_user_profile', profile);
    userProfile.value = { ...(profile ?? {}) };
  };

  const setVoiceLanguage = async (uiLang: string): Promise<VoiceCoreLanguageCode> =>
    setVoiceLanguageCore(uiLang);

  const setMemoryFact = async (payload: Record<string, unknown>): Promise<unknown> =>
    sendMsgAsync('memory:set_fact', payload);

  const updateMemoryFact = async (payload: {
    factId?: string;
    key?: string;
    value: string;
    category?: string;
  }): Promise<unknown> => sendMsgAsync('memory:update_fact', payload);

  const deleteMemoryFact = async (payload: {
    factId?: string;
    key?: string;
    dryRun?: boolean;
  }): Promise<unknown> => sendMsgAsync('delete_memory_fact', payload);

  const previewProfileBlock = async (): Promise<ProfileBlockPreview> =>
    (await sendMsgAsync('memory:preview_profile_block', {})) as ProfileBlockPreview;

  /** Giữ chữ ký tương thích ngược; luôn trả `null` sau khi gỡ đường WebSocket (N4). */
  const getRawWs = (): null => null;

  /**
   * Ask the unified VL core (Qwen3-VL) about the screen via `vision:ask`.
   * With no `question`, the backend captures the screen (context-aware:
   * mouse-guided crop while gaming) and describes it. The answer lands in
   * `visionAnswer`; `visionBusy`/`visionError` track progress. Requires a
   * release build of the core (vision is disabled in debug).
   */
  const askVision = (question?: string) => {
    visionBusy.value = true;
    visionAnswer.value = '';
    visionError.value = '';
    if (visionTimeout) clearTimeout(visionTimeout);
    visionTimeout = setTimeout(() => finishVision('', 'timeout'), 120000);
    const payload: Record<string, unknown> = {};
    if (question && question.trim()) payload.question = question.trim();
    if (!sendMsg('vision:ask', payload)) finishVision('', 'not_connected');
  };

  /**
   * Bật canh chừng màn hình: chụp một khung để lấy kích thước vật lý + mồi
   * baseline, đăng ký vùng toàn màn hình, rồi poll thay đổi mỗi 3 giây.
   * Sự kiện dồn vào `watchEvents`, lỗi vào `watchError` (tự dừng khi lỗi).
   */
  const startScreenWatch = () => {
    if (watchActive.value || watchStarting.value) return;
    watchError.value = '';
    watchEvents.value = [];
    watchLastDiff.value = 0;
    watchStarting.value = true;
    if (!sendMsg('vision:capture', {})) {
      watchStarting.value = false;
      watchError.value = 'Chưa kết nối tới Lyra Core.';
    }
  };

  /** Tắt canh chừng: dừng poll và gỡ vùng đã đăng ký khỏi core. */
  const stopScreenWatch = () => {
    stopWatchTimer();
    if (watchActive.value) sendMsg('vision:remove_region', { id: WATCH_REGION_ID });
    watchActive.value = false;
    watchStarting.value = false;
  };

  /** [v25] Register callback for task planning AI replies (supports multi-listener & unsubscribe) */
  const onTaskPlanReply = (cb: (payload: TaskPlanReplyPayload) => void) => {
    _taskPlanReplyCallbacks.add(cb);
    return () => _taskPlanReplyCallbacks.delete(cb);
  };

  const offTaskPlanReply = (cb?: (payload: TaskPlanReplyPayload) => void) => {
    if (cb) {
      _taskPlanReplyCallbacks.delete(cb);
    } else {
      _taskPlanReplyCallbacks.clear();
    }
  };

  /** [v26] Register callback for skill self-test results */
  const onSkillCheckResult = (cb: (payload: unknown) => void) => {
    _skillCheckResultCallbacks.add(cb);
    return () => _skillCheckResultCallbacks.delete(cb);
  };

  const offSkillCheckResult = (cb?: (payload: unknown) => void) => {
    if (cb) {
      _skillCheckResultCallbacks.delete(cb);
    } else {
      _skillCheckResultCallbacks.clear();
    }
  };

  const onAllSkillsCheckComplete = (cb: (payload: unknown) => void) => {
    _allSkillsCheckCompleteCallbacks.add(cb);
    return () => _allSkillsCheckCompleteCallbacks.delete(cb);
  };

  const offAllSkillsCheckComplete = (cb?: (payload: unknown) => void) => {
    if (cb) {
      _allSkillsCheckCompleteCallbacks.delete(cb);
    } else {
      _allSkillsCheckCompleteCallbacks.clear();
    }
  };

  const onMemoryResetResult = (cb: (payload: unknown) => void) => {
    _memoryResetResultCallbacks.add(cb);
    return () => _memoryResetResultCallbacks.delete(cb);
  };

  const offMemoryResetResult = (cb?: (payload: unknown) => void) => {
    if (cb) {
      _memoryResetResultCallbacks.delete(cb);
    } else {
      _memoryResetResultCallbacks.clear();
    }
  };

  const onMemoryUpdated = (cb: () => void) => {
    _memoryUpdatedCallbacks.add(cb);
    return () => _memoryUpdatedCallbacks.delete(cb);
  };

  const offMemoryUpdated = (cb?: () => void) => {
    if (cb) {
      _memoryUpdatedCallbacks.delete(cb);
    } else {
      _memoryUpdatedCallbacks.clear();
    }
  };

  const onExpertSuggestion = (cb: (payload: ExpertSuggestionPayload) => void) => {
    _expertSuggestionCallbacks.add(cb);
    return () => _expertSuggestionCallbacks.delete(cb);
  };

  const offExpertSuggestion = (cb?: (payload: ExpertSuggestionPayload) => void) => {
    if (cb) {
      _expertSuggestionCallbacks.delete(cb);
    } else {
      _expertSuggestionCallbacks.clear();
    }
  };

  const cancelLlm = (): boolean => sendMsg('llm:cancel', {});
  const emergencyStopCua = (): boolean => sendMsg('cua:emergency_stop', {});

  return {
    init,
    destroy,
    isConnected,
    configData,
    aiConfig,
    voiceStatus,
    voiceProfiles,
    vieneuVoices,
    vieneuCurrent,
    vieneuEnabled,
    vieneuNotice,
    voiceAudioSettings,
    observationConsent,
    systemStatus,
    preflightReport,
    skillsList,
    tasksList,
    avatarModels3D,
    avatarModels2D,
    gpuSetupStatus,
    userProfile,
    isProfileLoading,
    memoryData,
    visionAnswer,
    visionBusy,
    watchActive,
    watchStarting,
    watchError,
    watchLastDiff,
    watchEvents,
    startScreenWatch,
    stopScreenWatch,
    visionError,
    askVision,
    updateConfig,
    saveUserProfile,
    setVoiceLanguage,
    setMemoryFact,
    updateMemoryFact,
    deleteMemoryFact,
    previewProfileBlock,
    lastSyncedVoiceLanguage,
    sendMsg,
    sendMsgAsync,
    cancelLlm,
    emergencyStopCua,
    getRawWs,
    onTaskPlanReply,
    offTaskPlanReply,
    onSkillCheckResult,
    offSkillCheckResult,
    onAllSkillsCheckComplete,
    offAllSkillsCheckComplete,
    onMemoryResetResult,
    offMemoryResetResult,
    onMemoryUpdated,
    offMemoryUpdated,
    expertSuggestion,
    onExpertSuggestion,
    offExpertSuggestion,
    clearExpertSuggestion: () => {
      expertSuggestion.value = null;
    },
  };
}
