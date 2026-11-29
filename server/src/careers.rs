use super::{City, StoredCity, city_member, membership_key, visible_cities};
use city_planner_rules::frontier_city::career::{Career, Event, Progress};
use spacetimedb::{ReducerContext, SpacetimeType, Table, ViewContext};

#[spacetimedb::table(accessor = career_progress, private)]
pub struct CareerProgress {
    #[primary_key]
    key: String,
    state: String,
}

#[derive(SpacetimeType)]
pub struct CareerProjection {
    id: u32,
    revision: u32,
    owner: bool,
    state: String,
    career: String,
}

#[spacetimedb::view(accessor = my_city_careers, public)]
fn my_city_careers(ctx: &ViewContext) -> Vec<CareerProjection> {
    let sender = ctx.sender();
    visible_cities(ctx).map(|row| {
        let career = ctx.db.career_progress().key().find(membership_key(row.id, sender))
            .map_or_else(String::new, |record| record.state);
        CareerProjection { id: row.id, revision: row.revision, owner: row.owner == sender, state: row.state, career }
    }).collect()
}

pub(super) fn enroll(ctx: &ReducerContext, id: u32, career: Career) -> Result<(), String> {
    let key = membership_key(id, ctx.sender());
    if ctx.db.career_progress().key().find(&key).is_some() {
        return Err("You already chose a career for this settlement.".into());
    }
    let state = serde_json::to_string(&Progress::new(career)).map_err(|_| "Cannot encode career.")?;
    ctx.db.career_progress().try_insert(CareerProgress { key, state }).map_err(|_| "Cannot choose career.")?;
    Ok(())
}

pub(super) fn update(ctx: &ReducerContext, row: &StoredCity, city: &mut City, event: Event<'_>) -> Result<(), String> {
    let identities = std::iter::once(row.owner)
        .chain(ctx.db.city_member().city_id().filter(row.id).map(|member| member.identity));
    let participants = identities.filter_map(|identity| {
        ctx.db.career_progress().key().find(membership_key(row.id, identity)).map(|row| (identity, row))
    }).collect::<Vec<_>>();
    if participants.is_empty() { return Ok(()); }

    let access = city.plan.access(city.entrance());
    let sender = ctx.sender();
    let mut updated = Vec::with_capacity(participants.len());
    for (identity, record) in participants {
        let mut progress: Progress = serde_json::from_str(&record.state).map_err(|_| "Invalid saved career.")?;
        let effective = if identity == sender || matches!(event, Event::Advance(_)) { event } else { Event::Edit };
        progress.observe(city, &access, effective);
        updated.push((record, progress));
    }

    if !city.first_charter {
        let ready = |career| updated.iter().any(|(_, progress)| {
            progress.career == career && progress.qualifies_for_team_charter(city, &access)
        });
        city.first_charter = ready(Career::TransitTrade) && ready(Career::HousingPlanning);
    }
    for (mut record, mut progress) in updated {
        if city.first_charter && progress.qualifies_for_team_charter(city, &access) {
            progress.charter = true;
        }
        let state = serde_json::to_string(&progress).map_err(|_| "Cannot encode career.")?;
        if state != record.state {
            record.state = state;
            ctx.db.career_progress().key().update(record);
        }
    }
    Ok(())
}
