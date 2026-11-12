use rust_mini_agent::{message::ToolCall, tools};
use serde_json::json;

#[test]
fn every_advertised_tool_is_executable() {
    let definitions = tools::definitions();
    let tools = definitions.as_array().unwrap();
    assert_eq!(tools.len(), 2);
    let names: Vec<_> = tools
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"add"));
    assert!(names.contains(&"subtract"));
    for tool in tools {
        let function = &tool["function"];
        assert!(!function["description"].as_str().unwrap().is_empty());
        assert_eq!(function["parameters"]["required"], json!(["a", "b"]));
        assert!(tools::execute(function["name"].as_str().unwrap(), &[8, 3]).is_ok());
    }
}

#[test]
fn dispatch_preserves_subtraction_order_and_negative_values() {
    assert_eq!(tools::execute("add", &[8, 3]), Ok(11));
    assert_eq!(tools::execute("subtract", &[8, 3]), Ok(5));
    assert_eq!(tools::execute("subtract", &[3, 8]), Ok(-5));
    assert_eq!(tools::execute("subtract", &[-3, -8]), Ok(5));
}

#[test]
fn subtraction_overflow_and_invalid_calls_are_errors() {
    for args in [[i64::MIN, 1], [i64::MAX, -1]] {
        assert_eq!(tools::execute("subtract", &args), Err("整数溢出".into()));
    }
    for args in [vec![], vec![1], vec![1, 2, 3]] {
        assert_eq!(
            tools::execute("subtract", &args),
            Err("参数数量不正确".into())
        );
    }
    assert_eq!(tools::execute("unknown", &[]), Err("未知工具".into()));
}

#[test]
fn subtraction_results_keep_the_original_call_id() {
    let result = tools::execute_call(ToolCall {
        id: "subtract_call".into(),
        name: "subtract".into(),
        args: vec![3, 8],
    });
    assert_eq!(result.call_id, "subtract_call");
    assert_eq!(result.outcome, Ok(-5));
}

#[test]
fn binary_parameters_round_trip_without_swapping_values() {
    let encoded = tools::arguments_json(&[3, -8]);
    assert_eq!(encoded, json!({"a":3, "b":-8}));
    assert_eq!(
        tools::parse_arguments(&encoded.to_string()),
        Ok(vec![3, -8])
    );
}
