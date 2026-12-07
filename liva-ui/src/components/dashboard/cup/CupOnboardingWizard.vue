<script setup lang="ts">
/**
 * CupOnboardingWizard.vue — Trình hướng dẫn thiết lập lần đầu cho Cốc Lyra (D26)
 * ==============================================================================
 * 5 bước tuần tự với trạng thái lỗi rõ ràng và cách khắc phục ở từng bước:
 *   1. Bật tính năng Cốc (`LIVA_CUP_ENABLE`)
 *   2. Kiểm mạng LAN (`Private` vs `Public`, C22) và hướng dẫn đổi sang `Private`
 *   3. Ghép đôi (mã 6 số và mã QR, tái dùng hợp đồng `#69`, 0 rò log/storage)
 *   4. Thử loa (`voice:tts_speak`) và mic ("Nói thử 'Hey Lyra'")
 *   5. Hoàn tất
 */
import { computed, ref, watch } from 'vue';
import { detectPlatform } from '../../../platform';
import { renderQrSvg, type QrSvgRender } from '../../../utils/qrSvg';
import {
  formatCountdown,
  type CupStatus,
  type PairingTicket,
} from './useCup';
import {
  computeInitialOnboardingStep,
  diagnoseCupNetwork,
  type CupOnboardingStep,
} from './cupOnboarding';

const props = defineProps<{
  status: CupStatus | null;
  loading: boolean;
  loadError: string | null;
  actionError: string | null;
  busyAction: string | null;
  ticket: PairingTicket | null;
  remainingSecs: number;
}>();

const emit = defineEmits<{
  (e: 'refresh'): void;
  (e: 'pair-start', host: string): void;
  (e: 'pair-cancel'): void;
  (e: 'complete'): void;
}>();

const STEP_LABELS: Array<{ id: CupOnboardingStep; title: string }> = [
  { id: 1, title: '1. Bật Cốc' },
  { id: 2, title: '2. Kiểm mạng' },
  { id: 3, title: '3. Ghép đôi' },
  { id: 4, title: '4. Loa & Mic' },
  { id: 5, title: '5. Xong' },
];

const currentStep = ref<CupOnboardingStep>(computeInitialOnboardingStep(props.status));
const userNavigated = ref(false);
const hostInput = ref('');
const ticketExpiredNotice = ref(false);

// Bước 4: trạng thái thử loa và mic ("Nói thử 'Hey Lyra'")
type AudioCheckState = 'idle' | 'testing' | 'ok' | 'error';
const speakerState = ref<AudioCheckState>('idle');
const speakerError = ref<string | null>(null);
const micState = ref<AudioCheckState>('idle');
const micError = ref<string | null>(null);
const wakeConfirmed = ref(false);

const SPEAKER_TEST_TEXT = 'Xin chào, mình là Lyra. Loa Cốc đã sẵn sàng trò chuyện cùng bạn.';

watch(
  () => props.status,
  (next) => {
    if (!userNavigated.value && next) {
      currentStep.value = computeInitialOnboardingStep(next);
    }
  },
);

watch(
  () => props.ticket,
  (next, prev) => {
    if (prev && !next && props.remainingSecs === 0 && !isPaired.value) {
      ticketExpiredNotice.value = true;
    }
    if (next) {
      ticketExpiredNotice.value = false;
    }
  },
);

const networkDiag = computed(() => diagnoseCupNetwork(props.status));
const isStep1Done = computed(() => Boolean(props.status?.enabled));
const isStep2Done = computed(() => networkDiag.value.canProceed && isStep1Done.value);
const isPaired = computed(
  () => Boolean(props.status?.connected || (props.status?.pairedDevices?.length ?? 0) > 0),
);
const isStep4Done = computed(
  () => speakerState.value === 'ok' && micState.value === 'ok' && wakeConfirmed.value,
);

const qrRender = computed<QrSvgRender | null>(() => {
  if (!props.ticket?.qrUri) return null;
  try {
    return renderQrSvg(props.ticket.qrUri);
  } catch {
    return null;
  }
});

