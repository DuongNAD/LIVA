/**
 * cupMcpDelegate.ts — Lớp uỷ quyền MCP phía trang `cup.html` (`QD-D21-CUP-MCP`, Phương án C)
 * ===========================================================================================
 * - MCP server JSON-RPC 2.0 chạy trong `liva-cup-bridge` (Rust, M28) trên kênh `0x30 MCP_MESSAGE`;
 *   trang web KHÔNG gọi trực tiếp HTTP ra mạng LAN / WLED (chống CORS & SSRF).
 * - Cầu nối gửi lệnh uỷ quyền `mcp_ui_request` qua WebSocket localhost `127.0.0.1:9444/ws`
 *   và trang web trả `mcp_ui_response` với đúng `req_id`.
 * - Tuân thủ `QD-BODYLINK` Q7 & `QD-D21-CUP-MCP`:
 *   - Tên server MCP: `"cup"`, tiền tố tool `cup_*`.
 *   - `cup_take_photo` tắt cứng mặc định ở v1 (`cameraToolEnabled = false`), không xuất hiện trong
 *     `tools/list` và bị từ chối bằng `TOOL_DISABLED_IN_V1`.
 *   - Khi bật ở GĐ5: bắt buộc hiện cảnh báo màn hình >= 500 ms trước khi chụp, kiểm tra nắp che
 *     camera (`shutterClosed`), cooldown >= 10 s, trần JPEG thô <= 180 KiB (giữ khung Body Link
 *     dưới 256 KiB), và luôn tắt cảnh báo trong khối `finally`.
 */

import type {
  CupControlMcpUiRequestInbound,
  CupControlMcpUiResponseOutbound,
} from './CupTransport';

export const CUP_MCP_SERVER_NAME = 'cup';
export const CUP_MCP_PROTOCOL_VERSION = '2024-11-05';
export const CUP_MCP_MAX_IN_FLIGHT = 16;
export const CUP_MCP_TIMEOUT_MS = 30_000;

/** Các đường dẫn WLED duy nhất cầu nối được phép gọi (`QD-D21-CUP-MCP` §4, allowlist chống SSRF). */
export const CUP_MCP_WLED_ALLOWED_PATHS = ['/json/state', '/json/info'] as const;

/** Tập 6 biểu cảm VRM hợp lệ khớp `use3DModel.ts` / `VRMEngine.vue`. */
export const CUP_MCP_EXPRESSION_ALLOWLIST = [
  'neutral',
  'happy',
  'angry',
  'sad',
  'relaxed',
  'surprised',
] as const;

export type CupExpressionName = (typeof CUP_MCP_EXPRESSION_ALLOWLIST)[number];

const EXPRESSION_SET: ReadonlySet<string> = new Set(CUP_MCP_EXPRESSION_ALLOWLIST);

export const CUP_EXPRESSION_MIN_INTENSITY = 0.0;
export const CUP_EXPRESSION_MAX_INTENSITY = 1.0;
export const CUP_EXPRESSION_DEFAULT_INTENSITY = 0.8;

export const CUP_EXPRESSION_MIN_HOLD_MS = 500;
export const CUP_EXPRESSION_MAX_HOLD_MS = 15_000;
export const CUP_EXPRESSION_DEFAULT_HOLD_MS = 4_000;

/** Thời gian tối thiểu phải hiện cảnh báo riêng tư trước khi kích màn trập camera (ms). */
export const CUP_CAMERA_PRE_CAPTURE_NOTICE_MS = 500;
/** Thời gian tối thiểu giữ biểu ngữ trên màn để người dùng kịp quan sát (ms). */
export const CUP_CAMERA_MIN_DISPLAY_MS = 1_500;
/** Thời gian nghỉ tối thiểu giữa hai lần chụp liên tiếp (ms). */
export const CUP_CAMERA_COOLDOWN_MS = 10_000;
/** Trần cứng kích thước JPEG thô (180 KiB -> base64 + JSON-RPC <= 246 KiB < 256 KiB Body Link). */
export const CUP_PHOTO_MAX_RAW_BYTES = 184_320;
export const CUP_PHOTO_MIN_WIDTH = 320;
export const CUP_PHOTO_MAX_WIDTH = 640;
export const CUP_PHOTO_DEFAULT_WIDTH = 640;
export const CUP_PHOTO_MIN_QUALITY = 40;
export const CUP_PHOTO_MAX_QUALITY = 85;
export const CUP_PHOTO_DEFAULT_QUALITY = 75;

