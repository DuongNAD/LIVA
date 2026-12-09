/**
 * faceTrackingWorker.ts — Dedicated Web Worker for MediaPipe FaceLandmarker
 * =========================================================================
 * Runs MediaPipe face landmark detection off the main UI thread to protect 60+ FPS
 * Three.js rendering and eliminate UI jank (RSK-04).
 */
import {
  FaceLandmarker,
  FilesetResolver,
  type FaceLandmarkerResult,
} from "@mediapipe/tasks-vision";
import {
  estimateHeadPose,
  extractExpressions,
  defaultFaceData,
  type FaceTrackingData,
} from "../composables/useFaceTracking";

export type WorkerInMessage =
  | { type: "init"; wasmPath?: string; modelAssetPath?: string }
  | { type: "detect"; bitmap: ImageBitmap; timestamp: number }
  | { type: "dispose" };

export type WorkerOutMessage =
  | { type: "ready" }
  | { type: "result"; data: FaceTrackingData }
  | { type: "error"; error: string };

const workerScope = self as unknown as {
  postMessage(message: WorkerOutMessage): void;
  onmessage: ((e: MessageEvent<WorkerInMessage>) => void) | null;
  close(): void;
};

/**
 * Cầu cho MediaPipe chạy trong worker kiểu module (`new Worker(..., { type: "module" })`).
 *
 * MediaPipe nạp tệp loader của wasm bằng `importScripts`; worker module không có hàm đó nên nó
 * gọi `self.import(url)` rồi đọc `self.ModuleFactory`. Thiếu cầu này thì khởi tạo báo
 * `self.import is not a function`, bộ dò mặt không bao giờ chạy, trang Cốc kẹt ở "Đang quan sát…"
 * (đo trên Pi 5 thật 09/12/2026, K74). Vì vậy:
 * - nạp bản loader dạng ES module (`forVisionTasks(path, true)` → `vision_wasm_module_internal.js`),
 *   bản này `export default` hàm khởi tạo thay vì gán biến toàn cục;
 * - đặt `custom_dbg` toàn cục: bản module khai báo hàm này bên trong một khối `if`, ở chế độ
 *   strict của ES module nó không dùng được ngoài khối, lần gọi đầu báo `custom_dbg is not defined`.
 */
export interface MediaPipeModuleWorkerScope {
  import?: (url: string) => Promise<void>;
  ModuleFactory?: unknown;
  custom_dbg?: (text: string) => void;
}

export function installMediaPipeModuleWorkerShim(scope: MediaPipeModuleWorkerScope): void {
  if (typeof scope.custom_dbg !== "function") {
    scope.custom_dbg = () => {};
  }
  scope.import = async (url: string) => {
    const loaded = (await import(/* @vite-ignore */ url)) as { default?: unknown };
    scope.ModuleFactory = loaded.default;
  };
}

installMediaPipeModuleWorkerShim(self as unknown as MediaPipeModuleWorkerScope);

let landmarker: FaceLandmarker | null = null;
let isInitializing = false;

async function initLandmarker(
  wasmPath = "/assets/wasm",
  modelAssetPath = "/assets/models/face_landmarker.task"
) {
  if (landmarker || isInitializing) return;
  isInitializing = true;
  try {
    // `true`: dùng loader dạng ES module, đi cùng cầu `installMediaPipeModuleWorkerShim` ở trên.
    const vision = await FilesetResolver.forVisionTasks(wasmPath, true);
    landmarker = await FaceLandmarker.createFromOptions(vision, {
      baseOptions: {
        modelAssetPath,
        delegate: "GPU",
      },
      runningMode: "IMAGE",
      numFaces: 1,
      outputFaceBlendshapes: true,
      outputFacialTransformationMatrixes: false,
    });
    workerScope.postMessage({ type: "ready" });
  } catch (err) {
    workerScope.postMessage({
      type: "error",
      error: err instanceof Error ? err.message : String(err),
    });
  } finally {
    isInitializing = false;
  }
}

workerScope.onmessage = async (e: MessageEvent<WorkerInMessage>) => {
  const msg = e.data;
  if (!msg) return;

  if (msg.type === "init") {
    await initLandmarker(msg.wasmPath, msg.modelAssetPath);
  } else if (msg.type === "detect") {
    const { bitmap } = msg;
    if (!landmarker) {
      if (typeof bitmap.close === "function") bitmap.close();
      // Vẫn trả lời "không thấy mặt": luồng chính đặt `workerBusy = true` khi gửi khung và chỉ
      // gỡ cờ khi nhận tin nhắn. Bỏ khung trong im lặng (khung tới trong lúc `init` đang chờ tải
      // wasm, hoặc sau khi `init` lỗi) thì cờ kẹt mãi, không khung nào được gửi nữa.
      workerScope.postMessage({
        type: "result",
        data: { ...defaultFaceData(), isDetected: false, confidence: 0 },
      });
      return;
    }

    try {
      const result: FaceLandmarkerResult = landmarker.detect(bitmap);
      if (typeof bitmap.close === "function") bitmap.close();

      if (result.faceLandmarks && result.faceLandmarks.length > 0) {
        const landmarks = result.faceLandmarks[0];
        const head = estimateHeadPose(landmarks);
        const expressions =
          result.faceBlendshapes && result.faceBlendshapes.length > 0
            ? extractExpressions(result.faceBlendshapes[0].categories)
            : defaultFaceData().expressions;

        workerScope.postMessage({
          type: "result",
          data: {
            isDetected: true,
            head,
            expressions,
            confidence: 0.95,
          },
        });
      } else {
        workerScope.postMessage({
          type: "result",
          data: {
            ...defaultFaceData(),
            isDetected: false,
            confidence: 0,
          },
        });
      }
    } catch (err) {
      if (typeof bitmap.close === "function") bitmap.close();
      workerScope.postMessage({
        type: "error",
        error: err instanceof Error ? err.message : String(err),
      });
    }
  } else if (msg.type === "dispose") {
    if (landmarker) {
      landmarker.close();
      landmarker = null;
    }
    workerScope.close();
  }
};