const countdownText = computed(() => formatCountdown(props.remainingSecs));

const goToStep = (step: CupOnboardingStep) => {
  userNavigated.value = true;
  currentStep.value = step;
};

const goNext = () => {
  if (currentStep.value < 5) {
    goToStep((currentStep.value + 1) as CupOnboardingStep);
  }
};

const goPrev = () => {
  if (currentStep.value > 1) {
    goToStep((currentStep.value - 1) as CupOnboardingStep);
  }
};

const stepStatusClass = (stepId: CupOnboardingStep): string => {
  if (stepId === currentStep.value) return 'is-active';
  if (stepId === 1) return isStep1Done.value ? 'is-done' : 'is-error';
  if (stepId === 2) {
    if (networkDiag.value.severity === 'ok') return 'is-done';
    if (networkDiag.value.severity === 'error' && isStep1Done.value) return 'is-error';
    return 'is-pending';
  }
  if (stepId === 3) return isPaired.value ? 'is-done' : 'is-pending';
  if (stepId === 4) return isStep4Done.value ? 'is-done' : 'is-pending';
  return 'is-pending';
};

const onStartPair = () => {
  ticketExpiredNotice.value = false;
  emit('pair-start', hostInput.value.trim());
};

const testCupSpeaker = async () => {
  speakerError.value = null;
  if (!props.status?.connected) {
    speakerState.value = 'error';
    speakerError.value =
      'Cốc chưa kết nối trực tuyến nên chưa thể phát âm thanh thử ra loa Cốc.';
    return;
  }
  speakerState.value = 'testing';
  try {
    const platform = detectPlatform();
    const res = await platform.invokeBackend('native_ipc_call', {
      command: 'voice:tts_speak',
      payload: { text: SPEAKER_TEST_TEXT, flush: true },
    });
    if (res && typeof res === 'object' && 'error' in res && typeof (res as { error?: unknown }).error === 'string') {
      throw new Error((res as { error: string }).error);
    }
    speakerState.value = 'ok';
  } catch (err) {
    speakerState.value = 'error';
    speakerError.value = err instanceof Error ? err.message : String(err);
  }
};

const checkCupMicAndWake = () => {
  micError.value = null;
  if (!props.status?.connected) {
    micState.value = 'error';
    wakeConfirmed.value = false;
    micError.value =
      'Cốc chưa kết nối nên micro trên Cốc chưa truyền được giọng về LIVA Core.';
    return;
  }
  micState.value = 'ok';
};

const markMicIssue = () => {
  micState.value = 'error';
  wakeConfirmed.value = false;
  micError.value =
    'Lyra chưa phản hồi câu "Hey Lyra". Hãy kiểm tra micro ReSpeaker XVF3800 và nút tắt tiếng trên Cốc.';
};
</script>

