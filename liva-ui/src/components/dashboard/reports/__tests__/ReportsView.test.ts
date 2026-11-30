import { describe, it, expect, vi, beforeEach } from 'vitest';
import { mount, flushPromises } from '@vue/test-utils';
import { ref } from 'vue';
import ReportsView from '../../ReportsView.vue';

const invokeMock = vi.fn();
vi.mock('../../../../platform', () => ({
  detectPlatform: () => ({ platformName: 'web', invokeBackend: (...args: unknown[]) => invokeMock(...args) }),
}));

vi.mock('../../../../composables/useGateway', () => ({
  useGateway: () => ({ userProfile: ref({ language: 'vi-VN' }) }),
}));

const NOW = Date.now();
const sample = [
  { id: 3, createdAt: NOW - 30_000, kind: 'alert', level: 'urgent', title: 'Ổ đĩa sắp đầy', body: 'Còn 2% dung lượng', locked: false, source: 'system', readAt: null, pushedAt: NOW - 10_000 },
  { id: 2, createdAt: NOW - 2 * 3600_000, kind: 'digest', level: 'important', title: 'Tóm tắt buổi sáng', body: 'Nội dung tóm tắt', locked: false, source: 'scheduler', readAt: null, pushedAt: null },
  { id: 1, createdAt: NOW - 3 * 86400_000, kind: 'note', level: 'info', title: 'Ghi chú cũ', body: 'Đã đọc rồi', locked: false, source: 'lyra', readAt: NOW - 1000, pushedAt: null },
];

const callsOf = (command: string) =>
  invokeMock.mock.calls.filter((c) => (c[1] as { command: string }).command === command);

function setup(listImpl?: (payload: Record<string, unknown>) => unknown) {
  invokeMock.mockImplementation(async (_cmd: string, args: { command: string; payload: Record<string, unknown> }) => {
    if (args.command === 'reports:list') {
      if (listImpl) return listImpl(args.payload);
      const unreadOnly = args.payload.unread_only === true;
      return { reports: unreadOnly ? sample.filter((r) => r.readAt == null) : sample };
    }
    return { updated: 1 };
  });
}