/** Tắt cứng ở v1 theo `QD-BODYLINK` Q7 và `QD-D21-CUP-MCP` §2. */
export const DEFAULT_CAMERA_TOOL_ENABLED = false;

export const DEFAULT_CAMERA_NOTICE_MESSAGE = 'Đang chụp ảnh theo yêu cầu…';
const MAX_NOTICE_MESSAGE_CHARS = 120;

export type CupCameraNoticePhase = 'idle' | 'preparing' | 'capturing' | 'done';

export interface CupCameraNoticeState {
  visible: boolean;
  phase: CupCameraNoticePhase;
  message: string;
}

export interface CupMcpToolManifestItem {
  name: 'cup_set_expression' | 'cup_set_led' | 'cup_get_status' | 'cup_take_photo';
  qualifiedName: string;
  execPolicy: 'auto' | 'ask';
  description: string;
  inputSchema: Record<string, unknown>;
}

/**
 * Bảng khai báo tool chuẩn của server `"cup"` (khớp `QD-BODYLINK` Q7 & `QD-D21-CUP-MCP`).
 * - Mặc định v1 (`cameraToolEnabled = false`): KHÔNG chứa `cup_take_photo`.
 * - `cup_set_led` cố ý KHÔNG có trường `url`/`host`/`ip` và đặt `additionalProperties: false` (chống SSRF).
 */
export function buildCupMcpToolManifest(options?: {
  cameraToolEnabled?: boolean;
}): CupMcpToolManifestItem[] {
  const cameraToolEnabled = options?.cameraToolEnabled === true;
  const tools: CupMcpToolManifestItem[] = [
    {
      name: 'cup_set_expression',
      qualifiedName: `${CUP_MCP_SERVER_NAME}/cup_set_expression`,
      execPolicy: 'auto',
      description: 'Đổi biểu cảm khuôn mặt VRM trên màn hình cốc (6 trạng thái chuẩn).',
      inputSchema: {
        type: 'object',
        additionalProperties: false,
        required: ['emotion'],
        properties: {
          emotion: {
            type: 'string',
            enum: [...CUP_MCP_EXPRESSION_ALLOWLIST],
          },
          intensity: {
            type: 'number',
            minimum: CUP_EXPRESSION_MIN_INTENSITY,
            maximum: CUP_EXPRESSION_MAX_INTENSITY,
          },
          hold_ms: {
            type: 'integer',
            minimum: CUP_EXPRESSION_MIN_HOLD_MS,
            maximum: CUP_EXPRESSION_MAX_HOLD_MS,
          },
        },
      },
    },
    {
      name: 'cup_set_led',
      qualifiedName: `${CUP_MCP_SERVER_NAME}/cup_set_led`,
      execPolicy: 'auto',
      description: 'Đổi màu hoặc hiệu ứng vòng LED WLED trên ESP32 của cốc qua cầu nối LAN.',
      inputSchema: {
        type: 'object',
        additionalProperties: false,
        properties: {
          on: { type: 'boolean' },
          preset: {
            type: 'string',
            enum: ['idle', 'listening', 'thinking', 'speaking', 'sleep', 'alert', 'muted', 'off'],
          },
          color: {
            type: 'array',
            items: { type: 'integer', minimum: 0, maximum: 255 },
            minItems: 3,
            maxItems: 3,
          },
          brightness: { type: 'integer', minimum: 0, maximum: 255 },
          effect: { type: 'integer', minimum: 0, maximum: 186 },
        },
      },
    },
    {
      name: 'cup_get_status',
      qualifiedName: `${CUP_MCP_SERVER_NAME}/cup_get_status`,
      execPolicy: 'auto',
      description: 'Đọc trạng thái hiện tại của cốc (kết nối UI, ngủ, biểu cảm, trạng thái tắt mic, WLED, camera).',
      inputSchema: {
        type: 'object',
        additionalProperties: false,
        properties: {},
      },
    },
  ];

  if (cameraToolEnabled) {
    tools.push({
      name: 'cup_take_photo',
      qualifiedName: `${CUP_MCP_SERVER_NAME}/cup_take_photo`,
      execPolicy: 'ask',
      description:
        'Chụp một ảnh đơn theo yêu cầu rõ ràng của người dùng (GĐ5, bật đèn báo và cần xác nhận).',
      inputSchema: {
        type: 'object',
        additionalProperties: false,
        properties: {
          max_width: {
            type: 'integer',
            minimum: CUP_PHOTO_MIN_WIDTH,
            maximum: CUP_PHOTO_MAX_WIDTH,
          },
          quality: {
            type: 'integer',
            minimum: CUP_PHOTO_MIN_QUALITY,
            maximum: CUP_PHOTO_MAX_QUALITY,
          },
        },
      },
    });
  }

  return tools;
}