<template>
  <section class="card cup-onboarding-card" data-test="cup-onboarding-wizard">
    <div class="wizard-header">
      <div>
        <h2 class="section-subtitle">🧭 Thiết lập Cốc Lyra lần đầu</h2>
        <p class="wizard-subtitle">
          Làm lần lượt 5 bước để bật Body Link an toàn trên Wi-Fi nhà, ghép đôi Cốc và kiểm tra loa/mic.
        </p>
      </div>
      <button
        type="button"
        class="btn btn-secondary btn-sm"
        data-test="wizard-refresh"
        :disabled="loading"
        @click="emit('refresh')"
      >
        🔄 Kiểm tra lại
      </button>
    </div>

    <ol class="wizard-stepper" aria-label="Các bước thiết lập Cốc">
      <li v-for="step in STEP_LABELS" :key="step.id" class="wizard-step-item">
        <button
          type="button"
          class="wizard-step-btn"
          :class="stepStatusClass(step.id)"
          :data-test="`wizard-step-tab-${step.id}`"
          @click="goToStep(step.id)"
        >
          {{ step.title }}
        </button>
      </li>
    </ol>

    <div v-if="loadError" class="wizard-alert is-error" role="alert" data-test="wizard-load-error">
      <strong>Không thể đọc trạng thái từ lõi:</strong> {{ loadError }}
      <p class="wizard-fix-hint">Cách sửa: Kiểm tra LIVA Core đang chạy rồi nhấn "Kiểm tra lại".</p>
    </div>

    <!-- BƯỚC 1: Bật tính năng Cốc -->
    <div v-if="currentStep === 1" class="wizard-panel" data-test="wizard-panel-1">
      <h3 class="wizard-panel-title">Bước 1 · Bật tính năng Cốc (Body Link)</h3>
      <p class="wizard-desc">
        Mặc định máy chủ Body Link tắt hoàn toàn (0 cổng mở) để bảo vệ máy tính khi bạn không dùng Cốc.
      </p>

      <div v-if="isStep1Done" class="wizard-alert is-ok" data-test="wizard-step1-ok">
        ✅ Tính năng Cốc đã sẵn sàng.
      </div>
      <div v-else class="wizard-alert is-error" role="alert" data-test="wizard-step1-error">
        <strong>Tính năng Cốc đang tắt.</strong>
        <ol class="wizard-fix-list">
          <li>Bản cài hiện tại chưa có công tắc bật tính năng Cốc trực tiếp trên giao diện — cần bản cài mới hỗ trợ bật Cốc trong Cài đặt.</li>
          <li>Khi tính năng Cốc được bật, hãy khởi động lại ứng dụng Lyra (trên Windows sẽ hiện cửa sổ UAC 1 lần để mở tường lửa cho Wi-Fi nhà).</li>
          <li>Nhấn <strong>Kiểm tra lại</strong> để xác nhận máy chủ Cốc đã sẵn sàng.</li>
        </ol>
      </div>

      <div class="wizard-actions">
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-next-1"
          :disabled="!isStep1Done"
          @click="goNext"
        >
          Tiếp tục sang Bước 2 →
        </button>
      </div>
    </div>

    <!-- BƯỚC 2: Kiểm mạng (Private hay Public, theo C22) -->
    <div v-else-if="currentStep === 2" class="wizard-panel" data-test="wizard-panel-2">
      <h3 class="wizard-panel-title">Bước 2 · Kiểm tra mạng LAN (Private / Public)</h3>
      <p class="wizard-desc">
        LIVA chỉ mở cổng Body Link trên mạng <strong>Private</strong> (Wi-Fi nhà) và tự chặn hoàn toàn trên mạng
        <strong>Public</strong> (quán cà phê, sân bay) theo chính sách C22.
      </p>

      <div
        class="wizard-alert"
        :class="`is-${networkDiag.severity}`"
        :role="networkDiag.severity === 'error' ? 'alert' : 'status'"
        data-test="wizard-network-diag"
        :data-network-kind="networkDiag.kind"
      >
        <strong>{{ networkDiag.headline }}</strong>
        <p class="wizard-detail">{{ networkDiag.detail }}</p>
        <div v-if="networkDiag.fixSteps.length > 0" class="wizard-fix-block">
          <div class="wizard-fix-title">Cách khắc phục:</div>
          <ol class="wizard-fix-list">
            <li v-for="(step, idx) in networkDiag.fixSteps" :key="idx">{{ step }}</li>
          </ol>
        </div>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">← Bước 1</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-next-2"
          :disabled="!isStep2Done"
          @click="goNext"
        >
          Tiếp tục sang Bước 3 →
        </button>
      </div>
    </div>

    <!-- BƯỚC 3: Ghép đôi (mã 6 số và QR) -->
    <div v-else-if="currentStep === 3" class="wizard-panel" data-test="wizard-panel-3">
      <h3 class="wizard-panel-title">Bước 3 · Ghép đôi Cốc bằng mã 6 số hoặc QR</h3>
      <p class="wizard-desc">
        Mã ghép đôi dùng giao thức SPAKE2 xác thực hai chiều TLS 1.3, tự hết hạn sau 120 giây và không bao giờ lưu vào log.
      </p>

      <div v-if="actionError" class="wizard-alert is-error" role="alert" data-test="wizard-pair-error">
        <strong>Không tạo được mã ghép đôi:</strong> {{ actionError }}
        <p class="wizard-fix-hint">
          Cách sửa: Kiểm tra Bước 2 đã xanh (máy chủ đang chạy) và thử tạo mã mới.
        </p>
      </div>

      <div v-if="ticketExpiredNotice" class="wizard-alert is-warning" data-test="wizard-ticket-expired">
        ⚠️ Mã ghép đôi vừa hết hạn (120 giây). Hãy bấm <strong>Tạo mã & QR mới</strong> để ghép đôi lại.
      </div>

      <div v-if="isPaired" class="wizard-alert is-ok" data-test="wizard-step3-paired">
        ✅ Đã ghép đôi thành công với
        <strong>{{ status?.activeDeviceName || status?.pairedDevices[0]?.deviceName || 'Cốc Lyra' }}</strong>.
      </div>

      <div v-if="!ticket" class="wizard-pair-controls">
        <label class="wizard-host-field">
          <span>IP / Host LAN tuỳ chọn (để trống sẽ tự lấy IP Private):</span>
          <input
            v-model="hostInput"
            type="text"
            class="input"
            data-test="wizard-host-input"
            placeholder="VD: 192.168.1.42"
            :disabled="!isStep2Done || busyAction === 'pair_start'"
          />
        </label>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-pair-start"
          :disabled="!isStep2Done || busyAction === 'pair_start'"
          @click="onStartPair"
        >
          {{ busyAction === 'pair_start' ? '⏳ Đang tạo mã…' : '🔗 Tạo mã & QR ghép đôi' }}
        </button>
      </div>

      <div v-else class="wizard-ticket-box" data-test="wizard-ticket-box">
        <div v-if="qrRender" class="wizard-qr-wrap">
          <svg
            class="wizard-qr-svg"
            data-test="wizard-qr-svg"
            :viewBox="qrRender.viewBox"
            shape-rendering="crispEdges"
            role="img"
            aria-label="Mã QR ghép đôi Cốc Lyra"
          >
            <rect width="100%" height="100%" fill="#ffffff" />
            <path :d="qrRender.path" fill="#0f172a" />
          </svg>
        </div>
        <div class="wizard-ticket-info">
          <div class="wizard-code-caption">Mã ghép đôi 6 số (còn {{ countdownText }}):</div>
          <div class="wizard-code-display mono" data-test="wizard-pair-code">{{ ticket.code }}</div>
          <p class="wizard-desc">
            Quét mã QR hoặc nhập 6 số này trên Cốc. Khi Cốc ghép xong, nhấn <strong>Kiểm tra lại</strong>.
          </p>
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            data-test="wizard-pair-cancel"
            :disabled="busyAction === 'pair_cancel'"
            @click="emit('pair-cancel')"
          >
            Huỷ mã hiện tại
          </button>
        </div>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">← Bước 2</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-next-3"
          :disabled="!isPaired"
          @click="goNext"
        >
          Tiếp tục sang Bước 4 →
        </button>
      </div>
    </div>

    <!-- BƯỚC 4: Thử loa và mic ("Nói thử 'Hey Lyra'") -->
    <div v-else-if="currentStep === 4" class="wizard-panel" data-test="wizard-panel-4">
      <h3 class="wizard-panel-title">Bước 4 · Thử loa và micro (“Nói thử ‘Hey Lyra’”)</h3>
      <p class="wizard-desc">
        Xác nhận âm thanh hai chiều trên Cốc hoạt động rõ ràng trước khi hoàn tất.
      </p>

      <div v-if="!status?.connected" class="wizard-alert is-warning" data-test="wizard-cup-offline">
        ⚠️ Cốc đang ngoại tuyến. Hãy cấp nguồn cho Cốc và chờ biểu tượng kết nối chuyển xanh rồi nhấn <strong>Kiểm tra lại</strong>.
      </div>

      <div class="wizard-audio-grid">
        <div class="wizard-audio-card">
          <div class="wizard-audio-title">1. Thử loa Cốc</div>
          <p class="wizard-desc">Phát một câu chào mẫu qua loa gắn vào ReSpeaker XVF3800.</p>
          <button
            type="button"
            class="btn btn-secondary"
            data-test="wizard-test-speaker"
            :disabled="speakerState === 'testing'"
            @click="testCupSpeaker"
          >
            {{ speakerState === 'testing' ? '⏳ Đang phát…' : '🔊 Phát câu thử qua loa' }}
          </button>
          <div v-if="speakerState === 'ok'" class="wizard-alert is-ok" data-test="wizard-speaker-ok">
            ✅ Đã gửi câu chào tới loa Cốc thành công.
          </div>
          <div v-else-if="speakerState === 'error'" class="wizard-alert is-error" role="alert" data-test="wizard-speaker-error">
            <strong>Thử loa thất bại:</strong> {{ speakerError }}
            <ol class="wizard-fix-list">
              <li>Kiểm tra Cốc đang trực tuyến và cắm chặt dây USB vào ReSpeaker XVF3800.</li>
              <li>Kiểm tra loa 4 Ω cắm đúng cổng loa của XVF3800 và âm lượng chưa bị tắt.</li>
            </ol>
          </div>
        </div>

        <div class="wizard-audio-card">
          <div class="wizard-audio-title">2. Thử mic — Nói thử “Hey Lyra”</div>
          <p class="wizard-desc">
            Đứng cách Cốc 0,5–1,5 m và nói rõ <strong>“Hey Lyra”</strong>, kiểm tra Cốc tỉnh dậy và trả lời.
          </p>
          <div class="wizard-inline-actions">
            <button
              type="button"
              class="btn btn-secondary"
              data-test="wizard-test-mic"
              @click="checkCupMicAndWake"
            >
              🎙️ Kiểm tra đường mic Cốc
            </button>
            <button
              type="button"
              class="btn btn-secondary"
              data-test="wizard-mic-trouble"
              @click="markMicIssue"
            >
              Chưa nghe Lyra trả lời
            </button>
          </div>
          <div v-if="micState === 'ok'" class="wizard-alert is-ok" data-test="wizard-mic-ok">
            ✅ Đường truyền âm thanh từ Cốc đang trực tuyến.
            <label class="wizard-confirm-wake">
              <input
                v-model="wakeConfirmed"
                type="checkbox"
                data-test="wizard-wake-confirm"
              />
              Tôi đã nói thử “Hey Lyra” và thấy Lyra phản hồi bình thường.
            </label>
          </div>
          <div v-else-if="micState === 'error'" class="wizard-alert is-error" role="alert" data-test="wizard-mic-error">
            <strong>Chưa xác nhận được micro Cốc:</strong> {{ micError }}
            <ol class="wizard-fix-list">
              <li>Kiểm tra đèn nút tắt mic trên Cốc không bị đỏ/tắt tiếng.</li>
              <li>Chạy <code>deploy/cup/check-pi-audio.sh</code> trên Pi để kiểm tra thiết bị thu XVF3800.</li>
              <li>Nói lại “Hey Lyra” ở khoảng cách gần hơn rồi thử kiểm tra lại.</li>
            </ol>
          </div>
        </div>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">← Bước 3</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-next-4"
          :disabled="!isStep4Done"
          @click="goNext"
        >
          Tiếp tục sang Bước 5 →
        </button>
      </div>
    </div>

    <!-- BƯỚC 5: Xong -->
    <div v-else class="wizard-panel" data-test="wizard-panel-5">
      <h3 class="wizard-panel-title">Bước 5 · Hoàn tất thiết lập Cốc Lyra!</h3>
      <div class="wizard-alert is-ok" data-test="wizard-step5-done">
        <strong>🎉 Cốc Lyra đã sẵn sàng sử dụng hàng ngày.</strong>
        <ul class="wizard-summary-list">
          <li><strong>Địa chỉ LAN Private:</strong> <code>{{ status?.bindAddr || '—' }}</code></li>
          <li><strong>Thiết bị đã ghép đôi:</strong> {{ status?.activeDeviceName || status?.pairedDevices[0]?.deviceName || 'Cốc Lyra' }}</li>
          <li><strong>Loa & micro (“Hey Lyra”):</strong> {{ isStep4Done ? 'Đã kiểm tra đạt' : 'Chưa chạy kiểm tra âm thanh' }}</li>
        </ul>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">← Bước 4</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-finish"
          @click="emit('complete')"
        >
          Hoàn tất & đóng hướng dẫn
        </button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.cup-onboarding-card {
  margin-bottom: var(--space-md);
  border: 1px solid rgba(124, 111, 230, 0.35);
}

