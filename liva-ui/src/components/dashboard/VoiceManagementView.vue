<script setup lang="ts">
/**
 * VoiceManagementView.vue — Voice status and training control surface
 * [v25] Multi-voice profile support with Edge-TTS voice switching
 */
import { computed, onActivated, onMounted, onUnmounted, ref, watch } from "vue";
import { useGateway, type VoiceAudioSettingsSnapshot } from "../../composables/useGateway";
import { useI18n } from "../../composables/useI18n";
import {
  attachVoiceAudioSettingsSync,
  clampTtsSpeed,
  clampTtsVolume,
  clampWakeSpeechFloor,
  DEFAULT_TTS_SPEED,
  DEFAULT_TTS_VOLUME,
  DEFAULT_WAKE_SPEECH_FLOOR,
  listAudioInputDevices,
  MAX_TTS_SPEED,
  MAX_WAKE_SPEECH_FLOOR,
  MIN_TTS_SPEED,
  MIN_WAKE_SPEECH_FLOOR,
  normalizeInputDeviceId,
  readStoredInputDeviceId,
  readStoredTtsSpeed,
  readStoredTtsVolume,
  readStoredWakeSpeechFloor,
  writeStoredInputDeviceId,
  writeStoredTtsSpeed,
  writeStoredTtsVolume,
  writeStoredWakeSpeechFloor,
  type AudioInputDeviceOption,
} from "../../composables/useVoiceAudioSettings";
import { useVieneuClone, type VieNeuVoiceEntry } from "./voice/useVieneuClone";
import {
  concatFloat32Chunks,
  encodePcm16MonoWav,
  MAX_CLONE_SECS,
  MAX_VOICE_DESC_LEN,
  MAX_VOICE_NAME_LEN,
  validateVoiceCloneName,
  validateWavBytes,
} from "../../utils/wavEncode";

// Profile từ gateway được đọc theo kiểu "phòng thủ" (id/name, lang/language) nên
// khai một hình dạng nới lỏng của VoiceProfile, đủ các field mà code thật sự chạm tới.
interface ProfileLike {
  id?: string;
  name?: string;
  lang?: string;
  language?: string;
  description?: string;
}

const gateway = useGateway();
const { t } = useI18n();
const clone = useVieneuClone();
const activeProfile = ref("vi-VN-HoaiMyNeural");
const provider = ref("hybrid");
const language = ref("vi-VN");
const sampleRate = ref(16000);
const trainingEnabled = ref(false);
const statusMessage = ref("");
const testingVoice = ref("");

const voice = computed(() => gateway.configData.value?.voice || {});
const profiles = computed(() => gateway.voiceProfiles.value || []);

// ── Giọng VieNeu (U17a + U17b Clone giọng cục bộ) ─────────────────────────
// Đọc ưu tiên từ đáp ứng trực tiếp của `useVieneuClone` (có `source` và
// `clone_models`), fallback sang `useGateway` để giữ tương thích hoàn toàn.
const vieneuVoices = computed<VieNeuVoiceEntry[]>(() =>
  clone.hasLoadedList.value
    ? clone.voices.value
    : (gateway.vieneuVoices.value as VieNeuVoiceEntry[]),
);
const vieneuCurrent = computed(() =>
  clone.hasLoadedList.value ? clone.current.value : gateway.vieneuCurrent.value,
);
const vieneuEnabled = computed(() =>
  clone.hasLoadedList.value ? clone.enabled.value : gateway.vieneuEnabled.value,
);
const vieneuNotice = computed(() => clone.notice.value || gateway.vieneuNotice.value);
const vieneuCloneModels = computed(() => clone.cloneModels.value);
const vieneuBusy = computed(
  () => clone.loadingList.value || clone.switching.value || clone.enrolling.value || Boolean(clone.deletingName.value),
);

const refreshVieneu = async () => {
  gateway.sendMsg("voice:list_vieneu_voices");
  await clone.refreshVoices();
};

const chonGiong = async (name: string) => {
  if (name === vieneuCurrent.value) return;
  gateway.sendMsg("voice:set_vieneu_voice", { voice: name, enabled: true });
  await clone.selectVoice(name);
};

const batTatVieneu = async (on: boolean) => {
  gateway.sendMsg("voice:set_vieneu_voice", { enabled: on });
  await clone.setEnabled(on);
};

// ── Cài đặt Thiết bị âm thanh & Thoại (K88 / N61 phần 2) ──────────────────
const MIN_WAKE_MODEL_THRESHOLD = 0.3;
const MAX_WAKE_MODEL_THRESHOLD = 0.95;
const DEFAULT_WAKE_MODEL_THRESHOLD = 0.58;

const audioInputDevices = ref<AudioInputDeviceOption[]>([
  { deviceId: "", label: t("vm_mic_default"), isDefault: true },
]);
const selectedInputDeviceId = ref<string>(readStoredInputDeviceId());
const wakeSpeechFloor = ref<number>(readStoredWakeSpeechFloor());
const wakeModelThreshold = ref<number>(DEFAULT_WAKE_MODEL_THRESHOLD);
const wakeMode = ref<string>("asr_prefix");
const wakeUsesModel = ref<boolean>(false);
const ttsSpeed = ref<number>(readStoredTtsSpeed());
const ttsVolume = ref<number>(readStoredTtsVolume());
const envLocked = ref({
  speechRate: false,
  volume: false,
  wakeModelThreshold: false,
});
const audioSettingsError = ref<string>("");
const audioSettingsBusy = ref<boolean>(false);

const ttsVolumePercent = computed(() => Math.round(clampTtsVolume(ttsVolume.value) * 100));
const ttsVolumeIcon = computed(() => {
  const pct = ttsVolumePercent.value;
  if (pct <= 0) return "🔇";
  if (pct < 50) return "🔉";
  return "🔊";
});

const clampWakeModel = (raw: number): number => {
  if (!Number.isFinite(raw)) return DEFAULT_WAKE_MODEL_THRESHOLD;
  return Math.min(MAX_WAKE_MODEL_THRESHOLD, Math.max(MIN_WAKE_MODEL_THRESHOLD, raw));
};

const showToast = (msg: string) => {
  statusMessage.value = msg;
  setTimeout(() => {
    if (statusMessage.value === msg) {
      statusMessage.value = "";
    }
  }, 3000);
};

const applyVoiceAudioSnapshot = (snap: Partial<VoiceAudioSettingsSnapshot> | null | undefined) => {
  if (!snap || typeof snap !== "object") return;
  if (typeof snap.speechRate === "number" && Number.isFinite(snap.speechRate)) {
    ttsSpeed.value = writeStoredTtsSpeed(snap.speechRate);
  }
  if (typeof snap.volume === "number" && Number.isFinite(snap.volume)) {
    ttsVolume.value = writeStoredTtsVolume(snap.volume);
  }
  if (typeof snap.wakeSpeechFloor === "number" && Number.isFinite(snap.wakeSpeechFloor)) {
    wakeSpeechFloor.value = writeStoredWakeSpeechFloor(snap.wakeSpeechFloor);
  }
  if (typeof snap.wakeModelThreshold === "number" && Number.isFinite(snap.wakeModelThreshold)) {
    wakeModelThreshold.value = clampWakeModel(snap.wakeModelThreshold);
  }
  if (typeof snap.inputDeviceId === "string") {
    selectedInputDeviceId.value = writeStoredInputDeviceId(snap.inputDeviceId);
  }
  if (typeof snap.wakeMode === "string" && snap.wakeMode.trim()) {
    wakeMode.value = snap.wakeMode;
  }
  if (typeof snap.wakeUsesModel === "boolean") {
    wakeUsesModel.value = snap.wakeUsesModel;
  }
  if (snap.envLocked && typeof snap.envLocked === "object") {
    envLocked.value = {
      speechRate: Boolean(snap.envLocked.speechRate),
      volume: Boolean(snap.envLocked.volume),
      wakeModelThreshold: Boolean(snap.envLocked.wakeModelThreshold),
    };
  }
};