export function isCupExpressionName(value: unknown): value is CupExpressionName {
  return typeof value === 'string' && EXPRESSION_SET.has(value);
}

export interface ParsedSetExpressionParams {
  emotion: CupExpressionName;
  intensity: number;
  holdMs: number;
}

export function parseSetExpressionParams(
  raw: Record<string, unknown> | undefined,
): { ok: true; value: ParsedSetExpressionParams } | { ok: false; error: string } {
  if (!raw || typeof raw !== 'object') {
    return { ok: false, error: 'Thiếu tham số emotion cho set_expression' };
  }
  const emotionRaw = raw.emotion;
  if (typeof emotionRaw !== 'string') {
    return { ok: false, error: 'Tham số emotion phải là chuỗi' };
  }
  const normalizedEmotion = emotionRaw.trim().toLowerCase();
  if (!isCupExpressionName(normalizedEmotion)) {
    return {
      ok: false,
      error: `Biểu cảm '${emotionRaw}' không nằm trong allowlist (${CUP_MCP_EXPRESSION_ALLOWLIST.join(', ')})`,
    };
  }

  let intensity = CUP_EXPRESSION_DEFAULT_INTENSITY;
  if (raw.intensity !== undefined) {
    if (
      typeof raw.intensity !== 'number' ||
      !Number.isFinite(raw.intensity) ||
      raw.intensity < CUP_EXPRESSION_MIN_INTENSITY ||
      raw.intensity > CUP_EXPRESSION_MAX_INTENSITY
    ) {
      return {
        ok: false,
        error: `intensity phải nằm trong [${CUP_EXPRESSION_MIN_INTENSITY}, ${CUP_EXPRESSION_MAX_INTENSITY}]`,
      };
    }
    intensity = raw.intensity;
  }

  let holdMs = CUP_EXPRESSION_DEFAULT_HOLD_MS;
  if (raw.hold_ms !== undefined) {
    if (
      typeof raw.hold_ms !== 'number' ||
      !Number.isInteger(raw.hold_ms) ||
      raw.hold_ms < CUP_EXPRESSION_MIN_HOLD_MS ||
      raw.hold_ms > CUP_EXPRESSION_MAX_HOLD_MS
    ) {
      return {
        ok: false,
        error: `hold_ms phải là số nguyên trong [${CUP_EXPRESSION_MIN_HOLD_MS}, ${CUP_EXPRESSION_MAX_HOLD_MS}]`,
      };
    }
    holdMs = raw.hold_ms;
  }

  return { ok: true, value: { emotion: normalizedEmotion, intensity, holdMs } };
}

export interface ParsedCameraNoticeParams {
  visible: boolean;
  phase: CupCameraNoticePhase;
  message: string;
  durationMs: number | null;
}