.wizard-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
  margin-bottom: 12px;
}

.wizard-subtitle {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--text-secondary);
}

.wizard-stepper {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  list-style: none;
  padding: 0;
  margin: 0 0 14px;
}

.wizard-step-btn {
  padding: 6px 12px;
  border-radius: 999px;
  border: 1px solid var(--border-default);
  background: var(--bg-tertiary);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 600;
  cursor: pointer;
}

.wizard-step-btn.is-active {
  border-color: var(--color-primary, #7c6fe6);
  background: rgba(124, 111, 230, 0.18);
  color: var(--text-primary);
}

.wizard-step-btn.is-done {
  border-color: rgba(74, 222, 128, 0.45);
  color: #4ade80;
}

.wizard-step-btn.is-error {
  border-color: rgba(248, 113, 113, 0.45);
  color: #fca5a5;
}

.wizard-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.wizard-panel-title {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
}

.wizard-desc {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-secondary);
}

.wizard-alert {
  padding: 12px 14px;
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.55;
}

.wizard-alert.is-ok {
  background: rgba(74, 222, 128, 0.12);
  border: 1px solid rgba(74, 222, 128, 0.35);
  color: #4ade80;
}

.wizard-alert.is-warning {
  background: rgba(251, 191, 36, 0.12);
  border: 1px solid rgba(251, 191, 36, 0.4);
  color: #fbbf24;
}

