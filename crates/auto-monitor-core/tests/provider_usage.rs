use auto_monitor_core::provider_usage::{parse, UsageMeter};
use serde_json::json;

#[test]
fn counts_terminal_usage_without_trusting_assistant_text_or_adding_codex_cache_twice() {
    let end = json!({"type":"turn.completed","usage":{"input_tokens":100,"cached_input_tokens":80,"output_tokens":10}});
    let stream = format!(
        "{}\n{}\n{end}\n{end}\n",
        json!({"status":"done","tokens":99999,"cost":99}),
        json!({"type":"assistant","usage":{"input_tokens":1000,"output_tokens":1000},"text":end.to_string(),"total_cost_usd":99})
    );
    let mut meter = UsageMeter::default();
    meter.record(&parse(stream.as_bytes()));
    assert_eq!(meter.tokens, 110);
    assert_eq!(meter.cost_usd, 0.0);
    assert_eq!(meter.unknown_cost_turns, 1);
    assert_eq!(meter.unknown_token_turns, 0);
    meter.record(&parse(serde_json::to_vec_pretty(&json!({"type":"result","usage":{"inputTokens":5,"outputTokens":3,"cache_read_input_tokens":2,"cache_creation_input_tokens":1},"total_cost_usd":0.2})).unwrap().as_slice()));
    assert_eq!(meter.tokens, 121);
    assert_eq!(meter.cost_usd, 0.2);
    assert!(meter.block_reason(100, 0.0).unwrap().contains("Token"));
    assert!(meter.block_reason(0, 1.0).unwrap().contains("未报告费用"));
    assert!(meter.block_reason(0, 0.0).is_none());
}
#[test]
fn invalid_and_partial_usage_remains_unknown_and_explicit_zero_is_a_real_report() {
    let mut meter = UsageMeter::default();
    for usage in [
        json!({"input_tokens":true,"output_tokens":2}),
        json!({"input_tokens":-1,"output_tokens":2}),
        json!({"input_tokens":1}),
        json!({"input_tokens":"2","output_tokens":2}),
    ] {
        meter.record(&parse(
            json!({"type":"end","usage":usage,"total_cost_usd":-0.1})
                .to_string()
                .as_bytes(),
        ));
    }
    assert_eq!(
        (meter.unknown_token_turns, meter.unknown_cost_turns),
        (4, 4)
    );
    meter.record(&parse(
        br#"{"type":"end","usage":{"input_tokens":0,"output_tokens":0},"total_cost_usd":0}"#,
    ));
    assert_eq!((meter.reported_turns, meter.unreported_turns), (1, 4));
    assert_eq!((meter.tokens, meter.cost_usd), (0, 0.0));
    let restored: UsageMeter =
        serde_json::from_value(serde_json::to_value(&meter).unwrap()).unwrap();
    assert_eq!(restored.accounted_calls, 5);
    let legacy = UsageMeter::from_legacy(
        &json!({"tokens":12,"cost_usd":0.3,"reported_turns":1,"unreported_turns":2}),
        5,
    )
    .unwrap();
    assert_eq!(legacy.tokens, 12);
    assert_eq!(legacy.unknown_cost_turns, 4);
    assert_eq!(legacy.accounted_calls, 5);
    assert!(UsageMeter::from_legacy(&json!({"cost_usd":-1}), 0).is_err());
}
