/**
 * cupAudioBridge.ts — Cầu nối payload Body Link v1 sang player & avatar của liva-ui
 * =================================================================================
 * - Chuyển `SPEAKER_OUT` (`i16 LE`) của Body Link sang payload `f32 LE` cho `useSpeakerPlayback`.
 * - Chuyển `VISEME` (`t_ms`, `visemes`) sang `VisemeCue[]` (`tMs`) cho `phonemeLipSync`/`VRMEngine`.
 * - Ánh xạ `BrainState` (`STATE`) sang trạng thái viền sáng cục bộ để nối `useAvatarRimState` khi #35 vào main.
 */

import { ref } from 'vue';
import type { VisemeCue } from '../utils/speakerFrame';
import type {
  BodyLinkVisemeCue,
  BrainState,
  SpeakerOutData,
} from './bodyLinkCodec';

export type CupRimState = 'idle' | 'listen' | 'think' | 'speak';

const cupRimStateRef = ref<CupRimState>('idle');
const rimListeners = new Set<(state: CupRimState) => void>();

/** Ánh xạ trạng thái pipeline từ khung `STATE` Body Link v1 sang trạng thái viền sáng avatar. */
export function mapBrainStateToRimState(state: BrainState): CupRimState {
  switch (state) {
    case 'listening':
      return 'listen';
    case 'thinking':
      return 'think';
    case 'speaking':
      return 'speak';
    case 'idle':
    case 'interrupted':
      return 'idle';
  }
}

/**
 * Cập nhật trạng thái viền sáng cục bộ cho chế độ Cốc.
 * Khi PR #35 (`useAvatarRimState`) vào `main`, chuyển hook này nối thẳng sang `setAvatarRimState`.
 */
export function setCupRimState(next: CupRimState): void {
  cupRimStateRef.value = next;
  for (const listener of rimListeners) {
    listener(next);
  }
}

export function getCupRimState(): CupRimState {
  return cupRimStateRef.value;
}

export function onCupRimStateChange(listener: (state: CupRimState) => void): () => void {
  rimListeners.add(listener);
  return () => rimListeners.delete(listener);
}

/** Chuyển danh sách viseme Body Link (`t_ms`) sang định dạng `VisemeCue` (`tMs`) của `liva-ui`. */
export function mapBodyLinkVisemes(visemes: BodyLinkVisemeCue[]): VisemeCue[] {
  return visemes.map((cue) => ({
    v: cue.v,
    tMs: cue.t_ms,
  }));
}

/**
 * Chuyển `SpeakerOut` (`i16 LE` chuẩn Body Link v1) thành payload nhị phân `[turn_epoch u32 LE][sample_rate u32 LE][f32 LE...]`
 * tương thích `useSpeakerPlayback().enqueueSpeakerPayload()`.
 */
export function encodeSpeakerPayloadFromBodyLink(chunk: SpeakerOutData): Uint8Array<ArrayBuffer> {
  const sampleCount = chunk.samples.length;
  const out = new Uint8Array(8 + sampleCount * 4);
  const view = new DataView(out.buffer);
  view.setUint32(0, chunk.turn_epoch >>> 0, true);
  view.setUint32(4, chunk.sample_rate >>> 0, true);

  for (let i = 0; i < sampleCount; i += 1) {
    const s = chunk.samples[i];
    const normalized = Math.max(-1, Math.min(1, s / 32768));
    view.setFloat32(8 + i * 4, normalized, true);
  }
  return out;
}