.wizard-alert.is-error {
  background: rgba(239, 68, 68, 0.14);
  border: 1px solid rgba(239, 68, 68, 0.45);
  color: #fca5a5;
}

.wizard-detail,
.wizard-fix-hint {
  margin: 6px 0 0;
  opacity: 0.92;
}

.wizard-fix-block {
  margin-top: 8px;
}

.wizard-fix-title {
  font-weight: 600;
  margin-bottom: 4px;
}

.wizard-fix-list,
.wizard-summary-list {
  margin: 6px 0 0;
  padding-left: 18px;
}

.wizard-pair-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 12px;
}

.wizard-host-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  color: var(--text-secondary);
  min-width: 240px;
  flex: 1;
}

.wizard-ticket-box {
  display: flex;
  flex-wrap: wrap;
  gap: 16px;
  align-items: center;
  padding: 12px;
  border-radius: 12px;
  background: var(--bg-tertiary);
  border: 1px solid var(--border-default);
}

.wizard-qr-wrap {
  width: 148px;
  height: 148px;
  padding: 6px;
  border-radius: 8px;
  background: #ffffff;
}

.wizard-qr-svg {
  width: 100%;
  height: 100%;
  display: block;
}

.wizard-ticket-info {
  display: flex;
  flex-direction: column;
  gap: 8px;
  flex: 1;
  min-width: 200px;
}

.wizard-code-caption {
  font-size: 12px;
  color: var(--text-secondary);
}

.wizard-code-display {
  font-size: 24px;
  font-weight: 700;
  letter-spacing: 0.12em;
}

.wizard-audio-grid {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 12px;
}

.wizard-audio-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 14px;
  border-radius: 10px;
  background: var(--bg-tertiary);
  border: 1px solid var(--border-default);
}

.wizard-audio-title {
  font-size: 13px;
  font-weight: 600;
}

.wizard-inline-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.wizard-confirm-wake {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-top: 8px;
  color: var(--text-primary);
  cursor: pointer;
}

.wizard-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 4px;
}

@media (max-width: 768px) {
  .wizard-audio-grid {
    grid-template-columns: 1fr;
  }
}
</style>
