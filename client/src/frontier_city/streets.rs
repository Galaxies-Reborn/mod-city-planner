//! Cosmetic municipal traffic. All instances share retail assets and compact, pre-sampled routes.
use super::{Session, art::Art, reconcile};
use bevy::prelude::*;
use city_planner_rules::frontier_city::{
    City, Landscape, LandscapeTool,
    plan::{ROAD_HALF, Road},
};
use std::collections::BTreeMap;

#[path = "traffic.rs"]
mod traffic;

pub(super) const JAWA: &str = "object/mobile/shared_jawa.iff";
pub(super) const DROID: &str = "object/mobile/shared_3po_protocol_droid.iff";
pub(super) const DRIVER: &str = "municipal-seated-jawa";
pub(super) const XP38: &str = "appearance/mesh/speeder_xp_38_l1.msh";
const X34: &str = "appearance/mesh/landspeeder_luke_l1.msh";
pub(super) const PALM: &str = "appearance/mesh/leaf_giantpalm_sm_l1.msh";
pub(super) const SHRUB: &str = "appearance/mesh/leaf_tals_razorcoil_l1.msh";
pub(super) const PROPS: [&str; 4] = [XP38, X34, PALM, SHRUB];

#[derive(Component)]
pub(super) struct Traveller {
    pub(super) walking: bool,
    // Cumulative arc distance keeps speed constant through curved roads.
    path: Vec<(f32, Vec3)>,
    offset: f32,
    speed: f32,
    pedestrian: bool,
    junctions: Vec<(f32, u32, u32)>,
    previous: Option<f32>,
}
#[derive(Resource, Default)]
struct Streets {
    revision: Option<(u32, u32)>,
    geometry_generation: Option<u64>,
    city: Option<u32>,
    routes: BTreeMap<(u32, bool, usize), (Entity, Vec<Vec3>)>,
    plants: BTreeMap<u32, (Entity, LandscapeTool, f32)>,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<Streets>().add_systems(
        Update,
        (sync.after(reconcile), travel, super::driver::animate).chain(),
    );
}

fn ground(city: &City, p: Vec2, offset: f32) -> Vec3 {
    Vec3::new(p.x, city.surface_height(p.into()) + offset, p.y)
}

