/**
 * useVoiceAudioSettings — cài đặt âm thanh & thoại dùng chung giữa Dashboard và Widget (K88 / N61)
 * ================================================================================================
 * Giữ 0 phụ thuộc vào `useGateway` hay `@tauri-apps/*` để không kéo vỏ nền tảng vào bất kỳ bundle
 * độc lập nào (bảo toàn bất biến K17).
 *
 * Cơ chế đồng bộ liên cửa sổ (Dashboard ↔ Widget) dùng `localStorage` + `StorageEvent`,
 * theo đúng mẫu đã kiểm chứng của `useFontSize.ts` (K68).
 */

export const VOICE_INPUT_DEVICE_STORAGE_KEY = 'liva_voice_input_device_id';
export const VOICE_TTS_VOLUME_STORAGE_KEY = 'liva_voice_tts_volume';
export const VOICE_TTS_SPEED_STORAGE_KEY = 'liva_voice_tts_speed';
export const WAKE_FLOOR_STORAGE_KEY = 'liva_wake_speech_floor';

export const MIN_WAKE_SPEECH_FLOOR = 0.004;
export const MAX_WAKE_SPEECH_FLOOR = 0.08;
export const DEFAULT_WAKE_SPEECH_FLOOR = 0.015;

export const MIN_TTS_VOLUME = 0.0;
export const MAX_TTS_VOLUME = 1.0;
export const DEFAULT_TTS_VOLUME = 1.0;

export const MIN_TTS_SPEED = 0.75;
export const MAX_TTS_SPEED = 1.5;
export const DEFAULT_TTS_SPEED = 1.0;

const MAX_INPUT_DEVICE_ID_LEN = 256;

export interface AudioInputDeviceOption {
  deviceId: string;
  label: string;
  isDefault: boolean;
}

export interface VoiceAudioSettingsSyncHandlers {
  onInputDeviceChange?: (deviceId: string) => void;
  onTtsVolumeChange?: (volume: number) => void;
  onTtsSpeedChange?: (speed: number) => void;
  onWakeSpeechFloorChange?: (floor: number) => void;
}

export function normalizeInputDeviceId(raw: unknown): string {
  if (typeof raw !== 'string') {
    return '';
  }
  const trimmed = raw.trim();
  if (!trimmed || trimmed === 'default') {
    return '';
  }
  return trimmed.slice(0, MAX_INPUT_DEVICE_ID_LEN);
}

function parseNumeric(raw: unknown): number | null {
  if (typeof raw === 'number') {
    return Number.isFinite(raw) ? raw : null;
  }
  if (typeof raw === 'string') {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    const parsed = Number(trimmed);
    return Number.isFinite(parsed) ? parsed : null;
  }
  return null;
}

export function clampWakeSpeechFloor(raw: unknown): number {
  const num = parseNumeric(raw);
  if (num === null) {
    return DEFAULT_WAKE_SPEECH_FLOOR;
  }
  if (num < MIN_WAKE_SPEECH_FLOOR) return MIN_WAKE_SPEECH_FLOOR;
  if (num > MAX_WAKE_SPEECH_FLOOR) return MAX_WAKE_SPEECH_FLOOR;
  return num;
}

export function clampTtsVolume(raw: unknown): number {
  const num = parseNumeric(raw);
  if (num === null) {
    return DEFAULT_TTS_VOLUME;
  }
  if (num < MIN_TTS_VOLUME) return MIN_TTS_VOLUME;
  if (num > MAX_TTS_VOLUME) return MAX_TTS_VOLUME;
  return num;
}

export function clampTtsSpeed(raw: unknown): number {
  const num = parseNumeric(raw);
  if (num === null) {
    return DEFAULT_TTS_SPEED;
  }
  if (num < MIN_TTS_SPEED) return MIN_TTS_SPEED;
  if (num > MAX_TTS_SPEED) return MAX_TTS_SPEED;
  return num;
}