const VALID_NOTICE_PHASES: ReadonlySet<string> = new Set(['idle', 'preparing', 'capturing', 'done']);

export function parseCameraNoticeParams(
  raw: Record<string, unknown> | undefined,
): { ok: true; value: ParsedCameraNoticeParams } | { ok: false; error: string } {
  if (!raw || typeof raw.visible !== 'boolean') {
    return { ok: false, error: 'camera_notice bắt buộc có trường visible kiểu boolean' };
  }
  const phaseRaw = raw.phase;
  let phase: CupCameraNoticePhase = raw.visible ? 'capturing' : 'idle';
  if (phaseRaw !== undefined) {
    if (typeof phaseRaw !== 'string' || !VALID_NOTICE_PHASES.has(phaseRaw)) {
      return { ok: false, error: 'phase của camera_notice không hợp lệ' };
    }
    phase = phaseRaw as CupCameraNoticePhase;
  }
  let message = raw.visible ? DEFAULT_CAMERA_NOTICE_MESSAGE : '';
  if (raw.message !== undefined) {
    if (typeof raw.message !== 'string') {
      return { ok: false, error: 'message của camera_notice phải là chuỗi' };
    }
    const trimmed = raw.message.trim().slice(0, MAX_NOTICE_MESSAGE_CHARS);
    message = trimmed || (raw.visible ? DEFAULT_CAMERA_NOTICE_MESSAGE : '');
  }
  let durationMs: number | null = null;
  if (raw.duration_ms !== undefined) {
    if (
      typeof raw.duration_ms !== 'number' ||
      !Number.isInteger(raw.duration_ms) ||
      raw.duration_ms < 0 ||
      raw.duration_ms > 30_000
    ) {
      return { ok: false, error: 'duration_ms phải là số nguyên trong [0, 30000]' };
    }
    durationMs = raw.duration_ms;
  }
  return { ok: true, value: { visible: raw.visible, phase, message, durationMs } };
}

export interface ParsedCaptureFrameParams {
  maxWidth: number;
  quality: number;
}

export function parseCaptureFrameParams(
  raw: Record<string, unknown> | undefined,
): { ok: true; value: ParsedCaptureFrameParams } | { ok: false; error: string } {
  let maxWidth = CUP_PHOTO_DEFAULT_WIDTH;
  let quality = CUP_PHOTO_DEFAULT_QUALITY;
  if (!raw) {
    return { ok: true, value: { maxWidth, quality } };
  }
  if (raw.max_width !== undefined) {
    if (
      typeof raw.max_width !== 'number' ||
      !Number.isInteger(raw.max_width) ||
      raw.max_width < CUP_PHOTO_MIN_WIDTH ||
      raw.max_width > CUP_PHOTO_MAX_WIDTH
    ) {
      return {
        ok: false,
        error: `max_width phải là số nguyên trong [${CUP_PHOTO_MIN_WIDTH}, ${CUP_PHOTO_MAX_WIDTH}]`,
      };
    }
    maxWidth = raw.max_width;
  }
  if (raw.quality !== undefined) {
    if (
      typeof raw.quality !== 'number' ||
      !Number.isInteger(raw.quality) ||
      raw.quality < CUP_PHOTO_MIN_QUALITY ||
      raw.quality > CUP_PHOTO_MAX_QUALITY
    ) {
      return {
        ok: false,
        error: `quality phải là số nguyên trong [${CUP_PHOTO_MIN_QUALITY}, ${CUP_PHOTO_MAX_QUALITY}]`,
      };
    }
    quality = raw.quality;
  }
  return { ok: true, value: { maxWidth, quality } };
}

/** Ước lượng số byte nhị phân gốc của một chuỗi base64 chuẩn. */
export function estimateBase64DecodedBytes(base64: string): number {
  const clean = base64.replace(/\s+/g, '');
  if (clean.length === 0) return 0;
  let padding = 0;
  if (clean.endsWith('==')) padding = 2;
  else if (clean.endsWith('=')) padding = 1;
  return Math.max(0, Math.floor((clean.length * 3) / 4) - padding);
}

