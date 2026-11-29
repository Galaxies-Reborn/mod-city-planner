#[path = "../src/discord_identity.rs"]
mod discord_identity;

const ACCOUNT: &str = "c15040a0-7416-44d1-8e70-f53754b491fe";
const DISCORD: &str = "100200300400500600";

#[test]
fn only_the_linked_discord_identity_can_supply_the_ranking_identity() {
    let mut response = serde_json::json!({"user": {"id": ACCOUNT,
        "user_metadata": {"provider_id": "999999999999999999", "global_name": "Imposter"},
        "identities": [{"provider": "discord", "provider_id": DISCORD,
            "identity_data": {"full_name": "Mayor\n Delta "}}]}});
    assert_eq!(discord_identity::verified_identity(&serde_json::to_vec(&response).unwrap(), ACCOUNT),
        Some((DISCORD.into(), "Mayor Delta".into())));
    assert!(discord_identity::verified_identity(&serde_json::to_vec(&response).unwrap(), "different account").is_none());
    response["user"]["identities"][0]["provider"] = "email".into();
    assert!(discord_identity::verified_identity(&serde_json::to_vec(&response).unwrap(), ACCOUNT).is_none());
}

#[test]
fn the_legacy_provider_id_is_supported_and_non_discord_ids_are_rejected() {
    let mut response = serde_json::json!({"user": {"id": ACCOUNT, "identities": [
        {"provider": "discord", "identity_data": {"sub": DISCORD, "full_name": "\r\n"}}
    ]}});
    assert_eq!(discord_identity::verified_identity(&serde_json::to_vec(&response).unwrap(), ACCOUNT),
        Some((DISCORD.into(), "Discord builder".into())));
    response["user"]["identities"][0]["identity_data"]["sub"] = "malformed id".into();
    assert!(discord_identity::verified_identity(&serde_json::to_vec(&response).unwrap(), ACCOUNT).is_none());
}
