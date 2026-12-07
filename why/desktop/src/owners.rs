//! A translated Prompt has no native child handle. The view and the native supervisor
//! registry are independent sources; neither may overwrite the other at a storage boundary.
use serde_json::{json, Value};

pub(super) fn include(args: &mut Value, native: Vec<String>) -> Result<(), String> {
    let obj = args.as_object_mut().ok_or_else(|| "expected command arguments".to_owned())?;
    let mut all = match obj.get("open") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value::<Vec<String>>(v.clone()).map_err(|e| format!("open: {e}"))?,
    };
    all.extend(native);
    all.sort_unstable();
    all.dedup();
    obj.insert("open".into(), json!(all));
    Ok(())
}
