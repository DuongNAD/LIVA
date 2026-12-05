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

  it('Kịch bản 1a: phản hồi IPC mang stateSeq MỚI HƠN thắng sự kiện cũ vừa tới trước (không kẹt active=false)', () => {
    const sync = createConsentStateSync();
    const getToken = sync.beginIpcRequest('consent:get');

    // Sự kiện cũ còn trên hàng đợi (stateSeq = 4, active: false) tới trước
    sync.applyEvent({ granted: true, active: false, stateSeq: 4 });
    expect(sync.getState().active).toBe(false);
    expect(sync.getLastBackendSeq()).toBe(4);

    // Phản hồi IPC consent:get mang stateSeq = 5 (mới hơn hẳn) tới sau -> PHẢI bật active=true
    const res = sync.applyIpcResponse(getToken, {
      granted: true,
      active: true,
      pausedReason: null,
      stateSeq: 5,
    });
    expect(res.appliedLifecycle).toBe(true);
    expect(res.state.granted).toBe(true);
    expect(res.state.active).toBe(true);
    expect(sync.getLastBackendSeq()).toBe(5);
  });

  it('Kịch bản 1b: phản hồi IPC gửi trước nhưng có stateSeq MỚI HƠN thắng IPC gửi sau có stateSeq cũ hơn', () => {
    const sync = createConsentStateSync();
    const grantToken = sync.beginIpcRequest('consent:grant'); // ipcSeq = 1
    const getToken = sync.beginIpcRequest('consent:get'); // ipcSeq = 2

    // getToken về trước với stateSeq = 1 (chưa bật)
    const getRes = sync.applyIpcResponse(getToken, {
      granted: false,
      active: false,
      stateSeq: 1,
    });
    expect(getRes.appliedLifecycle).toBe(true);
    expect(sync.getLastBackendSeq()).toBe(1);

    // grantToken về sau với stateSeq = 2 (đã bật) -> PHẢI thắng ipcSeq cục bộ
    const grantRes = sync.applyIpcResponse(grantToken, {
      granted: true,
      active: true,
      pausedReason: null,
      stateSeq: 2,
    });
    expect(grantRes.appliedLifecycle).toBe(true);
    expect(grantRes.state.granted).toBe(true);
    expect(grantRes.state.active).toBe(true);
    expect(sync.getLastBackendSeq()).toBe(2);
  });

  it('Kịch bản 2: phản hồi consent:revoke/stats/purge và broadcast mang stateSeq CŨ HƠN không xoá rows/totalBytes hay bơm diskWarning sang epoch mới', () => {
    const sync = createConsentStateSync();
    const revokeToken = sync.beginIpcRequest('consent:revoke');
    const statsToken = sync.beginIpcRequest('consent:stats');

    // Người dùng cấp lại quyền mới (stateSeq = 2, đang chạy ổn với 12 dòng)
    sync.applyEvent({
      granted: true,
      active: true,
      pausedReason: null,
      diskPersisted: true,
      rows: 12,
      totalBytes: 4096,
      stateSeq: 2,
    });

    // consent:revoke từ epoch cũ (stateSeq = 1, lỗi đĩa) trả về muộn -> PHẢI bị bỏ qua hoàn toàn
    const staleRevoke = sync.applyIpcResponse(revokeToken, {
      granted: false,
      active: false,
      deletedRows: 5,
      diskPersisted: false,
      diskWarning: 'stale disk err',
      stateSeq: 1,
    });
    expect(staleRevoke.appliedLifecycle).toBe(false);
    expect(staleRevoke.state.granted).toBe(true);
    expect(staleRevoke.state.active).toBe(true);
    expect(staleRevoke.state.rows).toBe(12);
    expect(staleRevoke.state.totalBytes).toBe(4096);
    expect(staleRevoke.state.lastPurgedRows).toBeNull();
    expect(staleRevoke.state.diskWarning).toBeNull();

    // consent:stats từ epoch cũ (stateSeq = 1) cũng không được đè rows hay bơm diskWarning
    const staleStats = sync.applyIpcResponse(statsToken, {
      rows: 0,
      totalBytes: 0,
      diskWarning: 'old stats warning',
      stateSeq: 1,
    });
    expect(staleStats.state.rows).toBe(12);
    expect(staleStats.state.totalBytes).toBe(4096);
    expect(staleStats.state.diskWarning).toBeNull();

    // Broadcast phi-vòng-đời mang stateSeq cũ hơn cũng bị chặn
    const staleBroadcast = sync.applyEvent({ deletedRows: 5, diskWarning: 'old ev err', stateSeq: 1 });
    expect(staleBroadcast.state.rows).toBe(12);
    expect(staleBroadcast.state.diskWarning).toBeNull();
  });

  it('chặn consent:revoke trễ (kể cả khi chưa có stateSeq) xoá rows/totalBytes hoặc bơm diskWarning sang phiên mới', () => {
    const sync = createConsentStateSync();
    const revokeToken = sync.beginIpcRequest('consent:revoke');

    sync.applyEvent({
      granted: true,
      active: true,
      pausedReason: null,
      rows: 15,
      totalBytes: 3072,
    });

    const staleRevoke = sync.applyIpcResponse(revokeToken, {
      granted: false,
      active: false,
      deletedRows: 4,
      diskWarning: 'stale pre-seq disk err',
    });
    expect(staleRevoke.appliedLifecycle).toBe(false);
    expect(staleRevoke.state.active).toBe(true);
    expect(staleRevoke.state.rows).toBe(15);
    expect(staleRevoke.state.totalBytes).toBe(3072);
    expect(staleRevoke.state.lastPurgedRows).toBeNull();
    expect(staleRevoke.state.diskWarning).toBeNull();
  });
});
