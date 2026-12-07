import { ref } from 'vue';

export type FontSizeLevel = 'small' | 'medium' | 'large';

export interface FontSizeOption {
  id: FontSizeLevel;
  scale: number;
  basePx: string;
  rootPx: string;
  labelKey: 'set_font_size_small' | 'set_font_size_medium' | 'set_font_size_large';
}

export const FONT_SIZE_STORAGE_KEY = 'liva_ui_font_size';
export const DEFAULT_FONT_SIZE: FontSizeLevel = 'medium';

export const FONT_SIZE_OPTIONS: readonly FontSizeOption[] = [
  { id: 'small', scale: 0.9, basePx: '12.6px', rootPx: '14.4px', labelKey: 'set_font_size_small' },
  { id: 'medium', scale: 1, basePx: '14px', rootPx: '16px', labelKey: 'set_font_size_medium' },
  { id: 'large', scale: 1.15, basePx: '16.1px', rootPx: '18.4px', labelKey: 'set_font_size_large' },
] as const;

const FONT_SIZE_MAP: Record<FontSizeLevel, FontSizeOption> = {
  small: FONT_SIZE_OPTIONS[0],
  medium: FONT_SIZE_OPTIONS[1],
  large: FONT_SIZE_OPTIONS[2],
};

export function normalizeFontSize(raw: unknown): FontSizeLevel {
  if (raw === 'small' || raw === 'medium' || raw === 'large') {
    return raw;
  }
  return DEFAULT_FONT_SIZE;
}

export function readStoredFontSize(): FontSizeLevel {
  if (typeof localStorage === 'undefined') {
    return DEFAULT_FONT_SIZE;
  }
  try {
    return normalizeFontSize(localStorage.getItem(FONT_SIZE_STORAGE_KEY));
  } catch {
    return DEFAULT_FONT_SIZE;
  }
}

export function applyFontSizeToDocument(level: FontSizeLevel): FontSizeOption {
  const opt = FONT_SIZE_MAP[normalizeFontSize(level)];
  if (typeof document !== 'undefined' && document.documentElement) {
    const root = document.documentElement;
    root.style.setProperty('--liva-font-scale', String(opt.scale));
    root.style.setProperty('--liva-font-size-base', opt.basePx);
    root.style.setProperty('--liva-root-font-size', opt.rootPx);
    root.setAttribute('data-font-size', opt.id);
  }
  return opt;
}

const currentFontSize = ref<FontSizeLevel>(readStoredFontSize());

export function initFontSize(): FontSizeLevel {
  const stored = readStoredFontSize();
  currentFontSize.value = stored;
  applyFontSizeToDocument(stored);
  return stored;
}

export function setFontSize(level: FontSizeLevel): FontSizeOption {
  const normalized = normalizeFontSize(level);
  currentFontSize.value = normalized;
  if (typeof localStorage !== 'undefined') {
    try {
      localStorage.setItem(FONT_SIZE_STORAGE_KEY, normalized);
    } catch {
      // Ignore storage quota or private mode restrictions
    }
  }
  return applyFontSizeToDocument(normalized);
}

/**
 * Listens for cross-window `localStorage` changes so switching font size in
 * Dashboard Settings immediately updates open Widget / Cup windows too.
 */
export function attachFontSizeStorageSync(): () => void {
  if (typeof window === 'undefined') {
    return () => {};
  }
  const onStorage = (event: StorageEvent) => {
    if (event.key === FONT_SIZE_STORAGE_KEY) {
      const next = normalizeFontSize(event.newValue);
      currentFontSize.value = next;
      applyFontSizeToDocument(next);
    }
  };
  window.addEventListener('storage', onStorage);
  return () => window.removeEventListener('storage', onStorage);
}

export function useFontSize() {
  return {
    fontSize: currentFontSize,
    options: FONT_SIZE_OPTIONS,
    initFontSize,
    setFontSize,
  };
}