/** Tách & kiểm định data URL `data:image/jpeg;base64,...` thành base64 sạch + số byte gốc. */
export function dataUrlToJpegBase64(
  dataUrl: string,
): { mimeType: 'image/jpeg'; base64: string; bytes: number } | null {
  const prefix = 'data:image/jpeg;base64,';
  if (!dataUrl.startsWith(prefix)) return null;
  const base64 = dataUrl.slice(prefix.length).trim();
  if (base64.length === 0 || !/^[A-Za-z0-9+/=]+$/.test(base64)) return null;
  return {
    mimeType: 'image/jpeg',
    base64,
    bytes: estimateBase64DecodedBytes(base64),
  };
}

export interface CapturedJpegFrame {
  mimeType: 'image/jpeg';
  base64: string;
  width: number;
  height: number;
  bytes: number;
}

export interface CupUiStatusSnapshot {
  sleeping: boolean;
  connectionState: string;
  paired: boolean;
  presenceState: string;
  activeExpression: CupExpressionName;
  cameraNoticeVisible: boolean;
  shutterClosed?: boolean;
}

export interface CupMcpUiDelegateOptions {
  /** Tắt cứng ở v1 (`false`). Chỉ bật ở GĐ5 khi đã có nắp che camera vật lý & đèn báo. */
  cameraToolEnabled?: boolean;
  preCaptureNoticeMs?: number;
  cooldownMs?: number;
  maxPhotoBytes?: number;
  now?: () => number;
  sleep?: (ms: number) => Promise<void>;
  applyExpression: (emotion: CupExpressionName, intensity: number, holdMs: number) => void;
  getUiState: () => CupUiStatusSnapshot;
  onCameraNoticeChange: (notice: CupCameraNoticeState) => void;
  /** Callback chụp đúng 1 khung ảnh khi được yêu cầu tường minh (GĐ5). */
  captureFrame?: (opts: { maxWidth: number; quality: number }) => Promise<CapturedJpegFrame | null>;
}

const DEFAULT_SLEEP = (ms: number): Promise<void> =>
  new Promise((resolve) => {
    setTimeout(resolve, ms);
  });

export class CupMcpUiDelegate {
  private readonly cameraToolEnabled: boolean;
  private readonly preCaptureNoticeMs: number;
  private readonly cooldownMs: number;
  private readonly maxPhotoBytes: number;
  private readonly now: () => number;
  private readonly sleep: (ms: number) => Promise<void>;
  private readonly applyExpression: CupMcpUiDelegateOptions['applyExpression'];
  private readonly getUiState: CupMcpUiDelegateOptions['getUiState'];
  private readonly onCameraNoticeChange: CupMcpUiDelegateOptions['onCameraNoticeChange'];
  private readonly captureFrame?: CupMcpUiDelegateOptions['captureFrame'];

