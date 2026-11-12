//! 集中注册工具的名称、说明和执行函数；目前支持两个整数参数的工具。

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

use crate::message::{ToolCall, ToolResult};

pub fn validate_calls(calls: &[ToolCall]) -> Result<(), String> {
    if calls.is_empty() {
        return Err("工具调用列表不能为空".into());
    }
    let mut ids = HashSet::new();
    for call in calls {
        if call.id.trim().is_empty() || call.name.trim().is_empty() {
            return Err("工具调用的 ID 或名称不能为空".into());
        }
        if !ids.insert(call.id.as_str()) {
            return Err("同一批工具调用的 ID 不能重复".into());
        }
    }
    Ok(())
}

struct ToolSpec {
    name: &'static str,
    description: &'static str,
    // 保存函数本身；查到工具后再用传入参数调用它。
    run: fn(i64, i64) -> Result<i64, String>,
}

const TOOLS: [ToolSpec; 2] = [
    ToolSpec {
        name: "add",
        description: "计算两个整数的和 a + b。需要计算加法时调用此工具。",
        run: add,
    },
    ToolSpec {
        name: "subtract",
        description: "计算两个整数的差 a - b。a 是被减数，b 是减数，顺序不能交换。",
        run: subtract,
    },
];

pub fn definitions() -> Value {
    Value::Array(TOOLS.iter().map(|tool| json!({
        "type":"function", "function":{
            "name":tool.name, "description":tool.description,
            "parameters":{
                "type":"object", "properties":{"a":{"type":"integer"}, "b":{"type":"integer"}},
                "required":["a","b"], "additionalProperties":false,
            },
        },
    })).collect())
}

pub fn execute(name: &str, args: &[i64]) -> Result<i64, String> {
    let tool = TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .ok_or("未知工具")?;
    if args.len() != 2 {
        return Err("参数数量不正确".into());
    }
    (tool.run)(args[0], args[1])
}

pub fn add(a: i64, b: i64) -> Result<i64, String> {
    a.checked_add(b).ok_or("整数溢出".to_string())
}

pub fn subtract(a: i64, b: i64) -> Result<i64, String> {
    a.checked_sub(b).ok_or("整数溢出".to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BinaryArguments {
    a: i64,
    b: i64,
}

pub fn parse_arguments(arguments: &str) -> Result<Vec<i64>, String> {
    let args: BinaryArguments = serde_json::from_str(arguments)
        .map_err(|_| "工具参数必须是包含 i64 整数 a、b 的 JSON 对象")?;
    Ok(vec![args.a, args.b])
}

pub fn arguments_json(args: &[i64]) -> Value {
    json!({"a": args.first(), "b": args.get(1)})
}

pub fn execute_call(call: ToolCall) -> ToolResult {
    let result = execute(&call.name, &call.args);
    return ToolResult {
        call_id: call.id,
        outcome: result,
    };
}
