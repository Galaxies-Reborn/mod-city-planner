//! Isolated SpacetimeDB authority for Frontier Municipal.
#![cfg(target_arch = "wasm32")]

use city_planner_rules::frontier_city::{Action, City, MAX_CITIES, Settings, challenge::Run};
use city_planner_rules::frontier_city::career::Event;
use spacetimedb::{Identity, ReducerContext, SpacetimeType, Table, ViewContext};
mod careers;
mod challenges;
mod discord_identity;

#[spacetimedb::table(accessor = city, private)]
pub struct StoredCity {
    #[primary_key]
    #[auto_inc]
    id: u32,
    #[index(btree)]
    owner: Identity,
    name: String,
    revision: u32,
    state: String,
}

#[spacetimedb::table(accessor = city_member, private)]
pub struct Member {
    #[primary_key]
    key: String,
    #[index(btree)]
    identity: Identity,
    #[index(btree)]
    city_id: u32,
}

#[derive(SpacetimeType)]
pub struct CityProjection {
    id: u32,
    revision: u32,
    owner: bool,
    state: String,
}

#[spacetimedb::view(accessor = my_cities, public)]
fn my_cities(ctx: &ViewContext) -> Vec<CityProjection> {
    let sender = ctx.sender();
    visible_cities(ctx).map(|city| CityProjection {
        id: city.id, revision: city.revision, owner: city.owner == sender, state: city.state,
    }).collect()
}

#[derive(SpacetimeType)]
pub struct MapCity {
    name: String,
    planet: String,
    east: i32,
    north: i32,
    tier: u8,
}

#[spacetimedb::view(accessor = charter_map, public)]
fn charter_map(ctx: &spacetimedb::AnonymousViewContext) -> Vec<MapCity> {
    #[derive(serde::Deserialize)]
    struct Location {
        site: Option<city_planner_rules::frontier_city::planner::Site>,
    }
    // The owner index spans existing charters as well as newly founded ones.
    ctx.db
        .city()
        .owner()
        .filter(Identity::from_byte_array([0; 32])..)
        .filter_map(|row| {
            let city: Location = serde_json::from_str(&row.state).ok()?;
            let site = city.site?;
            Some(MapCity {
                name: row.name,
                planet: site.planet,
                east: site.east,
                north: site.north,
                tier: site.tier,
            })
        })
        .collect()
}

fn visible_cities(ctx: &ViewContext) -> impl Iterator<Item = StoredCity> + '_ {
    let sender = ctx.sender();
    let owned = ctx.db.city().owner().filter(sender);
    let joined = ctx.db.city_member().identity().filter(sender)
        .filter_map(|member| ctx.db.city().id().find(member.city_id));
    owned.chain(joined)
}

#[spacetimedb::reducer]
fn create_city(ctx: &ReducerContext, settings: String) -> Result<(), String> {
    if settings.len() > 512 { return Err("City settings are too large.".into()); }
    let settings: Settings = serde_json::from_str(&settings).map_err(|_| "Invalid city settings.")?;
    settings.validate()?;
    let owner = ctx.sender();
    if ctx.db.city().owner().filter(owner).any(|row| row.name.eq_ignore_ascii_case(&settings.name)) {
        return Err("You already have a settlement with that name. Open it from your saved cities.".into());
    }
    if ctx.db.city().owner().filter(owner).filter(|row| challenges::read_run(row).is_none()).count() >= MAX_CITIES {
        return Err("This identity has reached its settlement limit.".into());
    }
    let seed = if settings.seed.is_empty() { ctx.random() } else {
        u64::from_str_radix(&settings.seed, 16).map_err(|_| "Invalid hexadecimal seed.")?
    };
    let city = City::new(settings, seed)?;
    ctx.db.city().try_insert(StoredCity {
        id: 0, owner, name: city.settings.name.clone(), revision: 1,
        state: serde_json::to_string(&city).map_err(|_| "Cannot encode settlement.")?,
    }).map_err(|_| "Could not create settlement.")?;
    Ok(())
}

#[spacetimedb::reducer]
fn import_charter(ctx:&ReducerContext, document:String)->Result<(),String>{
    use city_planner_rules::frontier_city::planner::Charter;
    if document.len()>512*1024 {return Err("City charter exceeds the import limit.".into());}
    let city=serde_json::from_str::<Charter>(&document).map_err(|_|"Invalid city charter.")?.city()?;
    let site=city.site.as_ref().unwrap();
    let owner=ctx.sender();
    for row in ctx.db.city().iter() {
        let other:City=serde_json::from_str(&row.state).map_err(|_|"Unreadable realm record.")?;
        if let Some(s)=&other.site && s.planet==site.planet && ((s.east-site.east) as f32).hypot((s.north-site.north) as f32)<s.radius()+site.radius(){
            if row.owner==owner && serde_json::to_vec(&other.charter()).ok()==serde_json::to_vec(&city.charter()).ok(){return Ok(());}
            return Err("A city already occupies this planetary site.".into());
        }
    }
    if ctx.db.city().owner().filter(owner).any(|r|r.name.eq_ignore_ascii_case(&city.settings.name)) ||
       ctx.db.city().owner().filter(owner).filter(|r|challenges::read_run(r).is_none()).count()>=MAX_CITIES {
        return Err("Settlement limit or duplicate settlement name.".into());
    }
    ctx.db.city().try_insert(StoredCity{id:0,owner,name:city.settings.name.clone(),revision:1,state:serde_json::to_string(&city).map_err(|_|"Invalid charter")?}).map_err(|_|"Could not import charter.")?;
    Ok(())
}