function readLocalStorageKey(key: string): string | null {
  if (typeof localStorage === 'undefined') {
    return null;
  }
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeLocalStorageKey(key: string, value: string): void {
  if (typeof localStorage === 'undefined') {
    return;
  }
  try {
    localStorage.setItem(key, value);
  } catch {
    // Bỏ qua khi bộ nhớ đầy hoặc bị hạn chế bởi chế độ riêng tư.
  }
}

export function readStoredInputDeviceId(): string {
  return normalizeInputDeviceId(readLocalStorageKey(VOICE_INPUT_DEVICE_STORAGE_KEY));
}

export function writeStoredInputDeviceId(deviceId: string | null | undefined): string {
  const normalized = normalizeInputDeviceId(deviceId);
  writeLocalStorageKey(VOICE_INPUT_DEVICE_STORAGE_KEY, normalized);
  return normalized;
}

export function readStoredTtsVolume(): number {
  return clampTtsVolume(readLocalStorageKey(VOICE_TTS_VOLUME_STORAGE_KEY));
}

export function writeStoredTtsVolume(volume: number): number {
  const clamped = clampTtsVolume(volume);
  writeLocalStorageKey(VOICE_TTS_VOLUME_STORAGE_KEY, String(clamped));
  return clamped;
}

export function readStoredTtsSpeed(): number {
  return clampTtsSpeed(readLocalStorageKey(VOICE_TTS_SPEED_STORAGE_KEY));
}

export function writeStoredTtsSpeed(speed: number): number {
  const clamped = clampTtsSpeed(speed);
  writeLocalStorageKey(VOICE_TTS_SPEED_STORAGE_KEY, String(clamped));
  return clamped;
}

export function readStoredWakeSpeechFloor(): number {
  return clampWakeSpeechFloor(readLocalStorageKey(WAKE_FLOOR_STORAGE_KEY));
}

export function writeStoredWakeSpeechFloor(floor: number): number {
  const clamped = clampWakeSpeechFloor(floor);
  writeLocalStorageKey(WAKE_FLOOR_STORAGE_KEY, String(clamped));
  return clamped;
}

/**
 * Liệt kê micro đầu vào (`kind === 'audioinput'`) kèm mục đầu cố định cho mặc định hệ thống.
 * Khi WebView chưa mở quyền đọc `device.label`, tự sinh nhãn dự phòng `"<prefix> 1"`, `"<prefix> 2"`, …
 */
export async function listAudioInputDevices(
  defaultLabel = 'Mặc định hệ thống',
  fallbackPrefix = 'Micro'
): Promise<AudioInputDeviceOption[]> {
  const options: AudioInputDeviceOption[] = [
    {
      deviceId: '',
      label: defaultLabel,
      isDefault: true,
    },
  ];

  if (typeof navigator === 'undefined' || !navigator.mediaDevices?.enumerateDevices) {
    return options;
  }

  let rawDevices: MediaDeviceInfo[];
  try {
    rawDevices = await navigator.mediaDevices.enumerateDevices();
  } catch {
    return options;
  }

  const seenIds = new Set<string>(['', 'default']);
  let unnamedIndex = 0;

  for (const device of rawDevices) {
    if (device.kind !== 'audioinput') {
      continue;
    }
    const id = normalizeInputDeviceId(device.deviceId);
    if (!id || seenIds.has(id)) {
      continue;
    }
    seenIds.add(id);
    unnamedIndex += 1;
    const trimmedLabel = typeof device.label === 'string' ? device.label.trim() : '';
    options.push({
      deviceId: id,
      label: trimmedLabel || `${fallbackPrefix} ${unnamedIndex}`,
      isDefault: false,
    });
  }

  return options;
}

/**
 * Lắng nghe `StorageEvent` để mọi thay đổi cài đặt thoại trên Dashboard lập tức
 * đồng bộ sang cửa sổ Widget đang mở (và ngược lại).
 */
export function attachVoiceAudioSettingsSync(
  handlers: VoiceAudioSettingsSyncHandlers
): () => void {
  if (typeof window === 'undefined') {
    return () => {};
  }

  const onStorage = (event: StorageEvent) => {
    if (event.key === VOICE_INPUT_DEVICE_STORAGE_KEY) {
      handlers.onInputDeviceChange?.(normalizeInputDeviceId(event.newValue));
    } else if (event.key === VOICE_TTS_VOLUME_STORAGE_KEY) {
      handlers.onTtsVolumeChange?.(clampTtsVolume(event.newValue));
    } else if (event.key === VOICE_TTS_SPEED_STORAGE_KEY) {
      handlers.onTtsSpeedChange?.(clampTtsSpeed(event.newValue));
    } else if (event.key === WAKE_FLOOR_STORAGE_KEY) {
      handlers.onWakeSpeechFloorChange?.(clampWakeSpeechFloor(event.newValue));
    }
  };

  window.addEventListener('storage', onStorage);
  return () => window.removeEventListener('storage', onStorage);
}
