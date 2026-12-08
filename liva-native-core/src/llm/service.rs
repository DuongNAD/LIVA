//! Đầu mối LLM trong [`crate::AppState`].
//!
//! `f041c08` đổi `AppState.llm` từ `Mutex<LlamaRouterManager>` sang
//! [`liva_llm::LlmActorHandle`] nhưng không để lại đường nào nạp model vào
//! engine của actor: mọi đường "nạp" chỉ còn ghi metadata, nên actor trả về
//! `"Simulated response to: <prompt>"` cho mọi câu hỏi (đo lại 10/10/2026 trên
//! build debug). `LlmService` giữ cả hai thứ: actor cho các lệnh sinh văn bản
//! xếp hàng theo ưu tiên, và chính engine đó — dùng chung sau một `Mutex` — cho
//! những việc cần model thật: nạp/tráo model, sinh có ngân sách prompt, hỏi
//! kèm ảnh.

use super::LlamaRouterManager;
use crate::governor::VisualGovernor;
use std::sync::Arc;

/// Engine llama.cpp dùng chung giữa actor và các lệnh cần model.
pub type SharedRouter = Arc<tokio::sync::Mutex<LlamaRouterManager>>;

/// Kết quả một nhịp kiểm tra/giải phóng projector thị giác (`mmproj` / `MtmdContext`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VlmUnloadOutcome {
    /// Đã giải phóng thật `MtmdContext` (gọi `mtmd_free`, trả RAM và VRAM).
    Unloaded,
    /// Projector thị giác chưa được nạp hoặc đã giải phóng trước đó.
    AlreadyUnloaded,
    /// `VisualGovernor` đang Active hoặc còn trong cửa sổ Cooldown → không gỡ.
    SkippedByGovernor,
    /// Mutex `LlamaRouterManager` đang bận (đang sinh văn bản/thị giác) → bỏ qua không chặn.
    RouterBusy,
    /// State kiểm thử dựng từ actor giả, không gắn engine llama.cpp thật.
    NoRouter,
}

/// Lõi thuần của K87 (N74): chỉ lấy `T` (thực tế là `MtmdContext`) ra khỏi `slot`
/// để giải phóng khi `VisualGovernor::should_unload_vlm()` trả `true`.
///
/// Tách phần lấy ra (`slot.take()`) khỏi phần `drop` để gọi `mtmd_free` bên ngoài
/// mutex router và để test vòng đời chạy tất định cả trên CI không có GPU/GGUF.
pub fn reclaim_vlm_slot_if_idle<T>(
    gov: &VisualGovernor,
    slot: &mut Option<T>,
) -> (VlmUnloadOutcome, Option<T>) {
    if !gov.should_unload_vlm() {
        return (VlmUnloadOutcome::SkippedByGovernor, None);
    }
    match slot.take() {
        Some(projector) => (VlmUnloadOutcome::Unloaded, Some(projector)),
        None => (VlmUnloadOutcome::AlreadyUnloaded, None),
    }
}

#[derive(Clone)]
pub struct LlmService {
    actor: liva_llm::LlmActorHandle,
    router: Option<SharedRouter>,
}

impl LlmService {
    pub fn new(actor: liva_llm::LlmActorHandle, router: SharedRouter) -> Self {
        Self {
            actor,
            router: Some(router),
        }
    }

    /// Engine thật; `None` với state kiểm thử dựng từ một actor giả.
    pub fn router(&self) -> Option<&SharedRouter> {
        self.router.as_ref()
    }

    /// Như [`Self::router`] nhưng trả lỗi chuẩn "No model loaded" khi không có engine.
    pub fn require_router(&self) -> Result<SharedRouter, String> {
        self.router
            .clone()
            .ok_or_else(|| super::engine::ERR_NO_MODEL.to_string())
    }

    /// Kiểm tra nhanh (không chặn) xem projector thị giác (`engine.mtmd`) hiện có đang nạp không.
    /// Trả `None` khi không có router hoặc router đang bị khoá bởi lượt suy luận khác.
    pub fn is_vlm_projector_loaded(&self) -> Option<bool> {
        let router = self.router.as_ref()?;
        let mgr = router.try_lock().ok()?;
        Some(mgr.engine.as_ref().is_some_and(|e| e.mtmd.is_some()))
    }

