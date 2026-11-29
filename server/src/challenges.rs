use super::{StoredCity, city};
use city_planner_rules::frontier_city::{City, challenge::{Run, Score, Tier, SEASON}};
use spacetimedb::{Identity, ProcedureContext, ReducerContext, SpacetimeType, Table, Timestamp, ViewContext};

const AUTH_VERIFY: &str = "https://tcg-data.galaxiesreborn.com/auth/v1/verify";
const ENTRIES: usize = 10;
const LINK_LIFETIME_US: i64 = 8 * 60 * 60 * 1_000_000;

#[spacetimedb::table(accessor = challenge_best, private)]
struct Best {
    #[primary_key]
    key: String,
    #[index(btree)]
    board: u32,
    display: String,
    points: u32,
    residents: u32,
    first_achieved: Timestamp,
}

#[spacetimedb::table(accessor = challenge_discord, private)]
struct DiscordLink {
    #[primary_key]
    account: Identity,
    discord: String,
    display: String,
    linked_at: Timestamp,
}

#[derive(SpacetimeType)]
struct Standing { tier: u8, discord: bool, place: u8, display: String, points: u32, residents: u32 }

#[spacetimedb::view(accessor = challenge_leaderboard, public)]
fn challenge_leaderboard(ctx: &ViewContext) -> Vec<Standing> {
    let mut result = Vec::new();
    for tier in Tier::ALL {
        for discord in [false, true] {
            let mut top = Vec::with_capacity(ENTRIES + 1);
            for row in ctx.db.challenge_best().board().filter(board(tier, discord)) {
                let order = |entry: &Best| (std::cmp::Reverse(entry.points), std::cmp::Reverse(entry.residents), entry.first_achieved);
                let at = top.partition_point(|entry| order(entry) < order(&row)
                    || order(entry) == order(&row) && entry.key < row.key);
                if at >= ENTRIES { continue; }
                top.insert(at, row);
                if top.len() > ENTRIES { top.pop(); }
            }
            result.extend(top.into_iter().enumerate().map(|(place, row)| Standing {
                tier: tier.code(), discord, place: (place + 1) as u8,
                display: row.display, points: row.points, residents: row.residents,
            }));
        }
    }
    result
}

#[derive(SpacetimeType)]
struct Linked { display: String }

#[spacetimedb::view(accessor = my_challenge_discord, public)]
fn my_challenge_discord(ctx: &ViewContext) -> Vec<Linked> {
    ctx.db.challenge_discord().account().find(ctx.sender()).into_iter()
        .map(|record| Linked { display: record.display }).collect()
}

pub(super) fn read_run(row: &StoredCity) -> Option<Run> {
    serde_json::from_str::<City>(&row.state).ok()?.challenge
}

#[spacetimedb::reducer]
fn start_challenge(ctx: &ReducerContext, tier_code: u8) -> Result<(), String> {
    let tier = Tier::from_code(tier_code)?;
    let owner = ctx.sender();
    let previous = ctx.db.city().owner().filter(owner).find_map(|row| {
        let run = read_run(&row)?;
        (run.tier == tier).then_some((row, run))
    });
    let city = Run::start(tier)?;
    let state = serde_json::to_string(&city).map_err(|_| "Cannot encode challenge.")?;
    if let Some((mut row, run)) = previous {
        if run.season == SEASON && run.result.is_none() { return Err("Resume your existing attempt from Challenges.".into()); }
        row.revision = row.revision.checked_add(1).ok_or("Settlement revision exhausted.")?;
        row.name = city.settings.name;
        row.state = state;
        ctx.db.city().id().update(row);
    } else {
        ctx.db.city().try_insert(StoredCity { id: 0, owner, name: city.settings.name, revision: 1, state })
            .map_err(|_| "Could not start challenge.")?;
    }
    Ok(())
}

fn board(tier: Tier, discord: bool) -> u32 {
    (u32::from(SEASON) << 8) | u32::from(tier.code() + 3 * u8::from(discord))
}

fn record(ctx: &ReducerContext, tier: Tier, discord: bool, identity: &str, display: String, score: Score) -> Result<(), String> {
    let board = board(tier, discord);
    let key = format!("{SEASON}:{board}:{identity}");
    if let Some(previous) = ctx.db.challenge_best().key().find(&key) {
        if (previous.points, previous.residents) >= (score.points, score.residents) { return Ok(()); }
        ctx.db.challenge_best().key().update(Best { display, points: score.points, residents: score.residents,
            first_achieved: ctx.timestamp, ..previous });
    } else {
        ctx.db.challenge_best().try_insert(Best { key, board, display, points: score.points, residents: score.residents,
            first_achieved: ctx.timestamp }).map_err(|_| "Could not record challenge score.")?;
    }
    Ok(())
}

pub(super) fn finish(ctx: &ReducerContext, city: &City, score: Score) -> Result<(), String> {
    if score.qualified {
        let identity = ctx.sender().to_hex().to_string();
        let label = format!("Builder {}", &identity[..8]);
        record(ctx, city.challenge.as_ref().ok_or("Challenge unavailable.")?.tier, false, &identity, label, score)?;
    }
    Ok(())
}

#[spacetimedb::reducer]
fn publish_challenge(ctx: &ReducerContext, id: u32) -> Result<(), String> {
    let sender = ctx.sender();
    let row = ctx.db.city().id().find(id).filter(|row| row.owner == sender).ok_or("Challenge unavailable.")?;
    let run = read_run(&row).filter(|run| run.season == SEASON).ok_or("Challenge unavailable.")?;
    let score = run.result.filter(|score| score.qualified).ok_or("Finish the challenge objectives first.")?;
    let link = ctx.db.challenge_discord().account().find(sender).filter(|link| {
        (0..LINK_LIFETIME_US).contains(&ctx.timestamp.to_micros_since_unix_epoch()
            .saturating_sub(link.linked_at.to_micros_since_unix_epoch()))
    }).ok_or("Sign in with Discord in the launcher and reopen Frontier Municipal.")?;
    record(ctx, run.tier, true, &link.discord, link.display, score)
}

#[spacetimedb::procedure]
fn link_challenge_discord(ctx: &mut ProcedureContext, handoff: String, publishable_key: String, user: String) -> String {
    use spacetimedb::http::{Body, Request, Timeout};
    if handoff.is_empty() || handoff.len() > 256
        || !handoff.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || publishable_key.is_empty() || publishable_key.len() > 2048
        || user.len() != 36
    { return "Invalid Discord sign-in handoff.".into(); }
    let request = Request::post(AUTH_VERIFY)
        .header("apikey", publishable_key)
        .header("Content-Type", "application/json")
        .extension(Timeout(spacetimedb::TimeDuration::from_micros(3_500_000)))
        .body(Body::from_bytes(serde_json::json!({"type": "magiclink", "token_hash": handoff}).to_string()));
    let response = request.ok().and_then(|request| ctx.http.send(request).ok());
    let Some(response) = response.filter(|response| response.status().is_success()) else {
        return "Discord sign-in could not be verified. Reopen the game through the launcher to retry.".into();
    };
    let bytes = response.into_body().into_bytes();
    let Some((discord, display)) = super::discord_identity::verified_identity(&bytes, &user) else {
        return "A Discord-linked account is required.".into();
    };
    let account = ctx.sender();
    let linked_at = ctx.timestamp;
    ctx.with_tx(|tx| {
        let record = DiscordLink { account, discord: discord.clone(), display: display.clone(), linked_at };
        let table = tx.db.challenge_discord();
        if table.account().find(account).is_some() { table.account().update(record); }
        else { table.insert(record); }
    });
    String::new()
}