const refreshAudioInputDevices = async () => {
  audioInputDevices.value = await listAudioInputDevices(
    t("vm_mic_default"),
    t("vm_mic_fallback_prefix"),
  );
};

const loadVoiceAudioSettings = async () => {
  if (typeof gateway.sendMsgAsync === "function") {
    try {
      const res = await gateway.sendMsgAsync("voice:get_settings", {});
      applyVoiceAudioSnapshot(res as Partial<VoiceAudioSettingsSnapshot>);
    } catch {
      // Môi trường web/mock chưa có lệnh lõi -> giữ nguyên giá trị localStorage an toàn.
    }
  } else {
    gateway.sendMsg?.("voice:get_settings");
  }
};

const persistVoiceAudioSettings = async (patch: Record<string, unknown>) => {
  audioSettingsError.value = "";
  audioSettingsBusy.value = true;
  try {
    if (typeof gateway.sendMsgAsync === "function") {
      const res = await gateway.sendMsgAsync("voice:set_settings", patch);
      applyVoiceAudioSnapshot(res as Partial<VoiceAudioSettingsSnapshot>);
    } else {
      gateway.sendMsg?.("voice:set_settings", patch);
    }
    showToast(t("vm_audio_saved_toast"));
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    audioSettingsError.value = t("vm_audio_save_error", { error: detail });
  } finally {
    audioSettingsBusy.value = false;
  }
};

const onSelectInputDevice = async (deviceId: string) => {
  const normalized = writeStoredInputDeviceId(deviceId);
  selectedInputDeviceId.value = normalized;
  await persistVoiceAudioSettings({ inputDeviceId: normalized });
};

const onChangeWakeSpeechFloor = async (floor: number) => {
  const clamped = Number(clampWakeSpeechFloor(floor).toFixed(3));
  wakeSpeechFloor.value = writeStoredWakeSpeechFloor(clamped);
  await persistVoiceAudioSettings({ wakeSpeechFloor: clamped });
};

const onChangeWakeModelThreshold = async (threshold: number) => {
  if (!wakeUsesModel.value || envLocked.value.wakeModelThreshold) return;
  const clamped = Number(clampWakeModel(threshold).toFixed(2));
  wakeModelThreshold.value = clamped;
  await persistVoiceAudioSettings({ wakeModelThreshold: clamped });
};

const onChangeTtsSpeed = async (speed: number) => {
  if (envLocked.value.speechRate) return;
  const clamped = Number(clampTtsSpeed(speed).toFixed(2));
  ttsSpeed.value = writeStoredTtsSpeed(clamped);
  await persistVoiceAudioSettings({ speechRate: clamped });
};

const onChangeTtsVolumePercent = async (percent: number) => {
  if (envLocked.value.volume) return;
  const normalized = Number(clampTtsVolume(percent / 100).toFixed(2));
  ttsVolume.value = writeStoredTtsVolume(normalized);
  await persistVoiceAudioSettings({ volume: normalized });
};

const resetAudioSettingsDefaults = async () => {
  const patch: Record<string, unknown> = {
    inputDeviceId: "",
    wakeSpeechFloor: DEFAULT_WAKE_SPEECH_FLOOR,
  };
  selectedInputDeviceId.value = writeStoredInputDeviceId("");
  wakeSpeechFloor.value = writeStoredWakeSpeechFloor(DEFAULT_WAKE_SPEECH_FLOOR);
  if (!envLocked.value.speechRate) {
    ttsSpeed.value = writeStoredTtsSpeed(DEFAULT_TTS_SPEED);
    patch.speechRate = DEFAULT_TTS_SPEED;
  }
  if (!envLocked.value.volume) {
    ttsVolume.value = writeStoredTtsVolume(DEFAULT_TTS_VOLUME);
    patch.volume = DEFAULT_TTS_VOLUME;
  }
  if (wakeUsesModel.value && !envLocked.value.wakeModelThreshold) {
    wakeModelThreshold.value = DEFAULT_WAKE_MODEL_THRESHOLD;
    patch.wakeModelThreshold = DEFAULT_WAKE_MODEL_THRESHOLD;
  }
  await persistVoiceAudioSettings(patch);
};

const previewAudioSettings = () => {
  const sampleText = t("vm_preview_sentence");
  gateway.sendMsg("voice:tts_speak", {
    text: sampleText,
    flush: true,
    speed: ttsSpeed.value,
    volume: ttsVolume.value,
  });
};

const ngheThu = async () => {
  const sampleText = t("vm_preview_sentence");
  gateway.sendMsg("voice:tts_speak", {
    text: sampleText,
    flush: true,
    speed: ttsSpeed.value,
    volume: ttsVolume.value,
  });
  await clone.previewVoice(sampleText);
};

const nhanGioiTinh = (gender: string) =>
  gender === "female" ? t("vm_gender_female") : gender === "male" ? t("vm_gender_male") : "—";

// ── Trạng thái luồng Clone giọng dưới 2 phút (D25 / QD-U17B) ──────────────
const cloneVoiceName = ref("");
const cloneVoiceDesc = ref("");
const cloneDenoise = ref(true); // QD-U17B: denoiser.onnx bật mặc định, có nút tắt
const cloneConsentConfirmed = ref(false); // QD-U17B: bắt buộc tích tay
const cloneWavBytes = ref<Uint8Array | null>(null);
const cloneSampleLabel = ref("");
const cloneSampleDurationSec = ref<number | null>(null);
const clonePreviewUrl = ref<string | null>(null);
const cloneLocalError = ref<string | null>(null);
const pendingDeleteName = ref<string | null>(null);

// Thu âm trực tiếp từ micro (encode PCM 16-bit mono WAV thuần TS)
const isRecording = ref(false);
const recordingSec = ref(0);
let mediaStream: MediaStream | null = null;
let audioCtx: AudioContext | null = null;
let mediaSource: MediaStreamAudioSourceNode | null = null;
let scriptProcessor: ScriptProcessorNode | null = null;
let recordedChunks: Float32Array[] = [];
let recordedSampleRate = 16000;
let recordingTimer: ReturnType<typeof setInterval> | null = null;

const revokePreviewUrl = () => {
  if (clonePreviewUrl.value && typeof URL !== "undefined" && typeof URL.revokeObjectURL === "function") {
    URL.revokeObjectURL(clonePreviewUrl.value);
  }
  clonePreviewUrl.value = null;
};