describe('ReportsView.vue', () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it('hiển thị danh sách báo cáo từ reports:list, kèm mức, nguồn, thời gian và nhãn Telegram', async () => {
    setup();
    const wrapper = mount(ReportsView);
    await flushPromises();

    expect(callsOf('reports:list')[0][1]).toMatchObject({ payload: { unread_only: false } });
    const items = wrapper.findAll('[data-test="report-item"]');
    expect(items).toHaveLength(3);
    expect(items[0].text()).toContain('Ổ đĩa sắp đầy');
    expect(items[0].text()).toContain('Khẩn cấp');
    expect(items[0].text()).toContain('vừa xong');
    expect(items[0].text()).toContain('Nguồn: system');
    expect(items[1].text()).toContain('2 giờ trước');
    expect(items[2].text()).toContain('3 ngày trước');
    expect(wrapper.findAll('[data-test="pushed"]')).toHaveLength(1);
    expect(items[0].classes()).toContain('level-urgent');
  });

  it('lọc chưa đọc gửi unread_only: true và chỉ hiện mục chưa đọc', async () => {
    setup();
    const wrapper = mount(ReportsView);
    await flushPromises();

    await wrapper.find('[data-test="unread-filter"]').setValue(true);
    await flushPromises();

    const last = callsOf('reports:list').at(-1)!;
    expect(last[1]).toMatchObject({ payload: { unread_only: true } });
    expect(wrapper.findAll('[data-test="report-item"]')).toHaveLength(2);
  });

  it('bấm một mục mở nội dung và gọi reports:mark_read đúng id', async () => {
    setup();
    const wrapper = mount(ReportsView);
    await flushPromises();

    await wrapper.findAll('[data-test="report-item"]')[1].trigger('click');
    await flushPromises();

    const marks = callsOf('reports:mark_read');
    expect(marks).toHaveLength(1);
    expect(marks[0][1]).toMatchObject({ payload: { id: 2 } });
    expect(wrapper.find('[data-test="detail"]').text()).toContain('Nội dung tóm tắt');
  });

  it('bấm mục đã đọc thì không gọi mark_read lại', async () => {
    setup();
    const wrapper = mount(ReportsView);
    await flushPromises();

    await wrapper.findAll('[data-test="report-item"]')[2].trigger('click');
    await flushPromises();

    expect(callsOf('reports:mark_read')).toHaveLength(0);
    expect(wrapper.find('[data-test="detail"]').text()).toContain('Đã đọc rồi');
  });

  it('nút đánh dấu tất cả gửi all: true', async () => {
    setup();
    const wrapper = mount(ReportsView);
    await flushPromises();

    await wrapper.find('[data-test="mark-all"]').trigger('click');
    await flushPromises();

    const marks = callsOf('reports:mark_read');
    expect(marks).toHaveLength(1);
    expect(marks[0][1]).toMatchObject({ payload: { all: true } });
    expect(wrapper.find('[data-test="mark-all"]').attributes('disabled')).toBeDefined();
  });

  it('hiện trạng thái rỗng khi chưa có báo cáo', async () => {
    setup(() => ({ reports: [] }));
    const wrapper = mount(ReportsView);
    await flushPromises();

    expect(wrapper.find('[data-test="empty"]').text()).toContain('Chưa có báo cáo nào.');
  });

  it('hiện trạng thái lỗi khi lõi trả lỗi quyền, và thử lại được', async () => {
    let fail = true;
    setup(() => {
      if (fail) throw new Error('Unauthorized: reports:list');
      return { reports: sample };
    });
    const wrapper = mount(ReportsView);
    await flushPromises();

    const err = wrapper.find('[data-test="error"]');
    expect(err.exists()).toBe(true);
    expect(err.text()).toContain('Unauthorized: reports:list');

    fail = false;
    await wrapper.find('[data-test="retry"]').trigger('click');
    await flushPromises();
    expect(wrapper.find('[data-test="error"]').exists()).toBe(false);
    expect(wrapper.findAll('[data-test="report-item"]')).toHaveLength(3);
  });

  it('lỗi của mark_read hiện banner riêng, vẫn giữ danh sách', async () => {
    invokeMock.mockImplementation(async (_cmd: string, args: { command: string }) => {
      if (args.command === 'reports:list') return { reports: sample };
      throw new Error('mark_read hỏng');
    });
    const wrapper = mount(ReportsView);
    await flushPromises();

    await wrapper.findAll('[data-test="report-item"]')[0].trigger('click');
    await flushPromises();

    expect(wrapper.find('[data-test="action-error"]').text()).toContain('mark_read hỏng');
    expect(wrapper.find('[data-test="error"]').exists()).toBe(false);
    expect(wrapper.findAll('[data-test="report-item"]')).toHaveLength(3);
  });

  it('bấm mục khi đang bật lọc chưa đọc vẫn gọi mark_read đúng id', async () => {
    setup();
    const wrapper = mount(ReportsView);
    await flushPromises();
    await wrapper.find('[data-test="unread-filter"]').setValue(true);
    await flushPromises();

    await wrapper.findAll('[data-test="report-item"]')[1].trigger('click');
    await flushPromises();

    expect(callsOf('reports:mark_read')[0][1]).toMatchObject({ payload: { id: 2 } });
  });

  it('bỏ kết quả của request cũ khi bật/tắt lọc liên tiếp', async () => {
    const resolvers: Array<() => void> = [];
    invokeMock.mockImplementation((_cmd: string, args: { command: string; payload: Record<string, unknown> }) => {
      if (args.command !== 'reports:list') return Promise.resolve({ updated: 1 });
      const unreadOnly = args.payload.unread_only === true;
      return new Promise((resolve) => {
        resolvers.push(() => resolve({ reports: unreadOnly ? sample.filter((r) => r.readAt == null) : sample }));
      });
    });
    const wrapper = mount(ReportsView);
    await wrapper.find('[data-test="unread-filter"]').setValue(true);
    resolvers[1]();
    await flushPromises();
    resolvers[0]();
    await flushPromises();

    expect(wrapper.findAll('[data-test="report-item"]')).toHaveLength(2);
  });

  it('báo cáo bị khoá hiện thông báo thay vì nội dung', async () => {
    setup(() => ({ reports: [{ ...sample[1], body: null, locked: true }] }));
    const wrapper = mount(ReportsView);
    await flushPromises();

    await wrapper.find('[data-test="report-item"]').trigger('click');
    await flushPromises();
    expect(wrapper.find('[data-test="detail"]').text()).toContain('đang bị khoá');
  });
});