fn sync(
    mut commands: Commands,
    state: Res<Session>,
    survey: Res<super::Survey>,
    art: Option<Res<Art>>,
    mut streets: ResMut<Streets>,
) {
    let Some(art) = art else { return };
    let row = state.active().filter(|r| r.city.site.is_none());
    let revision = row.map(|r| (r.id, r.revision));
    if streets.revision == revision {
        return;
    }
    streets.revision = revision;
    if streets.city != row.map(|r| r.id) {
        for (_, (entity, _)) in std::mem::take(&mut streets.routes) {
            commands.entity(entity).despawn();
        }
        for (_, (entity, _, _)) in std::mem::take(&mut streets.plants) {
            commands.entity(entity).despawn();
        }
        streets.city = row.map(|r| r.id);
        streets.geometry_generation = None;
    }
    let Some(row) = row else { return };
    let city = &row.city;
    streets.plants.retain(|k, (entity, kind, height)| {
        let keep = city.landscape.plants.get(k) == Some(kind)
            && city.surface_height(Landscape::position(*k)) == *height;
        if !keep {
            commands.entity(*entity).despawn();
        }
        keep
    });
    for (&k, &kind) in &city.landscape.plants {
        if streets.plants.contains_key(&k) {
            continue;
        }
        let Some(asset) = art.street_asset(if kind == LandscapeTool::Palm {
            PALM
        } else {
            SHRUB
        }) else {
            continue;
        };
        let at = Landscape::position(k);
        let y = city.surface_height(at);
        let entity = commands
            .spawn((
                WorldAssetRoot(asset.clone()),
                Transform::from_xyz(at.x, y, at.z).with_rotation(Quat::from_rotation_y(
                    (k % 360) as f32 * std::f32::consts::PI / 180.,
                )),
            ))
            .id();
        streets.plants.insert(k, (entity, kind, y));
    }
    if streets.geometry_generation == Some(survey.geometry_generation) {
        return;
    }
    streets.geometry_generation = Some(survey.geometry_generation);
    let districts = traffic::districts(city);
    let mut ranked: Vec<_> = districts.iter().collect();
    ranked.sort_by_key(|s| {
        (
            std::cmp::Reverse(s.demand),
            city_planner_rules::frontier_city::mix(city.seed ^ u64::from(s.road.id)),
        )
    });
    let mut keep = Vec::with_capacity(20);
    for pedestrian in [false, true] {
        let limit = if pedestrian { 8 } else { 12 };
        let mut active = 0;
        for street in &ranked {
            let road = street.road;
            let quota = 1 + usize::from(street.demand >= 6) + usize::from(street.demand >= 14);
            for slot in 0..quota {
                if active == limit {
                    break;
                }
                let (points, crossing) = if pedestrian {
                    (street.walk(city, slot), Vec::new())
                } else {
                    traffic::drive(city, street, &districts, slot)
                };
                if points.len() < 2 {
                    continue;
                }
                let n = active;
                active += 1;
                let key = (road.id, pedestrian, slot);
                keep.push(key);
                if streets
                    .routes
                    .get(&key)
                    .is_some_and(|(_, old)| *old == points)
                {
                    continue;
                }
                if let Some((old, _)) = streets.routes.remove(&key) {
                    commands.entity(old).despawn();
                }
                let model = if pedestrian {
                    if n % 2 == 0 { JAWA } else { DROID }
                } else if n % 2 == 0 {
                    XP38
                } else {
                    X34
                };
                let cycle = art.walks.get(model);
                let asset = art.street_asset(model);
                if cycle.is_none() && asset.is_none() {
                    continue;
                };
                let mut length = 0.;
                let mut path = vec![(0., points[0])];
                let mut junctions = Vec::new();
                for (index, segment) in points.windows(2).enumerate() {
                    let distance = segment[0].distance(segment[1]);
                    if distance > 0.001 {
                        length += distance;
                        path.push((length, segment[1]));
                    }
                    if let Some(&(_, from, to)) = crossing.iter().find(|(i, ..)| *i == index + 1) {
                        junctions.push((length, from, to));
                    }
                }
                if length < 1. {
                    continue;
                }
                let speed = if pedestrian { 1.5 } else { 10. };
                let root = commands
                    .spawn((
                        Visibility::Inherited,
                        Transform::from_translation(points[0]),
                        Traveller {
                            walking: pedestrian,
                            path,
                            offset: length * (0.18 + (n as f32 * 0.137).fract()) / speed,
                            speed,
                            pedestrian,
                            junctions,
                            previous: None,
                        },
                    ))
                    .id();
                if let Some(cycle) = cycle {
                    cycle.spawn(&mut commands, root, (n as f32 * 0.173).fract());
                }
                if let Some(asset) = asset {
                    commands.entity(root).insert(WorldAssetRoot(asset.clone()));
                }
                if !pedestrian && let Some(driver) = art.street_asset(DRIVER) {
                    commands.spawn((
                        WorldAssetRoot(driver.clone()),
                        ChildOf(root),
                        Transform::from_xyz(-0.38, 0.15, -0.1).with_scale(Vec3::splat(0.82)),
                    ));
                }
                streets.routes.insert(key, (root, points));
            }
            if active == limit {
                break;
            }
        }
    }
    streets.routes.retain(|k, (entity, _)| {
        if keep.contains(k) {
            true
        } else {
            commands.entity(*entity).despawn();
            false
        }
    });
    if poc_client::frontend::client_control::enabled() {
        for street in &ranked {
            let walkers = streets
                .routes
                .keys()
                .filter(|(id, w, _)| *id == street.road.id && *w)
                .count();
            let cars = streets
                .routes
                .keys()
                .filter(|(id, w, _)| *id == street.road.id && !*w)
                .count();
            if walkers + cars > 0 {
                println!(
                    "FRONTIER_DISTRICT road={} demand={} walkers={walkers} speeders={cars}",
                    street.road.id, street.demand
                );
            }
        }
        let walkers = streets.routes.keys().filter(|(_, walk, _)| *walk).count();
        println!(
            "FRONTIER_STREETS walkers={walkers} speeders={}",
            streets.routes.len() - walkers
        );
    }
}

fn travel(time: Res<Time>, mut travellers: Query<(&mut Traveller, &mut Transform)>) {
    for (mut actor, mut pose) in &mut travellers {
        let length = actor.path.last().unwrap().0;
        let duration = length / actor.speed;
        let wait = if actor.pedestrian { 3. } else { 0.8 };
        let half = duration + wait;
        let phase = (time.elapsed_secs() + actor.offset) % (half * 2.);
        let back = phase >= half;
        let u = (phase % half).min(duration) * actor.speed;
        let distance = if back { length - u } else { u };
        let i = actor
            .path
            .partition_point(|(s, _)| *s < distance)
            .clamp(1, actor.path.len() - 1);
        let (sa, a) = actor.path[i - 1];
        let (sb, b) = actor.path[i];
        let tangent = if back { a - b } else { b - a };
        let mut pos = a.lerp(b, ((distance - sa) / (sb - sa)).clamp(0., 1.));
        actor.walking = actor.pedestrian && phase % half < duration;
        if actor.walking {
            pos.y += 0.045 * (distance * 4.5).sin().abs();
        }
        if !actor.pedestrian {
            let side =
                Vec2::new(tangent.x, tangent.z).normalize_or_zero().perp() * (ROAD_HALF * 0.45);
            // Meet the opposite lane continuously at each turnaround.
            let spread = (distance.min(length - distance) / 4.).clamp(0., 1.);
            pos.x += side.x * spread;
            pos.z += side.y * spread;
            if let Some(last) = actor.previous {
                actor.junctions.retain(|&(threshold, from, to)| {
                    let crossed = (last < threshold && distance >= threshold)
                        || (last > threshold && distance <= threshold);
                    if crossed && poc_client::frontend::client_control::enabled() {
                        let (start, end) = if back { (to, from) } else { (from, to) };
                        println!("FRONTIER_TRAFFIC_CROSS from={start} to={end} reverse={back}");
                    }
                    !crossed
                });
            }
            actor.previous = Some(distance);
        }
        pose.translation = pos;
        pose.rotation = Quat::from_rotation_y(tangent.x.atan2(tangent.z));
    }
}
