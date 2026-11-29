//! Portable, read-only municipal scenes. Only public landscape and construction
//! data are exchanged. Game content is resolved from the viewer's retail pack.
use super::{CityProjection, Session, Survey};
use bevy::prelude::*;
use city_planner_rules::frontier_city::{
    City, Landscape, Settings,
    plan::{MAX_BUILDINGS, MAX_ROADS, Plan, Point},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Player,
    Npc,
}
impl Kind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Player => "Player city",
            Self::Npc => "NPC city",
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scene {
    version: u8,
    kind: Kind,
    #[serde(default)]
    site:Option<city_planner_rules::frontier_city::planner::Site>,
    settings: Settings,
    seed: u64,
    day: u32,
    plan: Plan,
    landscape: Landscape,
}
const LIMIT: u64 = 4 * 1024 * 1024;
pub(super) fn save(state: &Session, kind: Kind) -> Result<PathBuf, String> {
    let row = state.active().ok_or("Open a city first")?;
    let city = &row.city;
    let scene = Scene {
        version: 1,
        kind,
        site:city.site.clone(),settings: city.settings.clone(),
        seed: city.seed,
        day: city.day,
        plan: city.plan.clone(),
        landscape: city.landscape.clone(),
    };
    let dir = state.root.join(".local/saved-cities");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name: String = city
        .settings
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let path = dir.join(format!(
        "{name}-{}-{stamp}.grcity",
        match kind {
            Kind::Npc => "npc",
            Kind::Player => "player",
        }
    ));
    let data = serde_json::to_vec(&scene).map_err(|e| e.to_string())?;
    if data.len() as u64 > LIMIT {
        return Err("City exceeds the saved scene limit".into());
    }
    write_scene(&path, &data)?;
    println!(
        "FRONTIER_CITY_SAVED kind={} path={}",
        kind.label(),
        path.display()
    );
    Ok(path)
}
pub(super) fn write_scene(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.partial", std::process::id()));
    let mut f = fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    let result = f.write_all(data).and_then(|_| f.sync_all()).and_then(|_| {
        drop(f);
        fs::rename(&tmp, &path)
    });
    if let Err(e) = result {
        let _ = fs::remove_file(tmp);
        return Err(e.to_string());
    }
    Ok(())
}
pub(crate) fn import(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let (scene, data) = read(path)?;
    let dir = root.join(".local/saved-cities");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if path
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_owned))
        == Some(dir.canonicalize().map_err(|e| e.to_string())?)
    {
        return Ok(path.to_owned());
    }
    use sha2::{Digest, Sha256};
    let digest = format!("{:x}", Sha256::digest(&data));
    let name: String = scene
        .settings
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let kind = match scene.kind {
        Kind::Player => "player",
        Kind::Npc => "npc",
    };
    let target = dir.join(format!("{name}-{kind}-{digest}.grcity"));
    if !target.exists() {
        write_scene(&target, &data)?;
    }
    Ok(target)
}
fn read(path: &Path) -> Result<(Scene, Vec<u8>), String> {
    let mut data = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > LIMIT {
        return Err("City file exceeds 4 MiB".into());
    }
    let scene: Scene = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    if scene.version != 1 {
        return Err("Unsupported saved city version".into());
    }
    let city = City::new(scene.settings.clone(), scene.seed)?;
    let extent = city.extent();
    let mut ids = std::collections::HashSet::new();
    if scene.plan.buildings.len() > MAX_BUILDINGS
        || scene.plan.roads.len() > MAX_ROADS
        || scene.landscape.plants.len() > 512
        || scene.plan.buildings.iter().any(|b| {
            !ids.insert(b.id) || b.tier > 3 || !b.pose.valid() || !b.pose.at.inside(extent)
        })
        || scene.plan.roads.iter().any(|r| {
            !ids.insert(r.id)
                || [r.shape.start, r.shape.control, r.shape.end]
                    .iter()
                    .any(|p| !p.inside(extent))
        })
        || scene
            .landscape
            .plants
            .keys()
            .any(|k| !Landscape::position(*k).inside(extent))
    {
        return Err("Invalid saved city geometry".into());
    }
    if let Some(site) = &scene.site {
        city_planner_rules::frontier_city::planner::Charter {
            version: 1, site: site.clone(), name: scene.settings.name.clone(), plan: scene.plan.clone()
        }.city()?;
    }
    Ok((scene, data))
}
pub(super) fn load(path: &Path, state: &mut Session) -> Result<(), String> {
    let (scene, _) = read(path)?;
    let mut city = City::new(scene.settings, scene.seed)?;
    city.site=scene.site;if let Some(s)=&city.site{s.validate()?;}
    city.plan = scene.plan;city.validate_charter()?;
    city.landscape = scene.landscape;
    city.day = scene.day;
    println!(
        "FRONTIER_CITY_IMPORTED kind={} name={} buildings={} roads={}",
        scene.kind.label(),
        city.settings.name,
        city.plan.buildings.len(),
        city.plan.roads.len()
    );
    state.cities = vec![CityProjection {
        id: 1,
        revision: 1,
        owner: false,
        city,
        career: None,
    }];
    state.open_city(1);
    state.imported = Some(scene.kind);
    state.walking = true;
    state.notice = "WASD move  ·  Arrows look  ·  Shift run".into();
    Ok(())
}
#[derive(Default)]
pub(super) struct Walker {
    position: Option<Vec2>,
    yaw: f32,
    pitch: f32,
}
pub(super) fn walk(
    city: &City,
    survey: &mut Survey,
    keys: &ButtonInput<KeyCode>,
    dt: f32,
    camera: &mut Transform,
    projection: &mut Projection,
) {
    let walker = &mut survey.walker;
    let free =
        |p: Vec2| Point::from(p).inside(city.extent()) && city.structure_at(p.into()).is_none();
    let origin = Vec2::new(survey.target.x, survey.target.z);
    let arriving = walker.position.is_none();
    let pos = walker.position.get_or_insert_with(|| {
        city.plan
            .roads
            .iter()
            .flat_map(|r| r.shape.samples())
            .map(Point::vector)
            .filter(|p| free(*p))
            .min_by(|a, b| {
                a.distance_squared(origin)
                    .total_cmp(&b.distance_squared(origin))
            })
            .unwrap_or_else(|| {
                (0..city.settings.width)
                    .flat_map(|z| {
                        (0..city.settings.width).map(move |x| {
                            Vec2::new(x as f32 + 0.5, z as f32 + 0.5)
                                * city_planner_rules::frontier_city::LOT_METRES
                        })
                    })
                    .find(|p| free(*p))
                    .unwrap_or(origin)
            })
    });
    if arriving
        && let Some(front) = city
            .plan
            .buildings
            .iter()
            .map(|b| b.pose.at.vector() - *pos)
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
    {
        walker.yaw = (-front.x).atan2(-front.y);
    }
    let axis = |a, b| i32::from(keys.pressed(a)) - i32::from(keys.pressed(b));
    let dt = dt.min(0.06);
    walker.yaw += axis(KeyCode::ArrowLeft, KeyCode::ArrowRight) as f32 * dt * 1.8;
    walker.pitch =
        (walker.pitch + axis(KeyCode::ArrowUp, KeyCode::ArrowDown) as f32 * dt).clamp(-1.15, 1.15);
    let (sin, cos) = walker.yaw.sin_cos();
    let delta = (Vec2::new(cos, -sin) * axis(KeyCode::KeyD, KeyCode::KeyA) as f32
        + Vec2::new(-sin, -cos) * axis(KeyCode::KeyW, KeyCode::KeyS) as f32)
        .normalize_or_zero()
        * dt
        * if keys.pressed(KeyCode::ShiftLeft) {
            10.
        } else {
            4.5
        };
    for step in [Vec2::new(delta.x, 0.), Vec2::new(0., delta.y)] {
        if step != Vec2::ZERO && free(*pos + step) {
            *pos += step;
        }
    }
    if !matches!(projection, Projection::Perspective(_)) {
        *projection = Projection::Perspective(PerspectiveProjection {
            far: 3500.,
            ..default()
        });
    }
    *camera =
        Transform::from_xyz(pos.x, city.surface_height((*pos).into()) + 1.75, pos.y).with_rotation(
            Quat::from_euler(EulerRot::YXZ, walker.yaw, walker.pitch, 0.),
        );
}