    /// Thử giải phóng đồng bộ projector thị giác (`engine.mtmd`) khỏi RAM/VRAM khi
    /// `gov.should_unload_vlm()` trả `true`. Không chặn nếu router đang bận.
    ///
    /// Giữ nguyên `mmproj_path`, `engine.model` và `engine.context` để lượt
    /// `vision:ask` kế tiếp tự nạp lại `MtmdContext` sạch sẽ.
    pub fn try_unload_vlm_projector_guarded(&self, gov: &VisualGovernor) -> VlmUnloadOutcome {
        if !gov.should_unload_vlm() {
            return VlmUnloadOutcome::SkippedByGovernor;
        }
        let Some(router) = self.router.as_ref() else {
            return VlmUnloadOutcome::NoRouter;
        };
        let (outcome, taken) = {
            let Ok(mut mgr) = router.try_lock() else {
                return VlmUnloadOutcome::RouterBusy;
            };
            match mgr.engine.as_mut() {
                Some(engine) => reclaim_vlm_slot_if_idle(gov, &mut engine.mtmd),
                None => (VlmUnloadOutcome::AlreadyUnloaded, None),
            }
        };
        // Drop `MtmdContext` (`mtmd_free`) NGOÀI mutex router để không giữ khoá khi giải phóng VRAM.
        drop(taken);
        outcome
    }

    /// Phiên bản bất đồng bộ của [`Self::try_unload_vlm_projector_guarded`]:
    /// đẩy `drop(MtmdContext)` (`mtmd_free` / `cudaFree`) sang `spawn_blocking`
    /// để không chặn luồng worker Tokio.
    pub async fn unload_vlm_projector_guarded(&self, gov: &VisualGovernor) -> VlmUnloadOutcome {
        if !gov.should_unload_vlm() {
            return VlmUnloadOutcome::SkippedByGovernor;
        }
        let Some(router) = self.router.as_ref() else {
            return VlmUnloadOutcome::NoRouter;
        };
        let (outcome, taken) = {
            let Ok(mut mgr) = router.try_lock() else {
                return VlmUnloadOutcome::RouterBusy;
            };
            match mgr.engine.as_mut() {
                Some(engine) => reclaim_vlm_slot_if_idle(gov, &mut engine.mtmd),
                None => (VlmUnloadOutcome::AlreadyUnloaded, None),
            }
        };
        if let Some(mtmd_ctx) = taken {
            let _ = tokio::task::spawn_blocking(move || {
                drop(mtmd_ctx);
            })
            .await;
        }
        outcome
    }
}

impl std::ops::Deref for LlmService {
    type Target = liva_llm::LlmActorHandle;

    fn deref(&self) -> &Self::Target {
        &self.actor
    }
}

