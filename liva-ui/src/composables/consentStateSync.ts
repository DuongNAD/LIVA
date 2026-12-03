/**
 * consentStateSync.ts — Đồng bộ trạng thái đồng ý U20 đơn điệu (epoch/seq + thứ tự nhân quả)
 * ============================================================================================
 * Chặn mọi tình huống đua thứ tự ngược giữa phản hồi IPC (`consent:get`, `consent:grant`,
 * `consent:revoke`, `consent:stats`, `consent:purge`) và luồng sự kiện FIFO `consent:changed`:
 *
 * 1. Thứ tự đơn điệu theo lõi (khi payload mang `stateSeq` / `consentEpoch` / `epoch` / `seq`):
 *    mọi phản hồi hoặc sự kiện mang số thứ tự nhỏ hơn mốc đã áp dụng đều bị loại bỏ phần trạng
 *    thái vòng đời (`granted`, `active`, `pausedReason`, `updatedAt`). Nếu cùng số thứ tự mà
 *    luồng sự kiện FIFO đã ghi trước, phản hồi IPC không được hạ ngược trạng thái.
 * 2. Thứ tự nhân quả cục bộ (hoạt động cả khi lõi chưa gửi `stateSeq`):
 *    mỗi lời gọi IPC ghi nhận `startedAtEventGen` và `ipcSeq` ngay lúc phát lệnh. Nếu một sự
 *    kiện vòng đời `consent:changed` mới hơn tới trong lúc IPC đang bay, hoặc một lệnh IPC mới
 *    hơn đã trả lời trước, phản hồi cũ không bao giờ được ghi đè `granted`/`active`/`pausedReason`
 *    hoặc xoá `diskWarning` mới hơn.
 */

export interface ObservationConsentState {
  granted: boolean;
  active: boolean;
  updatedAt: number | null;
  pausedReason: string | null;
  diskWarning?: string | null;
  rows: number | null;
  totalBytes: number | null;
  lastPurgedRows: number | null;
}

export interface ConsentIpcToken {
  readonly command: string;
  readonly ipcSeq: number;
  readonly startedAtEventGen: number;
}

interface RawConsentPayload {
  granted?: unknown;
  active?: unknown;
  updatedAt?: unknown;
  pausedReason?: unknown;
  diskPersisted?: unknown;
  diskWarning?: unknown;
  rows?: unknown;
  totalBytes?: unknown;
  purgedRows?: unknown;
  deletedRows?: unknown;
  stateSeq?: unknown;
  consentEpoch?: unknown;
  epoch?: unknown;
  seq?: unknown;
}

export function createInitialObservationConsentState(): ObservationConsentState {
  return {
    granted: false,
    active: false,
    updatedAt: null,
    pausedReason: null,
    diskWarning: null,
    rows: null,
    totalBytes: null,
    lastPurgedRows: null,
  };
}

function asFiniteNonNegativeInt(value: unknown): number | null {
  if (typeof value === 'number' && Number.isInteger(value) && value >= 0 && Number.isSafeInteger(value)) {
    return value;
  }
  return null;
}

/**
 * Đọc số thứ tự đơn điệu do lõi gắn vào payload (ưu tiên `stateSeq` vì tăng trên mọi chuyển đổi
 * `granted`/`active`/`pausedReason`, dự phòng `consentEpoch`/`epoch`/`seq`).
 */
export function extractConsentBackendSeq(payload: unknown): number | null {
  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return null;
  const p = payload as RawConsentPayload;
  return (
    asFiniteNonNegativeInt(p.stateSeq) ??
    asFiniteNonNegativeInt(p.consentEpoch) ??
    asFiniteNonNegativeInt(p.epoch) ??
    asFiniteNonNegativeInt(p.seq)
  );
}

function hasLifecycleFields(p: RawConsentPayload): boolean {
  return (
    typeof p.granted === 'boolean' ||
    typeof p.active === 'boolean' ||
    typeof p.pausedReason === 'string' ||
    p.pausedReason === null
  );
}

