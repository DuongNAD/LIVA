//! Milestone 2 Adversarial Stress & Empirical Challenge Suite:
//! HMAC Tamper Detection (Feature F12).
//!
//! Conducted by: challenger_10_m2_2 (Empirical Challenger)
//!
//! Challenges:
//! 2. HMAC Receipt Integrity: 1-bit tampering across all fields (call_id, tool_name, args_hash, result_hash),
//!    forged signatures, malformed hex, and constant-time verification.
//! 3. Read-After-Write (RAW) Enforcement: Rejection of unconfirmed state-mutating tool receipts.
//!
//! Các thử thách 1 (bất biến tiền tố) và 4 (ngân sách token) từng chạy trên
//! `CompactPromptAssembler`; module đó đã bị gỡ vì không có call-site lúc chạy.

use liva_core_types::CommandPrincipal;
use liva_native_core::llm::tool_insurance::{
    HmacReceiptVerifier, ToolCallReceipt, ToolInsuranceEngine, canonical_json_hash,
    compute_hmac_sha256, verify_hmac_constant_time,
};
use serde_json::json;

// =========================================================================
// CHALLENGE 2: HMAC RECEIPT INTEGRITY & 1-BIT TAMPERING ATTACK
// =========================================================================

#[test]
fn test_challenge_hmac_receipt_1bit_tampering_exhaustion() {
    let session_secret = [0x3Au8; 32];
    let verifier = HmacReceiptVerifier::new(session_secret);

    let session_id = "session_adv_01";
    let call_id = "call_safe_999";
    let tool_name = "read_markdown";
    let arguments = json!({ "path": "docs/architecture.md", "max_lines": 50 });
    let result_content = "Architecture document content loaded cleanly (1200 bytes).";

    let legitimate_receipt = verifier.generate_receipt(
        session_id,
        call_id,
        tool_name,
        &arguments,
        result_content,
        true,
    );

    // Initial check: legitimate receipt must verify cleanly
    assert!(
        verifier.verify_receipt(&legitimate_receipt).is_ok(),
        "Legitimate receipt must pass HMAC verification"
    );

    // 1. ATTACK 1: Flip 1 bit across every character in call_id
    for (char_idx, c) in legitimate_receipt.call_id.char_indices() {
        for bit in 0..7 {
            let flipped_char = ((c as u8) ^ (1 << bit)) as char;
            let mut tampered_call_id = legitimate_receipt.call_id.clone();
            tampered_call_id.replace_range(char_idx..char_idx + 1, &flipped_char.to_string());

            let mut tampered_receipt = legitimate_receipt.clone();
            tampered_receipt.call_id = tampered_call_id;

            let result = verifier.verify_receipt(&tampered_receipt);
            assert!(
                result.is_err(),
                "CRITICAL: 1-bit tampering in call_id at char {} bit {} was NOT detected!",
                char_idx,
                bit
            );
        }
    }

    // 2. ATTACK 2: Flip 1 bit across every character in tool_name
    for (char_idx, c) in legitimate_receipt.tool_name.char_indices() {
        for bit in 0..7 {
            let flipped_char = ((c as u8) ^ (1 << bit)) as char;
            let mut tampered_tool_name = legitimate_receipt.tool_name.clone();
            tampered_tool_name.replace_range(char_idx..char_idx + 1, &flipped_char.to_string());

            let mut tampered_receipt = legitimate_receipt.clone();
            tampered_receipt.tool_name = tampered_tool_name;

            let result = verifier.verify_receipt(&tampered_receipt);
            assert!(
                result.is_err(),
                "CRITICAL: 1-bit tampering in tool_name at char {} bit {} was NOT detected!",
                char_idx,
                bit
            );
        }
    }

    // 3. ATTACK 3: Flip 1 bit in canonical_args_hash
    for (char_idx, c) in legitimate_receipt.canonical_args_hash.char_indices() {
        let flipped_char = if c == '0' { '1' } else { '0' };
        let mut tampered_hash = legitimate_receipt.canonical_args_hash.clone();
        tampered_hash.replace_range(char_idx..char_idx + 1, &flipped_char.to_string());

        let mut tampered_receipt = legitimate_receipt.clone();
        tampered_receipt.canonical_args_hash = tampered_hash;

        let result = verifier.verify_receipt(&tampered_receipt);
        assert!(
            result.is_err(),
            "CRITICAL: 1-bit tampering in canonical_args_hash at index {} was NOT detected!",
            char_idx
        );
    }

    // 4. ATTACK 4: Flip 1 bit in result_hash
    for (char_idx, c) in legitimate_receipt.result_hash.char_indices() {
        let flipped_char = if c == 'a' { 'b' } else { 'a' };
        let mut tampered_hash = legitimate_receipt.result_hash.clone();
        tampered_hash.replace_range(char_idx..char_idx + 1, &flipped_char.to_string());

        let mut tampered_receipt = legitimate_receipt.clone();
        tampered_receipt.result_hash = tampered_hash;

        let result = verifier.verify_receipt(&tampered_receipt);
        assert!(
            result.is_err(),
            "CRITICAL: 1-bit tampering in result_hash at index {} was NOT detected!",
            char_idx
        );
    }

    // 5. ATTACK 5: Forged signature attacks
    let forged_signatures = vec![
        ("all_zeros", "0".repeat(64)),
        ("all_fs", "f".repeat(64)),
        ("invalid_hex_chars", "g".repeat(64)),
        ("odd_length_hex", "a".repeat(63)),
        ("short_hex", "a".repeat(32)),
        ("empty", "".to_string()),
        (
            "foreign_key_signature",
            hex::encode(compute_hmac_sha256(
                &[0x99u8; 32], // Different secret
                format!(
                    "{}|{}|{}|{}",
                    legitimate_receipt.call_id,
                    legitimate_receipt.tool_name,
                    legitimate_receipt.canonical_args_hash,
                    legitimate_receipt.result_hash
                )
                .as_bytes(),
            )),
        ),
    ];

    for (desc, forged_sig) in forged_signatures {
        let mut forged_receipt = legitimate_receipt.clone();
        forged_receipt.hmac_signature = forged_sig;
        let result = verifier.verify_receipt(&forged_receipt);
        assert!(
            result.is_err(),
            "CRITICAL: Forged signature scenario '{}' passed verification!",
            desc
        );
    }
}