const setSampleWav = (bytes: Uint8Array, label: string, durationSec: number | null) => {
  const err = validateWavBytes(bytes);
  if (err) {
    cloneLocalError.value = err;
    cloneWavBytes.value = null;
    cloneSampleLabel.value = "";
    cloneSampleDurationSec.value = null;
    revokePreviewUrl();
    return false;
  }
  cloneLocalError.value = null;
  clone.error.value = null;
  cloneWavBytes.value = bytes;
  cloneSampleLabel.value = label;
  cloneSampleDurationSec.value = durationSec;
  revokePreviewUrl();
  if (typeof URL !== "undefined" && typeof URL.createObjectURL === "function") {
    const blobBytes = new Uint8Array(bytes.byteLength);
    blobBytes.set(bytes);
    clonePreviewUrl.value = URL.createObjectURL(new Blob([blobBytes], { type: "audio/wav" }));
  }
  return true;
};

const clearSampleWav = () => {
  cloneWavBytes.value = null;
  cloneSampleLabel.value = "";
  cloneSampleDurationSec.value = null;
  cloneLocalError.value = null;
  revokePreviewUrl();
};

const stopRecordingResources = () => {
  if (recordingTimer) {
    clearInterval(recordingTimer);
    recordingTimer = null;
  }
  if (scriptProcessor) {
    try { scriptProcessor.disconnect(); } catch { /* noop */ }
    scriptProcessor.onaudioprocess = null;
    scriptProcessor = null;
  }
  if (mediaSource) {
    try { mediaSource.disconnect(); } catch { /* noop */ }
    mediaSource = null;
  }
  if (audioCtx) {
    try { void audioCtx.close(); } catch { /* noop */ }
    audioCtx = null;
  }
  if (mediaStream) {
    for (const track of mediaStream.getTracks()) {
      try { track.stop(); } catch { /* noop */ }
    }
    mediaStream = null;
  }
};

const stopRecording = () => {
  if (!isRecording.value) return;
  isRecording.value = false;
  const chunks = recordedChunks;
  const rate = recordedSampleRate;
  recordedChunks = [];
  stopRecordingResources();

  const merged = concatFloat32Chunks(chunks);
  if (merged.length === 0) {
    cloneLocalError.value = t("vm_err_no_mic_signal");
    return;
  }
  const wav = encodePcm16MonoWav(merged, rate);
  const secs = Number((merged.length / Math.max(rate, 1)).toFixed(1));
  setSampleWav(wav, t("vm_clone_mic_label", { sec: secs }), secs);
};

const startRecording = async () => {
  cloneLocalError.value = null;
  clone.error.value = null;
  if (typeof navigator === "undefined" || !navigator.mediaDevices?.getUserMedia) {
    cloneLocalError.value = t("vm_err_no_mic_support");
    return;
  }
  try {
    const requestedMicId = normalizeInputDeviceId(selectedInputDeviceId.value);
    let stream: MediaStream;
    if (requestedMicId) {
      try {
        stream = await navigator.mediaDevices.getUserMedia({
          audio: { deviceId: { exact: requestedMicId } },
        });
      } catch (micErr) {
        const errName = (micErr as { name?: string } | null)?.name ?? "";
        if (errName === "OverconstrainedError" || errName === "NotFoundError") {
          stream = await navigator.mediaDevices.getUserMedia({ audio: true });
          showToast(t("vm_mic_clone_fallback"));
        } else {
          throw micErr;
        }
      }
    } else {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    }
    const AudioCtxCtor =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtxCtor) {
      for (const track of stream.getTracks()) track.stop();
      cloneLocalError.value = t("vm_err_no_audio_ctx");
      return;
    }
    const ctx = new AudioCtxCtor();
    const source = ctx.createMediaStreamSource(stream);
    const processor = ctx.createScriptProcessor(4096, 1, 1);

    recordedChunks = [];
    recordedSampleRate = ctx.sampleRate || 16000;
    mediaStream = stream;
    audioCtx = ctx;
    mediaSource = source;
    scriptProcessor = processor;

    processor.onaudioprocess = (ev: AudioProcessingEvent) => {
      const channel = ev.inputBuffer.getChannelData(0);
      recordedChunks.push(new Float32Array(channel));
    };
    source.connect(processor);
    processor.connect(ctx.destination);

    isRecording.value = true;
    recordingSec.value = 0;
    recordingTimer = setInterval(() => {
      recordingSec.value = Number((recordingSec.value + 0.5).toFixed(1));
      if (recordingSec.value >= MAX_CLONE_SECS) {
        stopRecording();
      }
    }, 500);
  } catch (err) {
    stopRecordingResources();
    isRecording.value = false;
    cloneLocalError.value =
      err instanceof Error
        ? t("vm_err_mic_open_detail", { error: err.message })
        : t("vm_err_mic_open");
  }
};

const readFileAsBytes = async (file: File): Promise<Uint8Array> => {
  if (typeof file.arrayBuffer === "function") {
    return new Uint8Array(await file.arrayBuffer());
  }
  return await new Promise<Uint8Array>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
    reader.onerror = () => reject(new Error(t("vm_err_read_wav_selected")));
    reader.readAsArrayBuffer(file);
  });
};

const onWavFileSelected = async (event: Event) => {
  const input = event.target as HTMLInputElement | null;
  const file = input?.files?.[0];
  if (!file) return;
  try {
    const bytes = await readFileAsBytes(file);
    setSampleWav(bytes, file.name, null);
  } catch (err) {
    cloneLocalError.value = err instanceof Error ? err.message : t("vm_err_read_wav");
  } finally {
    if (input) input.value = "";
  }
};

const cloneModelsBlocking = computed(
  () => vieneuCloneModels.value !== null && !vieneuCloneModels.value.core_ready,
);

const canSubmitClone = computed(() => {
  if (!cloneConsentConfirmed.value) return false;
  if (!cloneWavBytes.value) return false;
  if (validateVoiceCloneName(cloneVoiceName.value) !== null) return false;
  if (clone.enrolling.value || isRecording.value) return false;
  if (cloneModelsBlocking.value) return false;
  return true;
});

const displayedCloneError = computed(() => cloneLocalError.value || clone.error.value);

const submitCloneVoice = async () => {
  cloneLocalError.value = null;
  if (!cloneConsentConfirmed.value) {
    cloneLocalError.value = t("vm_err_consent_required");
    return;
  }
  const nameErr = validateVoiceCloneName(cloneVoiceName.value);
  if (nameErr) {
    cloneLocalError.value = nameErr;
    return;
  }
  const wavErr = validateWavBytes(cloneWavBytes.value);
  if (wavErr) {
    cloneLocalError.value = wavErr;
    return;
  }
  const created = await clone.enrollVoice({
    name: cloneVoiceName.value,
    description: cloneVoiceDesc.value,
    wavBytes: cloneWavBytes.value,
    consentConfirmed: cloneConsentConfirmed.value,
    denoise: cloneDenoise.value,
  });
  if (created) {
    cloneVoiceName.value = "";
    cloneVoiceDesc.value = "";
    clearSampleWav();
  }
};

const previewEnrolledVoice = async (name: string) => {
  await chonGiong(name);
  await ngheThu();
};

const requestDeleteCustomVoice = (name: string) => {
  pendingDeleteName.value = name;
};

const cancelDeleteCustomVoice = () => {
  pendingDeleteName.value = null;
};

const confirmDeleteCustomVoice = async (name: string) => {
  pendingDeleteName.value = null;
  await clone.deleteCustomVoice(name);
};

const cloneSampleSizeKb = computed(() =>
  cloneWavBytes.value ? `${(cloneWavBytes.value.byteLength / 1024).toFixed(1)} KB` : "",
);

