//! Unified Integration Test Harness for LIVA Native Core
//!
//! Consolidates all integration test suites into a single test target,
//! dramatically reducing linking overhead and compilation footprint.

#![allow(unused_imports, unused_variables, unused_mut)]

pub mod common;

#[path = "suites/storage.rs"]
pub mod storage;

#[path = "suites/llm.rs"]
pub mod llm;

#[path = "suites/voice.rs"]
pub mod voice;

#[path = "suites/vision.rs"]
pub mod vision;

#[path = "suites/agent.rs"]
pub mod agent;

#[path = "suites/security.rs"]
pub mod security;

#[path = "suites/adversarial.rs"]
pub mod adversarial;

#[path = "suites/token_count.rs"]
pub mod token_count;

#[path = "suites/cup_server.rs"]
pub mod cup_server;

#[path = "suites/cup_win_net_tests.rs"]
pub mod cup_win_net_tests;

#[path = "suites/cup_mcp.rs"]
pub mod cup_mcp;

#[path = "suites/cup_announce.rs"]
pub mod cup_announce;

#[path = "suites/timer_tests.rs"]
pub mod timer_tests;