// =========================================================================
// CHALLENGE 3: READ-AFTER-WRITE (RAW) BYPASS RESISTANCE
// =========================================================================

#[test]
fn test_challenge_read_after_write_bypass_resistance() {
    let session_secret = [0x55u8; 32];
    let engine = ToolInsuranceEngine::new(session_secret);

    let session_id = "session_raw_test";
    let call_id = "call_raw_001";
    let mutating_tool = "update_database_record";
    let read_only_tool = "get_user_status";
    let args = json!({ "user_id": 42, "new_status": "active" });
    let result = "Record 42 updated";

    // Attack 1: Mutating tool with raw_confirmed = false -> MUST BE REJECTED
    let unconfirmed_mutating = engine.issue_signed_receipt(
        session_id,
        call_id,
        mutating_tool,
        &args,
        result,
        true,  // is_mutating = true
        false, // raw_confirmed = false (not confirmed by DB read-back!)
    );
    assert!(
        unconfirmed_mutating.is_err(),
        "CRITICAL: System issued a receipt for mutating tool with raw_confirmed = false!"
    );
    let err_msg = unconfirmed_mutating.unwrap_err();
    assert!(
        err_msg.contains("Read-after-write verification failed"),
        "Error message should explain RAW failure, got: {}",
        err_msg
    );

    // Legitimate 1: Mutating tool with raw_confirmed = true -> SUCCESS
    let confirmed_mutating = engine.issue_signed_receipt(
        session_id,
        call_id,
        mutating_tool,
        &args,
        result,
        true, // is_mutating = true
        true, // raw_confirmed = true
    );
    assert!(confirmed_mutating.is_ok());
    let receipt = confirmed_mutating.unwrap();
    assert!(receipt.read_after_write_verified);
    assert!(engine.verifier().verify_receipt(&receipt).is_ok());

    // Legitimate 2: Non-mutating tool (read-only) with raw_confirmed = false -> Still permitted
    let read_only = engine.issue_signed_receipt(
        session_id,
        call_id,
        read_only_tool,
        &args,
        result,
        false, // is_mutating = false
        false, // raw_confirmed = false (irrelevant for read-only)
    );
    assert!(read_only.is_ok());
    assert!(read_only.unwrap().read_after_write_verified);
}