  private captureInFlight = false;
  private lastCaptureAtMs: number | null = null;
  private noticeAutoHideTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: CupMcpUiDelegateOptions) {
    this.cameraToolEnabled = options.cameraToolEnabled === true;
    this.preCaptureNoticeMs = options.preCaptureNoticeMs ?? CUP_CAMERA_PRE_CAPTURE_NOTICE_MS;
    this.cooldownMs = options.cooldownMs ?? CUP_CAMERA_COOLDOWN_MS;
    this.maxPhotoBytes = options.maxPhotoBytes ?? CUP_PHOTO_MAX_RAW_BYTES;
    this.now = options.now ?? (() => Date.now());
    this.sleep = options.sleep ?? DEFAULT_SLEEP;
    this.applyExpression = options.applyExpression;
    this.getUiState = options.getUiState;
    this.onCameraNoticeChange = options.onCameraNoticeChange;
    this.captureFrame = options.captureFrame;
  }

  get isCameraToolEnabled(): boolean {
    return this.cameraToolEnabled;
  }

  get isCaptureInFlight(): boolean {
    return this.captureInFlight;
  }

  private clearNoticeTimer(): void {
    if (this.noticeAutoHideTimer !== null) {
      clearTimeout(this.noticeAutoHideTimer);
      this.noticeAutoHideTimer = null;
    }
  }

  dispose(): void {
    this.clearNoticeTimer();
    this.captureInFlight = false;
  }

  async handleRequest(
    request: CupControlMcpUiRequestInbound,
  ): Promise<CupControlMcpUiResponseOutbound> {
    const reqId = request.req_id;

    switch (request.action) {
      case 'get_ui_status':
        return this.handleGetUiStatus(reqId);
      case 'set_expression':
        return this.handleSetExpression(reqId, request.params);
      case 'camera_notice':
        return this.handleCameraNotice(reqId, request.params);
      case 'capture_frame':
        return this.handleCaptureFrame(reqId, request.params);
      default:
        return {
          type: 'mcp_ui_response',
          req_id: reqId,
          ok: false,
          error_code: 'UNKNOWN_ACTION',
          error: `Hành động MCP UI '${String((request as { action?: unknown }).action)}' không được hỗ trợ`,
        };
    }
  }

  private handleGetUiStatus(reqId: string): CupControlMcpUiResponseOutbound {
    const snapshot = this.getUiState();
    return {
      type: 'mcp_ui_response',
      req_id: reqId,
      ok: true,
      result: {
        sleeping: snapshot.sleeping,
        connection_state: snapshot.connectionState,
        paired: snapshot.paired,
        presence_state: snapshot.presenceState,
        active_expression: snapshot.activeExpression,
        camera_tool_enabled: this.cameraToolEnabled,
        camera_notice_visible: snapshot.cameraNoticeVisible,
        shutter_closed: Boolean(snapshot.shutterClosed),
      },
    };
  }

  private handleSetExpression(
    reqId: string,
    params: Record<string, unknown> | undefined,
  ): CupControlMcpUiResponseOutbound {
    const parsed = parseSetExpressionParams(params);
    if (!parsed.ok) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'INVALID_PARAMS',
        error: parsed.error,
      };
    }

    const snapshot = this.getUiState();
    if (snapshot.sleeping) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'CUP_SLEEPING',
        error: 'Cốc đang ở trạng thái nghỉ do mất kết nối LIVA, không áp dụng biểu cảm mới',
      };
    }

    const { emotion, intensity, holdMs } = parsed.value;
    this.applyExpression(emotion, intensity, holdMs);
    return {
      type: 'mcp_ui_response',
      req_id: reqId,
      ok: true,
      result: {
        emotion,
        intensity,
        hold_ms: holdMs,
        applied: true,
      },
    };
  }

  private handleCameraNotice(
    reqId: string,
    params: Record<string, unknown> | undefined,
  ): CupControlMcpUiResponseOutbound {
    const parsed = parseCameraNoticeParams(params);
    if (!parsed.ok) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'INVALID_PARAMS',
        error: parsed.error,
      };
    }

    this.clearNoticeTimer();
    const { visible, phase, message, durationMs } = parsed.value;
    this.onCameraNoticeChange({ visible, phase, message });

    if (visible && durationMs !== null && durationMs > 0) {
      this.noticeAutoHideTimer = setTimeout(() => {
        this.noticeAutoHideTimer = null;
        this.onCameraNoticeChange({ visible: false, phase: 'idle', message: '' });
      }, durationMs);
    }

    return {
      type: 'mcp_ui_response',
      req_id: reqId,
      ok: true,
      result: { visible, phase },
    };
  }

  private async handleCaptureFrame(
    reqId: string,
    params: Record<string, unknown> | undefined,
  ): Promise<CupControlMcpUiResponseOutbound> {
    // Luật bất biến QD-BODYLINK Q7 & QD-D21-CUP-MCP §2: tắt cứng ở v1.
    if (!this.cameraToolEnabled) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'TOOL_DISABLED_IN_V1',
        error: 'cup_take_photo bị tắt mặc định ở v1 (chỉ mở ở GĐ5 khi có nắp che camera và đèn báo)',
      };
    }

    const snapshot = this.getUiState();
    if (snapshot.shutterClosed) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'CAMERA_SHUTTER_CLOSED',
        error: 'Nắp che camera vật lý đang đóng, từ chối chụp ảnh',
      };
    }

    const parsed = parseCaptureFrameParams(params);
    if (!parsed.ok) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'INVALID_PARAMS',
        error: parsed.error,
      };
    }

    if (this.captureInFlight) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'CAPTURE_IN_PROGRESS',
        error: 'Đang có một lượt chụp ảnh đang chạy',
      };
    }

    const nowMs = this.now();
    if (this.lastCaptureAtMs !== null && nowMs - this.lastCaptureAtMs < this.cooldownMs) {
      const remainingMs = this.cooldownMs - (nowMs - this.lastCaptureAtMs);
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'CAMERA_COOLDOWN',
        error: `Cần chờ thêm ${remainingMs} ms trước lần chụp tiếp theo`,
      };
    }

    if (!this.captureFrame) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'CAMERA_UNAVAILABLE',
        error: 'Chưa gắn nguồn chụp camera trên giao diện',
      };
    }

    this.clearNoticeTimer();
    this.captureInFlight = true;
    try {
      // Bước 1: BẮT BUỘC hiện biểu ngữ riêng tư trước khi kích chụp >= 500 ms.
      this.onCameraNoticeChange({
        visible: true,
        phase: 'preparing',
        message: 'Đang chuẩn bị chụp ảnh theo yêu cầu…',
      });
      await this.sleep(this.preCaptureNoticeMs);

      // Bước 2: Chuyển sang trạng thái đang chụp và thử nén bậc thang để giữ <= 180 KiB.
      this.onCameraNoticeChange({
        visible: true,
        phase: 'capturing',
        message: DEFAULT_CAMERA_NOTICE_MESSAGE,
      });

      const qualitySteps = Array.from(
        new Set([parsed.value.quality, 55, CUP_PHOTO_MIN_QUALITY].filter((q) => q <= parsed.value.quality)),
      );

      let captured: CapturedJpegFrame | null = null;
      let sawOversized = false;
      for (const quality of qualitySteps) {
        const candidate = await this.captureFrame({
          maxWidth: parsed.value.maxWidth,
          quality,
        });
        if (!candidate) {
          continue;
        }
        const actualBytes = Math.max(candidate.bytes, estimateBase64DecodedBytes(candidate.base64));
        if (actualBytes <= this.maxPhotoBytes) {
          captured = { ...candidate, bytes: actualBytes };
          break;
        }
        sawOversized = true;
      }

      if (!captured) {
        return {
          type: 'mcp_ui_response',
          req_id: reqId,
          ok: false,
          error_code: sawOversized ? 'PHOTO_TOO_LARGE' : 'CAMERA_CAPTURE_FAILED',
          error: sawOversized
            ? `Ảnh chụp vượt trần ${this.maxPhotoBytes} byte ngay cả ở mức nén thấp nhất`
            : 'Không chụp được khung ảnh từ camera',
        };
      }

      const capturedAtMs = this.now();
      this.lastCaptureAtMs = capturedAtMs;

      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: true,
        result: {
          mime_type: captured.mimeType,
          data_base64: captured.base64,
          width: captured.width,
          height: captured.height,
          bytes: captured.bytes,
          captured_at_ms: capturedAtMs,
        },
      };
    } catch (err) {
      return {
        type: 'mcp_ui_response',
        req_id: reqId,
        ok: false,
        error_code: 'CAMERA_CAPTURE_FAILED',
        error: err instanceof Error ? err.message : String(err),
      };
    } finally {
      this.captureInFlight = false;
      this.onCameraNoticeChange({ visible: false, phase: 'idle', message: '' });
    }
  }
}
