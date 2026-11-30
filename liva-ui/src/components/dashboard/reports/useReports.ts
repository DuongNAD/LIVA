/**
 * useReports.ts — gọi `reports:list` / `reports:mark_read` của lõi.
 *
 * `useGateway().sendMsg` là bắn-và-quên (không trả kết quả cho nơi gọi), còn
 * màn báo cáo cần cả kết quả lẫn lỗi quyền, nên gọi `native_ipc_call` qua
 * `platform.invokeBackend` (Tauri hoặc mock khi chạy ngoài Tauri).
 */
import { ref, computed } from 'vue';
import { detectPlatform } from '../../../platform';
import type { IPlatformAdapter } from '../../../platform/IPlatformAdapter';

export type ReportLevel = 'info' | 'important' | 'urgent';

export interface ReportItem {
  id: number;
  createdAt: number;
  kind: string;
  level: ReportLevel;
  title: string;
  body: string | null;
  locked: boolean;
  source: string;
  readAt: number | null;
  pushedAt: number | null;
}

const LIST_LIMIT = 200;

let platformInstance: IPlatformAdapter | null = null;
const ipc = (command: string, payload: Record<string, unknown>): Promise<unknown> => {
  platformInstance ??= detectPlatform();
  return platformInstance.invokeBackend('native_ipc_call', { command, payload });
};

export function useReports() {
  const reports = ref<ReportItem[]>([]);
  const loading = ref(false);
  const error = ref<string | null>(null);
  const actionError = ref<string | null>(null);
  const unreadOnly = ref(false);
  let loadSeq = 0;

  const unreadCount = computed(() => reports.value.filter((r) => r.readAt == null).length);

  const errorText = (e: unknown): string => (e instanceof Error ? e.message : String(e));

  const load = async (): Promise<void> => {
    const seq = ++loadSeq;
    loading.value = true;
    error.value = null;
    actionError.value = null;
    try {
      const res = (await ipc('reports:list', {
        limit: LIST_LIMIT,
        unread_only: unreadOnly.value,
      })) as { reports?: ReportItem[] } | null;
      if (seq !== loadSeq) return;
      reports.value = Array.isArray(res?.reports) ? res.reports : [];
    } catch (e) {
      if (seq !== loadSeq) return;
      error.value = errorText(e);
      reports.value = [];
    } finally {
      if (seq === loadSeq) loading.value = false;
    }
  };

  const markRead = async (id: number): Promise<void> => {
    actionError.value = null;
    try {
      await ipc('reports:mark_read', { id });
      const now = Date.now();
      reports.value = reports.value.map((r) => (r.id === id && r.readAt == null ? { ...r, readAt: now } : r));
    } catch (e) {
      actionError.value = errorText(e);
    }
  };

  const markAllRead = async (): Promise<void> => {
    actionError.value = null;
    try {
      await ipc('reports:mark_read', { all: true });
      const now = Date.now();
      reports.value = reports.value.map((r) => (r.readAt == null ? { ...r, readAt: now } : r));
    } catch (e) {
      actionError.value = errorText(e);
    }
  };

  const setUnreadOnly = async (value: boolean): Promise<void> => {
    unreadOnly.value = value;
    await load();
  };

  return {
    reports, loading, error, actionError, unreadOnly, unreadCount,
    load, markRead, markAllRead, setUnreadOnly,
  };
}