impl From<liva_llm::LlmActorHandle> for LlmService {
    fn from(actor: liva_llm::LlmActorHandle) -> Self {
        Self {
            actor,
            router: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    struct DropSpy(Arc<AtomicBool>);

    impl Drop for DropSpy {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn k87_vong_doi_go_hoi_nap_lai_projector_voi_drop_spy() {
        let gov = VisualGovernor::new(Duration::from_millis(40));

        // Giả lập lượt vision:ask #1: chiếm slot, nạp projector lần 1
        gov.acquire_visual_slot();
        let dropped_1 = Arc::new(AtomicBool::new(false));
        let mut slot = Some(DropSpy(Arc::clone(&dropped_1)));

        // Đang Active -> tuyệt đối KHÔNG được gỡ
        let (o1, t1) = reclaim_vlm_slot_if_idle(&gov, &mut slot);
        assert_eq!(o1, VlmUnloadOutcome::SkippedByGovernor);
        assert!(t1.is_none());
        assert!(slot.is_some());
        assert!(!dropped_1.load(Ordering::SeqCst));

        // Nhả slot -> vào Cooldown -> vẫn chưa được gỡ
        gov.release_visual_slot();
        let (o2, t2) = reclaim_vlm_slot_if_idle(&gov, &mut slot);
        assert_eq!(o2, VlmUnloadOutcome::SkippedByGovernor);
        assert!(t2.is_none());
        assert!(!dropped_1.load(Ordering::SeqCst));

        // Hết cooldown -> should_unload_vlm() == true -> gỡ và gọi Drop thật
        std::thread::sleep(Duration::from_millis(60));
        let (o3, t3) = reclaim_vlm_slot_if_idle(&gov, &mut slot);
        assert_eq!(o3, VlmUnloadOutcome::Unloaded);
        assert!(slot.is_none(), "slot phải về None ngay khi gỡ");
        assert!(t3.is_some(), "phải trả đối tượng ra ngoài khoá để drop");
        drop(t3);
        assert!(
            dropped_1.load(Ordering::SeqCst),
            "Drop (tương ứng mtmd_free) phải đã chạy thật"
        );

        // Gọi gỡ lần nữa khi đã rỗng -> idempotent AlreadyUnloaded
        let (o4, t4) = reclaim_vlm_slot_if_idle(&gov, &mut slot);
        assert_eq!(o4, VlmUnloadOutcome::AlreadyUnloaded);
        assert!(t4.is_none());

        // Lượt vision:ask #2: chiếm slot trở lại -> tự nạp lại projector sạch
        gov.acquire_visual_slot();
        let dropped_2 = Arc::new(AtomicBool::new(false));
        slot = Some(DropSpy(Arc::clone(&dropped_2)));
        let (o5, _) = reclaim_vlm_slot_if_idle(&gov, &mut slot);
        assert_eq!(o5, VlmUnloadOutcome::SkippedByGovernor);
        assert!(!dropped_2.load(Ordering::SeqCst));

        // Hết lượt #2 và hết cooldown -> gỡ sạch lần 2
        gov.release_visual_slot();
        std::thread::sleep(Duration::from_millis(60));
        let (o6, t6) = reclaim_vlm_slot_if_idle(&gov, &mut slot);
        assert_eq!(o6, VlmUnloadOutcome::Unloaded);
        drop(t6);
        assert!(dropped_2.load(Ordering::SeqCst));
        assert!(slot.is_none());
    }

    #[tokio::test]
    async fn k87_unload_khong_chan_khi_router_dang_ban_va_xu_ly_no_router() {
        let gov = VisualGovernor::new(Duration::from_millis(20));

        // 1. State không gắn router (`LlmService::from(handle)`)
        let (tx0, rx0) = tokio::sync::mpsc::channel(4);
        let no_router = LlmService::from(liva_llm::LlmActorHandle::new(tx0));
        drop(rx0);
        assert_eq!(no_router.is_vlm_projector_loaded(), None);
        assert_eq!(
            no_router.unload_vlm_projector_guarded(&gov).await,
            VlmUnloadOutcome::NoRouter
        );
        gov.acquire_visual_slot();
        assert_eq!(
            no_router.unload_vlm_projector_guarded(&gov).await,
            VlmUnloadOutcome::SkippedByGovernor
        );
        gov.release_visual_slot();
        tokio::time::sleep(Duration::from_millis(35)).await;

        // 2. Có router nhưng đang bị khoá bởi lượt suy luận -> trả RouterBusy ngay không treo
        let router = Arc::new(tokio::sync::Mutex::new(
            LlamaRouterManager::new(2048, 0).expect("new router manager"),
        ));
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let handle = liva_llm::LlmActorHandle::new(tx);
        drop(rx);
        let svc = LlmService::new(handle, Arc::clone(&router));

        let _busy_guard = router.lock().await;
        assert_eq!(svc.is_vlm_projector_loaded(), None);
        let outcome = tokio::time::timeout(
            Duration::from_millis(500),
            svc.unload_vlm_projector_guarded(&gov),
        )
        .await
        .expect("không được chặn khi router đang bận");
        assert_eq!(outcome, VlmUnloadOutcome::RouterBusy);
        drop(_busy_guard);

        // Nhả khoá router (engine đang None) -> trả AlreadyUnloaded sạch
        assert_eq!(svc.is_vlm_projector_loaded(), Some(false));
        assert_eq!(
            svc.unload_vlm_projector_guarded(&gov).await,
            VlmUnloadOutcome::AlreadyUnloaded
        );
    }
}