const syncFromGateway = () => {
  const v = voice.value as Record<string, unknown>;
  activeProfile.value = String(v.activeProfile ?? "vi-VN-HoaiMyNeural");
  provider.value = String(v.provider ?? "hybrid");
  language.value = String(v.language ?? "vi-VN");
  sampleRate.value = Number(v.sampleRate ?? 16000);
  trainingEnabled.value = Boolean(v.trainingEnabled ?? false);
};

const saveVoice = () => {
  gateway.sendMsg("update_config", {
    voice: {
      enabled: true,
      provider: provider.value,
      activeProfile: activeProfile.value,
      trainingEnabled: trainingEnabled.value,
      sampleRate: sampleRate.value,
      language: language.value,
    },
  });
  statusMessage.value = t("vm_toast_saved");
  setTimeout(() => { statusMessage.value = ""; }, 3000);
};

const refreshProfiles = () => {
  gateway.sendMsg("get_voice_profiles");
  gateway.sendMsg("get_voice_status");
};

// N9: đã gỡ nút Start/Stop training — lõi không có lệnh `start_voice_training`
// / `stop_voice_training` (không nằm trong DASHBOARD_COMMANDS).

const selectProfile = (id: string) => {
  activeProfile.value = id;
  gateway.sendMsg("select_voice_profile", { profile: id });
  const profileInfo = profiles.value.find((p: ProfileLike) => (p.id || p.name || p) === id);
  const displayName = profileInfo ? String(profileInfo.name || id) : id;
  statusMessage.value = t("vm_toast_switched", { name: displayName });
  setTimeout(() => { statusMessage.value = ""; }, 3000);
};

// Đã gỡ `testVoice()` (22/07/2026): hàm không được gọi từ đâu — kể cả template,
// vốn chỉ đọc `testingVoice` để tô class `.testing`. Nó nằm im sau một
// `@ts-ignore` đặt riêng để bịt chính cảnh báo "không ai dùng", nên trước nay
// không có gì lộ ra. Muốn có nút "nghe thử" thì phải dựng lại thẻ profile:
// hiện cả thẻ đã là một `<button>` gọi `selectProfile`, mà lồng button trong
// button là HTML không hợp lệ. Lấy lại mã: `git show 531713d^ -- <file này>`.

const getProfileId = (profile: ProfileLike): string => {
  return String(profile.id ?? profile.name ?? profile);
};

const getProfileLang = (profile: ProfileLike): string => {
  return String(profile.lang || profile.language || "");
};

const getLangFlag = (lang: string): string => {
  const map: Record<string, string> = {
    "vi-VN": "🇻🇳",
    "en-US": "🇺🇸",
    "ja-JP": "🇯🇵",
    "ko-KR": "🇰🇷",
    "zh-CN": "🇨🇳",
  };
  return map[lang] || "🌐";
};

let detachAudioStorageSync: (() => void) | null = null;
const handleMediaDeviceChange = () => {
  void refreshAudioInputDevices();
};

watch(() => gateway.voiceStatus.value, syncFromGateway, { deep: true, immediate: true });
watch(
  () => gateway.voiceAudioSettings?.value,
  (snap) => {
    applyVoiceAudioSnapshot(snap);
  },
  { deep: true, immediate: true },
);
onMounted(() => {
  if (!gateway.isConnected.value) gateway.init();
  void refreshVieneu();
  void refreshAudioInputDevices();
  void loadVoiceAudioSettings();
  detachAudioStorageSync = attachVoiceAudioSettingsSync({
    onInputDeviceChange: (id) => {
      selectedInputDeviceId.value = id;
    },
    onTtsVolumeChange: (vol) => {
      ttsVolume.value = vol;
    },
    onTtsSpeedChange: (spd) => {
      ttsSpeed.value = spd;
    },
    onWakeSpeechFloorChange: (floor) => {
      wakeSpeechFloor.value = floor;
    },
  });
  if (typeof navigator !== "undefined" && typeof navigator.mediaDevices?.addEventListener === "function") {
    navigator.mediaDevices.addEventListener("devicechange", handleMediaDeviceChange);
  }
});
onActivated(() => {
  syncFromGateway();
  refreshProfiles();
  void refreshVieneu();
  void refreshAudioInputDevices();
  void loadVoiceAudioSettings();
});
onUnmounted(() => {
  detachAudioStorageSync?.();
  detachAudioStorageSync = null;
  if (typeof navigator !== "undefined" && typeof navigator.mediaDevices?.removeEventListener === "function") {
    navigator.mediaDevices.removeEventListener("devicechange", handleMediaDeviceChange);
  }
  stopRecordingResources();
  revokePreviewUrl();
});
</script>

