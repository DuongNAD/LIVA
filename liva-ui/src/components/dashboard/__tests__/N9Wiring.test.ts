import { describe, it, expect, vi, beforeEach } from 'vitest';
import { mount } from '@vue/test-utils';
import { ref } from 'vue';

const gw = {
  userProfile: ref({ language: 'vi-VN' }),
  isConnected: ref(true),
  configData: ref({ voice: {} }),
  voiceProfiles: ref([]),
  voiceStatus: ref({}),
  vieneuVoices: ref([]),
  vieneuCurrent: ref<string | null>(null),
  vieneuEnabled: ref(false),
  vieneuNotice: ref(''),
  skillsList: ref([
    {
      name: 'read_markdown',
      category: 'docs',
      description: 'Read markdown',
      enabled: true,
      policy: 'auto',
      default_policy: 'auto',
      is_exception: false,
      action_kind: 'read',
    },
  ]),
  sendMsg: vi.fn(),
  onSkillCheckResult: vi.fn(),
  offSkillCheckResult: vi.fn(),
  onAllSkillsCheckComplete: vi.fn(),
  offAllSkillsCheckComplete: vi.fn(),
};
vi.mock('../../../composables/useGateway', () => ({ useGateway: () => gw }));

import UnderDevelopmentView from '../UnderDevelopmentView.vue';
import VoiceManagementView from '../VoiceManagementView.vue';
import SkillsView from '../SkillsView.vue';

const commandsSent = () => gw.sendMsg.mock.calls.map((c) => c[0] as string);

describe('N9: màn dashboard không còn giả lập', () => {
  beforeEach(() => {
    gw.sendMsg.mockClear();
  });

  it('màn giữ chỗ chỉ có tên màn và dòng "Đang phát triển", không có số liệu', () => {
    const w = mount(UnderDevelopmentView, { props: { titleKey: 'nav_bi' } });
    expect(w.get('[data-testid="under-development"]').text()).toContain('Đang phát triển');
    expect(w.text()).toContain('Phân tích BI');
    expect(w.text()).not.toMatch(/\d/);
    expect(w.findAll('button')).toHaveLength(0);
  });

  it('giọng: không còn nút huấn luyện và không gửi lệnh huấn luyện', async () => {
    const w = mount(VoiceManagementView);
    expect(w.find('[data-testid="training-unavailable"]').exists()).toBe(true);
    const labels = w.findAll('button').map((b) => b.text());
    expect(labels.some((l) => l.includes('Start training') || l.includes('Stop training'))).toBe(false);
    expect(commandsSent()).not.toContain('start_voice_training');
    expect(commandsSent()).not.toContain('stop_voice_training');
  });

  it('giọng: nút Lưu voice và Refresh vẫn gửi đúng lệnh lõi', async () => {
    const w = mount(VoiceManagementView);
    const byLabel = (l: string) => w.findAll('button').find((b) => b.text().includes(l));
    await byLabel('Lưu voice')!.trigger('click');
    expect(commandsSent()).toContain('update_config');
    gw.sendMsg.mockClear();
    await (byLabel('Tải lại hồ sơ') ?? byLabel('Refresh profiles'))!.trigger('click');
    expect(commandsSent()).toEqual(['get_voice_profiles', 'get_voice_status']);
  });

  it('skill: không còn nút kiểm tra; nút chính sách vẫn gửi toggle_skill', async () => {
    const w = mount(SkillsView);
    expect(w.find('.btn-check-skill').exists()).toBe(false);
    expect(w.text()).not.toContain('Kiểm tra tất cả');
    expect(w.text()).not.toContain('Check All');
    await w.get('[data-testid="policy-ask-read_markdown"]').trigger('click');
    expect(gw.sendMsg).toHaveBeenCalledWith('toggle_skill', {
      name: 'read_markdown',
      policy: 'ask',
      enabled: true,
    });
  });
});
