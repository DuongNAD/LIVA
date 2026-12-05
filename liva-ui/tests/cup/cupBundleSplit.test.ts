import { describe, it, expect } from 'vitest';
import { readFileSync, existsSync } from 'node:fs';
import { resolve } from 'node:path';

const UI_ROOT = resolve(__dirname, '../..');

function readUiFile(relPath: string): string {
  return readFileSync(resolve(UI_ROOT, relPath), 'utf8');
}

/**
 * Matches static runtime (non-type-only) ES imports from a given module specifier.
 * `import type ... from '...'` is erased at compile time and allowed;
 * `import { ... } from '...'` or `import * as ... from '...'` is NOT allowed for heavy lazy chunks.
 */
function hasStaticValueImport(source: string, specifier: string): boolean {
  const escaped = specifier.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const pattern = new RegExp(
    `^\\s*import\\s+(?!type\\b)[^;]*?\\bfrom\\s*['"]${escaped}['"]`,
    'gm',
  );
  return pattern.test(source);
}

describe('K17 CUP-BUNDLE-SIZE — cup.html stays isolated from heavy unused main-thread bundles', () => {
  it('useAvatarWorkerBridge.ts keeps three, @pixiv/three-vrm, and use3DModel out of static main-thread imports', () => {
    const src = readUiFile('src/composables/useAvatarWorkerBridge.ts');
    expect(hasStaticValueImport(src, 'three')).toBe(false);
    expect(hasStaticValueImport(src, '@pixiv/three-vrm')).toBe(false);
    expect(hasStaticValueImport(src, './use3DModel')).toBe(false);
    expect(src).toMatch(/import\(\s*['"]\.\/use3DModel['"]\s*\)/);
  });

  it('useFaceTracking.ts lazy-loads @mediapipe/tasks-vision only on inline fallback', () => {
    const src = readUiFile('src/composables/useFaceTracking.ts');
    expect(hasStaticValueImport(src, '@mediapipe/tasks-vision')).toBe(false);
    expect(src).toMatch(/import\(\s*['"]@mediapipe\/tasks-vision['"]\s*\)/);
  });

  it('cup entry points never import Dashboard, Pixi/Live2D, or Tauri platform runtime', () => {
    const cupMain = readUiFile('src/cup/cup-main.ts');
    const cupApp = readUiFile('src/cup/CupApp.vue');
    for (const src of [cupMain, cupApp]) {
      expect(src).not.toMatch(/components\/dashboard\//);
      expect(src).not.toMatch(/pixi\.js|pixi-live2d-display|Live2DEngine/);
      expect(src).not.toMatch(/@tauri-apps\//);
    }
  });

  it('built dist/cup.html (when present) does not preload vendor-three, vendor-ai, vendor-pixi, or dashboard', () => {
    const cupHtmlPath = resolve(UI_ROOT, 'dist/cup.html');
    if (!existsSync(cupHtmlPath)) {
      return;
    }
    const html = readFileSync(cupHtmlPath, 'utf8');
    expect(html).not.toMatch(/vendor-three-/);
    expect(html).not.toMatch(/vendor-ai-/);
    expect(html).not.toMatch(/vendor-pixi-/);
    expect(html).not.toMatch(/dashboard-/);
    expect(html).not.toMatch(/use3DModel-/);
    expect(html).toMatch(/cup-[A-Za-z0-9_-]+\.js/);
  });
});