<template>
  <div class="voice-view animate-fadeIn">
    <div class="page-header">
      <h1 class="section-title">🎙️ {{ t('vm_title') }}</h1>
      <p class="page-desc">{{ t('vm_desc') }}</p>
    </div>

    <div class="card section">
      <div class="section-subtitle">🇻🇳 {{ t('vm_vieneu_title') }}</div>
      <p class="hint" data-testid="vieneu-intro-hint">
        {{ t('vm_vieneu_intro') }}
      </p>

      <div class="actions">
        <label class="toggle-row">
          <input
            type="checkbox"
            :checked="vieneuEnabled"
            :disabled="vieneuBusy"
            @change="batTatVieneu(($event.target as HTMLInputElement).checked)"
          />
          {{ t('vm_vieneu_enable') }}
        </label>
        <button class="btn btn-secondary" :disabled="vieneuBusy" @click="refreshVieneu">🔄 {{ t('vm_vieneu_refresh') }}</button>
        <button class="btn btn-primary" :disabled="!vieneuEnabled || vieneuBusy" @click="ngheThu">🔊 {{ t('vm_vieneu_preview') }}</button>
      </div>

      <p v-if="vieneuBusy" class="hint">⏳ {{ t('vm_vieneu_busy') }}</p>
      <p v-else-if="vieneuNotice" class="hint" data-testid="vieneu-notice">ℹ️ {{ vieneuNotice }}</p>
      <p v-if="vieneuVoices.length === 0" class="hint" data-testid="vieneu-missing-hint">
        {{ t('vm_vieneu_missing') }}
      </p>

      <div class="profile-grid">
        <div
          v-for="v in vieneuVoices"
          :key="v.name"
          class="vieneu-voice-card"
          :class="{ active: v.name === vieneuCurrent }"
          :data-testid="`vieneu-voice-${v.name}`"
        >
          <button
            type="button"
            class="vieneu-voice-select"
            :disabled="vieneuBusy"
            @click="chonGiong(v.name)"
          >
            <div class="profile-header">
              <span class="profile-flag">{{ v.source === 'custom' ? '🧬' : '🇻🇳' }}</span>
              <span class="voice-badges">
                <span v-if="v.source === 'custom'" class="voice-source-badge custom">{{ t('vm_badge_custom') }}</span>
                <span v-else class="voice-source-badge preset">{{ t('vm_badge_preset') }}</span>
                <span v-if="v.name === vieneuCurrent" class="profile-active-badge">{{ t('vm_badge_active') }}</span>
              </span>
            </div>
            <strong class="profile-name">{{ v.name }}</strong>
            <span class="profile-desc">{{ v.description || `${nhanGioiTinh(v.gender)} · ${v.region}` }}</span>
            <span class="profile-id">{{ nhanGioiTinh(v.gender) }} · {{ v.region || t('vm_region_local') }}</span>
          </button>

          <div v-if="v.source === 'custom'" class="vieneu-custom-actions">
            <template v-if="pendingDeleteName === v.name">
              <span class="confirm-label">{{ t('vm_delete_confirm_q') }}</span>
              <button
                type="button"
                class="clone-delete-confirm-btn"
                :data-testid="`confirm-delete-voice-${v.name}`"
                :disabled="vieneuBusy"
                @click="confirmDeleteCustomVoice(v.name)"
              >
                {{ t('vm_delete_confirm_btn') }}
              </button>
              <button
                type="button"
                class="clone-delete-cancel-btn"
                :disabled="vieneuBusy"
                @click="cancelDeleteCustomVoice"
              >
                {{ t('vm_delete_cancel_btn') }}
              </button>
            </template>
            <button
              v-else
              type="button"
              class="clone-delete-btn"
              :data-testid="`delete-voice-${v.name}`"
              :disabled="vieneuBusy"
              @click="requestDeleteCustomVoice(v.name)"
            >
              🗑️ {{ t('vm_delete_voice_btn') }}
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- D25 / QD-U17B: Luồng nhân bản giọng VieNeu dưới 2 phút (100% cục bộ) -->
    <div class="card section clone-section" data-testid="voice-clone-section">
      <div class="section-subtitle">🧬 {{ t('vm_clone_title') }}</div>
      <p class="hint">
        {{ t('vm_clone_desc_before') }}
        <code>vieneu_custom_voices.json</code>{{ t('vm_clone_desc_after') }}
      </p>

      <!-- Trạng thái gói model tuỳ chọn tts-voice-clone (+116 MB) -->
      <div
        v-if="vieneuCloneModels && vieneuCloneModels.ready"
        class="clone-status-banner ready"
        data-testid="clone-models-ready"
      >
        ✅ {{ t('vm_clone_models_ready_before') }} <code>tts-voice-clone</code> {{ t('vm_clone_models_ready_mid') }} <code>denoiser.onnx</code>).
      </div>
      <div
        v-else-if="vieneuCloneModels && vieneuCloneModels.core_ready && !vieneuCloneModels.denoiser_ready"
        class="clone-status-banner warn"
        data-testid="clone-models-partial"
      >
        ⚠️ {{ t('vm_clone_models_partial_before') }} <code>denoiser.onnx</code> ({{ vieneuCloneModels.missing.join(', ') }}).
        {{ t('vm_clone_models_partial_after') }} <code>tts-voice-clone</code> (+116 MB).
      </div>
      <div
        v-else-if="vieneuCloneModels && !vieneuCloneModels.core_ready"
        class="clone-status-banner missing"
        data-testid="clone-models-missing"
      >
        <strong>{{ t('vm_clone_models_missing_title') }} <code>tts-voice-clone</code> (+116 MB)</strong>
        <p class="hint">
          {{ t('vm_clone_models_missing_files') }} <code>{{ vieneuCloneModels.missing.join(', ') || 'tts-voice-clone' }}</code>.
          {{ t('vm_clone_models_missing_hint_before') }}
          <code>node scripts/models.mjs fetch --group tts-voice-clone</code>{{ t('vm_clone_models_missing_hint_after') }} <strong>{{ t('vm_vieneu_refresh') }}</strong>.
        </p>
      </div>

      <!-- Bước 1: Thu âm trực tiếp hoặc chọn tệp .wav -->
      <div class="clone-step">
        <div class="clone-step-title">{{ t('vm_clone_step1_title') }}</div>
        <p class="hint" data-testid="clone-reading-prompt">
          {{ t('vm_clone_reading_label') }} <em>{{ t('vm_clone_reading_sample') }}</em>
        </p>
        <div class="actions">
          <button
            v-if="!isRecording"
            type="button"
            class="btn btn-secondary"
            data-testid="clone-record-btn"
            :disabled="clone.enrolling.value || cloneModelsBlocking"
            @click="startRecording"
          >
            🎙️ {{ t('vm_clone_record_btn') }}
          </button>
          <button
            v-else
            type="button"
            class="clone-rec-stop-btn"
            data-testid="clone-stop-record-btn"
            @click="stopRecording"
          >
            ⏹️ {{ t('vm_clone_stop_record_btn', { sec: recordingSec, max: MAX_CLONE_SECS }) }}
          </button>

          <label class="btn btn-secondary clone-file-label">
            📁 {{ t('vm_clone_choose_wav') }}
            <input
              type="file"
              accept=".wav,audio/wav"
              class="clone-file-input"
              data-testid="clone-file-input"
              :disabled="clone.enrolling.value || isRecording"
              @change="onWavFileSelected"
            />
          </label>

          <button
            v-if="cloneWavBytes"
            type="button"
            class="btn btn-secondary"
            data-testid="clone-clear-sample-btn"
            :disabled="clone.enrolling.value"
            @click="clearSampleWav"
          >
            ✕ {{ t('vm_clone_clear_sample') }}
          </button>
        </div>

        <div v-if="cloneWavBytes" class="clone-sample-box" data-testid="clone-sample-info">
          <div class="clone-sample-meta">
            <span>🎵 <strong>{{ cloneSampleLabel }}</strong></span>
            <span>{{ cloneSampleSizeKb }}<template v-if="cloneSampleDurationSec"> · {{ cloneSampleDurationSec }}s</template></span>
          </div>
          <audio
            v-if="clonePreviewUrl"
            :src="clonePreviewUrl"
            controls
            class="clone-audio-player"
          />
        </div>
      </div>

      <!-- Bước 2: Đặt tên, ghi chú và công tắc denoiser.onnx -->
      <div class="clone-step">
        <div class="clone-step-title">{{ t('vm_clone_step2_title') }}</div>
        <div class="grid-2">
          <div class="form-group">
            <label class="form-label" for="clone-voice-name">{{ t('vm_clone_name_label', { max: MAX_VOICE_NAME_LEN }) }}</label>
            <input
              id="clone-voice-name"
              v-model="cloneVoiceName"
              class="input"
              data-testid="clone-name-input"
              :maxlength="MAX_VOICE_NAME_LEN"
              :placeholder="t('vm_clone_name_ph')"
              :disabled="clone.enrolling.value"
            />
          </div>
          <div class="form-group">
            <label class="form-label" for="clone-voice-desc">{{ t('vm_clone_desc_label', { max: MAX_VOICE_DESC_LEN }) }}</label>
            <input
              id="clone-voice-desc"
              v-model="cloneVoiceDesc"
              class="input"
              data-testid="clone-desc-input"
              :maxlength="MAX_VOICE_DESC_LEN"
              :placeholder="t('vm_clone_desc_ph')"
              :disabled="clone.enrolling.value"
            />
          </div>
        </div>

        <label class="toggle-row">
          <input
            v-model="cloneDenoise"
            type="checkbox"
            data-testid="clone-denoise-checkbox"
            :disabled="clone.enrolling.value"
          />
          {{ t('vm_clone_denoise_before') }} <code>denoiser.onnx</code> {{ t('vm_clone_denoise_after') }}
        </label>
      </div>

      <!-- Bước 3: Ô tích xác nhận đồng ý bắt buộc (QD-U17B) -->
      <div class="clone-consent-box">
        <label class="clone-consent-label">
          <input
            v-model="cloneConsentConfirmed"
            type="checkbox"
            data-testid="clone-consent-checkbox"
            :disabled="clone.enrolling.value"
          />
          <span>
            <strong>{{ t('vm_clone_consent_strong') }}</strong> {{ t('vm_clone_consent_body') }}
          </span>
        </label>
      </div>

      <div class="actions">
        <button
          type="button"
          class="btn btn-primary"
          data-testid="clone-submit-btn"
          :disabled="!canSubmitClone"
          @click="submitCloneVoice"
        >
          {{ clone.enrolling.value ? `⏳ ${t('vm_clone_enrolling')}` : `🧬 ${t('vm_clone_submit')}` }}
        </button>
      </div>

      <div
        v-if="displayedCloneError"
        class="clone-alert error"
        role="alert"
        data-testid="clone-error"
      >
        ❌ {{ displayedCloneError }}
      </div>

      <div
        v-if="clone.lastEnrolledVoice.value"
        class="clone-alert success"
        data-testid="clone-success"
      >
        <span>✅ {{ t('vm_clone_saved_before') }} <strong>{{ clone.lastEnrolledVoice.value.name }}</strong> {{ t('vm_clone_saved_after') }}</span>
        <div class="actions">
          <button
            type="button"
            class="btn btn-secondary"
            data-testid="clone-select-new-btn"
            :disabled="vieneuBusy"
            @click="chonGiong(clone.lastEnrolledVoice.value!.name)"
          >
            ✨ {{ t('vm_clone_select_new') }}
          </button>
          <button
            type="button"
            class="btn btn-primary"
            data-testid="clone-preview-new-btn"
            :disabled="vieneuBusy"
            @click="previewEnrolledVoice(clone.lastEnrolledVoice.value!.name)"
          >
            🔊 {{ t('vm_clone_preview_new') }}
          </button>
        </div>
      </div>
    </div>

    <!-- K88 / N61: Thiết bị âm thanh & Cài đặt thoại (Mic, Độ nhạy Wake 2 tầng, Tốc độ & Âm lượng TTS) -->
    <div class="card section audio-settings-section" data-testid="voice-audio-settings-card">
      <div class="section-subtitle">🎚️ {{ t('vm_audio_settings_title') }}</div>
      <p class="hint">{{ t('vm_audio_settings_desc') }}</p>

      <!-- 1. Chọn micro đầu vào (Desktop) -->
      <div class="audio-setting-group">
        <label class="form-label" for="voice-mic-select">{{ t('vm_mic_label') }}</label>
        <div class="audio-mic-row">
          <select
            id="voice-mic-select"
            class="input audio-mic-select"
            data-testid="mic-device-select"
            :value="selectedInputDeviceId"
            :disabled="audioSettingsBusy"
            @change="onSelectInputDevice(($event.target as HTMLSelectElement).value)"
          >
            <option
              v-for="dev in audioInputDevices"
              :key="dev.deviceId || '__default__'"
              :value="dev.deviceId"
            >
              {{ dev.label }}
            </option>
          </select>
          <button
            type="button"
            class="btn btn-secondary"
            data-testid="mic-refresh-btn"
            @click="refreshAudioInputDevices"
          >
            🔄 {{ t('vm_mic_refresh') }}
          </button>
        </div>
        <p class="hint">{{ t('vm_mic_desktop_hint') }}</p>
      </div>

      <!-- 2. Độ nhạy từ đánh thức (2 tầng trung thực) -->
      <div class="audio-setting-group">
        <div class="audio-setting-header">
          <span class="form-label">{{ t('vm_wake_title') }} — {{ t('vm_wake_floor_label') }}</span>
          <span class="audio-value-badge" data-testid="wake-floor-value">{{ wakeSpeechFloor.toFixed(3) }}</span>
        </div>
        <div class="audio-preset-row">
          <button
            type="button"
            class="btn btn-secondary audio-preset-btn"
            :class="{ active: Math.abs(wakeSpeechFloor - 0.008) < 0.0015 }"
            data-testid="wake-preset-high"
            @click="onChangeWakeSpeechFloor(0.008)"
          >
            {{ t('vm_wake_preset_high') }} (0.008)
          </button>
          <button
            type="button"
            class="btn btn-secondary audio-preset-btn"
            :class="{ active: Math.abs(wakeSpeechFloor - 0.015) < 0.0015 }"
            data-testid="wake-preset-balanced"
            @click="onChangeWakeSpeechFloor(0.015)"
          >
            {{ t('vm_wake_preset_balanced') }} (0.015)
          </button>
          <button
            type="button"
            class="btn btn-secondary audio-preset-btn"
            :class="{ active: Math.abs(wakeSpeechFloor - 0.03) < 0.0015 }"
            data-testid="wake-preset-noisy"
            @click="onChangeWakeSpeechFloor(0.03)"
          >
            {{ t('vm_wake_preset_noisy') }} (0.030)
          </button>
        </div>
        <input
          type="range"
          class="audio-range-slider"
          data-testid="wake-floor-slider"
          :min="MIN_WAKE_SPEECH_FLOOR"
          :max="MAX_WAKE_SPEECH_FLOOR"
          step="0.001"
          :value="wakeSpeechFloor"
          @change="onChangeWakeSpeechFloor(parseFloat(($event.target as HTMLInputElement).value))"
        />
        <p class="hint">{{ t('vm_wake_floor_hint') }}</p>

        <!-- Tầng 2: Ngưỡng classifier ONNX (trung thực theo wakeUsesModel / envLocked) -->
        <div class="audio-sub-group">
          <div class="audio-setting-header">
            <span class="form-label">{{ t('vm_wake_model_label') }}</span>
            <span class="audio-value-badge" data-testid="wake-model-value">{{ wakeModelThreshold.toFixed(2) }}</span>
          </div>
          <input
            type="range"
            class="audio-range-slider"
            data-testid="wake-model-slider"
            :min="MIN_WAKE_MODEL_THRESHOLD"
            :max="MAX_WAKE_MODEL_THRESHOLD"
            step="0.01"
            :value="wakeModelThreshold"
            :disabled="!wakeUsesModel || envLocked.wakeModelThreshold"
            @change="onChangeWakeModelThreshold(parseFloat(($event.target as HTMLInputElement).value))"
          />
          <p v-if="!wakeUsesModel" class="hint audio-honest-note" data-testid="wake-model-inactive-note">
            {{ t('vm_wake_model_inactive', { mode: wakeMode }) }}
          </p>
          <p v-else-if="envLocked.wakeModelThreshold" class="hint audio-honest-note" data-testid="wake-model-env-locked">
            {{ t('vm_env_locked_hint', { env: 'LIVA_WAKE_THRESHOLD' }) }}
          </p>
          <p v-else class="hint">{{ t('vm_wake_model_hint') }}</p>
        </div>
      </div>

      <!-- 3. Tốc độ & 4. Âm lượng giọng đọc TTS -->
      <div class="grid-2 audio-tts-grid">
        <div class="audio-setting-group">
          <div class="audio-setting-header">
            <span class="form-label">{{ t('vm_tts_speed_label') }}</span>
            <span class="audio-value-badge" data-testid="tts-speed-value">{{ ttsSpeed.toFixed(2) }}×</span>
          </div>
          <div class="audio-preset-row">
            <button
              type="button"
              class="btn btn-secondary audio-preset-btn"
              :class="{ active: Math.abs(ttsSpeed - 0.85) < 0.02 }"
              data-testid="tts-speed-slow"
              :disabled="envLocked.speechRate"
              @click="onChangeTtsSpeed(0.85)"
            >
              0.85× {{ t('vm_tts_speed_slow') }}
            </button>
            <button
              type="button"
              class="btn btn-secondary audio-preset-btn"
              :class="{ active: Math.abs(ttsSpeed - 1.0) < 0.02 }"
              data-testid="tts-speed-normal"
              :disabled="envLocked.speechRate"
              @click="onChangeTtsSpeed(1.0)"
            >
              1.00× {{ t('vm_tts_speed_normal') }}
            </button>
            <button
              type="button"
              class="btn btn-secondary audio-preset-btn"
              :class="{ active: Math.abs(ttsSpeed - 1.2) < 0.02 }"
              data-testid="tts-speed-fast"
              :disabled="envLocked.speechRate"
              @click="onChangeTtsSpeed(1.2)"
            >
              1.20× {{ t('vm_tts_speed_fast') }}
            </button>
          </div>
          <input
            type="range"
            class="audio-range-slider"
            data-testid="tts-speed-slider"
            :min="MIN_TTS_SPEED"
            :max="MAX_TTS_SPEED"
            step="0.05"
            :value="ttsSpeed"
            :disabled="envLocked.speechRate"
            @change="onChangeTtsSpeed(parseFloat(($event.target as HTMLInputElement).value))"
          />
          <p v-if="envLocked.speechRate" class="hint audio-honest-note" data-testid="tts-speed-env-locked">
            {{ t('vm_env_locked_hint', { env: 'LIVA_TTS_SPEED' }) }}
          </p>
          <p v-else class="hint">{{ t('vm_tts_speed_hint') }}</p>
        </div>

        <div class="audio-setting-group">
          <div class="audio-setting-header">
            <span class="form-label">{{ ttsVolumeIcon }} {{ t('vm_tts_volume_label') }}</span>
            <span class="audio-value-badge" data-testid="tts-volume-value">{{ ttsVolumePercent }}%</span>
          </div>
          <input
            type="range"
            class="audio-range-slider"
            data-testid="tts-volume-slider"
            min="0"
            max="100"
            step="5"
            :value="ttsVolumePercent"
            :disabled="envLocked.volume"
            @change="onChangeTtsVolumePercent(parseFloat(($event.target as HTMLInputElement).value))"
          />
          <p v-if="envLocked.volume" class="hint audio-honest-note" data-testid="tts-volume-env-locked">
            {{ t('vm_env_locked_hint', { env: 'LIVA_TTS_VOLUME' }) }}
          </p>
          <p v-else class="hint">{{ t('vm_tts_volume_desktop_hint') }}</p>
        </div>
      </div>

      <div v-if="audioSettingsError" class="clone-alert error" data-testid="audio-settings-error">
        {{ audioSettingsError }}
      </div>

      <div class="actions">
        <button
          type="button"
          class="btn btn-primary"
          data-testid="voice-settings-preview-btn"
          @click="previewAudioSettings"
        >
          🔊 {{ t('vm_audio_preview_btn') }}
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          data-testid="voice-settings-reset-btn"
          :disabled="audioSettingsBusy"
          @click="resetAudioSettingsDefaults"
        >
          ↺ {{ t('vm_audio_reset_btn') }}
        </button>
      </div>
    </div>

    <div class="card section">
      <div class="section-subtitle">{{ t('vm_current_voice_title') }}</div>
      <div class="grid-2">
        <div class="form-group"><label class="form-label">{{ t('vm_label_provider') }}</label><input v-model="provider" class="input" /></div>
        <div class="form-group"><label class="form-label">{{ t('vm_label_active_profile') }}</label><input v-model="activeProfile" class="input" readonly /></div>
        <div class="form-group"><label class="form-label">{{ t('vm_label_language') }}</label><input v-model="language" class="input" /></div>
        <div class="form-group"><label class="form-label">{{ t('vm_label_sample_rate') }}</label><input v-model.number="sampleRate" class="input" type="number" min="8000" max="48000" step="1000" /></div>
      </div>
      <label class="toggle-row"><input type="checkbox" v-model="trainingEnabled" /> {{ t('vm_enable_training') }}</label>
      <div class="actions">
        <button class="btn btn-primary" @click="saveVoice">💾 {{ t('vm_save_voice') }}</button>
        <button class="btn btn-secondary" @click="refreshProfiles">🔄 {{ t('vm_refresh_profiles') }}</button>
      </div>
    </div>

    <div class="card section">
      <div class="section-subtitle">{{ t('vm_training_title') }}</div>
      <p class="hint" data-testid="training-unavailable">{{ t('vm_training_unavailable') }}</p>
    </div>

    <div class="card section">
      <div class="section-subtitle">{{ t('vm_profiles_title') }}</div>
      <p class="hint" v-if="profiles.length === 0">{{ t('vm_profiles_empty') }}</p>
      <div class="profile-grid">
        <button
          v-for="profile in profiles"
          :key="getProfileId(profile)"
          class="profile-card"
          :class="{ active: activeProfile === getProfileId(profile), testing: testingVoice === getProfileId(profile) }"
          @click="selectProfile(getProfileId(profile))"
        >
          <div class="profile-header">
            <span class="profile-flag">{{ getLangFlag(getProfileLang(profile)) }}</span>
            <span class="profile-active-badge" v-if="activeProfile === getProfileId(profile)">{{ t('vm_profile_active_badge') }}</span>
          </div>
          <strong class="profile-name">{{ String(profile.name ?? profile.id ?? profile) }}</strong>
          <span class="profile-desc">{{ profile.description || getProfileLang(profile) || t('vm_profile_fallback_desc') }}</span>
          <span class="profile-id">{{ getProfileId(profile) }}</span>
        </button>
      </div>
    </div>

    <transition name="fade">
      <div class="status-toast" v-if="statusMessage">
        {{ statusMessage }}
      </div>
    </transition>
  </div>
