import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

// LIVA is dual-licensed under MIT OR Apache-2.0.
// These tests keep the license files, Cargo manifests, package.json manifests,
// README.md (including third-party and NC-trained model exceptions), and
// CONTRIBUTING.md aligned.
const CRATE_MANIFESTS = [
  "crates/liva-body-link/Cargo.toml",
  "crates/liva-body-sim/Cargo.toml",
  "crates/liva-core-types/Cargo.toml",
  "crates/liva-storage/Cargo.toml",
  "crates/liva-llm/Cargo.toml",
  "crates/liva-tools/Cargo.toml",
  "crates/liva-cua/Cargo.toml",
  "liva-native-core/Cargo.toml",
  "liva-desktop/src-tauri/Cargo.toml",
];

const PACKAGE_MANIFESTS = [
  "package.json",
  "liva-ui/package.json",
  "liva-desktop/package.json",
  "packages/liva-common/package.json",
  "packages/gh-pages-noop/package.json",
  "mobile_client/package.json",
  "teamwork_projects/obsidian_llm_wiki/package.json",
];

async function readRepoFile(relativePath) {
  return readFile(path.join(repoRoot, relativePath), "utf8");
}

test("the license files provide MIT, Apache-2.0, and a matching dual-license LICENSE notice", async () => {
  const [mit, apache, notice] = await Promise.all([
    readRepoFile("LICENSE-MIT"),
    readRepoFile("LICENSE-APACHE"),
    readRepoFile("LICENSE"),
  ]);

  assert.match(mit, /^MIT License/);
  assert.match(mit, /Copyright \(c\) 2026 DuongNAD/);
  assert.match(mit, /Permission is hereby granted, free of charge/);
  assert.match(apache, /Apache License\s+Version 2\.0, January 2004/);

  assert.match(notice, /MIT License.*LICENSE-MIT/i);
  assert.match(notice, /Apache License, Version 2\.0.*LICENSE-APACHE/i);
  assert.match(notice, /Third-Party/i);
  assert.match(notice, /ACAV100M/i);
  assert.match(notice, /wake_liva_en_v3/);
  assert.doesNotMatch(notice, /Personal & Internal Use License/i);
  assert.doesNotMatch(notice, /STRICTLY PROHIBITED[\s\S]*Redistributing/i);
  assert.doesNotMatch(notice, /\bQD-/);
});

test("every workspace Cargo manifest declares MIT OR Apache-2.0", async () => {
  for (const manifest of CRATE_MANIFESTS) {
    const text = await readRepoFile(manifest);
    assert.match(text, /^license\s*=\s*"MIT OR Apache-2\.0"\s*$/m, manifest);
  }
});

test("every workspace package.json declares MIT OR Apache-2.0", async () => {
  for (const manifest of PACKAGE_MANIFESTS) {
    const pkg = JSON.parse(await readRepoFile(manifest));
    assert.equal(pkg.license, "MIT OR Apache-2.0", manifest);
  }
});

test("README states the open license, third-party exceptions, and NC model exclusion", async () => {
  const readme = await readRepoFile("README.md");

  assert.match(readme, /\(LICENSE-MIT\)/);
  assert.match(readme, /\(LICENSE-APACHE\)/);
  assert.match(readme, /Third-party models and assets/i);
  assert.match(readme, /ACAV100M/i);
  assert.match(readme, /wake_liva_en_v3/);
  assert.match(readme, /must not be redistributed publicly/i);
  assert.doesNotMatch(readme, /Personal & Internal Use License/i);
  assert.doesNotMatch(readme, /public redistribution[^.\n]*strictly prohibited/i);
  assert.doesNotMatch(readme, /\bQD-/);
});

test("CONTRIBUTING accepts forks and pull requests under the open license", async () => {
  const policy = await readRepoFile("CONTRIBUTING.md");

  assert.match(policy, /feedback, issue reports and pull requests are welcome/i);
  assert.match(policy, /\(LICENSE-MIT\)/);
  assert.match(policy, /\(LICENSE-APACHE\)/);
  assert.match(policy, /any contribution you intentionally submit[\s\S]*dual-licensed as above/i);
  assert.match(policy, /ACAV100M/i);
  assert.doesNotMatch(policy, /not accepted/i);
  assert.doesNotMatch(policy, /Personal & Internal Use License/i);
});
