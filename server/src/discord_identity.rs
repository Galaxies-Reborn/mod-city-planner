use serde_json::Value;

/// Decode the authenticated response returned by the pinned sign-in service.
pub(crate) fn verified_identity(bytes: &[u8], expected: &str) -> Option<(String, String)> {
    if bytes.len() > 65_536 { return None; }
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let user = value.get("user")?;
    if user.get("id")?.as_str()? != expected { return None; }
    let discord = user.get("identities")?.as_array()?.iter()
        .find(|identity| identity.get("provider").and_then(Value::as_str) == Some("discord"))?;
    let id = discord.get("provider_id").and_then(Value::as_str)
        .or_else(|| discord.pointer("/identity_data/provider_id").and_then(Value::as_str))
        .or_else(|| discord.pointer("/identity_data/sub").and_then(Value::as_str))?;
    if !(17..=20).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let display = ["/identity_data/custom_claims/global_name", "/identity_data/full_name", "/identity_data/name"]
        .into_iter().filter_map(|path| discord.pointer(path)?.as_str())
        .map(|name| name.chars().filter(|c| !c.is_control()).take(40).collect::<String>())
        .find(|name| !name.trim().is_empty()).unwrap_or_else(|| "Discord builder".into());
    Some((id.into(), display.trim().into()))
}
