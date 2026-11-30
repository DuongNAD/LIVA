/**
 * useSkillStore.ts — gọi `skills:list` của lõi (kho skill SQLite).
 *
 * `useGateway().sendMsg` là bắn-và-quên, không trả kết quả lẫn lỗi quyền cho nơi gọi,
 * nên gọi `native_ipc_call` qua `platform.invokeBackend` (cùng mẫu `useReports`).
 */
import { ref } from 'vue';
import { detectPlatform } from '../../../platform';
import type { IPlatformAdapter } from '../../../platform/IPlatformAdapter';

/** Tên trường đúng như `skills:list` trong `liva-native-core/src/commands/skill_store.rs`. */
export interface StoredSkill {
  skillId: string;
  name: string;
  description: string;
  dirPath: string;
  currentVersionId: string | number | null;
  updatedAt: number | string | null;
}

let platformInstance: IPlatformAdapter | null = null;
const ipc = (command: string, payload: Record<string, unknown>): Promise<unknown> => {
  platformInstance ??= detectPlatform();
  return platformInstance.invokeBackend('native_ipc_call', { command, payload });
};

export function useSkillStore() {
  const storeSkills = ref<StoredSkill[]>([]);
  const loading = ref(false);
  const error = ref<string | null>(null);
  let loadSeq = 0;

  const load = async (): Promise<void> => {
    const seq = ++loadSeq;
    loading.value = true;
    error.value = null;
    try {
      const res = (await ipc('skills:list', {})) as { skills?: StoredSkill[] } | null;
      if (seq !== loadSeq) return;
      storeSkills.value = Array.isArray(res?.skills) ? res.skills : [];
    } catch (e) {
      if (seq !== loadSeq) return;
      error.value = e instanceof Error ? e.message : String(e);
      storeSkills.value = [];
    } finally {
      if (seq === loadSeq) loading.value = false;
    }
  };

  return { storeSkills, loading, error, load };
}
