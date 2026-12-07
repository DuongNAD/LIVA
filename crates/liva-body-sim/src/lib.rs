#![forbid(unsafe_code)]
//! `liva-body-sim` — Bộ giả lập LIVA (`liva-sim`) chạy trên mọi hệ điều hành dùng chính
//! crate giao thức `liva-body-link` (M15-B3).

pub mod client;
pub mod mcp;
pub mod server;
pub mod wav;
pub mod wire;

pub use client::SimClient;
pub use mcp::{SimCupMcpConfig, SimCupMcpHandle, spawn_sim_cup_mcp};
pub use server::{SimConfig, SimServer, SimStats};
pub use wav::{WavAudio, encode_wav_pcm16_mono, parse_wav_pcm16_mono, synthesize_demo_reply_wav};
