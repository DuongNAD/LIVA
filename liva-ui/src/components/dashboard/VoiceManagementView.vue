<script setup lang="ts">
/**
 * VoiceManagementView.vue — Voice status and training control surface
 * [v25] Multi-voice profile support with Edge-TTS voice switching
 */
import { computed, onActivated, onMounted, onUnmounted, ref, watch } from "vue";
import { useGateway } from "../../composables/useGateway";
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

const CAU_NGHE_THU = "Xin chào, mình là Lyra. Đây là giọng bạn vừa chọn.";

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

const ngheThu = async () => {
  gateway.sendMsg("voice:tts_speak", { text: CAU_NGHE_THU, flush: true });
  await clone.previewVoice(CAU_NGHE_THU);
};

const nhanGioiTinh = (gender: string) => (gender === "female" ? "Nữ" : gender === "male" ? "Nam" : "—");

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
    cloneLocalError.value = "Chưa thu được tín hiệu âm thanh từ micro. Vui lòng thử lại.";
    return;
  }
  const wav = encodePcm16MonoWav(merged, rate);
  const secs = Number((merged.length / Math.max(rate, 1)).toFixed(1));
  setSampleWav(wav, `Bản thu micro (${secs}s)`, secs);
};

const startRecording = async () => {
  cloneLocalError.value = null;
  clone.error.value = null;
  if (typeof navigator === "undefined" || !navigator.mediaDevices?.getUserMedia) {
    cloneLocalError.value = "Trình duyệt hoặc thiết bị không hỗ trợ thu micro. Hãy chọn tệp .wav có sẵn.";
    return;
  }
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    const AudioCtxCtor =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtxCtor) {
      for (const t of stream.getTracks()) t.stop();
      cloneLocalError.value = "Không khởi tạo được AudioContext để mã hoá WAV.";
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
      err instanceof Error ? `Không mở được micro: ${err.message}` : "Không mở được micro.";
  }
};