function mergeStatsAndWarning(
  prev: ObservationConsentState,
  p: RawConsentPayload,
  allowUpdateDiskWarning: boolean,
): Pick<ObservationConsentState, 'rows' | 'totalBytes' | 'lastPurgedRows' | 'diskWarning'> {
  const purged =
    typeof p.deletedRows === 'number'
      ? p.deletedRows
      : typeof p.purgedRows === 'number'
        ? p.purgedRows
        : null;
  const rows =
    typeof p.rows === 'number'
      ? p.rows
      : purged !== null
        ? 0
        : prev.rows;
  const totalBytes =
    typeof p.totalBytes === 'number'
      ? p.totalBytes
      : purged !== null
        ? 0
        : prev.totalBytes;

  let diskWarning = prev.diskWarning ?? null;
  if (allowUpdateDiskWarning) {
    if (typeof p.diskWarning === 'string' && p.diskWarning.trim().length > 0) {
      diskWarning = p.diskWarning;
    } else if (p.diskWarning === null || p.diskPersisted === true || p.granted === true) {
      diskWarning = null;
    }
  }

  return {
    rows,
    totalBytes,
    lastPurgedRows: purged !== null ? purged : prev.lastPurgedRows,
    diskWarning,
  };
}

function applyLifecycleFields(
  prev: ObservationConsentState,
  p: RawConsentPayload,
): Pick<ObservationConsentState, 'granted' | 'active' | 'updatedAt' | 'pausedReason'> {
  const granted = typeof p.granted === 'boolean' ? p.granted : prev.granted;
  const active =
    typeof p.active === 'boolean'
      ? p.active
      : p.granted === false
        ? false
        : prev.active;
  const updatedAt =
    typeof p.updatedAt === 'number'
      ? p.updatedAt
      : p.updatedAt === null
        ? null
        : prev.updatedAt;
  const pausedReason =
    typeof p.pausedReason === 'string'
      ? p.pausedReason
      : p.pausedReason === null || p.granted === false || p.active === true
        ? null
        : prev.pausedReason;
  return { granted, active, updatedAt, pausedReason };
}

export interface ConsentStateSync {
  getState: () => ObservationConsentState;
  getEventGeneration: () => number;
  getLastBackendSeq: () => number | null;
  beginIpcRequest: (command: string) => ConsentIpcToken;
  applyEvent: (payload: unknown) => { state: ObservationConsentState; appliedLifecycle: boolean };
  applyIpcResponse: (
    token: ConsentIpcToken,
    payload: unknown,
  ) => { state: ObservationConsentState; appliedLifecycle: boolean };
  resetOrdering: () => void;
  resetAll: () => void;
}

