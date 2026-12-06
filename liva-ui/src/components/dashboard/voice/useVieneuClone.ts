/**
 * Composable quản lý nhân bản giọng VieNeu cục bộ (D25 / PR C của QD-U17B).
 *
 * Khớp hợp đồng IPC khoá tại PR #94 (`liva-mac/u17b-clone-ipc`):
 *  - `voice:list_vieneu_voices`
 *  - `voice:set_vieneu_voice`
 *  - `voice:enroll_vieneu_voice` (bắt buộc `consent_confirmed: true`, `TauriDashboard` ONLY)
 *  - `voice:delete_vieneu_voice` (chỉ xoá giọng `source === 'custom'`, `TauriDashboard` ONLY)
 *  - `voice:tts_speak` (nghe thử cục bộ)
 *
 * Quy tắc an toàn (`QD-U17B`):
 *  - 100 % cục bộ trên máy; không có lệnh xuất giọng hay embedding.
 *  - Chặn gửi IPC khi `consentConfirmed !== true` ngay tại tầng composable (kép với tầng lõi).
 */

import { getCurrentInstance, inject, ref } from 'vue';
import { detectPlatform } from '../../../platform';
import type { IPlatformAdapter } from '../../../platform/IPlatformAdapter';
import {
  MAX_VOICE_DESC_LEN,
  uint8ToBase64,
  validateVoiceCloneName,
  validateWavBytes,
} from '../../../utils/wavEncode';

export type VieNeuVoiceSource = 'preset' | 'custom';

export interface VieNeuVoiceEntry {
  name: string;
  description: string;
  gender: string;
  region: string;
  style: string;
  is_default: boolean;
  source?: VieNeuVoiceSource;
}

export interface VieNeuCloneModelsStatus {
  ready: boolean;
  core_ready: boolean;
  denoiser_ready: boolean;
  missing: string[];
}

export interface VieNeuListResponse {
  enabled?: boolean;
  current?: string | null;
  voices?: VieNeuVoiceEntry[];
  clone_models?: VieNeuCloneModelsStatus;
  applied?: string;
}

export interface VieNeuEnrollResponse extends VieNeuListResponse {
  success?: boolean;
  voice?: VieNeuVoiceEntry;
  error?: string;
}

export interface VieNeuDeleteResponse extends VieNeuListResponse {
  success?: boolean;
  deleted?: string;
  error?: string;
}

export interface EnrollVoiceRequest {
  name: string;
  description?: string;
  wavBytes: Uint8Array | null;
  consentConfirmed: boolean;
  denoise: boolean;
}

function extractErrorMessage(err: unknown): string {
  if (typeof err === 'string' && err.trim()) return err.trim();
  if (err instanceof Error && err.message.trim()) return err.message.trim();
  if (err && typeof err === 'object' && 'error' in err) {
    const val = (err as { error?: unknown }).error;
    if (typeof val === 'string' && val.trim()) return val.trim();
  }
  if (err && typeof err === 'object' && 'message' in err) {
    const val = (err as { message?: unknown }).message;
    if (typeof val === 'string' && val.trim()) return val.trim();
  }
  return 'Lỗi không xác định từ lõi LIVA.';
}

function parseCloneModels(raw: unknown): VieNeuCloneModelsStatus | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Partial<VieNeuCloneModelsStatus>;
  if (typeof obj.ready !== 'boolean' || typeof obj.core_ready !== 'boolean') return null;
  return {
    ready: obj.ready,
    core_ready: obj.core_ready,
    denoiser_ready: Boolean(obj.denoiser_ready),
    missing: Array.isArray(obj.missing) ? obj.missing.map(String) : [],
  };
}

