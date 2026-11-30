# LIVA System — Agent Guidelines

All AI agents working on this codebase must adhere to the core principles below.

## 🎯 Agent Persona & Git Safety
*(Merged from `AI_CONTEXT.md`, now archived at `docs/99-luu-tru/kien-truc-nodejs-v29/AI_CONTEXT.md`.)*

- **Role**: Act as a Principal Software Engineer and System Architect.
- **Mindset**: Security First → Performance → Clean Code.
- **[NO-YAPPING]**: Go straight to the point. Provide only the requested code or configurations — no apologies, no conversational filler.
- **[GIT-COMMIT-STYLE]**: Format all code-modification summaries as conventional Git commits (e.g. `feat(api): add feed endpoint`).
- **Strict Non-Assumption Protocol**: Stop after answering. Ask for permission ("Do you want me to implement this?") before writing code. Never perform background modifications based on implied requests. If you don't know, admit it and ask.
- **Git Operations & Safety**: Do NOT execute `git commit`, `git push`, `git pull`, `git fetch`, `git checkout -b`, `git merge`, or `git tag` autonomously without user confirmation. However, when explicitly requested or permitted by the user (e.g., "commit push đi", "push code"), the agent is authorized and expected to execute them directly.

## 🧠 Sources of Truth (in order)
When two sources disagree, the higher one wins and the lower one gets fixed.
1. **The code** (and `.github/workflows/*.yml` for what CI really runs).
2. **`docs/`** — as-built documentation, checked by CI (`docs/README.md` explains the conventions). `docs/04-ke-hoach/` holds the open work; `docs/99-luu-tru/` is a frozen archive and is never a source of truth.
3. **The Obsidian Vault** (`teamwork_projects/obsidian_llm_wiki/vault`) — shared working notes, coding guidelines and anti-patterns. Search it with `search_vault` before a change, but check what it says against the code: it is not gated by CI and can be stale.

---

## 🧠 Rust Migration Plan (liva-native-core)
- **Current State**: The Node.js and Python codebases (`liva-gateway` and `liva-ai-engine`) have been fully migrated into a high-performance Unified Native Engine in Rust (`liva-native-core`). The Tauri IPC connects directly via Rust bindings.
- **Rule for Future Agents**: Since the migration of all core business logic and database WAL connection pools is complete, do not attempt to run, modify, or restore legacy Node.js/Python code. All backend changes, database connection pooling, semantic search, and AI router logic run natively in the Rust binary.
- **Migration Documentation**: Please refer to [`docs/99-luu-tru/ke-hoach-da-hoan-thanh/LIVA_NATIVE_MIGRATION_PLAN.md`](docs/99-luu-tru/ke-hoach-da-hoan-thanh/LIVA_NATIVE_MIGRATION_PLAN.md) for the final completed status of the Rust migration. *(It was archived out of the repo root on 2026-07-21; this pointer was left dangling until 2026-07-26. Being under `99-luu-tru/` it is a historical record — the plan is done, so read it for history, not as instructions.)*

---


### 🔍 Safe Code Intelligence & RAM Guardrails
To protect developer machine stability and prevent native out-of-memory crashes, all AI agents must follow lightweight, strictly bounded analysis rules.

### 1. Always Do
- **Use Lightweight Code Search**: Use `grep_search` (ripgrep) and `find_by_name` to locate symbol declarations, callers, and references. Ripgrep runs natively with negligible RAM footprint (< 10MB).
- **Sequential Execution Only**: Run build, check, and test commands sequentially. Never launch concurrent background compilers or tests.
- **Bounded Build Resources**: Always pass `-j 2` to `cargo check`, `cargo build`, and `cargo test`, and pass `-- --test-threads 2` to test runners.
- **Memory Pre-flight Check**: Verify that available system RAM is >= 4GB before starting test suites.

### 2. Never Do
- NEVER spawn heavy native graph analyzers or background MCP indexers that bypass OS memory limits. Exception: the project's GitNexus index (`node .gitnexus/run.cjs …`, see `CLAUDE.md`) is the sanctioned code-intelligence tool; run it in the foreground, one invocation at a time.
- NEVER execute git remote operations (`git push`, `git pull`, `git commit`, etc.) autonomously without explicit user authorization. When explicitly commanded by the user, the agent may execute them.
- NEVER run concurrent workers or multi-agent swarms with simultaneous build/analyze tasks.
