import { describe, it, expect } from 'vitest';
import {
  createConsentStateSync,
  extractConsentBackendSeq,
} from '../../src/composables/consentStateSync';

describe('consentStateSync (U20-FU / D40)', () => {
  it('trích đúng số thứ tự đơn điệu từ stateSeq / consentEpoch / epoch / seq và bỏ qua giá trị không hợp lệ', () => {
    expect(extractConsentBackendSeq({ stateSeq: 7, consentEpoch: 2 })).toBe(7);
    expect(extractConsentBackendSeq({ consentEpoch: 4 })).toBe(4);
    expect(extractConsentBackendSeq({ epoch: 3 })).toBe(3);
    expect(extractConsentBackendSeq({ seq: 0 })).toBe(0);
    expect(extractConsentBackendSeq({ stateSeq: -1, epoch: 1.5, seq: '2' })).toBeNull();
    expect(extractConsentBackendSeq(null)).toBeNull();
  });

  it('chặn phản hồi consent:grant / consent:get cũ (active: false) tới SAU sự kiện consent:changed (active: true) kể cả khi lõi chưa gửi stateSeq', () => {
    const sync = createConsentStateSync();

    // 1. UI gửi consent:grant trước khi collector thức dậy
    const grantToken = sync.beginIpcRequest('consent:grant');

    // 2. Collector thức dậy và đẩy sự kiện FIFO active: true tới UI TRƯỚC khi IPC grant trả về
    const evRes = sync.applyEvent({ granted: true, active: true, pausedReason: null });
    expect(evRes.appliedLifecycle).toBe(true);
    expect(evRes.state.granted).toBe(true);
    expect(evRes.state.active).toBe(true);

    // 3. Phản hồi IPC grant cũ (active: false) tới SAU -> TUYỆT ĐỐI KHÔNG được tắt đèn active!
    const ipcRes = sync.applyIpcResponse(grantToken, {
      granted: true,
      active: false,
      updatedAt: 1700000100,
      pausedReason: null,
    });
    expect(ipcRes.appliedLifecycle).toBe(false);
    expect(ipcRes.state.granted).toBe(true);
    expect(ipcRes.state.active).toBe(true);
  });

  it('chặn phản hồi consent:get cũ (granted: true, diskWarning: null) tới SAU sự kiện thu hồi có diskWarning', () => {
    const sync = createConsentStateSync();
    const getToken = sync.beginIpcRequest('consent:get');

    sync.applyEvent({
      granted: false,
      active: false,
      pausedReason: null,
      diskWarning: 'tệp consent.json chỉ-đọc',
    });

    const stale = sync.applyIpcResponse(getToken, {
      granted: true,
      active: true,
      pausedReason: null,
      diskWarning: null,
    });
    expect(stale.appliedLifecycle).toBe(false);
    expect(stale.state.granted).toBe(false);
    expect(stale.state.active).toBe(false);
    expect(stale.state.diskWarning).toBe('tệp consent.json chỉ-đọc');
  });

  it('vẫn gộp thống kê rows/totalBytes từ consent:stats trễ mà không hạ ngược active hay xoá diskWarning', () => {
    const sync = createConsentStateSync();
    const statsToken = sync.beginIpcRequest('consent:stats');

    sync.applyEvent({ granted: true, active: true, pausedReason: null });

    const statsRes = sync.applyIpcResponse(statsToken, {
      granted: true,
      active: false,
      pausedReason: null,
      rows: 42,
      totalBytes: 8192,
    });
    expect(statsRes.appliedLifecycle).toBe(false);
    expect(statsRes.state.active).toBe(true);
    expect(statsRes.state.rows).toBe(42);
    expect(statsRes.state.totalBytes).toBe(8192);
  });

  it('chặn lệnh IPC cũ trả về sau lệnh IPC mới hơn (chồng lệnh consent:get vs consent:revoke)', () => {
    const sync = createConsentStateSync();
    const getToken = sync.beginIpcRequest('consent:get');
    const revokeToken = sync.beginIpcRequest('consent:revoke');

    // consent:revoke trả về trước
    const revRes = sync.applyIpcResponse(revokeToken, {
      granted: false,
      active: false,
      purgedRows: 5,
    });
    expect(revRes.appliedLifecycle).toBe(true);
    expect(revRes.state.granted).toBe(false);
    expect(revRes.state.active).toBe(false);
    expect(revRes.state.lastPurgedRows).toBe(5);

    // consent:get gửi trước đó trả về muộn -> phải bị bỏ qua
    const lateGet = sync.applyIpcResponse(getToken, {
      granted: true,
      active: true,
    });
    expect(lateGet.appliedLifecycle).toBe(false);
    expect(lateGet.state.granted).toBe(false);
    expect(lateGet.state.active).toBe(false);
  });

  it('tôn trọng số thứ tự đơn điệu stateSeq của lõi: bỏ cả sự kiện lẫn IPC mang stateSeq cũ hơn hoặc IPC trùng seq với sự kiện', () => {
    const sync = createConsentStateSync();

    // Sự kiện mới hơn tới trước (stateSeq = 5)
    expect(
      sync.applyEvent({ granted: true, active: true, stateSeq: 5 }).appliedLifecycle,
    ).toBe(true);
    expect(sync.getLastBackendSeq()).toBe(5);

    // Sự kiện cũ hơn tới sau (stateSeq = 4) -> bỏ qua
    const olderEv = sync.applyEvent({ granted: true, active: false, stateSeq: 4 });
    expect(olderEv.appliedLifecycle).toBe(false);
    expect(olderEv.state.active).toBe(true);

    // IPC gửi sau đó nhưng lõi trả snapshot ở đúng stateSeq = 5 (trùng sự kiện đã áp) -> không hạ ngược
    const sameSeqToken = sync.beginIpcRequest('consent:get');
    const sameSeqRes = sync.applyIpcResponse(sameSeqToken, {
      granted: true,
      active: false,
      stateSeq: 5,
    });
    expect(sameSeqRes.appliedLifecycle).toBe(false);
    expect(sameSeqRes.state.active).toBe(true);

    // Sự kiện mới hơn nữa (stateSeq = 6, thu hồi) -> áp dụng ngay
    const revokeEv = sync.applyEvent({ granted: false, active: false, stateSeq: 6 });
    expect(revokeEv.appliedLifecycle).toBe(true);
    expect(revokeEv.state.granted).toBe(false);
    expect(revokeEv.state.active).toBe(false);
    expect(sync.getLastBackendSeq()).toBe(6);
  });

  it('broadcast consent:purge không mang vòng đời chỉ cập nhật số lượng và không tăng eventGeneration', () => {
    const sync = createConsentStateSync();
    sync.applyEvent({ granted: true, active: true, rows: 10, totalBytes: 2048 });
    const genBefore = sync.getEventGeneration();

    const purgeBroadcast = sync.applyEvent({ deletedRows: 10, walTruncated: true });
    expect(purgeBroadcast.appliedLifecycle).toBe(false);
    expect(sync.getEventGeneration()).toBe(genBefore);
    expect(purgeBroadcast.state.active).toBe(true);
    expect(purgeBroadcast.state.rows).toBe(0);
    expect(purgeBroadcast.state.lastPurgedRows).toBe(10);
  });
});