fn membership_key(id: u32, identity: Identity) -> String {
    format!("{id}:{}", identity.to_hex())
}

#[spacetimedb::reducer]
fn act(ctx: &ReducerContext, id: u32, revision: u32, command: String) -> Result<(), String> {
    if command.len() > 512 { return Err("City action is too large.".into()); }
    let sender = ctx.sender();
    let mut row = ctx.db.city().id().find(id).ok_or("Settlement unavailable.")?;
    if row.owner != sender && ctx.db.city_member().key().find(membership_key(id, sender)).is_none() {
        return Err("Settlement unavailable.".into());
    }
    if revision != row.revision { return Err("Settlement changed. Review the latest state and retry.".into()); }
    let action: Action = serde_json::from_str(&command).map_err(|_| "Invalid city action.")?;
    let mut city: City = serde_json::from_str(&row.state).map_err(|_| "Unsupported saved settlement.")?;
    city.upgrade_layout()?;
    if let Some(run) = &city.challenge {
        if row.owner != sender { return Err("Challenge unavailable.".into()); }
        run.allow(&action)?;
    }
    if city.site.is_some() && !matches!(action, Action::Build { .. } | Action::MoveBuilding { .. } | Action::Clear { .. } | Action::Invite { .. } | Action::Revoke { .. }) {
        return Err("Player cities support structure planning and builder access only.".into());
    }
    if city.site.is_some() && row.owner != sender {
        let appearance = match &action {
            Action::Build { appearance, .. } => *appearance,
            Action::MoveBuilding { id, .. } | Action::Clear { id } => city.plan.buildings.iter().find(|b| b.id == *id).and_then(|b| b.appearance),
            _ => None,
        };
        if appearance.and_then(city_planner_rules::frontier_city::planner::structure).is_some_and(|s| s.mayor) {
            return Err("Only the mayor can edit civic structures and outdoor decorations.".into());
        }
    }
    let outcome;
    let mut event = Event::Edit;
    match action {
        Action::ChooseCareer { career } => careers::enroll(ctx, id, career)?,
        Action::Paint { .. } => return Err("Update Frontier Municipal to edit the freeform settlement.".into()),
        Action::Build { kind, pose, allow_overlap, appearance } => {
            city.build_with_appearance(kind, pose, allow_overlap, appearance)?;
            let building = city.plan.buildings.last().ok_or("Construction record unavailable.")?;
            event = Event::Build(building.id, kind);
        }
        Action::ZoneCircle { zone, centre, radius, allow_overlap } => {
            let id = city.zone_circle(zone, centre, radius, allow_overlap)?;
            event = Event::Build(id, city_planner_rules::frontier_city::plan::BuildingKind::District(zone));
        }
        Action::MoveBuilding { id, pose, allow_overlap } => city.move_building(id, pose, allow_overlap)?,
        Action::Road { shape, allow_overlap } => city.place_road(shape, allow_overlap)?,
        Action::ReshapeRoad { id, control, allow_overlap } => city.reshape_road(id, control, allow_overlap)?,
        Action::Landscape { tool, at } => city.landscape_edit(tool, at)?,
        Action::Clear { id } => city.clear(id)?,
        Action::Advance => {
            let prior_raid = city.raid;
            outcome = city.advance()?;
            if let Some(score) = Run::record_day(&mut city, prior_raid, &outcome) {
                challenges::finish(ctx, &city, score)?;
            }
            event = Event::Advance(&outcome);
        }
        Action::Export => { city.trade(true)?; event = Event::Export; }
        Action::Import => { city.trade(false)?; event = Event::Import; }
        access @ (Action::Invite { .. } | Action::Revoke { .. }) => {
            if row.owner != sender { return Err("Only the settlement owner can manage builders.".into()); }
            let (identity, invite) = match access {
                Action::Invite { identity } => (identity, true),
                Action::Revoke { identity } => (identity, false),
                _ => unreachable!(),
            };
            let identity = Identity::from_hex(identity.trim()).map_err(|_| "Enter a 64-character player identity.")?;
            if identity == sender { return Err("The settlement owner already has access.".into()); }
            let key = membership_key(id, identity);
            if invite {
                if ctx.db.city_member().city_id().filter(id).count() >= 4
                    || ctx.db.city_member().identity().filter(identity).count() >= MAX_CITIES
                {
                    return Err("The builder or settlement has reached its sharing limit.".into());
                }
                ctx.db.city_member().try_insert(Member { key, identity, city_id: id })
                    .map_err(|_| "That identity is already a builder.")?;
            } else if !ctx.db.city_member().key().delete(key) {
                return Err("That identity is not a builder in this settlement.".into());
            }
        }
    }
    if city.site.is_none() { careers::update(ctx, &row, &mut city, event)?; }
    row.revision = row.revision.checked_add(1).ok_or("Settlement revision exhausted.")?;
    row.state = serde_json::to_string(&city).map_err(|_| "Cannot encode settlement.")?;
    ctx.db.city().id().update(row);
    Ok(())
}
