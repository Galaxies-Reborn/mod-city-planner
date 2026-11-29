use super::Session;
use poc_client::snapshot::native_ground::{GroundKey, GroundMaterial, PreparedGround};
use poc_client::snapshot::{disk::DiskVfs, native_terrain::NativeTerrain};
use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    ui::RelativeCursorPosition,
};
use city_planner_rules::frontier_city::{
    City,
    plan::Point,
    planner::{Charter, PLANETS, Site},
};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

pub(super) struct Menu {
    pub open: bool,
    pub planet: usize,
    pub rank: usize,
    pub point: Option<(i32, i32)>,
    pub barrier: bool,
    markers: Vec<Marker>,
    pub zoom_centre: Option<(i32, i32)>,
    hover: Option<(i32, i32)>,
    pub claims: Option<Vec<super::network::MapCity>>,
    pending: Option<Charter>,
    atlas: Option<(usize, Arc<NativeTerrain>, String, Regions)>,
}
impl Default for Menu {
    fn default() -> Self {
        Self {
            open: false,
            planet: 0,
            rank: 0,
            point: None,
            barrier: true,
            markers: Vec::new(),
            zoom_centre: None,
            hover: None,
            claims: None,
            pending: None,
            atlas: None,
        }
    }
}
impl Menu {
    pub fn stage(&mut self, doc: Charter) -> Result<(), String> {
        doc.clone().city()?;
        self.planet = PLANETS
            .iter()
            .position(|p| *p == doc.site.planet)
            .ok_or("Unsupported planet")?;
        self.rank = doc.site.tier as usize - 1;
        self.point = Some((doc.site.east, doc.site.north));
        self.zoom_centre = None;
        self.open = true;
        self.pending = Some(doc);
        Ok(())
    }
    pub fn importing(&self) -> bool {
        self.pending.is_some()
    }
    pub fn reset(&mut self) {
        self.zoom_centre = None;
        self.pending = None;
        self.point = None;
    }
    fn viewport(&self, planet_width: f32) -> (Vec2, f32) {
        if let Some((e, n)) = self.zoom_centre {
            let width = planet_width * 0.25;
            let limit = Vec2::splat((planet_width - width) * 0.5);
            (Vec2::new(e as f32, n as f32).clamp(-limit, limit), width)
        } else {
            (Vec2::ZERO, planet_width)
        }
    }
    fn site(&self) -> Result<Site, String> {
        let (p, t, d, regions) = self
            .atlas
            .as_ref()
            .filter(|a| a.0 == self.planet)
            .ok_or("Loading planet terrain")?;
        let (east, north) = self.point.ok_or("Select the city hall site on the map")?;
        let environment_family = t
            .environment_pole(-east as f32, north as f32)
            .and_then(|p| t.environment_family(p))
            .ok_or("Environment unavailable at that site")?;
        let site = Site {
            planet: PLANETS[*p].into(),
            east,
            north,
            tier: self.rank as u8 + 1,
            terrain_sha256: d.clone(),
            environment_family,
            region: region_at(regions, east, north),
        };
        site.validate()?;
        Ok(site)
    }
    pub fn refresh_markers(&mut self) {
        self.markers.clear();
        let Some((_, _, _, regions)) = self.atlas.as_ref().filter(|a| a.0 == self.planet) else {
            return;
        };
        for (key, x, z, radius) in regions {
            let name = key.rsplit(':').next().unwrap_or(key).replace('_', " ");
            if let Some(name) = NPC_CITIES.iter().find(|n| name.eq_ignore_ascii_case(n)) {
                // A town can have several client-region circles. Use its largest for the marker.
                if let Some(m) = self.markers.iter_mut().find(|m| m.name == *name) {
                    if *radius > m.radius {
                        m.east = *x as i32;
                        m.north = *z as i32;
                        m.radius = *radius;
                    }
                } else {
                    self.markers.push(Marker {
                        name: name.to_string(),
                        east: *x as i32,
                        north: *z as i32,
                        radius: *radius,
                        player: false,
                    });
                }
            }
        }
        if let Some(claims) = &self.claims {
            self.markers.extend(
                claims
                    .iter()
                    .filter(|c| c.1 == PLANETS[self.planet])
                    .filter_map(|c| {
                        let radius = city_planner_rules::frontier_city::planner::TIERS
                            .get(c.4.checked_sub(1)? as usize)?
                            .1;
                        Some(Marker {
                            name: c.0.clone(),
                            east: c.2,
                            north: c.3,
                            radius,
                            player: true,
                        })
                    }),
            );
        }
    }
    fn overlap(&self, east: i32, north: i32) -> Option<&str> {
        let radius = city_planner_rules::frontier_city::planner::TIERS[self.rank].1;
        self.claims
            .as_ref()?
            .iter()
            .find_map(|(name, planet, x, z, tier)| {
                let other = city_planner_rules::frontier_city::planner::TIERS
                    .get(tier.checked_sub(1)? as usize)?
                    .1;
                (planet == PLANETS[self.planet]
                    && ((east - x) as f32).hypot((north - z) as f32) < radius + other)
                    .then_some(name.as_str())
            })
    }
    pub fn caption(&self) -> String {
        if let Some((e, n)) = self.hover.or(self.point) {
            let radius = city_planner_rules::frontier_city::planner::TIERS[self.rank].1;
            let outside = e.unsigned_abs() > 7616 || n.unsigned_abs() > 7616;
            let status = if outside {
                "Outside the surveyable terrain".into()
            } else {
                self.overlap(e, n)
                    .map(|name| format!("Overlaps {name}"))
                    .unwrap_or_else(|| {
                        if self.claims.is_some() {
                            "Clear of player claims".into()
                        } else {
                            "Player claims unavailable".into()
                        }
                    })
            };
            let nearby = self
                .markers
                .iter()
                .min_by_key(|m| (m.east - e).pow(2) + (m.north - n).pow(2))
                .filter(|m| ((m.east - e) as f32).hypot((m.north - n) as f32) < 650.)
                .map(|m| format!("  ·  {}", m.name))
                .unwrap_or_default();
            let region = self
                .atlas
                .as_ref()
                .and_then(|a| region_at(&a.3, e, n))
                .and_then(|name| name.rsplit(':').next().map(|n| n.replace('_', " ")));
            return format!(
                "E {e}   N {n}   ·   {radius:.0} m radius{nearby}\n{status}   ·   {}",
                region.as_deref().unwrap_or("Wilderness")
            );
        }
        if self.atlas.as_ref().is_none_or(|a| a.0 != self.planet) {
            "Loading planet terrain…".into()
        } else {
            "Hover to survey. Click to pin the city hall site.".into()
        }
    }
    pub fn charter(&self) -> Result<Charter, String> {
        let s = self.site()?;
        if let Some(doc) = &self.pending {
            if doc.site != s {
                return Err(
                    "The planet terrain or environment differs from the saved charter.".into(),
                );
            }
            return Ok(doc.clone());
        }
        let name = format!("{} {} {}", s.planet, s.east, s.north);
        Charter::found(s, name)
    }
}
#[derive(Component)]
pub(super) struct Map;
#[derive(Component)]
pub(super) struct Pin;
#[derive(Component)]
pub(super) struct Wall;
type Job<T> = Mutex<Option<JoinHandle<Result<T, String>>>>;
#[derive(Resource, Default)]
struct AtlasJob {
    planet: Option<usize>,
    task: Job<(Arc<NativeTerrain>, String, Regions, Image)>,
}
#[derive(Default, Resource)]
pub(super) struct Ground {
    site: Option<Site>,
    job: Job<Patch>,
    pub ready: Option<(Arc<Vec<f32>>, Vec<(Handle<Mesh>, Handle<GroundMaterial>)>)>,
}
struct Patch {
    heights: Arc<Vec<f32>>,
    parts: Vec<([GroundKey; 3], Mesh)>,
    arrays: PreparedGround,
}
#[derive(Clone, PartialEq)]
struct Marker {
    name: String,
    east: i32,
    north: i32,
    radius: f32,
    player: bool,
}
const NPC_CITIES: &[&str] = &[
    "Mos Eisley",
    "Bestine",
    "Anchorhead",
    "Mos Espa",
    "Mos Entha",
    "Mos Taike",
    "Wayfar",
    "Theed",
    "Keren",
    "Moenia",
    "Kaadara",
    "Deeja Peak",
    "Lake Retreat",
    "Coronet",
    "Tyrena",
    "Kor Vella",
    "Doaba Guerfel",
    "Bela Vistal",
    "Vreni Island",
];
type Regions = Vec<(String, f32, f32, f32)>;
fn region_at(rows: &Regions, e: i32, n: i32) -> Option<String> {
    rows.iter()
        .filter(|(_, x, z, r)| (*x - e as f32).hypot(*z - n as f32) <= *r)
        .min_by(|a, b| a.3.total_cmp(&b.3))
        .map(|r| r.0.clone())
}
fn read_regions(vfs: &mut DiskVfs, planet: &str) -> Result<Regions, String> {
    use swg_iff::formats::datatable::{DataTable, Value};
    let bytes = vfs.read(
        format!("datatables/clientregion/{planet}.iff").as_bytes(),
        1024 * 1024,
    )?;
    let table = DataTable::parse(&bytes.bytes).map_err(|e| e.to_string())?;
    let col = |key: &[u8]| table.column_index(key).ok_or("Invalid planet region table");
    let (name, x, z, r) = (col(b"Name")?, col(b"X")?, col(b"Z")?, col(b"Radius")?);
    let mut regions = Vec::new();
    for i in 0..table.row_count() {
        if let (
            Some(Value::String(s)),
            Some(Value::Float(x)),
            Some(Value::Float(z)),
            Some(Value::Float(r)),
        ) = (
            table.cell(i, name),
            table.cell(i, x),
            table.cell(i, z),
            table.cell(i, r),
        ) && *r > 0.
            && let Ok(s) = std::str::from_utf8(s)
        {
            regions.push((s.to_string(), *x, *z, *r));
        }
    }
    Ok(regions)
}
fn atlas(
    root: &Path,
    planet: &str,
) -> Result<(Arc<NativeTerrain>, String, Regions, Image), String> {
    let mut vfs = DiskVfs::retail_preview(root, "pre-cu")?;
    let (t, bytes) = NativeTerrain::load_planner(&mut vfs, &format!("terrain/{planet}.trn"))?;
    let mut stamp = Sha256::new();
    stamp.update(&bytes);
    if let Some(inputs) = t.prepared_stamp() {
        stamp.update(inputs);
    }
    let digest = format!("{:x}", stamp.finalize());
    let n = 144;
    let mut img = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let east = ((x as f64 + 0.5) / n as f64 - 0.5) * t.width as f64;
            let north = (0.5 - (y as f64 + 0.5) / n as f64) * t.width as f64;
            let h = t.height(-east, north);
            let slope = (t.height(-east + 24., north + 24.) - h) * 2.;
            let v = (85. + slope + h * 0.15).clamp(28., 194.) as u8;
            img.extend_from_slice(&[v.saturating_sub(21), v, v.saturating_sub(13), 255]);
        }
    }
    Ok((
        t,
        digest,
        read_regions(&mut vfs, planet)?,
        Image::new(
            Extent3d {
                width: n as u32,
                height: n as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            img,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        ),
    ))
}
fn patch(t: &NativeTerrain, s: &Site) -> Result<Patch, String> {
    let mut heights = Vec::with_capacity(145 * 145);
    for z in 0..145 {
        for x in 0..145 {
            let [e, n] = s.world(Point::new(x as f32 * 8., z as f32 * 8.));
            let h = t.height(-f64::from(e), f64::from(n));
            if !h.is_finite() {
                return Err("Invalid native terrain elevation".into());
            }
            heights.push(h);
        }
    }
    let (mut positions, mut normals, mut colors, mut indices, mut families) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for z in 0usize..145 {
        for x in 0usize..145 {
            let at = Point::new(x as f32 * 8., z as f32 * 8.);
            let [e, n] = s.world(at);
            let normal = Vec3::new(
                heights[z * 145 + x.saturating_sub(1)] - heights[z * 145 + (x + 1).min(144)],
                16.,
                heights[z.saturating_sub(1) * 145 + x] - heights[(z + 1).min(144) * 145 + x],
            )
            .normalize();
            let (id, rgb) = t.surface_color(-f64::from(e), f64::from(n), normal.to_array());
            let f = t
                .ground
                .get(&id)
                .ok_or_else(|| format!("Missing terrain family {id}"))?;
            positions.push([at.x, heights[z * 145 + x], at.z]);
            normals.push(normal.to_array());
            colors.push([
                rgb[0] as f32 / 255.,
                rgb[1] as f32 / 255.,
                rgb[2] as f32 / 255.,
                1.,
            ]);
            families.push((id, f.child_at(e, n)));
            if x < 144 && z < 144 {
                let k = (145 * z + x) as u32;
                indices.extend([k, k + 145, k + 1, k + 1, k + 145, k + 146]);
            }
        }
    }
    let parts = poc_client::snapshot::procedural_terrain::survey_ground_parts(
        &t.ground, positions, normals, colors, indices, families,
    );
    Ok(Patch {
        arrays: PreparedGround::prepare(&t.ground),
        heights: Arc::new(heights),
        parts,
    })
}
fn poll<T>(task: &mut Job<T>) -> Option<Result<T, String>> {
    let t = task.get_mut().unwrap();
    if !t.as_ref().is_some_and(JoinHandle::is_finished) {
        return None;
    }
    Some(
        t.take()?
            .join()
            .unwrap_or_else(|_| Err("Planet survey worker stopped".into())),
    )
}
fn prepare(
    mut state: ResMut<Session>,
    mut job: ResMut<AtlasJob>,
    mut ground: ResMut<Ground>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
    mut maps: Query<&mut ImageNode, With<Map>>,
) {
    let site = state.active().and_then(|r| r.city.site.clone());
    if !state.planner.open && site.is_none() {
        return;
    }
    let planet = site
        .as_ref()
        .and_then(|s| PLANETS.iter().position(|p| *p == s.planet))
        .unwrap_or(state.planner.planet);
    if let Some(result) = poll(&mut job.task) {
        match result {
            Ok((t, d, regions, img)) => {
                if let Ok(mut map) = maps.single_mut() {
                    map.image = images.add(img);
                }
                println!(
                    "PLANNER_MAP_READY planet={} width={}",
                    PLANETS[job.planet.unwrap()],
                    t.width
                );
                state.planner.atlas = Some((job.planet.unwrap(), t, d, regions));
                state.planner.refresh_markers();
            }
            Err(e) => {
                eprintln!("PLANNER_TERRAIN_ERROR {e}");
                state.notice = e
            }
        }
    }
    if job.planet != Some(planet) && job.task.get_mut().unwrap().is_none() {
        let root = state.retail.clone();
        state.planner.atlas = None;
        state.planner.refresh_markers();
        state.planner.hover = None;
        job.planet = Some(planet);
        *job.task.get_mut().unwrap() =
            Some(std::thread::spawn(move || atlas(&root, PLANETS[planet])));
    }
    if let Some(result) = poll(&mut ground.job) {
        match result {
            Ok(p) => {
                println!(
                    "PLANNER_GROUND_READY site={:?} centre_y={} material_groups={}",
                    ground.site,
                    p.heights[72 * 145 + 72],
                    p.parts.len()
                );
                let key = ground.site.clone();
                commands.queue(move |world: &mut World| {
                    if world.resource::<Ground>().site != key {
                        return;
                    }
                    let mut arrays = p.arrays;
                    let mut handles = arrays.begin();
                    while !arrays.upload_one(world, &mut handles) {}
                    let parts = p
                        .parts
                        .into_iter()
                        .map(|(palette, mesh)| {
                            let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
                            (mesh, handles.material(world, palette))
                        })
                        .collect();
                    world.resource_mut::<Ground>().ready = Some((p.heights, parts));
                });
            }
            Err(e) => {
                eprintln!("PLANNER_TERRAIN_ERROR {e}");
                state.notice = e
            }
        }
    }
    let Some(s) = site else {
        return;
    };
    if ground.site.as_ref() != Some(&s) && ground.job.get_mut().unwrap().is_none() {
        let Some((_, t, d, regions)) = state.planner.atlas.as_ref().filter(|a| a.0 == planet)
        else {
            return;
        };
        if region_at(regions, s.east, s.north) != s.region
            || *d != s.terrain_sha256
            || t.environment_pole(-s.east as f32, s.north as f32)
                .and_then(|p| t.environment_family(p))
                != Some(s.environment_family)
        {
            state.notice =
                "The retail terrain revision or site environment differs from the charter.".into();
            return;
        }
        let t = t.clone();
        ground.site = Some(s.clone());
        ground.ready = None;
        *ground.job.get_mut().unwrap() = Some(std::thread::spawn(move || patch(&t, &s)));
        return;
    }
    if ground.site.as_ref() == Some(&s)
        && let Some((h, _)) = &ground.ready
        && let Some(id) = state.selected
        && state
            .active()
            .is_some_and(|r| r.city.native_ground.is_none())
        && let Some(r) = state.cities.iter_mut().find(|r| r.id == id)
    {
        r.city.native_ground = Some(h.clone());
    }
}
fn pick(
    mut state: ResMut<Session>,
    mouse: Res<ButtonInput<MouseButton>>,
    maps: Query<&RelativeCursorPosition, With<Map>>,
    mut pins: Query<(&mut Node, &mut BorderColor), With<Pin>>,
) {
    if !state.planner.open {
        return;
    }
    let Some(width) = state
        .planner
        .atlas
        .as_ref()
        .filter(|a| a.0 == state.planner.planet)
        .map(|a| a.1.width)
    else {
        if let Ok((mut pin, _)) = pins.single_mut() {
            pin.display = Display::None;
        }
        return;
    };
    let (centre, width) = state.planner.viewport(width);
    if !state.planner.importing()
        && mouse.just_pressed(MouseButton::Left)
        && let Ok(cursor) = maps.single()
        && cursor.cursor_over()
        && let Some(p) = cursor.normalized
    {
        state.planner.point = Some((
            (centre.x + p.x * width).round() as i32,
            (centre.y - p.y * width).round() as i32,
        ));
        println!("PLANNER_PICK {:?}", state.planner.point);
    }
    state.planner.hover = maps
        .single()
        .ok()
        .filter(|c| c.cursor_over() && !state.planner.importing())
        .and_then(|c| c.normalized)
        .map(|p| {
            (
                (centre.x + p.x * width).round() as i32,
                (centre.y - p.y * width).round() as i32,
            )
        });
    if let Ok((mut pin, mut border)) = pins.single_mut() {
        let point = state.planner.hover.or(state.planner.point);
        pin.display = if point.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if let Some((e, n)) = point {
            let radius = city_planner_rules::frontier_city::planner::TIERS[state.planner.rank].1 / width;
            pin.width = percent(200. * radius);
            pin.height = percent(200. * radius);
            pin.left = percent((0.5 + (e as f32 - centre.x) / width - radius) * 100.);
            pin.top = percent((0.5 - (n as f32 - centre.y) / width - radius) * 100.);
            *border = BorderColor::all(
                if e.unsigned_abs() > 7616
                    || n.unsigned_abs() > 7616
                    || state.planner.overlap(e, n).is_some()
                {
                    Color::srgb(1., 0.28, 0.18)
                } else {
                    Color::WHITE
                },
            );
        }
    }
}
pub(super) fn spawn_ground(
    city: &City,
    ground: &Ground,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    commands: &mut Commands,
) -> Entity {
    let root = commands
        .spawn((Transform::default(), Visibility::default()))
        .id();
    if let Some((_, parts)) = &ground.ready {
        for (mesh, mat) in parts {
            commands.spawn((
                ChildOf(root),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(mat.clone()),
            ));
        }
    }
    let r = city.site.as_ref().unwrap().radius();
    let mut points = Vec::new();
    let mut indices = Vec::new();
    for i in 0..=160 {
        let (a, b) = (std::f32::consts::TAU * i as f32 / 160.).sin_cos();
        let at = Point::new(576. + a * r, 576. + b * r);
        let y = city.surface_height(at);
        points.extend([[at.x, y, at.z], [at.x, y + 7., at.z]]);
        if i < 160 {
            let k = 2 * i;
            indices.extend([k, k + 1, k + 2, k + 2, k + 1, k + 3]);
        }
    }
    let m = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
    .with_inserted_indices(Indices::U32(indices));
    commands.spawn((
        ChildOf(root),
        Wall,
        Mesh3d(meshes.add(m)),
        MeshMaterial3d(mats.add(StandardMaterial {
            base_color: Color::srgba(0.08, 0.83, 0.98, 0.46),
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            unlit: true,
            ..default()
        })),
    ));
    root
}
fn map_markers(
    state: Res<Session>,
    mut maps: Query<(Entity, &mut ImageNode), With<Map>>,
    mut commands: Commands,
    mut drawn: Local<(Vec<Marker>, Vec<Entity>, Option<(i32, i32)>)>,
) {
    if !state.planner.open {
        return;
    }
    let Some(atlas) = state
        .planner
        .atlas
        .as_ref()
        .filter(|a| a.0 == state.planner.planet)
    else {
        for id in drawn.1.drain(..) {
            commands.entity(id).despawn();
        }
        drawn.0.clear();
        return;
    };
    let markers = &state.planner.markers;
    if markers == &drawn.0 && drawn.2 == state.planner.zoom_centre {
        return;
    }
    let Ok((map, mut image)) = maps.single_mut() else {
        return;
    };
    for id in drawn.1.drain(..) {
        commands.entity(id).despawn();
    }
    let planet_width = atlas.1.width;
    let (centre, width) = state.planner.viewport(planet_width);
    let texel = 144. / planet_width;
    let uv = Vec2::splat(72.) + Vec2::new(centre.x, -centre.y) * texel;
    image.rect = state
        .planner
        .zoom_centre
        .map(|_| Rect::from_center_size(uv, Vec2::splat(width * texel)));
    drawn.2 = state.planner.zoom_centre;
    for marker in markers {
        let (x, z, player) = (&marker.east, &marker.north, &marker.player);
        let size = if *player { 7. } else { 6. };
        let color = if *player {
            Color::srgb(0.28, 0.82, 1.)
        } else {
            Color::srgb(1., 0.72, 0.23)
        };
        {
            let r = marker.radius / width;
            drawn.1.push(
                commands
                    .spawn((
                        ChildOf(map),
                        Node {
                            position_type: PositionType::Absolute,
                            left: percent((0.5 + (*x as f32 - centre.x) / width - r) * 100.),
                            top: percent((0.5 - (*z as f32 - centre.y) / width - r) * 100.),
                            width: percent(200. * r),
                            height: percent(200. * r),
                            border: UiRect::all(px(1)),
                            border_radius: BorderRadius::all(percent(50)),
                            ..default()
                        },
                        BorderColor::all(color.with_alpha(if *player { 0.90 } else { 0.55 })),
                        BackgroundColor(color.with_alpha(if *player { 0.20 } else { 0.08 })),
                    ))
                    .id(),
            );
        }
        drawn.1.push(
            commands
                .spawn((
                    ChildOf(map),
                    Node {
                        position_type: PositionType::Absolute,
                        left: percent((0.5 + (*x as f32 - centre.x) / width) * 100.),
                        top: percent((0.5 - (*z as f32 - centre.y) / width) * 100.),
                        width: px(size),
                        height: px(size),
                        margin: UiRect::all(px(-size / 2.)),
                        border: UiRect::all(px(1)),
                        border_radius: BorderRadius::all(px(if *player { 0. } else { size })),
                        ..default()
                    },
                    BackgroundColor(color),
                    BorderColor::all(Color::BLACK),
                ))
                .id(),
        );
    }
    println!(
        "PLANNER_MARKERS planet={} npc={} player={}",
        PLANETS[state.planner.planet],
        markers.iter().filter(|m| !m.player).count(),
        markers.iter().filter(|m| m.player).count()
    );
    drawn.0.clone_from(markers);
}
fn barrier(state: Res<Session>, mut walls: Query<&mut Visibility, With<Wall>>) {
    for mut v in &mut walls {
        v.set_if_neq(if state.planner.barrier {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}
pub fn export(s: &Session) -> Result<String, String> {
    let c = s
        .active()
        .and_then(|r| r.city.charter())
        .ok_or("Select a chartered city")?;
    let dir = s.root.join(".local/city-charters");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!(
        "{}-{}-{}-{}.grplan",
        c.site.planet,
        c.site.east,
        c.site.north,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    super::visit::write_scene(&path, &serde_json::to_vec(&c).map_err(|e| e.to_string())?)?;
    Ok(format!("Saved charter to {}", path.display()))
}
pub fn read_clipboard(path: Option<String>) -> Result<Charter, String> {
    let path = PathBuf::from(
        path.ok_or("Copy a .grplan file path first")?
            .trim()
            .trim_matches('"'),
    );
    if !path
        .extension()
        .is_some_and(|p| p.eq_ignore_ascii_case("grplan"))
    {
        return Err("Choose a .grplan charter file".into());
    }
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(524289).read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    if data.len() > 524288 {
        return Err("Charter exceeds 512 KiB".into());
    }
    let doc: Charter = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    doc.clone().city()?;
    Ok(doc)
}
fn receive(mut files: MessageReader<bevy::window::FileDragAndDrop>, mut state: ResMut<Session>) {
    for event in files.read() {
        if let bevy::window::FileDragAndDrop::DroppedFile { path_buf, .. } = event
            && state.selected.is_none()
            && path_buf
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("grplan"))
        {
            let result = read_clipboard(Some(path_buf.to_string_lossy().into_owned()))
                .and_then(|doc| state.planner.stage(doc));
            state.notice = result.err().unwrap_or_default();
        }
    }
}
pub fn install(app: &mut App) {
    app.add_plugins(bevy::pbr::MaterialPlugin::<GroundMaterial>::default())
        .init_resource::<AtlasJob>()
        .init_resource::<Ground>()
        .add_systems(
            Update,
            (
                receive,
                prepare.after(super::poll).before(super::reconcile),
                pick,
                map_markers.after(prepare),
                barrier.after(super::reconcile),
            ),
        );
}
/// Intersect the two native survey triangles in each crossed 8 m grid cell.
/// March cell boundaries in ray order so steep hills also pick their near face.
pub(super) fn ground_hit(city: &City, ray: Ray3d) -> Option<Point> {
    let grid = city.native_ground.as_ref()?;
    let direction = *ray.direction;
    let mut enter = 0.0_f32;
    let mut exit = f32::INFINITY;
    for (origin, delta) in [(ray.origin.x, direction.x), (ray.origin.z, direction.z)] {
        if delta.abs() < 1e-7 {
            if !(0.0..=city.extent()).contains(&origin) {
                return None;
            }
        } else {
            let a = -origin / delta;
            let b = (city.extent() - origin) / delta;
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    if enter > exit {
        return None;
    }
    let start = ray.get_point(enter + 0.0001);
    let mut x = (start.x / 8.).floor().clamp(0., 143.) as i32;
    let mut z = (start.z / 8.).floor().clamp(0., 143.) as i32;
    let boundary = |cell: i32, origin: f32, delta: f32| {
        if delta.abs() < 1e-7 {
            f32::INFINITY
        } else {
            ((cell + i32::from(delta > 0.)) as f32 * 8. - origin) / delta
        }
    };
    while (0..144).contains(&x) && (0..144).contains(&z) && enter <= exit {
        let tx = boundary(x, ray.origin.x, direction.x);
        let tz = boundary(z, ray.origin.z, direction.z);
        let end = tx.min(tz).min(exit);
        let k = z as usize * 145 + x as usize;
        let (a, b, c, d) = (grid[k], grid[k + 1], grid[k + 145], grid[k + 146]);
        let p = ray.get_point(enter);
        let u = p.x / 8. - x as f32;
        let v = p.z / 8. - z as f32;
        let mut nearest = f32::INFINITY;
        for (corner, du, dv, upper) in [(a, b - a, c - a, false), (c + b - d, d - c, d - b, true)] {
            let slope = direction.y - (du * direction.x + dv * direction.z) / 8.;
            if slope.abs() < 1e-7 {
                continue;
            }
            let dt = (corner + du * u + dv * v - p.y) / slope;
            let sum = u + v + dt * (direction.x + direction.z) / 8.;
            if dt >= -0.001
                && enter + dt <= end + 0.001
                && (if upper {
                    sum >= 1. - 0.0001
                } else {
                    sum <= 1. + 0.0001
                })
            {
                nearest = nearest.min(enter + dt);
            }
        }
        if nearest.is_finite() {
            let hit = ray.get_point(nearest);
            return Some(Point::new(hit.x, hit.z));
        }
        if end >= exit || !end.is_finite() {
            break;
        }
        if tx <= tz {
            x += if direction.x > 0. { 1 } else { -1 };
        }
        if tz <= tx {
            z += if direction.z > 0. { 1 } else { -1 };
        }
        enter = end;
    }
    None
}
