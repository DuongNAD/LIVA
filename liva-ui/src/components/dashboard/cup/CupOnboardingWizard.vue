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
import { useI18n } from '../../../composables/useI18n';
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

const { t } = useI18n();

const STEP_LABELS: Array<{ id: CupOnboardingStep; titleKey: string }> = [
  { id: 1, titleKey: 'cup_wiz_step_1' },
  { id: 2, titleKey: 'cup_wiz_step_2' },
  { id: 3, titleKey: 'cup_wiz_step_3' },
  { id: 4, titleKey: 'cup_wiz_step_4' },
  { id: 5, titleKey: 'cup_wiz_step_5' },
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
    speakerError.value = t('cup_wiz_speaker_offline_err');
    return;
  }
  speakerState.value = 'testing';
  try {
    const platform = detectPlatform();
    const res = await platform.invokeBackend('native_ipc_call', {
      command: 'voice:tts_speak',
      payload: { text: t('cup_wiz_speaker_test_phrase'), flush: true },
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
    micError.value = t('cup_wiz_mic_offline_err');
    return;
  }
  micState.value = 'ok';
};

const markMicIssue = () => {
  micState.value = 'error';
  wakeConfirmed.value = false;
  micError.value = t('cup_wiz_mic_no_reply_err');
};
</script>

<template>
  <section class="card cup-onboarding-card" data-test="cup-onboarding-wizard">
    <div class="wizard-header">
      <div>
        <h2 class="section-subtitle">🧭 {{ t('cup_wiz_title') }}</h2>
        <p class="wizard-subtitle">
          {{ t('cup_wiz_subtitle') }}
        </p>
      </div>
      <button
        type="button"
        class="btn btn-secondary btn-sm"
        data-test="wizard-refresh"
        :disabled="loading"
        @click="emit('refresh')"
      >
        🔄 {{ t('cup_wiz_refresh') }}
      </button>
    </div>

    <ol class="wizard-stepper" :aria-label="t('cup_wiz_stepper_aria')">
      <li v-for="step in STEP_LABELS" :key="step.id" class="wizard-step-item">
        <button
          type="button"
          class="wizard-step-btn"
          :class="stepStatusClass(step.id)"
          :data-test="`wizard-step-tab-${step.id}`"
          @click="goToStep(step.id)"
        >
          {{ t(step.titleKey) }}
        </button>
      </li>
    </ol>

    <div v-if="loadError" class="wizard-alert is-error" role="alert" data-test="wizard-load-error">
      <strong>{{ t('cup_wiz_load_err_label') }}</strong> {{ loadError }}
      <p class="wizard-fix-hint">{{ t('cup_wiz_load_err_hint') }}</p>
    </div>

    <!-- BƯỚC 1: Bật tính năng Cốc -->
    <div v-if="currentStep === 1" class="wizard-panel" data-test="wizard-panel-1">
      <h3 class="wizard-panel-title">{{ t('cup_wiz_s1_title') }}</h3>
      <p class="wizard-desc">
        {{ t('cup_wiz_s1_desc') }}
      </p>

      <div v-if="isStep1Done" class="wizard-alert is-ok" data-test="wizard-step1-ok">
        ✅ {{ t('cup_wiz_s1_ok') }}
      </div>
      <div v-else class="wizard-alert is-error" role="alert" data-test="wizard-step1-error">
        <strong>{{ t('cup_wiz_s1_err_title') }}</strong>
        <ol class="wizard-fix-list">
          <li>{{ t('cup_wiz_s1_err_li1') }}</li>
          <li>{{ t('cup_wiz_s1_err_li2') }}</li>
          <li>{{ t('cup_wiz_s1_err_li3_pre') }} <strong>{{ t('cup_wiz_refresh') }}</strong> {{ t('cup_wiz_s1_err_li3_post') }}</li>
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
          {{ t('cup_wiz_next_2') }}
        </button>
      </div>
    </div>

    <!-- BƯỚC 2: Kiểm mạng (Private hay Public, theo C22) -->
    <div v-else-if="currentStep === 2" class="wizard-panel" data-test="wizard-panel-2">
      <h3 class="wizard-panel-title">{{ t('cup_wiz_s2_title') }}</h3>
      <p class="wizard-desc">
        {{ t('cup_wiz_s2_desc_pre') }} <strong>{{ t('cup_wiz_s2_desc_private') }}</strong> {{ t('cup_wiz_s2_desc_mid') }}
        <strong>{{ t('cup_wiz_s2_desc_public') }}</strong> {{ t('cup_wiz_s2_desc_post') }}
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
          <div class="wizard-fix-title">{{ t('cup_wiz_fix_title') }}</div>
          <ol class="wizard-fix-list">
            <li v-for="(step, idx) in networkDiag.fixSteps" :key="idx">{{ step }}</li>
          </ol>
        </div>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">{{ t('cup_wiz_prev_1') }}</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-next-2"
          :disabled="!isStep2Done"
          @click="goNext"
        >
          {{ t('cup_wiz_next_3') }}
        </button>
      </div>
    </div>

    <!-- BƯỚC 3: Ghép đôi (mã 6 số và QR) -->
    <div v-else-if="currentStep === 3" class="wizard-panel" data-test="wizard-panel-3">
      <h3 class="wizard-panel-title">{{ t('cup_wiz_s3_title') }}</h3>
      <p class="wizard-desc">
        {{ t('cup_wiz_s3_desc') }}
      </p>

      <div v-if="actionError" class="wizard-alert is-error" role="alert" data-test="wizard-pair-error">
        <strong>{{ t('cup_wiz_pair_err_label') }}</strong> {{ actionError }}
        <p class="wizard-fix-hint">
          {{ t('cup_wiz_pair_err_hint') }}
        </p>
      </div>

      <div v-if="ticketExpiredNotice" class="wizard-alert is-warning" data-test="wizard-ticket-expired">
        ⚠️ {{ t('cup_wiz_ticket_expired_pre') }} <strong>{{ t('cup_wiz_ticket_expired_btn') }}</strong> {{ t('cup_wiz_ticket_expired_post') }}
      </div>

      <div v-if="isPaired" class="wizard-alert is-ok" data-test="wizard-step3-paired">
        ✅ {{ t('cup_wiz_paired_prefix') }}
        <strong>{{ status?.activeDeviceName || status?.pairedDevices[0]?.deviceName || t('cup_wiz_default_device') }}</strong>.
      </div>

      <div v-if="!ticket" class="wizard-pair-controls">
        <label class="wizard-host-field">
          <span>{{ t('cup_wiz_host_label') }}</span>
          <input
            v-model="hostInput"
            type="text"
            class="input"
            data-test="wizard-host-input"
            :placeholder="t('cup_wiz_host_ph')"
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
          {{ busyAction === 'pair_start' ? t('cup_wiz_pair_creating') : t('cup_wiz_pair_start') }}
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
            :aria-label="t('cup_wiz_qr_aria')"
          >
            <rect width="100%" height="100%" fill="#ffffff" />
            <path :d="qrRender.path" fill="#0f172a" />
          </svg>
        </div>
        <div class="wizard-ticket-info">
          <div class="wizard-code-caption">{{ t('cup_wiz_code_caption', { countdown: countdownText }) }}</div>
          <div class="wizard-code-display mono" data-test="wizard-pair-code">{{ ticket.code }}</div>
          <p class="wizard-desc">
            {{ t('cup_wiz_code_hint_pre') }} <strong>{{ t('cup_wiz_refresh') }}</strong>{{ t('cup_wiz_code_hint_post') }}
          </p>
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            data-test="wizard-pair-cancel"
            :disabled="busyAction === 'pair_cancel'"
            @click="emit('pair-cancel')"
          >
            {{ t('cup_wiz_pair_cancel') }}
          </button>
        </div>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">{{ t('cup_wiz_prev_2') }}</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-next-3"
          :disabled="!isPaired"
          @click="goNext"
        >
          {{ t('cup_wiz_next_4') }}
        </button>
      </div>
    </div>

    <!-- BƯỚC 4: Thử loa và mic ("Nói thử 'Hey Lyra'") -->
    <div v-else-if="currentStep === 4" class="wizard-panel" data-test="wizard-panel-4">
      <h3 class="wizard-panel-title">{{ t('cup_wiz_s4_title') }}</h3>
      <p class="wizard-desc">
        {{ t('cup_wiz_s4_desc') }}
      </p>

      <div v-if="!status?.connected" class="wizard-alert is-warning" data-test="wizard-cup-offline">
        ⚠️ {{ t('cup_wiz_offline_pre') }} <strong>{{ t('cup_wiz_refresh') }}</strong>{{ t('cup_wiz_offline_post') }}
      </div>

      <div class="wizard-audio-grid">
        <div class="wizard-audio-card">
          <div class="wizard-audio-title">{{ t('cup_wiz_speaker_title') }}</div>
          <p class="wizard-desc">{{ t('cup_wiz_speaker_desc') }}</p>
          <button
            type="button"
            class="btn btn-secondary"
            data-test="wizard-test-speaker"
            :disabled="speakerState === 'testing'"
            @click="testCupSpeaker"
          >
            {{ speakerState === 'testing' ? t('cup_wiz_speaker_testing') : t('cup_wiz_speaker_btn') }}
          </button>
          <div v-if="speakerState === 'ok'" class="wizard-alert is-ok" data-test="wizard-speaker-ok">
            ✅ {{ t('cup_wiz_speaker_ok') }}
          </div>
          <div v-else-if="speakerState === 'error'" class="wizard-alert is-error" role="alert" data-test="wizard-speaker-error">
            <strong>{{ t('cup_wiz_speaker_err_label') }}</strong> {{ speakerError }}
            <ol class="wizard-fix-list">
              <li>{{ t('cup_wiz_speaker_err_li1') }}</li>
              <li>{{ t('cup_wiz_speaker_err_li2') }}</li>
            </ol>
          </div>
        </div>

        <div class="wizard-audio-card">
          <div class="wizard-audio-title">{{ t('cup_wiz_mic_title') }}</div>
          <p class="wizard-desc">
            {{ t('cup_wiz_mic_desc_pre') }} <strong>“Hey Lyra”</strong>{{ t('cup_wiz_mic_desc_post') }}
          </p>
          <div class="wizard-inline-actions">
            <button
              type="button"
              class="btn btn-secondary"
              data-test="wizard-test-mic"
              @click="checkCupMicAndWake"
            >
              {{ t('cup_wiz_mic_check_btn') }}
            </button>
            <button
              type="button"
              class="btn btn-secondary"
              data-test="wizard-mic-trouble"
              @click="markMicIssue"
            >
              {{ t('cup_wiz_mic_trouble_btn') }}
            </button>
          </div>
          <div v-if="micState === 'ok'" class="wizard-alert is-ok" data-test="wizard-mic-ok">
            ✅ {{ t('cup_wiz_mic_ok') }}
            <label class="wizard-confirm-wake">
              <input
                v-model="wakeConfirmed"
                type="checkbox"
                data-test="wizard-wake-confirm"
              />
              {{ t('cup_wiz_wake_confirm') }}
            </label>
          </div>
          <div v-else-if="micState === 'error'" class="wizard-alert is-error" role="alert" data-test="wizard-mic-error">
            <strong>{{ t('cup_wiz_mic_err_label') }}</strong> {{ micError }}
            <ol class="wizard-fix-list">
              <li>{{ t('cup_wiz_mic_err_li1') }}</li>
              <li>{{ t('cup_wiz_mic_err_li2_pre') }} <code>deploy/cup/check-pi-audio.sh</code> {{ t('cup_wiz_mic_err_li2_post') }}</li>
              <li>{{ t('cup_wiz_mic_err_li3') }}</li>
            </ol>
          </div>
        </div>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">{{ t('cup_wiz_prev_3') }}</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-next-4"
          :disabled="!isStep4Done"
          @click="goNext"
        >
          {{ t('cup_wiz_next_5') }}
        </button>
      </div>
    </div>

    <!-- BƯỚC 5: Xong -->
    <div v-else class="wizard-panel" data-test="wizard-panel-5">
      <h3 class="wizard-panel-title">{{ t('cup_wiz_s5_title') }}</h3>
      <div class="wizard-alert is-ok" data-test="wizard-step5-done">
        <strong>{{ t('cup_wiz_s5_done_title') }}</strong>
        <ul class="wizard-summary-list">
          <li><strong>{{ t('cup_wiz_s5_lan_label') }}</strong> <code>{{ status?.bindAddr || '—' }}</code></li>
          <li><strong>{{ t('cup_wiz_s5_device_label') }}</strong> {{ status?.activeDeviceName || status?.pairedDevices[0]?.deviceName || t('cup_wiz_default_device') }}</li>
          <li><strong>{{ t('cup_wiz_s5_audio_label') }}</strong> {{ isStep4Done ? t('cup_wiz_s5_audio_ok') : t('cup_wiz_s5_audio_pending') }}</li>
        </ul>
      </div>

      <div class="wizard-actions">
        <button type="button" class="btn btn-secondary" @click="goPrev">{{ t('cup_wiz_prev_4') }}</button>
        <button
          type="button"
          class="btn btn-primary"
          data-test="wizard-finish"
          @click="emit('complete')"
        >
          {{ t('cup_wiz_finish') }}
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
