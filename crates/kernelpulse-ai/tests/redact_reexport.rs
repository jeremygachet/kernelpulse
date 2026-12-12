//! `kernelpulse_ai::redact` re-exports the core module (moved here from the core contract tests so
//! that `kernelpulse-core` does not need `kernelpulse-ai` as a dev-dependency, which was a cycle).

use kernelpulse_core::redact::{redact_args, redact_for_storage, redact_home};

#[test]
fn redact_lives_in_core_and_ai_reexports() {
    let args: Vec<String> = ["tool", "--password", "hunter2", "--api-key=abc"]
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        kernelpulse_ai::redact::redact_args(&args),
        redact_args(&args)
    );
    assert_eq!(
        kernelpulse_ai::redact::redact_home("/home/alice/bin/x"),
        redact_home("/home/alice/bin/x")
    );
    let cmd = "tool --token abc --port 80";
    assert_eq!(
        kernelpulse_ai::redact::redact_for_storage(cmd),
        redact_for_storage(cmd)
    );
    assert!(!redact_args(&args).join(" ").contains("hunter2"));
}