export function useVieneuClone(platformOverride?: IPlatformAdapter) {
  const injectedPlatform = getCurrentInstance()
    ? inject<IPlatformAdapter | undefined>('platform', undefined)
    : undefined;
  let cachedPlatform: IPlatformAdapter | null = platformOverride ?? injectedPlatform ?? null;
  const resolvePlatform = (): IPlatformAdapter => {
    if (!cachedPlatform) {
      cachedPlatform = detectPlatform();
    }
    return cachedPlatform;
  };
  const voices = ref<VieNeuVoiceEntry[]>([]);
  const current = ref<string | null>(null);
  const enabled = ref(false);
  const cloneModels = ref<VieNeuCloneModelsStatus | null>(null);
  const hasLoadedList = ref(false);

  const loadingList = ref(false);
  const enrolling = ref(false);
  const deletingName = ref<string | null>(null);
  const switching = ref(false);
  const error = ref<string | null>(null);
  const notice = ref<string | null>(null);
  const lastEnrolledVoice = ref<VieNeuVoiceEntry | null>(null);

  const applyCatalogState = (res: unknown) => {
    if (!res || typeof res !== 'object' || Array.isArray(res)) return false;
    const data = res as VieNeuListResponse;
    let appliedAny = false;
    if (Array.isArray(data.voices)) {
      voices.value = data.voices;
      hasLoadedList.value = true;
      appliedAny = true;
    }
    if ('current' in data) {
      current.value = data.current ?? null;
      appliedAny = true;
    }
    if ('enabled' in data) {
      enabled.value = Boolean(data.enabled);
      appliedAny = true;
    }
    if ('clone_models' in data) {
      const parsed = parseCloneModels(data.clone_models);
      if (parsed) {
        cloneModels.value = parsed;
        appliedAny = true;
      }
    }
    if (typeof data.applied === 'string' && data.applied.trim()) {
      notice.value = data.applied;
    }
    return appliedAny;
  };

  async function callNativeIpc<T = unknown>(
    command: string,
    payload: Record<string, unknown> = {},
  ): Promise<T> {
    const platform = resolvePlatform();
    const res = await platform.invokeBackend('native_ipc_call', { command, payload });
    if (res && typeof res === 'object' && !Array.isArray(res) && 'error' in res) {
      const errField = (res as { error?: unknown }).error;
      if (typeof errField === 'string' && errField.trim()) {
        throw new Error(errField.trim());
      }
    }
    return res as T;
  }

  async function refreshVoices(): Promise<boolean> {
    loadingList.value = true;
    try {
      const res = await callNativeIpc<VieNeuListResponse>('voice:list_vieneu_voices', {});
      applyCatalogState(res);
      return true;
    } catch (err) {
      error.value = extractErrorMessage(err);
      return false;
    } finally {
      loadingList.value = false;
    }
  }

  async function selectVoice(name: string): Promise<boolean> {
    switching.value = true;
    error.value = null;
    try {
      const res = await callNativeIpc<VieNeuListResponse>('voice:set_vieneu_voice', {
        voice: name,
        enabled: true,
      });
      applyCatalogState(res);
      return true;
    } catch (err) {
      error.value = extractErrorMessage(err);
      return false;
    } finally {
      switching.value = false;
    }
  }

  async function setEnabled(on: boolean): Promise<boolean> {
    switching.value = true;
    error.value = null;
    try {
      const res = await callNativeIpc<VieNeuListResponse>('voice:set_vieneu_voice', {
        enabled: on,
      });
      applyCatalogState(res);
      return true;
    } catch (err) {
      error.value = extractErrorMessage(err);
      return false;
    } finally {
      switching.value = false;
    }
  }

  async function previewVoice(text: string): Promise<boolean> {
    error.value = null;
    try {
      await callNativeIpc('voice:tts_speak', { text, flush: true });
      return true;
    } catch (err) {
      error.value = extractErrorMessage(err);
      return false;
    }
  }

  async function enrollVoice(req: EnrollVoiceRequest): Promise<VieNeuVoiceEntry | null> {
    error.value = null;
    notice.value = null;

    // Cổng đồng ý chủ giọng bắt buộc theo QD-U17B — chặn tuyệt đối trước khi gửi IPC.
    if (req.consentConfirmed !== true) {
      error.value =
        'Bắt buộc tích xác nhận đồng ý của chủ giọng trước khi nhân bản (xử lý 100% cục bộ).';
      return null;
    }

    const nameErr = validateVoiceCloneName(req.name);
    if (nameErr) {
      error.value = nameErr;
      return null;
    }

    const wavErr = validateWavBytes(req.wavBytes);
    if (wavErr) {
      error.value = wavErr;
      return null;
    }

    const safeName = req.name.trim();
    const safeDesc = (req.description ?? '').trim().slice(0, MAX_VOICE_DESC_LEN);
    const wavBase64 = uint8ToBase64(req.wavBytes!);

    enrolling.value = true;
    try {
      const res = await callNativeIpc<VieNeuEnrollResponse>('voice:enroll_vieneu_voice', {
        name: safeName,
        description: safeDesc,
        wav_base64: wavBase64,
        consent_confirmed: true,
        denoise: Boolean(req.denoise),
      });

      if (res && res.success === false) {
        error.value = extractErrorMessage(res);
        return null;
      }

      applyCatalogState(res);
      const created: VieNeuVoiceEntry = res?.voice ?? {
        name: safeName,
        description: safeDesc,
        gender: '',
        region: '',
        style: 'tu_nhien',
        is_default: false,
        source: 'custom',
      };
      lastEnrolledVoice.value = created;
      notice.value = `Đã nhân bản và lưu giọng "${created.name}" cục bộ trên máy.`;
      return created;
    } catch (err) {
      error.value = extractErrorMessage(err);
      return null;
    } finally {
      enrolling.value = false;
    }
  }

  async function deleteCustomVoice(name: string): Promise<boolean> {
    error.value = null;
    notice.value = null;

    const existing = voices.value.find((v) => v.name === name);
    if (existing && existing.source !== 'custom') {
      error.value = 'Không thể xoá giọng mặc định đi kèm hệ thống.';
      return false;
    }

    deletingName.value = name;
    try {
      const res = await callNativeIpc<VieNeuDeleteResponse>('voice:delete_vieneu_voice', {
        name,
      });
      if (res && res.success === false) {
        error.value = extractErrorMessage(res);
        return false;
      }
      applyCatalogState(res);
      if (lastEnrolledVoice.value?.name === name) {
        lastEnrolledVoice.value = null;
      }
      notice.value = `Đã xoá giọng tuỳ chỉnh "${name}".`;
      return true;
    } catch (err) {
      error.value = extractErrorMessage(err);
      return false;
    } finally {
      deletingName.value = null;
    }
  }

  return {
    voices,
    current,
    enabled,
    cloneModels,
    hasLoadedList,
    loadingList,
    enrolling,
    deletingName,
    switching,
    error,
    notice,
    lastEnrolledVoice,
    refreshVoices,
    selectVoice,
    setEnabled,
    previewVoice,
    enrollVoice,
    deleteCustomVoice,
  };
}
