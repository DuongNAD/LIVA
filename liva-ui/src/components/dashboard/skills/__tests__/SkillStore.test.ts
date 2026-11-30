import { describe, it, expect, vi, beforeEach } from 'vitest';
import { mount, flushPromises } from '@vue/test-utils';
import { KeepAlive, defineComponent, h, ref } from 'vue';
import SkillsView from '../../SkillsView.vue';

const invokeMock = vi.fn();
vi.mock('../../../../platform', () => ({
  detectPlatform: () => ({ platformName: 'web', invokeBackend: (...args: unknown[]) => invokeMock(...args) }),
}));

const gw = {
  userProfile: ref({ language: 'vi-VN' }),
  isConnected: ref(true),
  skillsList: ref([]),
  sendMsg: vi.fn(),
  onSkillCheckResult: vi.fn(),
  offSkillCheckResult: vi.fn(),
  onAllSkillsCheckComplete: vi.fn(),
  offAllSkillsCheckComplete: vi.fn(),
};
vi.mock('../../../../composables/useGateway', () => ({ useGateway: () => gw }));

// DashboardApp bọc màn trong KeepAlive nên onActivated mới chạy.
const Host = defineComponent({ render: () => h(KeepAlive, null, { default: () => h(SkillsView) }) });

const storeCalls = () =>
  invokeMock.mock.calls.filter((c) => (c[1] as { command: string }).command === 'skills:list');

describe('SkillsView: kho kỹ năng từ skills:list', () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it('hiển thị danh sách trả về từ skills:list', async () => {
    invokeMock.mockResolvedValue({
      count: 2,
      skills: [
        { skillId: 'a1', name: 'Tóm tắt', description: 'Tóm tắt văn bản', dirPath: '/s/a', currentVersionId: 1, updatedAt: 10 },
        { skillId: 'b2', name: 'Dịch', description: 'Dịch thuật', dirPath: '/s/b', currentVersionId: 2, updatedAt: 20 },
      ],
    });
    const w = mount(Host);
    await flushPromises();

    expect(storeCalls()).toHaveLength(1);
    const items = w.findAll('[data-test="store-item"]');
    expect(items).toHaveLength(2);
    expect(items[0].text()).toContain('Tóm tắt');
    expect(items[1].text()).toContain('Dịch thuật');
    expect(w.find('[data-test="store-empty"]').exists()).toBe(false);
    expect(w.find('[data-test="store-error"]').exists()).toBe(false);
  });

  it('kho trống: hiện trạng thái rỗng, không có mục nào', async () => {
    invokeMock.mockResolvedValue({ count: 0, skills: [] });
    const w = mount(Host);
    await flushPromises();

    expect(w.find('[data-test="store-empty"]').exists()).toBe(true);
    expect(w.findAll('[data-test="store-item"]')).toHaveLength(0);
  });

  it('lõi từ chối hoặc lỗi: hiện lỗi và cho thử lại', async () => {
    invokeMock.mockRejectedValueOnce(new Error('Không có quyền skills:list'));
    const w = mount(Host);
    await flushPromises();

    const err = w.get('[data-test="store-error"]');
    expect(err.text()).toContain('Không có quyền skills:list');
    expect(w.find('[data-test="store-empty"]').exists()).toBe(false);

    invokeMock.mockResolvedValueOnce({ count: 1, skills: [{ skillId: 'c3', name: 'Ghi chú', description: 'd', dirPath: '/s/c', currentVersionId: 1, updatedAt: 1 }] });
    await err.get('button').trigger('click');
    await flushPromises();
    expect(w.findAll('[data-test="store-item"]')).toHaveLength(1);
    expect(w.find('[data-test="store-error"]').exists()).toBe(false);
  });
});
