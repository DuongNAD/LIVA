<script setup lang="ts">
/**
 * ReportsView.vue — Sổ báo cáo của Lyra
 * =======================================
 * Danh sách báo cáo mới nhất trước, lọc chưa đọc, mở nội dung đầy đủ
 * (mở là đánh dấu đã đọc), đánh dấu tất cả đã đọc.
 */
import { ref, computed, onMounted } from 'vue';
import { useI18n } from '../../composables/useI18n';
import { useReports, type ReportItem, type ReportLevel } from './reports/useReports';

const { t } = useI18n();
const { reports, loading, error, actionError, unreadOnly, unreadCount, load, markRead, markAllRead, setUnreadOnly } = useReports();

const selectedId = ref<number | null>(null);
const selected = computed<ReportItem | null>(
  () => reports.value.find((r) => r.id === selectedId.value) ?? null,
);

const LEVEL_ICON: Record<ReportLevel, string> = { info: 'ℹ️', important: '⚠️', urgent: '🚨' };
const levelOf = (r: ReportItem): ReportLevel => (r.level in LEVEL_ICON ? r.level : 'info');

const relativeTime = (ms: number): string => {
  const diffMin = Math.floor((Date.now() - ms) / 60000);
  if (diffMin < 1) return t('rep_just_now');
  if (diffMin < 60) return t('rep_min_ago', { n: diffMin });
  const h = Math.floor(diffMin / 60);
  if (h < 24) return t('rep_hour_ago', { n: h });
  return t('rep_day_ago', { n: Math.floor(h / 24) });
};

const open = async (r: ReportItem) => {
  selectedId.value = r.id;
  if (r.readAt == null) await markRead(r.id);
};

const onToggleUnread = (e: Event) => {
  void setUnreadOnly((e.target as HTMLInputElement).checked);
};

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="reports-view animate-fadeIn">
    <div class="page-header header-row">
      <div>
        <h1 class="section-title">📋 {{ t('rep_title') }}</h1>
        <p class="page-desc">{{ t('rep_desc') }}</p>
      </div>
      <div class="header-actions">
        <label class="unread-filter">
          <input type="checkbox" data-test="unread-filter" :checked="unreadOnly" @change="onToggleUnread" />
          {{ t('rep_unread_only') }}
        </label>
        <button class="btn btn-secondary btn-sm" data-test="refresh" @click="load">{{ t('rep_refresh') }}</button>
        <button
          class="btn btn-primary btn-sm"
          data-test="mark-all"
          :disabled="unreadCount === 0"
          @click="markAllRead"
        >{{ t('rep_mark_all') }}</button>
      </div>
    </div>

    <div v-if="actionError" class="state state-error" data-test="action-error" role="alert">
      <p>{{ t('rep_error', { error: actionError }) }}</p>
    </div>

    <div v-if="error" class="state state-error" data-test="error" role="alert">
      <p>{{ t('rep_error', { error }) }}</p>
      <button class="btn btn-secondary btn-sm" data-test="retry" @click="load">{{ t('rep_retry') }}</button>
    </div>

    <div v-else-if="loading && reports.length === 0" class="state" data-test="loading">
      {{ t('rep_loading') }}
    </div>

    <div v-else-if="reports.length === 0" class="state" data-test="empty">
      {{ unreadOnly ? t('rep_empty_unread') : t('rep_empty') }}
    </div>

    <div v-else class="reports-body">
      <ul class="report-list">
        <li
          v-for="r in reports"
          :key="r.id"
          :class="['report-item', `level-${levelOf(r)}`, { unread: r.readAt == null, active: r.id === selectedId }]"
          data-test="report-item"
          @click="open(r)"
        >
          <span class="level-badge" :title="t(`rep_level_${levelOf(r)}`)">
            {{ LEVEL_ICON[levelOf(r)] }} {{ t(`rep_level_${levelOf(r)}`) }}
          </span>
          <span class="report-title">
            <span v-if="r.readAt == null" class="unread-dot" :title="t('rep_unread')"></span>
            {{ r.title }}
          </span>
          <span class="report-meta">
            {{ relativeTime(r.createdAt) }} · {{ t('rep_source', { source: r.source }) }}
            <span v-if="r.pushedAt != null" class="pushed" data-test="pushed">· {{ t('rep_pushed') }}</span>
          </span>
        </li>
      </ul>

      <section class="report-detail" data-test="detail">
        <template v-if="selected">
          <h2>{{ selected.title }}</h2>
          <p class="report-meta">
            {{ t(`rep_level_${levelOf(selected)}`) }} · {{ relativeTime(selected.createdAt) }} ·
            {{ t('rep_source', { source: selected.source }) }}
            <span v-if="selected.pushedAt != null"> · {{ t('rep_pushed') }}</span>
          </p>
          <p v-if="selected.locked" class="locked">{{ t('rep_locked') }}</p>
          <pre v-else class="report-body">{{ selected.body ?? t('rep_no_body') }}</pre>
        </template>
        <p v-else class="state">{{ t('rep_select_hint') }}</p>
      </section>
    </div>
  </div>
</template>

<style scoped>
.reports-view { padding: var(--space-lg); overflow-y: auto; height: 100%; }
.header-row { display: flex; justify-content: space-between; align-items: flex-start; gap: var(--space-md); margin-bottom: var(--space-md); }
.page-desc { color: var(--text-secondary); font-size: 13px; margin-top: 4px; }
.header-actions { display: flex; gap: var(--space-sm); align-items: center; flex-shrink: 0; }
.unread-filter { display: flex; gap: 6px; align-items: center; font-size: 12px; color: var(--text-secondary); }
.btn-sm { padding: 6px 12px; font-size: 12px; }
.state { padding: var(--space-lg); text-align: center; color: var(--text-muted); font-size: 13px; }
.state-error { color: #ff8888; }
.reports-body { display: grid; grid-template-columns: minmax(260px, 2fr) 3fr; gap: var(--space-md); }
.report-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
.report-item {
  display: flex; flex-direction: column; gap: 2px; padding: 10px 12px; cursor: pointer;
  border: 1px solid var(--border-default); border-radius: var(--radius-md); background: var(--bg-primary);
}
.report-item.active { border-color: var(--accent-start); }
.report-item.unread .report-title { font-weight: 700; color: var(--text-primary); }
.report-item.level-important { border-left: 3px solid #e0a030; }
.report-item.level-urgent { border-left: 4px solid #ff5555; background: rgba(255, 85, 85, 0.08); }
.level-badge { font-size: 11px; color: var(--text-secondary); }
.level-urgent .level-badge { color: #ff5555; font-weight: 700; }
.report-title { font-size: 13px; color: var(--text-secondary); }
.unread-dot { display: inline-block; width: 8px; height: 8px; margin-right: 6px; border-radius: 50%; background: var(--accent-start); }
.report-meta { font-size: 11px; color: var(--text-muted); }
.pushed { color: var(--accent-start); }
.report-detail { padding: var(--space-md); border: 1px solid var(--border-default); border-radius: var(--radius-md); background: var(--bg-primary); }
.report-body { white-space: pre-wrap; word-break: break-word; font-family: inherit; font-size: 13px; color: var(--text-primary); }
.locked { color: #e0a030; font-size: 13px; }
</style>
