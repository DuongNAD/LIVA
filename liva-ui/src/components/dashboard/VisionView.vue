<script setup lang="ts">
/**
 * VisionView.vue — "Nhìn màn hình"
 * ================================
 * Bấm để LIVA (lõi hợp nhất Qwen3-VL) chụp & mô tả màn hình qua `vision:ask`.
 * Khi đang chơi game, backend tự cắt ảnh nhỏ quanh con trỏ (Mouse-Guided) để
 * nhẹ máy. Yêu cầu core chạy bản RELEASE (vision tắt ở debug).
 */
import { ref } from 'vue';
import { useGateway } from '../../composables/useGateway';
import { useI18n } from '../../composables/useI18n';

const {
  askVision, visionAnswer, visionBusy, visionError, isConnected,
  watchActive, watchStarting, watchError, watchLastDiff, watchEvents,
  startScreenWatch, stopScreenWatch,
} = useGateway();
const { t } = useI18n();
const question = ref('');

const onAsk = () => {
  if (visionBusy.value) return;
  askVision(question.value);
};

const errorText = (code: string): string => {
  if (code === 'timeout') {
    return t('vis_err_timeout');
  }
  if (code === 'not_connected') return t('vis_err_not_connected');
  // K35 (BL-20): dịch sang hướng dẫn cho người dùng bản cài, không đưa lệnh cargo/JSON nội bộ.
  if (code.includes('requires a release build')) {
    return t('vis_err_release_only');
  }
  if (code.includes('mmproj')) {
    return t('vis_err_missing_mmproj');
  }
  return code;
};
</script>

<template>
  <div class="vision-view">
    <header class="vision-header">
      <h2>{{ t('vis_title') }}</h2>
      <p class="vision-sub">
        {{ t('vis_sub') }}
      </p>
    </header>

    <div class="vision-controls">
      <textarea
        v-model="question"
        class="vision-input"
        rows="2"
        :placeholder="t('vis_input_ph')"
        :disabled="visionBusy"
        @keydown.enter.exact.prevent="onAsk"
      ></textarea>
      <button class="vision-btn" :disabled="visionBusy || !isConnected" @click="onAsk">
        <span v-if="visionBusy" class="spinner" aria-hidden="true"></span>
        <span>{{ visionBusy ? t('vis_btn_busy') : t('vis_btn_ask') }}</span>
      </button>
    </div>

    <div v-if="visionError" class="vision-error">{{ errorText(visionError) }}</div>

    <div v-if="visionAnswer" class="vision-answer">
      <div class="vision-answer-label">{{ t('vis_answer_label') }}</div>
      <p>{{ visionAnswer }}</p>
    </div>
    <div v-else-if="!visionBusy && !visionError" class="vision-hint">
      {{ t('vis_hint_prefix') }} <em>{{ t('vis_hint_voice_cmd') }}</em>
    </div>

    <!-- Canh chừng màn hình: diff vùng mỗi 3 giây, KHÔNG gọi model — chỉ so
         điểm ảnh, nên nhẹ hơn "Nhìn màn hình" rất nhiều. -->
    <section class="watch-card">
      <div class="watch-head">
        <div>
          <h3>{{ t('vis_watch_title') }}</h3>
          <p class="watch-sub">
            {{ t('vis_watch_sub') }}
          </p>
        </div>
        <button
          class="vision-btn watch-toggle"
          :class="{ active: watchActive }"
          :disabled="watchStarting || !isConnected"
          @click="watchActive ? stopScreenWatch() : startScreenWatch()"
        >
          <span v-if="watchStarting" class="spinner" aria-hidden="true"></span>
          <span>{{ watchStarting ? t('vis_watch_starting') : watchActive ? t('vis_watch_stop') : t('vis_watch_start') }}</span>
        </button>
      </div>

      <div v-if="watchError" class="vision-error">{{ watchError }}</div>

      <div v-if="watchActive" class="watch-status">
        <span class="watch-dot" aria-hidden="true"></span>
        {{ t('vis_watch_active', { pct: (watchLastDiff * 100).toFixed(1) }) }}
      </div>

      <ul v-if="watchEvents.length" class="watch-events">
        <li v-for="(ev, i) in watchEvents" :key="`${ev.time}-${i}`">
          <span class="watch-time">{{ ev.time }}</span>
          <span>{{ t('vis_watch_event', { pct: (ev.difference * 100).toFixed(1) }) }}</span>
        </li>
      </ul>
      <p v-else-if="watchActive" class="vision-hint">{{ t('vis_watch_empty') }}</p>
    </section>
  </div>