const readFileAsBytes = async (file: File): Promise<Uint8Array> => {
  if (typeof file.arrayBuffer === "function") {
    return new Uint8Array(await file.arrayBuffer());
  }
  return await new Promise<Uint8Array>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
    reader.onerror = () => reject(new Error("Không đọc được tệp WAV đã chọn."));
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
    cloneLocalError.value = err instanceof Error ? err.message : "Không đọc được tệp WAV.";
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
    cloneLocalError.value =
      "Bắt buộc tích xác nhận đồng ý của chủ giọng trước khi nhân bản.";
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
  statusMessage.value = "✅ Đã lưu cấu hình voice.";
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
  statusMessage.value = `🎤 Đã chuyển sang giọng: ${displayName}`;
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

watch(() => gateway.voiceStatus.value, syncFromGateway, { deep: true, immediate: true });
onMounted(() => {
  if (!gateway.isConnected.value) gateway.init();
  void refreshVieneu();
});
onActivated(() => {
  syncFromGateway();
  refreshProfiles();
  void refreshVieneu();
});
onUnmounted(() => {
  stopRecordingResources();
  revokePreviewUrl();
});
</script>

<template>
  <div class="voice-view animate-fadeIn">
    <div class="page-header">
      <h1 class="section-title">🎙️ Voice Management</h1>
      <p class="page-desc">Quản lý voice profile, giọng VieNeu cục bộ, nhân bản giọng và cấu hình STT/TTS.</p>
    </div>

    <div class="card section">
      <div class="section-subtitle">🇻🇳 Giọng VieNeu — tổng hợp ngay trên máy</div>
      <p class="hint" data-testid="vieneu-intro-hint">
        Giọng tiếng Việt chất lượng cao, chạy hoàn toàn cục bộ. Tốn CPU hơn Piper nên Piper
        vẫn là giọng thường trực khi máy đang bận — VieNeu là tầng chất lượng tuỳ chọn.
      </p>

      <div class="actions">
        <label class="toggle-row">
          <input
            type="checkbox"
            :checked="vieneuEnabled"
            :disabled="vieneuBusy"
            @change="batTatVieneu(($event.target as HTMLInputElement).checked)"
          />
          Dùng giọng VieNeu
        </label>
        <button class="btn btn-secondary" :disabled="vieneuBusy" @click="refreshVieneu">🔄 Tải lại danh sách</button>
        <button class="btn btn-primary" :disabled="!vieneuEnabled || vieneuBusy" @click="ngheThu">🔊 Nghe thử</button>
      </div>

      <p v-if="vieneuBusy" class="hint">⏳ Đang xử lý… (lần bật đầu tiên phải nạp ~500 MB trọng số)</p>
      <p v-else-if="vieneuNotice" class="hint" data-testid="vieneu-notice">ℹ️ {{ vieneuNotice }}</p>
      <p v-if="vieneuVoices.length === 0" class="hint" data-testid="vieneu-missing-hint">
        Chưa tìm thấy gói giọng VieNeu trên máy. Hãy tải bổ sung gói giọng nói từ màn hình tải model (hoặc cần bản cài mới có kèm gói VieNeu), rồi bấm "Tải lại danh sách".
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
                <span v-if="v.source === 'custom'" class="voice-source-badge custom">Tuỳ chỉnh</span>
                <span v-else class="voice-source-badge preset">Mặc định</span>
                <span v-if="v.name === vieneuCurrent" class="profile-active-badge">✓ Đang dùng</span>
              </span>
            </div>
            <strong class="profile-name">{{ v.name }}</strong>
            <span class="profile-desc">{{ v.description || `${nhanGioiTinh(v.gender)} · ${v.region}` }}</span>
            <span class="profile-id">{{ nhanGioiTinh(v.gender) }} · {{ v.region || 'cục bộ' }}</span>
          </button>

          <div v-if="v.source === 'custom'" class="vieneu-custom-actions">
            <template v-if="pendingDeleteName === v.name">
              <span class="confirm-label">Xoá vĩnh viễn?</span>
              <button
                type="button"
                class="clone-delete-confirm-btn"
                :data-testid="`confirm-delete-voice-${v.name}`"
                :disabled="vieneuBusy"
                @click="confirmDeleteCustomVoice(v.name)"
              >
                Xác nhận xoá
              </button>
              <button
                type="button"
                class="clone-delete-cancel-btn"
                :disabled="vieneuBusy"
                @click="cancelDeleteCustomVoice"
              >
                Huỷ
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
              🗑️ Xoá giọng
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- D25 / QD-U17B: Luồng nhân bản giọng VieNeu dưới 2 phút (100% cục bộ) -->
    <div class="card section clone-section" data-testid="voice-clone-section">
      <div class="section-subtitle">🧬 Clone giọng VieNeu (dưới 2 phút — 100% cục bộ)</div>
      <p class="hint">
        Tạo giọng nói tuỳ chỉnh ngay trên máy từ 3–15 giây mẫu giọng sạch. Mọi trọng số và embedding chỉ lưu cục bộ trong
        <code>vieneu_custom_voices.json</code>, không bao giờ gửi ra mạng và không hỗ trợ xuất tệp.
      </p>

      <!-- Trạng thái gói model tuỳ chọn tts-voice-clone (+116 MB) -->
      <div
        v-if="vieneuCloneModels && vieneuCloneModels.ready"
        class="clone-status-banner ready"
        data-testid="clone-models-ready"
      >
        ✅ Nhóm model <code>tts-voice-clone</code> đã sẵn sàng trên máy (gồm <code>denoiser.onnx</code>).
      </div>
      <div
        v-else-if="vieneuCloneModels && vieneuCloneModels.core_ready && !vieneuCloneModels.denoiser_ready"
        class="clone-status-banner warn"
        data-testid="clone-models-partial"
      >
        ⚠️ Model nhân bản lõi đã sẵn sàng nhưng thiếu <code>denoiser.onnx</code> ({{ vieneuCloneModels.missing.join(', ') }}).
        Bạn có thể tắt tuỳ chọn lọc nhiễu bên dưới hoặc tải đủ nhóm <code>tts-voice-clone</code> (+116 MB).
      </div>
      <div
        v-else-if="vieneuCloneModels && !vieneuCloneModels.core_ready"
        class="clone-status-banner missing"
        data-testid="clone-models-missing"
      >
        <strong>Thiếu model tuỳ chọn <code>tts-voice-clone</code> (+116 MB)</strong>
        <p class="hint">
          Các tệp còn thiếu: <code>{{ vieneuCloneModels.missing.join(', ') || 'tts-voice-clone' }}</code>.
          Hãy tải bằng trình chuẩn bị model (Setup) hoặc chạy lệnh
          <code>node scripts/models.mjs fetch --group tts-voice-clone</code>, rồi nhấn <strong>Tải lại danh sách</strong>.
        </p>
      </div>

      <!-- Bước 1: Thu âm trực tiếp hoặc chọn tệp .wav -->
      <div class="clone-step">
        <div class="clone-step-title">Bước 1 · Chọn mẫu giọng (3–15 giây, tệp .wav tối đa 10 MB)</div>
        <p class="hint" data-testid="clone-reading-prompt">
          Câu mẫu gợi ý đọc khoảng 5 giây: <em>“Xin chào, hôm nay trời thật đẹp. Mình đang thu mẫu giọng để trò chuyện cùng Lyra.”</em>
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
            🎙️ Thu trực tiếp từ micro
          </button>
          <button
            v-else
            type="button"
            class="clone-rec-stop-btn"
            data-testid="clone-stop-record-btn"
            @click="stopRecording"
          >
            ⏹️ Dừng thu ({{ recordingSec }}s / {{ MAX_CLONE_SECS }}s)
          </button>

          <label class="btn btn-secondary clone-file-label">
            📁 Chọn tệp .wav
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
            ✕ Bỏ mẫu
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
        <div class="clone-step-title">Bước 2 · Đặt tên giọng và tuỳ chọn lọc nhiễu</div>
        <div class="grid-2">
          <div class="form-group">
            <label class="form-label" for="clone-voice-name">Tên giọng (bắt buộc, tối đa {{ MAX_VOICE_NAME_LEN }} ký tự)</label>
            <input
              id="clone-voice-name"
              v-model="cloneVoiceName"
              class="input"
              data-testid="clone-name-input"
              :maxlength="MAX_VOICE_NAME_LEN"
              placeholder="VD: GiongCuaToi"
              :disabled="clone.enrolling.value"
            />
          </div>
          <div class="form-group">
            <label class="form-label" for="clone-voice-desc">Ghi chú tuỳ chọn (tối đa {{ MAX_VOICE_DESC_LEN }} ký tự)</label>
            <input
              id="clone-voice-desc"
              v-model="cloneVoiceDesc"
              class="input"
              data-testid="clone-desc-input"
              :maxlength="MAX_VOICE_DESC_LEN"
              placeholder="VD: Thu trong phòng yên tĩnh"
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
          Bật lọc nhiễu <code>denoiser.onnx</code> trước khi trích xuất đặc trưng (khuyên bật mặc định)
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
            <strong>Xác nhận đồng ý của chủ giọng (bắt buộc):</strong> Tôi xác nhận mẫu âm thanh này là giọng của chính tôi
            hoặc đã được chủ giọng đồng ý rõ ràng. Mọi xử lý diễn ra 100% cục bộ trên máy này; giọng và embedding không bao giờ
            được gửi ra ngoài và không có lệnh xuất.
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
          {{ clone.enrolling.value ? '⏳ Đang nhân bản giọng cục bộ…' : '🧬 Nhân bản giọng & Lưu' }}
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
        <span>✅ Đã lưu giọng <strong>{{ clone.lastEnrolledVoice.value.name }}</strong> ngay trên máy.</span>
        <div class="actions">
          <button
            type="button"
            class="btn btn-secondary"
            data-testid="clone-select-new-btn"
            :disabled="vieneuBusy"
            @click="chonGiong(clone.lastEnrolledVoice.value!.name)"
          >
            ✨ Chọn giọng này
          </button>
          <button
            type="button"
            class="btn btn-primary"
            data-testid="clone-preview-new-btn"
            :disabled="vieneuBusy"
            @click="previewEnrolledVoice(clone.lastEnrolledVoice.value!.name)"
          >
            🔊 Nghe thử ngay
          </button>
        </div>
      </div>
    </div>

    <div class="card section">
      <div class="section-subtitle">Current Voice</div>
      <div class="grid-2">
        <div class="form-group"><label class="form-label">Provider</label><input v-model="provider" class="input" /></div>
        <div class="form-group"><label class="form-label">Active Profile</label><input v-model="activeProfile" class="input" readonly /></div>
        <div class="form-group"><label class="form-label">Language</label><input v-model="language" class="input" /></div>
        <div class="form-group"><label class="form-label">Sample Rate</label><input v-model.number="sampleRate" class="input" type="number" min="8000" max="48000" step="1000" /></div>
      </div>
      <label class="toggle-row"><input type="checkbox" v-model="trainingEnabled" /> Enable training mode</label>
      <div class="actions">
        <button class="btn btn-primary" @click="saveVoice">💾 Lưu voice</button>
        <button class="btn btn-secondary" @click="refreshProfiles">🔄 Refresh profiles</button>
      </div>
    </div>

    <div class="card section">
      <div class="section-subtitle">Training Control</div>
      <p class="hint" data-testid="training-unavailable">Huấn luyện giọng đang phát triển: lõi chưa có lệnh huấn luyện nên giao diện không gửi yêu cầu nào.</p>
    </div>

    <div class="card section">
      <div class="section-subtitle">Voice Profiles</div>
      <p class="hint" v-if="profiles.length === 0">Chưa có profile nào. Nhấn Refresh.</p>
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
            <span class="profile-active-badge" v-if="activeProfile === getProfileId(profile)">✓ Active</span>
          </div>
          <strong class="profile-name">{{ String(profile.name ?? profile.id ?? profile) }}</strong>
          <span class="profile-desc">{{ profile.description || getProfileLang(profile) || 'voice profile' }}</span>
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