</template>

<style scoped>
.voice-view { padding: var(--space-lg); height: 100%; overflow-y: auto; }
.page-header { margin-bottom: var(--space-lg); }
.page-desc { color: var(--text-secondary); font-size: 13px; margin-top: 4px; }
.section { margin-bottom: var(--space-md); }
.grid-2 { display: grid; grid-template-columns: repeat(2, 1fr); gap: var(--space-sm); }
.actions { display: flex; gap: 10px; flex-wrap: wrap; margin-top: 12px; }
.toggle-row { display: flex; align-items: center; gap: 8px; margin-top: 8px; color: var(--text-secondary); }
.hint { color: var(--text-secondary); font-size: 12px; margin: 8px 0; }

/* Profile Grid */
.profile-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 12px;
  margin-top: 8px;
}

.profile-card {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  padding: 14px 16px;
  border-radius: 14px;
  border: 2px solid var(--border-default);
  background: var(--bg-tertiary);
  color: var(--text-primary);
  cursor: pointer;
  transition: all 0.25s ease;
  text-align: left;
  position: relative;
}

.profile-card:hover {
  border-color: var(--color-primary, #7c6fe6);
  transform: translateY(-2px);
  box-shadow: 0 4px 16px rgba(124, 111, 230, 0.15);
}

.profile-card.active {
  border-color: var(--color-primary, #7c6fe6);
  background: linear-gradient(135deg, rgba(124, 111, 230, 0.08), rgba(124, 111, 230, 0.03));
  box-shadow: 0 2px 12px rgba(124, 111, 230, 0.2);
}

.profile-card.testing {
  animation: pulse-test 0.6s ease-in-out infinite alternate;
}

@keyframes pulse-test {
  from { box-shadow: 0 0 0 0 rgba(124, 111, 230, 0.3); }
  to { box-shadow: 0 0 0 8px rgba(124, 111, 230, 0); }
}

.profile-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  width: 100%;
}

.profile-flag { font-size: 22px; }

.profile-active-badge {
  font-size: 11px;
  color: #4ade80;
  background: rgba(74, 222, 128, 0.12);
  padding: 2px 8px;
  border-radius: 20px;
  font-weight: 600;
}

.profile-name {
  font-size: 14px;
  font-weight: 600;
  line-height: 1.3;
}

.profile-desc {
  font-size: 11px;
  color: var(--text-secondary);
  line-height: 1.4;
}

.profile-id {
  font-size: 10px;
  color: var(--text-tertiary, #666);
  font-family: monospace;
  opacity: 0.6;
}

/* VieNeu voice cards + D25 local voice cloning */
.vieneu-voice-card {
  display: flex;
  flex-direction: column;
  border-radius: 14px;
  border: 2px solid var(--border-default);
  background: var(--bg-tertiary);
  color: var(--text-primary);
  transition: all 0.2s ease;
  overflow: hidden;
}

.vieneu-voice-card:hover {
  border-color: var(--color-primary, #7c6fe6);
}

.vieneu-voice-card.active {
  border-color: var(--color-primary, #7c6fe6);
  background: linear-gradient(135deg, rgba(124, 111, 230, 0.08), rgba(124, 111, 230, 0.03));
  box-shadow: 0 2px 12px rgba(124, 111, 230, 0.2);
}

.vieneu-voice-select {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  padding: 14px 16px;
  width: 100%;
  border: none;
  background: transparent;
  color: inherit;
  cursor: pointer;
  text-align: left;
}

.voice-badges {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.voice-source-badge {
  font-size: 10px;
  padding: 2px 7px;
  border-radius: 12px;
  font-weight: 600;
}

.voice-source-badge.preset {
  background: rgba(148, 163, 184, 0.16);
  color: var(--text-secondary);
}

.voice-source-badge.custom {
  background: rgba(124, 111, 230, 0.2);
  color: #a78bfa;
}

.vieneu-custom-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 14px 12px;
  border-top: 1px solid var(--border-default);
}

.confirm-label {
  font-size: 11px;
  color: #f87171;
  font-weight: 600;
}

.clone-delete-btn,
.clone-delete-confirm-btn,
.clone-delete-cancel-btn,
.clone-rec-stop-btn {
  padding: 4px 10px;
  border-radius: 8px;
  font-size: 11px;
  font-weight: 600;
  cursor: pointer;
  border: 1px solid var(--border-default);
}

.clone-delete-btn {
  background: transparent;
  color: #f87171;
  border-color: rgba(248, 113, 113, 0.35);
}

.clone-delete-confirm-btn,
.clone-rec-stop-btn {
  background: rgba(239, 68, 68, 0.18);
  color: #fca5a5;
  border-color: rgba(239, 68, 68, 0.5);
  padding: 6px 12px;
  font-size: 12px;
}

.clone-delete-cancel-btn {
  background: transparent;
  color: var(--text-secondary);
}

.clone-step {
  margin-top: 14px;
  padding-top: 12px;
  border-top: 1px solid var(--border-default);
}

.clone-step-title {
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 8px;
  color: var(--text-primary);
}

.clone-file-label {
  position: relative;
  overflow: hidden;
  display: inline-flex;
  align-items: center;
  cursor: pointer;
}

.clone-file-input {
  position: absolute;
  inset: 0;
  opacity: 0;
  cursor: pointer;
}

.clone-sample-box {
  margin-top: 10px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--bg-tertiary);
  border: 1px solid var(--border-default);
}

.clone-sample-meta {
  display: flex;
  justify-content: space-between;
  align-items: center;
  font-size: 12px;
  margin-bottom: 6px;
}

.clone-audio-player {
  width: 100%;
  height: 32px;
}

.clone-consent-box {
  margin-top: 14px;
  padding: 12px 14px;
  border-radius: 10px;
  border: 1px solid rgba(124, 111, 230, 0.45);
  background: rgba(124, 111, 230, 0.08);
}

.clone-consent-label {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-primary);
  cursor: pointer;
}

.clone-consent-label input {
  margin-top: 3px;
}

.clone-status-banner {
  margin-top: 10px;
  padding: 10px 14px;
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.5;
}

.clone-status-banner.ready {
  background: rgba(74, 222, 128, 0.12);
  border: 1px solid rgba(74, 222, 128, 0.35);
  color: #4ade80;
}

.clone-status-banner.warn,
.clone-status-banner.missing {
  background: rgba(251, 191, 36, 0.12);
  border: 1px solid rgba(251, 191, 36, 0.4);
  color: #fbbf24;
}

.clone-alert {
  margin-top: 12px;
  padding: 10px 14px;
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.5;
}

.clone-alert.error {
  background: rgba(239, 68, 68, 0.14);
  border: 1px solid rgba(239, 68, 68, 0.45);
  color: #fca5a5;
}

.clone-alert.success {
  background: rgba(74, 222, 128, 0.12);
  border: 1px solid rgba(74, 222, 128, 0.35);
  color: #4ade80;
}

/* Status Toast */
.audio-setting-group {
  margin-top: 14px;
  padding: 12px 14px;
  border-radius: 12px;
  background: var(--bg-tertiary);
  border: 1px solid var(--border-default);
}

.audio-sub-group {
  margin-top: 12px;
  padding-top: 12px;
  border-top: 1px dashed var(--border-default);
}

.audio-setting-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 8px;
}

.audio-value-badge {
  font-family: monospace;
  font-size: 12px;
  font-weight: 700;
  color: var(--color-primary, #7c6fe6);
}

.audio-mic-row {
  display: flex;
  gap: 10px;
  align-items: center;
  flex-wrap: wrap;
  margin-top: 6px;
}

.audio-mic-select {
  flex: 1 1 240px;
}

.audio-preset-row {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  margin-bottom: 10px;
}

.audio-preset-btn {
  padding: 5px 10px;
  font-size: 12px;
}

.audio-preset-btn.active {
  border-color: var(--color-primary, #7c6fe6);
  background: rgba(124, 111, 230, 0.18);
}

.audio-range-slider {
  width: 100%;
  cursor: pointer;
  accent-color: var(--color-primary, #7c6fe6);
}

.audio-range-slider:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.audio-honest-note {
  color: #fbbf24;
}

.audio-tts-grid {
  margin-top: 4px;
}

.status-toast {
  position: fixed;
  bottom: 24px;
  left: 50%;
  transform: translateX(-50%);
  background: var(--bg-secondary, #1e1e2e);
  border: 1px solid var(--border-default);
  color: var(--text-primary);
  padding: 10px 24px;
  border-radius: 12px;
  font-size: 13px;
  box-shadow: 0 4px 24px rgba(0, 0, 0, 0.3);
  z-index: 1000;
}

.fade-enter-active, .fade-leave-active { transition: opacity 0.3s, transform 0.3s; }
.fade-enter-from, .fade-leave-to { opacity: 0; transform: translateX(-50%) translateY(10px); }

@media (max-width: 768px) {
  .grid-2 { grid-template-columns: 1fr; }
  .profile-grid { grid-template-columns: repeat(auto-fill, minmax(160px, 1fr)); }
}
</style>