</template>

<style scoped>
.vision-view {
  height: 100%;
  overflow-y: auto;
  padding: 28px 32px;
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.vision-header h2 {
  margin: 0 0 6px;
  font-size: 20px;
  font-weight: 700;
  color: var(--text-primary);
}

.vision-sub {
  margin: 0;
  max-width: 64ch;
  color: var(--text-secondary);
  font-size: 13px;
  line-height: 1.55;
}

.vision-controls {
  display: flex;
  gap: 12px;
  align-items: stretch;
}

.vision-input {
  flex: 1;
  resize: vertical;
  min-height: 46px;
  padding: 12px 14px;
  border: 1px solid var(--border-default);
  border-radius: var(--radius-md);
  background: var(--bg-primary);
  color: var(--text-primary);
  font: inherit;
  font-size: 14px;
  outline: none;
  transition: border-color var(--transition-fast);
}

.vision-input:focus {
  border-color: #818cf8;
}

.vision-btn {
  flex-shrink: 0;
  align-self: flex-start;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 12px 20px;
  border: none;
  border-radius: var(--radius-md);
  background: linear-gradient(135deg, var(--accent-start, #a855f7), var(--accent-end, #6366f1));
  color: #fff;
  font-weight: 600;
  font-size: 14px;
  cursor: pointer;
  transition: opacity var(--transition-fast), transform var(--transition-fast);
}

.vision-btn:hover:not(:disabled) {
  transform: translateY(-1px);
}

.vision-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.spinner {
  width: 14px;
  height: 14px;
  border: 2px solid rgba(255, 255, 255, 0.4);
  border-top-color: #fff;
  border-radius: 50%;
  animation: vspin 0.7s linear infinite;
}

@keyframes vspin {
  to { transform: rotate(360deg); }
}

.vision-error {
  padding: 12px 14px;
  border: 1px solid rgba(224, 107, 107, 0.4);
  background: rgba(224, 107, 107, 0.08);
  border-radius: var(--radius-md);
  color: #e06b6b;
  font-size: 13px;
}

.vision-answer {
  padding: 16px 18px;
  border: 1px solid var(--border-default);
  border-radius: var(--radius-md);
  background: var(--bg-primary);
}

.vision-answer-label {
  font-size: 11px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #818cf8;
  font-weight: 600;
  margin-bottom: 8px;
}

.vision-answer p {
  margin: 0;
  color: var(--text-primary);
  font-size: 15px;
  line-height: 1.6;
  white-space: pre-wrap;
}

.vision-hint {
  color: var(--text-muted, var(--text-secondary));
  font-size: 13px;
  line-height: 1.55;
  max-width: 64ch;
}

.vision-hint em {
  color: var(--text-secondary);
}

/* ── Canh chừng màn hình ── */
.watch-card {
  border: 1px solid var(--border-color, rgba(128, 128, 128, 0.25));
  border-radius: 12px;
  padding: 18px 20px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.watch-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

.watch-head h3 {
  margin: 0 0 4px;
  font-size: 15px;
}

.watch-sub {
  margin: 0;
  color: var(--text-secondary);
  font-size: 12.5px;
  line-height: 1.5;
  max-width: 52ch;
}

.watch-toggle.active {
  background: var(--danger, #b4453a);
}

.watch-status {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--text-secondary);
}

.watch-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--success, #3d8f4d);
  animation: watchPulse 1.6s ease-in-out infinite;
}

@keyframes watchPulse {
  50% { opacity: 0.35; }
}

@media (prefers-reduced-motion: reduce) {
  .watch-dot { animation: none; }
}

.watch-events {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  max-height: 220px;
  overflow-y: auto;
}

.watch-events li {
  display: flex;
  gap: 10px;
  align-items: baseline;
}

.watch-time {
  font-variant-numeric: tabular-nums;
  color: var(--text-secondary);
  font-size: 12px;
}
</style>