export function createConsentStateSync(): ConsentStateSync {
  let state = createInitialObservationConsentState();
  let eventGeneration = 0;
  let nextIpcSeq = 0;
  let lastAppliedLifecycleIpcSeq = 0;
  let lastBackendSeq: number | null = null;
  let lastBackendSeqFromEvent = false;

  const beginIpcRequest = (command: string): ConsentIpcToken => ({
    command,
    ipcSeq: ++nextIpcSeq,
    startedAtEventGen: eventGeneration,
  });

  const applyEvent = (payload: unknown) => {
    if (!payload || typeof payload !== 'object' || Array.isArray(payload)) {
      return { state, appliedLifecycle: false };
    }
    const p = payload as RawConsentPayload;
    const incomingSeq = extractConsentBackendSeq(p);
    const hasLifecycle = hasLifecycleFields(p);

    if (incomingSeq !== null && lastBackendSeq !== null && incomingSeq < lastBackendSeq) {
      return { state, appliedLifecycle: false };
    }

    if (!hasLifecycle) {
      // Broadcast phụ từ `consent:purge` / `consent:revoke` không mang trạng thái vòng đời:
      // chỉ cập nhật thống kê / cảnh báo đĩa khi không cũ hơn `lastBackendSeq`, không chạm
      // `granted`/`active` và không tăng mốc thứ tự.
      const extra = mergeStatsAndWarning(state, p, true);
      state = { ...state, ...extra };
      return { state, appliedLifecycle: false };
    }

    if (incomingSeq !== null) {
      lastBackendSeq = incomingSeq;
      lastBackendSeqFromEvent = true;
    }
    eventGeneration += 1;

    const lifecycle = applyLifecycleFields(state, p);
    const extra = mergeStatsAndWarning(state, p, true);
    state = { ...lifecycle, ...extra };
    return { state, appliedLifecycle: true };
  };

  const applyIpcResponse = (token: ConsentIpcToken, payload: unknown) => {
    if (!payload || typeof payload !== 'object' || Array.isArray(payload)) {
      return { state, appliedLifecycle: false };
    }
    const p = payload as RawConsentPayload;
    const incomingSeq = extractConsentBackendSeq(p);
    const hasLifecycle = hasLifecycleFields(p);

    const strictlyOlderByBackendSeq =
      incomingSeq !== null && lastBackendSeq !== null && incomingSeq < lastBackendSeq;
    const strictlyNewerByBackendSeq =
      incomingSeq !== null && lastBackendSeq !== null && incomingSeq > lastBackendSeq;
    const staleByBackendSeq =
      strictlyOlderByBackendSeq ||
      (incomingSeq !== null &&
        lastBackendSeq !== null &&
        incomingSeq === lastBackendSeq &&
        lastBackendSeqFromEvent);
    const staleByEventGen = eventGeneration > token.startedAtEventGen;
    const staleByIpcSeq = token.ipcSeq < lastAppliedLifecycleIpcSeq;
    // Khi lõi đã gửi `stateSeq` lớn hơn hẳn mốc hiện tại, số thứ tự đơn điệu của lõi thắng
    // heuristic cục bộ (`staleByEventGen` / `staleByIpcSeq`) để không bỏ lỡ trạng thái mới hơn.
    const lifecycleStale =
      staleByBackendSeq || (!strictlyNewerByBackendSeq && (staleByEventGen || staleByIpcSeq));

    if (strictlyOlderByBackendSeq) {
      // Phản hồi mang `stateSeq` cũ hơn hẳn KHÔNG được ghi đè bất kỳ trường nào
      // (kể cả `rows`/`totalBytes`/`lastPurgedRows` hay bơm `diskWarning` sang epoch mới).
      return { state, appliedLifecycle: false };
    }

    if (!hasLifecycle || lifecycleStale) {
      // Phản hồi vòng đời cũ (như `consent:revoke` trễ) không được xoá thống kê hay bơm `diskWarning`.
      // Chỉ gộp thống kê khi là phản hồi `consent:stats` (không có `stateSeq` cũ hơn) hoặc
      // phản hồi phi-vòng-đời / `consent:purge` không bị cũ.
      const allowStatsMerge =
        token.command === 'consent:stats' ||
        (!lifecycleStale && (token.command === 'consent:purge' || !hasLifecycle));
      if (allowStatsMerge) {
        const extra = mergeStatsAndWarning(state, p, !lifecycleStale);
        state = { ...state, ...extra };
      }
      return { state, appliedLifecycle: false };
    }

    lastAppliedLifecycleIpcSeq = Math.max(lastAppliedLifecycleIpcSeq, token.ipcSeq);
    if (incomingSeq !== null && (lastBackendSeq === null || incomingSeq > lastBackendSeq)) {
      lastBackendSeq = incomingSeq;
      lastBackendSeqFromEvent = false;
    }

    const lifecycle = applyLifecycleFields(state, p);
    const extra = mergeStatsAndWarning(state, p, true);
    state = { ...lifecycle, ...extra };
    return { state, appliedLifecycle: true };
  };

  const resetOrdering = () => {
    eventGeneration = 0;
    nextIpcSeq = 0;
    lastAppliedLifecycleIpcSeq = 0;
    lastBackendSeq = null;
    lastBackendSeqFromEvent = false;
  };

  const resetAll = () => {
    state = createInitialObservationConsentState();
    resetOrdering();
  };

  return {
    getState: () => state,
    getEventGeneration: () => eventGeneration,
    getLastBackendSeq: () => lastBackendSeq,
    beginIpcRequest,
    applyEvent,
    applyIpcResponse,
    resetOrdering,
    resetAll,
  };
}
